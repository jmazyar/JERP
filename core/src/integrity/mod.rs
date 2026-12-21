//! Data integrity checks: business rules that must always hold, whichever
//! operation wrote the data.
//!
//! [`Database::integrity_check`] runs every check and returns a report that
//! the Data Integrity Center shows. Checks never change data: a finding
//! describes what differs and how to correct it with ordinary, reviewable
//! operations (posted financial documents are never edited in place).

use std::collections::HashMap;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::Database;
use crate::model::{EntityKind, Id, JournalEntry};
use crate::money;
use crate::records::Record;

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Severity {
    /// Worth a look; not necessarily wrong.
    Info,
    /// Probably wrong; fix soon.
    Warning,
    /// Wrong figures or broken rules: fix before relying on reports.
    Critical,
}

/// One thing that does not add up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub severity: Severity,
    /// The check's area, e.g. "Financial ledger".
    pub area: String,
    /// The record concerned, if one.
    pub record: Option<(EntityKind, Id)>,
    /// How people know the record, e.g. "INV-00012".
    pub label: String,
    pub message: String,
    pub expected: Option<String>,
    pub actual: Option<String>,
    /// How to correct it.
    pub suggestion: String,
    /// A suspected duplicate: the earlier record it can be merged into
    /// (same kind as `record`).
    #[serde(default)]
    pub duplicate_of: Option<Id>,
}

/// The result of one area's checks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AreaReport {
    pub area: String,
    /// How many records or rules were checked.
    pub checked: usize,
    pub findings: Vec<Finding>,
}

impl AreaReport {
    pub fn healthy(&self) -> bool {
        self.findings.is_empty()
    }
    pub fn worst(&self) -> Option<Severity> {
        self.findings.iter().map(|f| f.severity).max()
    }
}

/// Everything the Data Integrity Center shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IntegrityReport {
    /// When the check ran (`YYYY-MM-DDTHH:MM:SS`).
    pub checked_at: String,
    pub areas: Vec<AreaReport>,
}

impl IntegrityReport {
    pub fn count(&self, s: Severity) -> usize {
        self.areas.iter().flat_map(|a| &a.findings).filter(|f| f.severity == s).count()
    }
    pub fn findings(&self) -> impl Iterator<Item = &Finding> {
        self.areas.iter().flat_map(|a| &a.findings)
    }
}

impl Database {
    /// Run every integrity check. `now` is `YYYY-MM-DDTHH:MM:SS`.
    pub fn integrity_check(&self, now: &str) -> IntegrityReport {
        let ledger = Ledger::new(self);
        let snapshot = Snapshot::new(self);
        let areas = vec![
            accounting::check(self),
            receivables::receivables(self, &ledger),
            receivables::payables(self, &ledger),
            inventory::check(self, &ledger),
            payroll::check(self),
            tax::check(self, &ledger),
            assets::check(self, &ledger),
            sales::check(self),
            purchasing::check(self),
            contracts::check(self),
            hr::check(self),
            references::check(self, &snapshot),
            duplicates::check(self),
            dates::check(self, &snapshot),
            audit::check(self, now),
        ];
        IntegrityReport { checked_at: now.to_string(), areas }
    }
}

mod accounting;
mod assets;
mod audit;
mod contracts;
pub(crate) use contracts::billed_period;
mod dates;
mod duplicates;
mod hr;
mod inventory;
mod payroll;
mod purchasing;
mod receivables;
mod references;
mod sales;
mod tax;
#[cfg(test)]
mod tests;

// ───────────────────────────── shared helpers ─────────────────────────────

impl Finding {
    /// A finding with no record, figures or suggestion yet.
    pub(crate) fn new(severity: Severity, area: &str, message: impl Into<String>) -> Self {
        Finding {
            severity,
            area: area.to_string(),
            record: None,
            label: String::new(),
            message: message.into(),
            expected: None,
            actual: None,
            suggestion: String::new(),
            duplicate_of: None,
        }
    }

    /// About one record, labelled with its title (number or name).
    pub(crate) fn on<T: Record>(self, r: &T) -> Self {
        let label = r.title();
        self.about(T::KIND, r.id(), label)
    }

    pub(crate) fn about(mut self, kind: EntityKind, id: Id, label: impl Into<String>) -> Self {
        self.record = Some((kind, id));
        self.label = label.into();
        if self.label.trim().is_empty() {
            self.label = format!("{} #{id}", crate::schema::humanize(kind.as_str()));
        }
        self
    }

    pub(crate) fn labelled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Expected and actual amounts, with two decimals.
    pub(crate) fn amounts(self, expected: f64, actual: f64) -> Self {
        self.values(amount(expected), amount(actual))
    }

