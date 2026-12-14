//! Backups from older releases open in this one without losing anything.
//!
//! `fixtures/backup-<version>.json` is the demo company exported by that
//! release. When the data format changes, keep the old fixtures and add one
//! from the new release.

use jerp_core::{Command, Database, Envelope, SCHEMA_VERSION};
use serde_json::Value;

const RELEASES: [(&str, &str); 1] = [("1.0.0", include_str!("fixtures/backup-1.0.0.json"))];

fn run(cmd: Command) -> Envelope {
    Envelope { user: "admin".into(), now: "2026-07-15T10:00:00".into(), cmd }
}

/// Every value of `old` is still in `new` (new fields may have been added).
fn kept(path: &str, old: &Value, new: &Value, lost: &mut Vec<String>) {
    match (old, new) {
        (Value::Object(o), Value::Object(n)) => {
            for (k, v) in o {
                match n.get(k) {
                    Some(nv) => kept(&format!("{path}.{k}"), v, nv, lost),
                    None => lost.push(format!("{path}.{k}")),
                }
            }
        }
        (Value::Array(o), Value::Array(n)) if o.len() == n.len() => {
            for (i, (a, b)) in o.iter().zip(n).enumerate() {
                kept(&format!("{path}[{i}]"), a, b, lost);
            }
        }
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => {}
        _ if old == new => {}
        _ => lost.push(format!("{path}: {old} became {new}")),
    }
}

#[test]
fn older_backups_keep_every_value() {
    for (release, text) in RELEASES {
        let db = Database::from_json(text).unwrap_or_else(|e| panic!("{release}: {e}"));
        assert_eq!(db.schema_version, SCHEMA_VERSION);
        let old: Value = serde_json::from_str(text).unwrap();
        let mut new = serde_json::to_value(&db).unwrap();
        // The version number itself is meant to change.
        new["schema_version"] = old["schema_version"].clone();
        let mut lost = Vec::new();
        kept("", &old, &new, &mut lost);
        assert!(lost.is_empty(), "{release}: {} values lost or changed, e.g. {:?}", lost.len(), &lost[..lost.len().min(10)]);
    }
}

#[test]
fn older_backups_can_be_imported_and_used() {
    for (release, text) in RELEASES {
        let backup: Value = serde_json::from_str(text).unwrap();
        let mut db = Database::fresh("2026-07-15");
        // The command as a server or script would send it: raw JSON of the old backup.
        let cmd: Command = serde_json::from_value(serde_json::json!({ "type": "Import", "data": backup })).unwrap();
        db.execute(run(cmd)).unwrap_or_else(|e| panic!("{release}: import: {e}"));
        assert_eq!(db.schema_version, SCHEMA_VERSION);
        assert_eq!(db.invoices.len(), backup["invoices"].as_array().unwrap().len());

        // The demo users can still sign in with their passwords.
        assert!(db.authenticate("admin", "admin").is_some(), "{release}: admin cannot sign in");

        // The books still balance, and new work can be done on the old data.
        let tb = db.trial_balance(None, None);
        let (debit, credit) = tb.iter().fold((0.0, 0.0), |(d, c), r| (d + r.debit, c + r.credit));
        assert!((debit - credit).abs() < 0.005, "{release}: trial balance {debit} vs {credit}");
        db.execute(run(Command::CloseBooks { until: "2026-03-31".into() }))
            .unwrap_or_else(|e| panic!("{release}: closing the books: {e}"));
        assert_eq!(db.settings.books_closed_until, "2026-03-31");
    }
}

#[test]
fn a_version_1_backup_sent_as_a_command_is_upgraded() {
    // Version 1 leads mixed leads and deals; they are converted on import.
    let mut backup: Value = serde_json::from_str(RELEASES[0].1).unwrap();
    backup["schema_version"] = 1.into();
    // Every lead in the old shape, keeping the ids other records refer to.
    let ids: Vec<Value> = backup["leads"].as_array().unwrap().iter().map(|l| l["id"].clone()).collect();
    backup["leads"] = ids
        .into_iter()
        .map(|id| serde_json::json!({"id": id, "title": "Retrofit", "company": "Helios", "contact": "Anna Berg",
            "value": 5000.0, "probability": 40.0, "stage": "Contacted", "owner": "Lukas", "source": "Trade fair"}))
        .collect();
    let cmd: Command = serde_json::from_value(serde_json::json!({ "type": "Import", "data": backup })).unwrap();
    let mut db = Database::fresh("2026-07-15");
    db.execute(run(cmd)).unwrap();
    assert_eq!((db.leads[0].first_name.as_str(), db.leads[0].last_name.as_str()), ("Anna", "Berg"));
    assert_eq!(db.leads[0].estimated_value, 5000.0);
}
