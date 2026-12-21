//! What the server keeps next to the company data, in tables of its own:
//! sessions, the e-mail queue, API tokens, webhooks and their deliveries,
//! the runs of the daily jobs, two-factor sign-in and password reset links.
//!
//! None of it is business data: it is not in backups (JERP backups hold the
//! company data), and it is read and written on a connection of its own, so
//! it never waits for the company data nor holds it up. A failed query is
//! logged and tried again later; nothing here can stop a change from being
//! saved.

use std::collections::HashMap;
use std::time::Duration;

use jerp_core::Id;
use tokio::task::AbortHandle;
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, NoTls, Row};

/// How long one query may take.
const WAIT: Duration = Duration::from_secs(15);

type Conn = Option<(Client, AbortHandle)>;
type Param<'a> = &'a (dyn ToSql + Sync);

pub struct SideDb {
    url: String,
    conn: tokio::sync::Mutex<Conn>,
}

/// A local time (`YYYY-MM-DDTHH:MM:SS`) from seconds since 1970.
pub fn local(secs: Option<i64>) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(secs?, 0)?;
    Some(at.with_timezone(&chrono::Local).format("%Y-%m-%dT%H:%M:%S").to_string())
}

/// `extract(epoch …)` of a timestamp column, as seconds (for [`local`]).
fn epoch(column: &str) -> String {
    format!("extract(epoch from {column})::bigint")
}

/// An e-mail waiting to be sent.
pub struct QueuedMail {
    pub id: i64,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub reply_to: String,
    pub subject: String,
    pub body: String,
    pub attachment_name: String,
    pub attachment: Option<Vec<u8>>,
    pub attempts: i32,
}

/// An e-mail to put in the queue.
#[derive(Default)]
pub struct NewMail {
    pub user: Option<Id>,
    /// What it is about, e.g. `Invoice 12` (for the console).
    pub record: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub reply_to: String,
    pub subject: String,
    pub body: String,
    pub attachment_name: String,
    pub attachment: Option<Vec<u8>>,
}

/// An API token as stored (its hash, never the token).
#[derive(Clone)]
pub struct TokenRow {
    pub id: i64,
    pub name: String,
    pub user: Id,
    pub hash: String,
    pub prefix: String,
    pub read_only: bool,
    pub created: Option<String>,
    pub created_by: String,
    pub last_used: Option<String>,
    pub revoked: bool,
}

/// A webhook.
#[derive(Clone)]
pub struct HookRow {
    pub id: i64,
    pub url: String,
    pub secret: String,
    pub events: String,
    pub active: bool,
    pub created: Option<String>,
}

/// A webhook call waiting to be made.
pub struct DueDelivery {
    pub id: i64,
    pub hook_id: i64,
    pub event: String,
    pub payload: String,
    pub attempts: i32,
}

/// Two-factor sign-in of a user.
pub struct MfaRow {
    pub secret: String,
    pub enabled: bool,
    /// Hashes of the unused recovery codes, separated by spaces.
    pub recovery: String,
    /// The last time step a code was accepted for (a code works once).
    pub last_step: i64,
}

/// The latest run of a daily job.
pub struct JobRun {
    pub day: String,
    pub started: Option<String>,
    pub finished: Option<String>,
    pub ok: bool,
    pub message: String,
}

impl SideDb {
    pub fn new(url: &str) -> SideDb {
        SideDb { url: url.to_string(), conn: tokio::sync::Mutex::new(None) }
    }

