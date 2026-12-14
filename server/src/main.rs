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
//!   (after a lost connection) returns the first result instead of running
//!   twice. The id is bound to its command (a fingerprint is stored with it):
//!   the same id with another command is refused (409). Commands that affect
//!   money or stock must carry a request id (428 without one).
//! * **Never writes over newer data.** After connecting to the database again,
//!   the stored revision is compared with the last one this server saved; if
//!   it differs, the data is read back (maintenance) before anything is written.
//! * **Administration** (`/api/admin_*`): status, sessions, backups (portable
//!   exports in `JERP_BACKUP_DIR`, daily and on demand, verified in isolation,
//!   restored after a safety export), events and the integrity check
//!   (`/api/integrity`, also every 30 minutes when the data changed).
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
//! | `JERP_MAX_REQUEST_MB` | Largest request, e.g. a backup being restored | `256` |
//! | `JERP_METRICS_TOKEN` | If set, `/metrics` needs `Authorization: Bearer <token>` | open |
//! | `JERP_BACKUP_DIR` | Folder of the backups (exports written here, database dumps listed) | `/app/backups` |
//! | `JERP_BACKUP_EXPORT_AT` | Daily automatic export at `HH:MM` (empty or `off`: none) | `02:30` |
//! | `JERP_BACKUP_EXPORT_KEEP` | How many automatic exports are kept | `14` |

mod admin;
mod backup;
mod idempotency;
mod metrics;
mod pg;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use jerp_core::{Command, Ctx, Database, Delta, EntityKind, Envelope, ExecResult, Id, LoginResult, Module, Outcome, SyncResult, Undo, User, SCHEMA_VERSION};
use serde_json::Value;
use tokio::sync::RwLock;
use tower_http::compression::{CompressionLayer, CompressionLevel};
use tower_http::services::{ServeDir, ServeFile};

const COOKIE: &str = "jerp_session";
const MAINTENANCE: &str =
    "JERP is paused because the company database cannot be reached. It continues by itself as soon as the database is back.";
const CHANGED_MEANWHILE: &str =
    "The company data changed in the database meanwhile. JERP reads it again; your change was not saved. Try again in a moment.";
/// Longest accepted request id (the web app sends UUIDs).
const MAX_REQUEST_ID: usize = 100;

/// The company data and its database.
struct Data {
    db: Database,
    store: pg::Store,
    /// Goes up with every change that was saved.
    rev: u64,
    /// The revision at which each record (and the settings) last changed.
    changed_at: pg::Revisions,
    /// `changed_at` knows every change (and deletion) after this revision:
    /// a screen at least this new can be sent just the changes.
    floor: u64,
    /// Set when it is unknown whether the database holds what memory holds:
    /// nothing is served until the data has been read back.
    broken: Option<String>,
    /// A backup restore may have been saved just before the database stopped
    /// answering: sign everybody out once the data is read back.
    sign_out_on_recover: bool,
}

impl Data {
    /// Take the data as read from the database. Changes before `rev` are no
    /// longer known one by one, so screens older than it get everything, and
    /// settings opened before it count as changed by someone else.
    fn reloaded(&mut self, db: Database, revs: pg::Revisions, rev: u64) {
        self.rev = self.rev.max(rev).max(revs.values().copied().max().unwrap_or(0));
        self.db = db;
        self.changed_at = revs;
        self.floor = self.rev;
        self.changed_at.insert(settings_key(), self.rev);
    }
}

struct Session {
    user: Id,
    /// [`User::session_key`] at sign-in: the session ends when it changes.
    key: String,
    seen: Instant,
}

struct Config {
    production: bool,
    secure_cookie: bool,
    idle: Duration,
}

