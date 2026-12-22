//! The company database on the server: PostgreSQL.
//!
//! The same layout as the desktop's SQLite file: one row per record
//! (`kind`, `id`, JSON text), the settings, what the workflow rules did (a
//! meta row of its own, so a rule that runs does not rewrite the settings),
//! and an append-only audit log.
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
//! * The contents of documents (CVs, certificates, contracts) are in the
//!   table `files`, by SHA-256 fingerprint, written and deleted in the same
//!   transaction as the change that adds or releases them. Downloads read
//!   them on a connection of their own ([`FileReader`]).
//! * After connecting again (the database restarted, a query timed out), the
//!   stored revision is compared with the last one this server saved. If they
//!   differ (another writer, or a commit whose answer was lost), writing is
//!   refused ([`SaveError::Diverged`]) until the data has been read back, so an
//!   older copy in memory can never overwrite newer data.

use std::collections::HashMap;
use std::time::Duration;

use jerp_core::files::FileContent;
use jerp_core::store::{Changes, Snapshot};
use jerp_core::table::Before;
use jerp_core::{Database, Id};
use tokio::task::AbortHandle;
use tokio_postgres::{Client, NoTls};

/// How many audit entries are loaded into memory (all of them stay in the database).
const AUDIT_IN_MEMORY: i64 = 5000;
/// Key of the advisory lock that allows only one JERP server per database.
const SERVER_LOCK: i64 = 0x4A45_5250; // "JERP"
/// Remembered request ids are kept this long.
const REQUEST_DAYS: i32 = 30;

/// The revision at which each record was last changed, by `(kind, id)`.
pub type Revisions = HashMap<(String, Id), u64>;

/// How long a query may take before the database counts as unreachable
/// (a dead network otherwise leaves a query waiting forever).
const QUERY_WAIT: Duration = Duration::from_secs(20);
/// Reading or writing a whole company (start, recovery, restoring a backup).
const BULK_WAIT: Duration = Duration::from_secs(300);

fn err(e: tokio_postgres::Error) -> String {
    format!("Database error: {e}")
}

/// A query that failed; `timed_out`: the connection may be dead.
struct Failed {
    timed_out: bool,
    msg: String,
}

/// Run a query, giving up after `wait`.
async fn within<T>(wait: Duration, f: impl std::future::Future<Output = Result<T, tokio_postgres::Error>>) -> Result<T, Failed> {
    match tokio::time::timeout(wait, f).await {
        Ok(r) => r.map_err(|e| Failed { timed_out: false, msg: err(e) }),
        Err(_) => Err(Failed { timed_out: true, msg: "Database error: no answer from the database".into() }),
    }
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
    /// Fingerprint of the command (a repeat must be the same command).
    pub hash: &'a str,
    /// The command's outcome as JSON, returned again for a repeated request.
    pub outcome: &'a str,
}

/// The contents of documents written or deleted with a change.
#[derive(Default, Clone, Copy)]
pub struct FileChanges<'a> {
    /// Contents of new documents (kept if already stored).
    pub new: &'a [FileContent],
    /// Fingerprints of contents that no document uses any more.
    pub released: &'a [String],
}

/// A request remembered by its id.
pub struct Remembered {
    pub user: Id,
    /// The outcome as JSON.
    pub outcome: String,
    /// Fingerprint of the command.
    pub hash: String,
}

/// Why saving failed.
#[derive(Debug)]
pub enum SaveError {
    /// The transaction failed (it may still have been committed if the
    /// connection broke during the commit: ask [`Store::committed_rev`]).
    Failed(String),
    /// Nothing was written: after connecting again the database holds a
    /// different revision than this server last saved. Read the data back
    /// ([`Store::load`]) before writing again.
    Diverged { committed: u64, expected: u64 },
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Failed(e) => write!(f, "{e}"),
            SaveError::Diverged { committed, expected } => write!(
                f,
                "Could not save data: the database holds revision {committed}, this server last saved {expected}; reading the data again first"
            ),
        }
    }
}

impl From<SaveError> for String {
    fn from(e: SaveError) -> String {
        e.to_string()
    }
}

