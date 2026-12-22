//! Single sign-on with OpenID Connect, and what provisioning ([`crate::scim`])
//! shares with it: the group → role mapping, failure counts and the log.
//!
//! **Signing in** (authorization code flow with PKCE): the button on the
//! sign-in page opens `GET /sso/start`, which sends the browser to the
//! provider with a random `state`, `nonce` and PKCE challenge. They are kept
//! here (only the hash of `state`), for 10 minutes, once each, together with
//! the hash of a random value in a cookie of this browser (`jerp_sso`), so a
//! sign-in started in one browser cannot be finished in another. The provider
//! sends the browser back to `GET /sso/callback` (fixed by the settings), the
//! server exchanges the code (with the PKCE verifier and the client secret)
//! and checks the ID token: its signature (RS256, RS384, RS512, PS256 or ES256
//! with a key of the provider's published keys), issuer, audience, expiry and
//! nonce. The account is the one linked to the person's identity at the
//! provider (issuer and subject, kept in `sso_links`), else the one staff
//! account with their (confirmed) e-mail address, which is then linked. New
//! accounts are only made when the settings ask for it, with the role of the
//! person's groups. Switched-off accounts and portal accounts are refused.
//!
//! The browser comes back to `/#sso=<ticket>`: a one-time ticket (2 minutes,
//! bound to the same cookie) with which the web app finishes the sign-in
//! through `POST /api/sso_finish`, which starts a normal session. Sign-ins
//! under way and tickets live in memory only: after a restart the person
//! reads "Sign-in expired, please start again" and starts once more. JERP's own
//! second factor is asked for there when the person has it on, unless the
//! provider confirmed a second factor (`amr`) or the settings trust the
//! provider with it. Sessions from single sign-on skip the password age, and,
//! when the provider confirmed a second factor, the company's two-factor rule.
//!
//! Failed attempts count per address; after [`MOST_FAILURES`] in 15 minutes
//! the address waits. Sign-ins, refusals and provisioning changes are written
//! to `identity_log` (Server console → Single sign-on).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use jerp_core::files::{base64_decode, base64_encode};
use jerp_core::{Command, Database, EntityKind, Id, LoginResult, Role, User};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::api::{failure, json as to_json, reply, Failure};
use crate::mfa::{hex, random_bytes, sha256_hex};
use crate::{commands, setting, throttle, App, MAINTENANCE};

/// The cookie that binds a sign-in to the browser that started it.
const BINDING_COOKIE: &str = "jerp_sso";
/// How long a started sign-in waits for the provider.
const PENDING_FOR: Duration = Duration::from_secs(10 * 60);
/// How long the web app has to finish a sign-in after coming back.
const TICKET_FOR: Duration = Duration::from_secs(2 * 60);
/// Most sign-ins waiting at a time (each holds a few hundred bytes).
const MOST_WAITING: usize = 10_000;
/// Most sign-ins waiting that one address started, so that nobody fills
/// the list and keeps everybody else from signing in.
const WAITING_PER_ADDRESS: usize = 100;
/// The provider's settings and keys are read again after this time.
const DISCOVERY_FOR: Duration = Duration::from_secs(60 * 60);
/// An unknown key reads the keys again, at most this often.
const KEYS_AGAIN: Duration = Duration::from_secs(60);
/// Clocks differ a little (seconds).
const SKEW: i64 = 120;
/// Failures from one address in [`FAILURE_WINDOW`] before it has to wait.
const MOST_FAILURES: u32 = 30;
const FAILURE_WINDOW: Duration = Duration::from_secs(15 * 60);
/// Wrong two-factor codes for one ticket.
const CODE_TRIES: u32 = 5;
/// Largest answer read from the provider.
const MAX_ANSWER: usize = 1024 * 1024;
/// Who the audit log names for accounts made on first sign-in.
pub const SSO_USER: &str = "sso";
/// What a person reads when their sign-in is no longer known: too old, used
/// already, or started before the server restarted (sign-ins under way are
/// kept in memory only).
const EXPIRED: &str = "Sign-in expired, please start again.";

/// Who may still sign in with a password.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PasswordSignIn {
    Everyone,
    Admins,
    Nobody,
}

impl PasswordSignIn {
    fn as_str(self) -> &'static str {
        match self {
            PasswordSignIn::Everyone => "everyone",
            PasswordSignIn::Admins => "admins",
            PasswordSignIn::Nobody => "nobody",
        }
    }
}

/// The OpenID Connect settings (`JERP_OIDC_*`).
#[derive(Clone)]
pub struct Oidc {
    /// Shown on the button: "Sign in with …".
    pub name: String,
    pub issuer: String,
    pub client_id: String,
    client_secret: String,
    pub redirect_uri: String,
    pub scopes: String,
    /// Allowed e-mail domains (lower case); empty: any.
    pub domains: Vec<String>,
    /// The claim with the person's groups (a dotted path for nested claims).
    pub groups_claim: String,
    /// Make an account on first sign-in.
    pub create_users: bool,
    /// The role of new accounts whose groups map to none.
    pub default_role: Option<Role>,
    /// The provider checks a second factor: JERP never asks for its own.
    pub trust_mfa: bool,
    pub password: PasswordSignIn,
}

/// `1`, `true`, `yes` or `on`.
pub fn flag(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

/// A role of staff, named in any case (never a portal role).
pub fn staff_role(name: &str) -> Option<Role> {
    Role::STAFF.iter().find(|r| r.eq_ignore_ascii_case(name.trim())).and_then(|r| Role::parse(r))
}

/// Is this a role of staff (not a portal account)?
pub fn is_staff(role: Role) -> bool {
    Role::STAFF.contains(&role.as_str())
}

/// `JERP_SSO_GROUP_ROLES`: `group=Role` pairs separated by `;` or line
/// breaks, the strongest first (a group name may hold `=` and `,`).
pub fn parse_group_roles(text: &str) -> Result<Vec<(String, Role)>, String> {
    text.split([';', '\n'])
        .map(str::trim)
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (group, role) = pair.rsplit_once('=').ok_or_else(|| format!("'{pair}' is not group=Role"))?;
            let role = staff_role(role).ok_or_else(|| format!("'{}' is not a role of staff ({})", role.trim(), Role::STAFF.join(", ")))?;
            match group.trim() {
                "" => Err(format!("'{pair}' names no group")),
                group => Ok((group.to_string(), role)),
            }
        })
        .collect()
}

/// The role of the first mapped group the person is in.
pub fn role_of_groups(map: &[(String, Role)], groups: &[String]) -> Option<Role> {
    map.iter().find(|(g, _)| groups.iter().any(|x| x.eq_ignore_ascii_case(g))).map(|(_, r)| *r)
}

/// A web address the server calls or sends people to: `https://` (plain
/// `http://` in development, or to a host in the own network).
fn check_address(url: &str, production: bool) -> Result<(), String> {
    if url.len() > 2000 || url.contains(char::is_whitespace) {
        return Err("this is not a web address".into());
    }
    let (plain, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => (false, rest),
        (None, Some(rest)) => (true, rest),
        _ => return Err("the address must start with https://".into()),
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").split(':').next().unwrap_or("");
    if host.is_empty() {
        return Err("the address has no host".into());
    }
    let own_network = match host.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.is_private() || ip.is_loopback(),
        Err(_) => !host.contains('.') || [".local", ".internal", ".lan"].iter().any(|end| host.ends_with(end)),
    };
    if plain && production && !own_network {
        return Err("use https:// (plain http:// only in development or in your own network)".into());
    }
    Ok(())
}

