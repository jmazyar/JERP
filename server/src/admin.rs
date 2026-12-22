//! The administration requests (`/api/admin_*` and `/api/integrity`): server
//! status, sessions, backups, notable events and the data integrity check.
//!
//! Slow work (files, compression, integrity checks) never runs while holding
//! the data: what is needed is copied under the read lock, then the lock is
//! let go and the work runs in `spawn_blocking`.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::Response;
use jerp_core::{Command, Envelope, Id, IntegrityReport, Module, Role, Severity, User, SCHEMA_VERSION};
use serde::Serialize;
use serde_json::{json as object, Value};
use sha2::{Digest, Sha256};

use crate::backup::{self, BackupInfo};
use crate::api::{json, reply, Failure};
use crate::commands::{detached, execute, ExecRequest, Executed, Reply};
use crate::{idempotency, metrics, now, setting, App};

/// How many events are kept.
const EVENTS: usize = 200;

#[derive(Clone, Serialize)]
pub struct Event {
    pub at: String,
    pub level: &'static str,
    pub message: String,
}

/// Notable events for administrators (never business data). Each is also logged.
#[derive(Default)]
pub struct Events(Mutex<VecDeque<Event>>);

impl Events {
    fn push(&self, level: &'static str, message: String) {
        if let Ok(mut e) = self.0.lock() {
            if e.len() == EVENTS {
                e.pop_front();
            }
            e.push_back(Event { at: now(), level, message });
        }
    }
    pub fn info(&self, message: impl Into<String>) {
        let m = message.into();
        tracing::info!(event = true, "{m}");
        self.push("INFO", m);
    }
    pub fn warn(&self, message: impl Into<String>) {
        let m = message.into();
        tracing::warn!(event = true, "{m}");
        self.push("WARN", m);
    }
    pub fn error(&self, message: impl Into<String>) {
        let m = message.into();
        tracing::error!(event = true, "{m}");
        self.push("ERROR", m);
    }
    /// Newest first.
    fn list(&self) -> Vec<Event> {
        self.0.lock().map(|e| e.iter().rev().cloned().collect()).unwrap_or_default()
    }
}

/// Critical, warning and info findings of a report.
pub fn counts(r: &IntegrityReport) -> [usize; 3] {
    [r.count(Severity::Critical), r.count(Severity::Warning), r.count(Severity::Info)]
}

/// Check a copy of the live data and remember the report. The copy is taken
/// under the read lock and checked outside it. `force: false` (the schedule)
/// reuses the latest report when nothing was saved since. `None` while in
/// maintenance.
pub async fn run_integrity(app: &App, force: bool) -> Option<IntegrityReport> {
    let (db, rev) = {
        let data = app.data.read().await;
        if data.broken.is_some() {
            return None;
        }
        if !force {
            let latest = app.integrity.lock().ok().and_then(|r| r.clone()).filter(|(at, _)| *at == data.rev);
            if let Some((_, report)) = latest {
                return Some(report);
            }
        }
        (data.db.clone(), data.rev)
    };
    let report = tokio::task::spawn_blocking(move || db.integrity_check(&now())).await.ok()?;
    let found = counts(&report);
    let before = app.integrity.lock().ok().and_then(|r| r.as_ref().map(|(_, r)| counts(r)));
    if found != [0, 0, 0] && before != Some(found) {
        let msg = format!("Integrity check: {} critical, {} warning, {} info findings", found[0], found[1], found[2]);
        if found[0] > 0 { app.events.error(msg) } else { app.events.warn(msg) }
    } else if found == [0, 0, 0] && before.is_some_and(|b| b != [0, 0, 0]) {
        app.events.info("Integrity check: no findings any more");
    }
    if let Ok(mut r) = app.integrity.lock() {
        *r = Some((rev, report.clone()));
    }
    Some(report)
}

/// How long the first scheduled check waits: copying a large company holds
/// the data for a moment, so not while everybody signs in.
const FIRST_CHECK: Duration = Duration::from_secs(5 * 60);
/// Between scheduled checks.
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);

/// Every 30 minutes (the first a few minutes after the start): the integrity
/// check, skipped when nothing was saved since the last one.
pub async fn integrity_task(app: App) {
    tokio::time::sleep(FIRST_CHECK).await;
    loop {
        run_integrity(&app, false).await;
        tokio::time::sleep(CHECK_EVERY).await;
    }
}

