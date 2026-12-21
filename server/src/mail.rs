//! Outgoing e-mail: documents sent from the app, the daily notification
//! e-mails, password reset links and test messages.
//!
//! Every e-mail goes into the table `mail_queue` first; a worker sends it
//! through the company's mail server (SMTP) and tries again when that fails
//! for a moment (after 1 minute, 5, 30, 2 and 6 hours), then marks it failed.
//! The Server console shows the queue. Without `JERP_SMTP_HOST` nothing can
//! be sent: the app says so, and nothing is queued.
//!
//! The attached document is the same page as the printout (HTML): the
//! recipient opens it in a browser, and can print it or save it as PDF.
//!
//! | Variable | Meaning | Default |
//! |---|---|---|
//! | `JERP_SMTP_HOST` | The mail server (empty: no e-mail) | |
//! | `JERP_SMTP_PORT` | Its port | `587` (`465` with `tls`, `25` with `none`) |
//! | `JERP_SMTP_USER`, `JERP_SMTP_PASSWORD` | Sign-in at the mail server (empty: none) | |
//! | `JERP_SMTP_FROM` | Sender, e.g. `Acme Ltd <billing@acme.example>` | `JERP_SMTP_USER` |
//! | `JERP_SMTP_TLS` | `starttls`, `tls` (implicit, port 465) or `none` (a relay in your own network only) | `starttls` |

use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::side::{NewMail, QueuedMail};
use crate::{setting, App};

/// Waits before the next try of an e-mail that could not be sent; after the
/// last, it is marked failed.
const RETRIES: [i64; 5] = [60, 300, 1800, 7200, 21600];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tls {
    Starttls,
    Implicit,
    None,
}

/// The mail server, from `JERP_SMTP_*`.
#[derive(Clone)]
pub struct MailConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    password: String,
    pub from: String,
    pub tls: Tls,
}

impl MailConfig {
    /// `None` without `JERP_SMTP_HOST`. `Err` for settings that cannot work.
    pub fn from_env() -> Result<Option<MailConfig>, String> {
        let host = setting("JERP_SMTP_HOST", "").trim().to_string();
        if host.is_empty() {
            return Ok(None);
        }
        let tls = match setting("JERP_SMTP_TLS", "starttls").trim().to_lowercase().as_str() {
            "starttls" => Tls::Starttls,
            "tls" | "ssl" | "implicit" => Tls::Implicit,
            "none" | "off" => Tls::None,
            other => return Err(format!("JERP_SMTP_TLS must be starttls, tls or none, not '{other}'")),
        };
        let default_port = match tls {
            Tls::Starttls => 587,
            Tls::Implicit => 465,
            Tls::None => 25,
        };
        let port = match setting("JERP_SMTP_PORT", "").trim() {
            "" => default_port,
            p => p.parse::<u16>().map_err(|_| format!("JERP_SMTP_PORT must be a port number, not '{p}'"))?,
        };
        let user = setting("JERP_SMTP_USER", "");
        let from = setting("JERP_SMTP_FROM", &user).trim().to_string();
        if from.parse::<Mailbox>().is_err() {
            return Err("Set JERP_SMTP_FROM to the sender address, e.g. \"Acme Ltd <billing@acme.example>\"".into());
        }
        Ok(Some(MailConfig { host, port, user, password: setting("JERP_SMTP_PASSWORD", ""), from, tls }))
    }

    /// How it is shown in the console (never the password).
    pub fn describe(&self) -> String {
        let tls = match self.tls {
            Tls::Starttls => "STARTTLS",
            Tls::Implicit => "TLS",
            Tls::None => "no encryption",
        };
        format!("{}:{} ({tls}{})", self.host, self.port, if self.user.is_empty() { "" } else { ", with sign-in" })
    }
}

/// The addresses of a field, separated by commas or semicolons.
fn addresses(field: &str) -> Result<Vec<Mailbox>, String> {
    field
        .split([',', ';'])
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(|a| a.parse::<Mailbox>().map_err(|e| format!("'{a}' is not an e-mail address: {e}")))
        .collect()
}

/// The e-mail as it is sent.
fn build(cfg: &MailConfig, m: &QueuedMail) -> Result<Message, String> {
    let from: Mailbox = cfg.from.parse().map_err(|e| format!("JERP_SMTP_FROM: {e}"))?;
    let mut b = Message::builder().from(from).subject(m.subject.clone());
    let to = addresses(&m.to)?;
    if to.is_empty() {
        return Err("The e-mail has no recipient".into());
    }
    for a in to {
        b = b.to(a);
    }
    for a in addresses(&m.cc)? {
        b = b.cc(a);
    }
    for a in addresses(&m.bcc)? {
        b = b.bcc(a);
    }
    if let Some(a) = addresses(&m.reply_to)?.into_iter().next() {
        b = b.reply_to(a);
    }
    let text = SinglePart::plain(m.body.clone());
    let message = match &m.attachment {
        Some(bytes) if !bytes.is_empty() => {
            let name = if m.attachment_name.trim().is_empty() { "document.html".to_string() } else { m.attachment_name.clone() };
            let file = Attachment::new(name).body(bytes.clone(), ContentType::TEXT_HTML);
            b.multipart(MultiPart::mixed().singlepart(text).singlepart(file))
        }
        _ => b.singlepart(text),
    };
    message.map_err(|e| format!("The e-mail could not be written: {e}"))
}