/// The OpenID Connect settings from `get` (`None`: not set up).
/// `public`: the address of the web app (`JERP_PUBLIC_URL`).
pub fn parse_oidc(get: &dyn Fn(&str) -> String, production: bool, public: Option<String>) -> Result<Option<Oidc>, String> {
    let issuer = get("JERP_OIDC_ISSUER").trim().trim_end_matches('/').to_string();
    let client_id = get("JERP_OIDC_CLIENT_ID").trim().to_string();
    if issuer.is_empty() && client_id.is_empty() {
        return Ok(None);
    }
    if issuer.is_empty() || client_id.is_empty() {
        return Err("Set both JERP_OIDC_ISSUER and JERP_OIDC_CLIENT_ID".into());
    }
    check_address(&issuer, production).map_err(|e| format!("JERP_OIDC_ISSUER: {e}"))?;
    let redirect_uri = match get("JERP_OIDC_REDIRECT_URL").trim() {
        "" => public
            .map(|url| format!("{}/sso/callback", url.trim_end_matches('/')))
            .ok_or("Set JERP_PUBLIC_URL (or JERP_OIDC_REDIRECT_URL): the provider sends people back to <address>/sso/callback")?,
        url => url.to_string(),
    };
    check_address(&redirect_uri, production).map_err(|e| format!("JERP_OIDC_REDIRECT_URL: {e}"))?;
    if !redirect_uri.ends_with("/sso/callback") {
        return Err("JERP_OIDC_REDIRECT_URL must end with /sso/callback".into());
    }
    let password = match get("JERP_OIDC_PASSWORD_SIGN_IN").trim().to_ascii_lowercase().as_str() {
        "" | "1" | "true" | "yes" | "on" | "everyone" => PasswordSignIn::Everyone,
        "admins" | "admin" => PasswordSignIn::Admins,
        "0" | "false" | "no" | "off" | "nobody" => PasswordSignIn::Nobody,
        other => return Err(format!("JERP_OIDC_PASSWORD_SIGN_IN: '{other}': use 1, admins or 0")),
    };
    let default_role = match get("JERP_OIDC_DEFAULT_ROLE").trim() {
        "" => None,
        r => Some(staff_role(r).ok_or_else(|| format!("JERP_OIDC_DEFAULT_ROLE: '{r}' is not a role of staff"))?),
    };
    let domains = get("JERP_OIDC_DOMAINS")
        .split([',', ';', ' '])
        .map(|d| d.trim().trim_start_matches('@').to_ascii_lowercase())
        .filter(|d| !d.is_empty())
        .collect();
    let name: String = get("JERP_OIDC_NAME").trim().chars().take(60).collect();
    let scopes = get("JERP_OIDC_SCOPES").split_whitespace().collect::<Vec<_>>().join(" ");
    let scopes = match scopes.as_str() {
        "" => "openid email profile".to_string(),
        s if s.split(' ').any(|x| x == "openid") => s.to_string(),
        s => format!("openid {s}"),
    };
    let groups_claim = get("JERP_OIDC_GROUPS_CLAIM").trim().to_string();
    Ok(Some(Oidc {
        name: if name.is_empty() { "single sign-on".into() } else { name },
        issuer,
        client_id,
        client_secret: get("JERP_OIDC_CLIENT_SECRET").trim().to_string(),
        redirect_uri,
        scopes,
        domains,
        groups_claim: if groups_claim.is_empty() { "groups".into() } else { groups_claim },
        create_users: flag(&get("JERP_OIDC_CREATE_USERS")),
        default_role,
        trust_mfa: flag(&get("JERP_OIDC_TRUST_MFA")),
        password,
    }))
}

// ───────────────────────── tokens and keys ─────────────────────────

/// Base64url without padding (JWT, PKCE).
pub fn b64url(bytes: &[u8]) -> String {
    base64_encode(bytes).trim_end_matches('=').replace('+', "-").replace('/', "_")
}

fn b64url_decode(text: &str) -> Option<Vec<u8>> {
    if !text.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
        return None;
    }
    base64_decode(text).ok()
}

/// Equal, in a time that does not depend on where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A public key of the provider.
#[derive(Clone)]
pub enum Key {
    Rsa { n: Vec<u8>, e: Vec<u8> },
    /// An uncompressed P-256 point.
    P256(Vec<u8>),
}

#[derive(Clone)]
pub struct Jwk {
    kid: Option<String>,
    key: Key,
}

/// The signing keys of a JWK set (others are left out).
pub fn read_jwks(doc: &Value) -> Vec<Jwk> {
    doc.get("keys").and_then(Value::as_array).map(|keys| keys.iter().filter_map(read_jwk).collect()).unwrap_or_default()
}

fn read_jwk(k: &Value) -> Option<Jwk> {
    if k.get("use").and_then(Value::as_str).is_some_and(|u| u != "sig") {
        return None;
    }
    let field = |name: &str| k.get(name).and_then(Value::as_str).and_then(b64url_decode);
    let unsigned = |bytes: Vec<u8>| bytes.into_iter().skip_while(|b| *b == 0).collect::<Vec<u8>>();
    let key = match k.get("kty").and_then(Value::as_str)? {
        "RSA" => Key::Rsa { n: unsigned(field("n")?), e: unsigned(field("e")?) },
        "EC" if k.get("crv").and_then(Value::as_str) == Some("P-256") => {
            let (x, y) = (field("x")?, field("y")?);
            if x.len() != 32 || y.len() != 32 {
                return None;
            }
            Key::P256([&[4u8][..], x.as_slice(), y.as_slice()].concat())
        }
        _ => return None,
    };
    Some(Jwk { kid: k.get("kid").and_then(Value::as_str).map(str::to_string), key })
}

/// The key a token names (by `kid`; without one, the only key of its type).
fn find_key(keys: &[Jwk], kid: Option<&str>, alg: &str) -> Option<Key> {
    let fits = |k: &&Jwk| matches!((&k.key, alg.as_bytes().first()), (Key::Rsa { .. }, Some(b'R' | b'P')) | (Key::P256(_), Some(b'E')));
    match kid {
        Some(kid) => keys.iter().filter(fits).find(|k| k.kid.as_deref() == Some(kid)).map(|k| k.key.clone()),
        None => {
            let mut fitting = keys.iter().filter(fits);
            match (fitting.next(), fitting.next()) {
                (Some(k), None) => Some(k.key.clone()),
                _ => None,
            }
        }
    }
}

/// A signed JWT, read but not yet checked.
pub struct Jwt {
    pub alg: String,
    pub kid: Option<String>,
    pub claims: Value,
    signed: String,
    signature: Vec<u8>,
}

pub fn read_jwt(token: &str) -> Result<Jwt, String> {
    let bad = || "The ID token is not a signed JWT".to_string();
    if token.len() > 64 * 1024 {
        return Err(bad());
    }
    let mut parts = token.split('.');
    let (Some(h), Some(c), Some(s), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(bad());
    };
    let object = |part: &str| b64url_decode(part).and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(Value::is_object);
    let (Some(header), Some(claims), Some(signature)) = (object(h), object(c), b64url_decode(s)) else {
        return Err(bad());
    };
    // Header parameters that must be understood (RFC 7515): none are.
    if header.get("crit").is_some() {
        return Err("The ID token has critical header parameters".into());
    }
    Ok(Jwt {
        alg: header.get("alg").and_then(Value::as_str).unwrap_or("").to_string(),
        kid: header.get("kid").and_then(Value::as_str).map(str::to_string),
        claims,
        signed: format!("{h}.{c}"),
        signature,
    })
}

/// Check the signature of a token. Only asymmetric algorithms: never
/// `none`, never a shared secret.
pub fn verify(jwt: &Jwt, key: &Key) -> Result<(), String> {
    use ring::signature as sig;
    let (message, signature) = (jwt.signed.as_bytes(), jwt.signature.as_slice());
    let rsa = |params: &sig::RsaParameters, n: &[u8], e: &[u8]| sig::RsaPublicKeyComponents { n, e }.verify(params, message, signature).is_ok();
    let ok = match (jwt.alg.as_str(), key) {
        ("RS256", Key::Rsa { n, e }) => rsa(&sig::RSA_PKCS1_2048_8192_SHA256, n.as_slice(), e.as_slice()),
        ("RS384", Key::Rsa { n, e }) => rsa(&sig::RSA_PKCS1_2048_8192_SHA384, n.as_slice(), e.as_slice()),
        ("RS512", Key::Rsa { n, e }) => rsa(&sig::RSA_PKCS1_2048_8192_SHA512, n.as_slice(), e.as_slice()),
        ("PS256", Key::Rsa { n, e }) => rsa(&sig::RSA_PSS_2048_8192_SHA256, n.as_slice(), e.as_slice()),
        ("ES256", Key::P256(point)) => sig::UnparsedPublicKey::new(&sig::ECDSA_P256_SHA256_FIXED, point.as_slice()).verify(message, signature).is_ok(),
        (alg, _) => return Err(format!("The ID token is signed with '{alg}'; JERP accepts RS256, RS384, RS512, PS256 and ES256")),
    };
    if ok {
        Ok(())
    } else {
        Err("The signature of the ID token is not valid".into())
    }
}

/// What the claims of an ID token must say.
pub struct Expected<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    pub nonce: &'a str,
    /// Seconds since 1970.
    pub now: i64,
}

pub fn check_claims(c: &Value, x: &Expected) -> Result<(), String> {
    let text = |k: &str| c.get(k).and_then(Value::as_str);
    let number = |k: &str| c.get(k).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)));
    if text("iss") != Some(x.issuer) {
        return Err(format!("The ID token comes from another issuer ({})", text("iss").unwrap_or("none")));
    }
    let audiences: Vec<&str> = match c.get("aud") {
        Some(Value::String(a)) => vec![a.as_str()],
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if !audiences.contains(&x.client_id) {
        return Err("The ID token is meant for another application (aud)".into());
    }
    match text("azp") {
        Some(azp) if azp != x.client_id => return Err("The ID token was issued to another application (azp)".into()),
        None if audiences.len() > 1 => return Err("The ID token names several audiences but no azp".into()),
        _ => {}
    }
    let exp = number("exp").ok_or("The ID token has no expiry")?;
    if x.now > exp + SKEW {
        return Err("The ID token has expired (is the server's clock right?)".into());
    }
    let iat = number("iat").ok_or("The ID token has no issue time")?;
    if iat > x.now + SKEW || number("nbf").is_some_and(|nbf| nbf > x.now + SKEW) {
        return Err("The ID token is not valid yet (is the server's clock right?)".into());
    }
    if x.nonce.is_empty() || !same(text("nonce").unwrap_or("").as_bytes(), x.nonce.as_bytes()) {
        return Err("The ID token belongs to another sign-in (nonce)".into());
    }
    if text("sub").is_none_or(str::is_empty) {
        return Err("The ID token names nobody (sub)".into());
    }
    Ok(())
}

