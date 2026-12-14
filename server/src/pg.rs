//! The company database on the server: PostgreSQL.
//!
//! The same layout as the desktop's SQLite file: one row per record
//! (`kind`, `id`, JSON text), the settings, and an append-only audit log.
//! After every command only the records that changed are written, in one
//! transaction. For your own SQL reports, `data::jsonb` turns a row into JSON.

use std::time::Duration;

use jerp_core::store::{Changes, Snapshot};
use jerp_core::{Database, Id};
use tokio_postgres::{Client, NoTls};

/// How many audit entries are loaded into memory (all of them stay in the database).
const AUDIT_IN_MEMORY: i64 = 5000;

fn err(e: tokio_postgres::Error) -> String {
    format!("Database error: {e}")
}

pub struct Store {
    url: String,
    client: Client,
    /// What is in the database, to find the changed records.
    snapshot: Snapshot,
}

async fn connect(url: &str) -> Result<Client, tokio_postgres::Error> {
    let (client, conn) = tokio_postgres::connect(url, NoTls).await?;
    tokio::spawn(async move {
        if let Err(e) = conn.await {
            eprintln!("Database connection closed: {e}");
        }
    });
    Ok(client)
}

impl Store {
    /// Connect (waiting up to a minute for the database to start) and create the tables.
    pub async fn open(url: &str) -> Result<Store, String> {
        let mut tries = 0;
        let client = loop {
            match connect(url).await {
                Ok(c) => break c,
                Err(e) if tries < 30 => {
                    tries += 1;
                    eprintln!("Waiting for the database ({e})");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                Err(e) => return Err(err(e)),
            }
        };
        client
            .batch_execute(
                "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS records (
                     kind TEXT NOT NULL,
                     id   BIGINT NOT NULL,
                     data TEXT NOT NULL,
                     PRIMARY KEY (kind, id)
                 );
                 CREATE TABLE IF NOT EXISTS audit (id BIGINT PRIMARY KEY, data TEXT NOT NULL);",
            )
            .await
            .map_err(err)?;
        Ok(Store { url: url.to_string(), client, snapshot: Snapshot::default() })
    }

    /// True for a new, empty database.
    pub async fn is_empty(&self) -> Result<bool, String> {
        let row = self.client.query_opt("SELECT value FROM meta WHERE key = 'core'", &[]).await.map_err(err)?;
        Ok(row.is_none())
    }

    /// Read everything (upgrading data written by older versions).
    pub async fn load(&mut self) -> Result<Database, String> {
        let meta: String =
            self.client.query_one("SELECT value FROM meta WHERE key = 'core'", &[]).await.map_err(err)?.get(0);
        let rows: Vec<(String, Id, String)> = self
            .client
            .query("SELECT kind, id, data FROM records", &[])
            .await
            .map_err(err)?
            .iter()
            .map(|r| (r.get::<_, String>(0), r.get::<_, i64>(1) as Id, r.get::<_, String>(2)))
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
        self.write(&db).await?;
        Ok(db)
    }

    /// Write the changes since the last write, in one transaction. Returns the
    /// records that were written or deleted, as `(kind, id)`.
    pub async fn write(&mut self, db: &Database) -> Result<Vec<(String, Id)>, String> {
        let (changes, next) = self.snapshot.diff(db)?;
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        if self.client.is_closed() {
            // The database restarted: connect again (nothing was lost, the
            // snapshot still describes what is stored).
            self.client = connect(&self.url).await.map_err(|e| format!("Could not save data: {}", err(e)))?;
        }
        apply(&mut self.client, &changes).await.map_err(|e| format!("Could not save data: {e}"))?;
        self.snapshot = next;
        Ok(changes.upserts.iter().map(|r| (r.kind.clone(), r.id)).chain(changes.deletes.iter().cloned()).collect())
    }
}

async fn apply(client: &mut Client, ch: &Changes) -> Result<(), tokio_postgres::Error> {
    let tx = client.transaction().await?;
    let up = tx
        .prepare(
            "INSERT INTO records (kind, id, data) VALUES ($1, $2, $3)
             ON CONFLICT (kind, id) DO UPDATE SET data = excluded.data",
        )
        .await?;
    for r in &ch.upserts {
        tx.execute(&up, &[&r.kind, &(r.id as i64), &r.data]).await?;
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
    if let Some(meta) = &ch.meta {
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('core', $1) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            &[meta],
        )
        .await?;
    }
    tx.commit().await
}