#[derive(Clone)]
struct App {
    data: Arc<RwLock<Data>>,
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    cfg: Arc<Config>,
    metrics: Arc<metrics::Metrics>,
    /// Notable events for administrators.
    events: Arc<admin::Events>,
    /// The latest integrity check and the revision it checked.
    integrity: Arc<Mutex<Option<(u64, jerp_core::IntegrityReport)>>>,
    backups: Arc<backup::Config>,
    /// One backup or restore at a time.
    backup_ops: Arc<tokio::sync::Mutex<()>>,
    started_at: String,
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
        production,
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
        store.write(&db, clock, None, None).await?;
        tracing::info!("created a new company database");
        (db, pg::Revisions::new())
    } else {
        store.load().await?
    };
    if production && db.authenticate("admin", "admin").is_some() {
        return Err("The user 'admin' still has the password 'admin'. Start once with JERP_MODE=development, change the password, then restart.".into());
    }
    let committed = store.committed_rev().await?.max(clock);
    let mut data = Data { db: Database::default(), store, rev: 0, changed_at: pg::Revisions::new(), floor: 0, broken: None, sign_out_on_recover: false };
    data.reloaded(db, changed_at, committed);

    let app = App {
        data: Arc::new(RwLock::new(data)),
        sessions: Arc::new(Mutex::new(HashMap::new())),
        cfg: Arc::new(cfg),
        metrics: Arc::default(),
        events: Arc::default(),
        integrity: Arc::default(),
        backups: Arc::new(backup::Config::from_env()),
        backup_ops: Arc::default(),
        started_at: now(),
    };
    app.events.info(format!("JERP server {} started", env!("CARGO_PKG_VERSION")));
    let dir = app.backups.dir.clone();
    if let Ok(Err(e)) = tokio::task::spawn_blocking(move || backup::check_writable(&dir)).await {
        app.events.warn(e);
    }
    tokio::spawn(recover(app.clone()));
    tokio::spawn(admin::export_task(app.clone()));
    tokio::spawn(admin::integrity_task(app.clone()));
    let index = format!("{web}/index.html");
    // Restoring a backup sends the whole company in one request.
    let max_request = setting("JERP_MAX_REQUEST_MB", "256").parse::<usize>().unwrap_or(256) * 1024 * 1024;
    let router = Router::new()
        // Only commands can be large (a backup being restored); other requests are small.
        .route("/api/execute", post(api_execute).layer(DefaultBodyLimit::max(max_request)))
        .route("/api/{cmd}", post(api).layer(DefaultBodyLimit::max(1024 * 1024)))
        .route("/health/live", get(|| async { "live" }))
        .route("/health/ready", get(ready))
        .route("/version", get(version))
        .route("/metrics", get(metrics_page))
        .with_state(app)
        // The web app's files are compressed once when the image is built (*.gz).
        .fallback_service(ServeDir::new(&web).precompressed_gzip().fallback(ServeFile::new(index).precompressed_gzip()))
        // Browsers ask for gzip: the data and the web app travel a fraction of their size.
        .layer(CompressionLayer::new().quality(CompressionLevel::Fastest));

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
/// When the connection was lost, connect again and check that the database
/// still holds what this server saved last (else read it back first).
/// Also forgets old request ids now and then.
async fn recover(app: App) {
    let mut pruned = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let (broken, check) = {
            let data = app.data.read().await;
            (data.broken.is_some(), data.store.needs_reconnect() || data.store.diverged().is_some())
        };
        if broken {
            reload(&app).await;
        } else if check {
            let mut data = app.data.write().await;
            if data.broken.is_none() && data.store.needs_reconnect() {
                match data.store.reconnect_if_needed().await {
                    Ok(()) => tracing::info!("connected to the database again"),
                    Err(e) => tracing::warn!("cannot connect to the database: {e}"),
                }
            }
            if let (None, Some(e)) = (&data.broken, data.store.diverged()) {
                enter_maintenance(&app, &mut data, false, &e.to_string());
            }
        } else if pruned.elapsed() > Duration::from_secs(3600) {
            pruned = Instant::now();
            app.data.write().await.store.prune_requests().await;
        }
    }
}

