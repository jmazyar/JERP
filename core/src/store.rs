//! Saving the data as individual records.
//!
//! Instead of rewriting one big file after every change, a store keeps one
//! row per record (plus the settings and the audit log). After each command
//! [`Snapshot::diff`] works out exactly which records were added, changed or
//! deleted, so only those rows are written — in one transaction.
//!
//! This module only prepares the rows; the desktop app writes them to
//! SQLite (see `src-tauri`). Loading goes through the same checks as a JSON
//! data file ([`Database::from_value`]).

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::automation::AuditScrub;
use crate::db::Database;
use crate::model::*;
use crate::records::{with_type, Record};
use crate::table::Before;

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
    /// New audit entries `(id, json)`, and stored ones that anonymization
    /// changed (written over the stored entry with the same id).
    pub audit: Vec<(Id, String)>,
    /// The audit log was replaced (backup import, reset): clear it first.
    pub audit_reset: bool,
    /// Personal data to take out of the stored audit entries that are no
    /// longer kept in memory: the store finds them with
    /// [`AuditScrub::needles`], applies [`AuditScrub::apply`] and writes back
    /// those that changed.
    pub audit_scrubs: Vec<AuditScrub>,
    /// Settings and counters, when they changed.
    pub meta: Option<String>,
}

impl Changes {
    /// What to look for in the stored audit entries for
    /// [`Changes::audit_scrubs`]: an entry (as JSON) that contains none of
    /// these stays as it is.
    pub fn scrub_needles(&self) -> Vec<String> {
        let mut out: Vec<String> = self.audit_scrubs.iter().flat_map(AuditScrub::needles).collect();
        out.sort();
        out.dedup();
        out
    }

    /// A stored audit entry (JSON) with [`Changes::audit_scrubs`] applied,
    /// when they change it.
    pub fn scrub_stored(&self, data: &str) -> Option<String> {
        let mut entry: AuditEntry = serde_json::from_str(data).ok()?;
        let mut changed = false;
        for s in &self.audit_scrubs {
            changed |= s.apply(&mut entry);
        }
        if changed { serde_json::to_string(&entry).ok() } else { None }
    }

    pub fn is_empty(&self) -> bool {
        self.upserts.is_empty() && self.deletes.is_empty() && self.audit.is_empty() && !self.audit_reset && self.meta.is_none() && self.audit_scrubs.is_empty()
    }
}

/// Everything except the records and the audit log.
#[derive(Serialize, Deserialize, Default)]
struct Meta {
    schema_version: u32,
    settings: Settings,
    next_ids: std::collections::BTreeMap<String, Id>,
}

/// How a [`Snapshot`] changes once the [`Changes`] that came with it are
/// written: see [`Snapshot::commit`].
pub struct Update(Next);

