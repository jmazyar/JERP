//! Two-factor sign-in: a code from an authenticator app (TOTP, RFC 6238:
//! HMAC-SHA-1, 30-second steps, 6 digits) after the password, or one of ten
//! recovery codes. The secret and the hashes of the recovery codes are kept
//! in the table `mfa`; a code is accepted once.
//!
//! Requests (signed in, about the user's own account): `mfa_status`,
//! `mfa_setup` (a new secret, its `otpauth://` address and QR code),
//! `mfa_enable` (with a code from the app; answers the recovery codes, once)
//! and `mfa_disable` (with a code). Administrators reset it for a user who
//! lost their phone in the Server console.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::StatusCode;
use axum::response::Response;
use jerp_core::{Id, User};
use serde_json::{json, Value};
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::api::{json as to_json, reply, Failure};
use crate::App;

/// Seconds per code.
const STEP: u64 = 30;
const DIGITS: u32 = 6;
/// Codes of the step before and after count too (clocks are not exact).
const DRIFT: i64 = 1;
/// Recovery codes given out at once.
const RECOVERY_CODES: usize = 10;

/// HMAC (RFC 2104) with a hash of 64-byte blocks (SHA-1, SHA-256).
pub fn hmac<D: Digest>(key: &[u8], message: &[u8]) -> Vec<u8> {
    const BLOCK: usize = 64;
    let mut k = if key.len() > BLOCK { D::digest(key).to_vec() } else { key.to_vec() };
    k.resize(BLOCK, 0);
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let mut inner = D::new();
    inner.update(&ipad);
    inner.update(message);
    let inner = inner.finalize();
    let mut outer = D::new();
    outer.update(&opad);
    outer.update(inner.as_slice());
    outer.finalize().to_vec()
}

