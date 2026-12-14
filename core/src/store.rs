//! Saving the data as individual records.
//!
//! Instead of rewriting one big file after every change, a store keeps one
//! row per record (plus the settings and the audit log). After each command
//! [`Snapshot::diff`] works out exactly which records were added, changed or
//! deleted, so only those rows are written — in one transaction.
//!
//! This module only prepares the rows; the desktop app writes them to
//! SQLite (see `src-tauri`). Loading goes through the same upgrade path as a
//! JSON data file, so stores written by older versions keep working.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::db::Database;
use crate::model::*;
use crate::records::{with_type, Record};

/// One stored record.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub kind: String,
    pub id: Id,
    pub data: String,
}

/// What has to be written to bring the store up to date.
#[derive(Debug, Clone, Default)]
pub struct Changes {
    pub upserts: Vec<Row>,
    pub deletes: Vec<(String, Id)>,
    /// New audit entries `(id, json)`.
    pub audit: Vec<(Id, String)>,
    /// The audit log was replaced (backup import, reset): clear it first.
    pub audit_reset: bool,
    /// Settings and counters, when they changed.
    pub meta: Option<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.upserts.is_empty() && self.deletes.is_empty() && self.audit.is_empty() && !self.audit_reset && self.meta.is_none()
    }
}

/// Everything except the records and the audit log.
#[derive(Serialize, Deserialize, Default)]
struct Meta {
    schema_version: u32,
    settings: Settings,
    next_ids: std::collections::BTreeMap<String, Id>,
}

/// Fingerprints of what is already stored.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    rows: HashMap<(EntityKind, Id), u64>,
    meta: u64,
    /// Last stored audit entry: id and fingerprint.
    audit_last: Option<(Id, u64)>,
    /// Describes a real store (so no `audit_last` means its log is empty),
    /// not a blank one whose contents are unknown.
    stored: bool,
}

