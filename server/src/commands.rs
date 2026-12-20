//! Running a command (`/api/execute`): checked, run by the engine, saved to
//! the database, and taken back when it could not be saved.

use axum::http::StatusCode;
use jerp_core::files::{released_files, FileContent};
use jerp_core::{Command, Delta, EntityKind, Envelope, ExecResult, Id, Outcome, SyncResult, Undo, User};

use crate::api::{failure, Failure};
use crate::session::clear_cookie;
use crate::{enter_maintenance, idempotency, now, pg, settings_key, App, Data, MAINTENANCE};

const CHANGED_MEANWHILE: &str =
    "The company data changed in the database meanwhile. JERP reads it again; your change was not saved. Try again in a moment.";

/// The reply to a command: all the data, or only what changed.
pub enum Reply {
    Full(ExecResult),
    Sync(SyncResult),
}

/// The arguments of `/api/execute`.
pub struct ExecRequest {
    pub env: Envelope,
    /// The revision the screen was opened at.
    pub rev: String,
    /// Same id on every try of the same command.
    pub request_id: String,
    /// Fingerprint of the command ([`idempotency::command_hash`]).
    pub hash: String,
    /// The revision on screen and the newest audit entry there: reply with
    /// the changes since then instead of all the data.
    pub since: Option<(String, String)>,
    /// The contents of the documents the command adds, checked already.
    pub files: Vec<FileContent>,
}

/// The result of one command.
pub struct Executed {
    pub result: Result<Reply, Failure>,
    /// The command's name, for the log.
    pub label: String,
    /// A cookie to set (when everybody has to sign in again).
    pub cookie: Option<String>,
    /// How many records were written or deleted.
    pub changed: usize,
}

/// A command that ran and was saved (or answered from its first run).
struct Done {
    reply: Reply,
    cookie: Option<String>,
    changed: usize,
}

/// Run a change to its end in a task of its own. The request that started
/// it may be dropped at any time (the browser gave up, the connection
/// broke), and dropping a change halfway would leave memory changed but not
/// saved, without taking it back.
pub async fn detached<T: Send + 'static>(change: impl std::future::Future<Output = T> + Send + 'static) -> Result<T, Failure> {
    tokio::spawn(change).await.map_err(|e| failure(StatusCode::INTERNAL_SERVER_ERROR, format!("The change stopped unexpectedly: {e}")))
}

/// Run one command (holding the data exclusively).
pub async fn execute(app: &App, data: &mut Data, user: Option<User>, token: Option<&str>, r: ExecRequest) -> Executed {
    let label = r.env.cmd.label();
    match run_command(app, data, user, token, r).await {
        Ok(d) => Executed { result: Ok(d.reply), label, cookie: d.cookie, changed: d.changed },
        Err(e) => Executed { result: Err(e), label, cookie: None, changed: 0 },
    }
}

