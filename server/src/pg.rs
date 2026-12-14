//! The company database on the server: PostgreSQL.
//!
//! The same layout as the desktop's SQLite file: one row per record
//! (`kind`, `id`, JSON text), the settings, and an append-only audit log.
//! After every command only the records that changed are written, in one
//! transaction. For your own SQL reports, `data::jsonb` turns a row into JSON.
//!
//! * Each record row keeps the revision of its last change, so the protection
//!   against overwriting a colleague's newer changes survives restarts.
//! * Each transaction also stores its revision (`meta.rev`): after a failed
//!   commit the server can find out whether the change was saved after all.
//! * Commands sent with a request id are remembered (`requests`) in the same
//!   transaction, so a repeated request is recognized instead of run twice.
//! * One server per database: the connection holds an advisory lock.

use std::collections::HashMap;
use std::time::Duration;

use jerp_core::store::{Changes, Snapshot};
use jerp_core::{Database, Id};
use tokio_postgres::{Client, NoTls};

/// How many audit entries are loaded into memory (all of them stay in the database).
const AUDIT_IN_MEMORY: i64 = 5000;
/// Key of the advisory lock that allows only one JERP server per database.
const SERVER_LOCK: i64 = 0x4A45_5250; // "JERP"
/// Remembered request ids are kept this long.
const REQUEST_DAYS: i32 = 30;

/// The revision at which each record was last changed, by `(kind, id)`.
pub type Revisions = HashMap<(String, Id), u64>;

fn err(e: tokio_postgres::Error) -> String {
    format!("Database error: {e}")
}

/// Why connecting failed.
pub enum ConnectError {
    /// The database cannot be reached (yet).
    Unreachable(String),
    /// Another JERP server is using this database.
    InUse,
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectError::Unreachable(e) => write!(f, "{e}"),
            ConnectError::InUse => write!(
                f,
                "Another JERP server is already using this database. Run only one JERP server per company database."
            ),
        }
    }
}

/// A command remembered by its request id.
pub struct Request<'a> {
    pub id: &'a str,
    pub user: Id,
    /// The command's outcome as JSON, returned again for a repeated request.
    pub outcome: &'a str,
}

pub struct Store {
    url: String,
    client: Client,
    /// What is in the database, to find the changed records.
    snapshot: Snapshot,
}

async fn connect(url: &str) -> Result<Client, ConnectError> {
    let (client, conn) = tokio_postgres::connect(url, NoTls).await.map_err(|e| ConnectError::Unreachable(err(e)))?;
    tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::warn!("database connection closed: {e}");
        }
    });
    let locked: bool = client
        .query_one("SELECT pg_try_advisory_lock($1)", &[&SERVER_LOCK])
        .await
        .map_err(|e| ConnectError::Unreachable(err(e)))?
        .get(0);
    if !locked {
        return Err(ConnectError::InUse);
    }
    Ok(client)
}

impl Store {
    /// Connect (waiting up to a minute for the database to start), take the
    /// one-server lock and create or upgrade the tables.
    pub async fn open(url: &str) -> Result<Store, String> {
        let mut tries = 0;
        let client = loop {
            match connect(url).await {
                Ok(c) => break c,
                Err(ConnectError::Unreachable(e)) if tries < 30 => {
                    tries += 1;
                    tracing::info!("waiting for the database ({e})");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                Err(e) => return Err(e.to_string()),
            }
        };
        client
            .batch_execute(&format!(
                "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS records (
                     kind TEXT NOT NULL,
                     id   BIGINT NOT NULL,
                     data TEXT NOT NULL,
                     PRIMARY KEY (kind, id)
                 );
                 CREATE TABLE IF NOT EXISTS audit (id BIGINT PRIMARY KEY, data TEXT NOT NULL);
                 ALTER TABLE records ADD COLUMN IF NOT EXISTS rev BIGINT NOT NULL DEFAULT 0;
                 CREATE TABLE IF NOT EXISTS requests (
                     id      TEXT PRIMARY KEY,
                     user_id BIGINT NOT NULL,
                     outcome TEXT NOT NULL,
                     at      TIMESTAMPTZ NOT NULL DEFAULT now()
                 );
                 DELETE FROM requests WHERE at < now() - interval '{REQUEST_DAYS} days';"
            ))
            .await
            .map_err(err)?;
        Ok(Store { url: url.to_string(), client, snapshot: Snapshot::default() })
    }