fn fingerprint(s: &str) -> u64 {
    // Fixed keys: the same text always gives the same number.
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn kinds() -> impl Iterator<Item = EntityKind> {
    EntityKind::ALL.iter().filter_map(|k| EntityKind::parse(k))
}

impl Database {
    /// Every record serialized: `(kind, id, json)`.
    pub fn record_rows(&self) -> Result<Vec<(EntityKind, Id, String)>, String> {
        let mut out = Vec::new();
        for kind in kinds() {
            with_type!(kind, T => {
                for r in T::coll(self) {
                    out.push((kind, r.id(), serde_json::to_string(r).map_err(|e| e.to_string())?));
                }
            });
        }
        Ok(out)
    }

    fn meta_json(&self) -> Result<String, String> {
        let m = Meta { schema_version: self.schema_version, settings: self.settings.clone(), next_ids: self.next_ids.clone() };
        serde_json::to_string(&m).map_err(|e| e.to_string())
    }

    /// Rebuild the data from stored rows (oldest audit entries first).
    /// Rows of unknown kinds (written by a newer version) are refused.
    pub fn from_rows(meta: &str, rows: Vec<(String, String)>, audit: Vec<String>) -> Result<Database, String> {
        let mut obj: Map<String, Value> = match serde_json::from_str::<Value>(meta) {
            Ok(Value::Object(m)) => m,
            _ => return Err("The stored settings are damaged".into()),
        };
        let mut lists: HashMap<&'static str, Vec<Value>> = HashMap::new();
        for (kind, data) in rows {
            let k = EntityKind::parse(&kind).ok_or_else(|| format!("Unknown record type '{kind}'. Please update JERP."))?;
            let field: &'static str = with_type!(k, T => T::FIELD);
            let v: Value = serde_json::from_str(&data).map_err(|e| format!("A stored {kind} record is damaged: {e}"))?;
            lists.entry(field).or_default().push(v);
        }
        for (field, mut list) in lists {
            list.sort_by_key(|v| v.get("id").and_then(|x| x.as_u64()).unwrap_or(0));
            obj.insert(field.to_string(), Value::Array(list));
        }
        let audit: Result<Vec<Value>, String> =
            audit.iter().map(|a| serde_json::from_str(a).map_err(|e| format!("The audit log is damaged: {e}"))).collect();
        obj.insert("audit_log".into(), Value::Array(audit?));
        Database::from_value(Value::Object(obj))
    }
}

impl Snapshot {
    /// Fingerprints of rows as they are stored: `(kind, id, json)`, the
    /// settings row and the newest audit entry.
    pub fn from_stored(meta: &str, rows: &[(String, Id, String)], last_audit: Option<(Id, &str)>) -> Snapshot {
        Snapshot {
            rows: rows
                .iter()
                .filter_map(|(k, id, data)| EntityKind::parse(k).map(|k| ((k, *id), fingerprint(data))))
                .collect(),
            meta: fingerprint(meta),
            audit_last: last_audit.map(|(id, s)| (id, fingerprint(s))),
            stored: true,
        }
    }

    /// The changes needed to store `db`, and the snapshot after writing them.
    /// Keep the old snapshot if the write fails.
    pub fn diff(&self, db: &Database) -> Result<(Changes, Snapshot), String> {
        let mut ch = Changes::default();
        let mut next = Snapshot { stored: true, ..Snapshot::default() };
        for (kind, id, data) in db.record_rows()? {
            let f = fingerprint(&data);
            if self.rows.get(&(kind, id)) != Some(&f) {
                ch.upserts.push(Row { kind: kind.to_string(), id, data });
            }
            next.rows.insert((kind, id), f);
        }
        for (kind, id) in self.rows.keys() {
            if !next.rows.contains_key(&(*kind, *id)) {
                ch.deletes.push((kind.to_string(), *id));
            }
        }
        let meta = db.meta_json()?;
        next.meta = fingerprint(&meta);
        if next.meta != self.meta {
            ch.meta = Some(meta);
        }
        // Audit log: append after the last stored entry, or rewrite it if it was replaced.
        let entries: Vec<(Id, String)> = db
            .audit_log
            .iter()
            .map(|a| serde_json::to_string(a).map(|s| (a.id, s)).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        let start = match self.audit_last {
            None if self.stored => 0, // the stored log is empty: just append
            None => {
                ch.audit_reset = true;
                0
            }
            Some((last, f)) => match entries.iter().position(|(id, s)| *id == last && fingerprint(s) == f) {
                Some(p) => p + 1,
                None => {
                    ch.audit_reset = true;
                    0
                }
            },
        };
        ch.audit = entries[start..].to_vec();
        next.audit_last = entries.last().map(|(id, s)| (*id, fingerprint(s))).or(if ch.audit_reset { None } else { self.audit_last });
        Ok((ch, next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Command, Envelope};

    fn env(cmd: Command) -> Envelope {
        Envelope { user: "admin".into(), now: "2026-12-13T10:00:00".into(), cmd }
    }

    /// Apply changes to an in-memory "store", like the SQLite layer does.
    #[derive(Default)]
    struct Mem {
        meta: String,
        rows: HashMap<(String, Id), String>,
        audit: std::collections::BTreeMap<Id, String>,
    }

    impl Mem {
        fn write(&mut self, ch: Changes) {
            for r in ch.upserts {
                self.rows.insert((r.kind, r.id), r.data);
            }
            for d in ch.deletes {
                self.rows.remove(&d);
            }
            if ch.audit_reset {
                self.audit.clear();
            }
            for (id, a) in ch.audit {
                self.audit.insert(id, a);
            }
            if let Some(m) = ch.meta {
                self.meta = m;
            }
        }
        fn load(&self) -> Database {
            let rows = self.rows.iter().map(|((k, _), d)| (k.clone(), d.clone())).collect();
            Database::from_rows(&self.meta, rows, self.audit.values().cloned().collect()).unwrap()
        }
    }

    #[test]
    fn only_changed_records_are_written_and_reload_matches() {
        let mut db = Database::demo("2026-12-13");
        db.audit_log.push(AuditEntry { id: 1, ..Default::default() });
        let mut store = Mem::default();
        let (ch, mut snap) = Snapshot::default().diff(&db).unwrap();
        assert!(ch.audit_reset && ch.meta.is_some());
        store.write(ch);

        // Nothing changed: nothing to write.
        let (ch, _) = snap.diff(&db).unwrap();
        assert!(ch.is_empty());

        // One command: a handful of rows and one audit entry.
        let lead = db.leads.first().unwrap().id;
        db.execute(env(Command::Delete { kind: EntityKind::Lead, id: lead })).ok();
        let cid = db.customers.first().unwrap().id;
        let mut c = db.get_value(EntityKind::Customer, cid).unwrap();
        c["notes"] = Value::String("Prefers e-mail".into());
        db.execute(env(Command::Save { kind: EntityKind::Customer, record: c })).unwrap();
        let (ch, next) = snap.diff(&db).unwrap();
        assert!(!ch.audit_reset);
        assert!(ch.upserts.len() < 5, "only the changed records");
        assert!(ch.audit.len() <= 2);
        store.write(ch);
        snap = next;

        let back = store.load();
        assert_eq!(back.record_rows().unwrap(), db.record_rows().unwrap());
        assert_eq!(back.audit_log.len(), db.audit_log.len());
        assert_eq!(back.settings.company_name, db.settings.company_name);
        let (ch, _) = snap.diff(&back).unwrap();
        assert!(ch.is_empty(), "a reloaded store matches what was saved");
    }

    #[test]
    fn replaced_audit_log_is_rewritten() {
        let mut db = Database::demo("2026-12-13");
        db.audit_log.push(AuditEntry { id: 1, ..Default::default() });
        let (_, snap) = Snapshot::default().diff(&db).unwrap();
        let mut other = Database::demo("2026-12-13");
        other.audit_log.clear();
        let (ch, _) = snap.diff(&other).unwrap();
        assert!(ch.audit_reset && ch.audit.is_empty());
    }

    #[test]
    fn empty_stored_audit_log_is_appended_to() {
        let mut db = Database::demo("2026-12-13");
        let (_, snap) = Snapshot::default().diff(&db).unwrap();
        db.audit_log.push(AuditEntry { id: 1, ..Default::default() });
        let (ch, _) = snap.diff(&db).unwrap();
        assert!(!ch.audit_reset && ch.audit.len() == 1);
    }
}
