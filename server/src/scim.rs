//! User provisioning with SCIM 2.0 (RFC 7643, RFC 7644) at `/scim/v2/…`:
//! the company's identity provider creates, changes and switches off JERP
//! accounts, and gives them roles through its groups.
//!
//! * **Access**: `Authorization: Bearer jerp_scim_…`, a token of its own kind
//!   made in the Server console (only its hash is kept). It works only here,
//!   and API tokens do not work here. Wrong tokens count as failures of the
//!   address (see [`crate::sso`]).
//! * **Users** (`/Users`): staff accounts only (never portal accounts). Found
//!   with `filter=userName eq "…"` (or `emails`, `id`); created with `POST`,
//!   changed with `PUT` and `PATCH`. `DELETE` only switches the account off:
//!   JERP never deletes an account, so its history stays. The role comes
//!   from `roles` (a role name or a mapped group), else the default role.
//! * **Groups** (`/Groups`): one per role of staff, named by the first group
//!   mapped to it in `JERP_SSO_GROUP_ROLES`. Adding a member gives them the
//!   role; removing them gives the default role. Groups cannot be deleted.
//! * Administrators are neither changed nor made unless
//!   `JERP_SCIM_MANAGE_ADMINS=1`.
//!
//! Every change runs as an engine command of the user `scim`, so it is in
//! the audit log like any other, and is noted in `identity_log`. A change
//! is saved only if the account was not changed in the app since it was
//! read (as a screen that is out of date is refused); else it is worked out
//! once more from what is there now, and when that meets another change too
//! the answer is `412 Precondition Failed` for the provider to retry.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use jerp_core::{Command, Database, EntityKind, Role, User};
use serde_json::{json, Value};

use crate::mfa::{hex, random_bytes, sha256_hex};
use crate::sso::{flag, is_staff, lock, role_of_groups, staff_role};
use crate::{commands, App, MAINTENANCE};

/// Every SCIM token starts with this.
pub const TOKEN_PREFIX: &str = "jerp_scim_";
/// Who the audit log names for provisioning changes.
const SCIM_USER: &str = "scim";
/// `last_used` is written at most this often per token.
const USED_EVERY: Duration = Duration::from_secs(60);
/// Most resources in one answer.
const MAX_COUNT: usize = 200;
const USER_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:User";
const GROUP_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:Group";
const LIST_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";
const ERROR_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:Error";

/// A SCIM token that works.
#[derive(Clone)]
pub struct Token {
    id: i64,
    used: Option<Instant>,
}

/// `JERP_SCIM_DEFAULT_ROLE` and `JERP_SCIM_MANAGE_ADMINS`.
pub struct Settings {
    /// The role of new accounts without one, and of those taken out of a group.
    pub default_role: Role,
    pub manage_admins: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { default_role: Role::Employee, manage_admins: false }
    }
}

impl Settings {
    pub fn parse(get: &dyn Fn(&str) -> String) -> Result<Settings, String> {
        let manage_admins = flag(&get("JERP_SCIM_MANAGE_ADMINS"));
        let default_role = match get("JERP_SCIM_DEFAULT_ROLE").trim() {
            "" => Role::Employee,
            r => staff_role(r).ok_or_else(|| format!("JERP_SCIM_DEFAULT_ROLE: '{r}' is not a role of staff"))?,
        };
        if default_role == Role::Admin && !manage_admins {
            return Err("JERP_SCIM_DEFAULT_ROLE: Admin needs JERP_SCIM_MANAGE_ADMINS=1".into());
        }
        Ok(Settings { default_role, manage_admins })
    }
}

// ───────────────────────── tokens ─────────────────────────

pub async fn load_tokens(app: &App) -> Result<(), String> {
    let rows = app.side.query("SELECT id, hash FROM scim_tokens WHERE NOT revoked", &[]).await?;
    let map = rows.iter().map(|r| (r.get::<_, String>(1), Token { id: r.get(0), used: None })).collect();
    *lock(&app.sso.scim_tokens) = map;
    Ok(())
}

/// A new token: its id and the token itself (shown once).
pub async fn create_token(app: &App, name: &str, by: &str) -> Result<(i64, String), String> {
    let token = format!("{TOKEN_PREFIX}{}", hex(&random_bytes(24)));
    let prefix: String = token.chars().take(TOKEN_PREFIX.len() + 6).collect();
    let hash = sha256_hex(&token);
    let sql = "INSERT INTO scim_tokens (name, hash, prefix, created_by) VALUES ($1, $2, $3, $4) RETURNING id";
    let rows = app.side.query(sql, &[&name, &hash, &prefix, &by]).await?;
    let id = rows.first().map(|r| r.get::<_, i64>(0)).ok_or("The token could not be stored")?;
    load_tokens(app).await?;
    Ok((id, token))
}

