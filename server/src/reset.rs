//! "Forgot password?" on a company server: a link by e-mail to choose a new
//! password. Offered only when the company switched it on (Company settings
//! → Passwords and sign-in), e-mail is set up and the server knows its own
//! address (`JERP_PUBLIC_URL`, or `JERP_DOMAIN` behind the HTTPS front door).
//!
//! The link carries a random token; the server keeps only its fingerprint,
//! with an expiry. It works once, and asking for a new one ends the older
//! links. Requests are limited per address, and the answer is the same
//! whether the account exists or not.

use std::net::IpAddr;

use axum::http::StatusCode;
use axum::response::Response;
use jerp_core::{Command, Id, PASSWORD_FLOOR};
use serde_json::{json, Value};

use crate::api::{failure, reply, Failure};
use crate::mfa::{hex, random_bytes, sha256_hex};
use crate::side::NewMail;
use crate::{commands, setting, App};

/// The commands answered here (signed out too).
pub fn handles(cmd: &str) -> bool {
    matches!(cmd, "auth_options" | "password_reset_request" | "password_reset_confirm")
}

/// The address of the web app, for links in e-mails (`None`: unknown).
pub fn public_url() -> Option<String> {
    let url = setting("JERP_PUBLIC_URL", "");
    if !url.trim().is_empty() {
        return Some(url.trim().trim_end_matches('/').to_string());
    }
    let domain = setting("JERP_DOMAIN", "");
    (!domain.trim().is_empty() && domain.trim() != "localhost").then(|| format!("https://{}", domain.trim()))
}

/// Can people ask for a link now?
async fn offered(app: &App) -> bool {
    app.mail_ready() && public_url().is_some() && app.data.read().await.db.settings.security.password_reset_by_email
}

const SENT: &str = "If the account has an e-mail address, a link to choose a new password is on its way. Look in your inbox (and spam folder).";
const INVALID: &str = "This link does not work (any more). Ask for a new one on the sign-in page.";

pub async fn handle(app: &App, cmd: &str, args: &Value, from: IpAddr) -> Response {
    let arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let result = match cmd {
        "auth_options" => Ok(json!({ "password_reset": offered(app).await }).to_string()),
        "password_reset_request" => request(app, arg("username").trim(), from).await,
        _ => confirm(app, &arg("token"), &arg("password"), from).await,
    };
    reply(result, 0, None)
}

async fn request(app: &App, username: &str, from: IpAddr) -> Result<String, Failure> {
    if !offered(app).await {
        return Err(failure(StatusCode::FORBIDDEN, "Ask an administrator to set a new password for you."));
    }
    if let Err(wait) = app.resets.attempt(from) {
        return Err(failure(StatusCode::TOO_MANY_REQUESTS, format!("Too many requests. Try again in {} minutes.", wait.as_secs() / 60 + 1)));
    }
    let found = {
        let data = app.data.read().await;
        let minutes = data.db.settings.security.reset_link_minutes.clamp(5, 24 * 60);
        let company = data.db.settings.company_name.clone();
        data.db
            .user_by_name(username)
            .filter(|u| u.active && !u.email.trim().is_empty())
            .map(|u| (u.id, u.username.clone(), u.email.trim().to_string(), minutes, company))
    };
    // The same answer (and about the same time) whether the account exists or not.
    if let Some((id, name, email, minutes, company)) = found {
        let app = app.clone();
        tokio::spawn(async move {
            if let Err(e) = send_link(&app, id, &name, &email, minutes, &company).await {
                tracing::warn!("cannot send a password link: {e}");
            }
        });
    }
    Ok(SENT.into())
}

async fn send_link(app: &App, user: Id, username: &str, email: &str, minutes: u32, company: &str) -> Result<(), String> {
    let url = public_url().ok_or("JERP_PUBLIC_URL is not set")?;
    let token = hex(&random_bytes(32));
    app.side.resets_end(user).await?;
    app.side.reset_create(&sha256_hex(&token), user, i64::from(minutes)).await?;
    let body = format!(
        "Hello,\n\nsomebody (hopefully you) asked for a new password for the JERP account '{username}' of {company}.\n\n\
         Choose a new password here (the link works once, for {minutes} minutes):\n{url}/#reset={token}\n\n\
         If you did not ask for this, ignore this e-mail: your password stays as it is.\n"
    );
    let mail = NewMail { user: Some(user), record: "Password link".into(), to: email.into(), subject: format!("{company}: choose a new JERP password"), body, ..Default::default() };
    app.queue_mail(mail).await.map(|_| ())
}

async fn confirm(app: &App, token: &str, password: &str, from: IpAddr) -> Result<String, Failure> {
    if token.trim().is_empty() || token.len() > 200 {
        return Err(failure(StatusCode::BAD_REQUEST, INVALID));
    }
    if let Err(wait) = app.resets.attempt(from) {
        return Err(failure(StatusCode::TOO_MANY_REQUESTS, format!("Too many requests. Try again in {} minutes.", wait.as_secs() / 60 + 1)));
    }
    // Check the password before using up the link.
    {
        let data = app.data.read().await;
        if password.chars().count() < PASSWORD_FLOOR {
            return Err(failure(StatusCode::BAD_REQUEST, format!("Passwords need at least {PASSWORD_FLOOR} characters")));
        }
        data.db.settings.security.check_password(password).map_err(|e| failure(StatusCode::BAD_REQUEST, e))?;
    }
    let user = app.side.reset_take(&sha256_hex(token)).await.map_err(|e| failure(StatusCode::SERVICE_UNAVAILABLE, e))?;
    let Some(user) = user else {
        return Err(failure(StatusCode::BAD_REQUEST, INVALID));
    };
    let username = {
        let data = app.data.read().await;
        data.db.get::<jerp_core::User>(user).filter(|u| u.active).map(|u| u.username.clone())
    };
    let Some(username) = username else {
        return Err(failure(StatusCode::BAD_REQUEST, INVALID));
    };
    let cmd = Command::SetPassword { user_id: user, password: password.to_string() };
    commands::run_system(app, cmd, &username).await.map_err(|e| failure(StatusCode::BAD_REQUEST, e))?;
    let _ = app.side.resets_end(user).await;
    app.events.info(format!("{username} chose a new password with a link from an e-mail"));
    Ok("Your new password is set. Sign in with it.".into())
}
