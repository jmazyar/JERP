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
//!   when a backup is restored or the demo data is loaded. Sessions are kept
//!   in the database too, so a restart does not sign anybody out. Two-factor
//!   sign-in (authenticator apps, [`mfa`]) and password links by e-mail
//!   ([`reset`]) follow the company settings.
//! * **Other systems** use API tokens (`Authorization: Bearer jerp_…`, see
//!   [`tokens`]) on the same requests and on `GET /api/v1/<kind>[/<id>]`, and
//!   hear about changes through signed webhooks ([`webhooks`]).
//! * **E-mail** ([`mail`]): documents, daily notifications and password
//!   links go through a queue to the company's mail server.
//! * **Daily jobs** ([`scheduler`]): contract billing, depreciation, payment
//!   reminder proposals, candidate retention, MRP, maintenance plans and
//!   notification e-mails, each switched on in the company settings.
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
//! * **Documents** (CVs, certificates, contracts): the engine keeps what
//!   describes them; their contents are stored by fingerprint in the table
//!   `files`, written and deleted in the same transaction as the change that
//!   adds or releases them, and downloaded at `GET /files/<id>` by whoever may
//!   see the record. Job applications with their files go to `/api/apply`
//!   (signed out too, a limited number per address).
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
//! | `JERP_MAX_FILE_MB` | Largest document that can be uploaded (a CV, a scanned bill) | `10` |
//! | `JERP_MAX_UPLOAD_MB` | All documents of one request together (a job application) | `25` |
//! | `JERP_METRICS_TOKEN` | If set, `/metrics` needs `Authorization: Bearer <token>` | open |
//! | `JERP_BACKUP_DIR` | Folder of the backups (exports written here, database dumps listed) | `/app/backups` |
//! | `JERP_BACKUP_EXPORT_AT` | Daily automatic export at `HH:MM` (empty or `off`: none) | `02:30` |
//! | `JERP_BACKUP_EXPORT_KEEP` | How many automatic exports are kept | `14` |
//! | `JERP_SMTP_HOST` … `JERP_SMTP_TLS` | The mail server (see [`mail`]) | no e-mail |
//! | `JERP_PUBLIC_URL` | The address people open, for links in e-mails | `https://<JERP_DOMAIN>` |
//! | `JERP_OIDC_*`, `JERP_SSO_GROUP_ROLES`, `JERP_SCIM_*` | Single sign-on and provisioning (see [`sso`], [`scim`]) | off |

mod admin;
mod api;
mod backup;
mod commands;
mod console;
mod idempotency;
mod mail;
mod metrics;
mod mfa;
mod pg;
mod portal;
mod reset;
mod scheduler;
mod scim;
mod session;
mod side;
mod sso;
mod supplier_portal;
mod throttle;
mod tokens;
mod webhooks;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::Router;
use jerp_core::{Ctx, Database, Id, SCHEMA_VERSION};
use tokio::sync::RwLock;
use tower_http::compression::{CompressionLayer, CompressionLevel};
use tower_http::services::{ServeDir, ServeFile};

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
    /// The latest changes, oldest first: what a screen has to catch up on.
    recent: Vec<(u64, (String, Id))>,
    /// `recent` knows every change (and deletion) after this revision: a
    /// screen at least this new can be sent just the changes.
    floor: u64,
    /// Set when it is unknown whether the database holds what memory holds:
    /// nothing is served until the data has been read back.
    broken: Option<String>,
    /// A backup restore may have been saved just before the database stopped
    /// answering: sign everybody out once the data is read back.
    sign_out_on_recover: bool,
}

/// Most changes remembered in [`Data::recent`]. Screens refresh every few
/// seconds, so only one that was away for long needs all the data again.
const RECENT_CHANGES: usize = 100_000;

impl Data {
    /// Records `keys` were changed and saved as revision `rev`.
    fn saved(&mut self, keys: Vec<(String, Id)>, rev: u64) {
        self.rev = rev;
        self.recent.extend(keys.iter().map(|k| (rev, k.clone())));
        self.changed_at.extend(keys.into_iter().map(|k| (k, rev)));
        if self.recent.len() > RECENT_CHANGES {
            // Forget the older half, always whole revisions.
            self.floor = self.recent[self.recent.len() / 2].0;
            let known = self.changes_after(self.floor).len();
            self.recent.drain(..self.recent.len() - known);
        }
    }

    /// The changes after revision `since` (at least [`Data::floor`]).
    fn changes_after(&self, since: u64) -> &[(u64, (String, Id))] {
        &self.recent[self.recent.partition_point(|(rev, _)| *rev <= since)..]
    }

    /// Take the data as read from the database. Changes before `rev` are no
    /// longer known one by one, so screens older than it get everything, and
    /// settings opened before it count as changed by someone else.
    fn reloaded(&mut self, db: Database, revs: pg::Revisions, rev: u64) {
        self.rev = self.rev.max(rev).max(revs.values().copied().max().unwrap_or(0));
        self.db = db;
        self.changed_at = revs;
        self.recent.clear();
        self.floor = self.rev;
        self.changed_at.insert(settings_key(), self.rev);
    }
}