pub struct Store {
    url: String,
    client: Client,
    /// The task that moves the data of `client`: ending it closes the connection.
    conn: AbortHandle,
    /// A query timed out: connect again before the next one.
    stale: bool,
    /// What is in the database, to find the changed records.
    snapshot: Snapshot,
    /// The revision (`meta.rev`) of the last transaction this server
    /// committed or read: what the database must still hold.
    expected: u64,
    /// After connecting again the database held this other revision.
    diverged: Option<u64>,
    /// Connected again, but the revision has not been compared yet.
    unverified: bool,
}

async fn connect(url: &str) -> Result<(Client, AbortHandle), ConnectError> {
    let mut config: tokio_postgres::Config = url.parse().map_err(|e| ConnectError::Unreachable(err(e)))?;
    // Notice a dead network instead of waiting for it.
    config.connect_timeout(Duration::from_secs(10)).keepalives_idle(Duration::from_secs(30));
    let (client, conn) = config.connect(NoTls).await.map_err(|e| ConnectError::Unreachable(err(e)))?;
    let conn = tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::warn!("database connection closed: {e}");
        }
    })
    .abort_handle();
    let failed = match within(QUERY_WAIT, client.query_one("SELECT pg_try_advisory_lock($1)", &[&SERVER_LOCK])).await {
        Ok(r) if r.get(0) => return Ok((client, conn)),
        Ok(_) => ConnectError::InUse,
        Err(f) => ConnectError::Unreachable(f.msg),
    };
    conn.abort();
    Err(failed)
}

