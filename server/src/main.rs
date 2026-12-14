//! JERP company server: the web app for a whole team.
//!
//! It serves the web app and answers its requests. The data lives in
//! PostgreSQL; every command runs through `jerp-core`, the same engine as the
//! desktop app. Changes run one at a time, so two people can never write over
//! each other half-way, while reading runs side by side. Only the records a
//! command changed are written, in one transaction.
//!
//! * **Never shows unsaved data.** If saving fails, the command is taken back
//!   in memory. If the database cannot even say whether the change was saved,
//!   the server stops serving data (maintenance) until it can read the
//!   database again, which it retries every few seconds.
//! * **Sign-in** is checked here and kept in an HttpOnly cookie. A session ends
//!   after a period without use, when the password changes, and for everybody
//!   when a backup is restored or the demo data is loaded.
//! * **No lost updates.** Every change gets a revision number, stored with each
//!   record. Commands on an existing record (and company settings) must say
//!   which revision the screen showed; if someone else changed it since, the
//!   command is refused instead of overwriting their work.
//! * **No double bookings.** A command sent again with the same request id
//!   (after a lost connection) returns the first result instead of running twice.
//! * **One server per database** (PostgreSQL advisory lock).
//!
//! Settings (environment variables):
//!
//! | Variable | Meaning | Default |
//! |---|---|---|
//! | `DATABASE_URL` | PostgreSQL connection, e.g. `postgres://jerp:secret@db/jerp` | required |
//! | `JERP_MODE` | `production` or `development` (allows demo data and plain HTTP) | `production` |
//! | `JERP_ADMIN_PASSWORD` | Password of `admin` on the first start (required in production, 10+ characters) | |
//! | `JERP_START` | First start with `empty` (only an administrator) or `demo` data (development only) | `empty` |
//! | `JERP_SECURE_COOKIE` | `1`: the session cookie is sent over HTTPS only | `1` in production |
//! | `JERP_SESSION_MINUTES` | Sign out after this many minutes without use | `30` |
//! | `JERP_LISTEN` | Address and port to listen on | `0.0.0.0:8080` |
//! | `JERP_WEB_DIR` | Folder with the built web app | `dist` |
//! | `JERP_LOG` | `json` for JSON log lines | text |

mod pg;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use jerp_core::{Command, Ctx, Database, Envelope, ExecResult, Id, LoginResult, Module, Outcome, User, SCHEMA_VERSION};
use serde_json::Value;
use tokio::sync::RwLock;
use tower_http::services::{ServeDir, ServeFile};

const COOKIE: &str = "jerp_session";
const MAINTENANCE: &str =
    "JERP is paused because the company database cannot be reached. It continues by itself as soon as the database is back.";

/// The company data and its database.
struct Data {
    db: Database,
    store: pg::Store,
    /// Goes up with every change that was saved.
    rev: u64,
    /// The revision at which each record (and the settings) last changed.
    changed_at: pg::Revisions,
    /// Set when it is unknown whether the database holds what memory holds:
    /// nothing is served until the data has been read back.
    broken: Option<String>,
}

struct Session {
    user: Id,
    /// [`User::session_key`] at sign-in: the session ends when it changes.
    key: String,
    seen: Instant,
}

struct Config {
    secure_cookie: bool,
    idle: Duration,
}

#[derive(Clone)]
struct App {
    data: Arc<RwLock<Data>>,
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    cfg: Arc<Config>,
}

type Failure = (StatusCode, String);

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn setting(key: &str, default: &str) -> String {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| default.to_string())
}

fn settings_key() -> (String, Id) {
    ("Settings".to_string(), 0)
}