    /// Connect again if the database restarted (taking the lock again).
    async fn reconnect_if_needed(&mut self) -> Result<(), String> {
        if self.client.is_closed() {
            self.client = connect(&self.url).await.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// True when the database answers.
    pub async fn ping(&self) -> bool {
        !self.client.is_closed() && self.client.simple_query("SELECT 1").await.is_ok()
    }

    /// True for a new, empty database.
    pub async fn is_empty(&self) -> Result<bool, String> {
        let row = self.client.query_opt("SELECT value FROM meta WHERE key = 'core'", &[]).await.map_err(err)?;
        Ok(row.is_none())
    }

    /// The revision of the last transaction that was saved.
    pub async fn committed_rev(&mut self) -> Result<u64, String> {
        self.reconnect_if_needed().await?;
        let row = self.client.query_opt("SELECT value FROM meta WHERE key = 'rev'", &[]).await.map_err(err)?;
        Ok(row.and_then(|r| r.get::<_, String>(0).parse().ok()).unwrap_or(0))
    }

    /// A remembered request: the user who sent it and its outcome (JSON).
    pub async fn find_request(&mut self, id: &str) -> Result<Option<(Id, String)>, String> {
        self.reconnect_if_needed().await?;
        let row = self.client.query_opt("SELECT user_id, outcome FROM requests WHERE id = $1", &[&id]).await.map_err(err)?;
        Ok(row.map(|r| (r.get::<_, i64>(0) as Id, r.get::<_, String>(1))))
    }

    /// Read everything (upgrading data written by older versions), with the
    /// revision of each record's last change.
    pub async fn load(&mut self) -> Result<(Database, Revisions), String> {
        self.reconnect_if_needed().await?;
        let meta: String =
            self.client.query_one("SELECT value FROM meta WHERE key = 'core'", &[]).await.map_err(err)?.get(0);
        let mut revs = Revisions::new();
        let rows: Vec<(String, Id, String)> = self
            .client
            .query("SELECT kind, id, data, rev FROM records", &[])
            .await
            .map_err(err)?
            .iter()
            .map(|r| {
                let (kind, id) = (r.get::<_, String>(0), r.get::<_, i64>(1) as Id);
                revs.insert((kind.clone(), id), r.get::<_, i64>(3).max(0) as u64);
                (kind, id, r.get::<_, String>(2))
            })
            .collect();
        let audit: Vec<(Id, String)> = self
            .client
            .query(
                "SELECT id, data FROM (SELECT id, data FROM audit ORDER BY id DESC LIMIT $1) a ORDER BY id",
                &[&AUDIT_IN_MEMORY],
            )
            .await
            .map_err(err)?
            .iter()
            .map(|r| (r.get::<_, i64>(0) as Id, r.get::<_, String>(1)))
            .collect();
        let db = Database::from_rows(
            &meta,
            rows.iter().map(|(k, _, d)| (k.clone(), d.clone())).collect(),
            audit.iter().map(|(_, a)| a.clone()).collect(),
        )?;
        self.snapshot = Snapshot::from_stored(&meta, &rows, audit.last().map(|(id, a)| (*id, a.as_str())));
        // Store whatever the upgrade changed (usually nothing).
        let rev = revs.values().copied().max().unwrap_or(0).max(self.committed_rev().await?);
        self.write(&db, rev, None).await?;
        Ok((db, revs))
    }

    /// Write the changes since the last write, in one transaction, marking
    /// changed records with `rev` (and remembering `request`). Returns `None`
    /// when there was nothing to write, else the records that were written or
    /// deleted, as `(kind, id)` (empty when only settings or the audit log
    /// changed).
    pub async fn write(&mut self, db: &Database, rev: u64, request: Option<Request<'_>>) -> Result<Option<Vec<(String, Id)>>, String> {
        let (changes, next) = self.snapshot.diff(db)?;
        if changes.is_empty() {
            return Ok(None);
        }
        // The database restarted: connect again (nothing was lost, the
        // snapshot still describes what is stored).
        self.reconnect_if_needed().await.map_err(|e| format!("Could not save data: {e}"))?;
        apply(&mut self.client, &changes, rev as i64, request).await.map_err(|e| format!("Could not save data: {e}"))?;
        self.snapshot = next;
        Ok(Some(changes.upserts.iter().map(|r| (r.kind.clone(), r.id)).chain(changes.deletes.iter().cloned()).collect()))
    }
}

async fn apply(client: &mut Client, ch: &Changes, rev: i64, request: Option<Request<'_>>) -> Result<(), tokio_postgres::Error> {
    let tx = client.transaction().await?;
    let up = tx
        .prepare(
            "INSERT INTO records (kind, id, data, rev) VALUES ($1, $2, $3, $4)
             ON CONFLICT (kind, id) DO UPDATE SET data = excluded.data, rev = excluded.rev",
        )
        .await?;
    for r in &ch.upserts {
        tx.execute(&up, &[&r.kind, &(r.id as i64), &r.data, &rev]).await?;
    }
    let del = tx.prepare("DELETE FROM records WHERE kind = $1 AND id = $2").await?;
    for (kind, id) in &ch.deletes {
        tx.execute(&del, &[kind, &(*id as i64)]).await?;
    }
    if ch.audit_reset {
        tx.execute("DELETE FROM audit", &[]).await?;
    }
    let au = tx
        .prepare("INSERT INTO audit (id, data) VALUES ($1, $2) ON CONFLICT (id) DO UPDATE SET data = excluded.data")
        .await?;
    for (id, data) in &ch.audit {
        tx.execute(&au, &[&(*id as i64), data]).await?;
    }
    let meta = "INSERT INTO meta (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = excluded.value";
    if let Some(m) = &ch.meta {
        tx.execute(meta, &[&"core", m]).await?;
    }
    tx.execute(meta, &[&"rev", &rev.to_string()]).await?;
    if let Some(r) = request {
        tx.execute(
            "INSERT INTO requests (id, user_id, outcome) VALUES ($1, $2, $3) ON CONFLICT (id) DO NOTHING",
            &[&r.id, &(r.user as i64), &r.outcome],
        )
        .await?;
    }
    tx.commit().await
}