/// The code of one step (HOTP, RFC 4226).
pub fn hotp(secret: &[u8], counter: u64, digits: u32) -> String {
    let h = hmac::<Sha1>(secret, &counter.to_be_bytes());
    let o = (h[h.len() - 1] & 0x0f) as usize;
    let bin = ((u32::from(h[o]) & 0x7f) << 24) | (u32::from(h[o + 1]) << 16) | (u32::from(h[o + 2]) << 8) | u32::from(h[o + 3]);
    format!("{:0width$}", bin % 10u32.pow(digits), width = digits as usize)
}

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Base32 (RFC 4648) without padding, as authenticator apps expect.
pub fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let (mut buffer, mut bits) = (0u32, 0u32);
    for b in bytes {
        buffer = (buffer << 8) | u32::from(*b);
        bits += 8;
        while bits >= 5 {
            out.push(BASE32[((buffer >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(BASE32[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '=') {
        let v = BASE32.iter().position(|b| *b as char == c.to_ascii_uppercase())? as u32;
        buffer = (buffer << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push(((buffer >> (bits - 8)) & 0xff) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

/// Random bytes (from the system's random source, through UUIDs).
pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n + 16);
    while out.len() < n {
        out.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    out.truncate(n);
    out
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

fn now_step() -> i64 {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    (secs / STEP) as i64
}

/// The step `code` belongs to, if it is right now and newer than `last_step`.
pub fn check_code(secret_b32: &str, code: &str, last_step: i64, now: i64) -> Option<i64> {
    let secret = base32_decode(secret_b32)?;
    let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if code.len() != DIGITS as usize {
        return None;
    }
    (-DRIFT..=DRIFT).map(|d| now + d).filter(|s| *s > last_step && *s >= 0).find(|s| hotp(&secret, *s as u64, DIGITS) == code)
}

/// A recovery code as people type it: lower case, without spaces or dashes.
fn normalize_recovery(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

/// New recovery codes (`xxxxx-xxxxx`) and their hashes, separated by spaces.
fn new_recovery_codes() -> (Vec<String>, String) {
    let codes: Vec<String> = (0..RECOVERY_CODES)
        .map(|_| {
            let t = base32(&random_bytes(7)).to_lowercase();
            format!("{}-{}", &t[..5], &t[5..10])
        })
        .collect();
    let hashes = codes.iter().map(|c| sha256_hex(&normalize_recovery(c))).collect::<Vec<_>>().join(" ");
    (codes, hashes)
}

/// The recovery hashes without the one `code` matches (`None`: no match).
fn use_recovery(hashes: &str, code: &str) -> Option<String> {
    let h = sha256_hex(&normalize_recovery(code));
    let list: Vec<&str> = hashes.split_whitespace().collect();
    list.contains(&h.as_str()).then(|| list.into_iter().filter(|x| *x != h).collect::<Vec<_>>().join(" "))
}

/// Text in a URL.
fn url_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The address authenticator apps read from the QR code.
pub fn otpauth_uri(issuer: &str, username: &str, secret_b32: &str) -> String {
    let issuer = if issuer.trim().is_empty() { "JERP" } else { issuer.trim() };
    format!(
        "otpauth://totp/{}:{}?secret={secret_b32}&issuer={}&algorithm=SHA1&digits={DIGITS}&period={STEP}",
        url_encode(issuer),
        url_encode(username),
        url_encode(issuer)
    )
}

fn qr_svg(text: &str) -> String {
    match qrcode::QrCode::new(text.as_bytes()) {
        Ok(code) => code.render::<qrcode::render::svg::Color>().min_dimensions(200, 200).build(),
        Err(_) => String::new(),
    }
}

impl App {
    /// Has `user` switched two-factor sign-in on?
    pub fn mfa_on(&self, user: Id) -> bool {
        self.mfa_users.lock().map(|m| m.contains(&user)).unwrap_or(false)
    }

    fn set_mfa(&self, user: Id, on: bool) {
        if let Ok(mut m) = self.mfa_users.lock() {
            if on {
                m.insert(user);
            } else {
                m.remove(&user);
            }
        }
    }
}

/// The second step of signing in: a code from the app or a recovery code.
/// `Err`: the text for the sign-in form (starting with `TWO_FACTOR:`).
pub async fn check_login(app: &App, user: &User, code: &str) -> Result<(), String> {
    const ASK: &str = "TWO_FACTOR: Enter the 6-digit code from your authenticator app, or one of your recovery codes.";
    if code.trim().is_empty() {
        return Err(ASK.into());
    }
    let row = match app.side.mfa(user.id).await {
        Ok(Some(r)) if r.enabled => r,
        Ok(_) => return Ok(()),
        Err(e) => {
            tracing::warn!("cannot read two-factor sign-in: {e}");
            return Err("TWO_FACTOR: Two-factor sign-in cannot be checked right now. Try again in a moment.".into());
        }
    };
    if let Some(step) = check_code(&row.secret, code, row.last_step, now_step()) {
        let _ = app.side.mfa_used(user.id, &row.recovery, step).await;
        return Ok(());
    }
    if let Some(left) = use_recovery(&row.recovery, code) {
        app.side.mfa_used(user.id, &left, row.last_step).await.map_err(|_| "TWO_FACTOR: Try again in a moment.".to_string())?;
        let n = left.split_whitespace().count();
        app.events.warn(format!("User #{} signed in with a recovery code ({n} left)", user.id));
        return Ok(());
    }
    Err("TWO_FACTOR: That code is not right. Check the time on your phone and enter the newest code.".into())
}

/// `mfa_*`: the signed-in user's own two-factor sign-in.
pub async fn handle(app: &App, cmd: &str, args: &Value, token: Option<&str>) -> Response {
    let (user, required, company, rev) = {
        let data = app.data.read().await;
        let user = app.session_user(&data.db, token, true);
        let required = user.as_ref().is_some_and(|u| data.db.needs_two_factor(u));
        (user, required, data.db.settings.company_name.clone(), data.rev)
    };
    let result = match user {
        // API tokens sign in without a second factor: they cannot change it.
        Some(u) if !token.is_some_and(crate::tokens::is_token) => run(app, cmd, args, &u, required, &company).await,
        Some(_) => Err((StatusCode::FORBIDDEN, "Two-factor sign-in is set up by the person, not with an API token".into())),
        None => Err((StatusCode::UNAUTHORIZED, "Please sign in again".into())),
    };
    reply(result, rev, None)
}

async fn run(app: &App, cmd: &str, args: &Value, u: &User, required: bool, company: &str) -> Result<String, Failure> {
    let arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let db_err = |e: String| (StatusCode::SERVICE_UNAVAILABLE, format!("Two-factor sign-in cannot be changed right now: {e}"));
    let row = app.side.mfa(u.id).await.map_err(db_err)?;
    match cmd {
        "mfa_status" => {
            let (enabled, left) = row.as_ref().filter(|r| r.enabled).map_or((false, 0), |r| (true, r.recovery.split_whitespace().count()));
            to_json(&json!({ "enabled": enabled, "required": required, "recovery_left": left }))
        }
        "mfa_setup" => {
            if row.as_ref().is_some_and(|r| r.enabled) {
                return Err((StatusCode::CONFLICT, "Two-factor sign-in is on already. Turn it off first to use another phone.".into()));
            }
            let secret = base32(&random_bytes(20));
            app.side.mfa_pending(u.id, &secret).await.map_err(db_err)?;
            let uri = otpauth_uri(company, &u.username, &secret);
            to_json(&json!({ "secret": secret, "uri": uri, "qr_svg": qr_svg(&uri) }))
        }
        "mfa_enable" => {
            let Some(r) = row.filter(|r| !r.enabled) else {
                return Err((StatusCode::CONFLICT, "Start the set-up first".into()));
            };
            let Some(step) = check_code(&r.secret, &arg("code"), r.last_step, now_step()) else {
                return Err((StatusCode::UNPROCESSABLE_ENTITY, "That code is not right. Enter the newest code your app shows.".into()));
            };
            let (codes, hashes) = new_recovery_codes();
            app.side.mfa_enable(u.id, &hashes, step).await.map_err(db_err)?;
            app.set_mfa(u.id, true);
            app.events.info(format!("User #{} switched two-factor sign-in on", u.id));
            to_json(&json!({ "recovery_codes": codes }))
        }
        "mfa_disable" => {
            let Some(r) = row.filter(|r| r.enabled) else {
                return Err((StatusCode::CONFLICT, "Two-factor sign-in is not on".into()));
            };
            if required {
                return Err((StatusCode::FORBIDDEN, "Your role has to sign in with a second factor (Company settings). Ask an administrator to reset it if you lost your phone.".into()));
            }
            let code = arg("code");
            if check_code(&r.secret, &code, r.last_step, now_step()).is_none() && use_recovery(&r.recovery, &code).is_none() {
                return Err((StatusCode::UNPROCESSABLE_ENTITY, "That code is not right".into()));
            }
            app.side.mfa_delete(u.id).await.map_err(db_err)?;
            app.set_mfa(u.id, false);
            app.events.warn(format!("User #{} switched two-factor sign-in off", u.id));
            Ok("1".into())
        }
        _ => Err((StatusCode::NOT_FOUND, "Unknown request".into())),
    }
}

/// An administrator turns a user's two-factor sign-in off (a lost phone).
pub async fn reset(app: &App, user: Id) -> Result<bool, String> {
    let done = app.side.mfa_delete(user).await?;
    app.set_mfa(user, false);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_follow_rfc_6238() {
        // RFC 6238, appendix B (SHA-1): the last 6 of its 8 digits.
        let secret = b"12345678901234567890";
        assert_eq!(hotp(secret, 59 / 30, 8), "94287082");
        assert_eq!(hotp(secret, 1_111_111_109 / 30, 8), "07081804");
        assert_eq!(hotp(secret, 1_234_567_890 / 30, 8), "89005924");
        assert_eq!(hotp(secret, 59 / 30, 6), "287082");
        let b32 = base32(secret);
        assert_eq!(b32, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(base32_decode(&b32).unwrap(), secret.to_vec());
        // A code works in its step and the ones next to it, once.
        let now = 1_111_111_109 / 30;
        assert_eq!(check_code(&b32, "081804", 0, now), Some(now));
        assert_eq!(check_code(&b32, "081 804", 0, now + 1), Some(now));
        assert_eq!(check_code(&b32, "081804", now, now), None, "used already");
        assert_eq!(check_code(&b32, "081804", 0, now + 5), None, "too old");
        assert_eq!(check_code(&b32, "12345", 0, now), None);
    }

    #[test]
    fn hmac_sha256_follows_rfc_4231() {
        let mac = hmac::<Sha256>(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(hex(&mac), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    }

    #[test]
    fn recovery_codes_work_once() {
        let (codes, hashes) = new_recovery_codes();
        assert_eq!(codes.len(), RECOVERY_CODES);
        let left = use_recovery(&hashes, &codes[3].to_uppercase().replace('-', " ")).unwrap();
        assert_eq!(left.split_whitespace().count(), RECOVERY_CODES - 1);
        assert!(use_recovery(&left, &codes[3]).is_none());
        assert!(use_recovery(&hashes, "nope").is_none());
    }

    #[test]
    fn the_app_address_names_company_and_user() {
        let uri = otpauth_uri("Acme & Co", "emma", "ABC");
        assert_eq!(uri, "otpauth://totp/Acme%20%26%20Co:emma?secret=ABC&issuer=Acme%20%26%20Co&algorithm=SHA1&digits=6&period=30");
    }
}