/// Send one e-mail. `Err((permanent, why))`: a permanent error is not tried again.
async fn send(cfg: &MailConfig, m: &QueuedMail) -> Result<(), (bool, String)> {
    let message = build(cfg, m).map_err(|e| (true, e))?;
    let builder = match cfg.tls {
        Tls::Starttls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&cfg.host).map_err(|e| (true, e.to_string()))?,
        Tls::Implicit => AsyncSmtpTransport::<Tokio1Executor>::relay(&cfg.host).map_err(|e| (true, e.to_string()))?,
        Tls::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(cfg.host.as_str()),
    };
    let mut builder = builder.port(cfg.port).timeout(Some(Duration::from_secs(30)));
    if !cfg.user.is_empty() {
        builder = builder.credentials(Credentials::new(cfg.user.clone(), cfg.password.clone()));
    }
    let transport = builder.build();
    transport.send(message).await.map(|_| ()).map_err(|e| (e.is_permanent(), e.to_string()))
}

impl App {
    /// Can e-mail be sent (is a mail server set up)?
    pub fn mail_ready(&self) -> bool {
        self.mail.is_some()
    }

    /// Put an e-mail into the queue and wake the worker.
    pub async fn queue_mail(&self, m: NewMail) -> Result<i64, String> {
        if self.mail.is_none() {
            return Err(NOT_SET_UP.into());
        }
        let id = self.side.mail_enqueue(&m).await?;
        self.mail_wake.notify_one();
        Ok(id)
    }
}

/// Why nothing can be sent.
pub const NOT_SET_UP: &str =
    "E-mail is not set up on this server. The administrator sets JERP_SMTP_HOST and JERP_SMTP_FROM (see the server guide).";

/// Sends the queue: every 15 seconds, and at once when an e-mail is queued.
pub async fn worker(app: App) {
    let Some(cfg) = app.mail.as_ref().map(|c| (**c).clone()) else { return };
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            _ = app.mail_wake.notified() => {}
        }
        let due = match app.side.mail_due(20).await {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("cannot read the e-mail queue: {e}");
                continue;
            }
        };
        for m in due {
            let saved = match send(&cfg, &m).await {
                Ok(()) => {
                    tracing::info!(mail = m.id, "e-mail sent");
                    app.side.mail_sent(m.id).await
                }
                Err((permanent, error)) => {
                    let retry = if permanent { None } else { RETRIES.get(m.attempts.max(0) as usize).copied() };
                    if retry.is_none() {
                        app.events.error(format!("E-mail #{} could not be sent: {error}", m.id));
                    } else {
                        tracing::warn!(mail = m.id, "e-mail not sent yet: {error}");
                    }
                    app.side.mail_failed(m.id, &error, retry).await
                }
            };
            if let Err(e) = saved {
                tracing::warn!("cannot note an e-mail as sent: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(to: &str, attachment: Option<Vec<u8>>) -> QueuedMail {
        QueuedMail {
            id: 1,
            to: to.into(),
            cc: String::new(),
            bcc: "me@acme.example".into(),
            reply_to: "billing@acme.example".into(),
            subject: "Invoice INV-1".into(),
            body: "Dear customer".into(),
            attachment_name: "Invoice INV-1.html".into(),
            attachment,
            attempts: 0,
        }
    }

    #[test]
    fn e_mails_carry_the_document_as_an_attachment() {
        let cfg = MailConfig { host: "smtp.example".into(), port: 587, user: String::new(), password: String::new(), from: "Acme <noreply@acme.example>".into(), tls: Tls::Starttls };
        let m = build(&cfg, &mail("a@b.example, c@d.example", Some(b"<html>INV-1</html>".to_vec()))).unwrap();
        let text = String::from_utf8_lossy(&m.formatted()).to_string();
        assert!(text.contains("Subject: Invoice INV-1"));
        assert!(text.contains("Invoice INV-1.html"));
        assert!(text.contains("text/html"));
        assert!(!text.contains("me@acme.example"), "a blind copy is not in the headers");
        assert!(build(&cfg, &mail("", None)).is_err());
        assert!(build(&cfg, &mail("not an address", None)).is_err());
    }
}
