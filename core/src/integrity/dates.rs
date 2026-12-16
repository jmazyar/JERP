//! Dates: every date field holds a real calendar date.

use serde_json::Value;

use super::{value_label, AreaReport, Finding, Severity, Snapshot};
use crate::db::Database;
use crate::model::EntityKind;
use crate::util::parse_date;
use crate::validation::is_date_field;

pub(super) const AREA: &str = "Dates";

/// `YYYY-MM-DD` digits and dashes, whatever the numbers.
fn date_shaped(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10 && b[..10].iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

/// Call `f(field, value)` for every bad date in a record, lines included.
fn bad_dates(v: &Value, path: &str, f: &mut dyn FnMut(String, &str, bool)) {
    match v {
        Value::Object(map) => {
            for (k, x) in map {
                let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                match x {
                    Value::String(s) if is_date_field(k) => {
                        let s = s.trim();
                        if !s.is_empty() && parse_date(s).is_none() {
                            f(p, s, date_shaped(s));
                        }
                    }
                    Value::Array(_) | Value::Object(_) => bad_dates(x, &p, f),
                    _ => {}
                }
            }
        }
        Value::Array(items) => {
            for (i, x) in items.iter().enumerate() {
                bad_dates(x, &format!("{path}[{}]", i + 1), f);
            }
        }
        _ => {}
    }
}

pub(super) fn check(db: &Database, snap: &Snapshot) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let report = |r: &mut AreaReport, record: Option<(EntityKind, u64)>, label: &str, field: String, value: &str, shaped: bool| {
        let (severity, msg) = if shaped {
            (Severity::Critical, format!("{label}: {field} is {value}, which is not a real calendar date."))
        } else {
            (Severity::Warning, format!("{label}: {field} is '{value}', which is not a date in the form YYYY-MM-DD."))
        };
        let mut f = Finding::new(severity, AREA, msg).labelled(label).values("a valid date (YYYY-MM-DD)", value).fix(
            "Enter the correct date on the record. For posted documents, cancel or reverse the document and enter it again with the right date.",
        );
        if let Some((k, id)) = record {
            f = f.about(k, id, label);
        }
        r.add(f);
    };
    for (kind, values) in &snap.kinds {
        for v in values {
            r.checked += 1;
            let id = v.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
            let mut found: Vec<(String, String, bool)> = Vec::new();
            bad_dates(v, "", &mut |p, s, shaped| found.push((p, s.to_string(), shaped)));
            if found.is_empty() {
                continue;
            }
            let label = value_label(*kind, v);
            for (p, s, shaped) in found {
                report(&mut r, Some((*kind, id)), &label, p, &s, shaped);
            }
        }
    }
    r.checked += 1;
    if let Ok(settings) = serde_json::to_value(&db.settings) {
        let mut found: Vec<(String, String, bool)> = Vec::new();
        bad_dates(&settings, "", &mut |p, s, shaped| found.push((p, s.to_string(), shaped)));
        for (p, s, shaped) in found {
            report(&mut r, None, "Company settings", p, &s, shaped);
        }
    }
    r
}