/// `jerp-server --ready`: exit 0 when the server on this machine is ready
/// (for container health checks; the image has no curl).
fn ready_check() -> ! {
    use std::io::{Read, Write};
    let port = setting("JERP_LISTEN", "0.0.0.0:8080").rsplit(':').next().unwrap_or("8080").to_string();
    let ok = std::net::TcpStream::connect(format!("127.0.0.1:{port}"))
        .and_then(|mut s| {
            s.set_read_timeout(Some(Duration::from_secs(4)))?;
            s.write_all(b"GET /health/ready HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
            let mut reply = String::new();
            s.read_to_string(&mut reply)?;
            Ok(reply.starts_with("HTTP/1.0 200") || reply.starts_with("HTTP/1.1 200"))
        })
        .unwrap_or(false);
    std::process::exit(if ok { 0 } else { 1 })
}

#[tokio::main]
async fn main() {
    if std::env::args().any(|a| a == "--ready") {
        ready_check();
    }
    let builder = tracing_subscriber::fmt().with_target(false).with_max_level(tracing::Level::INFO);
    if setting("JERP_LOG", "text") == "json" {
        builder.json().init();
    } else {
        builder.init();
    }
    if let Err(e) = run().await {
        tracing::error!("JERP server stopped: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let url = std::env::var("DATABASE_URL").map_err(|_| "Set DATABASE_URL, e.g. postgres://jerp:secret@db/jerp".to_string())?;
    let production = setting("JERP_MODE", "production") != "development";
    let cfg = Config {
        secure_cookie: setting("JERP_SECURE_COOKIE", if production { "1" } else { "0" }) == "1",
        idle: Duration::from_secs_f64(setting("JERP_SESSION_MINUTES", "30").parse::<f64>().unwrap_or(30.0).max(0.05) * 60.0),
    };
    if production && !cfg.secure_cookie {
        tracing::warn!("JERP_SECURE_COOKIE=0: sign-in cookies also travel over plain HTTP. Use HTTPS in production.");
    }
    let web = setting("JERP_WEB_DIR", "dist");
    let addr = setting("JERP_LISTEN", "0.0.0.0:8080");
    // Revisions are milliseconds since 1970 at least, so they keep rising across restarts.
    let clock = chrono::Utc::now().timestamp_millis().max(1) as u64;

    let mut store = pg::Store::open(&url).await?;
    let (db, changed_at) = if store.is_empty().await? {
        let today = now()[..10].to_string();
        let demo = setting("JERP_START", "empty") == "demo";
        if demo && production {
            return Err("Demo data is only for trying JERP out: set JERP_MODE=development to use JERP_START=demo".into());
        }
        let mut db = if demo { Database::demo(&today) } else { Database::fresh(&today) };
        match std::env::var("JERP_ADMIN_PASSWORD").ok().filter(|p| !p.is_empty()) {
            Some(p) if production && p.chars().count() < 10 => {
                return Err("JERP_ADMIN_PASSWORD must have at least 10 characters".into());
            }
            Some(p) => {
                let id = db.user_by_name("admin").map(|u| u.id).ok_or("The new company has no administrator")?;
                db.set_password(&Ctx::new("admin", &now()), id, &p)?;
            }
            None if production => {
                return Err("Set JERP_ADMIN_PASSWORD (at least 10 characters) for the first start of a new company database".into());
            }
            None => tracing::warn!("user 'admin' has the password 'admin' (development mode)"),
        }
        store.write(&db, clock, None).await?;
        tracing::info!("created a new company database");
        (db, pg::Revisions::new())
    } else {
        store.load().await?
    };
    if production && db.authenticate("admin", "admin").is_some() {
        return Err("The user 'admin' still has the password 'admin'. Start once with JERP_MODE=development, change the password, then restart.".into());
    }
    let rev = changed_at.values().copied().max().unwrap_or(0).max(store.committed_rev().await?).max(clock);

    let app = App {
        data: Arc::new(RwLock::new(Data { db, store, rev, changed_at, broken: None })),
        sessions: Arc::new(Mutex::new(HashMap::new())),
        cfg: Arc::new(cfg),
    };
    tokio::spawn(recover(app.clone()));
    let index = format!("{web}/index.html");
    let router = Router::new()
        .route("/api/{cmd}", post(api))
        .route("/health/live", get(|| async { "live" }))
        .route("/health/ready", get(ready))
        .route("/version", get(version))
        .with_state(app)
        .fallback_service(ServeDir::new(&web).fallback(ServeFile::new(index)));

    let listener = tokio::net::TcpListener::bind(&addr).await.map_err(|e| format!("Cannot listen on {addr}: {e}"))?;
    tracing::info!(mode = if production { "production" } else { "development" }, "JERP server is running on http://{addr}");
    axum::serve(listener, router).with_graceful_shutdown(shutdown()).await.map_err(|e| e.to_string())
}

/// Stop on Ctrl+C or when Docker stops the container.
async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("signal handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

/// In maintenance, read the data back from the database as soon as it answers.
async fn recover(app: App) {
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if app.data.read().await.broken.is_none() {
            continue;
        }
        let mut data = app.data.write().await;
        match data.store.load().await {
            Ok((db, revs)) => {
                let committed = data.store.committed_rev().await.unwrap_or(0);
                data.rev = data.rev.max(committed).max(revs.values().copied().max().unwrap_or(0));
                data.db = db;
                data.changed_at = revs;
                data.broken = None;
                tracing::info!("database is back; serving data again");
            }
            Err(e) => tracing::warn!("still waiting for the database: {e}"),
        }
    }
}

/// `GET /health/ready`: 200 when the data is served and the database answers.
async fn ready(State(app): State<App>) -> (StatusCode, &'static str) {
    let data = app.data.read().await;
    if data.broken.is_none() && data.store.ping().await {
        (StatusCode::OK, "ready")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "not ready")
    }
}

/// `GET /version`: the program and data format versions.
async fn version() -> impl IntoResponse {
    let body = serde_json::json!({ "version": env!("CARGO_PKG_VERSION"), "schema_version": SCHEMA_VERSION });
    ([(header::CONTENT_TYPE, "application/json")], body.to_string())
}

fn json<T: serde::Serialize + ?Sized>(v: &T) -> Result<String, Failure> {
    serde_json::to_string(v).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

fn without_secrets(mut u: User) -> User {
    u.password_hash.clear();
    u.salt.clear();
    u
}

fn session_token(h: &HeaderMap) -> Option<String> {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix("jerp_session=").map(str::to_string))
        .filter(|t| !t.is_empty())
}

fn clear_cookie() -> String {
    format!("{COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0")
}

impl App {
    /// The signed-in user of a session. `touch` marks real use, which keeps the
    /// session alive; background checks do not.
    fn session_user(&self, db: &Database, token: Option<&str>, touch: bool) -> Option<User> {
        let token = token?;
        let mut sessions = self.sessions.lock().ok()?;
        let s = sessions.get_mut(token)?;
        let user = db.get::<User>(s.user).filter(|u| u.active && u.session_key() == s.key).cloned();
        if s.seen.elapsed() >= self.cfg.idle || user.is_none() {
            sessions.remove(token);
            return None;
        }
        if touch {
            s.seen = Instant::now();
        }
        user
    }

    fn start_session(&self, user: &User) -> Option<String> {
        let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let mut sessions = self.sessions.lock().ok()?;
        let idle = self.cfg.idle;
        sessions.retain(|_, s| s.seen.elapsed() < idle);
        sessions.insert(token.clone(), Session { user: user.id, key: user.session_key(), seen: Instant::now() });
        let secure = if self.cfg.secure_cookie { "; Secure" } else { "" };
        Some(format!("{COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}{secure}", 12 * 3600))
    }

    fn end_session(&self, token: Option<&str>) {
        if let (Some(t), Ok(mut sessions)) = (token, self.sessions.lock()) {
            sessions.remove(t);
        }
    }

    /// Everybody signs in again (after a backup was restored, for example).
    fn end_all_sessions(&self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.clear();
        }
    }

    /// Keep a session valid after its own user changed their password.
    fn renew_session(&self, token: Option<&str>, user: &User) {
        if let (Some(t), Ok(mut sessions)) = (token, self.sessions.lock()) {
            if let Some(s) = sessions.get_mut(t).filter(|s| s.user == user.id) {
                s.key = user.session_key();
            }
        }
    }
}

/// `POST /api/<command>` with a JSON object of arguments. The same commands
/// as the desktop backend, so the web app talks to both the same way.
/// Every reply carries the data revision it describes (`x-jerp-rev`).
async fn api(State(app): State<App>, Path(cmd): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    // Only JSON requests: a form on another web site cannot send these.
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if !is_json {
        return reply(Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, "Expected JSON".into())), 0, None);
    }
    let args: Value = if body.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => return reply(Err((StatusCode::BAD_REQUEST, format!("Bad request: {e}"))), 0, None),
        }
    };
    let arg = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let token = session_token(&headers);
    if cmd == "health" {
        return reply(Ok("jerp".into()), 0, None); // lets the web app recognize the server
    }

    // Changes take the data exclusively; everything else only reads it.
    if cmd == "execute" {
        let started = Instant::now();
        let mut data = app.data.write().await;
        if data.broken.is_some() {
            return reply(Err((StatusCode::SERVICE_UNAVAILABLE, MAINTENANCE.into())), 0, None);
        }
        let user = app.session_user(&data.db, token.as_deref(), true);
        let uid = user.as_ref().map(|u| u.id);
        let (result, label, cookie) =
            execute(&app, &mut data, user, token.as_deref(), &arg("req"), &arg("rev"), &arg("request_id")).await;
        let status = result.as_ref().map(|_| 200).unwrap_or_else(|(s, _)| s.as_u16());
        tracing::info!(command = %label, user = uid, status, ms = started.elapsed().as_millis() as u64, request = %arg("request_id"), "command");
        return reply(result, data.rev, cookie);
    }
    let data = app.data.read().await;
    if data.broken.is_some() {
        return reply(Err((StatusCode::SERVICE_UNAVAILABLE, MAINTENANCE.into())), 0, None);
    }
    // Background checks ("rev", refreshing a screen) do not count as use.
    let touch = !matches!(cmd.as_str(), "rev" | "session") && arg("background") != "1";
    let user = app.session_user(&data.db, token.as_deref(), touch);
    let mut cookie = None;
    let mut failed_login = false;
    let result: Result<String, Failure> = match cmd.as_str() {
        // The revision, and whether this browser is still signed in.
        "rev" => Ok(format!("{}:{}", data.rev, user.is_some() as u8)),
        // Real use without a request (reading, scrolling): keeps the session alive.
        "touch" => Ok((user.is_some() as u8).to_string()),
        "load" => json(&data.db.view_for(user.as_ref())),
        "session" => json(&user.map(without_secrets)),
        "login" => match data.db.authenticate(arg("username").trim(), &arg("password")) {
            Some(u) => match app.start_session(&u) {
                Some(c) => {
                    cookie = Some(c);
                    tracing::info!(user = u.id, "signed in");
                    let view = data.db.view_for(Some(&u));
                    json(&LoginResult { user: without_secrets(u), db: view })
                }
                None => Err((StatusCode::INTERNAL_SERVER_ERROR, "Could not start a session".into())),
            },
            None => {
                failed_login = true;
                Err((StatusCode::UNAUTHORIZED, "Wrong username or password".into()))
            }
        },
        "logout" => {
            app.end_session(token.as_deref());
            cookie = Some(clear_cookie());
            json(&data.db.view_for(None))
        }
        "export_backup" => match &user {
            Some(u) if u.role.can(Module::Admin) => {
                serde_json::to_string_pretty(&data.db).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
            }
            _ => Err((StatusCode::FORBIDDEN, "Only administrators can export a backup".into())),
        },
        "startup_notice" => Ok(String::new()),
        "data_location" => Ok("Company server: a PostgreSQL database shared by your team".into()),
        _ => Err((StatusCode::NOT_FOUND, "Unknown request".into())),
    };
    let rev = data.rev;
    drop(data);
    if failed_login {
        tracing::warn!("failed sign-in");
        // Slow down password guessing (after releasing the data).
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    reply(result, rev, cookie)
}