    pub(crate) fn values(mut self, expected: impl Into<String>, actual: impl Into<String>) -> Self {
        self.expected = Some(expected.into());
        self.actual = Some(actual.into());
        self
    }

    pub(crate) fn fix(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = suggestion.into();
        self
    }
}

impl AreaReport {
    pub(crate) fn new(area: &str) -> Self {
        AreaReport { area: area.to_string(), checked: 0, findings: Vec::new() }
    }
    pub(crate) fn add(&mut self, f: Finding) {
        self.findings.push(f);
    }
}

/// An amount with two decimals (never `-0.00`).
pub(crate) fn amount(x: f64) -> String {
    let c = money::cents(x);
    let sign = if c < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", c.unsigned_abs() / 100, c.unsigned_abs() % 100)
}

/// A quantity with up to four decimals, trailing zeros dropped.
pub(crate) fn quantity(x: f64) -> String {
    let s = format!("{:.4}", (x * 10_000.0).round() / 10_000.0);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_string() } else { s.to_string() }
}

/// Exact sum of amounts as a decimal.
pub(crate) fn dsum<I: IntoIterator<Item = f64>>(xs: I) -> Decimal {
    xs.into_iter().map(money::dec).fold(Decimal::ZERO, |a, x| a.checked_add(x).unwrap_or(a))
}

/// Debit and credit totals per account over every entry that affects
/// balances (computed once per check run).
pub(crate) struct Ledger {
    sums: HashMap<Id, (Decimal, Decimal)>,
    codes: HashMap<String, Id>,
}

impl Ledger {
    pub(crate) fn new(db: &Database) -> Self {
        let mut sums: HashMap<Id, (Decimal, Decimal)> = HashMap::new();
        for je in db.journal_entries.iter().filter(|j| j.counts()) {
            for l in &je.lines {
                if let Some(a) = l.account_id {
                    let e = sums.entry(a).or_default();
                    e.0 += money::dec(l.debit);
                    e.1 += money::dec(l.credit);
                }
            }
        }
        let mut codes: HashMap<String, Id> = db.accounts.iter().map(|a| (a.code.clone(), a.id)).collect();
        // A standard code stands for the account of its role (Company
        // settings → Finance), when the company mapped it to its own.
        for info in crate::accounting::ROLES {
            let mapped = db.mapped_code(info.standard);
            if mapped != info.standard {
                match db.accounts.iter().find(|a| a.code == mapped) {
                    Some(a) => codes.insert(info.standard.to_string(), a.id),
                    None => codes.remove(info.standard),
                };
            }
        }
        Ledger { sums, codes }
    }

    pub(crate) fn account(&self, code: &str) -> Option<Id> {
        self.codes.get(code).copied()
    }

    /// Debits minus credits of the account with `code` (`None`: no such account).
    pub(crate) fn net_debit(&self, code: &str) -> Option<f64> {
        let id = self.account(code)?;
        Some(self.sums.get(&id).map(|(d, c)| money::num(*d - *c)).unwrap_or(0.0))
    }

    /// Credits minus debits of the account with `code`.
    pub(crate) fn net_credit(&self, code: &str) -> Option<f64> {
        self.net_debit(code).map(|x| -x)
    }
}

/// Debits minus credits of one entry's lines on one account.
pub(crate) fn je_net_debit(je: &JournalEntry, account: Option<Id>) -> f64 {
    let Some(a) = account else { return 0.0 };
    money::num(
        je.lines
            .iter()
            .filter(|l| l.account_id == Some(a))
            .fold(Decimal::ZERO, |acc, l| acc + money::dec(l.debit) - money::dec(l.credit)),
    )
}

/// Every record of every kind as JSON, made once for the generic checks.
pub(crate) struct Snapshot {
    pub(crate) kinds: Vec<(EntityKind, Vec<Value>)>,
}

impl Snapshot {
    pub(crate) fn new(db: &Database) -> Self {
        let kinds = EntityKind::ALL
            .iter()
            .filter_map(|k| EntityKind::parse(k))
            .map(|k| (k, db.list_values(k)))
            .collect();
        Snapshot { kinds }
    }
}

/// How people know a record given as JSON: its number, code, name or title.
pub(crate) fn value_label(kind: EntityKind, v: &Value) -> String {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string);
    let name = match (s("first_name"), s("last_name")) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (a, b) => a.or(b),
    };
    s("number")
        .or_else(|| s("code"))
        .or_else(|| s("name"))
        .or_else(|| s("title"))
        .or(name)
        .or_else(|| s("subject"))
        .or_else(|| s("username"))
        .unwrap_or_else(|| {
            format!("{} #{}", crate::schema::humanize(kind.as_str()), v.get("id").and_then(|x| x.as_u64()).unwrap_or(0))
        })
}
