//! Outgoing webhooks: other systems hear about what happens in JERP.
//!
//! An administrator adds a webhook in the Server console: an address, the
//! events it wants (`invoice.posted`, `order.*`, `*` …) and a secret. After
//! every saved change the server finds its event (see [`event_of`]) and
//! queues a call to each webhook that wants it (table
//! `webhook_deliveries`). A worker sends them: `POST` with a JSON body,
//! the headers `X-JERP-Event`, `X-JERP-Delivery` and `X-JERP-Signature:
//! sha256=<HMAC-SHA256 of the body with the secret, in hex>`. An answer
//! other than 2xx is tried again later (after 1 minute, 5, 30, 2 and 6
//! hours), then given up; the console shows every delivery.

use std::time::Duration;

use jerp_core::{Command, Database, EntityKind, Outcome, PaymentDirection};
use serde_json::{json, Value};
use sha2::Sha256;

use crate::mfa::{hex, hmac, random_bytes};
use crate::side::HookRow;
use crate::{now, App};

/// Waits before the next try of a failed call; after the last, it is given up.
const RETRIES: [i64; 5] = [60, 300, 1800, 7200, 21600];
/// How long a receiver may take to answer.
const TIMEOUT: Duration = Duration::from_secs(10);

/// `SalesOrder` → `sales_order`.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The event of a command, if other systems may want to hear about it.
pub fn event_of(cmd: &Command) -> Option<String> {
    use Command as C;
    Some(match cmd {
        C::Save { kind, record } => {
            let new = record.get("id").and_then(Value::as_u64).unwrap_or(0) == 0;
            format!("{}.{}", snake(kind.as_str()), if new { "created" } else { "updated" })
        }
        C::Delete { kind, .. } => format!("{}.deleted", snake(kind.as_str())),
        C::Cancel { kind, .. } => format!("{}.cancelled", snake(kind.as_str())),
        C::ConfirmSalesOrder { .. } => "order.confirmed".into(),
        C::DeliverSalesOrder { .. } => "order.delivered".into(),
        C::InvoiceSalesOrder { .. } | C::InvoiceProject { .. } => "invoice.created".into(),
        C::PostInvoice { .. } => "invoice.posted".into(),
        C::PostBill { .. } => "bill.posted".into(),
        C::RegisterPayment { direction: PaymentDirection::Incoming, .. } => "payment.received".into(),
        C::RegisterPayment { .. } => "payment.sent".into(),
        C::RemindInvoice { .. } => "invoice.reminded".into(),
        C::OrderPurchase { .. } => "purchase_order.sent".into(),
        C::ReceivePurchase { .. } => "purchase_order.received".into(),
        C::ShipDelivery { .. } => "delivery.shipped".into(),
        C::ValidateReceipt { .. } => "goods_receipt.validated".into(),
        C::ConvertLead { .. } => "lead.converted".into(),
        C::QuoteOpportunity { .. } => "quote.created".into(),
        C::BillContracts { .. } => "contracts.billed".into(),
        C::HireCandidate { .. } => "employee.hired".into(),
        C::Apply { .. } => "candidate.applied".into(),
        C::DecideLeave { approve, .. } => (if *approve { "leave.approved" } else { "leave.rejected" }).into(),
        C::DecideExpense { approve, .. } => (if *approve { "expense.approved" } else { "expense.rejected" }).into(),
        C::RunPayroll { .. } => "payroll.run".into(),
        C::PayPayroll { .. } => "payroll.paid".into(),
        C::CompleteWorkOrder { .. } => "work_order.completed".into(),
        C::SendDocument { .. } => "document.emailed".into(),
        _ => return None,
    })
}