struct Config {
    production: bool,
    secure_cookie: bool,
    idle: Duration,
    /// Largest command an administrator may send (bytes).
    max_request: usize,
    /// How large uploaded documents may be.
    files: jerp_core::FileLimits,
}

#[derive(Clone)]
struct App {
    data: Arc<RwLock<Data>>,
    sessions: Arc<Mutex<HashMap<String, session::Session>>>,
    cfg: Arc<Config>,
    metrics: Arc<metrics::Metrics>,
    /// Notable events for administrators.
    events: Arc<admin::Events>,
    /// The latest integrity check and the revision it checked.
    integrity: Arc<Mutex<Option<(u64, jerp_core::IntegrityReport)>>>,
    /// Wrong passwords lately.
    throttle: Arc<throttle::Throttle>,
    /// Job applications lately, per address (they may carry files).
    applications: Arc<throttle::Applications>,
    /// Applications being received at the same time: each holds its files
    /// in memory for a moment.
    uploads: Arc<tokio::sync::Semaphore>,
    /// Reads the contents of documents for downloads, on a connection of its own.
    files: Arc<pg::FileReader>,
    /// Passwords checked at the same time: each takes a processor and about
    /// 20 MB for a moment.
    password_checks: Arc<tokio::sync::Semaphore>,
    /// Whole copies of the company being made and written out (sign-in,
    /// loading, a backup download): one per processor. Each takes a
    /// processor and as much memory as the data for a moment; without a
    /// limit, everybody signing in at nine would fill the memory and finish
    /// late together instead of one after the other.
    copies: Arc<tokio::sync::Semaphore>,
    backups: Arc<backup::Config>,
    /// One backup or restore at a time.
    backup_ops: Arc<tokio::sync::Mutex<()>>,
    started_at: String,
    /// The server's own tables (sessions, e-mail queue, tokens …).
    side: Arc<side::SideDb>,
    /// The mail server (`None`: no e-mail).
    mail: Option<Arc<mail::MailConfig>>,
    /// Wakes the e-mail worker when something was queued.
    mail_wake: Arc<tokio::sync::Notify>,
    /// Who signs in with a second factor.
    mfa_users: Arc<Mutex<HashSet<Id>>>,
    /// The API tokens that work, by hash.
    tokens: Arc<Mutex<HashMap<String, tokens::ApiToken>>>,
    /// The webhooks.
    hooks: Arc<Mutex<Vec<side::HookRow>>>,
    /// Wakes the webhook worker when a call was queued.
    hook_wake: Arc<tokio::sync::Notify>,
    /// Password links asked for lately, per address.
    resets: Arc<throttle::Applications>,
    /// Single sign-on (OpenID Connect) and provisioning (SCIM).
    sso: Arc<sso::Sso>,
    /// Customer portal links asked for lately, per staff member and customer.
    invitations: Arc<throttle::Invitations>,
}

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn setting(key: &str, default: &str) -> String {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| default.to_string())
}

