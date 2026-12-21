//! Who is signed in: sessions, named by an HttpOnly cookie (or, for other
//! systems, by an API token: see [`crate::tokens`]).
//!
//! Sessions are kept in memory and in the table `sessions` (by the SHA-256
//! of the cookie, never the cookie itself), so a restart of the server does
//! not sign everybody out. When a session was last used is written now and
//! then, not with every request.

use std::time::{Duration, Instant};

use axum::http::{header, HeaderMap};
use jerp_core::{Database, Id, User};

use crate::mfa::sha256_hex;
use crate::App;

const COOKIE: &str = "jerp_session";
/// How often the time a session was last used is written to the database.
const SEEN_EVERY: Duration = Duration::from_secs(60);

pub struct Session {
    pub user: Id,
    /// [`User::session_key`] at sign-in: the session ends when it changes.
    pub key: String,
    pub seen: Instant,
    /// When `seen` was last written to the database.
    saved: Instant,
}

/// The session of a request: the cookie of the web app, or an API token
/// (`Authorization: Bearer jerp_…`). The sessions are kept by the SHA-256
/// of the cookie; an API token by its own (with [`crate::tokens::BEARER`] in front).
pub fn session_token(h: &HeaderMap) -> Option<String> {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=').map(str::to_string))
        .filter(|t| !t.is_empty())
        .map(|t| sha256_hex(&t))
        .or_else(|| crate::tokens::from_header(h))
}

pub fn clear_cookie() -> String {
    format!("{COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0")
}

/// Run a write to the server's tables without waiting for it.
fn later(what: &'static str, write: impl std::future::Future<Output = Result<(), String>> + Send + 'static) {
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        rt.spawn(async move {
            if let Err(e) = write.await {
                tracing::warn!("cannot {what}: {e}");
            }
        });
    }
}

impl App {
    /// The signed-in user of a session. `touch` marks real use, which keeps the
    /// session alive; background checks do not.
    pub fn session_user(&self, db: &Database, token: Option<&str>, touch: bool) -> Option<User> {
        let token = token?;
        if crate::tokens::is_token(token) {
            let t = self.api_token(token)?;
            return db.get::<User>(t.user).filter(|u| u.active).cloned();
        }
        let mut sessions = self.sessions.lock().ok()?;
        let s = sessions.get_mut(token)?;
        let user = db.get::<User>(s.user).filter(|u| u.active && u.session_key() == s.key).cloned();
        if s.seen.elapsed() >= self.cfg.idle || user.is_none() {
            sessions.remove(token);
            drop(sessions);
            let id = token.to_string();
            let side = self.side.clone();
            later("end a session", async move { side.session_end(&id).await });
            return None;
        }
        if touch {
            s.seen = Instant::now();
            if s.saved.elapsed() >= SEEN_EVERY {
                s.saved = s.seen;
                let (id, key) = (token.to_string(), s.key.clone());
                let side = self.side.clone();
                later("note a session's use", async move { side.session_seen(&id, &key).await });
            }
        }
        user
    }

    /// Start a session; returns the cookie to set.
    pub fn start_session(&self, user: &User) -> Option<String> {
        let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let id = sha256_hex(&token);
        let mut sessions = self.sessions.lock().ok()?;
        let idle = self.cfg.idle;
        sessions.retain(|_, s| s.seen.elapsed() < idle);
        let now = Instant::now();
        sessions.insert(id.clone(), Session { user: user.id, key: user.session_key(), seen: now, saved: now });
        drop(sessions);
        let (uid, key) = (user.id, user.session_key());
        let side = self.side.clone();
        later("store a session", async move { side.session_start(&id, uid, &key).await });
        let secure = if self.cfg.secure_cookie { "; Secure" } else { "" };
        Some(format!("{COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}{secure}", 12 * 3600))
    }

    pub fn end_session(&self, token: Option<&str>) {
        if let Some(t) = token.filter(|t| !crate::tokens::is_token(t)) {
            self.drop_session(t);
        }
    }

    /// End the session kept under `id` (the SHA-256 of its cookie).
    pub fn drop_session(&self, id: &str) -> bool {
        let removed = self.sessions.lock().map(|mut s| s.remove(id).is_some()).unwrap_or(false);
        let id = id.to_string();
        let side = self.side.clone();
        later("end a session", async move { side.session_end(&id).await });
        removed
    }

    /// Everybody signs in again (after a backup was restored, for example).
    pub fn end_all_sessions(&self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.clear();
        }
        let side = self.side.clone();
        later("end the sessions", async move { side.sessions_end_all().await });
    }

    /// Keep a session valid after its own user changed their password.
    pub fn renew_session(&self, token: Option<&str>, user: &User) {
        let Some(t) = token else { return };
        let renewed = self.sessions.lock().ok().and_then(|mut sessions| {
            let s = sessions.get_mut(t).filter(|s| s.user == user.id)?;
            s.key = user.session_key();
            Some(s.key.clone())
        });
        if let Some(key) = renewed {
            let id = t.to_string();
            let side = self.side.clone();
            later("renew a session", async move { side.session_seen(&id, &key).await });
        }
    }

    /// The sessions from before a restart (still within the idle time).
    pub async fn load_sessions(&self) -> Result<usize, String> {
        let idle = self.cfg.idle.as_secs() as i64;
        let _ = self.side.sessions_prune(idle.max(1)).await;
        let rows = self.side.sessions(idle.max(1)).await?;
        let n = rows.len();
        if let Ok(mut sessions) = self.sessions.lock() {
            for (id, user, key, age) in rows {
                let seen = Instant::now().checked_sub(Duration::from_secs(age.max(0) as u64)).unwrap_or_else(Instant::now);
                sessions.insert(id, Session { user, key, seen, saved: seen });
            }
        }
        Ok(n)
    }
}
