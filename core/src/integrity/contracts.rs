//! Contracts: valid terms and invoices for non-overlapping periods.

use std::collections::HashMap;

use super::{AreaReport, Finding, Severity};
use crate::db::Database;
use crate::model::*;
use crate::util::parse_date;

pub(super) const AREA: &str = "Contracts";

/// Every `YYYY-MM-DD` date in a text, in order.
fn dates_in(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 10 <= b.len() {
        let w = &b[i..i + 10];
        let shaped = w.iter().enumerate().all(|(k, c)| if k == 4 || k == 7 { *c == b'-' } else { c.is_ascii_digit() });
        let alone = (i == 0 || !b[i - 1].is_ascii_digit()) && (i + 10 == b.len() || !b[i + 10].is_ascii_digit());
        if shaped && alone {
            if let Some(s) = text.get(i..i + 10).filter(|s| parse_date(s).is_some()) {
                out.push(s);
                i += 10;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The billing period an invoice covers: the last two dates of the line the
/// billing run writes (`<name> · <from> – <to>`).
pub(crate) fn billed_period(inv: &Invoice) -> Option<(String, String)> {
    let l = inv.lines.first()?;
    let d = dates_in(&l.description);
    if d.len() < 2 {
        return None;
    }
    let (from, to) = (d[d.len() - 2], d[d.len() - 1]);
    (from <= to).then(|| (from.to_string(), to.to_string()))
}

pub(super) fn check(db: &Database) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let mut by_contract: HashMap<Id, Vec<(&Invoice, String, String)>> = HashMap::new();
    for inv in db.invoices.iter().filter(|i| i.status != InvoiceStatus::Cancelled) {
        if let (Some(c), Some((from, to))) = (inv.contract_id, billed_period(inv)) {
            by_contract.entry(c).or_default().push((inv, from, to));
        }
    }
    for c in &db.contracts {
        r.checked += 1;
        let t = c.number.clone();
        if !c.start_date.is_empty() && !c.end_date.is_empty() && c.end_date < c.start_date {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("Contract {t} ends ({}) before it starts ({}).", c.end_date, c.start_date))
                    .on(c)
                    .values(format!("on or after {}", c.start_date), c.end_date.clone())
                    .fix("Correct the contract's end date (renew it or end it with Cancel)."),
            );
        }
        if c.status == ContractStatus::Active && c.start_date.is_empty() {
            r.add(Finding::new(Severity::Warning, AREA, format!("Active contract {t} has no start date.")).on(c).fix("Enter the start date so billing knows where to begin."));
        }
        if !c.billed_until.is_empty() && !c.end_date.is_empty() && c.billed_until > c.end_date {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("Contract {t} is billed until {}, after it ends on {}.", c.billed_until, c.end_date))
                    .on(c)
                    .values(format!("until {} at the latest", c.end_date), c.billed_until.clone())
                    .fix("Issue a credit note for the period after the end date, or renew the contract if the customer agreed."),
            );
        }
        let mut list = by_contract.remove(&c.id).unwrap_or_default();
        list.sort_by(|a, b| (a.1.as_str(), a.0.id).cmp(&(b.1.as_str(), b.0.id)));
        let mut last: Option<&(&Invoice, String, String)> = None;
        for item in &list {
            if let Some(prev) = last {
                if item.1 <= prev.2 {
                    r.add(
                        Finding::new(
                            Severity::Critical,
                            AREA,
                            format!(
                                "Invoices {} ({} – {}) and {} ({} – {}) of contract {t} bill overlapping periods: the customer is charged twice.",
                                prev.0.number, prev.1, prev.2, item.0.number, item.1, item.2
                            ),
                        )
                        .on(item.0)
                        .values(format!("starting after {}", prev.2), format!("starting {}", item.1))
                        .fix(format!("Cancel invoice {} (or issue a credit note for it if it has payments).", item.0.number)),
                    );
                }
            }
            if last.is_none_or(|p| item.2 > p.2) {
                last = Some(item);
            }
        }
        if let Some(l) = last {
            if !c.billed_until.is_empty() && c.billed_until > l.2 {
                r.add(
                    Finding::new(
                        Severity::Warning,
                        AREA,
                        format!("Contract {t} counts as billed until {}, but its last valid invoice ({}) only covers up to {}: the period in between is never billed.", c.billed_until, l.0.number, l.2),
                    )
                    .on(c)
                    .values(l.2.clone(), c.billed_until.clone())
                    .fix("Create and post an invoice for the missing period by hand."),
                );
            }
        }
    }
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_dates_in_text() {
        assert_eq!(super::dates_in("Plan 2024-01-01 · 2026-03-01 – 2026-03-31"), vec!["2024-01-01", "2026-03-01", "2026-03-31"]);
        assert!(super::dates_in("no 12026-01-01 dates 2026-02-30").is_empty());
    }
}
