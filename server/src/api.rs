//! The requests of the web app: `POST /api/<command>`.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use jerp_core::{check_password, Database, Delta, Envelope, LoginResult, Module, User};
use serde_json::Value;

use crate::commands::{changes, detached, execute, ExecRequest, Executed, Reply};
use crate::session::{clear_cookie, session_token};
use crate::{admin, enter_maintenance, idempotency, metrics, throttle, App, Data, MAINTENANCE};

/// Longest accepted request id (the web app sends UUIDs).
const MAX_REQUEST_ID: usize = 100;
/// Largest request (bytes) that is not a command, or from somebody signed out.
pub const SMALL_REQUEST: usize = 1024 * 1024;
/// Largest command (bytes) of people who are not administrators, e.g. a long
/// bank statement to import.
const STAFF_REQUEST: usize = 8 * 1024 * 1024;

/// Why a request failed: the status and the text for the user.
pub type Failure = (StatusCode, String);

pub fn failure(status: StatusCode, msg: impl Into<String>) -> Failure {
    (status, msg.into())
}

/// A task that stopped unexpectedly (a bug): logged, but its message (which
/// may quote data) is not shown.
pub fn crashed(e: tokio::task::JoinError) -> Failure {
    tracing::error!("a request stopped unexpectedly: {e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "The server could not answer this request (an internal error). Try again.".into())
}

pub fn json<T: serde::Serialize + ?Sized>(v: &T) -> Result<String, Failure> {
    serde_json::to_string(v).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

pub fn reply(result: Result<String, Failure>, rev: u64, cookie: Option<String>) -> Response {
    reply_body(result.map(|body| (body.into_bytes(), false)), rev, cookie)
}

/// Like [`reply`]; the flag says the body is already gzip-compressed (the
/// compression layer leaves such replies alone).
fn reply_body(result: Result<(Vec<u8>, bool), Failure>, rev: u64, cookie: Option<String>) -> Response {
    let mut r = match result {
        Ok((body, gzipped)) => {
            let mut r = (StatusCode::OK, [(header::CONTENT_TYPE, "application/json; charset=utf-8")], body).into_response();
            if gzipped {
                r.headers_mut().insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
                r.headers_mut().insert(header::VARY, HeaderValue::from_static("accept-encoding"));
            }
            r
        }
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

/// Does the browser accept gzip (and not with `q=0`)? Otherwise the
/// compression layer still decides (e.g. for `*`).
fn takes_gzip(h: &HeaderMap) -> bool {
    h.get_all(header::ACCEPT_ENCODING).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).any(|coding| {
        let mut parts = coding.split(';').map(str::trim);
        let gzip = parts.next().is_some_and(|name| name.eq_ignore_ascii_case("gzip"));
        let q = parts.find_map(|p| p.strip_prefix("q=")).and_then(|q| q.trim().parse::<f32>().ok()).unwrap_or(1.0);
        gzip && q > 0.0
    })
}

/// Compress a large reply (fast, like the compression layer) in the worker
/// thread that wrote it, rather than on the threads that answer requests
/// while it is sent: a company of a few hundred megabytes takes seconds.
fn gzip(body: String) -> Result<Vec<u8>, Failure> {
    use std::io::Write;
    let failed = |e: std::io::Error| (StatusCode::INTERNAL_SERVER_ERROR, format!("Could not compress the reply: {e}"));
    let mut z = flate2::write::GzEncoder::new(Vec::with_capacity(body.len() / 8), flate2::Compression::fast());
    z.write_all(body.as_bytes()).map_err(failed)?;
    z.finish().map_err(failed)
}

/// `/api/execute`. How much is read depends on who sends it: a whole company only from
/// administrators (a backup to import), and little from strangers.
pub async fn execute_request(State(app): State<App>, peer: ConnectInfo<SocketAddr>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let user = {
        let data = app.data.read().await;
        app.session_user(&data.db, session_token(&parts.headers).as_deref(), false)
    };
    let limit = match user {
        Some(u) if u.role.can(Module::Admin) => app.cfg.max_request,
        Some(_) => STAFF_REQUEST,
        None => SMALL_REQUEST,
    };
    match axum::body::to_bytes(body, limit).await {
        Ok(body) => request(State(app), peer, Path("execute".to_string()), parts.headers, body).await,
        Err(_) => reply(Err((StatusCode::PAYLOAD_TOO_LARGE, "This request is too large".into())), 0, None),
    }
}

/// `POST /api/<command>` with a JSON object of arguments. The same commands
/// as the desktop backend, so the web app talks to both the same way.
/// Every reply carries the data revision it describes (`x-jerp-rev`).
pub async fn request(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Path(cmd): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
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
            Err(e) => return reply(Err(crashed(e)), 0, None),
        };
        let since = args.get("since").is_some().then(|| (arg("since"), arg("audit_after")));
        let request = ExecRequest { env, rev: arg("rev"), request_id: request_id.clone(), hash, since };
        let label = request.env.cmd.label();
        let task = {
            let (app, token) = (app.clone(), token.clone());
            async move {
                // Replacing all the data: a safety backup first.
                if let Some(note) = admin::safety_note(&request.env.cmd) {
                    let (done, rev, uid, _) = admin::replace_all(&app, note, token.as_deref(), request).await;
                    return (done, rev, uid);
                }
                let waiting = Instant::now();
                let mut data = app.data.write().await;
                let waited = waiting.elapsed();
                app.metrics.lock_wait(metrics::Lock::Write, waited);
                if data.broken.is_some() {
                    let done = Executed { result: Err((StatusCode::SERVICE_UNAVAILABLE, MAINTENANCE.into())), label: request.env.cmd.label(), cookie: None, changed: 0 };
                    return (done, 0, None);
                }
                let user = app.session_user(&data.db, token.as_deref(), true);
                let uid = user.as_ref().map(|u| u.id);
                let done = execute(&app, &mut data, user, token.as_deref(), request).await;
                let rev = data.rev;
                drop(data);
                app.metrics.lock_held(waiting.elapsed() - waited);
                (done, rev, uid)
            }
        };
        let (Executed { result, label, cookie, changed }, rev, uid) = match detached(task).await {
            Ok(r) => r,
            Err(e) => {
                // The change stopped halfway (a bug): memory may hold part of
                // it, unsaved. Read the data back from the database.
                let mut data = app.data.write().await;
                enter_maintenance(&app, &mut data, false, &format!("{label} stopped unexpectedly: {}", e.1));
                (Executed { result: Err((StatusCode::SERVICE_UNAVAILABLE, MAINTENANCE.into())), label, cookie: None, changed: 0 }, 0, None)
            }
        };
        // Written out as JSON after letting go of the data.
        let result = match result {
            Ok(r) => tokio::task::spawn_blocking(move || match r {
                Reply::Full(r) => json(&r),
                Reply::Sync(r) => json(&r),
            })
            .await
            .unwrap_or_else(|e| Err(crashed(e))),
            Err(e) => Err(e),
        };
        let status = result.as_ref().map(|_| 200).unwrap_or_else(|(s, _)| s.as_u16());
        let ms = started.elapsed().as_millis() as u64;
        app.metrics.command(metrics::Outcome::of(status), ms);
        tracing::info!(command = %label, user = uid, status, ms, rev, records = changed, request = %request_id, "command");
        return reply(result, rev, cookie);
    }
    // Checking a password is slow on purpose: not while holding the data.
    let from = throttle::client_address(peer, &headers);
    let signing_in = if cmd == "login" {
        if let Err(wait) = app.throttle.attempt(&arg("username"), from) {
            app.metrics.sign_in(false);
            let msg = format!("Too many wrong passwords. Try again in {} minutes.", wait.as_secs() / 60 + 1);
            return reply(Err((StatusCode::TOO_MANY_REQUESTS, msg)), 0, None);
        }
        let _turn = app.password_checks.acquire().await;
        let account = app.data.read().await.db.user_by_name(&arg("username")).cloned();
        let password = arg("password");
        tokio::task::spawn_blocking(move || check_password(account, &password)).await.ok().flatten()
    } else {
        None
    };
    // A whole copy of the company takes a processor and a lot of memory
    // until it is written out: only a few at a time (waited for before
    // taking the data, never while holding it).
    let whole = (matches!(cmd.as_str(), "load" | "export_backup") && token.is_some()) || signing_in.is_some();
    let _copying = if whole { Some(app.copies.acquire().await) } else { None };
    let waiting = Instant::now();
    let data = app.data.read().await;
    app.metrics.lock_wait(metrics::Lock::Read, waiting.elapsed());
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
        // The account may have changed since the password was checked.
        "login" => match signing_in.and_then(|s| data.db.get::<User>(s.id).filter(|u| u.active && u.session_key() == s.session_key()).cloned()) {
            Some(u) => match app.start_session(&u) {
                Some(c) => {
                    cookie = Some(c);
                    app.throttle.succeeded(&u.username, from);
                    tracing::info!(user = u.id, "signed in");
                    app.metrics.sign_in(true);
                    let db = data.db.view_for(Some(&u));
                    Body::Login(Box::new(LoginResult { user: u.without_secrets(), db }))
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
        app.throttle.failed(from);
        // Slow down password guessing (after releasing the data).
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let compress = takes_gzip(&headers);
    let result = match result {
        Body::Text(r) => r.map(|body| (body.into_bytes(), false)),
        big => tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, bool), Failure> {
            let text = match big {
                Body::View(db) => json(&db),
                Body::Login(l) => json(&*l),
                Body::Delta(d) => json(&*d),
                Body::Backup(db) => serde_json::to_string_pretty(&db).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
                Body::Text(_) => unreachable!("answered above"),
            }?;
            if compress {
                gzip(text).map(|z| (z, true))
            } else {
                Ok((text.into_bytes(), false))
            }
        })
        .await
        .unwrap_or_else(|e| Err(crashed(e))),
    };
    reply_body(result, rev, cookie)
}

/// A reply to `/api/...`: ready, or data still to be written out as JSON.
enum Body {
    Text(Result<String, Failure>),
    View(Database),
    Login(Box<LoginResult>),
    Delta(Box<Delta>),
    Backup(Database),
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
        "session" => json(&user.map(User::without_secrets)),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_replies_are_compressed_when_the_browser_takes_gzip() {
        let with = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::ACCEPT_ENCODING, HeaderValue::from_str(v).unwrap());
            takes_gzip(&h)
        };
        assert!(with("gzip, deflate, br, zstd"));
        assert!(with("br;q=1.0, GZIP;q=0.5"));
        assert!(!with("gzip;q=0"));
        assert!(!with("br, deflate"));
        assert!(!takes_gzip(&HeaderMap::new()));
        let text = "{\"a\":1}".repeat(1000);
        let z = gzip(text.clone()).unwrap();
        assert!(z.len() < text.len() / 10);
        let mut back = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&z[..]), &mut back).unwrap();
        assert_eq!(back, text);
    }
}