/// Run one command. Returns the reply, the command's name for the log and a
/// cookie to set (when everybody has to sign in again).
async fn execute(
    app: &App,
    data: &mut Data,
    user: Option<User>,
    token: Option<&str>,
    req: &str,
    rev: &str,
    request_id: &str,
) -> (Result<String, Failure>, String, Option<String>) {
    let mut env: Envelope = match serde_json::from_str(req) {
        Ok(e) => e,
        Err(e) => return (Err((StatusCode::BAD_REQUEST, format!("Bad request: {e}"))), "?".into(), None),
    };
    let label = env.cmd.label();
    let view = |data: &Data, user: Option<&User>, outcome: Outcome| json(&ExecResult { outcome, db: data.db.view_for(user) });

    // The same request again (the reply to the first one was lost): answer it again.
    if !request_id.is_empty() {
        match data.store.find_request(request_id).await {
            Ok(Some((owner, outcome))) => {
                if Some(owner) != user.as_ref().map(|u| u.id) {
                    return (Err((StatusCode::CONFLICT, "This request belongs to another session".into())), label, None);
                }
                let outcome: Outcome = serde_json::from_str(&outcome).unwrap_or_default();
                tracing::info!(request = request_id, "repeated request answered from its first result");
                return (view(data, user.as_ref(), outcome), label, None);
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("cannot check the request id: {e}");
                let msg = "The company database cannot be reached right now. Nothing was changed; try again in a moment.";
                return (Err((StatusCode::SERVICE_UNAVAILABLE, msg.into())), label, None);
            }
        }
    }

    // Only the careers page works without signing in.
    if user.is_none() && !matches!(env.cmd, Command::Apply { .. }) {
        return (Err((StatusCode::UNAUTHORIZED, "Please sign in again".into())), label, None);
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
            return (Err((StatusCode::PRECONDITION_REQUIRED, "This screen is out of date. Reload the page and try again.".into())), label, None);
        };
        if data.changed_at.get(key).is_some_and(|r| *r > base) {
            let msg = "Someone else changed this after you opened it. Close it and open it again to see their changes, then try again.";
            return (Err((StatusCode::CONFLICT, msg.into())), label, None);
        }
    }

    let everyone_out = matches!(env.cmd, Command::Import { .. } | Command::ResetDemo);
    let own_password = matches!(&env.cmd, Command::SetPassword { user_id, .. } if Some(*user_id) == user.as_ref().map(|u| u.id));
    let settings_before = serde_json::to_string(&data.db.settings).unwrap_or_default();
    // The engine takes back a failed command itself.
    let (outcome, undo) = match data.db.execute_undoable(env) {
        Ok(r) => r,
        Err(e) => return (Err((StatusCode::BAD_REQUEST, e)), label, None),
    };
    let next = data.rev + 1;
    let outcome_json = serde_json::to_string(&outcome).unwrap_or_default();
    let request = match (&user, request_id.is_empty()) {
        (Some(u), false) => Some(pg::Request { id: request_id, user: u.id, outcome: &outcome_json }),
        _ => None,
    };
    match data.store.write(&data.db, next, request).await {
        Ok(Some(changed)) => {
            data.rev = next;
            data.changed_at.extend(changed.into_iter().map(|k| (k, next)));
            if serde_json::to_string(&data.db.settings).unwrap_or_default() != settings_before {
                data.changed_at.insert(settings_key(), next);
            }
        }
        Ok(None) => drop(undo),
        Err(e) => {
            tracing::error!("saving failed: {e}");
            // Was it saved after all (the connection broke during the commit)?
            match data.store.committed_rev().await {
                Ok(r) if r == next => match data.store.load().await {
                    Ok((db, revs)) => {
                        tracing::warn!("the change was saved although the commit reported an error");
                        data.db = db;
                        data.changed_at = revs;
                        data.rev = next;
                    }
                    Err(_) => {
                        data.broken = Some(MAINTENANCE.into());
                        return (Err((StatusCode::SERVICE_UNAVAILABLE, MAINTENANCE.into())), label, None);
                    }
                },
                Ok(_) => {
                    data.db.undo(undo);
                    let msg = format!("{e}. Your change was not saved; try again.");
                    return (Err((StatusCode::INTERNAL_SERVER_ERROR, msg)), label, None);
                }
                Err(_) => {
                    // Unknown whether it was saved: show nothing until the database answers again.
                    data.db.undo(undo);
                    data.broken = Some(MAINTENANCE.into());
                    let msg = "The company database stopped answering while saving. JERP pauses until it is back; then check whether your change is there.";
                    return (Err((StatusCode::SERVICE_UNAVAILABLE, msg.into())), label, None);
                }
            }
        }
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
    (view(data, me.as_ref(), outcome), label, cookie)
}

fn reply(result: Result<String, Failure>, rev: u64, cookie: Option<String>) -> Response {
    let mut r = match result {
        Ok(body) => (StatusCode::OK, [(header::CONTENT_TYPE, "application/json; charset=utf-8")], body).into_response(),
        Err((status, msg)) => (status, msg).into_response(),
    };
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(v) = HeaderValue::from_str(&rev.to_string()) {
        h.insert("x-jerp-rev", v);
    }
    if let Some(c) = cookie.and_then(|c| HeaderValue::from_str(&c).ok()) {
        h.insert(header::SET_COOKIE, c);
    }
    r
}
