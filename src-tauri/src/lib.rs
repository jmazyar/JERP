//! Tauri 2 backend for desktop (Windows, macOS, Linux) and mobile
//! (Android, iOS).
//!
//! It owns the company database (`jerp.sqlite` in the app data folder) and
//! runs every command through `jerp-core`, the same engine the web build
//! uses. Only the records a command changed are written, in one SQLite
//! transaction; if that fails the change is undone in memory too.
//!
//! Sign-in happens here: the backend checks the password, keeps the session
//! and sends the interface only the data the user's role may see.
//!
//! The app can also work as a client of a JERP company server: then the
//! window shows the server's web app, which has no access to these commands.

mod sqlite;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use jerp_core::files::{base64_decode, clean_name, receive_files, released_files};
use jerp_core::{Attachment, Command, Database, Delta, EntityKind, Envelope, ExecResult, FileLimits, Id, LoginResult, Module, SyncResult, User};
use tauri::Manager;

use sqlite::{FileChanges, Store};

/// The data in memory and the database it is saved to, behind one lock so
/// they can never get out of step.
struct Inner {
    db: Database,
    store: Option<Store>,
    /// The signed-in user, held here and never taken from the user interface:
    /// the user's id and [`User::session_key`] at sign-in: the session ends
    /// when the password changes or a restored backup has someone else there.
    session: Option<(Id, String)>,
}

struct AppData {
    inner: Mutex<Inner>,
    path: PathBuf,
    /// The app data folder.
    dir: PathBuf,
    /// Set when the company data could not be opened safely: nothing runs.
    blocked: Option<String>,
    /// A message for the user about what happened at start-up.
    notice: Option<String>,
}

impl AppData {
    fn lock(&self) -> Result<MutexGuard<'_, Inner>, String> {
        if let Some(msg) = &self.blocked {
            return Err(msg.clone());
        }
        self.inner.lock().map_err(|_| "The data store is locked".to_string())
    }
}

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// The active user behind a session.
fn user_of(db: &Database, session: &Option<(Id, String)>) -> Option<User> {
    let (id, key) = session.as_ref()?;
    db.get::<User>(*id).filter(|u| u.active && u.session_key() == *key).cloned()
}

fn json<T: serde::Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string(v).map_err(|e| e.to_string())
}

// `async` runs the commands on a worker thread, so saving never blocks the window.

/// The data the current session may see (the careers page when signed out).
#[tauri::command(async)]
fn load(state: tauri::State<'_, AppData>) -> Result<String, String> {
    let g = state.lock()?;
    let user = user_of(&g.db, &g.session);
    json(&g.db.view_for(user.as_ref()))
}

/// The signed-in user, or `null`.
#[tauri::command(async)]
fn session(state: tauri::State<'_, AppData>) -> Result<String, String> {
    let g = state.lock()?;
    json(&user_of(&g.db, &g.session).map(User::without_secrets))
}

/// Check the password here, in the backend, and start the session.
#[tauri::command(async)]
fn login(state: tauri::State<'_, AppData>, username: String, password: String) -> Result<String, String> {
    let mut g = state.lock()?;
    let user = g.db.authenticate(username.trim(), &password).ok_or("Wrong username or password")?;
    g.session = Some((user.id, user.session_key()));
    let view = g.db.view_for(Some(&user));
    json(&LoginResult { user: user.without_secrets(), db: view })
}

/// End the session; returns the signed-out (careers page) data.
#[tauri::command(async)]
fn logout(state: tauri::State<'_, AppData>) -> Result<String, String> {
    let mut g = state.lock()?;
    g.session = None;
    json(&g.db.view_for(None))
}