impl Store {
    /// Connect (waiting up to a minute for the database to start), take the
    /// one-server lock and create the tables.
    pub async fn open(url: &str) -> Result<Store, String> {
        let mut tries = 0;
        let (client, conn) = loop {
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
                     rev  BIGINT NOT NULL DEFAULT 0,
                     PRIMARY KEY (kind, id)
                 );
                 CREATE TABLE IF NOT EXISTS audit (id BIGINT PRIMARY KEY, data TEXT NOT NULL);
                 -- The contents of attached documents, by SHA-256 fingerprint.
                 CREATE TABLE IF NOT EXISTS files (
                     sha256    TEXT PRIMARY KEY,
                     content   BYTEA NOT NULL,
                     stored_at TIMESTAMPTZ NOT NULL DEFAULT now()
                 );
                 CREATE TABLE IF NOT EXISTS requests (
                     id      TEXT PRIMARY KEY,
                     user_id BIGINT NOT NULL,
                     outcome TEXT NOT NULL,
                     hash    TEXT NOT NULL,
                     at      TIMESTAMPTZ NOT NULL DEFAULT now()
                 );
                 -- Forgetting old request ids (hourly, while changes wait) needs no full scan.
                 CREATE INDEX IF NOT EXISTS requests_at ON requests (at);
                 DELETE FROM requests WHERE at < now() - interval '{REQUEST_DAYS} days';"
            ))
            .await
            .map_err(err)?;
        Ok(Store { url: url.to_string(), client, conn, stale: false, snapshot: Snapshot::default(), expected: 0, diverged: None, unverified: false })
    }

    /// True when the connection is gone (or a query timed out) or has not
    /// been checked since connecting again.
    pub fn needs_reconnect(&self) -> bool {
        self.stale || self.unverified || self.client.is_closed()
    }

    /// Set when, after connecting again, the database holds another revision
    /// than this server saved last: nothing is written until [`Store::load`].
    pub fn diverged(&self) -> Option<SaveError> {
        self.diverged.map(|committed| SaveError::Diverged { committed, expected: self.expected })
    }

    /// The revision of the last transaction this server committed or read.
    pub fn expected_rev(&self) -> u64 {
        self.expected
    }

    /// Connect again if the database restarted (taking the lock again), then
    /// check that it still holds the revision this server last saved.
    pub async fn reconnect_if_needed(&mut self) -> Result<(), String> {
        if self.stale || self.client.is_closed() {
            // The old connection may still be open (a query took too long). It
            // holds the one-server lock: close it, or this server locks itself
            // out. If the database is still busy with its query, the lock is
            // free once that ends; until then this fails and is tried again.
            self.conn.abort();
            (self.client, self.conn) = connect(&self.url).await.map_err(|e| e.to_string())?;
            self.stale = false;
            self.unverified = true;
        }
        if self.unverified {
            let r = within(QUERY_WAIT, self.client.query_opt("SELECT value FROM meta WHERE key = 'rev'", &[])).await;
            let committed = self.check(r)?.and_then(|r| r.get::<_, String>(0).parse::<u64>().ok()).unwrap_or(0);
            self.unverified = false;
            if committed != self.expected && self.diverged.is_none() {
                tracing::warn!(committed, expected = self.expected, "after connecting again the database holds another revision");
                self.diverged = Some(committed);
            }
        }
        Ok(())
    }

    /// Remember a timeout (the connection is replaced before the next query).
    fn check<T>(&mut self, r: Result<T, Failed>) -> Result<T, String> {
        r.map_err(|f| {
            self.stale |= f.timed_out;
            f.msg
        })
    }

    /// True when the database answers (within a few seconds).
    pub async fn ping(&self) -> bool {
        !self.stale
            && !self.client.is_closed()
            && within(Duration::from_secs(3), self.client.simple_query("SELECT 1")).await.is_ok()
    }

    /// True for a new, empty database.
    pub async fn is_empty(&mut self) -> Result<bool, String> {
        let r = within(QUERY_WAIT, self.client.query_opt("SELECT value FROM meta WHERE key = 'core'", &[])).await;
        Ok(self.check(r)?.is_none())
    }

    /// The revision of the last transaction that was saved.
    pub async fn committed_rev(&mut self) -> Result<u64, String> {
        self.reconnect_if_needed().await?;
        let r = within(QUERY_WAIT, self.client.query_opt("SELECT value FROM meta WHERE key = 'rev'", &[])).await;
        Ok(self.check(r)?.and_then(|r| r.get::<_, String>(0).parse().ok()).unwrap_or(0))
    }

    /// A remembered request: the user who sent it, its outcome and fingerprint.
    pub async fn find_request(&mut self, id: &str) -> Result<Option<Remembered>, String> {
        self.reconnect_if_needed().await?;
        let r = within(QUERY_WAIT, self.client.query_opt("SELECT user_id, outcome, hash FROM requests WHERE id = $1", &[&id])).await;
        Ok(self.check(r)?.map(|r| Remembered { user: r.get::<_, i64>(0) as Id, outcome: r.get(1), hash: r.get(2) }))
    }

    /// Forget remembered requests older than [`REQUEST_DAYS`].
    pub async fn prune_requests(&mut self) {
        let sql = format!("DELETE FROM requests WHERE at < now() - interval '{REQUEST_DAYS} days'");
        let r = within(QUERY_WAIT, self.client.batch_execute(&sql)).await;
        let _ = self.check(r);
    }

    /// Read everything, with the revision of each record's last change.
    pub async fn load(&mut self) -> Result<(Database, Revisions), String> {
        self.reconnect_if_needed().await?;
        let r = within(QUERY_WAIT, self.client.query_one("SELECT value FROM meta WHERE key = 'core'", &[])).await;
        let meta: String = self.check(r)?.get(0);
        // Not there in a database from before it had a row of its own.
        let r = within(QUERY_WAIT, self.client.query_opt("SELECT value FROM meta WHERE key = 'workflows'", &[])).await;
        let workflows: Option<String> = self.check(r)?.map(|r| r.get(0));
        let mut revs = Revisions::new();
        let r = within(BULK_WAIT, self.client.query("SELECT kind, id, data, rev FROM records", &[])).await;
        let rows: Vec<(String, Id, String)> = self
            .check(r)?
            .iter()
            .map(|r| {
                let (kind, id) = (r.get::<_, String>(0), r.get::<_, i64>(1) as Id);
                revs.insert((kind.clone(), id), r.get::<_, i64>(3).max(0) as u64);
                (kind, id, r.get::<_, String>(2))
            })
            .collect();
        let r = within(
            BULK_WAIT,
            self.client.query(
                "SELECT id, data FROM (SELECT id, data FROM audit ORDER BY id DESC LIMIT $1) a ORDER BY id",
                &[&AUDIT_IN_MEMORY],
            ),
        )
        .await;
        let audit: Vec<(Id, String)> = self
            .check(r)?
            .iter()
            .map(|r| (r.get::<_, i64>(0) as Id, r.get::<_, String>(1)))
            .collect();
        let snapshot = Snapshot::from_stored(&meta, &rows, audit.last().map(|(id, a)| (*id, a.as_str()))).with_workflows(workflows.as_deref());
        let db = Database::from_rows_with(
            &meta,
            workflows.as_deref(),
            rows.into_iter().map(|(k, _, d)| (k, d)).collect(),
            audit.into_iter().map(|(_, a)| a).collect(),
        )?;
        self.snapshot = snapshot;
        // Memory now holds what the database holds.
        let committed = self.committed_rev().await?;
        self.expected = committed;
        self.diverged = None;
        // Store what reading changed, e.g. a new field's default (usually nothing).
        let rev = revs.values().copied().max().unwrap_or(0).max(committed);
        self.write(&db, rev, None, None, FileChanges::default()).await?;
        Ok((db, revs))
    }

    /// Write the changes since the last write, in one transaction, marking
    /// changed records with `rev` (and remembering `request`, and storing and
    /// deleting the contents of documents in `files`). `before`, the
    /// data as last written, makes finding the changes much faster. Returns `None`
    /// when there was nothing to write, else the records that were written or
    /// deleted, as `(kind, id)` (empty when only settings or the audit log
    /// changed).
    pub async fn write(
        &mut self,
        db: &Database,
        rev: u64,
        request: Option<Request<'_>>,
        before: Option<&Before>,
        files: FileChanges<'_>,
    ) -> Result<Option<Vec<(String, Id)>>, SaveError> {
        let (changes, next) = match before {
            Some(b) => self.snapshot.diff_since(b, db),
            None => self.snapshot.diff(db),
        }
        .map_err(SaveError::Failed)?;
        if changes.is_empty() {
            return Ok(None);
        }
        // The database restarted: connect again. The snapshot still describes
        // what is stored only if nobody else wrote meanwhile.
        self.reconnect_if_needed().await.map_err(|e| SaveError::Failed(format!("Could not save data: {e}")))?;
        if let Some(e) = self.diverged() {
            return Err(e);
        }
        let wait = if changes.upserts.len() + changes.deletes.len() > 1000 { BULK_WAIT } else { QUERY_WAIT };
        let r = within(wait, apply(&mut self.client, &changes, rev as i64, request, files)).await;
        self.check(r).map_err(|e| SaveError::Failed(format!("Could not save data: {e}")))?;
        self.snapshot.commit(next);
        self.expected = rev;
        Ok(Some(changes.upserts.iter().map(|r| (r.kind.clone(), r.id)).chain(changes.deletes.iter().cloned()).collect()))
    }
}

