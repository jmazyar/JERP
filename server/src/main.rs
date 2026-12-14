//! JERP company server: the web app for a whole team.
//!
//! It serves the web app and answers its requests. The data lives in
//! PostgreSQL; every command runs through `jerp-core`, the same engine as the
//! desktop app, one at a time, so two people can never write over each other
//! half-way. Only the records a command changed are written, in one
//! transaction; if that fails the change is undone in memory too.
//!
//! * Sign-in is checked here and kept in an HttpOnly cookie; each user gets
//!   only the data their role may see.
//! * Every change gets a revision number. A form sends the revision it was
//!   opened at, and saving is refused when someone else changed that record
//!   since, instead of silently overwriting their work.
//!
//! Settings (environment variables):
//!
//! | Variable | Meaning | Default |
//! |---|---|---|
//! | `DATABASE_URL` | PostgreSQL connection, e.g. `postgres://jerp:secret@db/jerp` | required |
//! | `JERP_LISTEN` | Address and port to listen on | `0.0.0.0:8080` |
//! | `JERP_WEB_DIR` | Folder with the built web app | `dist` |
//! | `JERP_START` | First start with `empty` (only an administrator) or `demo` data | `empty` |
//! | `JERP_ADMIN_PASSWORD` | Password of `admin` on the first start | `admin` |
//! | `JERP_SECURE_COOKIE` | `1` when users reach the server over HTTPS | off |

mod pg;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use jerp_core::{Command, Ctx, Database, Envelope, ExecResult, Id, LoginResult, Module, User};
use serde_json::Value;
use tokio::sync::Mutex;
use tower_http::services::{ServeDir, ServeFile};

const COOKIE: &str = "jerp_session";
/// Sessions end after this long without any request.
const IDLE: Duration = Duration::from_secs(12 * 3600);

struct Inner {
    db: Database,
    store: pg::Store,
    /// Session token → user id and last request.
    sessions: HashMap<String, (Id, Instant)>,
    /// Goes up with every change that was saved.
    rev: u64,
    /// The revision at which each record was last changed.
    changed_at: HashMap<(String, Id), u64>,
}

#[derive(Clone)]
struct App {
    inner: Arc<Mutex<Inner>>,
    secure_cookie: bool,
}

