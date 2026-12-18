//! Who is signed in: sessions, kept in memory and named by an HttpOnly cookie.

use std::time::Instant;

use axum::http::{header, HeaderMap};
use jerp_core::{Database, Id, User};

use crate::App;

const COOKIE: &str = "jerp_session";

pub struct Session {
    pub user: Id,
    /// [`User::session_key`] at sign-in: the session ends when it changes.
    pub key: String,
    pub seen: Instant,
}

pub fn session_token(h: &HeaderMap) -> Option<String> {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=').map(str::to_string))
        .filter(|t| !t.is_empty())
}

pub fn clear_cookie() -> String {
    format!("{COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0")
}

impl App {
    /// The signed-in user of a session. `touch` marks real use, which keeps the
    /// session alive; background checks do not.
    pub fn session_user(&self, db: &Database, token: Option<&str>, touch: bool) -> Option<User> {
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

    pub fn start_session(&self, user: &User) -> Option<String> {
        let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let mut sessions = self.sessions.lock().ok()?;
        let idle = self.cfg.idle;
        sessions.retain(|_, s| s.seen.elapsed() < idle);
        sessions.insert(token.clone(), Session { user: user.id, key: user.session_key(), seen: Instant::now() });
        let secure = if self.cfg.secure_cookie { "; Secure" } else { "" };
        Some(format!("{COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}{secure}", 12 * 3600))
    }

    pub fn end_session(&self, token: Option<&str>) {
        if let (Some(t), Ok(mut sessions)) = (token, self.sessions.lock()) {
            sessions.remove(t);
        }
    }

    /// Everybody signs in again (after a backup was restored, for example).
    pub fn end_all_sessions(&self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.clear();
        }
    }

    /// Keep a session valid after its own user changed their password.
    pub fn renew_session(&self, token: Option<&str>, user: &User) {
        if let (Some(t), Ok(mut sessions)) = (token, self.sessions.lock()) {
            if let Some(s) = sessions.get_mut(t).filter(|s| s.user == user.id) {
                s.key = user.session_key();
            }
        }
    }
}