async fn apply(client: &mut Client, ch: &Changes, rev: i64, request: Option<Request<'_>>, files: FileChanges<'_>) -> Result<(), tokio_postgres::Error> {
    // Rows go in batches (one statement each) rather than one round trip per row.
    const BATCH: usize = 2000;
    let tx = client.transaction().await?;
    for part in ch.upserts.chunks(BATCH) {
        let kinds: Vec<&str> = part.iter().map(|r| r.kind.as_str()).collect();
        let ids: Vec<i64> = part.iter().map(|r| r.id as i64).collect();
        let data: Vec<&str> = part.iter().map(|r| r.data.as_str()).collect();
        tx.execute(
            "INSERT INTO records (kind, id, data, rev)
             SELECT k, i, d, $4 FROM UNNEST($1::text[], $2::bigint[], $3::text[]) AS t(k, i, d)
             ON CONFLICT (kind, id) DO UPDATE SET data = excluded.data, rev = excluded.rev",
            &[&kinds, &ids, &data, &rev],
        )
        .await?;
    }
    for part in ch.deletes.chunks(BATCH) {
        let kinds: Vec<&str> = part.iter().map(|(k, _)| k.as_str()).collect();
        let ids: Vec<i64> = part.iter().map(|(_, id)| *id as i64).collect();
        tx.execute(
            "DELETE FROM records r USING UNNEST($1::text[], $2::bigint[]) AS t(k, i) WHERE r.kind = t.k AND r.id = t.i",
            &[&kinds, &ids],
        )
        .await?;
    }
    if ch.audit_reset {
        tx.execute("DELETE FROM audit", &[]).await?;
    }
    for part in ch.audit.chunks(BATCH) {
        let ids: Vec<i64> = part.iter().map(|(id, _)| *id as i64).collect();
        let data: Vec<&str> = part.iter().map(|(_, d)| d.as_str()).collect();
        tx.execute(
            "INSERT INTO audit (id, data) SELECT i, d FROM UNNEST($1::bigint[], $2::text[]) AS t(i, d)
             ON CONFLICT (id) DO UPDATE SET data = excluded.data",
            &[&ids, &data],
        )
        .await?;
    }
    // An anonymized person's data leaves the older stored entries too (one
    // scan for all of them; those already rewritten above stay as they are).
    if !ch.audit_scrubs.is_empty() {
        let needles = ch.scrub_needles();
        let rows = tx
            .query("SELECT id, data FROM audit WHERE EXISTS (SELECT 1 FROM UNNEST($1::text[]) AS n(t) WHERE strpos(data, n.t) > 0)", &[&needles])
            .await?;
        for row in rows {
            let (id, data): (i64, String) = (row.get(0), row.get(1));
            if let Some(scrubbed) = ch.scrub_stored(&data) {
                tx.execute("UPDATE audit SET data = $2 WHERE id = $1", &[&id, &scrubbed]).await?;
            }
        }
    }
    for f in files.new {
        tx.execute("INSERT INTO files (sha256, content) VALUES ($1, $2) ON CONFLICT (sha256) DO NOTHING", &[&f.sha256, &f.bytes]).await?;
    }
    if !files.released.is_empty() {
        tx.execute("DELETE FROM files WHERE sha256 = ANY($1)", &[&files.released]).await?;
    }
    let meta = "INSERT INTO meta (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = excluded.value";
    if let Some(m) = &ch.meta {
        tx.execute(meta, &[&"core", m]).await?;
    }
    if let Some(w) = &ch.workflows {
        tx.execute(meta, &[&"workflows", w]).await?;
    }
    tx.execute(meta, &[&"rev", &rev.to_string()]).await?;
    if let Some(r) = request {
        tx.execute(
            "INSERT INTO requests (id, user_id, outcome, hash) VALUES ($1, $2, $3, $4) ON CONFLICT (id) DO NOTHING",
            &[&r.id, &(r.user as i64), &r.outcome, &r.hash],
        )
        .await?;
    }
    tx.commit().await
}