/// Read the data back from the database and serve it again.
async fn reload(app: &App) {
    let mut data = app.data.write().await;
    match data.store.load().await {
        Ok((db, revs)) => {
            let committed = data.store.committed_rev().await.unwrap_or(0);
            data.reloaded(db, revs, committed);
            data.broken = None;
            if std::mem::take(&mut data.sign_out_on_recover) {
                app.end_all_sessions();
            }
            drop(data);
            app.events.info("The data was read back from the database; serving data again");
            admin::check_soon(app);
        }
        Err(e) => tracing::warn!("still waiting for the database: {e}"),
    }
}

/// Stop serving data until it has been read back from the database.
fn enter_maintenance(app: &App, data: &mut Data, everyone_out: bool, why: &str) {
    data.broken = Some(MAINTENANCE.into());
    data.sign_out_on_recover |= everyone_out;
    app.metrics.maintenance();
    app.events.error(format!("Maintenance: {why}"));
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

/// `GET /metrics`: counts for monitoring (Prometheus text format).
async fn metrics_page(State(app): State<App>, headers: HeaderMap) -> Response {
    let token = setting("JERP_METRICS_TOKEN", "");
    if !token.is_empty() {
        let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
        if given != Some(token.as_str()) {
            return (StatusCode::UNAUTHORIZED, "Send Authorization: Bearer <JERP_METRICS_TOKEN>").into_response();
        }
    }
    let idle = app.cfg.idle;
    let sessions = app.sessions.lock().map(|s| s.values().filter(|s| s.seen.elapsed() < idle).count()).unwrap_or(0);
    let dir = app.backups.dir.clone();
    let last_backup_age = tokio::task::spawn_blocking(move || backup::newest(&dir)).await.ok().flatten().map(|(_, age)| age);
    let integrity = app.integrity.lock().ok().and_then(|r| r.as_ref().map(|(_, r)| admin::counts(r)));
    let gauges = {
        let data = app.data.read().await;
        metrics::Gauges {
            up: data.broken.is_none(),
            database_reachable: data.store.ping().await,
            sessions,
            records: data.db.record_count(),
            revision: data.rev,
            integrity,
            last_backup_age,
        }
    };
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], app.metrics.render(&gauges)).into_response()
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
async fn api_execute(state: State<App>, headers: HeaderMap, body: Bytes) -> Response {
    api(state, Path("execute".to_string()), headers, body).await
}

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
    if cmd.starts_with("admin_") || cmd == "integrity" {
        let touch = arg("background") != "1";
        return admin::handle(&app, &cmd, &args, token.as_deref(), touch).await;
    }

    // Changes take the data exclusively; everything else only reads it.
    if cmd == "execute" {
        let started = Instant::now();
        let request_id = arg("request_id");
        if request_id.len() > MAX_REQUEST_ID {
            return reply(Err((StatusCode::BAD_REQUEST, "Bad request: the request id is too long".into())), 0, None);
        }
        // Read the command before taking the data (a restored backup can be large).
        let req = arg("req");
        let parsed = tokio::task::spawn_blocking(move || {
            serde_json::from_str::<Envelope>(&req).map(|env| {
                let hash = idempotency::command_hash(&env.cmd);
                (env, hash)
            })
        });
        let (env, hash) = match parsed.await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => return reply(Err((StatusCode::BAD_REQUEST, format!("Bad request: {e}"))), 0, None),
            Err(e) => return reply(Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())), 0, None),
        };
        let since = args.get("since").is_some().then(|| (arg("since"), arg("audit_after")));
        let request = ExecRequest { env, rev: arg("rev"), request_id: request_id.clone(), hash, since };
        let mut data = app.data.write().await;
        if data.broken.is_some() {
            return reply(Err((StatusCode::SERVICE_UNAVAILABLE, MAINTENANCE.into())), 0, None);
        }
        let user = app.session_user(&data.db, token.as_deref(), true);
        let uid = user.as_ref().map(|u| u.id);
        let Executed { result, label, cookie, changed } = execute(&app, &mut data, user, token.as_deref(), request).await;
        let rev = data.rev;
        drop(data);
        // Written out as JSON after letting go of the data.
        let result = match result {
            Ok(r) => tokio::task::spawn_blocking(move || match r {
                Reply::Full(r) => json(&r),
                Reply::Sync(r) => json(&r),
            })
            .await
            .unwrap_or_else(|e| Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))),
            Err(e) => Err(e),
        };
        let status = result.as_ref().map(|_| 200).unwrap_or_else(|(s, _)| s.as_u16());
        let ms = started.elapsed().as_millis() as u64;
        app.metrics.command(metrics::Outcome::of(status), ms);
        tracing::info!(command = %label, user = uid, status, ms, rev, records = changed, request = %request_id, "command");
        return reply(result, rev, cookie);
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
    // Large replies are copied while holding the data and written out as
    // JSON after letting go of it, so that saving does not wait for them.
    let result: Body = match cmd.as_str() {
        "load" => Body::View(data.db.view_for(user.as_ref())),
        "login" => match data.db.authenticate(arg("username").trim(), &arg("password")) {
            Some(u) => match app.start_session(&u) {
                Some(c) => {
                    cookie = Some(c);
                    tracing::info!(user = u.id, "signed in");
                    app.metrics.sign_in(true);
                    let db = data.db.view_for(Some(&u));
                    Body::Login(Box::new(LoginResult { user: without_secrets(u), db }))
                }
                None => Body::Text(Err((StatusCode::INTERNAL_SERVER_ERROR, "Could not start a session".into()))),
            },
            None => {
                failed_login = true;
                Body::Text(Err((StatusCode::UNAUTHORIZED, "Wrong username or password".into())))
            }
        },
        // What changed since the revision on screen (a refresh).
        "changes" => Body::Delta(Box::new(changes(&data, user.as_ref(), &arg("since"), &arg("audit_after")))),
        "export_backup" => match &user {
            Some(u) if u.role.can(Module::Admin) => Body::Backup(data.db.clone()),
            _ => Body::Text(Err((StatusCode::FORBIDDEN, "Only administrators can export a backup".into()))),
        },
        _ => Body::Text(small_reply(&app, &data, &cmd, user, token.as_deref(), &mut cookie)),
    };
    let rev = data.rev;
    drop(data);
    if failed_login {
        app.events.warn("A sign-in failed (wrong username or password)");
        app.metrics.sign_in(false);
        // Slow down password guessing (after releasing the data).
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let result = match result {
        Body::Text(r) => r,
        big => tokio::task::spawn_blocking(move || match big {
            Body::View(db) => json(&db),
            Body::Login(l) => json(&*l),
            Body::Delta(d) => json(&*d),
            Body::Backup(db) => serde_json::to_string_pretty(&db).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
            Body::Text(_) => unreachable!("answered above"),
        })
        .await
        .unwrap_or_else(|e| Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))),
    };
    reply(result, rev, cookie)
}