/// Who signed in, as the ID token says.
#[derive(Clone, Default)]
pub struct Identity {
    pub subject: String,
    /// Lower case; empty when not sent.
    pub email: String,
    pub email_verified: Option<bool>,
    pub name: String,
    pub username: String,
    pub groups: Vec<String>,
    /// The provider confirmed a second factor (`amr`).
    pub mfa: bool,
}

/// A claim by name, or by a dotted path into nested claims (`realm_access.roles`).
fn claim<'a>(c: &'a Value, path: &str) -> Option<&'a Value> {
    c.get(path).or_else(|| path.split('.').try_fold(c, |v, part| v.get(part)))
}

pub fn identity(c: &Value, groups_claim: &str) -> Identity {
    let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let email_verified = match c.get("email_verified") {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::String(s)) => Some(s.eq_ignore_ascii_case("true")),
        _ => None,
    };
    let full = format!("{} {}", text("given_name"), text("family_name")).trim().to_string();
    let groups = match claim(c, groups_claim) {
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).take(1000).map(str::to_string).collect(),
        Some(Value::String(g)) => vec![g.clone()],
        _ => Vec::new(),
    };
    // RFC 8176: a second factor (something held or measured) next to a
    // password or PIN, or the provider says it was several factors.
    let amr: Vec<&str> = c.get("amr").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let has = |list: &[&str]| amr.iter().any(|m| list.contains(m));
    let held = ["otp", "hwk", "swk", "sms", "tel", "sc", "pop", "fpt", "face", "iris", "retina", "vbm"];
    let mfa = has(&["mfa", "mca"]) || (has(&held) && has(&["pwd", "pin", "kba"]));
    Identity {
        subject: text("sub"),
        email: text("email").to_lowercase(),
        email_verified,
        name: if text("name").is_empty() { full } else { text("name") },
        username: text("preferred_username"),
        groups,
        mfa,
    }
}

// ───────────────────────── accounts ─────────────────────────

/// The account `who` signs in to: the one linked to their identity (`linked`:
/// its id and username when linked, a stale link is ignored), else the one
/// staff account with their e-mail address. `None`: there is none.
pub fn account_for(db: &Database, linked: Option<(Id, String)>, who: &Identity, domains: &[String]) -> Result<Option<User>, String> {
    if who.email_verified == Some(false) {
        return Err("The sign-in provider has not confirmed your e-mail address".into());
    }
    if !domains.is_empty() {
        let domain = who.email.rsplit_once('@').map(|(_, d)| d).unwrap_or("");
        if !domains.iter().any(|d| d == domain) {
            return Err(format!("Accounts of '{domain}' cannot sign in to this company"));
        }
    }
    let linked = linked.and_then(|(id, name)| db.get::<User>(id).filter(|u| u.username.eq_ignore_ascii_case(&name)).cloned());
    let found = match linked {
        Some(u) => Some(u),
        None if who.email.is_empty() => return Err("The sign-in provider did not send your e-mail address".into()),
        None => {
            let with_address: Vec<&User> = db.users.iter().filter(|u| is_staff(u.role) && u.email.trim().eq_ignore_ascii_case(&who.email)).collect();
            let active: Vec<&User> = with_address.iter().copied().filter(|u| u.active).collect();
            let by_address = match (active.as_slice(), with_address.first()) {
                ([one], _) => Some((*one).clone()),
                ([], Some(off)) => Some((*off).clone()),
                ([], None) => None,
                _ => return Err(format!("Several accounts have the e-mail address {}. Ask an administrator to give each its own.", who.email)),
            };
            // An administrator's account is not taken over by an address the
            // provider does not vouch for (some let people type in their own).
            if by_address.as_ref().is_some_and(|u| u.role == Role::Admin) && who.email_verified != Some(true) {
                return Err("An administrator's account is linked to single sign-on only when the sign-in provider confirms the e-mail address (email_verified). Sign in with your password.".into());
            }
            by_address
        }
    };
    match found {
        Some(u) if !u.active => Err("Your JERP account is switched off. Ask an administrator.".into()),
        Some(u) if !is_staff(u.role) => Err("Portal accounts sign in with their password".into()),
        other => Ok(other),
    }
}

/// A new account for `who` (for [`Command::Save`]): a free username from
/// their preferred username or e-mail address.
pub fn new_account(db: &Database, who: &Identity, role: Role) -> Value {
    let wanted = if who.username.is_empty() { who.email.as_str() } else { who.username.as_str() };
    let base: String = wanted
        .split('@')
        .next()
        .unwrap_or("")
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(40)
        .collect();
    let base = if base.is_empty() { "user".to_string() } else { base };
    let username = std::iter::once(base.clone())
        .chain((2..10_000).map(|n| format!("{base}{n}")))
        .find(|name| db.user_by_name(name).is_none())
        .unwrap_or_else(|| format!("{base}-{}", hex(&random_bytes(4))));
    let full_name = if who.name.is_empty() { who.email.clone() } else { who.name.clone() };
    json!({ "id": 0, "username": username, "full_name": full_name, "email": who.email, "role": role.as_str(), "active": true })
}

// ───────────────────────── the state ─────────────────────────

/// What the provider published, as last read.
#[derive(Clone)]
struct Provider {
    issuer: String,
    authorize: String,
    token: String,
    jwks_uri: String,
    /// The client secret goes in the `Authorization` header (else in the form).
    basic_auth: bool,
    keys: Vec<Jwk>,
    read: Instant,
    keys_read: Instant,
}

/// A sign-in sent to the provider.
struct Pending {
    nonce: String,
    verifier: String,
    /// Hash of the browser's cookie value.
    binding: String,
    until: Instant,
    /// Who started it (at most [`WAITING_PER_ADDRESS`] at a time).
    from: IpAddr,
}

/// A sign-in the web app still has to finish.
#[derive(Clone)]
struct Ticket {
    user: Id,
    /// [`User::session_key`] when checked: the account must not change meanwhile.
    key: String,
    mfa: bool,
    need_code: bool,
    binding: String,
    until: Instant,
    tries: u32,
}

#[derive(Default)]
struct Status {
    last_error: Option<(String, String)>,
    last_sign_in: Option<(String, String)>,
    ok: u64,
    failed: u64,
}

/// Single sign-on and provisioning: settings and what is going on.
pub struct Sso {
    pub oidc: Option<Oidc>,
    /// A wrong setting: single sign-on and provisioning are off.
    pub config_error: Option<String>,
    /// `JERP_SSO_GROUP_ROLES`.
    pub groups: Vec<(String, Role)>,
    pub scim: crate::scim::Settings,
    production: bool,
    http: Option<reqwest::Client>,
    provider: tokio::sync::Mutex<Option<Provider>>,
    pending: Mutex<HashMap<String, Pending>>,
    tickets: Mutex<HashMap<String, Ticket>>,
    /// Sessions from single sign-on (by id): did the provider confirm a second factor?
    sessions: Mutex<HashMap<String, bool>>,
    failures: Mutex<HashMap<IpAddr, (u32, Instant)>>,
    status: Mutex<Status>,
    /// The SCIM tokens that work, by hash.
    pub scim_tokens: Mutex<HashMap<String, crate::scim::Token>>,
}

pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Sso {
    pub fn from_env(production: bool) -> Sso {
        let get = |k: &str| setting(k, "");
        let mut errors = Vec::new();
        let oidc = parse_oidc(&get, production, crate::reset::public_url()).unwrap_or_else(|e| {
            errors.push(e);
            None
        });
        let groups = parse_group_roles(&get("JERP_SSO_GROUP_ROLES")).unwrap_or_else(|e| {
            errors.push(format!("JERP_SSO_GROUP_ROLES: {e}"));
            Vec::new()
        });
        let scim = crate::scim::Settings::parse(&get).unwrap_or_else(|e| {
            errors.push(e);
            crate::scim::Settings::default()
        });
        let http = match reqwest::Client::builder().timeout(Duration::from_secs(10)).redirect(reqwest::redirect::Policy::none()).build() {
            Ok(client) => Some(client),
            Err(e) => {
                errors.push(format!("No HTTPS client: {e}"));
                None
            }
        };
        let config_error = (!errors.is_empty()).then(|| errors.join("; "));
        Sso {
            oidc: oidc.filter(|_| config_error.is_none()),
            config_error,
            groups,
            scim,
            production,
            http,
            provider: tokio::sync::Mutex::new(None),
            pending: Mutex::default(),
            tickets: Mutex::default(),
            sessions: Mutex::default(),
            failures: Mutex::default(),
            status: Mutex::default(),
            scim_tokens: Mutex::default(),
        }
    }

    /// Create the tables, and read the sessions and SCIM tokens.
    pub async fn init(&self, app: &App) -> Result<(), String> {
        let statements = [
            "CREATE TABLE IF NOT EXISTS sso_links (
                 issuer   TEXT NOT NULL,
                 subject  TEXT NOT NULL,
                 user_id  BIGINT NOT NULL,
                 username TEXT NOT NULL DEFAULT '',
                 created  TIMESTAMPTZ NOT NULL DEFAULT now(),
                 PRIMARY KEY (issuer, subject)
             )",
            "CREATE INDEX IF NOT EXISTS sso_links_user ON sso_links (user_id)",
            "CREATE TABLE IF NOT EXISTS sso_sessions (
                 id      TEXT PRIMARY KEY,
                 mfa     BOOLEAN NOT NULL DEFAULT false,
                 created TIMESTAMPTZ NOT NULL DEFAULT now()
             )",
            "CREATE TABLE IF NOT EXISTS scim_tokens (
                 id         BIGSERIAL PRIMARY KEY,
                 name       TEXT NOT NULL,
                 hash       TEXT NOT NULL UNIQUE,
                 prefix     TEXT NOT NULL,
                 created    TIMESTAMPTZ NOT NULL DEFAULT now(),
                 created_by TEXT NOT NULL DEFAULT '',
                 last_used  TIMESTAMPTZ,
                 revoked    BOOLEAN NOT NULL DEFAULT false
             )",
            "CREATE TABLE IF NOT EXISTS identity_log (
                 id       BIGSERIAL PRIMARY KEY,
                 at       TIMESTAMPTZ NOT NULL DEFAULT now(),
                 kind     TEXT NOT NULL,
                 username TEXT NOT NULL DEFAULT '',
                 detail   TEXT NOT NULL DEFAULT '',
                 address  TEXT NOT NULL DEFAULT ''
             )",
            "DELETE FROM identity_log WHERE at < now() - interval '400 days'",
            "DELETE FROM sso_sessions WHERE id NOT IN (SELECT id FROM sessions)",
        ];
        for sql in statements {
            app.side.execute(sql, &[]).await?;
        }
        let rows = app.side.query("SELECT id, mfa FROM sso_sessions", &[]).await?;
        lock(&self.sessions).extend(rows.iter().map(|r| (r.get::<_, String>(0), r.get::<_, bool>(1))));
        crate::scim::load_tokens(app).await?;
        match (&self.config_error, &self.oidc) {
            (Some(e), _) => app.events.error(format!("Single sign-on and provisioning are off: {e}")),
            (None, Some(o)) => app.events.info(format!("Single sign-on with {} ({})", o.name, o.issuer)),
            (None, None) => {}
        }
        Ok(())
    }

    /// May `user` sign in with a password? Portal accounts (customers,
    /// suppliers) always do: single sign-on is for staff only.
    pub fn password_allowed(&self, user: &User) -> bool {
        if user.role.is_portal() {
            return true;
        }
        match self.oidc.as_ref().map(|o| o.password) {
            None | Some(PasswordSignIn::Everyone) => true,
            Some(PasswordSignIn::Admins) => user.role == Role::Admin,
            Some(PasswordSignIn::Nobody) => false,
        }
    }

    /// `Some` for a session from single sign-on: whether the provider
    /// confirmed a second factor.
    pub fn session_mfa(&self, token: Option<&str>) -> Option<bool> {
        token.and_then(|t| lock(&self.sessions).get(t).copied())
    }

    /// `Some(wait)` when `from` failed too often lately.
    pub fn blocked(&self, from: IpAddr) -> Option<Duration> {
        lock(&self.failures)
            .get(&from)
            .filter(|(n, since)| *n >= MOST_FAILURES && since.elapsed() < FAILURE_WINDOW)
            .map(|(_, since)| FAILURE_WINDOW.saturating_sub(since.elapsed()))
    }

    /// Count a failure from `from`.
    pub fn count_failure(&self, from: IpAddr) {
        let mut seen = lock(&self.failures);
        if seen.len() >= MOST_WAITING {
            seen.retain(|_, (_, since)| since.elapsed() < FAILURE_WINDOW);
        }
        let count = seen.entry(from).or_insert((0, Instant::now()));
        if count.1.elapsed() >= FAILURE_WINDOW {
            *count = (0, Instant::now());
        }
        count.0 += 1;
    }

    fn note_error(&self, message: &str) {
        let mut s = lock(&self.status);
        s.failed += 1;
        s.last_error = Some((crate::now(), message.to_string()));
    }

    /// Write an entry of `identity_log` (without waiting).
    pub fn log(&self, app: &App, kind: &'static str, username: &str, detail: &str, from: Option<IpAddr>) {
        let (side, username, detail) = (app.side.clone(), username.to_string(), detail.chars().take(500).collect::<String>());
        let address = from.map(|a| a.to_string()).unwrap_or_default();
        tokio::spawn(async move {
            let sql = "INSERT INTO identity_log (kind, username, detail, address) VALUES ($1, $2, $3, $4)";
            if let Err(e) = side.execute(sql, &[&kind, &username, &detail, &address]).await {
                tracing::warn!("cannot write the identity log: {e}");
            }
        });
    }

    fn client(&self) -> Result<&reqwest::Client, String> {
        self.http.as_ref().ok_or_else(|| "No HTTPS client".to_string())
    }

    /// GET a JSON document from the provider.
    async fn fetch(&self, url: &str) -> Result<Value, String> {
        let r = self.client()?.get(url).header(header::ACCEPT, "application/json").send().await.map_err(|e| format!("{url}: {e}"))?;
        read_answer(r, url).await
    }

    /// The provider's settings and keys (read again after an hour).
    async fn provider(&self, cfg: &Oidc) -> Result<Provider, String> {
        let mut slot = self.provider.lock().await;
        if let Some(p) = slot.as_ref().filter(|p| p.read.elapsed() < DISCOVERY_FOR) {
            return Ok(p.clone());
        }
        let p = self.discover(cfg).await?;
        *slot = Some(p.clone());
        Ok(p)
    }

    async fn discover(&self, cfg: &Oidc) -> Result<Provider, String> {
        let production = self.production;
        let doc = self.fetch(&format!("{}/.well-known/openid-configuration", cfg.issuer)).await?;
        let text = |k: &str| doc.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let issuer = text("issuer");
        if issuer.trim_end_matches('/') != cfg.issuer {
            return Err(format!("The provider names itself '{issuer}', not '{}' (JERP_OIDC_ISSUER)", cfg.issuer));
        }
        let (authorize, token, jwks_uri) = (text("authorization_endpoint"), text("token_endpoint"), text("jwks_uri"));
        for (name, url) in [("authorization_endpoint", &authorize), ("token_endpoint", &token), ("jwks_uri", &jwks_uri)] {
            check_address(url, production).map_err(|e| format!("The provider's {name}: {e}"))?;
        }
        // Without a list the provider takes the header (RFC 8414).
        let basic_auth = doc
            .get("token_endpoint_auth_methods_supported")
            .and_then(Value::as_array)
            .is_none_or(|m| m.iter().any(|x| x.as_str() == Some("client_secret_basic")) || !m.iter().any(|x| x.as_str() == Some("client_secret_post")));
        let keys = read_jwks(&self.fetch(&jwks_uri).await?);
        if keys.is_empty() {
            return Err("The provider publishes no signing keys JERP can use (RSA or P-256)".into());
        }
        Ok(Provider { issuer, authorize, token, jwks_uri, basic_auth, keys, read: Instant::now(), keys_read: Instant::now() })
    }

    /// The key that signed `jwt`. An unknown key reads the keys again (the
    /// provider may have changed them), at most once a minute.
    async fn key_for(&self, cfg: &Oidc, jwt: &Jwt) -> Result<Key, String> {
        let p = self.provider(cfg).await?;
        if let Some(k) = find_key(&p.keys, jwt.kid.as_deref(), &jwt.alg) {
            return Ok(k);
        }
        let mut slot = self.provider.lock().await;
        let Some(p) = slot.as_mut() else { return Err("The provider's keys are not known".into()) };
        if p.keys_read.elapsed() >= KEYS_AGAIN {
            p.keys_read = Instant::now();
            p.keys = read_jwks(&self.fetch(&p.jwks_uri).await?);
        }
        find_key(&p.keys, jwt.kid.as_deref(), &jwt.alg).ok_or_else(|| "The ID token is signed with a key the provider does not publish".into())
    }

    /// Exchange the code for tokens; returns the ID token.
    async fn exchange(&self, cfg: &Oidc, p: &Provider, code: &str, verifier: &str) -> Result<String, String> {
        let mut form = vec![("grant_type", "authorization_code"), ("code", code), ("redirect_uri", cfg.redirect_uri.as_str()), ("code_verifier", verifier)];
        let mut request = self.client()?.post(&p.token).header(header::ACCEPT, "application/json");
        match (cfg.client_secret.is_empty(), p.basic_auth) {
            (true, _) => form.push(("client_id", cfg.client_id.as_str())),
            (false, true) => {
                let pair = format!("{}:{}", url_encode(&cfg.client_id), url_encode(&cfg.client_secret));
                request = request.header(header::AUTHORIZATION, format!("Basic {}", base64_encode(pair.as_bytes())));
            }
            (false, false) => form.extend([("client_id", cfg.client_id.as_str()), ("client_secret", cfg.client_secret.as_str())]),
        }
        let body = form.iter().map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v))).collect::<Vec<_>>().join("&");
        let r = request
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|e| format!("{}: {e}", p.token))?;
        let answer = read_answer(r, &p.token).await?;
        answer.get("id_token").and_then(Value::as_str).map(str::to_string).ok_or_else(|| "The provider sent no ID token (is the scope openid asked for?)".into())
    }

    // ───── links between identities and accounts ─────

    async fn linked(&self, app: &App, issuer: &str, subject: &str) -> Result<Option<(Id, String)>, String> {
        let rows = app.side.query("SELECT user_id, username FROM sso_links WHERE issuer = $1 AND subject = $2", &[&issuer, &subject]).await?;
        Ok(rows.first().map(|r| (r.get::<_, i64>(0) as Id, r.get::<_, String>(1))))
    }

    /// The identity at the provider `user` is linked to already.
    async fn subject_of(&self, app: &App, issuer: &str, user: &User) -> Result<Option<String>, String> {
        let sql = "SELECT subject FROM sso_links WHERE issuer = $1 AND user_id = $2 AND lower(username) = lower($3) LIMIT 1";
        let rows = app.side.query(sql, &[&issuer, &(user.id as i64), &user.username]).await?;
        Ok(rows.first().map(|r| r.get::<_, String>(0)))
    }

    async fn link(&self, app: &App, issuer: &str, subject: &str, user: &User) -> Result<(), String> {
        let sql = "INSERT INTO sso_links (issuer, subject, user_id, username) VALUES ($1, $2, $3, $4)
                   ON CONFLICT (issuer, subject) DO UPDATE SET user_id = excluded.user_id, username = excluded.username";
        app.side.execute(sql, &[&issuer, &subject, &(user.id as i64), &user.username]).await.map(|_| ())
    }

    /// The account of `who`, made when the settings ask for it.
    async fn account(&self, app: &App, cfg: &Oidc, issuer: &str, who: &Identity) -> Result<User, Refusal> {
        let tables = |e: String| broken(format!("The server's tables cannot be reached: {e}"));
        let linked = self.linked(app, issuer, &who.subject).await.map_err(tables)?;
        let (found, new) = {
            let data = app.data.read().await;
            if data.broken.is_some() {
                return Err(refused(MAINTENANCE));
            }
            let found = account_for(&data.db, linked.clone(), who, &cfg.domains).map_err(|e| (e.clone(), format!("{}: {e}", who.email)))?;
            let new = match (&found, cfg.create_users) {
                (None, true) => match role_of_groups(&self.groups, &who.groups).or(cfg.default_role) {
                    Some(role) => Some(new_account(&data.db, who, role)),
                    None => {
                        let msg = "Your groups at the sign-in provider give you no role in JERP. Ask an administrator.";
                        return Err((msg.into(), format!("{}: no role for the groups {:?}", who.email, who.groups)));
                    }
                },
                _ => None,
            };
            (found, new)
        };
        let user = match (found, new) {
            (Some(u), _) => u,
            (None, Some(record)) => {
                let out = commands::run_system(app, Command::Save { kind: EntityKind::User, record }, SSO_USER)
                    .await
                    .map_err(|e| broken(format!("The account of {} could not be made: {e}", who.email)))?;
                let id = out.id.ok_or_else(|| broken("The new account has no id"))?;
                let made = app.data.read().await.db.get::<User>(id).cloned().ok_or_else(|| broken("The new account is gone"))?;
                app.events.info(format!("{} got an account on their first sign-in with {} (role {})", made.username, cfg.name, made.role));
                self.log(app, "account created", &made.username, &format!("first sign-in, role {}", made.role), None);
                made
            }
            (None, None) => {
                let msg = format!("There is no JERP account with the e-mail address {}. Ask an administrator to make one.", who.email);
                return Err(refused(msg));
            }
        };
        // Linked to somebody else at the provider: never taken over.
        if linked.as_ref().map(|(id, _)| *id) != Some(user.id) {
            if self.subject_of(app, issuer, &user).await.map_err(tables)?.is_some_and(|s| s != who.subject) {
                return Err(refused("This JERP account belongs to another person at the sign-in provider. Ask an administrator."));
            }
            self.link(app, issuer, &who.subject, &user).await.map_err(tables)?;
        }
        Ok(user)
    }

    /// A session from single sign-on started.
    fn signed_in(&self, app: &App, cookie: &str, mfa: bool, user: &User, from: IpAddr) {
        if let Some(id) = cookie.split(';').next().and_then(|c| c.split_once('=')).map(|(_, token)| sha256_hex(token)) {
            {
                let live = app.sessions.lock().map(|s| s.keys().cloned().collect::<std::collections::HashSet<String>>()).unwrap_or_default();
                let mut mine = lock(&self.sessions);
                mine.retain(|k, _| live.contains(k));
                mine.insert(id.clone(), mfa);
            }
            let side = app.side.clone();
            tokio::spawn(async move {
                let _ = side.execute("DELETE FROM sso_sessions WHERE created < now() - interval '2 days'", &[]).await;
                if let Err(e) = side.execute("INSERT INTO sso_sessions (id, mfa) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING", &[&id, &mfa]).await {
                    tracing::warn!("cannot store a single sign-on session: {e}");
                }
            });
        }
        {
            let mut s = lock(&self.status);
            s.ok += 1;
            s.last_sign_in = Some((crate::now(), user.username.clone()));
        }
        app.metrics.sign_in(true);
        tracing::info!(user = user.id, "signed in with single sign-on");
        let how = if mfa { "second factor confirmed by the provider" } else { "" };
        self.log(app, "sign-in", &user.username, how, Some(from));
    }
}