/// With `audit_after` (the newest audit entry on screen) the reply holds only
/// what changed, else all the data. `files`: the contents of the documents
/// the command adds, as a JSON list of base64 texts.
#[tauri::command(async, rename_all = "snake_case")]
fn execute(state: tauri::State<'_, AppData>, req: String, audit_after: Option<String>, files: Option<String>) -> Result<String, String> {
    let mut env: Envelope = serde_json::from_str(&req).map_err(|e| format!("Bad request: {e}"))?;
    env.now = now(); // the backend clock is authoritative
    // E-mail goes out from a company server only (it has the mail server's settings).
    if matches!(env.cmd, Command::SendDocument { .. }) {
        return Err("Sending e-mail needs the company server. Print the document (or save it as PDF) and attach it in your e-mail program.".into());
    }
    // The files are checked, and described from their contents, before anything runs.
    let texts: Vec<String> = match files.as_deref().map(str::trim) {
        None | Some("") => Vec::new(),
        Some(json) => serde_json::from_str(json).map_err(|e| format!("Bad request: {e}"))?,
    };
    let contents = texts.iter().map(String::as_str).map(base64_decode).collect::<Result<Vec<_>, _>>()?;
    let received = receive_files(&mut env.cmd, contents, &FileLimits::default())?;
    let mut g = state.lock()?;
    let inner = &mut *g;
    // The user comes from the backend session, never from the request.
    env.user = user_of(&inner.db, &inner.session).map(|u| u.username).unwrap_or_default();
    let own_password = matches!(&env.cmd, Command::SetPassword { user_id, .. } if inner.session.as_ref().is_some_and(|s| s.0 == *user_id));
    // Replacing everything keeps a copy of what was there (only if allowed:
    // the engine checks the role again below).
    let replaces_all = matches!(env.cmd, Command::Import { .. } | Command::ClearAll { .. } | Command::ResetDemo { .. });
    let copy = if replaces_all && user_of(&inner.db, &inner.session).is_some_and(|u| u.role == jerp_core::Role::Admin) {
        Some(safety_copy(&state.dir, &inner.db).map_err(|e| format!("Nothing was changed: a safety copy of the current data could not be written ({e})"))?)
    } else {
        None
    };
    // Not replaced after all: the copy would only push an older one out.
    let discard = |copy: &Option<PathBuf>| {
        if let Some(path) = copy {
            let _ = fs::remove_file(path);
        }
    };
    let (mut outcome, undo) = inner.db.execute_undoable(env).inspect_err(|_| discard(&copy))?;
    // Contents no document uses any more go with the change.
    let released = released_files(undo.before(), &inner.db);
    let mut changed = None;
    if let Some(store) = inner.store.as_mut() {
        match store.write_since(&inner.db, Some(undo.before()), FileChanges { new: &received, released: &released }) {
            Ok(keys) => changed = Some(keys),
            Err(e) => {
                inner.db.undo(undo); // nothing was written: keep memory and disk in step
                discard(&copy);
                return Err(e);
            }
        }
    }
    if let Some(path) = &copy {
        prune_safety_copies(path);
        outcome.message = format!("{} The data from before was saved as {}.", outcome.message, path.display());
    }
    if own_password {
        // Changing your own password keeps you signed in.
        if let Some(u) = inner.session.as_ref().and_then(|s| inner.db.get::<User>(s.0)) {
            inner.session = Some((u.id, u.session_key()));
        }
    }
    let user = user_of(&inner.db, &inner.session);
    let Some(audit_after) = audit_after else {
        return json(&ExecResult { outcome, db: inner.db.view_for(user.as_ref()) });
    };
    // Add-ons switched on or off: what the screen holds changed as a whole.
    let addons_changed = undo.before().settings().addons_off != inner.db.settings.addons_off;
    let delta = match (&user, changed) {
        // Their own account changed (perhaps their role): send everything.
        (Some(u), Some(keys)) if !keys.contains(&(EntityKind::User, u.id)) && !addons_changed => {
            inner.db.delta(&keys, audit_after.parse().unwrap_or(0), u)
        }
        _ => Delta::full(inner.db.view_for(user.as_ref())),
    };
    json(&SyncResult { outcome, delta })
}

/// How many safety copies are kept.
const SAFETY_COPIES_KEPT: usize = 5;