/// Events to choose from in the console (`<kind>.created`, `.updated`,
/// `.deleted` and `.cancelled` exist for every kind of record).
pub fn known_events() -> Vec<String> {
    let mut list: Vec<String> = [
        "order.confirmed",
        "order.delivered",
        "invoice.created",
        "invoice.posted",
        "invoice.reminded",
        "bill.posted",
        "payment.received",
        "payment.sent",
        "purchase_order.sent",
        "purchase_order.received",
        "delivery.shipped",
        "goods_receipt.validated",
        "lead.converted",
        "quote.created",
        "contracts.billed",
        "employee.hired",
        "candidate.applied",
        "leave.approved",
        "leave.rejected",
        "expense.approved",
        "expense.rejected",
        "payroll.run",
        "payroll.paid",
        "work_order.completed",
        "document.emailed",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for kind in [EntityKind::Customer, EntityKind::Contact, EntityKind::Lead, EntityKind::Opportunity, EntityKind::SalesOrder, EntityKind::Product, EntityKind::Employee] {
        for what in ["created", "updated", "deleted"] {
            list.push(format!("{}.{what}", snake(kind.as_str())));
        }
    }
    list
}

/// Does a webhook's list of events (separated by commas or spaces) take `event`?
pub fn wants(events: &str, event: &str) -> bool {
    events.split([',', ' ']).map(str::trim).filter(|e| !e.is_empty()).any(|e| {
        e == "*" || e == event || e.strip_suffix(".*").is_some_and(|prefix| event.split('.').next() == Some(prefix))
    })
}

/// The signature header of a body.
pub fn signature(secret: &str, body: &str) -> String {
    format!("sha256={}", hex(&hmac::<Sha256>(secret.as_bytes(), body.as_bytes())))
}

/// A new secret for a webhook.
pub fn new_secret() -> String {
    hex(&random_bytes(24))
}

impl App {
    /// Read the webhooks from the database.
    pub async fn load_hooks(&self) -> Result<(), String> {
        let hooks = self.side.hooks().await?;
        if let Ok(mut h) = self.hooks.lock() {
            *h = hooks;
        }
        Ok(())
    }

    /// Queue `event` (of a change that was saved) for the webhooks that want
    /// it. Costs nothing without webhooks.
    pub fn announce(&self, event: &str, outcome: &Outcome, db: &Database, by: &str) {
        let targets: Vec<i64> = match self.hooks.lock() {
            Ok(h) => h.iter().filter(|h| h.active && wants(&h.events, event)).map(|h| h.id).collect(),
            Err(_) => return,
        };
        if targets.is_empty() {
            return;
        }
        let mut record = match (outcome.entity, outcome.id) {
            (Some(kind), Some(id)) => db.get_value(kind, id).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        // Never a password's hash.
        if let Some(fields) = record.as_object_mut() {
            fields.remove("password_hash");
            fields.remove("salt");
        }
        let payload = json!({
            "event": event,
            "at": now(),
            "by": by,
            "company": db.settings.company_name,
            "kind": outcome.entity.map(|k| k.as_str()),
            "id": outcome.id,
            "message": outcome.message,
            "record": record,
        })
        .to_string();
        let (side, wake, event) = (self.side.clone(), self.hook_wake.clone(), event.to_string());
        tokio::spawn(async move {
            for hook in targets {
                if let Err(e) = side.delivery_enqueue(hook, &event, &payload).await {
                    tracing::warn!("cannot queue a webhook call: {e}");
                }
            }
            wake.notify_one();
        });
    }
}

/// Send one call. `Ok(status)` for 2xx; else the status (if any) and why.
async fn post(client: &reqwest::Client, hook: &HookRow, delivery: i64, event: &str, body: &str) -> Result<u16, (Option<u16>, String)> {
    let r = client
        .post(&hook.url)
        .header("content-type", "application/json")
        .header("user-agent", concat!("JERP-Webhook/", env!("CARGO_PKG_VERSION")))
        .header("x-jerp-event", event)
        .header("x-jerp-delivery", delivery.to_string())
        .header("x-jerp-signature", signature(&hook.secret, body))
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| (None, e.to_string()))?;
    let status = r.status().as_u16();
    if r.status().is_success() {
        Ok(status)
    } else {
        Err((Some(status), format!("The receiver answered {status}")))
    }
}

/// Sends the queued calls: every 10 seconds, and at once when one is queued.
pub async fn worker(app: App) {
    let client = match reqwest::Client::builder().timeout(TIMEOUT).redirect(reqwest::redirect::Policy::none()).build() {
        Ok(c) => c,
        Err(e) => {
            app.events.error(format!("Webhooks cannot be sent: {e}"));
            return;
        }
    };
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(10)) => {}
            _ = app.hook_wake.notified() => {}
        }
        let due = match app.side.deliveries_due(20).await {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("cannot read the webhook queue: {e}");
                continue;
            }
        };
        for d in due {
            let hook = app.hooks.lock().ok().and_then(|h| h.iter().find(|h| h.id == d.hook_id).cloned());
            let Some(hook) = hook.filter(|h| h.active) else {
                let _ = app.side.delivery_failed(d.id, None, "The webhook was removed or switched off", None).await;
                continue;
            };
            let result = post(&client, &hook, d.id, &d.event, &d.payload).await;
            let saved = match result {
                Ok(status) => app.side.delivery_done(d.id, i32::from(status)).await,
                Err((status, error)) => {
                    let retry = RETRIES.get(d.attempts.max(0) as usize).copied();
                    if retry.is_none() {
                        app.events.warn(format!("Webhook {} gave up on {} after {} tries: {error}", hook.url, d.event, d.attempts + 1));
                    }
                    app.side.delivery_failed(d.id, status.map(i32::from), &error, retry).await
                }
            };
            if let Err(e) = saved {
                tracing::warn!("cannot note a webhook call: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn events_are_named_after_records_and_steps() {
        assert_eq!(event_of(&Command::PostInvoice { id: 1 }).as_deref(), Some("invoice.posted"));
        assert_eq!(event_of(&Command::HireCandidate { id: 1 }).as_deref(), Some("employee.hired"));
        let new = Command::Save { kind: EntityKind::SalesOrder, record: json!({"id": 0}) };
        assert_eq!(event_of(&new).as_deref(), Some("sales_order.created"));
        assert_eq!(event_of(&Command::AutoReconcile), None);
    }

    #[test]
    fn filters_take_names_prefixes_and_everything() {
        assert!(wants("invoice.posted, order.confirmed", "order.confirmed"));
        assert!(wants("invoice.*", "invoice.posted"));
        assert!(!wants("invoice.*", "bill.posted"));
        assert!(wants("*", "employee.hired"));
        assert!(!wants("", "employee.hired"));
    }

    #[test]
    fn signatures_are_hmac_sha256_of_the_body() {
        // Checked like a receiver would: HMAC-SHA256(secret, body) in hex.
        let sig = signature("key", "The quick brown fox jumps over the lazy dog");
        assert_eq!(sig, "sha256=f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8");
    }
}
