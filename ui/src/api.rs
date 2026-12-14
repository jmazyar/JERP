//! Bridge between the UI and the data layer.
//!
//! * Inside Tauri (desktop / mobile) every call goes to the Rust backend via
//!   `invoke`, which keeps the company file on disk.
//! * Served by the JERP company server, the same calls go over HTTP to the
//!   server, which keeps the team's data in PostgreSQL.
//! * In a plain browser (web build) the very same `jerp-core` engine runs
//!   inside WebAssembly and persists to `localStorage`.

use std::cell::{Cell, RefCell};

use jerp_core::{Command, Database, Envelope, ExecResult, LoginResult, User};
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
export async function jerp_invoke(cmd, args) {
  return await window.__TAURI__.core.invoke(cmd, args);
}
export async function jerp_fetch(cmd, body) {
  let r;
  try {
    r = await fetch('api/' + cmd, { method: 'POST', headers: { 'content-type': 'application/json' }, body, credentials: 'same-origin' });
  } catch (e) {
    throw 'The company server cannot be reached. Check your connection and try again.';
  }
  const rev = r.headers.get('x-jerp-rev');
  if (rev) window.__jerp_rev = rev;
  const text = await r.text();
  if (!r.ok) throw text || ('Server error ' + r.status);
  return text;
}
export function jerp_rev() {
  return window.__jerp_rev || '';
}
export async function jerp_probe() {
  if (typeof location === 'undefined' || !location.protocol.startsWith('http')) return false;
  try {
    const r = await fetch('api/health', { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' });
    return r.ok && (await r.text()) === 'jerp';
  } catch (e) {
    return false;
  }
}
"#)]
extern "C" {
    fn jerp_is_tauri() -> bool;
    fn jerp_desktop_home() -> String;
    fn jerp_take_disconnect() -> bool;
    fn jerp_go(url: &str);
    #[wasm_bindgen(catch)]
    async fn jerp_invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn jerp_fetch(cmd: &str, body: &str) -> Result<JsValue, JsValue>;
    fn jerp_rev() -> String;
    async fn jerp_probe() -> JsValue;
}

const DB_KEY: &str = "jerp.db.v1";

thread_local! {
    static LOCAL: RefCell<Option<Database>> = const { RefCell::new(None) };
    /// Talking to the company server (found when the data is first loaded).
    static SERVER: Cell<bool> = const { Cell::new(false) };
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

/// The server's revision of the data this screen shows (0 without a server).
pub fn rev() -> u64 {
    jerp_rev().parse().unwrap_or(0)
}

/// Ask the server for its current revision (to notice colleagues' changes).
pub async fn server_rev() -> Option<u64> {
    call("rev", &[]).await.ok()?.parse().ok()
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
    if is_tauri() {
        return invoke(cmd, pairs).await;
    }
    let body: serde_json::Map<String, serde_json::Value> =
        pairs.iter().map(|(k, v)| (k.to_string(), serde_json::Value::String(v.clone()))).collect();
    let out = jerp_fetch(cmd, &serde_json::Value::Object(body).to_string()).await.map_err(js_err)?;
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
    if is_tauri() && jerp_take_disconnect() {
        // Came back from the company server: stay on this device's data.
        invoke("disconnect_server", &[]).await?;
    }
    if !is_tauri() && !is_server() && jerp_probe().await.is_truthy() {
        SERVER.with(|s| s.set(true));
    }
    if remote() {
        let json = call("load", &[]).await?;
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
    if remote() {
        let json = call("login", &[("username", username.to_string()), ("password", password.to_string())]).await?;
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
    if remote() {
        let json = call("logout", &[]).await.ok()?;
        return serde_json::from_str(&json).ok();
    }
    store_remove(SESSION_KEY);
    None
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
/// only holds what the role may see, without passwords). Browser: local data.
pub async fn export_backup(db: &Database) -> Result<String, String> {
    if remote() {
        return call("export_backup", &[]).await;
    }
    serde_json::to_string_pretty(db).map_err(|e| e.to_string())
}

/// A message from start-up (desktop), e.g. that a damaged file was set aside.
pub async fn startup_notice() -> Option<String> {
    if !remote() {
        return None;
    }
    call("startup_notice", &[]).await.ok().filter(|s| !s.is_empty())
}

/// Run a command as `user`; returns the outcome and the new state.
/// (Desktop and server: the backend uses its own session and ignores `user`.)
///
/// `base` is the revision the screen was opened at: the server refuses to
/// save a record that someone else changed since.
pub async fn exec(user: String, cmd: Command, base: Option<u64>) -> Result<ExecResult, String> {
    let env = Envelope { user, now: now(), cmd };
    if remote() {
        let req = serde_json::to_string(&env).map_err(|e| e.to_string())?;
        let mut args = vec![("req", req)];
        if let Some(b) = base.filter(|_| is_server()) {
            args.push(("rev", b.to_string()));
        }
        let json = call("execute", &args).await?;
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
