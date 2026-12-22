//! Bridge between the UI and the data layer.
//!
//! * Inside Tauri (desktop / mobile) every call goes to the Rust backend via
//!   `invoke`, which keeps the company file on disk.
//! * Served by the JERP company server, the same calls go over HTTP to the
//!   server, which keeps the team's data in PostgreSQL.
//! * In a plain browser (web build) the very same `jerp-core` engine runs
//!   inside WebAssembly and persists to `localStorage`.
//!
//! Documents (a CV, a contract) travel next to the command that attaches
//! them, as base64 texts. The company server and the desktop app store their
//! contents; the browser edition keeps them in the browser's IndexedDB
//! (`localStorage` holds a few MB at most; see [`crate::local_files`]), or
//! in memory until the page is closed where it cannot.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use jerp_core::files::{base64_encode, receive_files, released_files};
use jerp_core::{Attachment, AuditEntry, Command, Database, Delta, EntityKind, Envelope, FileLimits, Id, IntegrityReport, LoginResult, Outcome, SyncResult, User};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[wasm_bindgen(inline_js = r#"
// Opened by the desktop app as a company-server client (?app=<the app's own
// pages>), or sent back from there to this device's data (?disconnect=1).
(function () {
  try {
    const p = new URLSearchParams(location.search);
    const app = p.get('app');
    if (app) sessionStorage.setItem('jerp.desktop', app);
    if (p.get('disconnect') === '1') window.__jerp_disconnect = true;
    if (app || p.has('disconnect')) {
      p.delete('app');
      p.delete('disconnect');
      const q = p.toString();
      history.replaceState(null, '', location.pathname + (q ? '?' + q : '') + location.hash);
    }
  } catch (e) {}
})();
export function jerp_is_tauri() {
  if (typeof window === 'undefined' || !(window.__TAURI__ && window.__TAURI__.core)) return false;
  // A server page shown inside the desktop app has no access to the app's commands.
  try { return !sessionStorage.getItem('jerp.desktop'); } catch (e) { return true; }
}
export function jerp_desktop_home() {
  try { return sessionStorage.getItem('jerp.desktop') || ''; } catch (e) { return ''; }
}
export function jerp_take_disconnect() {
  const d = !!window.__jerp_disconnect;
  window.__jerp_disconnect = false;
  return d;
}
export function jerp_go(url) {
  window.location.href = url;
}
export function jerp_request_id() {
  if (window.crypto && crypto.randomUUID) return crypto.randomUUID();
  const b = new Uint8Array(16);
  crypto.getRandomValues(b);
  return Array.from(b, x => x.toString(16).padStart(2, '0')).join('');
}
export function jerp_sleep(ms) {
  return new Promise(resolve => setTimeout(resolve, ms));
}
export async function jerp_invoke(cmd, args) {
  return await window.__TAURI__.core.invoke(cmd, args);
}
export async function jerp_fetch(cmd, body) {
  let r;
  try {
    r = await fetch('api/' + cmd, { method: 'POST', headers: { 'content-type': 'application/json' }, body, credentials: 'same-origin' });
  } catch (e) {
    throw 'The company server cannot be reached. Check your connection and try again.';  // see UNREACHABLE
  }
  const text = await r.text();
  if (!r.ok) throw text || ('Server error ' + r.status);
  // The data revision travels with its own reply (never through a global,
  // which another reply could change in between).
  return [r.headers.get('x-jerp-rev') || '', text];
}
// Who serves this page: 'server' (a JERP company server), 'static' (plain web
// hosting: it has no such address) or '' (no clear answer: no connection, a
// proxy whose server is down, a sign-in page of the network ...).
export async function jerp_probe() {
  if (typeof location === 'undefined' || !location.protocol.startsWith('http')) return 'static';
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), 8000);
  try {
    const r = await fetch('api/health', { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}', signal: stop.signal });
    if (r.ok) return (await r.text()) === 'jerp' ? 'server' : '';
    return r.status < 500 || r.status === 501 ? 'static' : '';
  } catch (e) {
    return '';
  } finally {
    clearTimeout(timer);
  }
}
// The page itself says that a company server sent it.
export function jerp_marked() {
  return !!document.querySelector('meta[name="jerp-server"]');
}
// Browser edition: one tab at a time changes the stored data. Resolves with
// the function that lets the next tab in.
export function jerp_lock() {
  return new Promise(resolve => {
    if (!navigator.locks) return resolve(() => {});
    navigator.locks.request('jerp.db', () => new Promise(release => resolve(release))).catch(() => resolve(() => {}));
  });
}
"#)]
extern "C" {
    fn jerp_is_tauri() -> bool;
    fn jerp_desktop_home() -> String;
    fn jerp_take_disconnect() -> bool;
    fn jerp_go(url: &str);
    fn jerp_request_id() -> String;
    async fn jerp_sleep(ms: i32);
    #[wasm_bindgen(catch)]
    async fn jerp_invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn jerp_fetch(cmd: &str, body: &str) -> Result<JsValue, JsValue>;
    async fn jerp_probe() -> JsValue;
    fn jerp_marked() -> bool;
    async fn jerp_lock() -> JsValue;
}

const DB_KEY: &str = "jerp.db.v1";
/// Changes with every write of the stored data, so a tab notices what
/// another tab saved.
const DB_REV_KEY: &str = "jerp.db.rev";
/// Set once a company server answered at this address.
const SERVER_KEY: &str = "jerp.server";
/// Start of the error when the server cannot be reached (from `jerp_fetch`).
const UNREACHABLE: &str = "The company server cannot be reached";

thread_local! {
    static LOCAL: RefCell<Option<Database>> = const { RefCell::new(None) };
    /// The stored revision (`DB_REV_KEY`) that `LOCAL` holds, and the one on screen.
    static LOCAL_REV: RefCell<String> = const { RefCell::new(String::new()) };
    static LOCAL_SHOWN: RefCell<String> = const { RefCell::new(String::new()) };
    /// Something to tell the user after start-up (browser edition).
    static NOTICE: RefCell<String> = const { RefCell::new(String::new()) };
    /// Talking to the company server (found when the data is first loaded).
    static SERVER: Cell<bool> = const { Cell::new(false) };
    /// The server revision of the data on screen.
    static SHOWN: Cell<u64> = const { Cell::new(0) };
    /// Goes up with every sign-in and sign-out: replies to requests sent
    /// before are not shown (they belong to another user's screen).
    static SESSION: Cell<u64> = const { Cell::new(0) };
    /// Browser edition: the contents of documents of this session, by
    /// fingerprint (also stored in IndexedDB, see [`crate::local_files`]).
    static LOCAL_FILES: RefCell<HashMap<String, Vec<u8>>> = RefCell::new(HashMap::new());
}

/// The sign-in generation: compare it before and after an `await` to drop a
/// reply that arrived after the user signed out (or someone else signed in).
pub fn session_gen() -> u64 {
    SESSION.with(|s| s.get())
}

fn new_session() {
    SESSION.with(|s| s.set(s.get() + 1));
}

pub fn is_tauri() -> bool {
    jerp_is_tauri()
}

/// Served by the JERP company server (known after [`load`]).
pub fn is_server() -> bool {
    SERVER.with(|s| s.get())
}

/// Shown inside the desktop app as a company-server client: the address of
/// the app's own pages, to go back to this device's data.
pub fn desktop_home() -> Option<String> {
    Some(jerp_desktop_home()).filter(|s| !s.is_empty())
}

/// Leave the company server and show this device's own data again.
pub fn use_device_data() {
    if let Some(home) = desktop_home() {
        jerp_go(&format!("{}/?disconnect=1", home.trim_end_matches('/')));
    }
}

/// Desktop: the saved company server address ("" for none).
pub async fn server_address() -> String {
    if !is_tauri() {
        return String::new();
    }
    invoke("server_address", &[]).await.unwrap_or_default()
}

/// Desktop: use a company server from now on; the window then shows it.
pub async fn connect_server(address: &str) -> Result<(), String> {
    invoke("connect_server", &[("address", address.to_string())]).await.map(|_| ())
}

/// The data lives in a backend (desktop app or company server), not in this browser.
fn remote() -> bool {
    is_tauri() || is_server()
}

/// The server revision of the data on screen (0 without a server). Forms
/// send it with Save, so the server can refuse to overwrite newer changes.
pub fn rev() -> u64 {
    SHOWN.with(|s| s.get())
}

/// Data of revision `rev` is about to be shown (call it only once the data is
/// read and ready). False when newer data is already on screen: then the
/// caller must not show it.
fn show(rev: u64) -> bool {
    SHOWN.with(|s| {
        if rev >= s.get() {
            s.set(rev);
            true
        } else {
            false
        }
    })
}

/// Ask the server for its current revision and whether this browser is still
/// signed in (a background check: it does not keep the session alive). Only
/// reads it: the screen's revision changes with its data, in [`load_newer`].
pub async fn server_rev() -> Option<(u64, bool)> {
    let text = call("rev", &[]).await.ok()?;
    let (rev, signed_in) = text.split_once(':')?;
    Some((rev.parse().ok()?, signed_in == "1"))
}

/// Company server: the user is active (reading, scrolling) without sending
/// commands; keeps the session alive. Returns false when it has ended.
pub async fn touch() -> bool {
    call("touch", &[]).await.map(|r| r == "1").unwrap_or(true)
}

/// Company server: what changed since the data on screen (whose newest audit
/// entry is `audit_after`), unless newer data is already on screen.
/// Merge the result straight away (no `await` before it).
pub async fn load_newer(audit_after: Id) -> Result<Option<Delta>, String> {
    let gen = session_gen();
    let args = [("background", "1".into()), ("since", rev().to_string()), ("audit_after", audit_after.to_string())];
    let (json, rev) = call_rev("changes", &args).await?;
    let delta: Delta = serde_json::from_str(&json).map_err(|e| format!("Corrupt data: {e}"))?;
    Ok((gen == session_gen() && show(rev)).then_some(delta))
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

/// A backend command: Tauri `invoke` on desktop, `POST api/<cmd>` on the server.
async fn call(cmd: &str, pairs: &[(&str, String)]) -> Result<String, String> {
    call_rev(cmd, pairs).await.map(|(text, _)| text)
}

/// Like [`call`], with the server revision of the reply (0 on desktop).
async fn call_rev(cmd: &str, pairs: &[(&str, String)]) -> Result<(String, u64), String> {
    if is_tauri() {
        return invoke(cmd, pairs).await.map(|t| (t, 0));
    }
    let body: serde_json::Map<String, serde_json::Value> =
        pairs.iter().map(|(k, v)| (k.to_string(), serde_json::Value::String(v.clone()))).collect();
    let out = jerp_fetch(cmd, &serde_json::Value::Object(body).to_string()).await.map_err(js_err)?;
    let pair = js_sys::Array::from(&out);
    let rev = pair.get(0).as_string().and_then(|r| r.parse().ok()).unwrap_or(0);
    Ok((pair.get(1).as_string().unwrap_or_default(), rev))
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
        .map_err(|_| "Browser storage is full. Export a backup and clear old data.".to_string())?;
    let rev = jerp_request_id();
    store_set(DB_REV_KEY, &rev);
    LOCAL_REV.with(|r| *r.borrow_mut() = rev);
    Ok(())
}

/// Browser edition: read the stored data again when another tab changed it.
fn catch_up() -> Result<(), String> {
    let stored = store_get(DB_REV_KEY).unwrap_or_default();
    if LOCAL_REV.with(|r| *r.borrow() == stored) {
        return Ok(());
    }
    // Nothing stored any more (the browser's data was cleared): keep what we have.
    let Some(text) = store_get(DB_KEY) else { return Ok(()) };
    let db = Database::from_json(&text)
        .map_err(|e| format!("Another tab saved data that this one cannot read ({e}). Reload the page and try again."))?;
    LOCAL.with(|l| *l.borrow_mut() = Some(db));
    LOCAL_REV.with(|r| *r.borrow_mut() = stored);
    Ok(())
}

/// The data in `LOCAL` is about to be shown.
fn local_shown() {
    LOCAL_SHOWN.with(|s| *s.borrow_mut() = LOCAL_REV.with(|r| r.borrow().clone()));
}

/// Browser edition: the data another tab saved, unless it is on screen already.
pub fn newer_local() -> Option<Database> {
    if remote() || LOCAL.with(|l| l.borrow().is_none()) {
        return None;
    }
    catch_up().ok()?;
    if LOCAL_REV.with(|r| LOCAL_SHOWN.with(|s| *r.borrow() == *s.borrow())) {
        return None;
    }
    local_shown();
    LOCAL.with(|l| l.borrow().clone())
}

// ───────────────────────── public API ─────────────────────────

/// The error means that the company server gave no answer.
pub fn unreachable(error: &str) -> bool {
    error.starts_with(UNREACHABLE)
}

/// Is this page served by a JERP company server? Asked again a few times when
/// there is no clear answer. An error when a server is known to be here: the
/// browser edition with its demo data must not take its place.
async fn find_server() -> Result<bool, String> {
    let expected = jerp_marked() || desktop_home().is_some() || store_get(SERVER_KEY).is_some();
    for n in 0..if expected { 4 } else { 2 } {
        jerp_sleep(1000 * n).await;
        match jerp_probe().await.as_string().as_deref() {
            Some("server") => {
                store_set(SERVER_KEY, "1");
                return Ok(true);
            }
            Some("static") => {
                store_remove(SERVER_KEY);
                return Ok(false);
            }
            _ => {}
        }
    }
    if expected {
        return Err(format!("{UNREACHABLE}. Check your connection, or ask whoever runs the server whether it is on."));
    }
    Ok(false)
}

/// Load the company file (creating the demo company on first start).
pub async fn load() -> Result<Database, String> {
    if is_tauri() && jerp_take_disconnect() {
        // Came back from the company server: stay on this device's data.
        invoke("disconnect_server", &[]).await?;
    }
    if !is_tauri() && !is_server() && find_server().await? {
        SERVER.with(|s| s.set(true));
    }
    if remote() {
        let (json, rev) = call_rev("load", &[]).await?;
        let db = serde_json::from_str(&json).map_err(|e| format!("Corrupt data: {e}"))?;
        show(rev);
        return Ok(db);
    }
    let stored = store_get(DB_KEY);
    let parsed = stored.as_deref().map(Database::from_json);
    if let (Some(text), Some(Err(e))) = (&stored, &parsed) {
        // Never lose data silently: keep the unreadable copy aside, or stop.
        let s = storage().ok_or("Browser storage is not available")?;
        let copy = format!("{DB_KEY}.unreadable-{}", now());
        s.set_item(&copy, text)
            .map_err(|_| format!("The stored data cannot be read ({e}) and there is no room to keep a copy. Nothing was changed."))?;
        let notice = format!("Your stored data could not be read ({e}). It was set aside in this browser's storage as \"{copy}\", and JERP started with the demo company.");
        NOTICE.with(|n| *n.borrow_mut() = notice);
    }
    let db = match parsed.and_then(|r| r.ok()) {
        Some(db) => {
            LOCAL_REV.with(|r| *r.borrow_mut() = store_get(DB_REV_KEY).unwrap_or_default());
            db
        }
        None => {
            let db = Database::demo(&today());
            persist_local(&db)?;
            db
        }
    };
    LOCAL.with(|l| *l.borrow_mut() = Some(db.clone()));
    local_shown();
    Ok(db)
}

const SESSION_KEY: &str = "jerp.session";

/// Sign in. Desktop: the backend checks the password and returns only the data
/// this user may see. Browser: checked against the local data.
///
/// `code`: the code of an authenticator app, when the company server asked
/// for one (two-factor sign-in); ignored elsewhere.
pub async fn login(username: &str, password: &str, code: &str) -> Result<(User, Database), String> {
    if remote() {
        let mut args = vec![("username", username.to_string()), ("password", password.to_string())];
        if is_server() && !code.trim().is_empty() {
            args.push(("code", code.trim().to_string()));
        }
        let (json, rev) = call_rev("login", &args).await?;
        let r: LoginResult = serde_json::from_str(&json).map_err(|e| format!("Bad response: {e}"))?;
        new_session();
        show(rev);
        return Ok((r.user, r.db));
    }
    catch_up()?;
    local_shown();
    LOCAL.with(|l| {
        let guard = l.borrow();
        let db = guard.as_ref().ok_or("The data is not loaded yet")?;
        let user = db.authenticate(username.trim(), password).ok_or("Wrong username or password")?;
        store_set(SESSION_KEY, &user.username);
        Ok((user, db.clone()))
    })
}

/// Company server: finish a single sign-on that came back from the provider
/// (`code`: of the authenticator app, when the server asks for it).
pub async fn sso_finish(ticket: &str, code: &str) -> Result<(User, Database), String> {
    let mut args = vec![("ticket", ticket.to_string())];
    if !code.trim().is_empty() {
        args.push(("code", code.trim().to_string()));
    }
    let (json, rev) = call_rev("sso_finish", &args).await?;
    let r: LoginResult = serde_json::from_str(&json).map_err(|e| format!("Bad response: {e}"))?;
    new_session();
    show(rev);
    Ok((r.user, r.db))
}

/// Wait `ms` milliseconds.
pub async fn sleep(ms: i32) {
    jerp_sleep(ms).await;
}

/// Sign out. Desktop and server: returns the signed-out data (careers page
/// only). An error when the server could not be told.
pub async fn logout() -> Result<Option<Database>, String> {
    new_session();
    if !remote() {
        store_remove(SESSION_KEY);
        return Ok(None);
    }
    let gen = session_gen();
    let mut tries = 0;
    // Once someone has signed in again, that session and its data stay.
    while gen == session_gen() {
        match call_rev("logout", &[]).await {
            _ if gen != session_gen() => {}
            Ok((json, rev)) => {
                let db = serde_json::from_str(&json).map_err(|e| format!("Bad response: {e}"))?;
                show(rev);
                return Ok(Some(db));
            }
            Err(e) if unreachable(&e) && tries < 3 => {
                tries += 1;
                jerp_sleep(1000 * tries).await;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// The user of the current session, if any.
pub async fn session(db: &Database) -> Option<User> {
    if remote() {
        let json = call("session", &[]).await.ok()?;
        return serde_json::from_str::<Option<User>>(&json).ok().flatten();
    }
    let name = store_get(SESSION_KEY)?;
    db.user_by_name(&name).filter(|u| u.active).cloned()
}

/// The complete data as backup JSON. Desktop: from the backend (the screen
/// only holds what the role may see, without passwords). Browser: `here`
/// writes the local data (only called there, so the data is not copied for nothing).
pub async fn export_backup(here: impl FnOnce() -> Result<String, String>) -> Result<String, String> {
    if remote() {
        return call("export_backup", &[]).await;
    }
    here()
}

/// A message from start-up, e.g. that a damaged file was set aside.
pub async fn startup_notice() -> Option<String> {
    if !remote() {
        return Some(NOTICE.with(|n| n.take())).filter(|s| !s.is_empty());
    }
    call("startup_notice", &[]).await.ok().filter(|s| !s.is_empty())
}

/// Run a command as `user`; returns the outcome and how the data changed
/// (company server: only what changed since the data on screen, whose newest
/// audit entry is `audit_after`).
/// (Desktop and server: the backend uses its own session and ignores `user`.)
///
/// `base` is the revision the screen was opened at: the server refuses to
/// save a record that someone else changed since.
///
/// The flag is false when newer data is already on screen (a refresh
/// overtook this reply): then show the outcome but keep the data.
///
/// `files`: the contents of the documents the command names (a CV, a
/// contract), in the same order.
pub async fn exec(user: String, cmd: Command, base: Option<u64>, audit_after: Id, files: Vec<Vec<u8>>) -> Result<(Outcome, Delta, bool), String> {
    // E-mail goes out from a company server only.
    if matches!(cmd, Command::SendDocument { .. }) && !is_server() {
        return Err("Sending e-mail needs the company server. Print the document (or save it as PDF) and attach it in your e-mail program.".into());
    }
    let env = Envelope { user, now: now(), cmd };
    let gen = session_gen();
    if remote() {
        // Job applications have a door of their own on the server (signed out too).
        let endpoint = if is_server() && matches!(env.cmd, Command::Apply { .. }) { "apply" } else { "execute" };
        let req = serde_json::to_string(&env).map_err(|e| e.to_string())?;
        let mut args = vec![("req", req)];
        if !files.is_empty() {
            let texts: Vec<String> = files.iter().map(Vec::as_slice).map(base64_encode).collect();
            args.push(("files", serde_json::to_string(&texts).map_err(|e| e.to_string())?));
        }
        if is_server() {
            args.push(("rev", base.unwrap_or_else(rev).to_string()));
            // The same id on every try: the server runs the command only once,
            // even when a reply was lost on the way back.
            args.push(("request_id", jerp_request_id()));
            args.push(("since", rev().to_string()));
        }
        // Reply with the changes only (server and desktop).
        args.push(("audit_after", audit_after.to_string()));
        let mut tries = 0;
        let (json, rev) = loop {
            match call_rev(endpoint, &args).await {
                Err(e) if is_server() && unreachable(&e) && tries < 3 => {
                    tries += 1;
                    jerp_sleep(1000 * tries).await;
                }
                other => break other?,
            }
        };
        let r: SyncResult = serde_json::from_str(&json).map_err(|e| format!("Bad response: {e}"))?;
        let (outcome, delta) = (r.outcome, r.delta);
        let fresh = gen == session_gen() && show(rev);
        return Ok((outcome, delta, fresh));
    }
    let release = jerp_lock().await;
    let result = exec_local(env, files);
    if let Some(f) = release.dyn_ref::<js_sys::Function>() {
        let _ = f.call0(&JsValue::NULL);
    }
    let (outcome, db) = result?;
    let fresh = gen == session_gen();
    if fresh {
        local_shown();
    }
    Ok((outcome, Delta::full(db), fresh))
}

/// Browser edition: run the command on the newest stored data and store the
/// result. Documents are checked like on a server and kept in the browser,
/// up to the size the company settings allow.
fn exec_local(mut env: Envelope, files: Vec<Vec<u8>>) -> Result<(Outcome, Database), String> {
    catch_up()?;
    let received = receive_files(&mut env.cmd, files, &FileLimits::default())?;
    LOCAL.with(|l| {
        let mut guard = l.borrow_mut();
        let db = guard.get_or_insert_with(|| Database::demo(&today()));
        if !received.is_empty() {
            browser_room(db, &received)?;
        }
        let before = db.clone();
        let (outcome, undo) = db.execute_undoable(env)?;
        let released = released_files(undo.before(), db);
        if let Err(e) = persist_local(db) {
            *db = before; // keep memory and storage in step
            return Err(e);
        }
        let to_store: Vec<(String, Vec<u8>)> = received.iter().map(|c| (c.sha256.clone(), c.bytes.clone())).collect();
        LOCAL_FILES.with(|f| {
            let mut f = f.borrow_mut();
            for sha in &released {
                f.remove(sha);
            }
            for c in received {
                f.insert(c.sha256, c.bytes);
            }
        });
        crate::local_files::keep(to_store, released);
        Ok((outcome, db.clone()))
    })
}

/// Browser edition: do new documents fit within the size the company
/// settings allow for documents kept in the browser?
fn browser_room(db: &Database, received: &[jerp_core::files::FileContent]) -> Result<(), String> {
    let cap = u64::from(db.settings.browser_documents_mb) * 1_000_000;
    if cap == 0 {
        return Ok(());
    }
    let mut kept: HashMap<&str, u64> = HashMap::new();
    for a in db.attachments.iter() {
        kept.insert(a.sha256.as_str(), a.size);
    }
    let used: u64 = kept.values().sum();
    let new: u64 = received.iter().filter(|c| !kept.contains_key(c.sha256.as_str())).map(|c| c.bytes.len() as u64).sum();
    if used + new <= cap {
        return Ok(());
    }
    let mb = |b: u64| b.div_ceil(1_000_000);
    Err(format!(
        "Not enough room for documents in this browser: they take {} MB of the {} MB allowed, and this upload needs {} MB more. Delete documents you no longer need, raise the limit in Company settings (Documents kept in this browser), or use the desktop app or a company server.",
        mb(used),
        db.settings.browser_documents_mb,
        mb(new)
    ))
}

/// How large documents may be (the company server says; elsewhere the defaults).
pub async fn upload_limits() -> FileLimits {
    if !is_server() {
        return FileLimits::default();
    }
    call("upload_limits", &[]).await.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Where documents are kept, when it needs saying: the browser edition
/// stores them in the browser, and says so only when it cannot (no
/// IndexedDB, or the browser's storage is full).
pub fn documents_note() -> Option<String> {
    if remote() {
        return None;
    }
    crate::local_files::probe();
    crate::local_files::note()
}

/// Read a file the user picked.
pub async fn read_bytes(file: &web_sys::File) -> Result<Vec<u8>, String> {
    let buf = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await.map_err(js_err)?;
    Ok(js_sys::Uint8Array::new(&buf).to_vec())
}

/// Download a document. Server: from `files/<id>` (the browser saves it).
/// Desktop: saved to the Downloads folder. Browser edition: from memory or IndexedDB.
pub async fn download_document(a: &Attachment) -> Result<String, String> {
    if is_tauri() {
        let path = invoke("save_attachment", &[("id", a.id.to_string())]).await?;
        return Ok(format!("Saved to {path}"));
    }
    if is_server() {
        click_link(&format!("files/{}", a.id), &a.name)?;
        return Ok(format!("Downloading {}", a.name));
    }
    let here = LOCAL_FILES.with(|f| f.borrow().get(&a.sha256).cloned());
    let bytes = match here {
        Some(b) => b,
        None => crate::local_files::get(&a.sha256).await.ok_or(
            "This file is not stored in this browser: it was uploaded in a session whose documents could not be kept (storage full, or a private window), or the browser's site data was cleared.",
        )?,
    };
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(&bytes[..]));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(&a.mime);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).map_err(js_err)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js_err)?;
    let clicked = click_link(&url, &a.name);
    let _ = web_sys::Url::revoke_object_url(&url);
    clicked.map(|_| format!("Downloaded {}", a.name))
}

/// Run every data integrity check. Company server and desktop: the backend
/// checks the complete data. Browser: `check_here` checks the local data.
pub async fn integrity(check_here: impl FnOnce() -> IntegrityReport) -> Result<IntegrityReport, String> {
    if remote() {
        let json = call("integrity", &[]).await?;
        return serde_json::from_str(&json).map_err(|e| format!("Bad response: {e}"));
    }
    Ok(check_here())
}

/// Company server: the error means the session ended (idle, new password,
/// restored backup, restart) and the user has to sign in again.
pub fn session_expired(error: &str) -> bool {
    is_server() && error.contains("sign in again")
}

/// Company server: an administration request (`POST api/<cmd>`); returns the
/// reply text. Not available on the desktop or in a plain browser.
pub async fn admin(cmd: &str, args: &[(&str, String)]) -> Result<String, String> {
    if !is_server() {
        return Err("Only available on a company server".into());
    }
    call(cmd, args).await
}

/// The history of one record (newest first). Company server: the complete
/// history, from the server. Elsewhere: `here` reads the audit log on screen.
pub async fn history(kind: EntityKind, id: Id, here: impl FnOnce() -> Vec<AuditEntry>) -> Result<Vec<AuditEntry>, String> {
    if !is_server() {
        return Ok(here());
    }
    let json = call("history", &[("kind", kind.as_str().to_string()), ("id", id.to_string())]).await?;
    serde_json::from_str(&json).map_err(|e| format!("Bad response: {e}"))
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
    if remote() {
        call("data_location", &[]).await.unwrap_or_else(|e| e)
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
    let clicked = click_link(&url, name);
    let _ = web_sys::Url::revoke_object_url(&url);
    clicked
}

/// Follow a link as a download named `name`.
fn click_link(url: &str, name: &str) -> Result<(), String> {
    let document = web_sys::window().and_then(|w| w.document()).ok_or("No document")?;
    let a: web_sys::HtmlAnchorElement = document
        .create_element("a")
        .map_err(js_err)?
        .dyn_into()
        .map_err(|_| "Could not create link".to_string())?;
    a.set_href(url);
    a.set_download(name);
    a.click();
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
