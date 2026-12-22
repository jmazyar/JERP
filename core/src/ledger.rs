//! The general ledger beyond posting documents: year-end closing, recurring
//! entries and accruals, deferred revenue, fixed assets bought with a bill
//! and their disposal, the closing checklist, and the ledger reports and
//! exports (general ledger by account, journal, customer and vendor
//! statements, cash flow, the bookings export for the tax adviser and the
//! data export for tax auditors).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::accounting::{AccountRole, YearEnd};
use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::{self, SumExact};
use crate::records::Hooks;
use crate::tax::{Part, TaxRole, TaxTag};
use crate::util::*;

/// The source of the entries that move a year's result to retained
/// earnings. Reports of a period leave them out, so that the profit and
/// loss of a closed year still shows its result.
pub const YEAR_END_SOURCE: &str = "Year-end closing";
/// The source of the entries that defer revenue and release it month by month.
pub const DEFERRAL_SOURCE: &str = "Deferral";
/// The source of recurring entries.
pub const RECURRING_SOURCE: &str = "Recurring";
/// The source of the entries of capitalized bill lines and asset disposals.
pub const ASSET_SOURCE: &str = "Assets";

// ───────────────────────────── report rows ─────────────────────────────

/// One posting of the general ledger of an account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GlRow {
    pub je_id: Id,
    pub date: String,
    pub number: String,
    pub source: String,
    pub reference: String,
    pub text: String,
    /// The other accounts of the entry (their codes).
    pub contra: String,
    pub debit: f64,
    pub credit: f64,
    /// The balance after this posting, in the account's natural direction.
    pub balance: f64,
}

/// The general ledger of one account for a period.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GeneralLedger {
    pub account: String,
    pub opening: f64,
    pub rows: Vec<GlRow>,
    pub debit: f64,
    pub credit: f64,
    pub closing: f64,
}

/// One movement on a customer or vendor statement.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PartnerLine {
    pub date: String,
    pub document: String,
    pub text: String,
    pub due: String,
    /// What makes the balance owed larger (invoices, bills, reversals).
    pub charge: f64,
    /// What makes it smaller (payments, credit notes, discounts).
    pub payment: f64,
    pub balance: f64,
}

/// A statement of account for a customer (what they owe) or a vendor (what
/// the company owes them).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PartnerStatement {
    pub customer: bool,
    pub partner: String,
    pub address: String,
    pub from: String,
    pub to: String,
    pub opening: f64,
    pub lines: Vec<PartnerLine>,
    pub closing: f64,
    /// Documents open today: number, due date, open amount.
    pub open_items: Vec<(String, String, f64)>,
}

/// The cash flow statement (indirect method).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CashFlow {
    pub from: String,
    pub to: String,
    pub profit: f64,
    pub operating: Vec<(String, f64)>,
    pub operating_total: f64,
    pub investing: Vec<(String, f64)>,
    pub investing_total: f64,
    pub financing: Vec<(String, f64)>,
    pub financing_total: f64,
    pub change: f64,
    pub opening_cash: f64,
    pub closing_cash: f64,
}

/// One point of the closing checklist.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub label: String,
    pub done: bool,
    pub detail: String,
}

/// A file of an export.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExportFile {
    pub name: String,
    pub content: String,
}

/// Months `YYYY-MM` from the month of `from` to the month of `to` (empty
/// when either date is missing or `to` is earlier).
pub fn months_between(from: &str, to: &str) -> Vec<String> {
    let (Some(a), Some(b)) = (AccountingPeriod::of_date(from), AccountingPeriod::of_date(to)) else { return Vec::new() };
    if b < a {
        return Vec::new();
    }
    let n = b.months_since(a).min(600);
    (0..=n).map(|k| period_of(&add_months(&fmt_iso(a.first_day()), k as i32))).collect()
}