/// `JERP_MAX_FILE_MB` and `JERP_MAX_UPLOAD_MB`.
fn file_limits() -> jerp_core::FileLimits {
    let mb = |key: &str, default: u64| setting(key, &default.to_string()).trim().parse::<u64>().ok().filter(|n| *n > 0).unwrap_or(default);
    let per_file = mb("JERP_MAX_FILE_MB", 10).saturating_mul(jerp_core::files::MB);
    let per_request = mb("JERP_MAX_UPLOAD_MB", 25).saturating_mul(jerp_core::files::MB).max(per_file);
    jerp_core::FileLimits { per_file, per_request }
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
        // Restoring a backup sends the whole company in one request.
        max_request: setting("JERP_MAX_REQUEST_MB", "256").parse::<usize>().unwrap_or(256).saturating_mul(1024 * 1024),
        files: file_limits(),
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
        store.write(&db, clock, None, None, pg::FileChanges::default()).await?;
        tracing::info!("created a new company database");
        (db, pg::Revisions::new())
    } else {
        store.load().await?
    };
    if production && db.authenticate("admin", "admin").is_some() {
        return Err("The user 'admin' still has the password 'admin'. Start once with JERP_MODE=development, change the password, then restart.".into());
    }
    let committed = store.committed_rev().await?.max(clock);
    // The server's own tables (after the one-server lock was taken).
    let side = side::SideDb::new(&url);
    side.init().await?;
    let mail_config = mail::MailConfig::from_env()?;
    // TLS for e-mail and webhooks.
    // The ring provider is deprecated only for lacking post-quantum key
    // exchange, which mail servers and webhook receivers do not need yet.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut data = Data { db: Database::default(), store, rev: 0, changed_at: pg::Revisions::new(), recent: Vec::new(), floor: 0, broken: None, sign_out_on_recover: false };
    data.reloaded(db, changed_at, committed);

    let app = App {
        data: Arc::new(RwLock::new(data)),
        sessions: Arc::new(Mutex::new(HashMap::new())),
        cfg: Arc::new(cfg),
        metrics: Arc::default(),
        events: Arc::default(),
        integrity: Arc::default(),
        throttle: Arc::default(),
        applications: Arc::default(),
        uploads: Arc::new(tokio::sync::Semaphore::new(4)),
        files: Arc::new(pg::FileReader::new(&url)),
        password_checks: Arc::new(tokio::sync::Semaphore::new(4)),
        copies: Arc::new(tokio::sync::Semaphore::new(std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).max(2))),
        backups: Arc::new(backup::Config::from_env()),
        backup_ops: Arc::default(),
        started_at: now(),
        side: Arc::new(side),
        mail: mail_config.map(Arc::new),
        mail_wake: Arc::default(),
        mfa_users: Arc::default(),
        tokens: Arc::default(),
        hooks: Arc::default(),
        hook_wake: Arc::default(),
        resets: Arc::default(),
        sso: Arc::new(sso::Sso::from_env(production)),
        invitations: Arc::default(),
    };
    app.events.info(format!("JERP server ({}) started", jerp_core::build_label()));
    match app.load_sessions().await {
        Ok(n) if n > 0 => tracing::info!("{n} session(s) continue from before the restart"),
        Ok(_) => {}
        Err(e) => app.events.warn(format!("Sessions from before the restart could not be read: {e}")),
    }
    app.load_tokens().await?;
    app.load_hooks().await?;
    app.sso.init(&app).await?;
    let with_mfa = app.side.mfa_users().await?;
    if let Ok(mut m) = app.mfa_users.lock() {
        m.extend(with_mfa);
    }
    match &app.mail {
        Some(m) => app.events.info(format!("E-mail goes through {}", m.describe())),
        None => tracing::info!("no mail server set up (JERP_SMTP_HOST): e-mail is off"),
    }
    tokio::spawn(mail::worker(app.clone()));
    tokio::spawn(webhooks::worker(app.clone()));
    tokio::spawn(scheduler::task(app.clone()));
    let dir = app.backups.dir.clone();
    if let Ok(Err(e)) = tokio::task::spawn_blocking(move || backup::check_writable(&dir)).await {
        app.events.warn(e);
    }
    tokio::spawn(recover(app.clone()));
    tokio::spawn(admin::export_task(app.clone()));
    tokio::spawn(admin::integrity_task(app.clone()));
    let index = format!("{web}/index.html");
    let router = Router::new()
        .route("/api/execute", post(api::execute_request))
        .route("/api/apply", post(api::apply_request))
        .route("/files/{id}", get(api::download))
        .route("/api/{cmd}", post(api::request).layer(DefaultBodyLimit::max(api::SMALL_REQUEST)))
        .route("/api/v1/{kind}", get(tokens::read_list))
        .route("/api/v1/{kind}/{id}", get(tokens::read_one))
        .route("/health/live", get(|| async { "live" }))
        .route("/health/ready", get(ready))
        .route("/version", get(version))
        .route("/metrics", get(metrics_page))
        .route("/sso/start", get(sso::start))
        .route("/sso/callback", get(sso::callback))
        .route("/scim/v2/{*path}", any(scim::handle))
        .with_state(app)
        // The web app's files are compressed once when the image is built (*.gz).
        .fallback_service(ServeDir::new(&web).precompressed_gzip().fallback(ServeFile::new(index).precompressed_gzip()))
        .layer(axum::middleware::from_fn(web_headers))
        // Browsers ask for gzip: the data and the web app travel a fraction of their size.
        .layer(CompressionLayer::new().quality(CompressionLevel::Fastest));

    let listener = tokio::net::TcpListener::bind(&addr).await.map_err(|e| format!("Cannot listen on {addr}: {e}"))?;
    tracing::info!(mode = if production { "production" } else { "development" }, "JERP server is running on http://{addr}");
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(shutdown()).await.map_err(|e| e.to_string())
}

/// How browsers may use and keep the replies.
///
/// - The web app's files are checked again before use (a 304 when unchanged).
///   Otherwise a browser keeps the old page for a while after an update and
///   asks for program files that are gone.
/// - A missing file is a 404, not the page every other address shows.
/// - No other site may show JERP in a frame.
async fn web_headers(request: Request, next: axum::middleware::Next) -> Response {
    let file = request.uri().path().rsplit('/').next().is_some_and(|name| name.contains('.') && !name.ends_with(".html"));
    let mut r = next.run(request).await;
    let page = r.headers().get(header::CONTENT_TYPE).is_some_and(|t| t.as_bytes().starts_with(b"text/html"));
    if file && page {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }
    let h = r.headers_mut();
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-cache"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    r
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

/// `GET /version`: when the program was built (there are no version
/// numbers) and the data format version.
async fn version() -> impl IntoResponse {
    let body = serde_json::json!({ "build": jerp_core::build_label(), "schema_version": SCHEMA_VERSION });
    ([(header::CONTENT_TYPE, "application/json")], body.to_string())
}