/// Write the whole data (a complete backup) to `safety-copies/` in the app
/// data folder before it is replaced.
fn safety_copy(dir: &Path, db: &Database) -> Result<PathBuf, String> {
    let folder = dir.join("safety-copies");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = folder.join(format!("jerp-before-{}.json", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")));
    let part = path.with_extension("json.part");
    fs::write(&part, serde_json::to_vec(db).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(&part, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Keep only the newest safety copies (`newest` was just written).
fn prune_safety_copies(newest: &Path) {
    let Some(entries) = newest.parent().and_then(|folder| fs::read_dir(folder).ok()) else { return };
    let mut old: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("jerp-before-") && n.ends_with(".json")))
        .collect();
    old.sort();
    let excess = old.len().saturating_sub(SAFETY_COPIES_KEPT);
    for p in old.into_iter().take(excess) {
        let _ = fs::remove_file(p);
    }
}

/// The Data Integrity Center's report (administrators and finance roles).
#[tauri::command(async)]
fn integrity(state: tauri::State<'_, AppData>) -> Result<String, String> {
    let db = {
        let g = state.lock()?;
        match user_of(&g.db, &g.session) {
            Some(u) if u.role == jerp_core::Role::Admin || u.role.can(Module::Finance) => g.db.clone(),
            _ => return Err("Only administrators and finance can run the integrity check".into()),
        }
    };
    // Checked on a copy, so the app stays usable meanwhile.
    json(&db.integrity_check(&now()))
}

/// The complete data as a backup file (administrators only, passwords included
/// so the backup can be restored).
#[tauri::command(async)]
fn export_backup(state: tauri::State<'_, AppData>) -> Result<String, String> {
    let g = state.lock()?;
    match user_of(&g.db, &g.session) {
        Some(u) if u.role.can(Module::Admin) => serde_json::to_string_pretty(&g.db).map_err(|e| e.to_string()),
        _ => Err("Only administrators can export a backup".into()),
    }
}

/// What happened at start-up (for example a company server that cannot be reached).
#[tauri::command]
fn startup_notice(state: tauri::State<'_, AppData>) -> String {
    state.notice.clone().unwrap_or_default()
}

/// Write an export (CSV, JSON backup) to the Downloads folder.
#[tauri::command(async)]
fn save_file(app: tauri::AppHandle, name: String, content: String) -> Result<String, String> {
    let dir = downloads(&app)?;
    let safe: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let file = if safe.is_empty() { "jerp-export.txt".to_string() } else { safe };
    let path = dir.join(file);
    fs::write(&path, content).map_err(|e| format!("Could not write file: {e}"))?;
    Ok(path.display().to_string())
}

/// Save the contents of a document to the Downloads folder, for whoever may
/// see its record. Returns where it was saved.
#[tauri::command(async)]
fn save_attachment(app: tauri::AppHandle, state: tauri::State<'_, AppData>, id: String) -> Result<String, String> {
    let (doc, bytes) = {
        let g = state.lock()?;
        let user = user_of(&g.db, &g.session).ok_or("Please sign in again")?;
        let doc: Attachment = id
            .trim()
            .parse::<Id>()
            .ok()
            .and_then(|id| g.db.get::<Attachment>(id))
            .cloned()
            .ok_or("This document no longer exists")?;
        if !g.db.may_see_document(&user, &doc) {
            return Err(format!("Your role ({}) cannot open this document", user.role));
        }
        let store = g.store.as_ref().ok_or("The company data could not be opened")?;
        let bytes = store
            .file(&doc.sha256)?
            .ok_or("The file of this document is not on this device. It may have come with a backup, which holds only the list of documents.")?;
        (doc, bytes)
    };
    let dir = downloads(&app)?;
    let name = Some(clean_name(&doc.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "document".into());
    // Never over an existing file: "cv (2).pdf".
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) => (stem.to_string(), format!(".{ext}")),
        None => (name.clone(), String::new()),
    };
    let mut path = dir.join(&name);
    let mut n = 2;
    while path.exists() && n < 1000 {
        path = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    fs::write(&path, bytes).map_err(|e| format!("Could not write file: {e}"))?;
    Ok(path.display().to_string())
}

/// The folder for files the user saves: Downloads, else Documents.
fn downloads(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .download_dir()
        .or_else(|_| app.path().document_dir())
        .or_else(|_| app.path().app_data_dir())
        .map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

// ───────────────────────── company server ─────────────────────────

/// Where the address of the company server is kept (absent: use local data).
fn server_file(dir: &Path) -> PathBuf {
    dir.join("server.txt")
}

/// A server address as typed by the user, e.g. `jerp.company.local:8080`.
fn parse_server(text: &str) -> Result<tauri::Url, String> {
    let t = text.trim();
    let bad = || "Enter the server address, for example http://jerp.company.local:8080".to_string();
    if t.is_empty() {
        return Err(bad());
    }
    let full = if t.contains("://") { t.to_string() } else { format!("http://{t}") };
    let mut url = tauri::Url::parse(&full).map_err(|_| bad())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(bad());
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// True when something answers at the server's address (a quick network check).
fn reachable(url: &tauri::Url) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else { return false };
    (host, port)
        .to_socket_addrs()
        .map(|addrs| addrs.into_iter().any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok()))
        .unwrap_or(false)
}

/// Show the server's web app in this window. It is told where the app's own
/// pages are, so it can offer a way back to this device's data.
fn open_server(win: &tauri::WebviewWindow, server: &tauri::Url) -> Result<(), String> {
    let mut target = server.clone();
    if let Ok(own) = win.url() {
        target.query_pairs_mut().append_pair("app", &own.origin().ascii_serialization());
    }
    win.navigate(target).map_err(|e| e.to_string())
}

/// The saved company server address, or an empty text.
#[tauri::command(async)]
fn server_address(state: tauri::State<'_, AppData>) -> String {
    fs::read_to_string(server_file(&state.dir)).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// Use a company server from now on (administrators only) and open it.
#[tauri::command(async)]
fn connect_server(window: tauri::WebviewWindow, state: tauri::State<'_, AppData>, address: String) -> Result<(), String> {
    {
        let g = state.lock()?;
        if !user_of(&g.db, &g.session).is_some_and(|u| u.role.can(Module::Admin)) {
            return Err("Only administrators can connect this app to a company server".into());
        }
    }
    let url = parse_server(&address)?;
    if !reachable(&url) {
        return Err(format!("JERP cannot reach {url}. Check the address and that the server is running."));
    }
    fs::write(server_file(&state.dir), url.as_str()).map_err(|e| format!("Could not save the address: {e}"))?;
    open_server(&window, &url)
}

/// Go back to this device's own data.
#[tauri::command(async)]
fn disconnect_server(state: tauri::State<'_, AppData>) -> Result<(), String> {
    match fs::remove_file(server_file(&state.dir)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Could not forget the server: {e}")),
        _ => Ok(()),
    }
}

#[tauri::command]
fn data_location(state: tauri::State<'_, AppData>) -> String {
    format!("Company database: {}", state.path.display())
}

/// Open the company database; a new one starts with the demo company.
fn open_store(path: &Path) -> Result<(Database, Store), String> {
    let mut store = Store::open(path).map_err(|e| format!("JERP cannot open its database {}. {e} Nothing was changed.", path.display()))?;
    if store.is_empty()? {
        let db = Database::demo(&now()[..10]);
        store.write(&db)?;
        return Ok((db, store));
    }
    let db = store.load().map_err(|e| {
        format!(
            "JERP cannot read its database {} ({e}). Nothing was changed. Close JERP and restore a backup, or contact support with this message.",
            path.display()
        )
    })?;
    Ok((db, store))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            fs::create_dir_all(&dir)?;
            let path = dir.join("jerp.sqlite");
            let mut notice = None;
            let (inner, blocked) = match open_store(&path) {
                Ok((db, store)) => (Inner { db, store: Some(store), session: None }, None),
                // Start without data; every command reports the problem.
                Err(e) => (Inner { db: Database::default(), store: None, session: None }, Some(e)),
            };
            // A company server is set: open it, or say why this device's data is shown.
            let saved = fs::read_to_string(server_file(&dir)).ok().filter(|s| !s.trim().is_empty());
            if let Some(url) = saved.and_then(|s| parse_server(&s).ok()) {
                let opened = reachable(&url)
                    && app.get_webview_window("main").is_some_and(|w| open_server(&w, &url).is_ok());
                if !opened {
                    notice = Some(format!(
                        "The company server {url} cannot be reached, so JERP opened this device's own data. It tries the server again next time."
                    ));
                }
            }
            app.manage(AppData { inner: Mutex::new(inner), path, dir, blocked, notice });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load,
            session,
            login,
            logout,
            execute,
            export_backup,
            integrity,
            startup_notice,
            save_file,
            save_attachment,
            data_location,
            server_address,
            connect_server,
            disconnect_server
        ])
        .run(tauri::generate_context!())
        .expect("error while running JERP");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("jerp-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn safety_copies_are_complete_and_only_the_newest_are_kept() {
        let dir = temp_dir("safety");
        let folder = dir.join("safety-copies");
        fs::create_dir_all(&folder).unwrap();
        for i in 0..SAFETY_COPIES_KEPT + 2 {
            fs::write(folder.join(format!("jerp-before-2020-01-0{i}_00-00-00.json")), "{}").unwrap();
        }
        fs::write(folder.join("notes.txt"), "kept").unwrap();
        let db = Database::demo("2026-12-14");
        let path = safety_copy(&dir, &db).unwrap();
        prune_safety_copies(&path);
        let back = Database::from_json(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back.record_count(), db.record_count());
        let copies = fs::read_dir(&folder).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("jerp-before-")).count();
        assert_eq!(copies, SAFETY_COPIES_KEPT);
        assert!(path.exists() && folder.join("notes.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_database_starts_with_the_demo_company_and_is_kept() {
        let d = temp_dir("start");
        let path = d.join("jerp.sqlite");
        let (db, store) = open_store(&path).unwrap();
        assert!(!db.customers.is_empty());

        // A second copy of the app must not work on the same data.
        let second = open_store(&path).err().expect("the database is in use");
        assert!(second.contains("already open"), "{second}");
        drop(store);

        let (again, _store) = open_store(&path).unwrap();
        assert_eq!(again.record_count(), db.record_count());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_damaged_database_is_refused_and_left_alone() {
        let d = temp_dir("damaged");
        let path = d.join("jerp.sqlite");
        fs::write(&path, "this is not a database, but it may hold something worth rescuing").unwrap();
        assert!(open_store(&path).is_err());
        assert!(fs::read_to_string(&path).unwrap().starts_with("this is not"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn server_addresses_are_normalized() {
        assert_eq!(parse_server("jerp.local:8080").unwrap().as_str(), "http://jerp.local:8080/");
        assert_eq!(parse_server(" https://erp.example.com/jerp?x=1 ").unwrap().as_str(), "https://erp.example.com/jerp/");
        assert!(parse_server("").is_err());
        assert!(parse_server("ftp://files.example.com").is_err());
    }
}