/// Read a JSON answer of the provider (at most [`MAX_ANSWER`]).
async fn read_answer(r: reqwest::Response, url: &str) -> Result<Value, String> {
    let status = r.status();
    if r.content_length().is_some_and(|n| n > MAX_ANSWER as u64) {
        return Err(format!("{url}: the answer is too large"));
    }
    let bytes = r.bytes().await.map_err(|e| format!("{url}: {e}"))?;
    if bytes.len() > MAX_ANSWER {
        return Err(format!("{url}: the answer is too large"));
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| format!("{url} answered {status} without JSON"))?;
    if !status.is_success() {
        let error = v.get("error").and_then(Value::as_str).unwrap_or("");
        let why = v.get("error_description").and_then(Value::as_str).unwrap_or("");
        return Err(format!("{url} answered {status}: {error} {why}").trim().to_string());
    }
    Ok(v)
}

/// Text in a URL or form (everything but unreserved characters escaped).
pub fn url_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// A cookie of the request.
fn read_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(name)?.strip_prefix('=').map(str::to_string))
        .filter(|v| !v.is_empty())
}

fn binding_cookie(app: &App, value: &str, seconds: u64) -> String {
    let secure = if app.cfg.secure_cookie { "; Secure" } else { "" };
    format!("{BINDING_COOKIE}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={seconds}{secure}")
}

fn wait_message(wait: Duration) -> String {
    format!("Too many failed sign-ins from your network. Try again in {} minutes.", wait.as_secs() / 60 + 1)
}

/// Why a sign-in was refused: the text for the person, and for the log.
type Refusal = (String, String);

fn refused(msg: impl Into<String>) -> Refusal {
    let m = msg.into();
    (m.clone(), m)
}

/// Something technical went wrong: the details go to the administrators.
fn broken(detail: impl Into<String>) -> Refusal {
    let shown = "Single sign-on did not work. Try again; if it keeps failing, tell an administrator (Server console → Single sign-on).";
    (shown.into(), detail.into())
}

/// Send the browser on (`303 See Other`), never kept.
fn redirect(to: &str, cookie: Option<String>) -> Response {
    let mut r = StatusCode::SEE_OTHER.into_response();
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(to) {
        h.insert(header::LOCATION, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(v) = cookie.and_then(|c| HeaderValue::from_str(&c).ok()) {
        h.insert(header::SET_COOKIE, v);
    }
    r
}

fn to_sign_in_page(msg: &str) -> Response {
    redirect(&format!("/#sso_error={}", url_encode(msg)), None)
}

/// `GET /sso/start`: off to the provider.
pub async fn start(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    let from = throttle::client_address(peer, &headers);
    let sso = &app.sso;
    let Some(cfg) = sso.oidc.as_ref() else {
        return (StatusCode::NOT_FOUND, "Single sign-on is not set up on this server").into_response();
    };
    if let Some(wait) = sso.blocked(from) {
        return to_sign_in_page(&wait_message(wait));
    }
    let provider = match sso.provider(cfg).await {
        Ok(p) => p,
        Err(e) => {
            sso.note_error(&e);
            tracing::warn!("single sign-on: {e}");
            return to_sign_in_page("The sign-in provider cannot be reached right now. Try again in a moment, or tell an administrator.");
        }
    };
    let (state, nonce, binding) = (hex(&random_bytes(32)), hex(&random_bytes(32)), hex(&random_bytes(32)));
    let verifier = b64url(&random_bytes(32));
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));
    {
        let mut pending = lock(&sso.pending);
        if pending.len() >= MOST_WAITING {
            pending.retain(|_, p| p.until > Instant::now());
            if pending.len() >= MOST_WAITING {
                drop(pending);
                return to_sign_in_page("Too many people are signing in at once. Try again in a minute.");
            }
        }
        if pending.values().filter(|p| p.from == from && p.until > Instant::now()).count() >= WAITING_PER_ADDRESS {
            drop(pending);
            return to_sign_in_page("Too many sign-ins were started from your network. Try again in a few minutes.");
        }
        let p = Pending { nonce: nonce.clone(), verifier, binding: sha256_hex(&binding), until: Instant::now() + PENDING_FOR, from };
        pending.insert(sha256_hex(&state), p);
    }
    let to = format!(
        "{}{}response_type=code&client_id={}&redirect_uri={}&scope={}&state={state}&nonce={nonce}&code_challenge={challenge}&code_challenge_method=S256",
        provider.authorize,
        if provider.authorize.contains('?') { '&' } else { '?' },
        url_encode(&cfg.client_id),
        url_encode(&cfg.redirect_uri),
        url_encode(&cfg.scopes),
    );
    redirect(&to, Some(binding_cookie(&app, &binding, PENDING_FOR.as_secs())))
}

