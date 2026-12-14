//! Bridge between the UI and the data layer.
//!
//! * Inside Tauri (desktop / mobile) every call goes to the Rust backend via
//!   `invoke`, which keeps the company file on disk.
//! * In a plain browser (web build) the very same `jerp-core` engine runs
//!   inside WebAssembly and persists to `localStorage`.

use std::cell::RefCell;

use jerp_core::{Command, Database, Envelope, ExecResult, LoginResult, User};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[wasm_bindgen(inline_js = r#"
export function jerp_is_tauri() {
  return typeof window !== 'undefined' && !!(window.__TAURI__ && window.__TAURI__.core);
}
export async function jerp_invoke(cmd, args) {
  return await window.__TAURI__.core.invoke(cmd, args);
}
"#)]
extern "C" {
    fn jerp_is_tauri() -> bool;
    #[wasm_bindgen(catch)]
    async fn jerp_invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
}

const DB_KEY: &str = "jerp.db.v1";

thread_local! {
    static LOCAL: RefCell<Option<Database>> = const { RefCell::new(None) };
}

pub fn is_tauri() -> bool {
    jerp_is_tauri()
}

/// Local time as `YYYY-MM-DDTHH:MM:SS`.
pub fn now() -> String {
    let d = js_sys::Date::new_0();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date(),
        d.get_hours(),
        d.get_minutes(),
        d.get_seconds()
    )
}

pub fn today() -> String {
    now()[..10].to_string()
}

fn js_err(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

async fn invoke(cmd: &str, pairs: &[(&str, String)]) -> Result<String, String> {
    let args = js_sys::Object::new();
    for (k, v) in pairs {
        js_sys::Reflect::set(&args, &JsValue::from_str(k), &JsValue::from_str(v)).map_err(js_err)?;
    }
    let out = jerp_invoke(cmd, args.into()).await.map_err(js_err)?;
    Ok(out.as_string().unwrap_or_default())
}

// ───────────────────────── storage helpers ─────────────────────────

fn storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

pub fn store_get(key: &str) -> Option<String> {
    storage().and_then(|s| s.get_item(key).ok().flatten())
}

pub fn store_set(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(key, value);
    }
}

pub fn store_remove(key: &str) {
    if let Some(s) = storage() {
        let _ = s.remove_item(key);
    }
}

fn persist_local(db: &Database) -> Result<(), String> {
    let json = serde_json::to_string(db).map_err(|e| e.to_string())?;
    let s = storage().ok_or("Browser storage is not available")?;
    s.set_item(DB_KEY, &json)
        .map_err(|_| "Browser storage is full. Export a backup and clear old data.".to_string())
}

// ───────────────────────── public API ─────────────────────────

/// Load the company file (creating the demo company on first start).
pub async fn load() -> Result<Database, String> {
    if is_tauri() {
        let json = invoke("load", &[]).await?;
        return serde_json::from_str(&json).map_err(|e| format!("Corrupt data: {e}"));
    }
    let stored = store_get(DB_KEY);
    let parsed = stored.as_deref().map(Database::from_json);
    if let (Some(text), Some(Err(e))) = (&stored, &parsed) {
        // Never lose data silently: keep the unreadable copy aside, or stop.
        let s = storage().ok_or("Browser storage is not available")?;
        s.set_item(&format!("{DB_KEY}.unreadable-{}", now()), text)
            .map_err(|_| format!("The stored data cannot be read ({e}) and there is no room to keep a copy. Nothing was changed."))?;
    }
    let db = match parsed.and_then(|r| r.ok()) {
        Some(db) => db,
        None => {
            let db = Database::demo(&today());
            persist_local(&db)?;
            db
        }
    };
    LOCAL.with(|l| *l.borrow_mut() = Some(db.clone()));
    Ok(db)
}

const SESSION_KEY: &str = "jerp.session";

/// Sign in. Desktop: the backend checks the password and returns only the data
/// this user may see. Browser: checked against the local data.
pub async fn login(username: &str, password: &str) -> Result<(User, Database), String> {
    if is_tauri() {
        let json = invoke("login", &[("username", username.to_string()), ("password", password.to_string())]).await?;
        let r: LoginResult = serde_json::from_str(&json).map_err(|e| format!("Bad response: {e}"))?;
        return Ok((r.user, r.db));
    }
    LOCAL.with(|l| {
        let guard = l.borrow();
        let db = guard.as_ref().ok_or("The data is not loaded yet")?;
        let user = db.authenticate(username.trim(), password).ok_or("Wrong username or password")?;
        store_set(SESSION_KEY, &user.username);
        Ok((user, db.clone()))
    })
}

/// Sign out. Desktop: returns the signed-out data (careers page only).
pub async fn logout() -> Option<Database> {
    if is_tauri() {
        let json = invoke("logout", &[]).await.ok()?;
        return serde_json::from_str(&json).ok();
    }
    store_remove(SESSION_KEY);
    None
}

/// The user of the current session, if any.
pub async fn session(db: &Database) -> Option<User> {
    if is_tauri() {
        let json = invoke("session", &[]).await.ok()?;
        return serde_json::from_str::<Option<User>>(&json).ok().flatten();
    }
    let name = store_get(SESSION_KEY)?;
    db.user_by_name(&name).filter(|u| u.active).cloned()
}

/// The complete data as backup JSON. Desktop: from the backend (the screen
/// only holds what the role may see, without passwords). Browser: local data.
pub async fn export_backup(db: &Database) -> Result<String, String> {
    if is_tauri() {
        return invoke("export_backup", &[]).await;
    }
    serde_json::to_string_pretty(db).map_err(|e| e.to_string())
}

/// A message from start-up (desktop), e.g. that a damaged file was set aside.
pub async fn startup_notice() -> Option<String> {
    if !is_tauri() {
        return None;
    }
    invoke("startup_notice", &[]).await.ok().filter(|s| !s.is_empty())
}

/// Run a command as `user`; returns the outcome and the new state.
/// (Desktop: the backend uses its own session and ignores `user`.)
pub async fn exec(user: String, cmd: Command) -> Result<ExecResult, String> {
    let env = Envelope { user, now: now(), cmd };
    if is_tauri() {
        let req = serde_json::to_string(&env).map_err(|e| e.to_string())?;
        let json = invoke("execute", &[("req", req)]).await?;
        return serde_json::from_str(&json).map_err(|e| format!("Bad response: {e}"));
    }
    LOCAL.with(|l| {
        let mut guard = l.borrow_mut();
        let db = guard.get_or_insert_with(|| Database::demo(&today()));
        let before = db.clone();
        let outcome = db.execute(env)?;
        if let Err(e) = persist_local(db) {
            *db = before; // keep memory and storage in step
            return Err(e);
        }
        Ok(ExecResult { outcome, db: db.clone() })
    })
}

/// Save a text file for the user. Desktop: written to the Downloads folder.
/// Browser: offered as a download.
pub async fn save_file(name: &str, content: &str, mime: &str) -> Result<String, String> {
    if is_tauri() {
        let path = invoke("save_file", &[("name", name.to_string()), ("content", content.to_string())]).await?;
        return Ok(format!("Saved to {path}"));
    }
    download(name, content, mime)?;
    Ok(format!("Downloaded {name}"))
}

/// Where the data lives, for the Data & backup page.
pub async fn data_location() -> String {
    if is_tauri() {
        invoke("data_location", &[]).await.unwrap_or_else(|e| e)
    } else {
        "This browser's local storage (private to this device and browser profile)".into()
    }
}

fn download(name: &str, content: &str, mime: &str) -> Result<(), String> {
    let parts = js_sys::Array::of1(&JsValue::from_str(content));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts).map_err(js_err)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js_err)?;
    let document = web_sys::window().and_then(|w| w.document()).ok_or("No document")?;
    let a: web_sys::HtmlAnchorElement = document
        .create_element("a")
        .map_err(js_err)?
        .dyn_into()
        .map_err(|_| "Could not create link".to_string())?;
    a.set_href(&url);
    a.set_download(name);
    a.click();
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(())
}

/// Read a user-selected file as text.
pub async fn read_file(file: web_sys::File) -> Result<String, String> {
    let v = wasm_bindgen_futures::JsFuture::from(file.text()).await.map_err(js_err)?;
    v.as_string().ok_or_else(|| "The file is not text".to_string())
}

/// Run `f` after `ms` milliseconds.
pub fn after(ms: i32, f: impl FnOnce() + 'static) {
    let cb = Closure::once_into_js(f);
    if let Some(w) = web_sys::window() {
        let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms);
    }
}

pub fn print() {
    if let Some(w) = web_sys::window() {
        let _ = w.print();
    }
}