pub async fn revoke_token(app: &App, id: i64) -> Result<bool, String> {
    let n = app.side.execute("UPDATE scim_tokens SET revoked = true WHERE id = $1 AND NOT revoked", &[&id]).await?;
    load_tokens(app).await?;
    Ok(n > 0)
}

/// The tokens for the Server console (never the tokens themselves).
pub async fn token_list(app: &App) -> Result<Vec<Value>, String> {
    let sql = "SELECT id, name, prefix, extract(epoch from created)::bigint, created_by, extract(epoch from last_used)::bigint, revoked
               FROM scim_tokens ORDER BY id";
    let rows = app.side.query(sql, &[]).await?;
    Ok(rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<_, i64>(0), "name": r.get::<_, String>(1), "prefix": r.get::<_, String>(2),
                "created": crate::side::local(r.get(3)), "created_by": r.get::<_, String>(4),
                "last_used": crate::side::local(r.get(5)), "revoked": r.get::<_, bool>(6),
            })
        })
        .collect())
}

/// Is `hash` a token that works? Notes its use.
fn token_works(app: &App, hash: &str) -> bool {
    let mut tokens = lock(&app.sso.scim_tokens);
    let Some(t) = tokens.get_mut(hash) else { return false };
    if t.used.is_none_or(|u| u.elapsed() >= USED_EVERY) {
        t.used = Some(Instant::now());
        let (side, id) = (app.side.clone(), t.id);
        tokio::spawn(async move {
            if let Err(e) = side.execute("UPDATE scim_tokens SET last_used = now() WHERE id = $1", &[&id]).await {
                tracing::warn!("cannot note the use of a SCIM token: {e}");
            }
        });
    }
    true
}

// ───────────────────────── answers ─────────────────────────

#[derive(Debug)]
pub struct ScimError {
    status: StatusCode,
    /// `scimType` (RFC 7644, 3.12), or empty.
    kind: &'static str,
    detail: String,
}

fn error(status: StatusCode, kind: &'static str, detail: impl Into<String>) -> ScimError {
    ScimError { status, kind, detail: detail.into() }
}

type Answer = Result<(StatusCode, Option<Value>), ScimError>;

fn ok(v: Value) -> Answer {
    Ok((StatusCode::OK, Some(v)))
}