/// `GET /sso/callback`: the provider sends the browser back here.
pub async fn callback(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    let from = throttle::client_address(peer, &headers);
    let sso = &app.sso;
    if sso.oidc.is_none() {
        return to_sign_in_page("Single sign-on is not set up on this server");
    }
    if let Some(wait) = sso.blocked(from) {
        return to_sign_in_page(&wait_message(wait));
    }
    // A page on another site can send any browser here: what does not
    // belong to a sign-in this browser started is neither counted as a
    // failure (which would lock the address out) nor written to the log.
    let p = match take_pending(sso, &q, &headers) {
        Ok(p) => p,
        Err(shown) => {
            tracing::info!("single sign-on: a return from the provider was refused: {shown}");
            return to_sign_in_page(shown);
        }
    };
    match sign_in(&app, p, &q).await {
        Ok(ticket) => redirect(&format!("/#sso={ticket}"), None),
        Err((shown, detail)) => {
            app.sso.count_failure(from);
            app.sso.note_error(&detail);
            app.metrics.sign_in(false);
            app.events.warn(format!("A single sign-on was refused: {detail}"));
            app.sso.log(&app, "sign-in refused", "", &detail, Some(from));
            to_sign_in_page(&shown)
        }
    }
}

/// The sign-in a return from the provider belongs to: known (used up
/// whatever happens next), not too old, and started in this browser.
fn take_pending(sso: &Sso, q: &HashMap<String, String>, headers: &HeaderMap) -> Result<Pending, &'static str> {
    let state = q.get("state").map(String::as_str).unwrap_or("");
    let pending = (!state.is_empty() && state.len() <= 256).then(|| lock(&sso.pending).remove(&sha256_hex(state))).flatten();
    // Too old, used already, or started before a restart.
    let Some(p) = pending.filter(|p| p.until > Instant::now()) else {
        return Err(EXPIRED);
    };
    let binding = read_cookie(headers, BINDING_COOKIE).map(|b| sha256_hex(&b)).unwrap_or_default();
    if !same(binding.as_bytes(), p.binding.as_bytes()) {
        return Err("Finish the sign-in in the browser where you started it, and try again.");
    }
    Ok(p)
}

async fn sign_in(app: &App, p: Pending, q: &HashMap<String, String>) -> Result<String, Refusal> {
    let sso = &app.sso;
    let Some(cfg) = sso.oidc.as_ref() else {
        return Err(refused("Single sign-on is not set up on this server"));
    };
    // Shown only to the browser that started this sign-in.
    if let Some(error) = q.get("error") {
        let why: String = q.get("error_description").unwrap_or(error).chars().filter(|c| !c.is_control()).take(200).collect();
        return Err((format!("The sign-in provider refused: {why}"), format!("The provider answered: {why}")));
    }
    let code = q.get("code").filter(|c| !c.is_empty() && c.len() <= 4096).ok_or_else(|| broken("The provider sent no code"))?;
    let provider = sso.provider(cfg).await.map_err(broken)?;
    let id_token = sso.exchange(cfg, &provider, code, &p.verifier).await.map_err(broken)?;
    let jwt = read_jwt(&id_token).map_err(broken)?;
    let key = sso.key_for(cfg, &jwt).await.map_err(broken)?;
    verify(&jwt, &key).map_err(broken)?;
    let expected = Expected { issuer: &provider.issuer, client_id: &cfg.client_id, nonce: &p.nonce, now: chrono::Utc::now().timestamp() };
    check_claims(&jwt.claims, &expected).map_err(broken)?;
    let who = identity(&jwt.claims, &cfg.groups_claim);
    let user = sso.account(app, cfg, &provider.issuer, &who).await?;
    let mfa = cfg.trust_mfa || who.mfa;
    let ticket = hex(&random_bytes(32));
    let t = Ticket { user: user.id, key: user.session_key(), mfa, need_code: !mfa && app.mfa_on(user.id), binding: p.binding, until: Instant::now() + TICKET_FOR, tries: 0 };
    let mut tickets = lock(&sso.tickets);
    tickets.retain(|_, t| t.until > Instant::now());
    if tickets.len() >= MOST_WAITING {
        return Err(refused("Too many people are signing in at once. Try again in a minute."));
    }
    tickets.insert(sha256_hex(&ticket), t);
    Ok(ticket)
}

/// The requests of the sign-in page (signed out).
pub fn handles(cmd: &str) -> bool {
    matches!(cmd, "sso_options" | "sso_finish")
}

pub async fn handle(app: &App, cmd: &str, args: &Value, headers: &HeaderMap, from: IpAddr) -> Response {
    if cmd == "sso_options" {
        let o = app.sso.oidc.as_ref();
        let body = json!({
            "enabled": o.is_some(),
            "name": o.map(|o| o.name.clone()).unwrap_or_default(),
            "password": o.map_or(PasswordSignIn::Everyone, |o| o.password).as_str(),
        });
        return reply(Ok(body.to_string()), 0, None);
    }
    finish(app, args, headers, from).await
}

/// `sso_finish`: the web app came back with a ticket; start the session.
async fn finish(app: &App, args: &Value, headers: &HeaderMap, from: IpAddr) -> Response {
    let refuse = |status: StatusCode, msg: &str| reply(Err((status, msg.to_string())), 0, None);
    let sso = &app.sso;
    if let Some(wait) = sso.blocked(from) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, &wait_message(wait));
    }
    let arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let id = sha256_hex(&arg("ticket"));
    let binding = read_cookie(headers, BINDING_COOKIE).map(|b| sha256_hex(&b)).unwrap_or_default();
    let ticket = lock(&sso.tickets).get(&id).filter(|t| t.until > Instant::now() && same(t.binding.as_bytes(), binding.as_bytes())).cloned();
    let Some(t) = ticket else {
        sso.count_failure(from);
        return refuse(StatusCode::UNAUTHORIZED, EXPIRED);
    };
    if t.need_code {
        let user = app.data.read().await.db.get::<User>(t.user).cloned();
        let Some(user) = user else { return refuse(StatusCode::UNAUTHORIZED, EXPIRED) };
        let code = arg("code");
        if let Err(e) = crate::mfa::check_login(app, &user, &code).await {
            // Asking for the code is not a failure; a wrong code is.
            if !code.is_empty() {
                {
                    let mut tickets = lock(&sso.tickets);
                    if tickets.get_mut(&id).is_some_and(|t| {
                        t.tries += 1;
                        t.tries >= CODE_TRIES
                    }) {
                        tickets.remove(&id);
                    }
                }
                sso.count_failure(from);
                app.metrics.sign_in(false);
                app.events.warn("A sign-in failed (wrong two-factor code after single sign-on)");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            return reply(Err((StatusCode::UNAUTHORIZED, e)), 0, None);
        }
    }
    // Once: a second request with the same ticket finds it gone.
    if lock(&sso.tickets).remove(&id).is_none() {
        return refuse(StatusCode::UNAUTHORIZED, EXPIRED);
    }
    // A whole copy of the company, like a password sign-in.
    let _copying = app.copies.acquire().await;
    let data = app.data.read().await;
    if data.broken.is_some() {
        return refuse(StatusCode::SERVICE_UNAVAILABLE, MAINTENANCE);
    }
    let Some(user) = data.db.get::<User>(t.user).filter(|u| u.active && u.session_key() == t.key).cloned() else {
        return refuse(StatusCode::UNAUTHORIZED, "Your account changed meanwhile. Sign in again.");
    };
    let Some(cookie) = app.start_session(&user) else {
        return refuse(StatusCode::INTERNAL_SERVER_ERROR, "Could not start a session");
    };
    sso.signed_in(app, &cookie, t.mfa, &user, from);
    let db = data.db.view_for(Some(&user));
    let rev = data.rev;
    drop(data);
    let result = LoginResult { user: user.without_secrets(), db };
    let body = tokio::task::spawn_blocking(move || to_json(&result)).await.unwrap_or_else(|e| Err(crate::api::crashed(e)));
    let mut r = reply(body, rev, Some(cookie));
    if let Ok(v) = HeaderValue::from_str(&binding_cookie(app, "", 0)) {
        r.headers_mut().append(header::SET_COOKIE, v);
    }
    r
}

// ───────────────────────── Server console ─────────────────────────

pub fn handles_admin(cmd: &str) -> bool {
    matches!(cmd, "admin_sso" | "admin_sso_test" | "admin_scim_token_create" | "admin_scim_token_revoke")
}

