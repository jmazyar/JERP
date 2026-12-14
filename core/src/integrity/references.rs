//! Document references: every `*_id` points to an existing record.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{value_label, AreaReport, Finding, Severity, Snapshot};
use crate::db::Database;
use crate::model::*;
use crate::records::{with_type, Record};

pub(super) const AREA: &str = "Document references";

/// The kind of record a reference field points to.
pub(super) fn target(field: &str) -> Option<EntityKind> {
    use EntityKind as K;
    Some(match field {
        "owner_id" | "recruiter_id" | "user_id" | "requested_by" => K::User,
        "manager_id" | "hiring_manager_id" | "interviewer_id" | "assignee_id" | "assigned_to" | "referred_by" | "inspector_id"
        | "reviewer_id" => K::Employee,
        "journal_id" | "reversed_by" => K::JournalEntry,
        "quote_id" => K::SalesOrder,
        "expense_account_id" => K::Account,
        _ => return crate::validation::reference_kind(field.strip_suffix("_id")?),
    })
}

/// Fields that look like references but are not (or are checked elsewhere).
fn skipped(kind: EntityKind, field: &str) -> bool {
    matches!(field, "id" | "record_id" | "entity_id" | "tax_id")
        // Invoices, bills, payments and payslips: their journal link is checked
        // with the receivables, payables and payroll figures.
        || (field == "journal_id" && matches!(kind, EntityKind::Invoice | EntityKind::Bill | EntityKind::Payment | EntityKind::Payslip))
        // Journal lines: checked with the ledger.
        || (kind == EntityKind::JournalEntry && field == "account_id")
}

/// A record whose missing reference corrupts the books.
fn posted(kind: EntityKind, v: &Value) -> bool {
    let status = v.get("status").and_then(|s| s.as_str()).unwrap_or("");
    use EntityKind as K;
    match kind {
        K::Invoice | K::Bill => !matches!(status, "Draft" | "Cancelled"),
        K::JournalEntry => status == "Posted",
        K::Payment | K::Payslip | K::StockMove => true,
        K::ReturnOrder => matches!(status, "Received" | "Credited"),
        K::ExpenseClaim => status == "Approved",
        K::BankTransaction => status != "Unmatched",
        _ => false,
    }
}

pub(super) fn check(db: &Database, snap: &Snapshot) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let ids: HashMap<EntityKind, HashSet<Id>> = snap
        .kinds
        .iter()
        .map(|(k, _)| (*k, with_type!(*k, T => T::coll(db).iter().map(|x| x.id()).collect::<HashSet<Id>>())))
        .collect();
    let exists = |k: EntityKind, id: Id| ids.get(&k).is_some_and(|s| s.contains(&id));

    for (kind, values) in &snap.kinds {
        for v in values {
            r.checked += 1;
            let mut broken: Vec<(String, EntityKind, Id)> = Vec::new();
            walk(*kind, v, &mut |field, target, id| {
                if !exists(target, id) {
                    broken.push((field.to_string(), target, id));
                }
            });
            if *kind == EntityKind::Comment {
                let rk = v.get("record_kind").and_then(|x| x.as_str()).and_then(EntityKind::parse);
                let rid = v.get("record_id").and_then(|x| x.as_u64());
                if let (Some(k), Some(id)) = (rk, rid) {
                    if !exists(k, id) {
                        broken.push(("record_id".into(), k, id));
                    }
                }
            }
            if broken.is_empty() {
                continue;
            }
            let id = v.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
            let label = value_label(*kind, v);
            let critical = posted(*kind, v);
            for (field, target, tid) in broken {
                let what = crate::schema::humanize(target.as_str()).to_lowercase();
                let fix = if critical {
                    format!("Restore the missing {what} from a backup, or reverse this document and enter it again with an existing {what}.")
                } else {
                    format!("Choose an existing {what} on this record, or clear the field.")
                };
                r.add(
                    Finding::new(
                        if critical { Severity::Critical } else { Severity::Warning },
                        AREA,
                        format!("{label} refers to {what} #{tid} ({field}), which does not exist."),
                    )
                    .about(*kind, id, label.clone())
                    .values(format!("an existing {what}"), format!("#{tid}"))
                    .fix(fix),
                );
            }
        }
    }
    r
}

/// Call `f(field, kind, id)` for every reference in a record, lines included.
pub(super) fn walk(kind: EntityKind, v: &Value, f: &mut dyn FnMut(&str, EntityKind, Id)) {
    match v {
        Value::Object(map) => {
            for (k, x) in map {
                match x {
                    Value::Number(n) => {
                        if skipped(kind, k) {
                            continue;
                        }
                        if let (Some(t), Some(id)) = (target(k), n.as_u64()) {
                            f(k, t, id);
                        }
                    }
                    Value::Array(_) | Value::Object(_) => walk(kind, x, f),
                    _ => {}
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|x| walk(kind, x, f)),
        _ => {}
    }
}

/// Numeric `*_id` fields that no rule maps to a record kind (for tests).
#[cfg(test)]
pub(super) fn unmapped(snap: &Snapshot) -> std::collections::BTreeSet<String> {
    fn go(kind: EntityKind, v: &Value, out: &mut std::collections::BTreeSet<String>) {
        match v {
            Value::Object(map) => {
                for (k, x) in map {
                    match x {
                        Value::Number(_) if k.ends_with("_id") && !skipped(kind, k) && target(k).is_none() => {
                            out.insert(format!("{kind}.{k}"));
                        }
                        Value::Array(_) | Value::Object(_) => go(kind, x, out),
                        _ => {}
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|x| go(kind, x, out)),
            _ => {}
        }
    }
    let mut out = std::collections::BTreeSet::new();
    for (k, values) in &snap.kinds {
        for v in values {
            go(*k, v, &mut out);
        }
    }
    out
}
