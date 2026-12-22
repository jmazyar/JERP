//! Sending only what changed.
//!
//! A screen that already shows the data of revision `r` does not need the
//! whole company again: the company server sends a [`Delta`] with the records
//! changed or deleted since `r`, filtered for the user's role exactly like a
//! full download ([`Database::view_for`]), and the screen merges it.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::auth::hides;
use crate::db::{Database, Outcome, AUDIT_KEPT};
use crate::model::*;
use crate::records::{with_type, Record};
use crate::store::kinds;

/// The changes since a revision, or (when `full`) the whole data instead.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Delta {
    /// `db` is everything: replace instead of merging.
    pub full: bool,
    /// Changed and new records only (plus the settings and new audit entries).
    pub db: Database,
    /// Records that no longer exist (or are no longer visible).
    pub deleted: Vec<(EntityKind, Id)>,
}

/// The reply to a command that asked for changes only.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncResult {
    pub outcome: Outcome,
    pub delta: Delta,
}

impl Delta {
    pub fn full(db: Database) -> Delta {
        Delta { full: true, db, deleted: Vec::new() }
    }
}

/// Up to this many changed records are looked up one by one; for more, going
/// through the table once is quicker.
const FEW: usize = 50;

impl Database {
    /// The records named in `keys` as they are now, for `user`: those that
    /// still exist go into a small database (with the settings and the audit
    /// entries after `audit_after`), the others are listed as deleted.
    pub fn delta(&self, keys: &[(EntityKind, Id)], audit_after: Id, user: &User) -> Delta {
        // A portal account (customer or supplier) gets its few documents
        // whole: the list of what changed would name others' records.
        if user.role.is_portal() {
            return Delta::full(self.view_for(Some(user)));
        }
        let mut wanted: HashMap<EntityKind, HashSet<Id>> = HashMap::new();
        for (k, id) in keys {
            wanted.entry(*k).or_default().insert(*id);
        }
        let mut part = Database {
            schema_version: self.schema_version,
            settings: self.settings.clone(),
            next_ids: self.next_ids.clone(),
            // The rules' log and notices: filtered for the user below.
            workflow_state: self.workflow_state.clone(),
            // Only administrators see the audit log.
            audit_log: if user.role == Role::Admin {
                self.audit_log.iter().filter(|a| a.id > audit_after).cloned().collect()
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let mut deleted = Vec::new();
        let mut sent = Vec::new();
        // Interviewers outside recruiting see their own interviews (see
        // `view_of`), the others of these kinds leave in the filter below.
        let interviewer = |k: EntityKind| user.employee_id.is_some() && matches!(k, EntityKind::Interview | EntityKind::Candidate);
        for (kind, ids) in wanted.into_iter().filter(|(k, _)| !hides(user.role, *k) || interviewer(*k)) {
            with_type!(kind, T => {
                let mut found = HashSet::new();
                let mut take = |r: &T| {
                    found.insert(r.id());
                    T::coll_mut(&mut part).push(r.clone());
                };
                if ids.len() <= FEW {
                    ids.iter().filter_map(|id| self.get::<T>(*id)).for_each(&mut take);
                } else {
                    T::coll(self).iter().filter(|r| ids.contains(&r.id())).for_each(&mut take);
                }
                deleted.extend(ids.difference(&found).map(|id| (kind, *id)));
                sent.extend(found.into_iter().map(|id| (kind, id)));
            });
        }
        // The same role filter as a full download. A record it takes out may
        // still be on the screen from before it changed.
        let db = self.view_of(part, user);
        deleted.extend(sent.into_iter().filter(|(kind, id)| with_type!(*kind, T => db.get::<T>(*id).is_none())));
        Delta { full: false, db, deleted }
    }

    /// Bring the data on screen up to date with `d`.
    pub fn merge(&mut self, d: Delta) {
        if d.full {
            *self = d.db;
            return;
        }
        let Delta { db: part, deleted, .. } = d;
        let mut gone: HashMap<EntityKind, HashSet<Id>> = HashMap::new();
        for (k, id) in deleted {
            gone.entry(k).or_default().insert(id);
        }
        for kind in kinds() {
            with_type!(kind, T => {
                let changed = T::coll(&part);
                let removed = gone.get(&kind);
                if !changed.is_empty() || removed.is_some() {
                    let fresh: HashMap<Id, &T> = changed.iter().map(|r| (r.id(), r)).collect();
                    let list = T::coll_mut(self);
                    let mut seen = HashSet::new();
                    list.retain(|r| !removed.is_some_and(|g| g.contains(&r.id())));
                    for r in list.iter_mut() {
                        if let Some(n) = fresh.get(&r.id()) {
                            *r = (*n).clone();
                            seen.insert(r.id());
                        }
                    }
                    list.extend(changed.iter().filter(|r| !seen.contains(&r.id())).cloned());
                    if !list.windows(2).all(|w| w[0].id() <= w[1].id()) {
                        list.sort_by_key(|r| r.id());
                    }
                }
            });
        }
        let last = self.audit_log.last().map(|a| a.id).unwrap_or(0);
        self.audit_log.extend(part.audit_log.into_iter().filter(|a| a.id > last));
        let len = self.audit_log.len();
        if len > AUDIT_KEPT {
            self.audit_log.drain(..len - AUDIT_KEPT);
        }
        self.settings = part.settings;
        self.next_ids = part.next_ids;
        self.workflow_state = part.workflow_state;
        self.schema_version = part.schema_version;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Command, Envelope};
    use serde_json::json;

    fn run(db: &mut Database, cmd: Command) {
        db.execute(Envelope { user: "admin".into(), now: "2026-12-13T10:00:00".into(), cmd }).unwrap();
    }

    /// Keys of the records that differ between two versions of the data.
    fn changed_keys(a: &Database, b: &Database) -> Vec<(EntityKind, Id)> {
        let rows = |d: &Database| -> HashMap<(EntityKind, Id), String> {
            d.record_rows().unwrap().into_iter().map(|(k, id, s)| ((k, id), s)).collect()
        };
        let (ra, rb) = (rows(a), rows(b));
        ra.keys().chain(rb.keys()).filter(|k| ra.get(k) != rb.get(k)).copied().collect::<HashSet<_>>().into_iter().collect()
    }

    #[test]
    fn merging_the_changes_gives_the_same_view_as_a_full_download() {
        let mut server = Database::demo("2026-12-13");
        for name in ["admin", "paul", "amira"] {
            let user = server.users.iter().find(|u| u.username == name).unwrap().clone();
            let mut screen = server.view_for(Some(&user));
            let before = server.clone();
            let audit_after = screen.audit_log.last().map(|a| a.id).unwrap_or(0);

            let c = server.customers[0].clone();
            run(&mut server, Command::Save { kind: EntityKind::Customer, record: json!(dict_with(&c, "notes", "changed")) });
            run(&mut server, Command::Save { kind: EntityKind::Customer, record: json!({"name": "New Customer"}) });
            let gone = server.comments[0].id;
            run(&mut server, Command::Delete { kind: EntityKind::Comment, id: gone });

            let d = server.delta(&changed_keys(&before, &server), audit_after, &user);
            assert!(d.deleted.contains(&(EntityKind::Comment, gone)));
            screen.merge(d);
            let full = server.view_for(Some(&user));
            assert_eq!(serde_json::to_value(&screen).unwrap(), serde_json::to_value(&full).unwrap(), "{name}");
        }
    }

    fn dict_with<T: Serialize>(r: &T, key: &str, value: &str) -> serde_json::Value {
        let mut v = serde_json::to_value(r).unwrap();
        v[key] = json!(value);
        v
    }

    /// An invoice that leaves its project leaves the screen of a role that
    /// sees only what projects were billed.
    #[test]
    fn records_that_become_hidden_leave_the_screen() {
        let mut server = Database::demo("2026-12-13");
        let paul = server.users.iter().find(|u| u.username == "paul").unwrap().clone();
        let (id, project) = (server.invoices[0].id, server.projects[0].id);
        server.invoices.at_mut(0).project_id = Some(project);
        let mut screen = server.view_for(Some(&paul));
        assert!(screen.get::<Invoice>(id).is_some());
        server.invoices.at_mut(0).project_id = None;
        screen.merge(server.delta(&[(EntityKind::Invoice, id)], 0, &paul));
        assert!(screen.get::<Invoice>(id).is_none());
    }

    #[test]
    fn hidden_records_stay_hidden_in_changes() {
        let mut server = Database::demo("2026-12-13");
        let paul = server.users.iter().find(|u| u.username == "paul").unwrap().clone();
        let emp = server.employees[0].clone();
        run(&mut server, Command::Save { kind: EntityKind::Employee, record: dict_with(&emp, "notes", "y") });
        // As if a payslip and the employee had changed.
        let keys = [(EntityKind::Payslip, server.payslips[0].id), (EntityKind::Employee, emp.id)];
        let d = server.delta(&keys, 0, &paul);
        assert_eq!(d.db.employees.len(), 1);
        assert!(d.db.payslips.is_empty(), "an employee gets no payslips");
        assert!(d.db.employees.iter().all(|e| e.salary == 0.0 && e.iban.is_empty()), "nor salaries");
        assert!(d.db.users.iter().all(|u| u.password_hash.is_empty()));
        assert!(d.db.audit_log.is_empty(), "only administrators see the audit log");
    }
}
