//! API tokens for other systems (a web shop, a BI tool, a script).
//!
//! An administrator creates a token in the Server console for a user: the
//! token acts as that user, with the user's role, and optionally may only
//! read. It is shown once; only its SHA-256 hash is stored, with when it
//! was last used, and it can be revoked. Other systems send it as
//! `Authorization: Bearer jerp_…` to `POST /api/<request>` (the same
//! requests as the web app, e.g. `execute`) and to the read endpoints
//! `GET /api/v1/<Kind>` and `GET /api/v1/<Kind>/<id>`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use jerp_core::{EntityKind, Id};
use serde_json::{json, Value};

use crate::mfa::{hex, random_bytes, sha256_hex};
use crate::session::session_token;
use crate::App;

/// What a session token looks like when it came from an API token: the
/// prefix and the SHA-256 of the API token.
pub const BEARER: &str = "bearer:";
/// Every API token starts with this.
const TOKEN_PREFIX: &str = "jerp_";
/// `last_used` is written at most this often per token.
const USED_EVERY: Duration = Duration::from_secs(60);
/// Most records in one answer of the read endpoint.
const MAX_LIMIT: usize = 10_000;

/// An API token that works.
#[derive(Clone)]
pub struct ApiToken {
    pub id: i64,
    pub user: Id,
    pub read_only: bool,
    used: Option<Instant>,
}

/// Is this session token an API token's?
pub fn is_token(token: &str) -> bool {
    token.starts_with(BEARER)
}

/// The session token for an `Authorization: Bearer jerp_…` header.
pub fn from_header(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ").or_else(|| value.strip_prefix("bearer "))?.trim();
    token.starts_with(TOKEN_PREFIX).then(|| format!("{BEARER}{}", sha256_hex(token)))
}

impl App {
    /// The token of a session token from [`from_header`], noting its use.
    pub fn api_token(&self, token: &str) -> Option<ApiToken> {
        let hash = token.strip_prefix(BEARER)?;
        let mut tokens = self.tokens.lock().ok()?;
        let t = tokens.get_mut(hash)?;
        if t.used.is_none_or(|u| u.elapsed() >= USED_EVERY) {
            t.used = Some(Instant::now());
            let (side, id) = (self.side.clone(), t.id);
            tokio::spawn(async move {
                if let Err(e) = side.token_used(id).await {
                    tracing::warn!("cannot note the use of an API token: {e}");
                }
            });
        }
        Some(t.clone())
    }

    /// Read the tokens that work from the database.
    pub async fn load_tokens(&self) -> Result<(), String> {
        let rows = self.side.tokens().await?;
        let map: HashMap<String, ApiToken> =
            rows.into_iter().filter(|t| !t.revoked).map(|t| (t.hash, ApiToken { id: t.id, user: t.user, read_only: t.read_only, used: None })).collect();
        if let Ok(mut tokens) = self.tokens.lock() {
            *tokens = map;
        }
        Ok(())
    }
}

/// A new token: the token itself (shown once), its hash and the start shown in lists.
pub fn new_token() -> (String, String, String) {
    let token = format!("{TOKEN_PREFIX}{}", hex(&random_bytes(24)));
    let hash = sha256_hex(&token);
    let prefix = token.chars().take(TOKEN_PREFIX.len() + 6).collect();
    (token, hash, prefix)
}

/// The kind of record named in an address: `Invoice`, `invoice` or `sales_order`.
fn kind_named(name: &str) -> Option<EntityKind> {
    let plain: String = name.chars().filter(|c| *c != '_' && *c != '-').collect();
    EntityKind::ALL.iter().find(|k| k.eq_ignore_ascii_case(&plain)).copied().and_then(EntityKind::parse)
}

fn answer(status: StatusCode, body: String) -> Response {
    let mut r = (status, body).into_response();
    let h = r.headers_mut();
    if status.is_success() {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// `GET /api/v1/<Kind>`: the records of a kind that the caller may see, as
/// the web app gets them (`?limit=` and `?offset=` page through them).
pub async fn read_list(State(app): State<App>, Path(kind): Path<String>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    read(app, &kind, None, &q, &headers).await
}

/// `GET /api/v1/<Kind>/<id>`: one record.
pub async fn read_one(State(app): State<App>, Path((kind, id)): Path<(String, String)>, headers: HeaderMap) -> Response {
    let Ok(id) = id.parse::<Id>() else {
        return answer(StatusCode::BAD_REQUEST, "The id must be a number".into());
    };
    read(app, &kind, Some(id), &HashMap::new(), &headers).await
}

async fn read(app: App, kind: &str, id: Option<Id>, q: &HashMap<String, String>, headers: &HeaderMap) -> Response {
    let Some(kind) = kind_named(kind) else {
        return answer(StatusCode::NOT_FOUND, format!("Unknown kind of record '{kind}'"));
    };
    let token = session_token(headers);
    let number = |k: &str, default: usize| q.get(k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(default);
    let (limit, offset) = (number("limit", MAX_LIMIT).min(MAX_LIMIT), number("offset", 0));
    let body = {
        let data = app.data.read().await;
        if data.broken.is_some() {
            return answer(StatusCode::SERVICE_UNAVAILABLE, crate::MAINTENANCE.into());
        }
        let Some(user) = app.session_user(&data.db, token.as_deref(), false) else {
            return answer(StatusCode::UNAUTHORIZED, "Send Authorization: Bearer <API token>, or sign in".into());
        };
        // The role's kinds, and the user's own records through self-service;
        // the view below leaves out every record they may not see.
        if let Err(e) = data.db.check_module_on(kind.module()) {
            return answer(StatusCode::FORBIDDEN, e);
        }
        if !data.db.user_sees(&user, kind) {
            return answer(StatusCode::FORBIDDEN, format!("The role {} cannot see this kind of record", user.role));
        }
        // What the user's screen would get: hidden fields and records left out.
        let view = data.db.view_for(Some(&user));
        match id {
            Some(id) => match view.get_value(kind, id) {
                Some(v) => v,
                None => return answer(StatusCode::NOT_FOUND, format!("{kind} {id} does not exist, or the role cannot see it")),
            },
            None => {
                let all = view.list_values(kind);
                let total = all.len();
                let records: Vec<Value> = all.into_iter().skip(offset).take(limit).collect();
                json!({ "kind": kind.as_str(), "total": total, "offset": offset, "records": records })
            }
        }
    };
    answer(StatusCode::OK, body.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_recognized_only_with_their_prefix() {
        let (token, hash, prefix) = new_token();
        assert!(token.starts_with("jerp_") && token.len() == 5 + 48);
        assert!(token.starts_with(&prefix));
        let mut h = HeaderMap::new();
        h.insert(header::AUTHORIZATION, HeaderValue::from_str(&format!("Bearer {token}")).unwrap());
        assert_eq!(from_header(&h), Some(format!("{BEARER}{hash}")));
        h.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer something-else"));
        assert_eq!(from_header(&h), None, "the metrics token is not an API token");
        assert!(is_token(&format!("{BEARER}{hash}")) && !is_token("abc"));
    }

    #[test]
    fn kinds_are_named_loosely() {
        assert_eq!(kind_named("Invoice"), Some(EntityKind::Invoice));
        assert_eq!(kind_named("sales_order"), Some(EntityKind::SalesOrder));
        assert_eq!(kind_named("nothing"), None);
    }
}