async fn run_command(app: &App, data: &mut Data, user: Option<User>, token: Option<&str>, r: ExecRequest) -> Result<Done, Failure> {
    let ExecRequest { mut env, rev, request_id, hash, since, files } = r;
    // The reply carries the data after the command: everything, or (when the
    // screen said which revision it shows) only what changed since.
    let view = |data: &Data, user: Option<&User>, outcome: Outcome| match &since {
        Some((since, audit_after)) => Reply::Sync(SyncResult { outcome, delta: changes(data, user, since, audit_after) }),
        None => Reply::Full(ExecResult { outcome, db: data.db.view_for(user) }),
    };

    // The same request again (the reply to the first one was lost): answer it again.
    if !request_id.is_empty() {
        if let Some(outcome) = first_run(app, data, user.as_ref(), &request_id, &hash).await? {
            return Ok(Done { reply: view(data, user.as_ref(), outcome), cookie: None, changed: 0 });
        }
    }
    // Only the careers page works without signing in.
    if user.is_none() && !matches!(env.cmd, Command::Apply { .. }) {
        return Err(failure(StatusCode::UNAUTHORIZED, "Please sign in again"));
    }
    // Money and stock: only with a request id, so a retry can never book twice.
    if request_id.is_empty() && idempotency::needs_request_id(&env.cmd) {
        return Err(failure(StatusCode::PRECONDITION_REQUIRED, "This change needs a request id; reload the page and try again"));
    }
    if app.cfg.production && matches!(env.cmd, Command::ResetDemo) {
        let msg = "Demo data cannot be loaded on a company server in production: it would replace your company's data.";
        return Err(failure(StatusCode::FORBIDDEN, msg));
    }
    // The user comes from the session and the time from the server, never from the request.
    env.user = user.as_ref().map(|u| u.username.clone()).unwrap_or_default();
    env.now = now();

    // Acting on an existing record (or the settings) needs the revision the screen showed.
    let key = env.cmd.target().map(|(k, id)| (k.to_string(), id)).or_else(|| {
        matches!(env.cmd, Command::UpdateSettings { .. }).then(settings_key)
    });
    if let Some(key) = &key {
        let Ok(base) = rev.parse::<u64>() else {
            return Err(failure(StatusCode::PRECONDITION_REQUIRED, "This screen is out of date. Reload the page and try again."));
        };
        if data.changed_at.get(key).is_some_and(|r| *r > base) {
            let msg = "Someone else changed this after you opened it. Close it and open it again to see their changes, then try again.";
            return Err(failure(StatusCode::CONFLICT, msg));
        }
    }

    let everyone_out = matches!(env.cmd, Command::Import { .. } | Command::ResetDemo);
    let own_password = matches!(&env.cmd, Command::SetPassword { user_id, .. } if Some(*user_id) == user.as_ref().map(|u| u.id));
    // The engine takes back a failed command itself.
    let (outcome, undo) = data.db.execute_undoable(env).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let settings_changed = data.db.settings != *undo.before().settings();
    // Contents no document uses any more go with the change (a candidate
    // anonymized, a record deleted); those of new documents come with it.
    let released = released_files(undo.before(), &data.db);
    let file_changes = pg::FileChanges { new: &files, released: &released };
    let next = data.rev + 1;
    let outcome_json = serde_json::to_string(&outcome).unwrap_or_default();
    let request = user
        .as_ref()
        .filter(|_| !request_id.is_empty())
        .map(|u| pg::Request { id: &request_id, user: u.id, hash: &hash, outcome: &outcome_json });
    let mut changed = 0;
    match data.store.write(&data.db, next, request, Some(undo.before()), file_changes).await {
        Ok(Some(keys)) => {
            changed = keys.len();
            data.saved(keys, next);
            if settings_changed {
                data.changed_at.insert(settings_key(), next);
            }
        }
        // Nothing to write (every command adds to the audit log, so this is rare).
        Ok(None) => {}
        Err(e) => save_failed(app, data, e, undo, next, everyone_out).await?,
    }

    let mut cookie = None;
    let me = if everyone_out {
        app.end_all_sessions();
        cookie = Some(clear_cookie());
        None
    } else {
        let me = user.and_then(|u| data.db.get::<User>(u.id).filter(|x| x.active).cloned());
        if let (true, Some(u)) = (own_password, &me) {
            app.renew_session(token, u);
        }
        me.filter(|_| own_password || app.session_user(&data.db, token, false).is_some())
    };
    Ok(Done { reply: view(data, me.as_ref(), outcome), cookie, changed })
}

