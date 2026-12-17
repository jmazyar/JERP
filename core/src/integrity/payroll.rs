//! Payroll: one payslip per employee and period, correct net pay, payslips
//! equal to the payroll postings.

use std::collections::HashMap;

use rust_decimal::Decimal;

use super::{amount, dsum, je_net_debit, AreaReport, Finding, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;

pub(super) const AREA: &str = "Payroll consistency";

pub(super) fn check(db: &Database) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let jes: HashMap<Id, &JournalEntry> = db.journal_entries.iter().map(|j| (j.id, j)).collect();
    let acct = |c: &str| db.acct(c).ok();
    let (wages, tax, social, payable) = (acct("6000"), acct("2200"), acct("2210"), acct("2300"));
    let (employer, other) = (acct("6050"), acct("2220"));
    let employees: HashMap<Id, &Employee> = db.employees.iter().map(|e| (e.id, e)).collect();

    let mut seen: HashMap<(Id, &str), &Payslip> = HashMap::new();
    let mut by_journal: HashMap<Id, Vec<&Payslip>> = HashMap::new();
    let mut net_by_period: HashMap<&str, Decimal> = HashMap::new();
    for p in &db.payslips {
        r.checked += 1;
        let who = p.employee_id.and_then(|e| employees.get(&e)).map(|e| e.full_name()).unwrap_or_else(|| "an unknown employee".into());
        if let Some(e) = p.employee_id {
            if let Some(first) = seen.get(&(e, p.period.as_str())) {
                r.add(
                    Finding::new(
                        Severity::Critical,
                        AREA,
                        format!("{who} has two payslips for {}: {} and {}. The salary was booked twice.", p.period, first.number, p.number),
                    )
                    .on(p)
                    .values("1 payslip", "2 payslips")
                    .fix(format!("Post a correcting journal entry that reverses the duplicate {} (wages against salaries, tax and social security payable) and recover any net pay paid twice.", p.number)),
                );
            } else {
                seen.insert((e, p.period.as_str()), p);
            }
        } else {
            r.add(Finding::new(Severity::Warning, AREA, format!("Payslip {} has no employee.", p.number)).on(p).fix("Report it; payslips are always made for an employee by the payroll run."));
        }
        let net = money::num(dsum([p.gross, -p.income_tax, -p.social_security, -p.other_deductions]));
        if !money::same(net, p.net) {
            r.add(
                Finding::new(
                    Severity::Critical,
                    AREA,
                    format!("Payslip {} of {who}: net pay {} is not gross {} minus deductions {}.", p.number, amount(p.net), amount(p.gross), amount(p.income_tax + p.social_security + p.other_deductions)),
                )
                .on(p)
                .amounts(net, p.net)
                .fix("Post a correcting journal entry for the difference and settle it with the employee in the next payroll."),
            );
        }
        // Too much tax or contributions can be paid back during the year.
        let refunds = p.by_provider || !p.rules.is_empty();
        if p.gross < 0.0 || p.other_deductions < 0.0 || p.employer_contributions < 0.0 || (!refunds && (p.income_tax < 0.0 || p.social_security < 0.0)) {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("Payslip {} of {who} has a negative amount.", p.number))
                    .on(p)
                    .fix("Post a correcting journal entry and settle the difference with the employee in the next payroll."),
            );
        }
        match p.journal_id {
            Some(j) => by_journal.entry(j).or_default().push(p),
            None => r.add(
                Finding::new(Severity::Warning, AREA, format!("Payslip {} of {who} has no payroll journal entry, so its cost is not in the books.", p.number))
                    .on(p)
                    .amounts(p.gross, 0.0)
                    .fix("Post a journal entry for it (wages against salaries, tax and social security payable)."),
            ),
        }
        *net_by_period.entry(p.period.as_str()).or_default() += money::dec(p.net);
    }

    // Payslips against the payroll entry they were booked with.
    let mut journals: Vec<_> = by_journal.into_iter().collect();
    journals.sort_by_key(|(j, _)| *j);
    for (j, slips) in journals {
        r.checked += 1;
        let first = slips[0];
        let Some(je) = jes.get(&j).filter(|je| je.counts()) else {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("The payroll journal entry of {} ({} payslips, period {}) is missing or not posted.", first.number, slips.len(), first.period))
                    .on(first)
                    .fix(format!("Post the payroll journal entry for {} again.", first.period)),
            );
            continue;
        };
        let sum = |f: fn(&Payslip) -> f64| money::num(dsum(slips.iter().map(|p| f(p))));
        for (what, code, total, booked) in [
            ("gross wages", "6000", sum(|p| p.gross), je_net_debit(je, wages)),
            ("income tax", "2200", sum(|p| p.income_tax), -je_net_debit(je, tax)),
            ("employer contributions", "6050", sum(|p| p.employer_contributions), je_net_debit(je, employer)),
            ("other deductions", "2220", sum(|p| p.other_deductions), -je_net_debit(je, other)),
            ("social security", "2210", sum(|p| crate::money::add(p.social_security, p.employer_contributions)), -je_net_debit(je, social)),
            ("net pay", "2300", sum(|p| p.net), -je_net_debit(je, payable)),
        ] {
            if !money::same(total, booked) {
                r.add(
                    Finding::new(
                        Severity::Critical,
                        AREA,
                        format!("Payroll entry {} books {} {what} on account {code}, but its payslips add up to {}.", je.number, amount(booked), amount(total)),
                    )
                    .about(EntityKind::JournalEntry, je.id, je.number.clone())
                    .amounts(total, booked)
                    .fix(format!("Post a correcting journal entry for the difference of {}.", amount(total - booked))),
                );
            }
        }
    }

    // Salary payments: once per period, for the net pay of its payslips.
    let mut paid: HashMap<&str, Vec<&JournalEntry>> = HashMap::new();
    for je in db.journal_entries.iter().filter(|j| j.status == DocStatus::Posted && j.reversed_by.is_none()) {
        if let Some(period) = je.reference.strip_prefix("PAYROLL-").and_then(|x| x.strip_suffix("-PAID")) {
            paid.entry(period).or_default().push(je);
        }
    }
    let mut periods: Vec<_> = paid.into_iter().collect();
    periods.sort_by(|a, b| a.0.cmp(b.0));
    for (period, entries) in periods {
        r.checked += 1;
        let net = money::num(net_by_period.get(period).copied().unwrap_or_default());
        let out: f64 = money::num(dsum(entries.iter().map(|je| je_net_debit(je, payable))));
        if entries.len() > 1 {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("Salaries for {period} were paid {} times.", entries.len()))
                    .about(EntityKind::JournalEntry, entries[1].id, entries[1].number.clone())
                    .amounts(net, out)
                    .fix("Recover the double payment from the employees and post a correcting journal entry (bank against salaries payable)."),
            );
        } else if !money::same(out, net) {
            r.add(
                Finding::new(
                    Severity::Critical,
                    AREA,
                    format!("The salary payment for {period} was {}, but the net pay on its payslips is {}.", amount(out), amount(net)),
                )
                .about(EntityKind::JournalEntry, entries[0].id, entries[0].number.clone())
                .amounts(net, out)
                .fix("Pay the missing net salaries (or recover the excess) and post the matching journal entry against salaries payable."),
            );
        }
    }
    r
}
