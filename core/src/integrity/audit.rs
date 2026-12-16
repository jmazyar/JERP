//! Audit continuity: entries in order, none from the future.

use super::{AreaReport, Finding, Severity};
use crate::db::Database;
use crate::util::parse_date;

pub(super) const AREA: &str = "Audit continuity";

pub(super) fn check(db: &Database, now: &str) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let mut last: Option<u64> = None;
    for a in &db.audit_log {
        r.checked += 1;
        let label = format!("Audit entry #{}", a.id);
        if let Some(prev) = last {
            if a.id <= prev {
                r.add(
                    Finding::new(Severity::Critical, AREA, format!("Audit entry #{} follows entry #{prev}: the audit trail is out of order or entries were replaced.", a.id))
                        .labelled(label.clone())
                        .values(format!("greater than #{prev}"), format!("#{}", a.id))
                        .fix("Keep the current data file and a backup for review; restore the audit trail from a backup if entries were lost."),
                );
            }
        }
        last = Some(last.map_or(a.id, |p| p.max(a.id)));
        if parse_date(&a.at).is_none() {
            r.add(
                Finding::new(Severity::Warning, AREA, format!("Audit entry #{} has no valid time stamp ('{}').", a.id, a.at))
                    .labelled(label)
                    .fix("Check the clock of the device that wrote it; the entry itself must not be edited."),
            );
        } else if !now.is_empty() && a.at.as_str() > now {
            r.add(
                Finding::new(Severity::Warning, AREA, format!("Audit entry #{} ({} by {}) is dated {}, in the future.", a.id, a.action, a.user, a.at))
                    .labelled(label)
                    .values(format!("at or before {now}"), a.at.clone())
                    .fix("Check the date and time settings of the computer or server that recorded it."),
            );
        }
    }
    r
}