/// A reply to `/api/...`: ready, or data still to be written out as JSON.
enum Body {
    Text(Result<String, Failure>),
    View(Database),
    Login(Box<LoginResult>),
    Delta(Box<Delta>),
    Backup(Database),
}

/// The reply to a command: all the data, or only what changed.
enum Reply {
    Full(ExecResult),
    Sync(SyncResult),
}

/// The requests with short replies.
fn small_reply(
    app: &App,
    data: &Data,
    cmd: &str,
    user: Option<User>,
    token: Option<&str>,
    cookie: &mut Option<String>,
) -> Result<String, Failure> {
    match cmd {
        // The revision, and whether this browser is still signed in.
        "rev" => Ok(format!("{}:{}", data.rev, user.is_some() as u8)),
        // Real use without a request (reading, scrolling): keeps the session alive.
        "touch" => Ok((user.is_some() as u8).to_string()),
        "session" => json(&user.map(without_secrets)),
        "logout" => {
            app.end_session(token);
            *cookie = Some(clear_cookie());
            json(&data.db.view_for(None))
        }
        "startup_notice" => Ok(String::new()),
        "data_location" => Ok("Company server: a PostgreSQL database shared by your team".into()),
        _ => Err((StatusCode::NOT_FOUND, "Unknown request".into())),
    }
}

