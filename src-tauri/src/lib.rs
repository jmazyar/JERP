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

mod sqlite;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use jerp_core::{Database, Envelope, ExecResult, Id, LoginResult, Module, User};
use tauri::Manager;

use sqlite::Store;

/// The data in memory and the database it is saved to, behind one lock so
/// they can never get out of step.
struct Inner {
    db: Database,
    store: Option<Store>,
    /// The signed-in user's id (it survives a rename), held here and never
    /// taken from the user interface.
    session: Option<Id>,
}

struct AppData {
    inner: Mutex<Inner>,
    path: PathBuf,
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
fn user_of(db: &Database, id: Option<Id>) -> Option<User> {
    id.and_then(|i| db.get::<User>(i)).filter(|u| u.active).cloned()
}

fn without_secrets(mut u: User) -> User {
    u.password_hash.clear();
    u.salt.clear();
    u
}

fn json<T: serde::Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string(v).map_err(|e| e.to_string())
}

// `async` runs the commands on a worker thread, so saving never blocks the window.

/// The data the current session may see (the careers page when signed out).
#[tauri::command(async)]
fn load(state: tauri::State<'_, AppData>) -> Result<String, String> {
    let g = state.lock()?;
    let user = user_of(&g.db, g.session);
    json(&g.db.view_for(user.as_ref()))
}

/// The signed-in user, or `null`.
#[tauri::command(async)]
fn session(state: tauri::State<'_, AppData>) -> Result<String, String> {
    let g = state.lock()?;
    json(&user_of(&g.db, g.session).map(without_secrets))
}

/// Check the password here, in the backend, and start the session.
#[tauri::command(async)]
fn login(state: tauri::State<'_, AppData>, username: String, password: String) -> Result<String, String> {
    let mut g = state.lock()?;
    let user = g.db.authenticate(username.trim(), &password).ok_or("Wrong username or password")?;
    g.session = Some(user.id);
    let view = g.db.view_for(Some(&user));
    json(&LoginResult { user: without_secrets(user), db: view })
}

/// End the session; returns the signed-out (careers page) data.
#[tauri::command(async)]
fn logout(state: tauri::State<'_, AppData>) -> Result<String, String> {
    let mut g = state.lock()?;
    g.session = None;
    json(&g.db.view_for(None))
}

#[tauri::command(async)]
fn execute(state: tauri::State<'_, AppData>, req: String) -> Result<String, String> {
    let mut env: Envelope = serde_json::from_str(&req).map_err(|e| format!("Bad request: {e}"))?;
    env.now = now(); // the backend clock is authoritative
    let mut g = state.lock()?;
    let inner = &mut *g;
    // The user comes from the backend session, never from the request.
    env.user = user_of(&inner.db, inner.session).map(|u| u.username).unwrap_or_default();
    let backup = inner.db.clone();
    let outcome = inner.db.execute(env)?;
    if let Some(store) = inner.store.as_mut() {
        if let Err(e) = store.write(&inner.db) {
            inner.db = backup; // nothing was written: keep memory and disk in step
            return Err(e);
        }
    }
    let user = user_of(&inner.db, inner.session);
    json(&ExecResult { outcome, db: inner.db.view_for(user.as_ref()) })
}

/// The complete data as a backup file (administrators only, passwords included
/// so the backup can be restored).
#[tauri::command(async)]
fn export_backup(state: tauri::State<'_, AppData>) -> Result<String, String> {
    let g = state.lock()?;
    match user_of(&g.db, g.session) {
        Some(u) if u.role.can(Module::Admin) => serde_json::to_string_pretty(&g.db).map_err(|e| e.to_string()),
        _ => Err("Only administrators can export a backup".into()),
    }
}

/// What happened at start-up (for example a damaged file that was set aside).
#[tauri::command]
fn startup_notice(state: tauri::State<'_, AppData>) -> String {
    state.notice.clone().unwrap_or_default()
}

