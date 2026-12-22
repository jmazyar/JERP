//! The supplier portal on a company server: the link with which an invited
//! person at a vendor chooses their password (`supplier_portal_link`).
//!
//! It works as the customer portal's link does (see `portal`): the account
//! is made by the engine ([`jerp_core::SupplierAction::Invite`]) without a
//! password; the link is a random token of which the server keeps only the
//! fingerprint, valid once, for a week, and a new one ends the older ones.
//! With e-mail set up it goes to the account's address and is not shown, so
//! that nobody else can sign in as the vendor (and quote or invoice in its
//! name); without e-mail it is shown to the staff member, who passes it on.
//!
//! Only staff with access to purchasing ask for links, and only for
//! supplier portal accounts: never for a colleague's account, which a link
//! would take over. Each staff member, and the accounts of each vendor, get
//! a limited number of links an hour. Once the person chose a password, a
//! new link only goes out by e-mail.

use std::sync::LazyLock;

use axum::http::StatusCode;
use axum::response::Response;
use jerp_core::{Id, Module, Role, User};
use serde_json::{json, Value};

use crate::api::{failure, reply, Failure};
use crate::mfa::{hex, random_bytes, sha256_hex};
use crate::side::NewMail;
use crate::throttle::Invitations;
use crate::{App, MAINTENANCE};

/// How long an invitation link works (minutes): a week.
const INVITE_MINUTES: i64 = 7 * 24 * 60;

/// Links asked for lately, per staff member and vendor (apart from the
/// customer portal's: vendors and customers are numbered separately).
static LINKS: LazyLock<Invitations> = LazyLock::new(Invitations::default);

/// The requests answered here.
pub fn handles(cmd: &str) -> bool {
    cmd == "supplier_portal_link"
}

pub async fn handle(app: &App, args: &Value, token: Option<&str>) -> Response {
    reply(link(app, args, token).await, 0, None)
}

/// The account, the staff member asking and the company, if `token`
/// belongs to staff who may invite to the supplier portal and `user_id` is
/// a supplier portal account.
async fn invitee(app: &App, user_id: Id, token: Option<&str>) -> Result<(User, Id, String), Failure> {
    let data = app.data.read().await;
    if data.broken.is_some() {
        return Err(failure(StatusCode::SERVICE_UNAVAILABLE, MAINTENANCE));
    }
    let Some(staff) = app.session_user(&data.db, token, true) else {
        return Err(failure(StatusCode::UNAUTHORIZED, "Please sign in again"));
    };
    if matches!(staff.role, Role::Customer | Role::Supplier) || !staff.role.can(Module::Purchasing) {
        return Err(failure(StatusCode::FORBIDDEN, "Only purchasing staff invite vendors to the supplier portal"));
    }
    match data.db.get::<User>(user_id) {
        Some(u) if u.role == Role::Supplier && data.db.portal_vendor(u).is_some() && u.active => {
            Ok((u.clone(), staff.id, data.db.settings.company_name.clone()))
        }
        _ => Err(failure(StatusCode::NOT_FOUND, "This supplier portal account does not exist or is switched off")),
    }
}

async fn link(app: &App, args: &Value, token: Option<&str>) -> Result<String, Failure> {
    if token.is_some_and(crate::tokens::is_token) {
        return Err(failure(StatusCode::FORBIDDEN, "Invitations are sent from the app, not with an API token"));
    }
    let user_id = args.get("user_id").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<Id>().ok())));
    let Some(user_id) = user_id else {
        return Err(failure(StatusCode::BAD_REQUEST, "Bad request: user_id"));
    };
    let (user, staff, company) = invitee(app, user_id, token).await?;
    let url = crate::reset::public_url();
    let email = user.email.trim().to_string();
    let can_mail = url.is_some() && app.mail_ready() && !email.is_empty();
    let has_password = !user.password_hash.is_empty();
    if has_password && !can_mail {
        let msg = "This person has chosen a password already. A new link can only be sent by e-mail (set up e-mail on the server), or an administrator sets a password";
        return Err(failure(StatusCode::CONFLICT, msg));
    }
    // Not by the hundred: each one is an e-mail, or ends the earlier link.
    LINKS
        .attempt(staff, user.vendor_id.unwrap_or_default())
        .map_err(|msg| failure(StatusCode::TOO_MANY_REQUESTS, msg.replace("This customer", "This vendor")))?;
    let secret = hex(&random_bytes(32));
    let unavailable = |e: String| {
        tracing::warn!("cannot make a supplier portal invitation: {e}");
        failure(StatusCode::SERVICE_UNAVAILABLE, "The company database cannot be reached right now. Try again in a moment.")
    };
    app.side.resets_end(user.id).await.map_err(unavailable)?;
    app.side.reset_create(&sha256_hex(&secret), user.id, INVITE_MINUTES).await.map_err(unavailable)?;
    // The address of the web app; without one, the browser adds its own.
    let path = format!("/#reset={secret}");
    let mailed = match &url {
        Some(url) if can_mail => {
            let body = format!(
                "Hello {name},\n\n{company} invites you to its supplier portal. There you answer our requests for \
                 quotation, confirm our orders, announce deliveries, send invoices and see when they are paid.\n\n\
                 Choose your password here (the link works once, for 7 days):\n{url}{path}\n\n\
                 Then sign in with your username: {username}\n",
                name = user.full_name,
                username = user.username,
            );
            let mail = NewMail {
                user: Some(user.id),
                record: "Supplier portal invitation".into(),
                to: email.clone(),
                subject: format!("{company}: your access to our supplier portal"),
                body,
                ..Default::default()
            };
            match app.queue_mail(mail).await {
                Ok(_) => true,
                Err(e) => {
                    tracing::warn!("cannot send a supplier portal invitation: {e}");
                    false
                }
            }
        }
        _ => false,
    };
    app.events.info(format!("A supplier portal invitation was made for {}", user.username));
    if !mailed && has_password {
        let _ = app.side.resets_end(user.id).await;
        return Err(failure(StatusCode::SERVICE_UNAVAILABLE, "The e-mail with the link could not be sent. Try again later"));
    }
    // Sent by e-mail: the link is not shown, so only the vendor has it.
    let shown = (!mailed).then(|| format!("{}{path}", url.unwrap_or_default()));
    Ok(json!({ "mailed": mailed, "email": email, "link": shown, "username": user.username }).to_string())
}
