//! The company database on desktop and mobile: one SQLite file.
//!
//! Each record is one row (`kind`, `id`, JSON data), plus the settings and an
//! append-only audit log. After every command only the records that changed
//! are written, inside one transaction: either the whole change is on disk or
//! none of it is, even if the computer loses power.
//!
//! The contents of attached documents (CVs, contracts, scanned bills) are in
//! the table `files`, by SHA-256 fingerprint, written and deleted in the same
//! transaction as the change that adds or releases them.

use std::path::Path;
use std::time::Duration;

use jerp_core::files::FileContent;
use jerp_core::store::{Changes, Snapshot};
use jerp_core::table::Before;
use jerp_core::{Database, EntityKind, Id};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension};

/// How many audit entries are loaded into memory (all of them stay on disk).
const AUDIT_IN_MEMORY: i64 = 5000;

fn err(e: rusqlite::Error) -> String {
    format!("Database error: {e}")
}

/// The contents of documents written or deleted with a change.
#[derive(Default, Clone, Copy)]
pub struct FileChanges<'a> {
    /// Contents of new documents (kept if already stored).
    pub new: &'a [FileContent],
    /// Fingerprints of contents that no document uses any more.
    pub released: &'a [String],
}

pub struct Store {
    conn: Connection,
    /// What is on disk, to find the changed records.
    snapshot: Snapshot,
}

impl Store {
    /// Open (or create) the database file and its tables. The file is locked
    /// while it is open: the data lives in memory, so a second copy of the app
    /// would write over the changes of the first.
    pub fn open(path: &Path) -> Result<Store, String> {
        let conn = Connection::open(path).map_err(err)?;
        conn.busy_timeout(Duration::from_secs(1)).map_err(err)?;
        conn.execute_batch(
            "PRAGMA locking_mode = EXCLUSIVE;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS records (
                 kind TEXT NOT NULL,
                 id   INTEGER NOT NULL,
                 data TEXT NOT NULL,
                 PRIMARY KEY (kind, id)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS audit (id INTEGER PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS files (sha256 TEXT PRIMARY KEY, content BLOB NOT NULL);",
        )
        .map_err(|e| match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => "JERP is already open. Close the other window first.".into(),
            _ => err(e),
        })?;
        Ok(Store { conn, snapshot: Snapshot::default() })
    }

    /// True for a new, empty database.
    pub fn is_empty(&self) -> Result<bool, String> {
        let meta: Option<String> =
            self.conn.query_row("SELECT value FROM meta WHERE key = 'core'", [], |r| r.get(0)).optional().map_err(err)?;
        Ok(meta.is_none())
    }

