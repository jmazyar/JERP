//! The Server console's tools for administrators (`/api/admin_*`, checked
//! in [`crate::admin`]): the e-mail queue, the daily jobs, API tokens,
//! webhooks and two-factor sign-in.

use axum::http::StatusCode;
use jerp_core::{DailyJob, Id, User};
use serde_json::{json, Value};

use crate::api::{failure, json as to_json, Failure};
use crate::side::NewMail;
use crate::{now, scheduler, tokens, webhooks, App};

const COMMANDS: [&str; 15] = [
    "admin_mail",
    "admin_mail_retry",
    "admin_mail_delete",
    "admin_mail_test",
    "admin_jobs",
    "admin_job_run",
    "admin_tokens",
    "admin_token_create",
    "admin_token_revoke",
    "admin_webhooks",
    "admin_webhook_save",
    "admin_webhook_delete",
    "admin_webhook_test",
    "admin_mfa_users",
    "admin_mfa_reset",
];

pub fn handles(cmd: &str) -> bool {
    COMMANDS.contains(&cmd)
}

fn arg(args: &Value, k: &str) -> String {
    args.get(k).and_then(|v| v.as_str()).map(str::to_string).or_else(|| args.get(k).filter(|v| v.is_number()).map(Value::to_string)).unwrap_or_default()
}

fn id_arg(args: &Value, k: &str) -> Result<i64, Failure> {
    arg(args, k).trim().parse::<i64>().map_err(|_| failure(StatusCode::BAD_REQUEST, format!("Bad request: {k} must be a number")))
}

fn db_error(e: String) -> Failure {
    failure(StatusCode::SERVICE_UNAVAILABLE, format!("The server's tables cannot be reached: {e}"))
}

fn done(found: Result<bool, String>, gone: &str) -> Result<String, Failure> {
    match found {
        Ok(true) => Ok("1".into()),
        Ok(false) => Err(failure(StatusCode::NOT_FOUND, gone)),
        Err(e) => Err(db_error(e)),
    }
}