/// Write an export (CSV, JSON backup) to the Downloads folder.
#[tauri::command(async)]
fn save_file(app: tauri::AppHandle, name: String, content: String) -> Result<String, String> {
    let dir = app
        .path()
        .download_dir()
        .or_else(|_| app.path().document_dir())
        .or_else(|_| app.path().app_data_dir())
        .map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let safe: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let file = if safe.is_empty() { "jerp-export.txt".to_string() } else { safe };
    let path = dir.join(file);
    fs::write(&path, content).map_err(|e| format!("Could not write file: {e}"))?;
    Ok(path.display().to_string())
}

#[tauri::command]
fn data_location(state: tauri::State<'_, AppData>) -> String {
    format!("Company database: {}", state.path.display())
}

/// Read a JSON company file (the format before the database).
///
/// * Missing: start the demo company.
/// * Damaged or unreadable: move it aside, start the demo company and tell the user.
/// * Cannot be moved aside: refuse to start (`Err`), so it can never be overwritten.
fn open_json(path: &Path) -> Result<(Database, Option<String>, bool), String> {
    let today = now()[..10].to_string();
    let problem = match fs::read_to_string(path) {
        // from_json upgrades files written by older versions of JERP.
        Ok(text) => match Database::from_json(&text) {
            Ok(db) => return Ok((db, None, true)),
            Err(e) => e,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Database::demo(&today), None, false)),
        Err(e) => e.to_string(),
    };
    let aside = path.with_extension(format!("damaged-{}.json", now().replace(':', "-")));
    match fs::rename(path, &aside) {
        Ok(()) => Ok((
            Database::demo(&today),
            Some(format!(
                "Your company file could not be read ({problem}). It was kept as {} and JERP started with the demo company. Restore your latest backup under Data & backup.",
                aside.display()
            )),
            false,
        )),
        Err(e) => Err(format!(
            "JERP cannot read your company file {} ({problem}) and could not set it aside ({e}). Nothing was changed. Close JERP, copy the file somewhere safe, then remove it or replace it with a backup.",
            path.display()
        )),
    }
}

/// Open the company database. A first start moves the data of the old JSON
/// file (if any) into it and keeps the file as `jerp-data.json.migrated`.
fn open_store(db_path: &Path, legacy: &Path) -> Result<(Database, Store, Option<String>), String> {
    let mut store = Store::open(db_path).map_err(|e| {
        format!("JERP cannot open its database {} ({e}). Nothing was changed.", db_path.display())
    })?;
    if !store.is_empty()? {
        let db = store.load().map_err(|e| {
            format!(
                "JERP cannot read its database {} ({e}). Nothing was changed. Close JERP and restore a backup, or contact support with this message.",
                db_path.display()
            )
        })?;
        return Ok((db, store, None));
    }
    let (db, mut notice, from_file) = open_json(legacy)?;
    store.write(&db)?;
    if from_file {
        let kept = legacy.with_extension("json.migrated");
        if fs::rename(legacy, &kept).is_ok() {
            notice = Some(format!(
                "Your data now lives in a database for faster, safer saving. The old file was kept as {}.",
                kept.display()
            ));
        }
    }
    Ok((db, store, notice))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            fs::create_dir_all(&dir)?;
            let path = dir.join("jerp.sqlite");
            let legacy = dir.join("jerp-data.json");
            let (inner, notice, blocked) = match open_store(&path, &legacy) {
                Ok((db, store, notice)) => (Inner { db, store: Some(store), session: None }, notice, None),
                // Start without data; every command reports the problem.
                Err(e) => (Inner { db: Database::default(), store: None, session: None }, None, Some(e)),
            };
            app.manage(AppData { inner: Mutex::new(inner), path, blocked, notice });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load,
            session,
            login,
            logout,
            execute,
            export_backup,
            startup_notice,
            save_file,
            data_location
        ])
        .run(tauri::generate_context!())
        .expect("error while running JERP");
}