fn tables_error(e: String) -> Failure {
    failure(StatusCode::SERVICE_UNAVAILABLE, format!("The server's tables cannot be reached: {e}"))
}

pub async fn admin(app: &App, cmd: &str, args: &Value, admin: &User) -> Result<String, Failure> {
    let sso = &app.sso;
    match cmd {
        "admin_sso" => {
            let o = sso.oidc.as_ref();
            let (last_error, last_sign_in, ok, failed) = {
                let s = lock(&sso.status);
                (s.last_error.clone(), s.last_sign_in.clone(), s.ok, s.failed)
            };
            let log = app
                .side
                .query(
                    "SELECT extract(epoch from at)::bigint, kind, username, detail, address FROM identity_log ORDER BY id DESC LIMIT 100",
                    &[],
                )
                .await
                .map_err(tables_error)?
                .iter()
                .map(|r| json!({ "at": crate::side::local(r.get(0)), "kind": r.get::<_, String>(1), "username": r.get::<_, String>(2), "detail": r.get::<_, String>(3), "address": r.get::<_, String>(4) }))
                .collect::<Vec<_>>();
            let body = json!({
                "configured": o.is_some(),
                "error": sso.config_error,
                "name": o.map(|o| o.name.clone()),
                "issuer": o.map(|o| o.issuer.clone()),
                "client_id": o.map(|o| o.client_id.clone()),
                "redirect_uri": o.map(|o| o.redirect_uri.clone()),
                "domains": o.map(|o| o.domains.clone()).unwrap_or_default(),
                "create_users": o.is_some_and(|o| o.create_users),
                "default_role": o.and_then(|o| o.default_role).map(|r| r.as_str()),
                "trust_mfa": o.is_some_and(|o| o.trust_mfa),
                "password_sign_in": o.map_or(PasswordSignIn::Everyone, |o| o.password).as_str(),
                "groups_claim": o.map(|o| o.groups_claim.clone()),
                "group_roles": sso.groups.iter().map(|(g, r)| json!({ "group": g, "role": r.as_str() })).collect::<Vec<_>>(),
                "last_error": last_error.map(|(at, message)| json!({ "at": at, "message": message })),
                "last_sign_in": last_sign_in.map(|(at, username)| json!({ "at": at, "username": username })),
                "sign_ins": { "ok": ok, "failed": failed },
                "scim": {
                    "enabled": sso.config_error.is_none(),
                    "url": format!("{}/scim/v2", crate::reset::public_url().unwrap_or_default()),
                    "default_role": sso.scim.default_role.as_str(),
                    "manage_admins": sso.scim.manage_admins,
                    "tokens": crate::scim::token_list(app).await.map_err(tables_error)?,
                },
                "log": log,
            });
            to_json(&body)
        }
        "admin_sso_test" => {
            let Some(cfg) = sso.oidc.as_ref() else {
                return Err(failure(StatusCode::CONFLICT, "Single sign-on is not set up (JERP_OIDC_ISSUER, JERP_OIDC_CLIENT_ID)"));
            };
            let read = sso.discover(cfg).await;
            match read {
                Ok(p) => {
                    let message = format!("The provider answers: {} signing key(s), sign-in at {}", p.keys.len(), p.authorize);
                    *sso.provider.lock().await = Some(p);
                    Ok(message)
                }
                Err(e) => {
                    sso.note_error(&e);
                    Err(failure(StatusCode::BAD_GATEWAY, e))
                }
            }
        }
        "admin_scim_token_create" => {
            let name: String = args.get("name").and_then(Value::as_str).unwrap_or("").trim().chars().take(100).collect();
            if name.is_empty() {
                return Err(failure(StatusCode::BAD_REQUEST, "Give the token a name (what uses it)"));
            }
            let (id, token) = crate::scim::create_token(app, &name, &admin.username).await.map_err(tables_error)?;
            app.events.info(format!("{} created the SCIM token '{name}'", admin.username));
            sso.log(app, "SCIM token created", &admin.username, &name, None);
            to_json(&json!({ "id": id, "token": token }))
        }
        "admin_scim_token_revoke" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
                .ok_or_else(|| failure(StatusCode::BAD_REQUEST, "Bad request: id must be a number"))?;
            if !crate::scim::revoke_token(app, id).await.map_err(tables_error)? {
                return Err(failure(StatusCode::NOT_FOUND, "This token was revoked already"));
            }
            app.events.info(format!("{} revoked a SCIM token", admin.username));
            sso.log(app, "SCIM token revoked", &admin.username, &format!("#{id}"), None);
            Ok("1".into())
        }
        _ => Err(failure(StatusCode::NOT_FOUND, "Unknown request")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k: &str| map.get(k).cloned().unwrap_or_default()
    }

    #[test]
    fn settings_are_checked() {
        let none = env(&[]);
        assert!(matches!(parse_oidc(&none, true, None), Ok(None)), "not set up");
        let half = env(&[("JERP_OIDC_ISSUER", "https://id.example.com")]);
        assert!(parse_oidc(&half, true, None).is_err(), "the client id is missing");
        let base = [("JERP_OIDC_ISSUER", "https://id.example.com/"), ("JERP_OIDC_CLIENT_ID", "jerp")];
        assert!(parse_oidc(&env(&base), true, None).is_err(), "no address to come back to");
        let Ok(Some(o)) = parse_oidc(&env(&base), true, Some("https://erp.example.com/".into())) else { panic!("valid settings") };
        assert_eq!(o.issuer, "https://id.example.com");
        assert_eq!(o.redirect_uri, "https://erp.example.com/sso/callback");
        assert_eq!(o.scopes, "openid email profile");
        assert!(o.password == PasswordSignIn::Everyone && !o.create_users && !o.trust_mfa && o.groups_claim == "groups");
        let plain = [("JERP_OIDC_ISSUER", "http://id.example.com"), ("JERP_OIDC_CLIENT_ID", "jerp")];
        assert!(parse_oidc(&env(&plain), true, Some("https://erp.example.com".into())).is_err(), "plain http in production");
        assert!(parse_oidc(&env(&plain), false, Some("http://localhost:8080".into())).is_ok(), "plain http in development");
        let local = [("JERP_OIDC_ISSUER", "http://keycloak:8080/realms/acme"), ("JERP_OIDC_CLIENT_ID", "jerp")];
        assert!(parse_oidc(&env(&local), true, Some("https://erp.example.com".into())).is_ok(), "a provider in the own network");
        let full = env(&[
            ("JERP_OIDC_ISSUER", "https://id.example.com"),
            ("JERP_OIDC_CLIENT_ID", "jerp"),
            ("JERP_OIDC_REDIRECT_URL", "https://erp.example.com/sso/callback"),
            ("JERP_OIDC_DOMAINS", "@Example.com, example.org"),
            ("JERP_OIDC_PASSWORD_SIGN_IN", "admins"),
            ("JERP_OIDC_DEFAULT_ROLE", "employee"),
            ("JERP_OIDC_SCOPES", "email groups"),
        ]);
        let Ok(Some(o)) = parse_oidc(&full, true, None) else { panic!("valid settings") };
        assert_eq!(o.domains, vec!["example.com", "example.org"]);
        assert!(o.password == PasswordSignIn::Admins && o.default_role == Some(Role::Employee));
        assert_eq!(o.scopes, "openid email groups");
        let wrong = env(&[("JERP_OIDC_ISSUER", "https://id.example.com"), ("JERP_OIDC_CLIENT_ID", "jerp"), ("JERP_OIDC_REDIRECT_URL", "https://erp.example.com/other")]);
        assert!(parse_oidc(&wrong, true, None).is_err(), "the callback address is fixed");
        let portal = env(&[("JERP_OIDC_ISSUER", "https://id.example.com"), ("JERP_OIDC_CLIENT_ID", "jerp"), ("JERP_OIDC_DEFAULT_ROLE", "Customer")]);
        assert!(parse_oidc(&portal, true, Some("https://erp.example.com".into())).is_err(), "no portal role for staff");
    }

    #[test]
    fn groups_map_to_roles_strongest_first() {
        let map = parse_group_roles("CN=Finance,OU=Groups=Accountant; erp-admins = admin\nstaff=Employee").unwrap();
        assert_eq!(map[0], ("CN=Finance,OU=Groups".to_string(), Role::Accountant));
        assert_eq!(role_of_groups(&map, &["staff".into(), "ERP-ADMINS".into()]), Some(Role::Admin));
        assert_eq!(role_of_groups(&map, &["other".into()]), None);
        assert!(parse_group_roles("finance=Customer").is_err(), "portal roles are not given by groups");
        assert!(parse_group_roles("finance").is_err());
        assert!(parse_group_roles("").unwrap().is_empty());
    }

    // A 2048-bit RSA key and an ES256 (P-256) key, with tokens signed by
    // them (made once with a separate script; JERP only verifies).
    const RSA_N: &str = include_str!("../tests/sso_keys/rsa_n.txt");
    const RSA_TOKEN: &str = include_str!("../tests/sso_keys/rsa_token.txt");
    const EC_X: &str = include_str!("../tests/sso_keys/ec_x.txt");
    const EC_Y: &str = include_str!("../tests/sso_keys/ec_y.txt");
    const EC_TOKEN: &str = include_str!("../tests/sso_keys/ec_token.txt");

    fn keys() -> Vec<Jwk> {
        let doc = json!({ "keys": [
            { "kty": "RSA", "kid": "rsa1", "use": "sig", "n": RSA_N.trim(), "e": "AQAB" },
            { "kty": "EC", "kid": "ec1", "crv": "P-256", "x": EC_X.trim(), "y": EC_Y.trim() },
            { "kty": "oct", "kid": "secret", "k": "c2VjcmV0" },
            { "kty": "RSA", "kid": "enc", "use": "enc", "n": RSA_N.trim(), "e": "AQAB" },
        ]});
        read_jwks(&doc)
    }

    fn expected(now: i64) -> Expected<'static> {
        Expected { issuer: "https://id.example.com", client_id: "jerp", nonce: "n-0S6_WzA2Mj", now }
    }

    #[test]
    fn id_tokens_are_verified_with_the_providers_keys() {
        let keys = keys();
        assert_eq!(keys.len(), 2, "only signing keys JERP can use");
        for token in [RSA_TOKEN.trim(), EC_TOKEN.trim()] {
            let jwt = read_jwt(token).unwrap();
            let key = find_key(&keys, jwt.kid.as_deref(), &jwt.alg).expect("the key is found by its kid");
            verify(&jwt, &key).expect("a valid signature");
            check_claims(&jwt.claims, &expected(1_800_000_100)).expect("valid claims");
            let who = identity(&jwt.claims, "groups");
            assert_eq!((who.subject.as_str(), who.email.as_str()), ("248289761001", "hannah@aurora-lighting.example"));
            assert_eq!(who.groups, vec!["erp-managers".to_string()]);
            assert!(who.mfa, "amr pwd + otp");
        }
        // Changed claims: the signature no longer fits.
        let rsa = read_jwt(RSA_TOKEN.trim()).unwrap();
        let key = find_key(&keys, rsa.kid.as_deref(), &rsa.alg).unwrap();
        let parts: Vec<&str> = RSA_TOKEN.trim().split('.').collect();
        let mut claims = rsa.claims.clone();
        claims["email"] = json!("admin@aurora-lighting.example");
        let forged = format!("{}.{}.{}", parts[0], b64url(claims.to_string().as_bytes()), parts[2]);
        assert!(verify(&read_jwt(&forged).unwrap(), &key).is_err(), "changed claims");
        // Another algorithm than the key's, `none` and shared secrets are refused.
        let none = format!("{}.{}.", b64url(br#"{"alg":"none"}"#), parts[1]);
        assert!(read_jwt(&none).is_ok_and(|j| verify(&j, &key).is_err()), "alg none");
        let hs = format!("{}.{}.{}", b64url(br#"{"alg":"HS256","kid":"rsa1"}"#), parts[1], parts[2]);
        assert!(verify(&read_jwt(&hs).unwrap(), &key).is_err(), "HS256 with the public key as secret");
        let ec = read_jwt(EC_TOKEN.trim()).unwrap();
        assert!(verify(&ec, &key).is_err(), "an ES256 signature checked with an RSA key");
        assert!(read_jwt("a.b").is_err() && read_jwt("a.b.c.d").is_err() && read_jwt("!!.e30.").is_err());
        let crit = format!("{}.{}.{}", b64url(br#"{"alg":"RS256","crit":["x"]}"#), parts[1], parts[2]);
        assert!(read_jwt(&crit).is_err(), "unknown critical headers");
        assert!(find_key(&keys, Some("unknown"), "RS256").is_none());
        assert!(find_key(&keys, None, "RS256").is_some(), "the only RSA key, without a kid");
    }

    #[test]
    fn claims_must_fit_this_sign_in() {
        let jwt = read_jwt(RSA_TOKEN.trim()).unwrap();
        let c = &jwt.claims;
        let now = 1_800_000_100;
        assert!(check_claims(c, &Expected { issuer: "https://evil.example.com", ..expected(now) }).is_err(), "issuer");
        assert!(check_claims(c, &Expected { client_id: "other-app", ..expected(now) }).is_err(), "audience");
        assert!(check_claims(c, &Expected { nonce: "replayed", ..expected(now) }).is_err(), "nonce");
        assert!(check_claims(c, &Expected { nonce: "", ..expected(now) }).is_err(), "no nonce");
        let exp = c["exp"].as_i64().unwrap();
        assert!(check_claims(c, &expected(exp + SKEW + 1)).is_err(), "expired");
        assert!(check_claims(c, &expected(exp + SKEW - 1)).is_ok(), "clocks differ a little");
        let iat = c["iat"].as_i64().unwrap();
        assert!(check_claims(c, &expected(iat - SKEW - 1)).is_err(), "issued in the future");
        let mut two = c.clone();
        two["aud"] = json!(["jerp", "other"]);
        assert!(check_claims(&two, &expected(now)).is_err(), "several audiences without azp");
        two["azp"] = json!("jerp");
        assert!(check_claims(&two, &expected(now)).is_ok());
        two["azp"] = json!("other");
        assert!(check_claims(&two, &expected(now)).is_err(), "issued to another application");
        let mut nobody = c.clone();
        nobody["sub"] = json!("");
        assert!(check_claims(&nobody, &expected(now)).is_err(), "no subject");
    }

    #[test]
    fn a_second_factor_counts_only_when_the_provider_says_so() {
        let mfa = |amr: Value| identity(&json!({ "sub": "1", "amr": amr }), "groups").mfa;
        assert!(mfa(json!(["pwd", "mfa"])));
        assert!(mfa(json!(["pwd", "hwk"])));
        assert!(!mfa(json!(["pwd"])));
        assert!(!mfa(json!(["pwd", "kba"])), "two things known are one factor");
        assert!(!identity(&json!({ "sub": "1" }), "groups").mfa);
        let nested = identity(&json!({ "sub": "1", "realm_access": { "roles": ["a", "b"] }, "email": "A@B.example", "email_verified": "true" }), "realm_access.roles");
        assert_eq!(nested.groups, vec!["a", "b"]);
        assert_eq!((nested.email.as_str(), nested.email_verified), ("a@b.example", Some(true)));
    }

    #[test]
    fn accounts_are_found_by_link_or_by_a_confirmed_address() {
        let db = Database::demo("2026-12-22");
        let hannah = db.user_by_name("hannah").unwrap().clone();
        let who = Identity { subject: "s1".into(), email: hannah.email.to_lowercase(), ..Identity::default() };
        let domain = hannah.email.rsplit_once('@').unwrap().1.to_string();
        assert_eq!(account_for(&db, None, &who, &[]).unwrap().map(|u| u.id), Some(hannah.id), "by e-mail address");
        assert_eq!(account_for(&db, None, &who, std::slice::from_ref(&domain)).unwrap().map(|u| u.id), Some(hannah.id));
        assert!(account_for(&db, None, &who, &["other.example".into()]).is_err(), "another domain");
        let unconfirmed = Identity { email_verified: Some(false), ..who.clone() };
        assert!(account_for(&db, None, &unconfirmed, &[]).is_err(), "an address the provider has not confirmed");
        let stranger = Identity { subject: "s2".into(), email: format!("nobody@{domain}"), ..Identity::default() };
        assert!(account_for(&db, None, &stranger, &[]).unwrap().is_none());
        let paul = db.user_by_name("paul").unwrap();
        assert_eq!(account_for(&db, Some((paul.id, "paul".into())), &stranger, &[]).unwrap().map(|u| u.id), Some(paul.id), "by link");
        assert!(account_for(&db, Some((paul.id, "somebody-else".into())), &stranger, &[]).unwrap().is_none(), "a stale link (after a restore) is ignored");
        let record = new_account(&db, &Identity { username: "Hannah@corp.example".into(), name: "Hannah New".into(), ..stranger.clone() }, Role::Accountant);
        assert_eq!(record["username"], "hannah2", "a free username");
        assert_eq!(record["role"], "Accountant");
        let mut off = db.clone();
        if let Some(u) = off.get_mut::<User>(hannah.id) {
            u.active = false;
        }
        assert!(account_for(&off, None, &who, &[]).is_err(), "switched-off accounts are refused");
        let admin = db.users.iter().find(|u| u.role == Role::Admin && !u.email.is_empty()).expect("the demo administrator").clone();
        let boss = Identity { subject: "s3".into(), email: admin.email.to_lowercase(), ..Identity::default() };
        assert!(account_for(&db, None, &boss, &[]).is_err(), "an administrator's account only by a confirmed address");
        let confirmed = Identity { email_verified: Some(true), ..boss };
        assert_eq!(account_for(&db, None, &confirmed, &[]).unwrap().map(|u| u.id), Some(admin.id));
    }

    #[test]
    fn helpers() {
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"abc", b"ab"));
        assert_eq!(b64url(&[0xfb, 0xff]), "-_8");
        assert_eq!(b64url_decode("-_8"), Some(vec![0xfb, 0xff]));
        assert_eq!(b64url_decode("a+b"), None);
        // RFC 7636, appendix B.
        let challenge = b64url(&Sha256::digest(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"));
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(url_encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
        assert!(check_address("https://id.example.com/x", true).is_ok());
        assert!(check_address("ftp://x", false).is_err());
    }
}