pub async fn run(app: &App, cmd: &str, args: &Value, admin: &User) -> Result<String, Failure> {
    match cmd {
        // ───── e-mail ─────
        "admin_mail" => {
            let queue = app.side.mail_list(200).await.map_err(db_error)?;
            let (host, from) = app.mail.as_ref().map(|m| (m.describe(), m.from.clone())).unwrap_or_default();
            to_json(&json!({ "configured": app.mail_ready(), "host": host, "from": from, "queue": queue }))
        }
        "admin_mail_retry" => {
            let r = app.side.mail_retry(id_arg(args, "id")?).await;
            app.mail_wake.notify_one();
            done(r, "This e-mail was sent already or is gone")
        }
        "admin_mail_delete" => done(app.side.mail_delete(id_arg(args, "id")?).await, "This e-mail is gone"),
        "admin_mail_test" => {
            let to = arg(args, "to").trim().to_string();
            let to = if to.is_empty() { admin.email.trim().to_string() } else { to };
            jerp_core::mail_addresses(&to).map_err(|e| failure(StatusCode::BAD_REQUEST, e))?;
            if to.is_empty() {
                return Err(failure(StatusCode::BAD_REQUEST, "Enter the address to send the test to"));
            }
            let company = app.data.read().await.db.settings.company_name.clone();
            let mail = NewMail {
                user: Some(admin.id),
                record: "Test".into(),
                to: to.clone(),
                subject: format!("{company}: JERP test e-mail"),
                body: format!("This is a test e-mail from the JERP server of {company}, sent by {} at {}.\nE-mail works.\n", admin.username, now()),
                ..Default::default()
            };
            app.queue_mail(mail).await.map_err(|e| failure(StatusCode::SERVICE_UNAVAILABLE, e))?;
            app.events.info(format!("{} sent a test e-mail to {to}", admin.username));
            Ok(format!("Test e-mail to {to} queued. Watch its state in the list."))
        }

        // ───── daily jobs ─────
        "admin_jobs" => {
            let settings = app.data.read().await.db.settings.jobs.clone();
            let last = app.side.jobs_last().await.map_err(db_error)?;
            let jobs: Vec<Value> = DailyJob::ALL
                .into_iter()
                .map(|j| {
                    let run = last.get(j.as_str()).map(|r| json!({ "day": r.day, "started": r.started, "finished": r.finished, "ok": r.ok, "message": r.message }));
                    json!({ "job": j.as_str(), "label": j.label(), "enabled": j.enabled(&settings), "last_run": run })
                })
                .collect();
            to_json(&json!({ "run_time": settings.run_time, "next_run": scheduler::next_run(&settings.run_time), "jobs": jobs }))
        }
        "admin_job_run" => {
            let job = DailyJob::parse(&arg(args, "job")).ok_or_else(|| failure(StatusCode::BAD_REQUEST, "Unknown job"))?;
            let today = now()[..10].to_string();
            app.events.info(format!("{} started the daily job '{}'", admin.username, job.label()));
            let (ok, message) = scheduler::run_job(app, job, &today, true).await;
            to_json(&json!({ "ok": ok, "message": message }))
        }

        // ───── API tokens ─────
        "admin_tokens" => {
            let rows = app.side.tokens().await.map_err(db_error)?;
            let data = app.data.read().await;
            let list: Vec<Value> = rows
                .into_iter()
                .map(|t| {
                    let username = data.db.get::<User>(t.user).map(|u| u.username.clone()).unwrap_or_else(|| format!("#{}", t.user));
                    json!({
                        "id": t.id, "name": t.name, "user_id": t.user, "username": username, "read_only": t.read_only,
                        "prefix": t.prefix, "created": t.created, "created_by": t.created_by, "last_used": t.last_used, "revoked": t.revoked,
                    })
                })
                .collect();
            to_json(&list)
        }
        "admin_token_create" => {
            let name: String = arg(args, "name").trim().chars().take(100).collect();
            if name.is_empty() {
                return Err(failure(StatusCode::BAD_REQUEST, "Give the token a name (what uses it)"));
            }
            let user: Id = arg(args, "user_id").trim().parse().map_err(|_| failure(StatusCode::BAD_REQUEST, "Choose the user the token acts as"))?;
            let who = app.data.read().await.db.get::<User>(user).filter(|u| u.active).map(|u| u.username.clone());
            let who = who.ok_or_else(|| failure(StatusCode::BAD_REQUEST, "This user does not exist or is inactive"))?;
            let read_only = arg(args, "read_only") != "0";
            let (token, hash, prefix) = tokens::new_token();
            let id = app.side.token_create(&name, user, &hash, &prefix, read_only, &admin.username).await.map_err(db_error)?;
            app.load_tokens().await.map_err(db_error)?;
            let access = if read_only { "read-only" } else { "read and write" };
            app.events.info(format!("{} created the API token '{name}' ({access}, acting as {who})", admin.username));
            to_json(&json!({ "id": id, "token": token }))
        }
        "admin_token_revoke" => {
            let r = app.side.token_revoke(id_arg(args, "id")?).await;
            app.load_tokens().await.map_err(db_error)?;
            if matches!(r, Ok(true)) {
                app.events.info(format!("{} revoked an API token", admin.username));
            }
            done(r, "This token was revoked already")
        }

        // ───── webhooks ─────
        "admin_webhooks" => {
            let hooks: Vec<Value> = app
                .side
                .hooks()
                .await
                .map_err(db_error)?
                .into_iter()
                .map(|h| {
                    let events: Vec<&str> = h.events.split(',').map(str::trim).filter(|e| !e.is_empty()).collect();
                    json!({ "id": h.id, "url": h.url, "events": events, "active": h.active, "created": h.created })
                })
                .collect();
            let deliveries = app.side.deliveries_recent(100).await.map_err(db_error)?;
            to_json(&json!({ "hooks": hooks, "deliveries": deliveries, "events": webhooks::known_events() }))
        }
        "admin_webhook_save" => {
            let id = match arg(args, "id").trim() {
                "" | "0" => 0,
                s => s.parse::<i64>().map_err(|_| failure(StatusCode::BAD_REQUEST, "Bad request: id must be a number"))?,
            };
            let url = arg(args, "url").trim().to_string();
            check_url(&url, app.cfg.production)?;
            let events: Vec<String> = arg(args, "events").split(',').map(|e| e.trim().to_string()).filter(|e| !e.is_empty()).collect();
            if events.is_empty() {
                return Err(failure(StatusCode::BAD_REQUEST, "Choose at least one event"));
            }
            if let Some(bad) = events.iter().find(|e| e.len() > 80 || !e.chars().all(|c| c.is_ascii_alphanumeric() || "._*".contains(c))) {
                return Err(failure(StatusCode::BAD_REQUEST, format!("'{bad}' is not an event name")));
            }
            let given = arg(args, "secret").trim().to_string();
            let existing = if id == 0 { None } else { app.side.hooks().await.map_err(db_error)?.into_iter().find(|h| h.id == id) };
            if id != 0 && existing.is_none() {
                return Err(failure(StatusCode::NOT_FOUND, "This webhook no longer exists"));
            }
            // A new webhook without a secret gets one (shown once); a changed one keeps its own.
            let (secret, show) = match (given.is_empty(), existing) {
                (false, _) => (given, String::new()),
                (true, Some(h)) => (h.secret, String::new()),
                (true, None) => {
                    let s = webhooks::new_secret();
                    (s.clone(), s)
                }
            };
            if secret.len() < 16 {
                return Err(failure(StatusCode::BAD_REQUEST, "The secret needs at least 16 characters (leave it empty for a new random one)"));
            }
            let active = arg(args, "active") != "0";
            let id = app.side.hook_save(id, &url, &secret, &events.join(","), active).await.map_err(db_error)?;
            app.load_hooks().await.map_err(db_error)?;
            app.events.info(format!("{} saved the webhook to {url}", admin.username));
            to_json(&json!({ "id": id, "secret": show }))
        }
        "admin_webhook_delete" => {
            let r = app.side.hook_delete(id_arg(args, "id")?).await;
            app.load_hooks().await.map_err(db_error)?;
            done(r, "This webhook no longer exists")
        }
        "admin_webhook_test" => {
            let id = id_arg(args, "id")?;
            if !app.hooks.lock().map(|h| h.iter().any(|h| h.id == id)).unwrap_or(false) {
                return Err(failure(StatusCode::NOT_FOUND, "This webhook no longer exists"));
            }
            let company = app.data.read().await.db.settings.company_name.clone();
            let payload = json!({ "event": "ping", "at": now(), "by": admin.username, "company": company, "message": "A test from the JERP Server console" });
            app.side.delivery_enqueue(id, "ping", &payload.to_string()).await.map_err(db_error)?;
            app.hook_wake.notify_one();
            Ok("1".into())
        }

        // ───── two-factor sign-in ─────
        "admin_mfa_users" => to_json(&app.side.mfa_users().await.map_err(db_error)?),
        "admin_mfa_reset" => {
            let user: Id = arg(args, "user_id").trim().parse().map_err(|_| failure(StatusCode::BAD_REQUEST, "Bad request: user_id"))?;
            let r = crate::mfa::reset(app, user).await;
            if matches!(r, Ok(true)) {
                let who = app.data.read().await.db.get::<User>(user).map(|u| u.username.clone()).unwrap_or_default();
                app.events.warn(format!("{} reset the two-factor sign-in of {who}", admin.username));
            }
            done(r, "This user does not use two-factor sign-in")
        }
        _ => Err(failure(StatusCode::NOT_FOUND, "Unknown request")),
    }
}