fn answer(status: StatusCode, body: Option<&Value>) -> Response {
    let mut r = match body {
        Some(b) => (status, b.to_string()).into_response(),
        None => status.into_response(),
    };
    let h = r.headers_mut();
    if body.is_some() {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/scim+json"));
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// A list (`startIndex` counts from 1; `count` at most [`MAX_COUNT`]).
fn paged(all: Vec<Value>, q: &HashMap<String, String>) -> Value {
    let number = |k: &str| q.get(k).and_then(|v| v.trim().parse::<usize>().ok());
    let start = number("startIndex").unwrap_or(1).max(1);
    let count = number("count").unwrap_or(100).min(MAX_COUNT);
    let total = all.len();
    let resources: Vec<Value> = all.into_iter().skip(start - 1).take(count).collect();
    json!({ "schemas": [LIST_SCHEMA], "totalResults": total, "startIndex": start, "itemsPerPage": resources.len(), "Resources": resources })
}

/// `attribute eq "value"`: the filters identity providers send to find an
/// account. Returns the attribute in lower case and the value.
fn read_filter(filter: &str) -> Result<Option<(String, String)>, ScimError> {
    let filter = filter.trim();
    if filter.is_empty() {
        return Ok(None);
    }
    let bad = || error(StatusCode::BAD_REQUEST, "invalidFilter", "Only filters like userName eq \"name\" are supported");
    let mut parts = filter.splitn(3, ' ');
    let (Some(attr), Some(op), Some(value)) = (parts.next(), parts.next(), parts.next()) else { return Err(bad()) };
    if !op.eq_ignore_ascii_case("eq") {
        return Err(bad());
    }
    let value = value.trim().strip_prefix('"').and_then(|v| v.strip_suffix('"')).ok_or_else(bad)?;
    Ok(Some((attr.to_ascii_lowercase(), value.replace("\\\"", "\"").replace("\\\\", "\\"))))
}

fn base() -> String {
    crate::reset::public_url().unwrap_or_default()
}

/// The name of the group of a role: the first group mapped to it, else the role.
fn group_name(groups: &[(String, Role)], role: Role) -> String {
    groups.iter().find(|(_, r)| *r == role).map(|(g, _)| g.clone()).unwrap_or_else(|| role.as_str().to_string())
}

fn user_json(u: &User, groups: &[(String, Role)]) -> Value {
    let emails: Vec<Value> = match u.email.trim() {
        "" => Vec::new(),
        e => vec![json!({ "value": e, "type": "work", "primary": true })],
    };
    json!({
        "schemas": [USER_SCHEMA],
        "id": u.id.to_string(),
        "userName": u.username,
        "displayName": u.full_name,
        "name": { "formatted": u.full_name },
        "emails": emails,
        "active": u.active,
        "roles": [{ "value": u.role.as_str(), "primary": true }],
        "groups": [{ "value": u.role.as_str(), "display": group_name(groups, u.role) }],
        "meta": { "resourceType": "User", "location": format!("{}/scim/v2/Users/{}", base(), u.id) },
    })
}

fn group_json(db: &Database, role: Role, groups: &[(String, Role)], members: bool) -> Value {
    let mut g = json!({
        "schemas": [GROUP_SCHEMA],
        "id": role.as_str(),
        "displayName": group_name(groups, role),
        "meta": { "resourceType": "Group", "location": format!("{}/scim/v2/Groups/{}", base(), role.as_str()) },
    });
    if members {
        let list: Vec<Value> = db.users.iter().filter(|u| u.role == role && u.active).map(|u| json!({ "value": u.id.to_string(), "display": u.username })).collect();
        g["members"] = Value::Array(list);
    }
    g
}

fn service_provider_config() -> Value {
    json!({
        "schemas": ["urn:ietf:params:scim:schemas:core:2.0:ServiceProviderConfig"],
        "patch": { "supported": true },
        "bulk": { "supported": false, "maxOperations": 0, "maxPayloadSize": 0 },
        "filter": { "supported": true, "maxResults": MAX_COUNT },
        "changePassword": { "supported": false },
        "sort": { "supported": false },
        "etag": { "supported": false },
        "authenticationSchemes": [{ "type": "oauthbearertoken", "name": "OAuth Bearer Token", "description": "A SCIM token from the JERP Server console", "primary": true }],
        "meta": { "resourceType": "ServiceProviderConfig" },
    })
}

fn resource_types() -> Value {
    let t = |name: &str, endpoint: &str, schema: &str| {
        json!({ "schemas": ["urn:ietf:params:scim:schemas:core:2.0:ResourceType"], "id": name, "name": name, "endpoint": endpoint, "schema": schema, "meta": { "resourceType": "ResourceType" } })
    };
    paged(vec![t("User", "/Users", USER_SCHEMA), t("Group", "/Groups", GROUP_SCHEMA)], &HashMap::new())
}

// ───────────────────────── changes ─────────────────────────

fn boolish(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Some(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

/// The primary (else work, else first) address of `emails`.
fn primary_email(v: &Value) -> String {
    let address = |e: &Value| e.get("value").and_then(Value::as_str).or_else(|| e.as_str()).unwrap_or("").trim().to_string();
    match v {
        Value::Array(list) => list
            .iter()
            .find(|e| e.get("primary").and_then(boolish) == Some(true))
            .or_else(|| list.iter().find(|e| e.get("type").and_then(Value::as_str) == Some("work")))
            .or(list.first())
            .map(address)
            .unwrap_or_default(),
        other => address(other),
    }
}

/// A role named, or mapped by a group name.
fn role_named(name: &str, groups: &[(String, Role)]) -> Option<Role> {
    staff_role(name).or_else(|| role_of_groups(groups, &[name.to_string()]))
}

/// The role of `roles` (`None`: none given).
fn role_from(v: &Value, groups: &[(String, Role)]) -> Result<Option<Role>, ScimError> {
    let names: Vec<&str> = match v {
        Value::Array(list) => list.iter().filter_map(|r| r.get("value").and_then(Value::as_str).or_else(|| r.as_str())).collect(),
        Value::String(s) => vec![s.as_str()],
        Value::Object(_) => v.get("value").and_then(Value::as_str).into_iter().collect(),
        _ => Vec::new(),
    };
    if names.is_empty() {
        return Ok(None);
    }
    match names.iter().find_map(|n| role_named(n, groups)) {
        Some(role) => Ok(Some(role)),
        None => Err(error(StatusCode::BAD_REQUEST, "invalidValue", format!("No role of staff is named or mapped by {}", names.join(", ")))),
    }
}

/// One operation of a `PATCH`.
struct Op {
    kind: String,
    /// Lower case.
    path: Option<String>,
    value: Value,
}

fn operations(sent: &Value) -> Result<Vec<Op>, ScimError> {
    let list = sent
        .get("Operations")
        .or_else(|| sent.get("operations"))
        .and_then(Value::as_array)
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalidSyntax", "Send the changes as Operations"))?;
    list.iter()
        .map(|op| {
            let kind = op.get("op").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
            if !matches!(kind.as_str(), "add" | "replace" | "remove") {
                return Err(error(StatusCode::BAD_REQUEST, "invalidSyntax", format!("Unknown op '{kind}': use add, replace or remove")));
            }
            let path = op.get("path").and_then(Value::as_str).map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty());
            Ok(Op { kind, path, value: op.get("value").cloned().unwrap_or(Value::Null) })
        })
        .collect()
}

/// What a request changes of an account. Attributes JERP does not keep are
/// left out.
#[derive(Default)]
struct Changes {
    username: Option<String>,
    display: Option<String>,
    formatted: Option<String>,
    given: Option<String>,
    family: Option<String>,
    email: Option<String>,
    active: Option<bool>,
    role: Option<Role>,
}

impl Changes {
    /// Attribute `path` (lower case) becomes `value`.
    fn set(&mut self, path: &str, value: &Value, groups: &[(String, Role)]) -> Result<(), ScimError> {
        let text = || value.as_str().map(|s| s.trim().to_string());
        match path {
            "username" => self.username = text(),
            "displayname" => self.display = text(),
            "name" => {
                if let Some(parts) = value.as_object() {
                    for (k, v) in parts {
                        self.set(&format!("name.{}", k.to_ascii_lowercase()), v, groups)?;
                    }
                }
            }
            "name.formatted" => self.formatted = text(),
            "name.givenname" => self.given = text(),
            "name.familyname" => self.family = text(),
            "emails" => self.email = Some(primary_email(value)),
            p if p.starts_with("emails") => self.email = Some(text().unwrap_or_else(|| primary_email(value))),
            "active" => {
                let active = boolish(value).ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalidValue", "active must be true or false"))?;
                self.active = Some(active);
            }
            "roles" => self.role = role_from(value, groups)?.or(self.role),
            _ => {}
        }
        Ok(())
    }

    /// Every attribute of an object (a resource, or a `PATCH` without path).
    fn set_all(&mut self, value: &Value, groups: &[(String, Role)]) -> Result<(), ScimError> {
        let fields = value.as_object().ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalidSyntax", "Expected a JSON object"))?;
        for (k, v) in fields {
            self.set(&k.to_ascii_lowercase(), v, groups)?;
        }
        Ok(())
    }

    fn from_resource(sent: &Value, groups: &[(String, Role)]) -> Result<Changes, ScimError> {
        let mut c = Changes::default();
        c.set_all(sent, groups)?;
        Ok(c)
    }

    fn from_patch(sent: &Value, groups: &[(String, Role)]) -> Result<Changes, ScimError> {
        let mut c = Changes::default();
        for op in operations(sent)? {
            match (op.kind.as_str(), op.path.as_deref()) {
                ("remove", None) => return Err(error(StatusCode::BAD_REQUEST, "noTarget", "remove needs a path")),
                // Removing other attributes: JERP keeps them as they are.
                ("remove", Some(p)) => {
                    if p.starts_with("emails") {
                        c.email = Some(String::new());
                    }
                }
                (_, Some(p)) => c.set(p, &op.value, groups)?,
                (_, None) => c.set_all(&op.value, groups)?,
            }
        }
        Ok(c)
    }

    fn full_name(&self) -> Option<String> {
        let joined = format!("{} {}", self.given.as_deref().unwrap_or(""), self.family.as_deref().unwrap_or("")).trim().to_string();
        [self.display.clone(), self.formatted.clone(), Some(joined)].into_iter().flatten().find(|n| !n.is_empty())
    }
}

/// The account after `c` (for [`Command::Save`]); a new one without `before`.
fn record(before: Option<&User>, c: &Changes, default_role: Role) -> Result<Value, ScimError> {
    let mut rec = match before {
        Some(u) => serde_json::to_value(u).map_err(|e| error(StatusCode::INTERNAL_SERVER_ERROR, "", e.to_string()))?,
        None => json!({ "id": 0, "active": true, "role": default_role.as_str() }),
    };
    if let Some(name) = &c.username {
        if name.is_empty() {
            return Err(error(StatusCode::BAD_REQUEST, "invalidValue", "userName must not be empty"));
        }
        rec["username"] = json!(name);
    }
    match c.full_name() {
        Some(full) => rec["full_name"] = json!(full),
        None if before.is_none() => rec["full_name"] = rec["username"].clone(),
        None => {}
    }
    if let Some(email) = &c.email {
        rec["email"] = json!(email);
    }
    if let Some(active) = c.active {
        rec["active"] = json!(active);
    }
    if let Some(role) = c.role {
        rec["role"] = json!(role.as_str());
    }
    Ok(rec)
}

/// Administrators are not changed or made, unless the settings allow it.
fn guard(app: &App, before: Option<&User>, role: Option<Role>) -> Result<(), ScimError> {
    let touches_admin = before.is_some_and(|u| u.role == Role::Admin) || role == Some(Role::Admin);
    if !touches_admin || app.sso.scim.manage_admins {
        return Ok(());
    }
    Err(error(StatusCode::FORBIDDEN, "", "Provisioning does not change administrators or make new ones (JERP_SCIM_MANAGE_ADMINS)"))
}

fn describe(before: &User, c: &Changes) -> String {
    match (c.active, c.role) {
        (Some(false), _) if before.active => "switched off".into(),
        (Some(true), _) if !before.active => "switched on".into(),
        (_, Some(r)) if r != before.role => format!("role {} → {r}", before.role),
        _ => "details changed".into(),
    }
}

/// Save an account like any change (as the user `scim`). `base`: the
/// revision the account was read at; changed after it (in the app,
/// meanwhile), nothing is saved and the answer is `412 Precondition Failed`
/// (see [`changed`]).
async fn save(app: &App, record: Value, what: String, base: Option<u64>) -> Result<User, ScimError> {
    let cmd = Command::Save { kind: EntityKind::User, record };
    let out = commands::run_system_from(app, cmd, SCIM_USER, base).await.map_err(|e| {
        if e == MAINTENANCE {
            error(StatusCode::SERVICE_UNAVAILABLE, "", e)
        } else if e == commands::STALE {
            error(StatusCode::PRECONDITION_FAILED, "", "The account changed in JERP meanwhile. Read it again and send the change once more")
        } else if e.contains("is taken") {
            error(StatusCode::CONFLICT, "uniqueness", e)
        } else {
            error(StatusCode::BAD_REQUEST, "invalidValue", e)
        }
    })?;
    let id = out.id.ok_or_else(|| error(StatusCode::INTERNAL_SERVER_ERROR, "", "The account has no id"))?;
    let user = app.data.read().await.db.get::<User>(id).cloned().ok_or_else(|| error(StatusCode::INTERNAL_SERVER_ERROR, "", "The account is gone"))?;
    app.events.info(format!("Provisioning: {} {what}", user.username));
    app.sso.log(app, "provisioning", &user.username, &what, None);
    Ok(user)
}

/// A staff account by its id.
async fn user(app: &App, id: &str) -> Result<User, ScimError> {
    user_at(app, id).await.map(|(u, _)| u)
}

/// A staff account by its id, and the revision of the data it was read at.
async fn user_at(app: &App, id: &str) -> Result<(User, u64), ScimError> {
    let not_found = || error(StatusCode::NOT_FOUND, "", format!("User {id} not found"));
    let number = id.trim().parse::<jerp_core::Id>().map_err(|_| not_found())?;
    let data = app.data.read().await;
    let found = data.db.get::<User>(number).cloned().filter(|u| is_staff(u.role)).ok_or_else(not_found)?;
    Ok((found, data.rev))
}

/// Did saving fail because the account changed meanwhile?
fn changed(e: &ScimError) -> bool {
    e.status == StatusCode::PRECONDITION_FAILED
}

async fn list_users(app: &App, q: &HashMap<String, String>) -> Result<Value, ScimError> {
    let filter = read_filter(q.get("filter").map(String::as_str).unwrap_or(""))?;
    if let Some((attr, _)) = &filter {
        if !matches!(attr.as_str(), "username" | "id" | "externalid" | "emails" | "emails.value") {
            return Err(error(StatusCode::BAD_REQUEST, "invalidFilter", "Users are found by userName, emails or id"));
        }
    }
    let data = app.data.read().await;
    let found: Vec<Value> = data
        .db
        .users
        .iter()
        .filter(|u| is_staff(u.role))
        .filter(|u| match &filter {
            None => true,
            Some((attr, value)) => match attr.as_str() {
                "username" => u.username.eq_ignore_ascii_case(value),
                "id" => u.id.to_string() == *value,
                "emails" | "emails.value" => u.email.trim().eq_ignore_ascii_case(value),
                // JERP keeps no external ids: the provider then looks by userName.
                _ => false,
            },
        })
        .map(|u| user_json(u, &app.sso.groups))
        .collect();
    Ok(paged(found, q))
}

async fn create_user(app: &App, sent: &Value) -> Result<Value, ScimError> {
    let c = Changes::from_resource(sent, &app.sso.groups)?;
    let Some(name) = c.username.clone().filter(|n| !n.is_empty()) else {
        return Err(error(StatusCode::BAD_REQUEST, "invalidValue", "userName is required"));
    };
    guard(app, None, Some(c.role.unwrap_or(app.sso.scim.default_role)))?;
    if app.data.read().await.db.user_by_name(&name).is_some() {
        return Err(error(StatusCode::CONFLICT, "uniqueness", format!("An account named '{name}' exists already")));
    }
    let rec = record(None, &c, app.sso.scim.default_role)?;
    let what = format!("created (role {})", rec["role"].as_str().unwrap_or(""));
    let user = save(app, rec, what, None).await?;
    Ok(user_json(&user, &app.sso.groups))
}

/// Change an account (nothing is written when nothing changes). Read,
/// changed and saved only if nobody changed it in between; else once more
/// from what is there now, and then `412` for the identity provider to retry.
async fn change_user(app: &App, id: &str, c: Changes) -> Result<Value, ScimError> {
    let mut tries = 0;
    loop {
        tries += 1;
        let (before, rev) = user_at(app, id).await?;
        let rec = record(Some(&before), &c, app.sso.scim.default_role)?;
        if serde_json::to_value(&before).ok().as_ref() == Some(&rec) {
            return Ok(user_json(&before, &app.sso.groups));
        }
        guard(app, Some(&before), c.role)?;
        match save(app, rec, describe(&before, &c), Some(rev)).await {
            Err(e) if changed(&e) && tries < 2 => continue,
            saved => return saved.map(|user| user_json(&user, &app.sso.groups)),
        }
    }
}

// ───────────────────────── groups ─────────────────────────

/// The role of a group: its id (a role) or a mapped name.
fn group_role(app: &App, id: &str) -> Result<Role, ScimError> {
    role_named(id, &app.sso.groups)
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "", format!("No role of staff is named or mapped by the group '{id}' (JERP_SSO_GROUP_ROLES)")))
}

async fn group(app: &App, role: Role, members: bool) -> Value {
    let data = app.data.read().await;
    group_json(&data.db, role, &app.sso.groups, members)
}

async fn list_groups(app: &App, q: &HashMap<String, String>) -> Result<Value, ScimError> {
    let members = !q.get("excludedAttributes").is_some_and(|a| a.to_ascii_lowercase().contains("members"));
    let roles: Vec<Role> = match read_filter(q.get("filter").map(String::as_str).unwrap_or(""))? {
        None => Role::STAFF.iter().filter_map(|r| Role::parse(r)).collect(),
        Some((attr, value)) if attr == "displayname" || attr == "id" => role_named(&value, &app.sso.groups).into_iter().collect(),
        Some(_) => return Err(error(StatusCode::BAD_REQUEST, "invalidFilter", "Groups are found by displayName or id")),
    };
    let data = app.data.read().await;
    let all = roles.into_iter().map(|r| group_json(&data.db, r, &app.sso.groups, members)).collect();
    Ok(paged(all, q))
}

fn member_ids(v: &Value) -> Vec<String> {
    match v {
        Value::Array(list) => list.iter().filter_map(|m| m.get("value").and_then(Value::as_str).map(str::to_string)).collect(),
        Value::Object(_) => v.get("value").and_then(Value::as_str).map(str::to_string).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Give a member the role of a group (`add`), or take it away (the default
/// role). Members JERP does not know, and administrators (unless allowed),
/// are left out.
async fn member(app: &App, user_id: &str, role: Role, add: bool) -> Result<(), ScimError> {
    // As `change_user`: once more when the account changed meanwhile.
    let mut tries = 0;
    loop {
        tries += 1;
        let Ok((before, rev)) = user_at(app, user_id).await else { return Ok(()) };
        let to = match (add, before.role == role) {
            (true, _) => role,
            (false, true) => app.sso.scim.default_role,
            (false, false) => return Ok(()),
        };
        if before.role == to {
            return Ok(());
        }
        if guard(app, Some(&before), Some(to)).is_err() {
            app.events.warn(format!("Provisioning left the role of {} as it is (administrators are not changed)", before.username));
            return Ok(());
        }
        let mut rec = serde_json::to_value(&before).map_err(|e| error(StatusCode::INTERNAL_SERVER_ERROR, "", e.to_string()))?;
        rec["role"] = json!(to.as_str());
        match save(app, rec, format!("role {} → {to}", before.role), Some(rev)).await {
            Err(e) if changed(&e) && tries < 2 => continue,
            saved => return saved.map(|_| ()),
        }
    }
}

/// The members of a group become exactly `ids`.
async fn replace_members(app: &App, role: Role, ids: &[String]) -> Result<(), ScimError> {
    let current: Vec<String> = app.data.read().await.db.users.iter().filter(|u| u.role == role).map(|u| u.id.to_string()).collect();
    for id in ids {
        member(app, id, role, true).await?;
    }
    for id in current.iter().filter(|c| !ids.contains(c)) {
        member(app, id, role, false).await?;
    }
    Ok(())
}

async fn patch_group(app: &App, role: Role, sent: &Value) -> Result<(), ScimError> {
    for op in operations(sent)? {
        let path = op.path.as_deref().unwrap_or("");
        let members = match path {
            "" => op.value.get("members").map(member_ids),
            "members" => Some(member_ids(&op.value)),
            _ => None,
        };
        match (op.kind.as_str(), members) {
            ("remove", _) if path.starts_with("members[") => {
                let inner = path.trim_start_matches("members[").trim_end_matches(']');
                if let Some((_, id)) = read_filter(inner)? {
                    member(app, &id, role, false).await?;
                }
            }
            ("remove", Some(ids)) if path == "members" && op.value.is_null() && ids.is_empty() => replace_members(app, role, &[]).await?,
            ("remove", Some(ids)) => {
                for id in ids {
                    member(app, &id, role, false).await?;
                }
            }
            ("replace", Some(ids)) => replace_members(app, role, &ids).await?,
            ("add", Some(ids)) => {
                for id in ids {
                    member(app, &id, role, true).await?;
                }
            }
            // displayName and the like: groups are JERP's roles.
            _ => {}
        }
    }
    Ok(())
}

// ───────────────────────── requests ─────────────────────────

/// `/scim/v2/<path>`.
pub async fn handle(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    method: Method,
    Path(path): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let from = crate::throttle::client_address(peer, &headers);
    let result = match authorize(&app, &headers, from) {
        Ok(()) => route(&app, method.as_str(), &path, &q, &body).await,
        Err(e) => Err(e),
    };
    match result {
        Ok((status, body)) => answer(status, body.as_ref()),
        Err(e) => {
            let mut v = json!({ "schemas": [ERROR_SCHEMA], "status": e.status.as_u16().to_string(), "detail": e.detail });
            if !e.kind.is_empty() {
                v["scimType"] = json!(e.kind);
            }
            answer(e.status, Some(&v))
        }
    }
}

fn authorize(app: &App, headers: &HeaderMap, from: IpAddr) -> Result<(), ScimError> {
    if let Some(e) = &app.sso.config_error {
        return Err(error(StatusCode::SERVICE_UNAVAILABLE, "", format!("Provisioning is off because a setting is wrong: {e}")));
    }
    if let Some(wait) = app.sso.blocked(from) {
        let msg = format!("Too many wrong tokens from your network. Try again in {} minutes.", wait.as_secs() / 60 + 1);
        return Err(error(StatusCode::TOO_MANY_REQUESTS, "", msg));
    }
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .map(str::trim)
        .unwrap_or("");
    if given.starts_with(TOKEN_PREFIX) && token_works(app, &sha256_hex(given)) {
        return Ok(());
    }
    app.sso.count_failure(from);
    Err(error(StatusCode::UNAUTHORIZED, "", "Send Authorization: Bearer <SCIM token> (Server console → Single sign-on)"))
}

async fn route(app: &App, method: &str, path: &str, q: &HashMap<String, String>, body: &[u8]) -> Answer {
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let sent = || -> Result<Value, ScimError> {
        serde_json::from_slice(body).map_err(|e| error(StatusCode::BAD_REQUEST, "invalidSyntax", format!("The request is not JSON: {e}")))
    };
    let groups = &app.sso.groups;
    match (method, parts.as_slice()) {
        ("GET", ["ServiceProviderConfig"]) => ok(service_provider_config()),
        ("GET", ["ResourceTypes"]) => ok(resource_types()),
        ("GET", ["Schemas"]) => {
            let list = vec![json!({ "id": USER_SCHEMA, "name": "User" }), json!({ "id": GROUP_SCHEMA, "name": "Group" })];
            ok(paged(list, &HashMap::new()))
        }
        ("GET", ["Users"]) => ok(list_users(app, q).await?),
        ("POST", ["Users"]) => Ok((StatusCode::CREATED, Some(create_user(app, &sent()?).await?))),
        ("GET", ["Users", id]) => ok(user_json(&user(app, id).await?, groups)),
        ("PUT", ["Users", id]) => ok(change_user(app, id, Changes::from_resource(&sent()?, groups)?).await?),
        ("PATCH", ["Users", id]) => ok(change_user(app, id, Changes::from_patch(&sent()?, groups)?).await?),
        // Never deleted: switched off, so its history stays.
        ("DELETE", ["Users", id]) => {
            change_user(app, id, Changes { active: Some(false), ..Changes::default() }).await?;
            Ok((StatusCode::NO_CONTENT, None))
        }
        ("GET", ["Groups"]) => ok(list_groups(app, q).await?),
        ("POST", ["Groups"]) => {
            let sent = sent()?;
            let name = sent.get("displayName").and_then(Value::as_str).unwrap_or("");
            let role = group_role(app, name)?;
            for id in sent.get("members").map(member_ids).unwrap_or_default() {
                member(app, &id, role, true).await?;
            }
            Ok((StatusCode::CREATED, Some(group(app, role, true).await)))
        }
        ("GET", ["Groups", id]) => {
            let members = !q.get("excludedAttributes").is_some_and(|a| a.to_ascii_lowercase().contains("members"));
            ok(group(app, group_role(app, id)?, members).await)
        }
        ("PUT", ["Groups", id]) => {
            let role = group_role(app, id)?;
            let ids = sent()?.get("members").map(member_ids).unwrap_or_default();
            replace_members(app, role, &ids).await?;
            ok(group(app, role, true).await)
        }
        ("PATCH", ["Groups", id]) => {
            let role = group_role(app, id)?;
            patch_group(app, role, &sent()?).await?;
            ok(group(app, role, true).await)
        }
        // A role cannot be deleted; its people keep it.
        ("DELETE", ["Groups", id]) => group_role(app, id).map(|_| (StatusCode::NO_CONTENT, None)),
        _ => Err(error(StatusCode::NOT_FOUND, "", "Unknown SCIM resource")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups() -> Vec<(String, Role)> {
        crate::sso::parse_group_roles("erp-finance=Accountant;erp-sales=Sales").unwrap()
    }

    #[test]
    fn patches_of_identity_providers_are_understood() {
        // As one provider sends them: no path, values as text.
        let sent = json!({ "schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"], "Operations": [
            { "op": "Replace", "path": "active", "value": "False" },
            { "op": "replace", "path": "emails[type eq \"work\"].value", "value": "Anna@Example.com" },
            { "op": "Add", "value": { "name.givenName": "Anna", "name.familyName": "Berg" } },
            { "op": "add", "path": "roles", "value": [{ "value": "erp-finance" }] },
            { "op": "replace", "path": "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User:department", "value": "Finance" },
        ]});
        let c = Changes::from_patch(&sent, &groups()).expect("a valid patch");
        assert_eq!(c.active, Some(false));
        assert_eq!(c.email.as_deref(), Some("Anna@Example.com"));
        assert_eq!(c.full_name().as_deref(), Some("Anna Berg"));
        assert_eq!(c.role, Some(Role::Accountant));
        let bad = json!({ "Operations": [{ "op": "move", "path": "active" }] });
        assert!(Changes::from_patch(&bad, &groups()).is_err());
        let not_a_role = json!({ "Operations": [{ "op": "add", "path": "roles", "value": [{ "value": "nobody" }] }] });
        assert!(Changes::from_patch(&not_a_role, &groups()).is_err());
        let portal = json!({ "Operations": [{ "op": "add", "path": "roles", "value": "Customer" }] });
        assert!(Changes::from_patch(&portal, &groups()).is_err(), "portal roles are never given");
    }

    #[test]
    fn new_accounts_take_what_the_resource_says() {
        let sent = json!({
            "schemas": [USER_SCHEMA], "userName": "anna.berg@example.com", "externalId": "x1",
            "name": { "givenName": "Anna", "familyName": "Berg" }, "displayName": "Anna B.",
            "emails": [{ "value": "private@example.org", "type": "home" }, { "value": "anna.berg@example.com", "type": "work", "primary": true }],
            "active": true,
        });
        let c = Changes::from_resource(&sent, &groups()).unwrap();
        let rec = record(None, &c, Role::Employee).unwrap();
        assert_eq!(rec["username"], "anna.berg@example.com");
        assert_eq!(rec["full_name"], "Anna B.", "displayName first");
        assert_eq!(rec["email"], "anna.berg@example.com", "the primary address");
        assert_eq!(rec["role"], "Employee", "the default role");
        assert_eq!(rec["active"], true);
        let bare = record(None, &Changes { username: Some("x".into()), ..Changes::default() }, Role::Sales).unwrap();
        assert_eq!((bare["full_name"].as_str(), bare["role"].as_str()), (Some("x"), Some("Sales")));
    }

    #[test]
    fn filters_find_accounts_by_name() {
        assert_eq!(read_filter("userName eq \"Anna@Example.com\"").unwrap(), Some(("username".into(), "Anna@Example.com".into())));
        assert_eq!(read_filter("displayName eq \"a \\\"b\\\"\"").unwrap(), Some(("displayname".into(), "a \"b\"".into())));
        assert!(matches!(read_filter(""), Ok(None)));
        assert!(read_filter("userName co \"a\"").is_err());
        assert!(read_filter("userName eq a").is_err());
        let list = paged((0..250).map(|n| json!(n)).collect(), &HashMap::from([("startIndex".to_string(), "201".to_string())]));
        assert_eq!((list["totalResults"].as_u64(), list["itemsPerPage"].as_u64(), list["Resources"][0].as_u64()), (Some(250), Some(50), Some(200)));
    }

    #[test]
    fn settings_keep_administrators_out_by_default() {
        let get = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()).unwrap_or_default();
        let s = Settings::parse(&get(&[])).unwrap();
        assert!(s.default_role == Role::Employee && !s.manage_admins);
        assert!(Settings::parse(&get(&[("JERP_SCIM_DEFAULT_ROLE", "admin")])).is_err());
        assert!(Settings::parse(&get(&[("JERP_SCIM_DEFAULT_ROLE", "admin"), ("JERP_SCIM_MANAGE_ADMINS", "1")])).is_ok());
        assert!(Settings::parse(&get(&[("JERP_SCIM_DEFAULT_ROLE", "Customer")])).is_err());
    }
}