    /// Create the tables (and forget what is too old to matter).
    pub async fn init(&self) -> Result<(), String> {
        self.batch(
            "CREATE TABLE IF NOT EXISTS sessions (
                 id      TEXT PRIMARY KEY,
                 user_id BIGINT NOT NULL,
                 key     TEXT NOT NULL,
                 seen    TIMESTAMPTZ NOT NULL DEFAULT now(),
                 created TIMESTAMPTZ NOT NULL DEFAULT now()
             );
             CREATE TABLE IF NOT EXISTS mail_queue (
                 id              BIGSERIAL PRIMARY KEY,
                 created         TIMESTAMPTZ NOT NULL DEFAULT now(),
                 user_id         BIGINT,
                 record          TEXT NOT NULL DEFAULT '',
                 to_addr         TEXT NOT NULL,
                 cc              TEXT NOT NULL DEFAULT '',
                 bcc             TEXT NOT NULL DEFAULT '',
                 reply_to        TEXT NOT NULL DEFAULT '',
                 subject         TEXT NOT NULL,
                 body            TEXT NOT NULL,
                 attachment_name TEXT NOT NULL DEFAULT '',
                 attachment      BYTEA,
                 status          TEXT NOT NULL DEFAULT 'queued',
                 attempts        INT NOT NULL DEFAULT 0,
                 next_try        TIMESTAMPTZ NOT NULL DEFAULT now(),
                 last_error      TEXT NOT NULL DEFAULT '',
                 sent_at         TIMESTAMPTZ
             );
             CREATE INDEX IF NOT EXISTS mail_queue_due ON mail_queue (status, next_try);
             CREATE TABLE IF NOT EXISTS api_tokens (
                 id         BIGSERIAL PRIMARY KEY,
                 name       TEXT NOT NULL,
                 user_id    BIGINT NOT NULL,
                 hash       TEXT NOT NULL UNIQUE,
                 prefix     TEXT NOT NULL,
                 read_only  BOOLEAN NOT NULL DEFAULT false,
                 created    TIMESTAMPTZ NOT NULL DEFAULT now(),
                 created_by TEXT NOT NULL DEFAULT '',
                 last_used  TIMESTAMPTZ,
                 revoked    BOOLEAN NOT NULL DEFAULT false
             );
             CREATE TABLE IF NOT EXISTS webhooks (
                 id      BIGSERIAL PRIMARY KEY,
                 url     TEXT NOT NULL,
                 secret  TEXT NOT NULL,
                 events  TEXT NOT NULL,
                 active  BOOLEAN NOT NULL DEFAULT true,
                 created TIMESTAMPTZ NOT NULL DEFAULT now()
             );
             CREATE TABLE IF NOT EXISTS webhook_deliveries (
                 id           BIGSERIAL PRIMARY KEY,
                 hook_id      BIGINT NOT NULL,
                 event        TEXT NOT NULL,
                 payload      TEXT NOT NULL,
                 status       TEXT NOT NULL DEFAULT 'queued',
                 attempts     INT NOT NULL DEFAULT 0,
                 next_try     TIMESTAMPTZ NOT NULL DEFAULT now(),
                 last_status  INT,
                 last_error   TEXT NOT NULL DEFAULT '',
                 created      TIMESTAMPTZ NOT NULL DEFAULT now(),
                 delivered_at TIMESTAMPTZ
             );
             CREATE INDEX IF NOT EXISTS webhook_deliveries_due ON webhook_deliveries (status, next_try);
             CREATE TABLE IF NOT EXISTS job_runs (
                 id       BIGSERIAL PRIMARY KEY,
                 job      TEXT NOT NULL,
                 day      TEXT NOT NULL,
                 manual   BOOLEAN NOT NULL DEFAULT false,
                 started  TIMESTAMPTZ NOT NULL DEFAULT now(),
                 finished TIMESTAMPTZ,
                 ok       BOOLEAN NOT NULL DEFAULT false,
                 message  TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS job_runs_job ON job_runs (job, id);
             CREATE TABLE IF NOT EXISTS mfa (
                 user_id   BIGINT PRIMARY KEY,
                 secret    TEXT NOT NULL,
                 enabled   BOOLEAN NOT NULL DEFAULT false,
                 recovery  TEXT NOT NULL DEFAULT '',
                 last_step BIGINT NOT NULL DEFAULT 0,
                 updated   TIMESTAMPTZ NOT NULL DEFAULT now()
             );
             CREATE TABLE IF NOT EXISTS password_resets (
                 id      TEXT PRIMARY KEY,
                 user_id BIGINT NOT NULL,
                 expires TIMESTAMPTZ NOT NULL,
                 used    BOOLEAN NOT NULL DEFAULT false
             );
             DELETE FROM password_resets WHERE expires < now() - interval '1 day';
             DELETE FROM mail_queue WHERE status <> 'queued' AND created < now() - interval '90 days';
             DELETE FROM webhook_deliveries WHERE created < now() - interval '30 days';
             DELETE FROM job_runs WHERE started < now() - interval '400 days';",
        )
        .await
    }