type Failure = (StatusCode, String);

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn setting(key: &str, default: &str) -> String {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| default.to_string())
}

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("JERP server stopped: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let url = std::env::var("DATABASE_URL").map_err(|_| "Set DATABASE_URL, e.g. postgres://jerp:secret@db/jerp".to_string())?;
    let web = setting("JERP_WEB_DIR", "dist");
    let addr = setting("JERP_LISTEN", "0.0.0.0:8080");

    let mut store = pg::Store::open(&url).await?;
    let db = if store.is_empty().await? {
        let today = now()[..10].to_string();
        let mut db = if setting("JERP_START", "empty") == "demo" { Database::demo(&today) } else { Database::fresh(&today) };
        match std::env::var("JERP_ADMIN_PASSWORD").ok().filter(|p| !p.is_empty()) {
            Some(p) => {
                let id = db.user_by_name("admin").map(|u| u.id).ok_or("The new company has no administrator")?;
                db.set_password(&Ctx::new("admin", &now()), id, &p)?;
            }
            None => eprintln!("Warning: user 'admin' has the password 'admin'. Change it after signing in."),
        }
        store.write(&db).await?;
        println!("Created a new company database");
        db
    } else {
        store.load().await?
    };

    let start_rev = chrono::Utc::now().timestamp_millis().max(1) as u64; // keeps rising across restarts
    let app = App {
        inner: Arc::new(Mutex::new(Inner {
            db,
            store,
            sessions: HashMap::new(),
            rev: start_rev,
            changed_at: HashMap::new(),
        })),
        secure_cookie: setting("JERP_SECURE_COOKIE", "0") == "1",
    };
    let index = format!("{web}/index.html");
    let router = Router::new()
        .route("/api/{cmd}", post(api))
        .with_state(app)
        .fallback_service(ServeDir::new(&web).fallback(ServeFile::new(index)));

    let listener = tokio::net::TcpListener::bind(&addr).await.map_err(|e| format!("Cannot listen on {addr}: {e}"))?;
    println!("JERP server is running on http://{addr}");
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

/// The active user of a session (and note the request, which keeps it alive).
fn signed_in(g: &mut Inner, token: Option<&str>) -> Option<User> {
    let id = {
        let s = g.sessions.get_mut(token?)?;
        if s.1.elapsed() >= IDLE {
            return None;
        }
        s.1 = Instant::now();
        s.0
    };
    g.db.get::<User>(id).filter(|u| u.active).cloned()
}

/// `POST /api/<command>` with a JSON object of arguments. The same commands
/// as the desktop backend, so the web app talks to both the same way.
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

    let mut guard = app.inner.lock().await;
    let g = &mut *guard;
    let user = signed_in(g, token.as_deref());
    let mut cookie = None;
    let mut failed_login = false;
    let result: Result<String, Failure> = match cmd.as_str() {
        "health" => Ok("jerp".into()),
        "rev" => Ok(g.rev.to_string()),
        "load" => json(&g.db.view_for(user.as_ref())),
        "session" => json(&user.map(without_secrets)),
        "login" => match g.db.authenticate(arg("username").trim(), &arg("password")) {
            Some(u) => {
                let t = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
                g.sessions.retain(|_, (_, seen)| seen.elapsed() < IDLE);
                g.sessions.insert(t.clone(), (u.id, Instant::now()));
                let secure = if app.secure_cookie { "; Secure" } else { "" };
                cookie = Some(format!("{COOKIE}={t}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}{secure}", IDLE.as_secs()));
                let view = g.db.view_for(Some(&u));
                json(&LoginResult { user: without_secrets(u), db: view })
            }
            None => {
                failed_login = true;
                Err((StatusCode::UNAUTHORIZED, "Wrong username or password".into()))
            }
        },
        "logout" => {
            if let Some(t) = &token {
                g.sessions.remove(t);
            }
            cookie = Some(format!("{COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"));
            json(&g.db.view_for(None))
        }
        "execute" => execute(g, user.as_ref(), &arg("req"), arg("rev").parse().ok()).await,
        "export_backup" => match &user {
            Some(u) if u.role.can(Module::Admin) => {
                serde_json::to_string_pretty(&g.db).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
            }
            _ => Err((StatusCode::FORBIDDEN, "Only administrators can export a backup".into())),
        },
        "startup_notice" => Ok(String::new()),
        "data_location" => Ok("Company server: a PostgreSQL database shared by your team".into()),
        _ => Err((StatusCode::NOT_FOUND, "Unknown request".into())),
    };
    let rev = g.rev;
    drop(guard);
    if failed_login {
        // Slow down password guessing (after releasing the lock).
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    reply(result, rev, cookie)
}

async fn execute(g: &mut Inner, user: Option<&User>, req: &str, base: Option<u64>) -> Result<String, Failure> {
    let mut env: Envelope = serde_json::from_str(req).map_err(|e| (StatusCode::BAD_REQUEST, format!("Bad request: {e}")))?;
    // The user comes from the session and the time from the server, never from the request.
    env.user = user.map(|u| u.username.clone()).unwrap_or_default();
    env.now = now();
    if let Some(base) = base {
        let key = match &env.cmd {
            Command::Save { kind, record } => {
                record.get("id").and_then(|v| v.as_u64()).filter(|id| *id != 0).map(|id| (kind.to_string(), id))
            }
            Command::Delete { kind, id } => Some((kind.to_string(), *id)),
            _ => None,
        };
        if key.and_then(|k| g.changed_at.get(&k)).is_some_and(|r| *r > base) {
            return Err((
                StatusCode::CONFLICT,
                "Someone else changed this record after you opened it. Close it and open it again to see their changes, then make yours.".into(),
            ));
        }
    }
    let backup = g.db.clone();
    let outcome = g.db.execute(env).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    match g.store.write(&g.db).await {
        Ok(changed) => {
            if !changed.is_empty() {
                g.rev += 1;
                let rev = g.rev;
                g.changed_at.extend(changed.into_iter().map(|k| (k, rev)));
            }
        }
        Err(e) => {
            g.db = backup; // nothing was written: keep memory and database in step
            return Err((StatusCode::INTERNAL_SERVER_ERROR, e));
        }
    }
    let me = user.and_then(|u| g.db.get::<User>(u.id)).filter(|u| u.active).cloned();
    json(&ExecResult { outcome, db: g.db.view_for(me.as_ref()) })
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
