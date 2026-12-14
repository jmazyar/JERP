//! Financial ledger: balanced entries, valid accounts, a balanced trial balance.

use std::collections::HashSet;

use super::{amount, dsum, AreaReport, Finding, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;

pub(super) const AREA: &str = "Financial ledger";

pub(super) fn check(db: &Database) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let accounts: HashSet<Id> = db.accounts.iter().map(|a| a.id).collect();
    let closed = db.settings.books_closed_until.as_str();
    for je in &db.journal_entries {
        r.checked += 1;
        if je.status == DocStatus::Draft {
            if !closed.is_empty() && !je.date.is_empty() && je.date.as_str() <= closed {
                r.add(
                    Finding::new(
                        Severity::Warning,
                        AREA,
                        format!("Draft entry {} is dated {} inside the closed period (closed up to {closed}), so it can never be posted.", je.number, je.date),
                    )
                    .on(je)
                    .fix("Change its date to an open period and post it, or cancel the draft."),
                );
            }
            continue;
        }
        if !je.counts() {
            continue;
        }
        let undo = if je.source == "Manual" {
            "Cancel the entry (this posts its reversal) and post a corrected, balanced journal entry."
        } else {
            "Post a correcting journal entry that brings the books back in balance, and report the problem: entries created by the system should always balance."
        };
        if je.lines.is_empty() {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("Posted entry {} has no lines.", je.number))
                    .on(je)
                    .fix("Cancel or reverse the empty entry; a posted entry needs at least two lines."),
            );
            continue;
        }
        let dr = money::num(dsum(je.lines.iter().map(|l| l.debit)));
        let cr = money::num(dsum(je.lines.iter().map(|l| l.credit)));
        if !money::same(dr, cr) {
            r.add(
                Finding::new(
                    Severity::Critical,
                    AREA,
                    format!(
                        "Journal entry {} is not balanced: its debits ({}) and credits ({}) differ by {}.",
                        je.number,
                        amount(dr),
                        amount(cr),
                        amount(dr - cr)
                    ),
                )
                .on(je)
                .amounts(dr, cr)
                .fix(undo),
            );
        }
        for (i, l) in je.lines.iter().enumerate() {
            match l.account_id {
                None => r.add(
                    Finding::new(Severity::Critical, AREA, format!("Line {} of posted entry {} has no account, so its amount is missing from every report.", i + 1, je.number))
                        .on(je)
                        .fix(undo),
                ),
                Some(a) if !accounts.contains(&a) => r.add(
                    Finding::new(
                        Severity::Critical,
                        AREA,
                        format!("Line {} of posted entry {} uses account #{a}, which is not in the chart of accounts.", i + 1, je.number),
                    )
                    .on(je)
                    .fix("Post a correcting journal entry that moves the amount to an existing account."),
                ),
                _ => {}
            }
            if l.debit < 0.0 || l.credit < 0.0 {
                r.add(
                    Finding::new(Severity::Warning, AREA, format!("Line {} of entry {} has a negative amount.", i + 1, je.number))
                        .on(je)
                        .fix("Reverse the entry and post it again with positive amounts on the opposite side."),
                );
            }
        }
    }

    // The trial balance over every account must balance too.
    r.checked += 1;
    let tb = db.trial_balance(None, None);
    let d = money::num(dsum(tb.iter().map(|t| t.debit)));
    let c = money::num(dsum(tb.iter().map(|t| t.credit)));
    if !money::same(d, c) {
        r.add(
            Finding::new(
                Severity::Critical,
                AREA,
                format!("The trial balance does not balance: total debits {} and total credits {} differ by {}.", amount(d), amount(c), amount(d - c)),
            )
            .labelled("Trial balance")
            .amounts(d, c)
            .fix("Correct the unbalanced entries and lines with unknown accounts listed here with correcting journal entries."),
        );
    }
    r
}