    /// Read everything (checked like a data file).
    pub fn load(&mut self) -> Result<Database, String> {
        let meta: String = self.conn.query_row("SELECT value FROM meta WHERE key = 'core'", [], |r| r.get(0)).map_err(err)?;
        // What the workflow rules did: not there in a file from before it had a row of its own.
        let workflows: Option<String> =
            self.conn.query_row("SELECT value FROM meta WHERE key = 'workflows'", [], |r| r.get(0)).optional().map_err(err)?;
        let rows: Vec<(String, Id, String)> = {
            let mut stmt = self.conn.prepare("SELECT kind, id, data FROM records").map_err(err)?;
            let it = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as Id, r.get::<_, String>(2)?)))
                .map_err(err)?;
            it.collect::<Result<_, _>>().map_err(err)?
        };
        let audit: Vec<(Id, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, data FROM (SELECT id, data FROM audit ORDER BY id DESC LIMIT ?1) ORDER BY id")
                .map_err(err)?;
            let it = stmt.query_map([AUDIT_IN_MEMORY], |r| Ok((r.get::<_, i64>(0)? as Id, r.get::<_, String>(1)?))).map_err(err)?;
            it.collect::<Result<_, _>>().map_err(err)?
        };
        let snapshot = Snapshot::from_stored(&meta, &rows, audit.last().map(|(id, a)| (*id, a.as_str()))).with_workflows(workflows.as_deref());
        let db = Database::from_rows_with(
            &meta,
            workflows.as_deref(),
            rows.into_iter().map(|(k, _, d)| (k, d)).collect(),
            audit.into_iter().map(|(_, a)| a).collect(),
        )?;
        self.snapshot = snapshot;
        // Store what reading changed, e.g. a new field's default (usually nothing).
        self.write(&db)?;
        Ok(db)
    }

    /// Write the changes since the last write, in one transaction.
    pub fn write(&mut self, db: &Database) -> Result<(), String> {
        self.write_since(db, None, FileChanges::default()).map(drop)
    }

    /// The contents stored under a fingerprint (`None`: not stored here).
    pub fn file(&self, sha256: &str) -> Result<Option<Vec<u8>>, String> {
        self.conn
            .query_row("SELECT content FROM files WHERE sha256 = ?1", [sha256], |r| r.get::<_, Vec<u8>>(0))
            .optional()
            .map_err(err)
    }

    /// Like [`Store::write`], with the contents of documents to store and
    /// delete; `before`, the data as last written, makes finding the changes
    /// much faster. Returns the records written or deleted.
    pub fn write_since(&mut self, db: &Database, before: Option<&Before>, files: FileChanges<'_>) -> Result<Vec<(EntityKind, Id)>, String> {
        let (changes, next) = match before {
            Some(b) => self.snapshot.diff_since(b, db)?,
            None => self.snapshot.diff(db)?,
        };
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        apply(&mut self.conn, &changes, files).map_err(|e| format!("Could not save data: {e}"))?;
        self.snapshot.commit(next);
        Ok(changes
            .upserts
            .iter()
            .map(|r| (r.kind.as_str(), r.id))
            .chain(changes.deletes.iter().map(|(k, id)| (k.as_str(), *id)))
            .filter_map(|(k, id)| EntityKind::parse(k).map(|k| (k, id)))
            .collect())
    }
}

