//! Browser edition (no server): the contents of documents in the browser's
//! IndexedDB, by their SHA-256 fingerprint, so that they stay after a reload.
//!
//! The data itself stays in `localStorage` (see [`crate::api`]); documents are
//! too large for it. Where IndexedDB is not available (some private windows),
//! or the browser's storage is full, documents are kept in memory only, until
//! the page is closed, and [`note`] says so.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use js_sys::{Function, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{IdbDatabase, IdbRequest, IdbTransaction, IdbTransactionMode};

const DB_NAME: &str = "jerp-documents";
const STORE: &str = "files";

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Unknown,
    Opening,
    Ready,
    Unavailable,
}

thread_local! {
    static STATE: Cell<State> = const { Cell::new(State::Unknown) };
    static DB: RefCell<Option<IdbDatabase>> = const { RefCell::new(None) };
    /// Documents of this session that could not be stored: in memory only.
    static UNSAVED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// The browser refused to store more (its quota is used up).
    static FULL: Cell<bool> = const { Cell::new(false) };
}

/// A promise of an IndexedDB request: its result, or a failure.
fn request_done(req: &IdbRequest) -> JsFuture {
    let promise = Promise::new(&mut |resolve: Function, reject: Function| {
        let r = req.clone();
        let ok = Closure::once_into_js(move || {
            let _ = resolve.call1(&JsValue::NULL, &r.result().unwrap_or(JsValue::UNDEFINED));
        });
        let fail = Closure::once_into_js(move || {
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("request failed"));
        });
        req.set_onsuccess(Some(ok.unchecked_ref()));
        req.set_onerror(Some(fail.unchecked_ref()));
    });
    JsFuture::from(promise)
}

/// A promise of a transaction: done, or aborted with the error's name
/// (`QuotaExceededError` when the browser's storage is full).
fn transaction_done(tx: &IdbTransaction) -> JsFuture {
    let promise = Promise::new(&mut |resolve: Function, reject: Function| {
        let t = tx.clone();
        let ok = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let fail = Closure::once_into_js(move || {
            let name = t.error().map(|e| e.name()).unwrap_or_else(|| "AbortError".into());
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str(&name));
        });
        // A failed request aborts its transaction: one handler for both.
        tx.set_oncomplete(Some(ok.unchecked_ref()));
        tx.set_onabort(Some(fail.unchecked_ref()));
    });
    JsFuture::from(promise)
}

/// The document database, opened (and made) on first use.
async fn open() -> Result<IdbDatabase, String> {
    if let Some(db) = DB.with(|d| d.borrow().clone()) {
        return Ok(db);
    }
    if STATE.with(Cell::get) == State::Unavailable {
        return Err("IndexedDB is not available".into());
    }
    STATE.with(|s| s.set(State::Opening));
    let opened = async {
        let factory = web_sys::window().and_then(|w| w.indexed_db().ok().flatten()).ok_or("IndexedDB is not available")?;
        let req = factory.open_with_u32(DB_NAME, 1).map_err(|_| "IndexedDB cannot be opened")?;
        let r = req.clone();
        let upgrade = Closure::once_into_js(move || {
            if let Ok(db) = r.result() {
                let _ = db.unchecked_into::<IdbDatabase>().create_object_store(STORE);
            }
        });
        req.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
        let db = request_done(&req).await.map_err(|_| "IndexedDB cannot be opened")?;
        Ok::<IdbDatabase, &str>(db.unchecked_into())
    };
    match opened.await {
        Ok(db) => {
            DB.with(|d| *d.borrow_mut() = Some(db.clone()));
            STATE.with(|s| s.set(State::Ready));
            Ok(db)
        }
        Err(e) => {
            STATE.with(|s| s.set(State::Unavailable));
            Err(e.to_string())
        }
    }
}

/// Find out early whether documents can be kept (for [`note`]).
pub fn probe() {
    if STATE.with(Cell::get) == State::Unknown {
        leptos::task::spawn_local(async {
            let _ = open().await;
        });
    }
}

/// Store a document's contents. On failure it stays in memory only.
async fn put(sha256: &str, bytes: &[u8]) -> Result<(), String> {
    let db = open().await?;
    let tx = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite).map_err(|_| "no transaction".to_string())?;
    let store = tx.object_store(STORE).map_err(|_| "no store".to_string())?;
    store.put_with_key(&Uint8Array::from(bytes), &JsValue::from_str(sha256)).map_err(|_| "cannot store".to_string())?;
    transaction_done(&tx).await.map(|_| ()).map_err(|e| e.as_string().unwrap_or_default())
}

/// A document's contents, if this browser has them.
pub async fn get(sha256: &str) -> Option<Vec<u8>> {
    let db = open().await.ok()?;
    let tx = db.transaction_with_str(STORE).ok()?;
    let req = tx.object_store(STORE).ok()?.get(&JsValue::from_str(sha256)).ok()?;
    let value = request_done(&req).await.ok()?;
    value.dyn_into::<Uint8Array>().ok().map(|a| a.to_vec())
}

async fn delete(sha256: &str) {
    let Ok(db) = open().await else { return };
    let Ok(tx) = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite) else { return };
    if let Ok(store) = tx.object_store(STORE) {
        let _ = store.delete(&JsValue::from_str(sha256));
    }
    let _ = transaction_done(&tx).await;
}

/// After a command: store the new documents and forget the released ones
/// (in the background; what cannot be stored stays in memory).
pub fn keep(received: Vec<(String, Vec<u8>)>, released: Vec<String>) {
    if received.is_empty() && released.is_empty() {
        return;
    }
    UNSAVED.with(|u| {
        let mut u = u.borrow_mut();
        for sha in &released {
            u.remove(sha);
        }
    });
    leptos::task::spawn_local(async move {
        for (sha, bytes) in received {
            if let Err(e) = put(&sha, &bytes).await {
                if e == "QuotaExceededError" {
                    FULL.with(|f| f.set(true));
                }
                UNSAVED.with(|u| u.borrow_mut().insert(sha));
            }
        }
        for sha in released {
            delete(&sha).await;
        }
    });
}

/// What to tell about where documents are kept: nothing while they are
/// stored in the browser.
pub fn note() -> Option<String> {
    let unsaved = UNSAVED.with(|u| u.borrow().len());
    if STATE.with(Cell::get) == State::Unavailable {
        return Some(
            "This browser does not let JERP store documents (in a private window, for example): they are kept only until the page is reloaded or closed. Use the desktop app or a company server to keep them."
                .into(),
        );
    }
    if unsaved > 0 {
        let why = if FULL.with(Cell::get) { "the browser's storage is full" } else { "the browser did not store them" };
        return Some(format!(
            "{} uploaded in this session cannot be kept: {why}. They are lost when the page is reloaded or closed. Delete documents you no longer need, or use the desktop app or a company server.",
            crate::fmt::count(unsaved, "document", "documents")
        ));
    }
    None
}