    /// The connection, made (again) when needed.
    async fn client(&self) -> Result<tokio::sync::MutexGuard<'_, Conn>, String> {
        let mut slot = self.conn.lock().await;
        if slot.as_ref().is_none_or(|(c, _)| c.is_closed()) {
            *slot = Some(connect(&self.url).await?);
        }
        Ok(slot)
    }

    /// A query took too long: connect again next time.
    fn drop_connection(slot: &mut Conn) {
        if let Some((_, conn)) = slot.take() {
            conn.abort();
        }
    }

    async fn batch(&self, sql: &str) -> Result<(), String> {
        let mut slot = self.client().await?;
        let Some((c, _)) = slot.as_ref() else { return Err("not connected".into()) };
        let r = tokio::time::timeout(WAIT, c.batch_execute(sql)).await;
        match r {
            Ok(r) => r.map_err(|e| format!("Database error: {e}")),
            Err(_) => {
                Self::drop_connection(&mut slot);
                Err("Database error: no answer from the database".into())
            }
        }
    }

    pub async fn query(&self, sql: &str, params: &[Param<'_>]) -> Result<Vec<Row>, String> {
        let mut slot = self.client().await?;
        let Some((c, _)) = slot.as_ref() else { return Err("not connected".into()) };
        let r = tokio::time::timeout(WAIT, c.query(sql, params)).await;
        match r {
            Ok(r) => r.map_err(|e| format!("Database error: {e}")),
            Err(_) => {
                Self::drop_connection(&mut slot);
                Err("Database error: no answer from the database".into())
            }
        }
    }

    pub async fn execute(&self, sql: &str, params: &[Param<'_>]) -> Result<u64, String> {
        let mut slot = self.client().await?;
        let Some((c, _)) = slot.as_ref() else { return Err("not connected".into()) };
        let r = tokio::time::timeout(WAIT, c.execute(sql, params)).await;
        match r {
            Ok(r) => r.map_err(|e| format!("Database error: {e}")),
            Err(_) => {
                Self::drop_connection(&mut slot);
                Err("Database error: no answer from the database".into())
            }
        }
    }

    // ───────────────────────── sessions ─────────────────────────

    /// Sessions seen within `idle_secs`: `(id, user, key, seconds since seen)`.
    pub async fn sessions(&self, idle_secs: i64) -> Result<Vec<(String, Id, String, i64)>, String> {
        let rows = self
            .query(
                "SELECT id, user_id, key, extract(epoch from now() - seen)::bigint FROM sessions
                 WHERE seen > now() - ($1::bigint * interval '1 second')",
                &[&idle_secs],
            )
            .await?;
        Ok(rows.iter().map(|r| (r.get(0), r.get::<_, i64>(1) as Id, r.get(2), r.get::<_, i64>(3).max(0))).collect())
    }

    pub async fn session_start(&self, id: &str, user: Id, key: &str) -> Result<(), String> {
        let sql = "INSERT INTO sessions (id, user_id, key) VALUES ($1, $2, $3) ON CONFLICT (id) DO UPDATE SET user_id = excluded.user_id, key = excluded.key, seen = now()";
        self.execute(sql, &[&id, &(user as i64), &key]).await.map(|_| ())
    }

    pub async fn session_seen(&self, id: &str, key: &str) -> Result<(), String> {
        self.execute("UPDATE sessions SET seen = now(), key = $2 WHERE id = $1", &[&id, &key]).await.map(|_| ())
    }

    pub async fn session_end(&self, id: &str) -> Result<(), String> {
        self.execute("DELETE FROM sessions WHERE id = $1", &[&id]).await.map(|_| ())
    }

    pub async fn sessions_end_all(&self) -> Result<(), String> {
        self.execute("DELETE FROM sessions", &[]).await.map(|_| ())
    }

    /// Forget sessions not seen for `idle_secs`.
    pub async fn sessions_prune(&self, idle_secs: i64) -> Result<(), String> {
        self.execute("DELETE FROM sessions WHERE seen < now() - ($1::bigint * interval '1 second')", &[&idle_secs]).await.map(|_| ())
    }

    // ───────────────────────── e-mail ─────────────────────────

    pub async fn mail_enqueue(&self, m: &NewMail) -> Result<i64, String> {
        let user = m.user.map(|u| u as i64);
        let rows = self
            .query(
                "INSERT INTO mail_queue (user_id, record, to_addr, cc, bcc, reply_to, subject, body, attachment_name, attachment)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
                &[&user, &m.record, &m.to, &m.cc, &m.bcc, &m.reply_to, &m.subject, &m.body, &m.attachment_name, &m.attachment],
            )
            .await?;
        rows.first().map(|r| r.get::<_, i64>(0)).ok_or_else(|| "The e-mail could not be queued".to_string())
    }

    /// E-mails due to be sent (oldest first).
    pub async fn mail_due(&self, limit: i64) -> Result<Vec<QueuedMail>, String> {
        let rows = self
            .query(
                "SELECT id, to_addr, cc, bcc, reply_to, subject, body, attachment_name, attachment, attempts FROM mail_queue
                 WHERE status = 'queued' AND next_try <= now() ORDER BY id LIMIT $1",
                &[&limit],
            )
            .await?;
        Ok(rows
            .iter()
            .map(|r| QueuedMail {
                id: r.get(0),
                to: r.get(1),
                cc: r.get(2),
                bcc: r.get(3),
                reply_to: r.get(4),
                subject: r.get(5),
                body: r.get(6),
                attachment_name: r.get(7),
                attachment: r.get(8),
                attempts: r.get(9),
            })
            .collect())
    }

    pub async fn mail_sent(&self, id: i64) -> Result<(), String> {
        let sql = "UPDATE mail_queue SET status = 'sent', sent_at = now(), attempts = attempts + 1, last_error = '', attachment = NULL WHERE id = $1";
        self.execute(sql, &[&id]).await.map(|_| ())
    }

    /// Sending failed: try again in `retry_secs`, or (`None`) give up.
    pub async fn mail_failed(&self, id: i64, error: &str, retry_secs: Option<i64>) -> Result<(), String> {
        match retry_secs {
            Some(secs) => {
                let sql = "UPDATE mail_queue SET attempts = attempts + 1, last_error = $2, next_try = now() + ($3::bigint * interval '1 second') WHERE id = $1";
                self.execute(sql, &[&id, &error, &secs]).await
            }
            None => {
                let sql = "UPDATE mail_queue SET status = 'failed', attempts = attempts + 1, last_error = $2 WHERE id = $1";
                self.execute(sql, &[&id, &error]).await
            }
        }
        .map(|_| ())
    }

    /// The newest e-mails of the queue, for the console.
    pub async fn mail_list(&self, limit: i64) -> Result<Vec<serde_json::Value>, String> {
        let sql = format!(
            "SELECT id, {}, to_addr, subject, status, attempts, last_error, {}, {}, record FROM mail_queue ORDER BY id DESC LIMIT $1",
            epoch("created"),
            epoch("sent_at"),
            epoch("next_try")
        );
        let rows = self.query(&sql, &[&limit]).await?;
        Ok(rows
            .iter()
            .map(|r| {
                let status: String = r.get(4);
                serde_json::json!({
                    "id": r.get::<_, i64>(0),
                    "created": local(r.get(1)),
                    "to": r.get::<_, String>(2),
                    "subject": r.get::<_, String>(3),
                    "attempts": r.get::<_, i32>(5),
                    "last_error": r.get::<_, String>(6),
                    "sent_at": local(r.get(7)),
                    "next_try": if status == "queued" { local(r.get(8)) } else { None },
                    "record": r.get::<_, String>(9),
                    "status": status,
                })
            })
            .collect())
    }

    /// Send a failed or waiting e-mail again now.
    pub async fn mail_retry(&self, id: i64) -> Result<bool, String> {
        let sql = "UPDATE mail_queue SET status = 'queued', next_try = now(), attempts = 0 WHERE id = $1 AND status <> 'sent'";
        self.execute(sql, &[&id]).await.map(|n| n > 0)
    }

    pub async fn mail_delete(&self, id: i64) -> Result<bool, String> {
        self.execute("DELETE FROM mail_queue WHERE id = $1", &[&id]).await.map(|n| n > 0)
    }

    /// E-mails waiting and failed, for the status.
    pub async fn mail_counts(&self) -> Result<(i64, i64), String> {
        let rows = self
            .query("SELECT count(*) FILTER (WHERE status = 'queued'), count(*) FILTER (WHERE status = 'failed') FROM mail_queue", &[])
            .await?;
        Ok(rows.first().map(|r| (r.get(0), r.get(1))).unwrap_or((0, 0)))
    }

    // ───────────────────────── API tokens ─────────────────────────

    pub async fn tokens(&self) -> Result<Vec<TokenRow>, String> {
        let sql = format!(
            "SELECT id, name, user_id, hash, prefix, read_only, {}, created_by, {}, revoked FROM api_tokens ORDER BY id",
            epoch("created"),
            epoch("last_used")
        );
        let rows = self.query(&sql, &[]).await?;
        Ok(rows
            .iter()
            .map(|r| TokenRow {
                id: r.get(0),
                name: r.get(1),
                user: r.get::<_, i64>(2) as Id,
                hash: r.get(3),
                prefix: r.get(4),
                read_only: r.get(5),
                created: local(r.get(6)),
                created_by: r.get(7),
                last_used: local(r.get(8)),
                revoked: r.get(9),
            })
            .collect())
    }

    pub async fn token_create(&self, name: &str, user: Id, hash: &str, prefix: &str, read_only: bool, by: &str) -> Result<i64, String> {
        let rows = self
            .query(
                "INSERT INTO api_tokens (name, user_id, hash, prefix, read_only, created_by) VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
                &[&name, &(user as i64), &hash, &prefix, &read_only, &by],
            )
            .await?;
        rows.first().map(|r| r.get::<_, i64>(0)).ok_or_else(|| "The token could not be stored".to_string())
    }

    pub async fn token_revoke(&self, id: i64) -> Result<bool, String> {
        self.execute("UPDATE api_tokens SET revoked = true WHERE id = $1 AND NOT revoked", &[&id]).await.map(|n| n > 0)
    }

    pub async fn token_used(&self, id: i64) -> Result<(), String> {
        self.execute("UPDATE api_tokens SET last_used = now() WHERE id = $1", &[&id]).await.map(|_| ())
    }

    // ───────────────────────── webhooks ─────────────────────────

    pub async fn hooks(&self) -> Result<Vec<HookRow>, String> {
        let sql = format!("SELECT id, url, secret, events, active, {} FROM webhooks ORDER BY id", epoch("created"));
        let rows = self.query(&sql, &[]).await?;
        Ok(rows
            .iter()
            .map(|r| HookRow { id: r.get(0), url: r.get(1), secret: r.get(2), events: r.get(3), active: r.get(4), created: local(r.get(5)) })
            .collect())
    }

    /// Add (`id` 0) or change a webhook; returns its id.
    pub async fn hook_save(&self, id: i64, url: &str, secret: &str, events: &str, active: bool) -> Result<i64, String> {
        if id == 0 {
            let rows = self
                .query("INSERT INTO webhooks (url, secret, events, active) VALUES ($1, $2, $3, $4) RETURNING id", &[&url, &secret, &events, &active])
                .await?;
            return rows.first().map(|r| r.get::<_, i64>(0)).ok_or_else(|| "The webhook could not be stored".to_string());
        }
        let n = self
            .execute("UPDATE webhooks SET url = $2, secret = $3, events = $4, active = $5 WHERE id = $1", &[&id, &url, &secret, &events, &active])
            .await?;
        if n == 0 {
            return Err("This webhook no longer exists".into());
        }
        Ok(id)
    }

    pub async fn hook_delete(&self, id: i64) -> Result<bool, String> {
        self.execute("DELETE FROM webhook_deliveries WHERE hook_id = $1", &[&id]).await?;
        self.execute("DELETE FROM webhooks WHERE id = $1", &[&id]).await.map(|n| n > 0)
    }

    pub async fn delivery_enqueue(&self, hook: i64, event: &str, payload: &str) -> Result<(), String> {
        self.execute("INSERT INTO webhook_deliveries (hook_id, event, payload) VALUES ($1, $2, $3)", &[&hook, &event, &payload]).await.map(|_| ())
    }

    pub async fn deliveries_due(&self, limit: i64) -> Result<Vec<DueDelivery>, String> {
        let rows = self
            .query(
                "SELECT id, hook_id, event, payload, attempts FROM webhook_deliveries WHERE status = 'queued' AND next_try <= now() ORDER BY id LIMIT $1",
                &[&limit],
            )
            .await?;
        Ok(rows.iter().map(|r| DueDelivery { id: r.get(0), hook_id: r.get(1), event: r.get(2), payload: r.get(3), attempts: r.get(4) }).collect())
    }

    pub async fn delivery_done(&self, id: i64, status: i32) -> Result<(), String> {
        let sql = "UPDATE webhook_deliveries SET status = 'delivered', attempts = attempts + 1, last_status = $2, last_error = '', delivered_at = now() WHERE id = $1";
        self.execute(sql, &[&id, &status]).await.map(|_| ())
    }

    /// A call failed: try again in `retry_secs`, or (`None`) give up.
    pub async fn delivery_failed(&self, id: i64, status: Option<i32>, error: &str, retry_secs: Option<i64>) -> Result<(), String> {
        match retry_secs {
            Some(secs) => {
                let sql = "UPDATE webhook_deliveries SET attempts = attempts + 1, last_status = $2, last_error = $3, next_try = now() + ($4::bigint * interval '1 second') WHERE id = $1";
                self.execute(sql, &[&id, &status, &error, &secs]).await
            }
            None => {
                let sql = "UPDATE webhook_deliveries SET status = 'failed', attempts = attempts + 1, last_status = $2, last_error = $3 WHERE id = $1";
                self.execute(sql, &[&id, &status, &error]).await
            }
        }
        .map(|_| ())
    }

    pub async fn deliveries_recent(&self, limit: i64) -> Result<Vec<serde_json::Value>, String> {
        let sql = format!(
            "SELECT id, hook_id, event, status, attempts, last_status, last_error, {}, {} FROM webhook_deliveries ORDER BY id DESC LIMIT $1",
            epoch("created"),
            epoch("delivered_at")
        );
        let rows = self.query(&sql, &[&limit]).await?;
        Ok(rows
            .iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.get::<_, i64>(0),
                    "hook_id": r.get::<_, i64>(1),
                    "event": r.get::<_, String>(2),
                    "status": r.get::<_, String>(3),
                    "attempts": r.get::<_, i32>(4),
                    "last_status": r.get::<_, Option<i32>>(5),
                    "last_error": r.get::<_, String>(6),
                    "created": local(r.get(7)),
                    "delivered_at": local(r.get(8)),
                })
            })
            .collect())
    }

    // ───────────────────────── daily jobs ─────────────────────────

    pub async fn job_start(&self, job: &str, day: &str, manual: bool) -> Result<i64, String> {
        let rows = self.query("INSERT INTO job_runs (job, day, manual) VALUES ($1, $2, $3) RETURNING id", &[&job, &day, &manual]).await?;
        rows.first().map(|r| r.get::<_, i64>(0)).ok_or_else(|| "The job run could not be noted".to_string())
    }

    pub async fn job_finish(&self, id: i64, ok: bool, message: &str) -> Result<(), String> {
        self.execute("UPDATE job_runs SET finished = now(), ok = $2, message = $3 WHERE id = $1", &[&id, &ok, &message]).await.map(|_| ())
    }

    /// The latest run of each job.
    pub async fn jobs_last(&self) -> Result<HashMap<String, JobRun>, String> {
        let sql = format!(
            "SELECT DISTINCT ON (job) job, day, {}, {}, ok, message FROM job_runs ORDER BY job, id DESC",
            epoch("started"),
            epoch("finished")
        );
        let rows = self.query(&sql, &[]).await?;
        Ok(rows
            .iter()
            .map(|r| {
                let run = JobRun { day: r.get(1), started: local(r.get(2)), finished: local(r.get(3)), ok: r.get(4), message: r.get(5) };
                (r.get::<_, String>(0), run)
            })
            .collect())
    }

    /// Did the schedule run `job` on `day` already?
    pub async fn job_ran(&self, job: &str, day: &str) -> Result<bool, String> {
        let rows = self.query("SELECT 1 FROM job_runs WHERE job = $1 AND day = $2 AND NOT manual LIMIT 1", &[&job, &day]).await?;
        Ok(!rows.is_empty())
    }

    // ───────────────────────── two-factor sign-in ─────────────────────────

    pub async fn mfa(&self, user: Id) -> Result<Option<MfaRow>, String> {
        let rows = self.query("SELECT secret, enabled, recovery, last_step FROM mfa WHERE user_id = $1", &[&(user as i64)]).await?;
        Ok(rows.first().map(|r| MfaRow { secret: r.get(0), enabled: r.get(1), recovery: r.get(2), last_step: r.get(3) }))
    }

    /// A new secret, not in use until a code from it was entered.
    pub async fn mfa_pending(&self, user: Id, secret: &str) -> Result<(), String> {
        let sql = "INSERT INTO mfa (user_id, secret) VALUES ($1, $2)
                   ON CONFLICT (user_id) DO UPDATE SET secret = excluded.secret, enabled = false, recovery = '', last_step = 0, updated = now()";
        self.execute(sql, &[&(user as i64), &secret]).await.map(|_| ())
    }

    pub async fn mfa_enable(&self, user: Id, recovery: &str, step: i64) -> Result<(), String> {
        let sql = "UPDATE mfa SET enabled = true, recovery = $2, last_step = $3, updated = now() WHERE user_id = $1";
        self.execute(sql, &[&(user as i64), &recovery, &step]).await.map(|_| ())
    }

    /// A code was used: remember its step, and the recovery codes left.
    pub async fn mfa_used(&self, user: Id, recovery: &str, step: i64) -> Result<(), String> {
        let sql = "UPDATE mfa SET recovery = $2, last_step = $3, updated = now() WHERE user_id = $1";
        self.execute(sql, &[&(user as i64), &recovery, &step]).await.map(|_| ())
    }

    pub async fn mfa_delete(&self, user: Id) -> Result<bool, String> {
        self.execute("DELETE FROM mfa WHERE user_id = $1", &[&(user as i64)]).await.map(|n| n > 0)
    }

    pub async fn mfa_users(&self) -> Result<Vec<Id>, String> {
        let rows = self.query("SELECT user_id FROM mfa WHERE enabled ORDER BY user_id", &[]).await?;
        Ok(rows.iter().map(|r| r.get::<_, i64>(0) as Id).collect())
    }

    // ───────────────────────── password reset ─────────────────────────

    pub async fn reset_create(&self, id: &str, user: Id, minutes: i64) -> Result<(), String> {
        let sql = "INSERT INTO password_resets (id, user_id, expires) VALUES ($1, $2, now() + ($3::bigint * interval '1 minute'))";
        self.execute(sql, &[&id, &(user as i64), &minutes]).await.map(|_| ())
    }

    /// The user of a link that is valid (and from now on used).
    pub async fn reset_take(&self, id: &str) -> Result<Option<Id>, String> {
        let rows = self
            .query("UPDATE password_resets SET used = true WHERE id = $1 AND NOT used AND expires > now() RETURNING user_id", &[&id])
            .await?;
        Ok(rows.first().map(|r| r.get::<_, i64>(0) as Id))
    }

    /// A user's earlier links stop working (a new one was sent, or the password changed).
    pub async fn resets_end(&self, user: Id) -> Result<(), String> {
        self.execute("UPDATE password_resets SET used = true WHERE user_id = $1", &[&(user as i64)]).await.map(|_| ())
    }

    // ───────────────────────── record history ─────────────────────────

    /// The audit entries (JSON) that may be about record `id`, newest first.
    pub async fn audit_of(&self, id: Id, limit: i64) -> Result<Vec<String>, String> {
        let needle = format!("\"entity_id\":{id}");
        let rows = self.query("SELECT data FROM audit WHERE strpos(data, $1) > 0 ORDER BY id DESC LIMIT $2", &[&needle, &limit]).await?;
        Ok(rows.iter().map(|r| r.get::<_, String>(0)).collect())
    }
}

/// A connection for these tables (without the one-server lock).
async fn connect(url: &str) -> Result<(Client, AbortHandle), String> {
    let mut config: tokio_postgres::Config = url.parse().map_err(|e| format!("Database error: {e}"))?;
    config.connect_timeout(Duration::from_secs(10)).keepalives_idle(Duration::from_secs(30));
    let (client, conn) = config.connect(NoTls).await.map_err(|e| format!("Database error: {e}"))?;
    let conn = tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::warn!("database connection for server tables closed: {e}");
        }
    })
    .abort_handle();
    Ok((client, conn))
}