enum Next {
    /// A new snapshot.
    All(Snapshot),
    /// Rows written (`Some`) or deleted (`None`), and the rest.
    Rows { rows: Vec<((EntityKind, Id), Option<u64>)>, meta: u64, audit_last: Option<(Id, u64)> },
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

pub(crate) fn kinds() -> impl Iterator<Item = EntityKind> {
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

    /// How many records there are, of all kinds.
    pub fn record_count(&self) -> usize {
        kinds().map(|kind| with_type!(kind, T => T::coll(self).len())).sum()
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

    /// Like [`Snapshot::diff`], given `before`, the data as it was last
    /// stored (from [`crate::db::Undo::before`]): only the records the command
    /// changed are compared and serialized, so the cost follows the change,
    /// not the size of the company.
    pub fn diff_since(&self, before: &Before, db: &Database) -> Result<(Changes, Update), String> {
        if !self.stored {
            return self.diff(db);
        }
        let before = before.view(db);
        let mut ch = Changes::default();
        let mut rows = Vec::new();
        for kind in kinds() {
            with_type!(kind, T => {
                let new = T::coll(db);
                let diff = before.diff::<T>();
                for (i, o) in diff.changed {
                    let r = &new[i];
                    if o != Some(r) {
                        let data = serde_json::to_string(r).map_err(|e| e.to_string())?;
                        let f = fingerprint(&data);
                        if self.rows.get(&(kind, r.id())) != Some(&f) {
                            ch.upserts.push(Row { kind: kind.to_string(), id: r.id(), data });
                        }
                        rows.push(((kind, r.id()), Some(f)));
                    }
                }
                for id in diff.removed {
                    if self.rows.contains_key(&(kind, id)) {
                        ch.deletes.push((kind.to_string(), id));
                        rows.push(((kind, id), None));
                    }
                }
            });
        }
        let meta = db.meta_json()?;
        let meta_f = fingerprint(&meta);
        if meta_f != self.meta {
            ch.meta = Some(meta);
        }
        let audit_last = self.audit_changes(db, &mut ch)?;
        Ok((ch, Update(Next::Rows { rows, meta: meta_f, audit_last })))
    }

    /// Bring the snapshot up to date once the changes of `update` are written.
    pub fn commit(&mut self, update: Update) {
        match update.0 {
            Next::All(s) => *self = s,
            Next::Rows { rows, meta, audit_last } => {
                for (key, f) in rows {
                    match f {
                        Some(f) => self.rows.insert(key, f),
                        None => self.rows.remove(&key),
                    };
                }
                self.meta = meta;
                self.audit_last = audit_last;
            }
        }
    }

    /// Audit log: append after the last stored entry, or rewrite it if it
    /// was replaced. Only the new entries are serialized.
    /// Returns the last audit entry stored afterwards.
    fn audit_changes(&self, db: &Database, ch: &mut Changes) -> Result<Option<(Id, u64)>, String> {
        let log = &db.audit_log;
        // Entries already stored that anonymization changed (the last stored
        // one may be among them, so its fingerprint no longer tells).
        let (scrubbed, scrubs) = db.audit_scrubs();
        let start = match self.audit_last {
            None if self.stored => Some(0), // the stored log is empty: just append
            None => None,
            Some((last, f)) => log
                .iter()
                .rposition(|a| a.id == last)
                .filter(|p| scrubbed.contains(&last) || serde_json::to_string(&log[*p]).map(|s| fingerprint(&s) == f).unwrap_or(false))
                .map(|p| p + 1),
        };
        ch.audit_reset = start.is_none();
        if let Some(start) = start.filter(|_| !scrubs.is_empty()) {
            for a in log[..start].iter().filter(|a| scrubbed.contains(&a.id)) {
                ch.audit.push((a.id, serde_json::to_string(a).map_err(|e| e.to_string())?));
            }
            ch.audit_scrubs = scrubs.to_vec();
        }
        let rewritten = ch.audit.len();
        for a in &log[start.unwrap_or(0)..] {
            ch.audit.push((a.id, serde_json::to_string(a).map_err(|e| e.to_string())?));
        }
        Ok(match ch.audit[rewritten..].last() {
            Some((id, s)) => Some((*id, fingerprint(s))),
            None if ch.audit_reset => None,
            // Only rewritten entries: the newest stored one may be among them.
            None => match (self.audit_last, log.last()) {
                (Some((last, _)), Some(a)) if a.id == last && rewritten > 0 => {
                    Some((a.id, fingerprint(&serde_json::to_string(a).map_err(|e| e.to_string())?)))
                }
                (kept, _) => kept,
            },
        })
    }

    /// The changes needed to store `db`, and how the snapshot changes once
    /// they are written (see [`Snapshot::commit`]; keep it as it is if the
    /// write fails).
    pub fn diff(&self, db: &Database) -> Result<(Changes, Update), String> {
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
        next.audit_last = self.audit_changes(db, &mut ch)?;
        Ok((ch, Update(Next::All(next))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Command, Envelope};

    fn env(cmd: Command) -> Envelope {
        Envelope { user: "admin".into(), now: "2026-12-13T10:00:00".into(), cmd }
    }

    #[test]
    fn diff_since_finds_the_same_changes_as_a_full_diff() {
        let mut db = Database::demo("2026-12-13");
        let (_, next) = Snapshot::default().diff(&db).unwrap();
        let mut snap = Snapshot::default();
        snap.commit(next);
        let c = db.customers[0].clone();
        let mut changed = serde_json::to_value(&c).unwrap();
        changed["notes"] = "changed".into();
        let cmds = vec![
            Command::Save { kind: EntityKind::Customer, record: changed },
            Command::Save { kind: EntityKind::Customer, record: serde_json::json!({"name": "New"}) },
            Command::Delete { kind: EntityKind::Comment, id: db.comments[0].id },
            Command::CloseBooks { until: "2026-06-30".into() },
            Command::ResetDemo { confirm: db.settings.company_name.clone() },
        ];
        for cmd in cmds {
            let label = cmd.label();
            let (_, undo) = db.execute_undoable(env(cmd)).unwrap();
            let (a, na) = snap.diff(&db).unwrap();
            let (b, nb) = snap.diff_since(undo.before(), &db).unwrap();
            let sorted = |c: &Changes| {
                let mut u: Vec<_> = c.upserts.iter().map(|r| (r.kind.clone(), r.id, r.data.clone())).collect();
                let mut d = c.deletes.clone();
                u.sort();
                d.sort();
                (u, d, c.audit.clone(), c.audit_reset, c.meta.clone())
            };
            assert!(!a.is_empty(), "{label}");
            assert_eq!(sorted(&a), sorted(&b), "{label}");
            let (mut sa, mut sb) = (snap.clone(), snap.clone());
            sa.commit(na);
            sb.commit(nb);
            assert_eq!(sa.rows, sb.rows, "{label}");
            assert_eq!(sa.audit_last, sb.audit_last, "{label}");
            assert_eq!(sa.meta, sb.meta, "{label}");
            snap = sb;
        }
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
        let (ch, next) = Snapshot::default().diff(&db).unwrap();
        let mut snap = Snapshot::default();
        snap.commit(next);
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
        snap.commit(next);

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
        let (_, next) = Snapshot::default().diff(&db).unwrap();
        let mut snap = Snapshot::default();
        snap.commit(next);
        let mut other = Database::demo("2026-12-13");
        other.audit_log.clear();
        let (ch, _) = snap.diff(&other).unwrap();
        assert!(ch.audit_reset && ch.audit.is_empty());
    }

    #[test]
    fn empty_stored_audit_log_is_appended_to() {
        let mut db = Database::demo("2026-12-13");
        let (_, next) = Snapshot::default().diff(&db).unwrap();
        let mut snap = Snapshot::default();
        snap.commit(next);
        db.audit_log.push(AuditEntry { id: 1, ..Default::default() });
        let (ch, _) = snap.diff(&db).unwrap();
        assert!(!ch.audit_reset && ch.audit.len() == 1);
    }
}