/// Check the data again a little later (after a restore or reading the data
/// back, when everybody signs in again and loads it).
pub fn check_soon(app: &App) {
    let app = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(60)).await;
        run_integrity(&app, true).await;
    });
}

/// Write an export of the live data (copied under the read lock). Also
/// returns the revision it holds.
async fn create_export(app: &App, note: &str) -> Result<(BackupInfo, u64), Failure> {
    let (db, rev) = {
        let data = app.data.read().await;
        if data.broken.is_some() {
            return Err((StatusCode::SERVICE_UNAVAILABLE, crate::MAINTENANCE.into()));
        }
        (data.db.clone(), data.rev)
    };
    let dir = app.backups.dir.clone();
    let note = note.to_string();
    let info = tokio::task::spawn_blocking(move || backup::write_export(&dir, &db, &note))
        .await
        .map_err(blocking_err)?
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok((info, rev))
}

/// The daily automatic export (`JERP_BACKUP_EXPORT_AT`), keeping the newest
/// `JERP_BACKUP_EXPORT_KEEP`.
pub async fn export_task(app: App) {
    let Some(at) = app.backups.export_at else { return };
    loop {
        let now = chrono::Local::now();
        let wait = (backup::next_run(at, now) - now).to_std().unwrap_or_default();
        tokio::time::sleep(wait).await;
        let _one = app.backup_ops.lock().await;
        match create_export(&app, backup::AUTOMATIC).await {
            Ok((b, _)) => {
                app.events.info(format!("Automatic backup written: {} ({} KB)", b.name, b.size / 1024));
                let (dir, keep) = (app.backups.dir.clone(), app.backups.keep);
                let deleted = tokio::task::spawn_blocking(move || backup::prune(&dir, keep)).await.unwrap_or(0);
                if deleted > 0 {
                    app.events.info(format!("Deleted {deleted} old automatic backup(s)"));
                }
            }
            Err((_, e)) => app.events.error(format!("Automatic backup failed: {e}")),
        }
        // Not twice in the same minute.
        tokio::time::sleep(Duration::from_secs(61)).await;
    }
}