/// The outcome of the first run of a repeated request (`None`: a new request).
async fn first_run(app: &App, data: &mut Data, user: Option<&User>, request_id: &str, hash: &str) -> Result<Option<Outcome>, Failure> {
    let found = data.store.find_request(request_id).await;
    // Connected again and the database holds other data: read it back first.
    if let Some(e) = data.store.diverged() {
        enter_maintenance(app, data, false, &e.to_string());
        return Err(failure(StatusCode::SERVICE_UNAVAILABLE, CHANGED_MEANWHILE));
    }
    let first = match found {
        Ok(Some(first)) => first,
        Ok(None) => return Ok(None),
        Err(e) => {
            tracing::warn!("cannot check the request id: {e}");
            let msg = "The company database cannot be reached right now. Nothing was changed; try again in a moment.";
            return Err(failure(StatusCode::SERVICE_UNAVAILABLE, msg));
        }
    };
    let Some(user) = user else {
        return Err(failure(StatusCode::UNAUTHORIZED, "Please sign in again"));
    };
    if first.user != user.id {
        return Err(failure(StatusCode::CONFLICT, "This request belongs to another session"));
    }
    if first.hash != hash {
        tracing::warn!(request = request_id, "request id reused for a different command");
        return Err(failure(StatusCode::CONFLICT, "This request id was already used for a different command"));
    }
    tracing::info!(request = request_id, "repeated request answered from its first result");
    app.metrics.replayed();
    Ok(Some(serde_json::from_str(&first.outcome).unwrap_or_default()))
}

/// Saving failed: find out whether it was saved after all. `Ok` when it was
/// (the data has been read back); else the command is taken back, and the
/// server pauses when it is unknown or the database holds other data.
async fn save_failed(app: &App, data: &mut Data, e: pg::SaveError, undo: Undo, next: u64, everyone_out: bool) -> Result<(), Failure> {
    let unavailable = |msg: &str| Err(failure(StatusCode::SERVICE_UNAVAILABLE, msg));
    let e = match e {
        // Nothing was written: the database holds newer data than memory.
        pg::SaveError::Diverged { .. } => {
            data.db.undo(undo);
            enter_maintenance(app, data, false, &e.to_string());
            return unavailable(CHANGED_MEANWHILE);
        }
        pg::SaveError::Failed(e) => e,
    };
    app.events.error(format!("Saving failed: {e}"));
    let expected = data.store.expected_rev();
    match data.store.committed_rev().await {
        // Saved after all (the connection broke during the commit).
        Ok(r) if r == next => match data.store.load().await {
            Ok((db, revs)) => {
                app.events.warn("The change was saved although the commit reported an error");
                data.reloaded(db, revs, next);
                Ok(())
            }
            Err(_) => {
                enter_maintenance(app, data, everyone_out, "the change was saved, but the data cannot be read back yet");
                unavailable(MAINTENANCE)
            }
        },
        Ok(r) if r == expected => {
            data.db.undo(undo);
            Err(failure(StatusCode::INTERNAL_SERVER_ERROR, format!("{e}. Your change was not saved; try again.")))
        }
        // Neither ours nor the last one: someone else wrote. Read it back.
        Ok(r) => {
            data.db.undo(undo);
            enter_maintenance(app, data, false, &format!("the database holds revision {r}, expected {expected}"));
            unavailable(CHANGED_MEANWHILE)
        }
        // Unknown whether it was saved: show nothing until the database answers again.
        Err(_) => {
            data.db.undo(undo);
            enter_maintenance(app, data, everyone_out, "the database stopped answering while saving");
            unavailable("The company database stopped answering while saving. JERP pauses until it is back; then check whether your change is there.")
        }
    }
}

/// What a screen showing revision `since` needs to be up to date: the
/// changes only, or everything when they are not known (too old, signed out).
pub fn changes(data: &Data, user: Option<&User>, since: &str, audit_after: &str) -> Delta {
    let since = since.parse::<u64>().ok().filter(|s| *s >= data.floor && *s <= data.rev);
    match (user, since) {
        // Their own account changed (perhaps their role): what they may see changed too.
        (Some(u), Some(since)) if data.changed_at.get(&("User".to_string(), u.id)).is_none_or(|r| *r <= since) => {
            let keys: Vec<(EntityKind, Id)> = data
                .changes_after(since)
                .iter()
                .filter_map(|(_, (kind, id))| EntityKind::parse(kind).map(|k| (k, *id)))
                .collect();
            data.db.delta(&keys, audit_after.parse().unwrap_or(0), u)
        }
        _ => Delta::full(data.db.view_for(user)),
    }
}