/// Reads the contents of documents for downloads, on a connection of its
/// own: a download never waits for changes to the data, nor holds them up.
pub struct FileReader {
    url: String,
    conn: tokio::sync::Mutex<Option<(Client, AbortHandle)>>,
}

impl FileReader {
    pub fn new(url: &str) -> FileReader {
        FileReader { url: url.to_string(), conn: tokio::sync::Mutex::new(None) }
    }

    /// The contents stored under a fingerprint (`None`: not stored here).
    pub async fn read(&self, sha256: &str) -> Result<Option<Vec<u8>>, String> {
        let mut slot = self.conn.lock().await;
        if slot.as_ref().is_none_or(|(c, _)| c.is_closed()) {
            *slot = Some(connect_plain(&self.url).await?);
        }
        let Some((client, _)) = slot.as_ref() else {
            return Err("Database error: not connected".into());
        };
        let found = within(QUERY_WAIT, client.query_opt("SELECT content FROM files WHERE sha256 = $1", &[&sha256])).await;
        match found {
            Ok(row) => Ok(row.map(|r| r.get::<_, Vec<u8>>(0))),
            Err(f) => {
                // Connect again next time (the connection may be dead).
                if let Some((_, conn)) = slot.take() {
                    conn.abort();
                }
                Err(f.msg)
            }
        }
    }
}

/// A connection without the one-server lock (for reading only).
async fn connect_plain(url: &str) -> Result<(Client, AbortHandle), String> {
    let mut config: tokio_postgres::Config = url.parse().map_err(err)?;
    config.connect_timeout(Duration::from_secs(10)).keepalives_idle(Duration::from_secs(30));
    let (client, conn) = config.connect(NoTls).await.map_err(err)?;
    let conn = tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::warn!("database connection for downloads closed: {e}");
        }
    })
    .abort_handle();
    Ok((client, conn))
}