/// The arguments of `/api/execute`.
struct ExecRequest {
    env: Envelope,
    /// The revision the screen was opened at.
    rev: String,
    /// Same id on every try of the same command.
    request_id: String,
    /// Fingerprint of the command ([`idempotency::command_hash`]).
    hash: String,
    /// The revision on screen and the newest audit entry there: reply with
    /// the changes since then instead of all the data.
    since: Option<(String, String)>,
}

/// The result of one command.
struct Executed {
    result: Result<Reply, Failure>,
    /// The command's name, for the log.
    label: String,
    /// A cookie to set (when everybody has to sign in again).
    cookie: Option<String>,
    /// How many records were written or deleted.
    changed: usize,
}

/// A command that ran and was saved (or answered from its first run).
struct Done {
    reply: Reply,
    cookie: Option<String>,
    changed: usize,
}

fn failure(status: StatusCode, msg: impl Into<String>) -> Failure {
    (status, msg.into())
}

/// Run one command (holding the data exclusively).
async fn execute(app: &App, data: &mut Data, user: Option<User>, token: Option<&str>, r: ExecRequest) -> Executed {
    let label = r.env.cmd.label();
    match run_command(app, data, user, token, r).await {
        Ok(d) => Executed { result: Ok(d.reply), label, cookie: d.cookie, changed: d.changed },
        Err(e) => Executed { result: Err(e), label, cookie: None, changed: 0 },
    }
}

async fn run_command(app: &App, data: &mut Data, user: Option<User>, token: Option<&str>, r: ExecRequest) -> Result<Done, Failure> {
    let ExecRequest { mut env, rev, request_id, hash, since } = r;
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
    let settings_changed = data.db.settings != undo.before().settings;
    let next = data.rev + 1;
    let outcome_json = serde_json::to_string(&outcome).unwrap_or_default();
    let request = user
        .as_ref()
        .filter(|_| !request_id.is_empty())
        .map(|u| pg::Request { id: &request_id, user: u.id, hash: &hash, outcome: &outcome_json });
    let mut changed = 0;
    match data.store.write(&data.db, next, request, Some(undo.before())).await {
        Ok(Some(keys)) => {
            changed = keys.len();
            data.rev = next;
            data.changed_at.extend(keys.into_iter().map(|k| (k, next)));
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
    // Requests remembered by older versions have no fingerprint.
    if !first.hash.is_empty() && first.hash != hash {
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
fn changes(data: &Data, user: Option<&User>, since: &str, audit_after: &str) -> Delta {
    let since = since.parse::<u64>().ok().filter(|s| *s >= data.floor && *s <= data.rev);
    match (user, since) {
        // Their own account changed (perhaps their role): what they may see changed too.
        (Some(u), Some(since)) if data.changed_at.get(&("User".to_string(), u.id)).is_none_or(|r| *r <= since) => {
            let keys: Vec<(EntityKind, Id)> = data
                .changed_at
                .iter()
                .filter(|(_, rev)| **rev > since)
                .filter_map(|((kind, id), _)| EntityKind::parse(kind).map(|k| (k, *id)))
                .collect();
            data.db.delta(&keys, audit_after.parse().unwrap_or(0), u)
        }
        _ => Delta::full(data.db.view_for(user)),
    }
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