/// A CSV field for a file read with `;` between fields.
fn cell(s: &str) -> String {
    let s = s.replace(['\r', '\n'], " ");
    if s.contains(';') || s.contains('"') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// `1234.5` → `1234,50`
fn comma(x: f64) -> String {
    format!("{:.2}", round2(x)).replace('.', ",")
}

/// `2026-12-31` → `31.12.2026`
fn german_date(d: &str) -> String {
    match parse_date(d) {
        Some(d) => d.format("%d.%m.%Y").to_string(),
        None => String::new(),
    }
}

impl Database {
    // ───────────────────────── year-end closing ─────────────────────────

    /// The closing of a fiscal year, if it was closed.
    pub fn year_end(&self, year: i32) -> Option<&YearEnd> {
        self.settings.finance.year_ends.iter().find(|y| y.year == year)
    }

    /// Post a closing entry dated inside a period whose books are closed:
    /// it belongs to that period by its nature.
    fn post_in_closed_period(&mut self, date: &str, memo: &str, source: &str, reference: &str, lines: Vec<(Id, f64, f64)>) -> Result<Option<Id>, String> {
        let closed = std::mem::take(&mut self.settings.books_closed_until);
        let je = self.post_je(date, memo, source, reference, lines);
        self.settings.books_closed_until = closed;
        je
    }

    /// Move the result of fiscal year `year` to retained earnings and close
    /// the books up to its last day.
    pub(crate) fn close_year(&mut self, ctx: &Ctx, year: i32) -> Result<Outcome, String> {
        if !(1900..=9999).contains(&year) {
            return Err("Enter the fiscal year like 2026".into());
        }
        let (first, last) = self.fiscal_year(year);
        if last.as_str() >= ctx.today.as_str() {
            return Err(format!("Fiscal year {year} ends on {last}: it can be closed from the day after"));
        }
        if self.year_end(year).is_some() {
            return Err(format!("Fiscal year {year} is already closed"));
        }
        let within = |d: &str| d >= first.as_str() && d <= last.as_str();
        let drafts = self.invoices.iter().filter(|i| i.status == InvoiceStatus::Draft && within(&i.date)).count()
            + self.bills.iter().filter(|b| b.status == InvoiceStatus::Draft && within(&b.date)).count()
            + self.journal_entries.iter().filter(|j| j.status == DocStatus::Draft && within(&j.date)).count();
        if drafts > 0 {
            return Err(format!("{drafts} draft invoice(s), bill(s) or journal entries are dated in fiscal year {year}: post them or change their date first"));
        }
        let kinds: HashMap<Id, AccountKind> = self.accounts.iter().map(|a| (a.id, a.kind)).collect();
        let mut sums: BTreeMap<Id, money::Total> = BTreeMap::new();
        for je in self.journal_entries.iter().filter(|j| j.counts() && within(&j.date) && j.source != YEAR_END_SOURCE) {
            for l in &je.lines {
                let Some(a) = l.account_id.filter(|a| matches!(kinds.get(a), Some(AccountKind::Income | AccountKind::Expense))) else { continue };
                let t = sums.entry(a).or_default();
                t.push(l.debit);
                t.push(-l.credit);
            }
        }
        let retained = self.role_acct(AccountRole::RetainedEarnings)?;
        let mut lines = Vec::new();
        let mut net_debit = money::Total::default();
        for (a, t) in sums {
            let net = round2(t.value());
            net_debit.push(net);
            if net > 0.0 {
                lines.push((a, 0.0, net));
            } else if net < 0.0 {
                lines.push((a, -net, 0.0));
            }
        }
        // Debits on income and expense accounts above credits: a loss.
        let profit = round2(-net_debit.value());
        if profit > 0.0 {
            lines.push((retained, 0.0, profit));
        } else if profit < 0.0 {
            lines.push((retained, -profit, 0.0));
        }
        let je = self.post_in_closed_period(&last, &format!("Year-end closing {year}"), YEAR_END_SOURCE, &format!("YE-{year}"), lines)?;
        if self.settings.books_closed_until.as_str() < last.as_str() {
            self.settings.books_closed_until = last.clone();
        }
        let ends = &mut self.settings.finance.year_ends;
        ends.push(YearEnd { year, end: last.clone(), journal_id: je });
        ends.sort_by_key(|y| y.year);
        let re = self.get::<Account>(retained).map(|a| a.code.clone()).unwrap_or_default();
        let result = if profit >= 0.0 { format!("profit of {profit:.2}") } else { format!("loss of {:.2}", -profit) };
        Ok(Outcome::new(
            format!("Fiscal year {year} closed: the {result} was moved to retained earnings ({re}); the books are closed up to {last}"),
            Some(EntityKind::JournalEntry),
            je,
        ))
    }

    /// Take the closing of a fiscal year back (administrators; the latest
    /// closed year first). Its periods open again.
    pub(crate) fn reopen_year(&mut self, ctx: &Ctx, year: i32) -> Result<Outcome, String> {
        if !self.user_by_name(&ctx.user).is_some_and(|u| u.role == Role::Admin) {
            return Err("Only an administrator can reopen a closed fiscal year".into());
        }
        let end = self.year_end(year).cloned().ok_or_else(|| format!("Fiscal year {year} is not closed"))?;
        if let Some(later) = self.settings.finance.year_ends.iter().find(|y| y.year > year) {
            return Err(format!("Reopen fiscal year {} first", later.year));
        }
        let (first, last) = self.fiscal_year(year);
        let closed = std::mem::take(&mut self.settings.books_closed_until);
        let undone = self.reverse_je(end.journal_id, &last, &format!("Reopening of fiscal year {year}"));
        self.settings.books_closed_until = closed;
        undone?;
        // The year can be changed again.
        if self.settings.books_closed_until.as_str() >= first.as_str() {
            self.settings.books_closed_until = add_days(&first, -1);
        }
        self.settings.finance.year_ends.retain(|y| y.year != year);
        Ok(Outcome::new(format!("Fiscal year {year} reopened: the books are open from {first}"), None, None))
    }

    // ───────────────────────── recurring entries ─────────────────────────

    /// Post the recurring entries due up to `date` (accruals with their
    /// reversal on the first day of the next month) and release the
    /// deferred revenue of the months up to it.
    pub(crate) fn run_recurring(&mut self, ctx: &Ctx, date: &str) -> Result<Outcome, String> {
        let date = match date.trim() {
            "" => ctx.today.clone(),
            d => canonical_date(d).ok_or_else(|| format!("'{d}' is not a valid date; enter it like 2026-12-31"))?,
        };
        if date.as_str() > ctx.today.as_str() {
            return Err("Recurring entries are posted up to today at the latest".into());
        }
        let entries = self.settings.finance.recurring.clone();
        let (mut posted, mut reversed) = (0, 0);
        let mut empty = Vec::new();
        for (i, r) in entries.iter().enumerate() {
            if !r.active || parse_date(&r.next_date).is_none() {
                continue;
            }
            // Without amounts nothing is posted: the entry stays due (it is
            // not run), and the user is told.
            if r.next_date.as_str() <= date.as_str() && r.lines.iter().all(|l| money::cents(l.debit) == 0 && money::cents(l.credit) == 0) {
                empty.push(r.name.clone());
                continue;
            }
            let start = r.next_date.clone();
            let end = r.end_date.trim();
            let mut k = 0;
            let mut next = start.clone();
            while next.as_str() <= date.as_str() && (end.is_empty() || next.as_str() <= end) && k < 240 {
                let mut lines = Vec::new();
                for l in &r.lines {
                    let acc = self.code_acct(l.account.trim()).map_err(|_| format!("Recurring entry {}: account {} does not exist", r.name, l.account))?;
                    if let Some(why) = self.get::<Account>(acc).and_then(|a| self.manual_posting_refusal(a, true)) {
                        return Err(format!("Recurring entry {}: {why}", r.name));
                    }
                    lines.push(JournalLine { account_id: Some(acc), description: l.description.clone(), debit: l.debit, credit: l.credit, ..Default::default() });
                }
                let je = self.post_je_lines(&next, &r.name, RECURRING_SOURCE, &format!("REC-{}", period_of(&next)), lines)?;
                if je.is_some() {
                    posted += 1;
                }
                if r.reverse_next_period && je.is_some() {
                    let on = add_months(&month_start(&next), 1);
                    self.reverse_je(je, &on, &format!("Reversal of accrual {}", r.name))?;
                    reversed += 1;
                }
                k += 1;
                // Counted from the first date, so the 31st stays the month's end.
                next = add_months(&start, k * r.cycle.months());
            }
            if let Some(x) = self.settings.finance.recurring.get_mut(i) {
                x.next_date = next;
            }
        }
        let released = self.release_deferrals(&date)?;
        let mut parts = Vec::new();
        if posted > 0 {
            parts.push(format!("{posted} recurring entries posted"));
        }
        if reversed > 0 {
            parts.push(format!("{reversed} accruals reversed on the first day of the next month"));
        }
        if released > 0 {
            parts.push(format!("deferred revenue of {released} months released"));
        }
        let mut message = if parts.is_empty() { format!("Nothing due up to {date}") } else { parts.join(", ") };
        if !empty.is_empty() {
            message.push_str(&format!(". Skipped, without amounts: {} (enter the amounts in Company settings → Finance)", empty.join(", ")));
        }
        Ok(Outcome::new(message, Some(EntityKind::JournalEntry), None))
    }

    // ───────────────────────── deferred revenue ─────────────────────────

    /// Spread the revenue of a just posted invoice over the months of its
    /// service period (when the company defers revenue). Returns a note for
    /// the message.
    pub(crate) fn defer_invoice(&mut self, id: Id) -> Result<String, String> {
        if !self.settings.finance.defer_service_periods {
            return Ok(String::new());
        }
        let inv = self.get::<Invoice>(id).cloned().ok_or("Invoice not found")?;
        let periods = months_between(&inv.service_from, &inv.service_to);
        if periods.len() < 2 {
            return Ok(String::new());
        }
        let Some(je) = inv.journal_id.and_then(|j| self.get::<JournalEntry>(j)).cloned() else { return Ok(String::new()) };
        let mut revenue: BTreeMap<(Id, Option<Id>, Option<Id>), money::Total> = BTreeMap::new();
        for l in &je.lines {
            let Some(a) = l.account_id.filter(|a| self.get::<Account>(*a).is_some_and(|x| x.kind == AccountKind::Income)) else { continue };
            let t = revenue.entry((a, l.cost_center_id, l.project_id)).or_default();
            t.push(l.credit);
            t.push(-l.debit);
        }
        let deferred = self.role_acct(AccountRole::DeferredRevenue)?;
        let mut lines = Vec::new();
        let mut schedule = Vec::new();
        let mut total = 0.0;
        let n = periods.len();
        for ((account, cc, project), t) in revenue {
            let amount = round2(t.value());
            if amount <= 0.0 {
                continue;
            }
            lines.push(JournalLine {
                account_id: Some(account),
                description: format!("Service period {} – {}", inv.service_from, inv.service_to),
                debit: amount,
                cost_center_id: cc,
                project_id: project,
                ..Default::default()
            });
            total = money::add(total, amount);
            // Each month the cents of `amount × months so far / n` not yet
            // released: never below zero, and the months add up exactly.
            for (k, p) in periods.iter().enumerate() {
                let x = money::add(money::prorate(amount, (k + 1) as f64, n as f64), -money::prorate(amount, k as f64, n as f64));
                // A month of less than a cent has nothing to release (an entry of zero is never posted).
                if money::cents(x) == 0 {
                    continue;
                }
                schedule.push(Deferral { period: p.clone(), account_id: Some(account), cost_center_id: cc, project_id: project, amount: x, journal_id: None });
            }
        }
        if lines.is_empty() {
            return Ok(String::new());
        }
        lines.push(JournalLine { account_id: Some(deferred), credit: total, ..Default::default() });
        let dj = self.post_je_lines(&inv.date, &format!("Deferred revenue of invoice {}", inv.number), DEFERRAL_SOURCE, &inv.number, lines)?;
        if let Some(i) = self.get_mut::<Invoice>(id) {
            i.deferrals = schedule;
            i.deferral_journal_id = dj;
        }
        // The months up to the invoice's own are revenue now.
        self.release_invoice_deferrals(id, &period_end(&period_of(&inv.date)))?;
        Ok(format!("; its revenue is spread over {n} months ({} – {})", periods[0], periods[n - 1]))
    }

    /// Release the deferred revenue of every invoice for the months that
    /// started by `date`. Returns how many months were released.
    pub(crate) fn release_deferrals(&mut self, date: &str) -> Result<usize, String> {
        let ids: Vec<Id> = self
            .invoices
            .iter()
            .filter(|i| i.status != InvoiceStatus::Cancelled && i.deferrals.iter().any(|d| d.journal_id.is_none()))
            .map(|i| i.id)
            .collect();
        let mut n = 0;
        for id in ids {
            n += self.release_invoice_deferrals(id, date)?;
        }
        Ok(n)
    }

    fn release_invoice_deferrals(&mut self, id: Id, date: &str) -> Result<usize, String> {
        let inv = self.get::<Invoice>(id).cloned().ok_or("Invoice not found")?;
        let mut due: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (k, d) in inv.deferrals.iter().enumerate() {
            if d.journal_id.is_none() && format!("{}-01", d.period).as_str() <= date {
                due.entry(d.period.clone()).or_default().push(k);
            }
        }
        if due.is_empty() {
            return Ok(0);
        }
        let deferred = self.role_acct(AccountRole::DeferredRevenue)?;
        let mut n = 0;
        for (period, items) in due {
            // On the month's first day, or on the invoice's date for months before it.
            let mut on = format!("{period}-01").max(inv.date.clone());
            if self.check_open(&on).is_err() {
                if let Some(c) = self.closed_until() {
                    on = add_days(&fmt_iso(c), 1);
                }
            }
            let mut lines = Vec::new();
            let mut total = 0.0;
            for &k in &items {
                let d = &inv.deferrals[k];
                lines.push(JournalLine { account_id: d.account_id, credit: d.amount, cost_center_id: d.cost_center_id, project_id: d.project_id, ..Default::default() });
                total = money::add(total, d.amount);
            }
            lines.push(JournalLine { account_id: Some(deferred), debit: total, ..Default::default() });
            let je = self.post_je_lines(&on, &format!("Revenue of invoice {} for {period}", inv.number), DEFERRAL_SOURCE, &inv.number, lines)?;
            if let Some(i) = self.get_mut::<Invoice>(id) {
                for &k in &items {
                    if let Some(d) = i.deferrals.get_mut(k) {
                        d.journal_id = je;
                    }
                }
            }
            n += 1;
        }
        Ok(n)
    }

    /// An invoice with deferred revenue is cancelled: its deferral entries
    /// are reversed with it.
    pub(crate) fn undo_deferrals(&mut self, id: Id, date: &str) -> Result<(), String> {
        let Some(inv) = self.get::<Invoice>(id).cloned() else { return Ok(()) };
        let mut journals: Vec<Id> = inv.deferrals.iter().filter_map(|d| d.journal_id).collect();
        journals.sort_unstable();
        journals.dedup();
        journals.extend(inv.deferral_journal_id);
        for j in journals {
            if self.get::<JournalEntry>(j).is_some_and(|je| je.reversed_by.is_none()) {
                self.reverse_je(Some(j), date, &format!("Cancelled invoice {}: deferred revenue taken back", inv.number))?;
            }
        }
        if let Some(i) = self.get_mut::<Invoice>(id) {
            i.deferrals.retain(|d| d.journal_id.is_some());
        }
        Ok(())
    }

    // ───────────────────────── fixed assets ─────────────────────────

    /// The codes of an asset class's accounts: the asset, its accumulated
    /// depreciation and the depreciation expense (the roles' accounts where
    /// the class names none).
    pub fn asset_class_codes(&self, class: &str) -> (String, String, String) {
        let class = class.trim();
        let c = self.settings.finance.asset_classes.iter().find(|c| !class.is_empty() && c.code.trim().eq_ignore_ascii_case(class));
        let pick = |own: Option<&String>, role: AccountRole| match own.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            Some(code) => code.to_string(),
            None => self.role_code(role),
        };
        (
            pick(c.map(|c| &c.asset_account), AccountRole::FixedAssets),
            pick(c.map(|c| &c.depreciation_account), AccountRole::AccumulatedDepreciation),
            pick(c.map(|c| &c.expense_account), AccountRole::Depreciation),
        )
    }

    /// The accounts of an asset class (asset, accumulated depreciation,
    /// expense); the roles' accounts are added to the chart when missing.
    pub(crate) fn asset_accounts(&mut self, class: &str) -> Result<(Id, Id, Id), String> {
        let (a, d, e) = self.asset_class_codes(class);
        fn get(db: &mut Database, code: &str, role: AccountRole) -> Result<Id, String> {
            if code == db.role_code(role) {
                db.role_acct(role)
            } else {
                db.code_acct(code)
            }
        }
        Ok((get(self, &a, AccountRole::FixedAssets)?, get(self, &d, AccountRole::AccumulatedDepreciation)?, get(self, &e, AccountRole::Depreciation)?))
    }

    /// Make a fixed asset of a line of a posted bill: its cost moves from
    /// the expense account to the asset account of the class.
    pub(crate) fn capitalize_bill_line(&mut self, ctx: &Ctx, bill_id: Id, line: u32, class: &str, name: &str) -> Result<Outcome, String> {
        let bill = self.get::<Bill>(bill_id).cloned().ok_or("Bill not found")?;
        if matches!(bill.status, InvoiceStatus::Draft | InvoiceStatus::Cancelled) || bill.credit_note {
            return Err("Only a line of a posted bill can be capitalized".into());
        }
        if bill.purchase_order_id.is_some() {
            return Err("The lines of a purchase order's bill went to stock: enter the asset by hand and book it from stock with a journal entry".into());
        }
        let l = bill.lines.get(line as usize).cloned().ok_or("The bill has no such line")?;
        if self.assets.iter().any(|a| a.bill_id == Some(bill_id) && a.bill_line == Some(line)) {
            return Err(format!("Line {} of bill {} is already an asset", line + 1, bill.title()));
        }
        let class = class.trim();
        let info = self.settings.finance.asset_classes.iter().find(|c| !class.is_empty() && c.code.trim().eq_ignore_ascii_case(class)).cloned();
        if !class.is_empty() && info.is_none() {
            return Err(format!("Asset class {class} does not exist. Choose one from Company settings → Finance"));
        }
        // What the line put on cost accounts: its net amount and the VAT
        // that cannot be reclaimed.
        let parts = self.purchase_parts(std::slice::from_ref(&l), None, bill.expense_account_id, bill.vendor_id)?;
        let costs: Vec<Part> = parts.into_iter().filter(|p| p.tax.as_ref().is_none_or(|t| t.role == TaxRole::PurchaseBase)).collect();
        let cost = round2(costs.iter().map(|p| p.amount).sum_exact());
        if cost <= 0.0 {
            return Err("The line has no cost to capitalize".into());
        }
        let (asset_acct, _, _) = self.asset_accounts(class)?;
        let date = if self.check_open(&bill.date).is_ok() { bill.date.clone() } else { ctx.today.clone() };
        let mut lines = vec![JournalLine { account_id: Some(asset_acct), debit: cost, ..Default::default() }];
        for p in costs {
            lines.push(JournalLine { account_id: Some(p.account), credit: p.amount, cost_center_id: p.cost_center, project_id: p.project, ..Default::default() });
        }
        // Net per account: a line booked to the asset account already moves nothing.
        // Keyed by account, cost center and project.
        type Key = (Option<Id>, Option<Id>, Option<Id>);
        let mut net: BTreeMap<Key, money::Total> = BTreeMap::new();
        for l in &lines {
            let t = net.entry((l.account_id, l.cost_center_id, l.project_id)).or_default();
            t.push(l.debit);
            t.push(-l.credit);
        }
        let lines: Vec<JournalLine> = net
            .into_iter()
            .map(|((account_id, cost_center_id, project_id), t)| {
                let x = round2(t.value());
                JournalLine { account_id, cost_center_id, project_id, debit: x.max(0.0), credit: (-x).max(0.0), ..Default::default() }
            })
            .collect();
        let title = if name.trim().is_empty() { l.description.trim().to_string() } else { name.trim().to_string() };
        let title = if title.is_empty() { format!("Asset from bill {}", bill.title()) } else { title };
        self.post_je_lines(&date, &format!("Capitalized: {title} (bill {})", bill.title()), ASSET_SOURCE, &bill.number, lines)?;
        let asset = Asset {
            name: title.clone(),
            category: info.as_ref().map(|c| c.name.clone()).unwrap_or_default(),
            purchase_date: if bill.vendor_invoice_date.is_empty() { bill.date.clone() } else { bill.vendor_invoice_date.clone() },
            cost,
            useful_life_months: info.as_ref().map_or(36, |c| c.useful_life_months.max(1)),
            status: AssetStatus::Active,
            asset_class: info.as_ref().map(|c| c.code.trim().to_string()).unwrap_or_default(),
            bill_id: Some(bill_id),
            bill_line: Some(line),
            ..Default::default()
        };
        let id = self.add(asset);
        Ok(Outcome::new(format!("{title} capitalized for {cost:.2}: check its useful life on the asset"), Some(EntityKind::Asset), Some(id)))
    }

    /// Sell or scrap an asset: cost and accumulated depreciation leave the
    /// books, the book value is an expense and the net proceeds (with VAT
    /// when a tax code is given) are income, paid into a bank account.
    pub(crate) fn dispose_asset(&mut self, ctx: &Ctx, id: Id, date: &str, proceeds: f64, tax_code: &str, bank: &str) -> Result<Outcome, String> {
        let mut a = self.get::<Asset>(id).cloned().ok_or("Asset not found")?;
        if a.status != AssetStatus::Active || a.disposal_journal_id.is_some() {
            return Err(format!("{} is already disposed of", a.code));
        }
        let date = match date.trim() {
            "" => ctx.today.clone(),
            d => canonical_date(d).ok_or_else(|| format!("'{d}' is not a valid date; enter it like 2026-12-31"))?,
        };
        if date.as_str() < a.purchase_date.as_str() {
            return Err("An asset cannot be disposed of before it was bought".into());
        }
        if !proceeds.is_finite() || proceeds < 0.0 {
            return Err("The proceeds cannot be negative".into());
        }
        let proceeds = round2(proceeds);
        // Months not yet depreciated, the month of the disposal included, are
        // charged first (as the depreciation run would), so that the book
        // value and with it the gain or loss are right.
        let mut caught_up = String::new();
        let due = if a.useful_life_months > 0 { AccountingPeriod::of_date(&date) } else { None };
        if let Some((month, amount)) = due.and_then(|m| crate::finance::depreciation_due(&a, m).map(|x| (m, x))).filter(|(_, x)| *x > 0.0) {
            let (_, accumulated, expense) = self.asset_accounts(&a.asset_class)?;
            let memo = format!("Depreciation of {} up to {month} (disposal)", a.code);
            self.post_je(&date, &memo, ASSET_SOURCE, &a.code, vec![(expense, amount, 0.0), (accumulated, 0.0, amount)])?;
            a.accumulated_depreciation = round2(a.accumulated_depreciation + amount);
            a.last_depreciation_period = month.to_string();
            if let Some(x) = self.get_mut::<Asset>(id) {
                x.accumulated_depreciation = a.accumulated_depreciation;
                x.last_depreciation_period = a.last_depreciation_period.clone();
            }
            caught_up = format!(" (depreciation of {amount:.2} charged up to {month} first)");
        }
        let (asset_acct, accumulated_acct, _) = self.asset_accounts(&a.asset_class)?;
        let mut parts = vec![Part::plain(accumulated_acct, a.accumulated_depreciation), Part::plain(asset_acct, -a.cost)];
        let book_value = a.book_value();
        if book_value != 0.0 {
            parts.push(Part::plain(self.role_acct(AccountRole::AssetLoss)?, book_value));
        }
        let mut gross = proceeds;
        if proceeds > 0.0 {
            let gain = self.role_acct(AccountRole::AssetGain)?;
            match self.tax_code(tax_code).cloned() {
                Some(code) if code.charged_rate() > 0.0 => {
                    let vat = money::percent_of(proceeds, code.charged_rate());
                    gross = money::add(proceeds, vat);
                    let vat_account = self.tax_account(&code, true)?;
                    let tag = |role| Some(TaxTag { code: code.code.clone(), role });
                    parts.push(Part { account: gain, amount: -proceeds, cost_center: None, project: None, tax: tag(TaxRole::SaleBase) });
                    parts.push(Part { account: vat_account, amount: -vat, cost_center: None, project: None, tax: tag(TaxRole::SaleTax) });
                }
                Some(code) => parts.push(Part { account: gain, amount: -proceeds, cost_center: None, project: None, tax: Some(TaxTag { code: code.code.clone(), role: TaxRole::SaleBase }) }),
                None if !tax_code.trim().is_empty() => return Err(format!("Tax code {} does not exist", tax_code.trim())),
                None => parts.push(Part::plain(gain, -proceeds)),
            }
            // The proceeds are in the company's currency.
            if !self.bank_currency(bank).is_empty() {
                return Err(format!("Bank account {} is in {}: the proceeds of an asset are paid into an account in {}", self.bank_account(bank).label(), self.bank_currency(bank), self.company_currency()));
            }
            parts.push(Part::plain(self.bank_ledger(bank)?, gross));
        }
        let je = self.post_parts(&date, &format!("Disposal of {} {}", a.code, a.name), ASSET_SOURCE, &a.code, parts)?;
        let mut note = String::new();
        if proceeds > 0.0 {
            // The money in, to be matched with the bank statement.
            let key = self.bank_key(bank)?;
            self.add(Payment {
                date: date.clone(),
                direction: PaymentDirection::Incoming,
                amount: gross,
                method: "Asset sale".into(),
                reference: a.code.clone(),
                kind: PaymentKind::Bank,
                bank_account: key,
                journal_id: je,
                ..Default::default()
            });
            note = format!(", sold for {proceeds:.2} net ({gross:.2} received)");
        }
        if let Some(x) = self.get_mut::<Asset>(id) {
            x.status = AssetStatus::Disposed;
            x.disposed_on = date.clone();
            x.proceeds = proceeds;
            x.disposal_journal_id = je;
        }
        let result = round2(proceeds - book_value);
        let gain = if result >= 0.0 { format!("gain {result:.2}") } else { format!("loss {:.2}", -result) };
        Ok(Outcome::new(format!("{} disposed of on {date}{note}{caught_up}: book value {book_value:.2}, {gain}", a.code), Some(EntityKind::Asset), Some(id)))
    }

    // ───────────────────────── closing checklist ─────────────────────────

    /// What is left to do before fiscal year `year` can be closed.
    pub fn closing_checklist(&self, year: i32) -> Vec<ChecklistItem> {
        let (first, last) = self.fiscal_year(year);
        let within = |d: &str| d >= first.as_str() && d <= last.as_str();
        let item = |label: &str, open: usize, what: &str| ChecklistItem {
            label: label.into(),
            done: open == 0,
            detail: if open == 0 { "Done".into() } else { format!("{open} {what}") },
        };
        let mut out = Vec::new();
        let drafts = self.invoices.iter().filter(|i| i.status == InvoiceStatus::Draft && within(&i.date)).count()
            + self.bills.iter().filter(|b| b.status == InvoiceStatus::Draft && within(&b.date)).count()
            + self.journal_entries.iter().filter(|j| j.status == DocStatus::Draft && within(&j.date)).count();
        out.push(item("Post or delete the drafts of the year", drafts, "draft invoices, bills or journal entries"));
        let unmatched = self.bank_transactions.iter().filter(|t| t.status == BankStatus::Unmatched && t.date.as_str() <= last.as_str()).count();
        out.push(item("Settle every bank statement line", unmatched, "statement lines not matched or booked"));
        let last_period = period_of(&last);
        let depreciation = self
            .assets
            .iter()
            .filter(|a| {
                a.status == AssetStatus::Active
                    && a.purchase_date.as_str() <= last.as_str()
                    && round2(a.cost - a.salvage_value - a.accumulated_depreciation) > 0.004
                    && a.last_depreciation_period.as_str() < last_period.as_str()
            })
            .count();
        out.push(item(&format!("Run the depreciation up to {last_period}"), depreciation, "assets not depreciated up to the year's end"));
        let recurring = self.settings.finance.recurring.iter().filter(|r| r.active && !r.next_date.is_empty() && r.next_date.as_str() <= last.as_str()).count();
        out.push(item("Post the recurring entries", recurring, "recurring entries still due in the year"));
        let deferrals = self
            .invoices
            .iter()
            .flat_map(|i| i.deferrals.iter())
            .filter(|d| d.journal_id.is_none() && d.period.as_str() <= last_period.as_str())
            .count();
        out.push(item("Release the deferred revenue of the year", deferrals, "months of deferred revenue not released (Post recurring entries)"));
        let suspense = self.code_acct(&self.role_code(AccountRole::Suspense)).map(|a| self.account_balance(a, Some(&last))).unwrap_or(0.0);
        out.push(ChecklistItem {
            label: "Clear the suspense account".into(),
            done: money::cents(suspense) == 0,
            detail: if money::cents(suspense) == 0 { "Done".into() } else { format!("{suspense:.2} not yet explained") },
        });
        let vat = self.settings.finance.vat_filed_until.clone();
        out.push(ChecklistItem {
            label: "File the VAT returns of the year".into(),
            done: vat.as_str() >= last.as_str(),
            detail: if vat.is_empty() { "No VAT return marked as filed".into() } else { format!("Filed up to {vat}") },
        });
        if self.settings.finance.lock_per_module {
            let f = &self.settings.finance;
            let done = f.ar_closed_until.as_str() >= last.as_str() && f.ap_closed_until.as_str() >= last.as_str();
            out.push(ChecklistItem {
                label: "Close receivables and payables".into(),
                done,
                detail: format!("Receivables closed up to {}, payables up to {}", show_date(&f.ar_closed_until), show_date(&f.ap_closed_until)),
            });
        }
        let year_end = self.year_end(year);
        out.push(ChecklistItem {
            label: format!("Close fiscal year {year} ({first} – {last})"),
            done: year_end.is_some(),
            detail: match year_end {
                Some(_) => format!("Closed; the books are closed up to {}", show_date(&self.settings.books_closed_until)),
                None => "Not yet closed".into(),
            },
        });
        out
    }

    // ───────────────────────── reports ─────────────────────────

    /// The postings of one account in a period, with the running balance.
    pub fn general_ledger(&self, account_id: Id, from: &str, to: &str) -> GeneralLedger {
        let Some(account) = self.get::<Account>(account_id) else { return GeneralLedger::default() };
        let natural = |d: f64, c: f64| match account.kind {
            AccountKind::Asset | AccountKind::Expense => d - c,
            _ => c - d,
        };
        let opening = if from.is_empty() { 0.0 } else { self.account_balance(account_id, Some(&add_days(from, -1))) };
        let codes: HashMap<Id, &str> = self.accounts.iter().map(|a| (a.id, a.code.as_str())).collect();
        let mut entries: Vec<&JournalEntry> = self
            .journal_entries
            .iter()
            .filter(|j| j.counts() && (from.is_empty() || j.date.as_str() >= from) && (to.is_empty() || j.date.as_str() <= to))
            .filter(|j| j.lines.iter().any(|l| l.account_id == Some(account_id)))
            .collect();
        entries.sort_by(|a, b| (a.date.as_str(), a.id).cmp(&(b.date.as_str(), b.id)));
        let mut balance = money::Total::default();
        balance.push(opening);
        let (mut debit, mut credit) = (money::Total::default(), money::Total::default());
        let mut rows = Vec::new();
        for je in entries {
            let mut others: Vec<&str> = je.lines.iter().filter(|l| l.account_id != Some(account_id)).filter_map(|l| l.account_id.and_then(|a| codes.get(&a).copied())).collect();
            others.sort_unstable();
            others.dedup();
            let contra = if others.len() > 3 { format!("{} …", others[..3].join(", ")) } else { others.join(", ") };
            for l in je.lines.iter().filter(|l| l.account_id == Some(account_id)) {
                balance.push(natural(l.debit, l.credit));
                debit.push(l.debit);
                credit.push(l.credit);
                rows.push(GlRow {
                    je_id: je.id,
                    date: je.date.clone(),
                    number: je.number.clone(),
                    source: je.source.clone(),
                    reference: je.reference.clone(),
                    text: if l.description.trim().is_empty() { je.memo.clone() } else { l.description.clone() },
                    contra: contra.clone(),
                    debit: l.debit,
                    credit: l.credit,
                    balance: round2(balance.value()),
                });
            }
        }
        GeneralLedger {
            account: format!("{} {}", account.code, account.name),
            opening: round2(opening),
            rows,
            debit: round2(debit.value()),
            credit: round2(credit.value()),
            closing: round2(balance.value()),
        }
    }

    /// The journal: every entry that counts in the books, in a period.
    pub fn journal_list(&self, from: &str, to: &str) -> Vec<&JournalEntry> {
        let mut list: Vec<&JournalEntry> = self
            .journal_entries
            .iter()
            .filter(|j| j.counts() && (from.is_empty() || j.date.as_str() >= from) && (to.is_empty() || j.date.as_str() <= to))
            .collect();
        list.sort_by(|a, b| (a.date.as_str(), a.id).cmp(&(b.date.as_str(), b.id)));
        list
    }

    /// The movements of a customer (`customer`) or vendor: date, document,
    /// text, due date, charge, payment.
    fn partner_movements(&self, customer: bool, id: Id) -> Vec<PartnerLine> {
        let mut out = Vec::new();
        let mv = |date: &str, document: &str, text: String, due: &str, charge: f64, payment: f64| PartnerLine {
            date: date.to_string(),
            document: document.to_string(),
            text,
            due: due.to_string(),
            charge: round2(charge),
            payment: round2(payment),
            balance: 0.0,
        };
        let kind_text = |p: &Payment| match p.kind {
            PaymentKind::Bank => "Payment",
            PaymentKind::Discount => "Early-payment discount",
            PaymentKind::WriteOff => "Written off",
            PaymentKind::Credit => "Credit used",
        };
        // In the company's currency: a payment of a document in another
        // currency at the value it took off the books (its amount in the
        // document's currency in the text); money on account in another
        // currency at what it was booked at.
        let value = |p: &Payment| if p.currency.is_empty() { p.amount } else if money::cents(p.settled_company) != 0 { p.settled_company } else { p.amount_company };
        let text = |t: String, p: &Payment| if p.currency.is_empty() { t } else { format!("{t} ({:.2} {})", p.amount, p.currency) };
        if customer {
            for i in self.invoices.iter().filter(|i| i.customer_id == Some(id) && i.status != InvoiceStatus::Draft) {
                let total = i.total_company();
                out.push(mv(&i.date, &i.number, "Invoice".into(), &i.due_date, total, 0.0));
                if i.status == InvoiceStatus::Cancelled && !i.credit_note.is_empty() {
                    out.push(mv(&i.credit_note_date, &i.credit_note, format!("Credit note cancelling {}", i.number), "", 0.0, total));
                }
                // Credit notes of returns set against the invoice.
                let by_payments = money::sum(self.payments.iter().filter(|p| p.invoice_id == Some(i.id) && p.settles()).map(value));
                let other = round2(if i.at_rate() { i.paid_company } else { i.paid } - by_payments);
                if other > 0.004 {
                    out.push(mv(&i.date, &i.number, "Credit notes set against the invoice".into(), "", 0.0, other));
                }
            }
            let mine = |p: &Payment| {
                p.customer_id == Some(id) || p.invoice_id.and_then(|i| self.get::<Invoice>(i)).is_some_and(|i| i.customer_id == Some(id))
            };
            for p in self.payments.iter().filter(|p| mine(p)) {
                match (p.reverses_payment, p.invoice_id, p.kind) {
                    // Moving credit onto an invoice changes nothing owed.
                    (None, Some(_), PaymentKind::Credit) => {}
                    (None, Some(i), _) => {
                        let n = self.get::<Invoice>(i).map(|i| i.number.clone()).unwrap_or_default();
                        out.push(mv(&p.date, &p.number, text(format!("{} for {n}", kind_text(p)), p), "", 0.0, value(p)));
                    }
                    (None, None, _) if p.direction == PaymentDirection::Incoming => out.push(mv(&p.date, &p.number, text("Payment on account".into(), p), "", 0.0, value(p))),
                    (None, None, _) => out.push(mv(&p.date, &p.number, "Refund".into(), "", p.amount, 0.0)),
                    (Some(_), _, _) => out.push(mv(&p.date, &p.number, text(format!("Reversal of payment {}", p.reference), p), "", value(p), 0.0)),
                }
            }
        } else {
            for b in self.bills.iter().filter(|b| b.vendor_id == Some(id) && b.status != InvoiceStatus::Draft) {
                let total = b.total_company();
                if b.credit_note {
                    out.push(mv(&b.date, &b.number, "Vendor credit note".into(), "", 0.0, total));
                    if b.status == InvoiceStatus::Cancelled {
                        out.push(mv(&b.date, &b.number, "Credit note cancelled".into(), "", total, 0.0));
                    }
                    continue;
                }
                out.push(mv(&b.date, &b.number, if b.vendor_reference.is_empty() { "Bill".into() } else { format!("Bill {}", b.vendor_reference) }, &b.due_date, total, 0.0));
                if b.status == InvoiceStatus::Cancelled {
                    out.push(mv(&b.date, &b.number, "Bill cancelled".into(), "", 0.0, total));
                }
                // Vendor credits set against the bill were already counted as credit notes.
                if b.credited > 0.004 && b.at_rate() {
                    // In another currency: in the company's, what the credit took
                    // off (its booked value) against what it settled of the
                    // bill (the bill's booked value); the difference is the
                    // exchange gain or loss of setting it against the bill.
                    let (credit_value, bill_value) = self.credit_values_on_bill(b);
                    let what = format!("Vendor credit set against the bill ({:.2} {})", b.credited, b.currency.trim().to_uppercase());
                    out.push(mv(&b.date, &b.number, what, "", credit_value, bill_value));
                } else if b.credited > 0.004 {
                    out.push(mv(&b.date, &b.number, "Vendor credit set against the bill".into(), "", b.credited, b.credited));
                }
            }
            let mine = |p: &Payment| p.vendor_id == Some(id) || p.bill_id.and_then(|b| self.get::<Bill>(b)).is_some_and(|b| b.vendor_id == Some(id));
            for p in self.payments.iter().filter(|p| mine(p)) {
                let doc = p.bill_id.and_then(|b| self.get::<Bill>(b));
                match (p.reverses_payment, doc) {
                    (Some(_), _) => out.push(mv(&p.date, &p.number, text(format!("Reversal of payment {}", p.reference), p), "", value(p), 0.0)),
                    // A credit note's money paid back by the vendor.
                    (None, Some(b)) if b.credit_note => out.push(mv(&p.date, &p.number, text(format!("Refund of credit note {}", b.number), p), "", value(p), 0.0)),
                    (None, Some(b)) => out.push(mv(&p.date, &p.number, text(format!("{} for {}", kind_text(p), b.number), p), "", 0.0, value(p))),
                    // Money the vendor paid back for a credit note (its number is the reference).
                    (None, None) if p.direction == PaymentDirection::Incoming => {
                        out.push(mv(&p.date, &p.number, text(format!("Refund of credit note {}", p.reference), p), "", value(p), 0.0))
                    }
                    (None, None) => out.push(mv(&p.date, &p.number, "Payment".into(), "", 0.0, p.amount)),
                }
            }
        }
        out.sort_by(|a, b| a.date.cmp(&b.date));
        out
    }

    /// A statement of account of a customer or vendor for a period.
    pub fn partner_statement(&self, customer: bool, id: Id, from: &str, to: &str) -> PartnerStatement {
        let (partner, address) = if customer {
            self.get::<Customer>(id).map(|c| (c.name.clone(), [c.address.as_str(), c.city.as_str(), c.country.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", "))).unwrap_or_default()
        } else {
            self.get::<Vendor>(id).map(|v| (v.name.clone(), [v.address.as_str(), v.city.as_str(), v.country.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", "))).unwrap_or_default()
        };
        let mut opening = money::Total::default();
        let mut balance = money::Total::default();
        let mut lines = Vec::new();
        for m in self.partner_movements(customer, id) {
            if !from.is_empty() && m.date.as_str() < from {
                opening.push(m.charge);
                opening.push(-m.payment);
                balance.push(m.charge);
                balance.push(-m.payment);
                continue;
            }
            if !to.is_empty() && m.date.as_str() > to {
                continue;
            }
            balance.push(m.charge);
            balance.push(-m.payment);
            lines.push(PartnerLine { balance: round2(balance.value()), ..m });
        }
        let open_items = if customer {
            self.invoices.iter().filter(|i| i.customer_id == Some(id) && i.open_amount() > 0.0).map(|i| (i.number.clone(), i.due_date.clone(), i.open_company())).collect()
        } else {
            self.bills.iter().filter(|b| b.vendor_id == Some(id) && !b.credit_note && b.open_amount() > 0.0).map(|b| (b.number.clone(), b.due_date.clone(), b.open_company())).collect()
        };
        PartnerStatement {
            customer,
            partner,
            address,
            from: from.to_string(),
            to: to.to_string(),
            opening: round2(opening.value()),
            lines,
            closing: round2(balance.value()),
            open_items,
        }
    }

    /// The cash flow statement of a period, worked out from the change of
    /// every balance sheet account (indirect method).
    pub fn cash_flow(&self, from: &str, to: &str) -> CashFlow {
        let banks = self.bank_ledger_ids();
        let mut fixed: Vec<String> = vec![self.role_code(AccountRole::FixedAssets)];
        let mut depreciation: Vec<String> = vec![self.role_code(AccountRole::AccumulatedDepreciation)];
        for c in &self.settings.finance.asset_classes {
            let (a, d, _) = self.asset_class_codes(&c.code);
            fixed.push(a);
            depreciation.push(d);
        }
        let tb = self.trial_balance(Some(from), Some(to));
        let mut profit = money::Total::default();
        let (mut operating, mut investing, mut financing) = (Vec::new(), Vec::new(), Vec::new());
        for r in &tb {
            match r.kind {
                AccountKind::Income => profit.push(r.balance()),
                AccountKind::Expense => profit.push(-r.balance()),
                _ if banks.contains(&r.account_id) => {}
                kind => {
                    // Less on an asset, more on a liability or equity: money in.
                    let effect = round2(r.credit - r.debit);
                    if money::cents(effect) == 0 {
                        continue;
                    }
                    let label = format!("{} {}", r.code, r.name);
                    if fixed.contains(&r.code) {
                        investing.push((label, effect));
                    } else if kind == AccountKind::Equity {
                        financing.push((label, effect));
                    } else if depreciation.contains(&r.code) {
                        operating.push((format!("Depreciation ({label})"), effect));
                    } else {
                        operating.push((label, effect));
                    }
                }
            }
        }
        let profit = round2(profit.value());
        let total = |v: &[(String, f64)]| round2(v.iter().map(|x| x.1).sum_exact());
        let (ot, it, ft) = (round2(profit + total(&operating)), total(&investing), total(&financing));
        let cash_at = |d: Option<&str>| money::sum(banks.iter().map(|a| self.account_balance(*a, d)));
        let opening_cash = round2(cash_at(Some(&add_days(from, -1))));
        let closing_cash = round2(cash_at(Some(to)));
        CashFlow {
            from: from.to_string(),
            to: to.to_string(),
            profit,
            operating,
            operating_total: ot,
            investing,
            investing_total: it,
            financing,
            financing_total: ft,
            change: round2(ot + it + ft),
            opening_cash,
            closing_cash,
        }
    }

    // ───────────────────────── exports ─────────────────────────

    /// The account number of a customer or vendor in the bookings export
    /// (sub-ledgers): its number when that is a number in the range, else
    /// the start of the range plus its id.
    pub fn subledger_number(&self, customer: bool, id: Id) -> String {
        let f = &self.settings.finance;
        let start = if customer { f.customer_account_start } else { f.vendor_account_start };
        let number = if customer { self.get::<Customer>(id).map(|c| c.number.clone()) } else { self.get::<Vendor>(id).map(|v| v.number.clone()) }.unwrap_or_default();
        match number.trim().parse::<u64>() {
            Ok(n) if n >= u64::from(start) => n.to_string(),
            _ => (u64::from(start) + id).to_string(),
        }
    }

    /// Which customer or vendor an entry is for, from its reference.
    fn partners_by_reference(&self) -> HashMap<String, (bool, Id)> {
        let mut map = HashMap::new();
        for i in &self.invoices {
            if let Some(c) = i.customer_id {
                map.insert(i.number.clone(), (true, c));
                if !i.credit_note.is_empty() {
                    map.insert(i.credit_note.clone(), (true, c));
                }
            }
        }
        // Credit notes of customer returns post to receivables too.
        for r in &self.return_orders {
            if let Some(c) = r.customer_id.or_else(|| r.invoice_id.and_then(|i| self.get::<Invoice>(i)).and_then(|i| i.customer_id)) {
                map.insert(r.credit_number.clone(), (true, c));
            }
        }
        for b in &self.bills {
            if let Some(v) = b.vendor_id {
                map.insert(b.number.clone(), (false, v));
            }
        }
        for p in &self.payments {
            let partner = match (p.invoice_id, p.bill_id) {
                (Some(i), _) => self.get::<Invoice>(i).and_then(|i| i.customer_id).map(|c| (true, c)),
                (None, Some(b)) => self.get::<Bill>(b).and_then(|b| b.vendor_id).map(|v| (false, v)),
                _ => p.customer_id.map(|c| (true, c)).or(p.vendor_id.map(|v| (false, v))),
            };
            if let Some(x) = partner {
                map.insert(p.number.clone(), x);
            }
        }
        map.remove("");
        map
    }

    /// The bookings of a period for the tax adviser's accounting software:
    /// a CSV file in a layout widely used in Germany (`;` between fields,
    /// decimal comma). Each line is an amount with its side (S = debit,
    /// H = credit), the account, the contra account, the tax code, the
    /// document date, number and text and the cost center. Receivables and
    /// payables are given as the accounts of the customers and vendors.
    /// Year-end closing entries are left out (the adviser closes the year).
    pub fn bookings_export(&self, from: &str, to: &str) -> String {
        let f = &self.settings.finance;
        let receivables = self.acct("1100").ok();
        let payables = self.acct("2000").ok();
        let partners = self.partners_by_reference();
        let codes: HashMap<Id, &str> = self.accounts.iter().map(|a| (a.id, a.code.as_str())).collect();
        let centers: HashMap<Id, &str> = self.cost_centers.iter().map(|c| (c.id, c.code.as_str())).collect();
        let account_length = self.accounts.iter().map(|a| a.code.len()).max().unwrap_or(4);
        let (fy_start, _) = self.fiscal_year(self.fiscal_year_of(from));
        let mut out = String::new();
        out.push_str(&format!(
            "Bookings export;JERP;Adviser;{};Client;{};Fiscal year start;{};Account length;{account_length};From;{};To;{};Currency;{}\r\n",
            cell(&f.adviser_number),
            cell(&f.client_number),
            fy_start.replace('-', ""),
            from.replace('-', ""),
            to.replace('-', ""),
            cell(&self.settings.currency)
        ));
        out.push_str("Amount;D/C;Currency;Account;Contra account;Tax code;Document date;Document number;Text;Cost center;Posting date;Entry\r\n");
        for je in self.journal_list(from, to).into_iter().filter(|j| j.source != YEAR_END_SOURCE) {
            let lines: Vec<&JournalLine> = je.lines.iter().filter(|l| l.account_id.is_some() && (l.debit != 0.0 || l.credit != 0.0)).collect();
            // Every line against the largest one: balanced and exact.
            let Some(main) = lines.iter().enumerate().max_by(|a, b| (a.1.debit + a.1.credit).total_cmp(&(b.1.debit + b.1.credit))).map(|(k, _)| k) else { continue };
            let partner = partners.get(&je.reference);
            let code_of = |l: &JournalLine| -> String {
                let a = l.account_id;
                match partner {
                    Some((true, c)) if a == receivables => self.subledger_number(true, *c),
                    Some((false, v)) if a == payables => self.subledger_number(false, *v),
                    _ => a.and_then(|a| codes.get(&a)).map(|c| c.to_string()).unwrap_or_default(),
                }
            };
            let contra = code_of(lines[main]);
            let date = parse_date(&je.date).map(|d| d.format("%d%m").to_string()).unwrap_or_default();
            for (k, l) in lines.iter().enumerate() {
                if k == main {
                    continue;
                }
                let (amount, side) = if l.debit != 0.0 { (l.debit - l.credit, "S") } else { (l.credit, "H") };
                let (amount, side) = if amount < 0.0 { (-amount, if side == "S" { "H" } else { "S" }) } else { (amount, side) };
                let text = if l.description.trim().is_empty() { je.memo.as_str() } else { l.description.as_str() };
                let number = if je.reference.is_empty() { je.number.as_str() } else { je.reference.as_str() };
                out.push_str(&format!(
                    "{};{side};{};{};{contra};{};{date};{};{};{};{};{}\r\n",
                    comma(amount),
                    cell(&self.settings.currency),
                    cell(&code_of(l)),
                    cell(l.tax.as_ref().map(|t| t.code.as_str()).unwrap_or("")),
                    cell(&number.chars().take(36).collect::<String>()),
                    cell(&text.chars().take(60).collect::<String>()),
                    cell(l.cost_center_id.and_then(|c| centers.get(&c)).copied().unwrap_or("")),
                    german_date(&je.date),
                    cell(&je.number)
                ));
            }
        }
        out
    }

    /// The data export for tax auditors: the journal of a period and the
    /// master data as CSV files (`;`, decimal comma, dates as DD.MM.YYYY),
    /// with `index.xml` describing every file and column.
    pub fn data_export(&self, from: &str, to: &str) -> Vec<ExportFile> {
        // (file, description, columns as (name, kind: "text" | "number" | "date"), rows)
        type Table = (&'static str, &'static str, Vec<(&'static str, &'static str)>, Vec<Vec<String>>);
        let codes: HashMap<Id, (&str, &str)> = self.accounts.iter().map(|a| (a.id, (a.code.as_str(), a.name.as_str()))).collect();
        let centers: HashMap<Id, &str> = self.cost_centers.iter().map(|c| (c.id, c.code.as_str())).collect();
        let mut journal = Vec::new();
        for je in self.journal_list(from, to) {
            for (k, l) in je.lines.iter().enumerate() {
                let (code, name) = l.account_id.and_then(|a| codes.get(&a).copied()).unwrap_or(("", ""));
                journal.push(vec![
                    je.number.clone(),
                    german_date(&je.date),
                    je.source.clone(),
                    je.reference.clone(),
                    je.memo.clone(),
                    (k + 1).to_string(),
                    code.to_string(),
                    name.to_string(),
                    l.description.clone(),
                    comma(l.debit),
                    comma(l.credit),
                    l.tax.as_ref().map(|t| t.code.clone()).unwrap_or_default(),
                    l.cost_center_id.and_then(|c| centers.get(&c)).map(|c| c.to_string()).unwrap_or_default(),
                    je.reversed_by.and_then(|r| self.get::<JournalEntry>(r)).map(|r| r.number.clone()).unwrap_or_default(),
                ]);
            }
        }
        let accounts = self.accounts.iter().map(|a| vec![a.code.clone(), a.name.clone(), a.kind.to_string(), a.description.clone()]).collect();
        let customers = self
            .customers
            .iter()
            .map(|c| vec![self.subledger_number(true, c.id), c.number.clone(), c.name.clone(), c.address.clone(), c.city.clone(), c.country.clone(), c.tax_id.clone()])
            .collect();
        let vendors = self
            .vendors
            .iter()
            .map(|v| vec![self.subledger_number(false, v.id), v.number.clone(), v.name.clone(), v.address.clone(), v.city.clone(), v.country.clone(), v.tax_id.clone()])
            .collect();
        let in_range = |d: &str| (from.is_empty() || d >= from) && (to.is_empty() || d <= to);
        let invoices = self
            .invoices
            .iter()
            .filter(|i| i.status != InvoiceStatus::Draft && in_range(&i.date))
            .map(|i| {
                let (net, tax, total) = totals(&i.lines);
                let c = i.customer_id.and_then(|c| self.get::<Customer>(c)).map(|c| c.name.clone()).unwrap_or_default();
                vec![i.number.clone(), german_date(&i.date), german_date(&i.due_date), c, comma(net), comma(tax), comma(total), comma(i.paid), i.status.to_string(), i.credit_note.clone()]
            })
            .collect();
        let bills = self
            .bills
            .iter()
            .filter(|b| b.status != InvoiceStatus::Draft && in_range(&b.date))
            .map(|b| {
                let (net, tax, total) = totals(&b.lines);
                let v = b.vendor_id.and_then(|v| self.get::<Vendor>(v)).map(|v| v.name.clone()).unwrap_or_default();
                vec![b.number.clone(), b.vendor_reference.clone(), german_date(&b.vendor_invoice_date), german_date(&b.date), german_date(&b.due_date), v, comma(net), comma(tax), comma(total), comma(b.paid), b.status.to_string()]
            })
            .collect();
        let payments = self
            .payments
            .iter()
            .filter(|p| in_range(&p.date))
            .map(|p| {
                let doc = p
                    .invoice_id
                    .and_then(|i| self.get::<Invoice>(i))
                    .map(|i| i.number.clone())
                    .or_else(|| p.bill_id.and_then(|b| self.get::<Bill>(b)).map(|b| b.number.clone()))
                    .unwrap_or_default();
                vec![p.number.clone(), german_date(&p.date), p.direction.to_string(), comma(p.amount), p.kind.to_string(), self.bank_account(&p.bank_account).code, doc, p.reference.clone()]
            })
            .collect();
        let tables: Vec<Table> = vec![
            (
                "journal.csv",
                "Journal: every line of every entry that counts in the books",
                vec![
                    ("Entry", "text"),
                    ("Date", "date"),
                    ("Source", "text"),
                    ("Reference", "text"),
                    ("Memo", "text"),
                    ("Line", "number0"),
                    ("Account", "text"),
                    ("Account name", "text"),
                    ("Line text", "text"),
                    ("Debit", "number"),
                    ("Credit", "number"),
                    ("Tax code", "text"),
                    ("Cost center", "text"),
                    ("Reversed by", "text"),
                ],
                journal,
            ),
            ("accounts.csv", "Chart of accounts", vec![("Account", "text"), ("Name", "text"), ("Type", "text"), ("Description", "text")], accounts),
            (
                "customers.csv",
                "Customers",
                vec![("Account", "text"), ("Customer number", "text"), ("Name", "text"), ("Address", "text"), ("City", "text"), ("Country", "text"), ("VAT ID", "text")],
                customers,
            ),
            (
                "vendors.csv",
                "Vendors",
                vec![("Account", "text"), ("Vendor number", "text"), ("Name", "text"), ("Address", "text"), ("City", "text"), ("Country", "text"), ("VAT ID", "text")],
                vendors,
            ),
            (
                "invoices.csv",
                "Customer invoices",
                vec![
                    ("Number", "text"),
                    ("Date", "date"),
                    ("Due", "date"),
                    ("Customer", "text"),
                    ("Net", "number"),
                    ("VAT", "number"),
                    ("Total", "number"),
                    ("Paid", "number"),
                    ("Status", "text"),
                    ("Credit note", "text"),
                ],
                invoices,
            ),
            (
                "bills.csv",
                "Vendor bills",
                vec![
                    ("Number", "text"),
                    ("Vendor's number", "text"),
                    ("Vendor's date", "date"),
                    ("Posting date", "date"),
                    ("Due", "date"),
                    ("Vendor", "text"),
                    ("Net", "number"),
                    ("VAT", "number"),
                    ("Total", "number"),
                    ("Paid", "number"),
                    ("Status", "text"),
                ],
                bills,
            ),
            (
                "payments.csv",
                "Payments",
                vec![
                    ("Number", "text"),
                    ("Date", "date"),
                    ("Direction", "text"),
                    ("Amount", "number"),
                    ("Kind", "text"),
                    ("Bank account", "text"),
                    ("Document", "text"),
                    ("Reference", "text"),
                ],
                payments,
            ),
        ];
        let mut files = Vec::new();
        let mut index = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<DataSet>\r\n<Version>1.0</Version>\r\n<DataSupplier>\r\n");
        index.push_str(&format!("<Name>{}</Name>\r\n<Location>{}</Location>\r\n<Comment>Data export {} – {}</Comment>\r\n</DataSupplier>\r\n<Media>\r\n<Name>Data export</Name>\r\n", xml(&self.settings.company_name), xml(&[self.settings.address.as_str(), self.settings.city.as_str(), self.settings.country.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ")), xml(from), xml(to)));
        for (name, description, columns, rows) in tables {
            let mut content = columns.iter().map(|c| cell(c.0)).collect::<Vec<_>>().join(";");
            content.push_str("\r\n");
            for r in &rows {
                content.push_str(&r.iter().map(|x| cell(x)).collect::<Vec<_>>().join(";"));
                content.push_str("\r\n");
            }
            index.push_str(&format!(
                "<Table>\r\n<URL>{name}</URL>\r\n<Name>{}</Name>\r\n<Description>{}</Description>\r\n<DecimalSymbol>,</DecimalSymbol>\r\n<DigitGroupingSymbol>.</DigitGroupingSymbol>\r\n<SkipNumBytes>0</SkipNumBytes>\r\n<VariableLength>\r\n<ColumnDelimiter>;</ColumnDelimiter>\r\n<RecordDelimiter>&#13;&#10;</RecordDelimiter>\r\n<TextEncapsulator>\"</TextEncapsulator>\r\n",
                xml(name.trim_end_matches(".csv")),
                xml(description)
            ));
            for (column, kind) in &columns {
                let kind = match *kind {
                    "number" => "<Numeric><Accuracy>2</Accuracy></Numeric>",
                    "number0" => "<Numeric/>",
                    "date" => "<Date><Format>DD.MM.YYYY</Format></Date>",
                    _ => "<AlphaNumeric/>",
                };
                index.push_str(&format!("<VariableColumn>\r\n<Name>{}</Name>\r\n{kind}\r\n</VariableColumn>\r\n", xml(column)));
            }
            index.push_str("</VariableLength>\r\n</Table>\r\n");
            files.push(ExportFile { name: name.to_string(), content });
        }
        index.push_str("</Media>\r\n</DataSet>\r\n");
        files.insert(0, ExportFile { name: "index.xml".into(), content: index });
        files
    }
}

/// A date for a message: the date, or "not set".
fn show_date(d: &str) -> String {
    if d.is_empty() {
        "not set".into()
    } else {
        d.to_string()
    }
}

/// Text in XML.
fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_of_a_service_period() {
        assert_eq!(months_between("2026-11-15", "2027-02-10"), vec!["2026-11", "2026-12", "2027-01", "2027-02"]);
        assert!(months_between("2026-11-15", "").is_empty());
        assert!(months_between("2026-11-15", "2026-10-01").is_empty());
    }

    #[test]
    fn csv_cells_are_quoted_when_needed() {
        assert_eq!(cell("a;b"), "\"a;b\"");
        assert_eq!(cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(comma(1234.5), "1234,50");
        assert_eq!(german_date("2026-12-31"), "31.12.2026");
    }
}