/// A webhook address: `https://` (plain `http://` only in development or
/// to a host in the own network, e.g. a program next to the server).
fn check_url(url: &str, production: bool) -> Result<(), Failure> {
    let bad = |m: &str| Err(failure(StatusCode::BAD_REQUEST, m));
    if url.len() > 2000 || url.contains(char::is_whitespace) {
        return bad("This is not a web address");
    }
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else {
        return bad("The address must start with https://");
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return bad("The address has no host");
    }
    if production && url.starts_with("http://") && !host.split(':').next().is_some_and(local_host) {
        return bad("Use https:// (plain http:// only for a program in your own network)");
    }
    Ok(())
}

/// A host name of the own network (no dots, `.local`, `.internal`) or a private address.
fn local_host(host: &str) -> bool {
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.is_private() || ip.is_loopback();
    }
    !host.contains('.') || host.ends_with(".local") || host.ends_with(".internal") || host.ends_with(".lan")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhook_addresses_use_https_outside_the_own_network() {
        assert!(check_url("https://erp.example.com/hook", true).is_ok());
        assert!(check_url("http://erp.example.com/hook", true).is_err());
        assert!(check_url("http://crm:8000/hook", true).is_ok());
        assert!(check_url("http://10.0.0.5/hook", true).is_ok());
        assert!(check_url("http://erp.example.com/hook", false).is_ok());
        assert!(check_url("ftp://x", false).is_err());
        assert!(check_url("https://", false).is_err());
    }
}