fn apply(conn: &mut Connection, ch: &Changes, files: FileChanges<'_>) -> Result<(), rusqlite::Error> {
    let tx = conn.transaction()?;
    {
        let mut up = tx.prepare_cached(
            "INSERT INTO records (kind, id, data) VALUES (?1, ?2, ?3)
             ON CONFLICT (kind, id) DO UPDATE SET data = excluded.data",
        )?;
        for r in &ch.upserts {
            up.execute(params![r.kind, r.id as i64, r.data])?;
        }
        let mut del = tx.prepare_cached("DELETE FROM records WHERE kind = ?1 AND id = ?2")?;
        for (kind, id) in &ch.deletes {
            del.execute(params![kind, *id as i64])?;
        }
        if ch.audit_reset {
            tx.execute("DELETE FROM audit", [])?;
        }
        let mut au = tx.prepare_cached("INSERT OR REPLACE INTO audit (id, data) VALUES (?1, ?2)")?;
        for (id, data) in &ch.audit {
            au.execute(params![*id as i64, data])?;
        }
        // An anonymized person's data leaves the older stored entries too.
        let mut found: std::collections::BTreeMap<i64, String> = std::collections::BTreeMap::new();
        if !ch.audit_scrubs.is_empty() {
            let mut look = tx.prepare_cached("SELECT id, data FROM audit WHERE instr(data, ?1) > 0")?;
            for needle in ch.scrub_needles() {
                let rows = look.query_map([needle], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
                for row in rows {
                    let (id, data) = row?;
                    found.insert(id, data);
                }
            }
        }
        let mut rewrite = tx.prepare_cached("UPDATE audit SET data = ?2 WHERE id = ?1")?;
        for (id, data) in &found {
            if let Some(scrubbed) = ch.scrub_stored(data) {
                rewrite.execute(params![id, scrubbed])?;
            }
        }
        let mut put = tx.prepare_cached("INSERT OR IGNORE INTO files (sha256, content) VALUES (?1, ?2)")?;
        for f in files.new {
            put.execute(params![f.sha256, f.bytes])?;
        }
        let mut drop_file = tx.prepare_cached("DELETE FROM files WHERE sha256 = ?1")?;
        for sha256 in files.released {
            drop_file.execute([sha256])?;
        }
        if let Some(meta) = &ch.meta {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('core', ?1) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![meta],
            )?;
        }
        if let Some(workflows) = &ch.workflows {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('workflows', ?1) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![workflows],
            )?;
        }
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jerp_core::{Command, EntityKind, Envelope};

    /// A fresh database file in the temp folder, removed afterwards.
    struct TempDb(std::path::PathBuf);
    impl TempDb {
        fn new(name: &str) -> TempDb {
            let p = std::env::temp_dir().join(format!("jerp-test-{name}-{}.sqlite", std::process::id()));
            let t = TempDb(p);
            t.clean();
            t
        }
        fn clean(&self) {
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", self.0.display()));
            }
        }
    }
    impl Drop for TempDb {
        fn drop(&mut self) {
            self.clean();
        }
    }

    fn rows(db: &Database) -> Vec<(jerp_core::EntityKind, Id, String)> {
        db.record_rows().unwrap()
    }

    #[test]
    fn saves_reopens_and_keeps_changes() {
        let f = TempDb::new("roundtrip");
        let mut db = Database::demo("2026-12-13");
        {
            let mut store = Store::open(&f.0).unwrap();
            assert!(store.is_empty().unwrap());
            store.write(&db).unwrap();
            let lead = db.leads.first().unwrap().id;
            db.execute(Envelope {
                user: "admin".into(),
                now: "2026-12-13T10:00:00".into(),
                cmd: Command::Delete { kind: EntityKind::Lead, id: lead },
            })
            .unwrap();
            store.write(&db).unwrap();
        }
        let mut store = Store::open(&f.0).unwrap();
        assert!(!store.is_empty().unwrap());
        let back = store.load().unwrap();
        assert_eq!(rows(&back), rows(&db));
        assert_eq!(back.audit_log.len(), db.audit_log.len());
        assert!(!back.audit_log.is_empty());
        assert_eq!(back.next_ids, db.next_ids);
        // Loading writes nothing new.
        let (ch, _) = store.snapshot.diff(&back).unwrap();
        assert!(ch.is_empty());
    }

    #[test]
    fn document_contents_are_stored_with_their_change_and_go_with_it() {
        let f = TempDb::new("files");
        let mut db = Database::demo("2026-12-13");
        let mut store = Store::open(&f.0).unwrap();
        store.write(&db).unwrap();
        let customer = db.customers[0].id;
        let file = jerp_core::NewFile { name: "order.pdf".into(), ..Default::default() };
        let mut cmd = Command::Attach { kind: EntityKind::Customer, id: customer, file };
        let contents = jerp_core::files::receive_files(&mut cmd, vec![b"%PDF-1.4 order".to_vec()], &Default::default()).unwrap();
        let env = |cmd| Envelope { user: "admin".into(), now: "2026-12-13T10:00:00".into(), cmd };
        let (out, undo) = db.execute_undoable(env(cmd)).unwrap();
        store.write_since(&db, Some(undo.before()), FileChanges { new: &contents, ..Default::default() }).unwrap();
        let sha = &contents[0].sha256;
        assert_eq!(store.file(sha).unwrap().as_deref(), Some(&b"%PDF-1.4 order"[..]));
        let (_, undo) = db.execute_undoable(env(Command::Delete { kind: EntityKind::Attachment, id: out.id.unwrap() })).unwrap();
        let released = jerp_core::files::released_files(undo.before(), &db);
        assert_eq!(&released[..], std::slice::from_ref(sha));
        store.write_since(&db, Some(undo.before()), FileChanges { released: &released, ..Default::default() }).unwrap();
        assert_eq!(store.file(sha).unwrap(), None);
    }
}