fn arg(args: &Value, k: &str) -> String {
    args.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn blocking_err(e: tokio::task::JoinError) -> Failure {
    crate::api::crashed(e)
}

/// The short fingerprint of a session shown to administrators (never the token).
pub fn session_id(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// Settings shown in the status (never passwords, tokens or the database address).
fn settings(app: &App) -> Vec<Value> {
    let set = |k: &str| if setting(k, "").is_empty() { "not set" } else { "set" }.to_string();
    let b = &app.backups;
    let pairs = [
        ("JERP_MODE", setting("JERP_MODE", "production")),
        ("JERP_START", setting("JERP_START", "empty")),
        ("JERP_SESSION_MINUTES", setting("JERP_SESSION_MINUTES", "30")),
        ("JERP_SECURE_COOKIE", if app.cfg.secure_cookie { "1" } else { "0" }.to_string()),
        ("JERP_LISTEN", setting("JERP_LISTEN", "0.0.0.0:8080")),
        ("JERP_LOG", setting("JERP_LOG", "text")),
        ("JERP_MAX_REQUEST_MB", setting("JERP_MAX_REQUEST_MB", "256")),
        ("JERP_MAX_FILE_MB", (app.cfg.files.per_file / jerp_core::files::MB).to_string()),
        ("JERP_MAX_UPLOAD_MB", (app.cfg.files.per_request / jerp_core::files::MB).to_string()),
        ("JERP_METRICS_TOKEN", set("JERP_METRICS_TOKEN")),
        ("JERP_BACKUP_DIR", b.dir.display().to_string()),
        ("JERP_BACKUP_EXPORT_AT", b.export_at.map(|t| t.format("%H:%M").to_string()).unwrap_or_else(|| "off".into())),
        ("JERP_BACKUP_EXPORT_KEEP", b.keep.to_string()),
        ("TZ", setting("TZ", "UTC")),
        ("JERP_PUBLIC_URL", crate::reset::public_url().unwrap_or_else(|| "not set".into())),
        ("JERP_SMTP_HOST", setting("JERP_SMTP_HOST", "not set")),
        ("JERP_SMTP_PORT", app.mail.as_ref().map(|m| m.port.to_string()).unwrap_or_else(|| "-".into())),
        ("JERP_SMTP_USER", setting("JERP_SMTP_USER", "not set")),
        ("JERP_SMTP_PASSWORD", set("JERP_SMTP_PASSWORD")),
        ("JERP_SMTP_FROM", app.mail.as_ref().map(|m| m.from.clone()).unwrap_or_else(|| "not set".into())),
        ("JERP_SMTP_TLS", setting("JERP_SMTP_TLS", "starttls")),
    ];
    pairs.into_iter().map(|(name, value)| object!({ "name": name, "value": value })).collect()
}

/// `POST /api/admin_*` and `/api/integrity`.
pub async fn handle(app: &App, cmd: &str, args: &Value, token: Option<&str>, touch: bool) -> Response {
    let (result, rev, cookie) = run(app, cmd, args, token, touch).await;
    reply(result, rev, cookie)
}

async fn run(app: &App, cmd: &str, args: &Value, token: Option<&str>, touch: bool) -> (Result<String, Failure>, u64, Option<String>) {
    let (user, broken, rev) = {
        let data = app.data.read().await;
        (app.session_user(&data.db, token, touch), data.broken.clone(), data.rev)
    };
    let Some(user) = user else {
        return (Err((StatusCode::UNAUTHORIZED, "Please sign in again".into())), rev, None);
    };
    let allowed = match cmd {
        "integrity" => user.role.can(Module::Admin) || user.role.can(Module::Finance),
        _ => user.role == Role::Admin,
    };
    if !allowed {
        let msg = if cmd == "integrity" {
            "Only administrators and people with access to Finance can run the integrity check"
        } else {
            "Only administrators can manage the server"
        };
        return (Err((StatusCode::FORBIDDEN, msg.into())), rev, None);
    }
    // These need the live data to be known.
    if broken.is_some() && matches!(cmd, "integrity" | "admin_backup_create" | "admin_backup_restore") {
        return (Err((StatusCode::SERVICE_UNAVAILABLE, crate::MAINTENANCE.into())), rev, None);
    }
    let dir = app.backups.dir.clone();
    let result = match cmd {
        "admin_status" => status(app).await,
        "admin_sessions" => sessions(app, token).await,
        "admin_end_session" => {
            let id = arg(args, "id");
            let found = app.sessions.lock().ok().and_then(|s| s.keys().find(|t| !id.is_empty() && session_id(t) == id).cloned());
            match found.map(|t| app.drop_session(&t)) {
                Some(true) => {
                    app.events.info("An administrator ended a session");
                    Ok("1".into())
                }
                _ => Err((StatusCode::NOT_FOUND, "This session has already ended".into())),
            }
        }
        "admin_backups" => tokio::task::spawn_blocking(move || backup::list(&dir)).await.map_err(blocking_err).and_then(|l| json(&l)),
        "admin_backup_create" => {
            let note: String = arg(args, "note").trim().chars().take(200).collect();
            let note = if note.is_empty() { "Manual".to_string() } else { note };
            let _one = app.backup_ops.lock().await;
            match create_export(app, &note).await {
                Ok((b, _)) => {
                    app.events.info(format!("Backup written: {} ({} KB)", b.name, b.size / 1024));
                    json(&b)
                }
                Err((s, e)) => {
                    app.events.error(format!("Backup failed: {e}"));
                    Err((s, e))
                }
            }
        }
        "admin_backup_verify" => {
            let name = arg(args, "name");
            let n = name.clone();
            match tokio::task::spawn_blocking(move || backup::verify(&dir, &n)).await.map_err(blocking_err) {
                Ok(Ok((r, _))) => {
                    if r.ok {
                        app.events.info(format!("Backup verified: {name}: {}", r.message));
                    } else {
                        app.events.error(format!("Backup {name} cannot be read: {}", r.message));
                    }
                    json(&r)
                }
                Ok(Err(e)) => Err((StatusCode::NOT_FOUND, e)),
                Err(e) => Err(e),
            }
        }
        "admin_backup_download" => {
            let name = arg(args, "name");
            match tokio::task::spawn_blocking(move || backup::read_export(&dir, &name)).await.map_err(blocking_err) {
                Ok(Ok(text)) => Ok(text),
                Ok(Err(e)) if e == "Unknown backup" => Err((StatusCode::NOT_FOUND, e)),
                Ok(Err(e)) => Err((StatusCode::UNPROCESSABLE_ENTITY, e)),
                Err(e) => Err(e),
            }
        }
        "admin_backup_restore" => {
            // To its end even if the request is dropped, like every change.
            let (app, name, token) = (app.clone(), arg(args, "name"), token.map(str::to_string));
            return detached(async move { restore(&app, &name, token.as_deref()).await }).await.unwrap_or_else(|e| (Err(e), rev, None));
        }
        "admin_events" => json(&app.events.list()),
        // E-mail, daily jobs, API tokens, webhooks, two-factor sign-in.
        c if crate::console::handles(c) => crate::console::run(app, c, args, &user).await,
        // Single sign-on and provisioning.
        c if crate::sso::handles_admin(c) => crate::sso::admin(app, c, args, &user).await,
        "integrity" => match run_integrity(app, true).await {
            Some(r) => json(&r),
            None => Err((StatusCode::SERVICE_UNAVAILABLE, crate::MAINTENANCE.into())),
        },
        _ => Err((StatusCode::NOT_FOUND, "Unknown request".into())),
    };
    (result, rev, None)
}

async fn status(app: &App) -> Result<String, Failure> {
    let (rev, records, maintenance, reachable) = {
        let data = app.data.read().await;
        (data.rev, data.db.record_count(), data.broken.clone(), data.store.ping().await)
    };
    let idle = app.cfg.idle;
    let sessions = app.sessions.lock().map(|s| s.values().filter(|s| s.seen.elapsed() < idle).count()).unwrap_or(0);
    let dir = app.backups.dir.clone();
    let last_backup = tokio::task::spawn_blocking(move || backup::newest(&dir)).await.map_err(blocking_err)?.map(|(b, age)| {
        object!({ "name": b.name, "kind": b.kind, "at": b.at, "age_hours": (age as f64 / 360.0).round() / 10.0 })
    });
    let integrity = app.integrity.lock().ok().and_then(|r| {
        r.as_ref().map(|(_, r)| {
            let [critical, warning, info] = counts(r);
            object!({ "checked_at": r.checked_at, "critical": critical, "warning": warning, "info": info })
        })
    });
    let (mail_waiting, mail_failed) = app.side.mail_counts().await.unwrap_or((0, 0));
    let m = &app.metrics;
    let (ok, failed) = m.sign_ins();
    let (write_wait, read_wait) = (m.lock_wait_ms(metrics::Lock::Write), m.lock_wait_ms(metrics::Lock::Read));
    let body = object!({
        "version": env!("CARGO_PKG_VERSION"),
        "schema_version": SCHEMA_VERSION,
        "mode": if app.cfg.production { "production" } else { "development" },
        "started_at": app.started_at,
        "uptime_seconds": m.uptime_seconds(),
        "revision": rev,
        "records": records,
        "database": { "reachable": reachable, "maintenance": maintenance },
        "sessions": sessions,
        "commands": {
            "ok": m.count(metrics::Outcome::Ok),
            "conflict": m.count(metrics::Outcome::Conflict),
            "refused": m.count(metrics::Outcome::Refused),
            "failed": m.count(metrics::Outcome::Failed),
            "p95_ms": m.p95_ms(),
        },
        "lock_wait_ms": {
            "write": { "p95": write_wait.0, "max": write_wait.1 },
            "read": { "p95": read_wait.0, "max": read_wait.1 },
            "held": { "p95": m.lock_held_ms().0, "max": m.lock_held_ms().1 },
        },
        "sign_ins": { "ok": ok, "failed": failed },
        "last_backup": last_backup,
        "integrity": integrity,
        "mail": { "configured": app.mail_ready(), "waiting": mail_waiting, "failed": mail_failed },
        "settings": settings(app),
    });
    json(&body)
}

async fn sessions(app: &App, token: Option<&str>) -> Result<String, Failure> {
    let idle = app.cfg.idle;
    let list: Vec<(String, u64, u64, bool)> = app
        .sessions
        .lock()
        .map(|s| {
            s.iter()
                .filter(|(_, s)| s.seen.elapsed() < idle)
                .map(|(t, s)| (session_id(t), s.user, s.seen.elapsed().as_secs(), Some(t.as_str()) == token))
                .collect()
        })
        .unwrap_or_default();
    let data = app.data.read().await;
    let mut out: Vec<Value> = list
        .into_iter()
        .filter_map(|(id, uid, idle_seconds, current)| {
            let u = data.db.get::<User>(uid)?;
            Some(object!({
                "id": id, "user_id": uid, "username": u.username, "full_name": u.full_name,
                "role": u.role.to_string(), "idle_seconds": idle_seconds, "current": current,
            }))
        })
        .collect();
    drop(data);
    out.sort_by_key(|v| v["idle_seconds"].as_u64().unwrap_or(0));
    json(&out)
}

/// How often the safety export is written again when changes were saved
/// while it was being written.
const CHECKPOINT_TRIES: usize = 3;

/// The note of the safety backup written before `cmd`, when it replaces all
/// the data.
pub fn safety_note(cmd: &Command) -> Option<&'static str> {
    match cmd {
        Command::Import { .. } => Some(backup::BEFORE_IMPORT),
        Command::ResetDemo { .. } => Some(backup::BEFORE_DEMO),
        Command::ClearAll { .. } => Some(backup::BEFORE_START_FRESH),
        _ => None,
    }
}

/// Replace all the data: a restore from the Server console, or **Import
/// backup**, **Reset demo** or **Start fresh** in the app. Every way goes
/// through here, so each one gets the same safeguards:
///
/// - only an administrator (anybody else goes the normal way, where the
///   engine refuses);
/// - a safety export of the current data first, holding every change the
///   command replaces (written again when something was saved meanwhile);
///   when it cannot be written, nothing is replaced;
/// - then the command through the normal path: validation of the new data,
///   the audit log, revisions, and (for an import or the demo) everybody
///   signs in again.
///
/// Returns what [`execute`] returns, the revision after it, the user,
/// and the safety export.
pub(crate) async fn replace_all(app: &App, note: &str, token: Option<&str>, request: ExecRequest) -> (Executed, u64, Option<Id>, Option<BackupInfo>) {
    let label = request.env.cmd.label();
    let refused = |s: StatusCode, m: String, rev: u64| (Executed { result: Err((s, m)), label: label.clone(), cookie: None, changed: 0 }, rev, None, None);
    let _one = app.backup_ops.lock().await;
    let (is_admin, rev) = {
        let data = app.data.read().await;
        let user = app.session_user(&data.db, token, false);
        (user.is_some_and(|u| u.role == Role::Admin), data.rev)
    };
    let refused_anyway = app.cfg.production && matches!(request.env.cmd, Command::ResetDemo { .. });
    // A retry of a request that already ran is answered from its first run:
    // the data from before was saved then, and nothing is replaced again.
    let replay = !request.request_id.is_empty() && {
        let mut data = app.data.write().await;
        matches!(data.store.find_request(&request.request_id).await, Ok(Some(_)))
    };
    let dir = app.backups.dir.clone();
    // A copy of what is there now, in case this was a mistake.
    let mut checkpoint = None;
    let mut tries = 0;
    let mut data = loop {
        if !is_admin || refused_anyway || replay {
            break app.data.write().await;
        }
        let (written, at) = match create_export(app, note).await {
            Ok(b) => b,
            Err((s, e)) => {
                app.events.error(format!("{label} refused: the safety backup could not be written: {e}"));
                return refused(s, format!("Nothing was changed: the safety backup of the current data could not be written. {e}"), rev);
            }
        };
        let data = app.data.write().await;
        if data.rev == at {
            checkpoint = Some((written, at));
            break data;
        }
        drop(data);
        let stale = (dir.clone(), written.name);
        let _ = tokio::task::spawn_blocking(move || backup::remove_export(&stale.0, &stale.1)).await;
        tries += 1;
        if tries == CHECKPOINT_TRIES {
            app.events.error(format!("{label} refused: the data kept changing while the safety backup was written"));
            let msg = "Nothing was changed: the data kept changing while the safety backup was written. Try again when fewer people are working.";
            return refused(StatusCode::CONFLICT, msg.into(), rev);
        }
    };
    if data.broken.is_some() {
        return refused(StatusCode::SERVICE_UNAVAILABLE, crate::MAINTENANCE.into(), data.rev);
    }
    // Checked again while holding the data.
    let user = app.session_user(&data.db, token, true);
    let uid = user.as_ref().map(|u| u.id);
    let mut done = execute(app, &mut data, user, token, request).await;
    let rev = data.rev;
    // Certainly not replaced: refused, or taken back with nothing written.
    let untouched = done.result.is_err() && data.broken.is_none() && checkpoint.as_ref().is_some_and(|(_, at)| *at == rev);
    drop(data);
    let mut checkpoint = checkpoint.map(|(c, _)| c);
    match (&mut done.result, &checkpoint) {
        (Ok(reply), Some(c)) => {
            if note != backup::BEFORE_RESTORE {
                app.events.warn(format!("{label}: all data replaced; safety backup {}", c.name));
            }
            check_soon(app);
            let outcome = match reply {
                Reply::Full(r) => &mut r.outcome,
                Reply::Sync(r) => &mut r.outcome,
            };
            outcome.message = format!("{} The data from before was saved on the server as backup {} (Server console → Backups).", outcome.message.trim_end(), c.name);
        }
        // Not replaced after all: the safety copy is not needed. (When it is
        // unknown whether the change was saved, it is kept.)
        (Err(_), Some(c)) if untouched => {
            let stale = (dir, c.name.clone());
            let _ = tokio::task::spawn_blocking(move || backup::remove_export(&stale.0, &stale.1)).await;
            checkpoint = None;
        }
        _ => {}
    }
    (done, rev, uid, checkpoint)
}

/// Restore an export: check it in isolation, then replace the data with it
/// like an in-app import ([`replace_all`], which writes a safety export first).
async fn restore(app: &App, name: &str, token: Option<&str>) -> (Result<String, Failure>, u64, Option<String>) {
    let fail = |s: StatusCode, m: String| (Err((s, m)), 0, None);
    let (n, d) = (name.to_string(), app.backups.dir.clone());
    let (checked, db) = match tokio::task::spawn_blocking(move || backup::verify(&d, &n)).await {
        Ok(Ok((r, Some(db)))) => (r, db),
        Ok(Ok((r, None))) => {
            app.events.error(format!("Restore refused: backup {name}: {}", r.message));
            return fail(StatusCode::UNPROCESSABLE_ENTITY, format!("Nothing was restored. {}", r.message));
        }
        Ok(Err(e)) => return fail(StatusCode::NOT_FOUND, e),
        Err(e) => return (Err(blocking_err(e)), 0, None),
    };
    // The console asked the administrator to confirm this restore already,
    // and a safety backup is written first: posted books need no name typed.
    let confirm = match app.data.read().await.db.settings.company_name.trim() {
        "" => "DELETE".to_string(),
        name => name.to_string(),
    };
    let cmd = Command::Import { data: Box::new(db), confirm };
    let (cmd, hash) = match tokio::task::spawn_blocking(move || {
        let h = idempotency::command_hash(&cmd);
        (cmd, h)
    })
    .await
    {
        Ok(r) => r,
        Err(e) => return (Err(blocking_err(e)), 0, None),
    };
    let env = Envelope { user: String::new(), now: String::new(), cmd };
    let request = ExecRequest { env, rev: String::new(), request_id: uuid::Uuid::new_v4().to_string(), hash, since: None, files: Vec::new() };
    let (done, rev, _, checkpoint) = replace_all(app, backup::BEFORE_RESTORE, token, request).await;
    match (done.result, checkpoint) {
        (Ok(_), Some(checkpoint)) => {
            app.events.warn(format!(
                "Backup {name} restored ({} records, {} critical findings); safety backup {}; everybody signs in again",
                checked.records, checked.critical, checkpoint.name
            ));
            let message = format!(
                "Restored {name}: {} records, {} critical findings. Everybody has to sign in again.",
                checked.records, checked.critical
            );
            (json(&object!({ "message": message, "checkpoint": checkpoint.name })), rev, done.cookie)
        }
        (Ok(_), None) => (Err((StatusCode::FORBIDDEN, "Only administrators can manage the server".into())), rev, done.cookie),
        (Err((s, e)), _) => {
            app.events.error(format!("Restoring backup {name} failed: {e}"));
            (Err((s, e)), rev, done.cookie)
        }
    }
}

