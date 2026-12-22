//! Central validation: rules every write must pass.
//!
//! [`Database::execute_undoable`] validates after every command (form saves,
//! workflows, background jobs alike) what the command changed, and after an
//! import or reset all of the data ([`Database::validate_changes`]). If anything fails, the command is taken back as
//! a whole and the error is shown. Nothing invalid is ever stored.
//!
//! * **Fields** of new and changed records (only the values that changed, so
//!   old data never blocks unrelated work): real calendar dates, finite
//!   numbers within a sane range, references to records that exist, dates in
//!   order (an end not before its start, a due date not before the document).
//! * **Posted documents** are never changed or removed.
//! * **Business rules** touched by the change: balanced journal entries,
//!   payments within the document's value, one payslip per employee and
//!   month, no overlapping approved leave, depreciation within the
//!   depreciable value, returns within what was sold.
//!
//! The cost follows what changed: a command that changes the data in place
//! brings the journal of what it changed (see [`crate::table`]), and only
//! those records are looked at.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::db::Database;
use crate::hiring::MAX_RETENTION_MONTHS;
use crate::model::*;
use crate::money::cents;
use crate::records::{with_type, Hooks, Record};
use crate::store::kinds;
use crate::table::{Journal, View};
use crate::util::*;

/// Largest amount or quantity accepted (guards against typos and overflow).
const MAX_NUMBER: f64 = 1e12;
/// At most this many problems are listed in one error.
const MAX_LISTED: usize = 5;
/// Quantities are equal within this.
pub(crate) const QTY_EPS: f64 = 1e-6;

/// Records added, changed or removed by a command, per kind.
#[derive(Default)]
struct Changes {
    /// Added or changed (present now).
    changed: HashMap<EntityKind, Vec<Id>>,
    /// Those of `changed` that were not there before.
    added: HashSet<(EntityKind, Id)>,
    /// Present before, gone now.
    removed: HashMap<EntityKind, Vec<Id>>,
}

impl Changes {
    fn changed(&self, k: EntityKind) -> &[Id] {
        self.changed.get(&k).map_or(&[], Vec::as_slice)
    }
    fn removed(&self, k: EntityKind) -> &[Id] {
        self.removed.get(&k).map_or(&[], Vec::as_slice)
    }
}

impl Database {
    /// Check what differs from `before` and the rules it affects. Returns the
    /// problems found as one message.
    pub fn validate_changes(&self, before: &Database) -> Result<(), String> {
        self.validate(&View::all(before, self))
    }

    /// Like [`validate_changes`](Self::validate_changes), from the journal
    /// of a command that changed the data in place.
    pub(crate) fn validate_since(&self, journal: &Journal) -> Result<(), String> {
        self.validate(&View::changed(journal, self))
    }

    fn validate(&self, before: &View) -> Result<(), String> {
        let mut changes = Changes::default();
        let mut problems = Vec::new();
        let mut known = Known::default();
        for kind in kinds() {
            with_type!(kind, T => self.diff::<T>(before, &mut changes, &mut problems, &mut known));
        }
        if self.settings != *before.settings() {
            let (new, old) = (serde_json::to_value(&self.settings), serde_json::to_value(before.settings()));
            if let (Ok(new), Ok(old)) = (new, old) {
                let mut found = Vec::new();
                self.check_value(&new, Some(&old), &mut known, &mut found);
                problems.extend(found.into_iter().map(|p| format!("Company settings: {p}")));
            }
            problems.extend(check_settings(&self.settings));
        }
        if problems.is_empty() {
            problems = self.check_posted(before, &changes);
        }
        if problems.is_empty() {
            problems = self.check_rules(&changes);
        }
        if problems.is_empty() {
            return Ok(());
        }
        let more = problems.len().saturating_sub(MAX_LISTED);
        let mut msg = problems.into_iter().take(MAX_LISTED).collect::<Vec<_>>().join("; ");
        if more > 0 {
            msg.push_str(&format!(" (and {more} more)"));
        }
        Err(msg)
    }

    /// Find the records of one kind that differ from `before`, and check their
    /// fields.
    fn diff<T: Record>(&self, before: &View, changes: &mut Changes, problems: &mut Vec<String>, known: &mut Known) {
        let new = T::coll(self);
        let diff = before.diff::<T>();
        for (i, o) in diff.changed {
            let r = &new[i];
            if o == Some(r) {
                continue;
            }
            changes.changed.entry(T::KIND).or_default().push(r.id());
            if o.is_none() {
                changes.added.insert((T::KIND, r.id()));
            }
            if problems.len() < MAX_LISTED {
                let mut found = Vec::new();
                let v = serde_json::to_value(r).unwrap_or(Value::Null);
                // A NaN or infinite number is written as null and cannot be read back.
                if T::deserialize(&v).is_err() {
                    found.push("a number is not a valid number".to_string());
                }
                let ov = o.and_then(|o| serde_json::to_value(o).ok());
                self.check_value(&v, ov.as_ref(), known, &mut found);
                crate::custom_fields::check_stored(self, T::KIND, r.custom(), o.and_then(|o| o.custom()), &mut found);
                problems.extend(found.into_iter().map(|p| format!("{}: {p}", describe(T::KIND, &r.title()))));
            }
        }
        if !diff.removed.is_empty() {
            changes.removed.entry(T::KIND).or_default().extend(diff.removed);
        }
    }

    /// Field checks of one record (as JSON), its lines included. Values equal
    /// to the old version (`old`) are not checked again.
    fn check_value(&self, v: &Value, old: Option<&Value>, known: &mut Known, out: &mut Vec<String>) {
        let Value::Object(map) = v else { return };
        let was = |k: &str| old.and_then(|o| o.get(k));
        for (key, value) in map {
            if was(key) == Some(value) {
                continue;
            }
            match value {
                Value::String(s) if !s.is_empty() && is_date_field(key) && parse_date(s).is_none() => {
                    out.push(format!("'{s}' is not a valid date ({})", label(key)));
                }
                // Business dates are compared as text, so only the plain form is stored.
                Value::String(s) if !s.is_empty() && is_date_field(key) && !is_timestamp_field(key) && !is_canonical_date(s) => {
                    out.push(format!("'{s}' is not a plain date ({}); write it as {}", label(key), canonical_date(s).unwrap_or_default()));
                }
                Value::Number(n) => {
                    let x = n.as_f64().unwrap_or(0.0);
                    if !x.is_finite() || x.abs() > MAX_NUMBER {
                        out.push(format!("{} is out of range", label(key)));
                    } else if let Some(kind) = reference(key) {
                        if !known.exists(self, kind, n.as_u64().unwrap_or(0)) {
                            out.push(format!("{} refers to a {} that does not exist", label(key), humanize_kind(kind)));
                        }
                    }
                }
                Value::Array(items) => {
                    let olds = was(key).and_then(Value::as_array);
                    for (i, item) in items.iter().enumerate() {
                        self.check_value(item, olds.and_then(|o| o.get(i)), known, out);
                    }
                }
                Value::Object(_) => self.check_value(value, was(key), known, out),
                _ => {}
            }
        }
        for (start, end) in [("start_date", "end_date"), ("valid_from", "valid_to"), ("date", "due_date"), ("date", "expected_date")] {
            if was(start) == map.get(start) && was(end) == map.get(end) {
                continue;
            }
            let date = |k| map.get(k).and_then(Value::as_str).and_then(parse_date);
            if let (Some(a), Some(b)) = (date(start), date(end)) {
                if b < a {
                    out.push(format!("{} is before {}", label(end), label(start)));
                }
            }
        }
    }

    /// Posted financial documents are never changed or removed: corrections
    /// go through reversals, credit notes and new entries. Only settlement
    /// fields (amount paid, status, reminders, the reversal link) move on.
    fn check_posted(&self, before: &View, changes: &Changes) -> Vec<String> {
        let mut out = Vec::new();
        fn frozen<T: Record, K: PartialEq>(
            (db, before, changes): (&Database, &View, &Changes),
            posted: impl Fn(&T) -> bool,
            content: impl Fn(&T) -> K,
            what: &str,
            out: &mut Vec<String>,
        ) {
            for &id in changes.changed(T::KIND).iter().chain(changes.removed(T::KIND)) {
                // Looking for a new record in the old list would go through all of it.
                if changes.added.contains(&(T::KIND, id)) {
                    continue;
                }
                let Some(o) = before.get::<T>(id).filter(|o| posted(o)) else { continue };
                match db.get::<T>(id) {
                    None => out.push(format!("{what} {} is posted and cannot be deleted; reverse it instead", o.title())),
                    Some(n) if content(n) != content(o) => {
                        out.push(format!("{what} {} is posted and cannot be changed; reverse it and enter a correction", o.title()))
                    }
                    _ => {}
                }
            }
        }
        let ctx = (self, before, changes);
        let posted_doc = |s: InvoiceStatus| s != InvoiceStatus::Draft;
        frozen(ctx, |j: &JournalEntry| j.status != DocStatus::Draft, |j| (j.date.clone(), j.lines.clone()), "Journal entry", &mut out);
        // The partner of a posted document only changes when duplicates are
        // merged: the old partner is then gone and the document moves to the
        // one kept.
        frozen(ctx, |i: &Invoice| posted_doc(i.status), |i| (i.date.clone(), i.lines.clone()), "Invoice", &mut out);
        frozen(ctx, |b: &Bill| posted_doc(b.status), |b| (b.date.clone(), b.lines.clone()), "Bill", &mut out);
        for &id in changes.changed(EntityKind::Invoice) {
            if changes.added.contains(&(EntityKind::Invoice, id)) {
                continue;
            }
            let (Some(o), Some(n)) = (before.get::<Invoice>(id), self.get::<Invoice>(id)) else { continue };
            if posted_doc(o.status) && n.customer_id != o.customer_id && o.customer_id.and_then(|c| self.get::<Customer>(c)).is_some() {
                out.push(format!("Invoice {} is posted and cannot be changed; reverse it and enter a correction", o.title()));
            }
        }
        for &id in changes.changed(EntityKind::Bill) {
            if changes.added.contains(&(EntityKind::Bill, id)) {
                continue;
            }
            let (Some(o), Some(n)) = (before.get::<Bill>(id), self.get::<Bill>(id)) else { continue };
            if posted_doc(o.status) && n.vendor_id != o.vendor_id && o.vendor_id.and_then(|v| self.get::<Vendor>(v)).is_some() {
                out.push(format!("Bill {} is posted and cannot be changed; reverse it and enter a correction", o.title()));
            }
        }
        // A payment's customer or vendor moves only with a merge, like the
        // documents'. What of an unapplied payment was set against invoices,
        // and the reversal that took it back, are filled in later.
        frozen(
            ctx,
            |_: &Payment| true,
            |p| Payment { customer_id: None, vendor_id: None, applied: 0.0, reversed_by_payment: None, ..p.clone() },
            "Payment",
            &mut out,
        );
        for &id in changes.changed(EntityKind::Payment) {
            if changes.added.contains(&(EntityKind::Payment, id)) {
                continue;
            }
            let (Some(o), Some(n)) = (before.get::<Payment>(id), self.get::<Payment>(id)) else { continue };
            let customer_moved = n.customer_id != o.customer_id && o.customer_id.and_then(|c| self.get::<Customer>(c)).is_some();
            let vendor_moved = n.vendor_id != o.vendor_id && o.vendor_id.and_then(|v| self.get::<Vendor>(v)).is_some();
            if customer_moved || vendor_moved {
                out.push(format!("Payment {} is posted and cannot be changed; reverse it and enter a correction", o.title()));
            }
        }
        // A payroll that is taken back goes with the reversal of its entry.
        let undone = |p: &Payslip| {
            self.get::<Payslip>(p.id).is_none() && p.journal_id.and_then(|j| self.get::<JournalEntry>(j)).is_some_and(|j| j.reversed_by.is_some())
        };
        frozen(ctx, |p: &Payslip| !undone(p), Payslip::clone, "Payslip", &mut out);
        frozen(ctx, |_: &StockMove| true, StockMove::clone, "Stock movement", &mut out);
        // Nothing is posted into a period that was closed before this change,
        // whichever way the entry arrives. A reversal link may still be set.
        if let Some(closed) = before.closed_until() {
            for &id in changes.changed(EntityKind::JournalEntry) {
                let Some(je) = self.get::<JournalEntry>(id).filter(|j| j.status != DocStatus::Draft) else { continue };
                let added = changes.added.contains(&(EntityKind::JournalEntry, id));
                let old = if added { None } else { before.get::<JournalEntry>(id) };
                let posted_now = old.is_none_or(|o| o.status == DocStatus::Draft || o.date != je.date || o.lines != je.lines);
                // The closing of a fiscal year (and taking it back) belongs to its last day.
                let year_end = je.source == crate::ledger::YEAR_END_SOURCE;
                if posted_now && !year_end && parse_date(&je.date).is_some_and(|d| d <= closed) {
                    out.push(format!("Journal entry {}: the books are closed up to {}", je.title(), fmt_iso(closed)));
                }
            }
        }
        out
    }

    /// Business rules affected by the changed records.
    fn check_rules(&self, changes: &Changes) -> Vec<String> {
        use EntityKind as K;
        let mut out = Vec::new();
        let changed = |k: K| changes.changed(k).iter().copied();

        // Somebody must be able to sign in and manage the users.
        if !changes.changed(K::User).is_empty() || !changes.removed(K::User).is_empty() {
            let admin = |u: &User| u.role == Role::Admin && u.active && !u.password_hash.is_empty();
            if !self.users.iter().any(admin) {
                out.push("At least one active administrator with a password must remain".into());
            }
        }
        for je in changed(K::JournalEntry).filter_map(|id| self.get::<JournalEntry>(id)).filter(|j| j.status == DocStatus::Posted) {
            let debit = crate::money::sum(je.lines.iter().map(|l| l.debit));
            let credit = crate::money::sum(je.lines.iter().map(|l| l.credit));
            if je.lines.is_empty() || !same_amount(debit, credit) {
                out.push(format!("Journal entry {}: debits ({debit:.2}) and credits ({credit:.2}) must be equal", je.number));
            }
            if je.lines.iter().any(|l| l.debit < 0.0 || l.credit < 0.0) {
                out.push(format!("Journal entry {}: amounts must not be negative", je.number));
            }
            if je.lines.iter().any(|l| l.account_id.is_none()) {
                out.push(format!("Journal entry {}: every line needs an account", je.number));
            }
        }
        // No goods move in a warehouse while it is being counted.
        out.extend(self.frozen_moves(changed(K::StockMove), |c| changes.added.contains(&(K::StockCount, c))));
        let mut paid_within = |number: &str, paid: f64, total: f64| {
            if cents(paid) < 0 || cents(paid) > cents(total) {
                out.push(format!("{number}: settled amount {paid:.2} must be between 0 and the total {total:.2}"));
            }
        };
        for i in changed(K::Invoice).filter_map(|id| self.get::<Invoice>(id)) {
            paid_within(&i.number, i.paid, i.total());
        }
        for b in changed(K::Bill).filter_map(|id| self.get::<Bill>(id)) {
            paid_within(&b.number, b.paid, b.total());
        }
        for p in changed(K::Payment).filter_map(|id| self.get::<Payment>(id)) {
            if p.amount <= 0.0 {
                out.push(format!("Payment {}: the amount must be greater than zero", p.number));
            }
        }
        if !changes.changed(K::Payslip).is_empty() {
            let slips: HashSet<Id> = changed(K::Payslip).collect();
            for s in self.payslips.iter().filter(|s| slips.contains(&s.id)) {
                if AccountingPeriod::parse(&s.period).map(|p| p.to_string()).as_deref() != Some(s.period.as_str()) {
                    out.push(format!("Payslip {}: the period '{}' must look like 2026-12", s.number, s.period));
                }
            }
            // One per employee and month, however the month is written.
            let mut seen: HashMap<(Option<Id>, Option<AccountingPeriod>), &str> = HashMap::new();
            for s in &self.payslips {
                if let Some(first) = seen.insert((s.employee_id, AccountingPeriod::parse(&s.period)), &s.number) {
                    if slips.contains(&s.id) {
                        out.push(format!("Payslip {}: {first} already pays this employee for {}", s.number, s.period));
                    }
                }
            }
        }
        self.check_leave(changed(K::LeaveRequest), &mut out);
        for a in changed(K::Asset).filter_map(|id| self.get::<Asset>(id)) {
            let depreciable = crate::money::add(a.cost, -a.salvage_value.max(0.0));
            if cents(a.accumulated_depreciation) > cents(depreciable) {
                out.push(format!("Asset {}: depreciation {:.2} exceeds the depreciable value {depreciable:.2}", a.code, a.accumulated_depreciation));
            }
        }
        for c in changed(K::Contract).filter_map(|id| self.get::<Contract>(id)) {
            if !c.billed_until.is_empty() && !c.end_date.is_empty() && c.billed_until > c.end_date {
                out.push(format!("Contract {}: billed until {} beyond its end {}", c.title(), c.billed_until, c.end_date));
            }
        }
        self.check_returns(changed(K::ReturnOrder), &mut out);
        out
    }

    /// Approved leave of the same employee must not overlap.
    fn check_leave(&self, changed: impl Iterator<Item = Id>, out: &mut Vec<String>) {
        let approved = |l: &&LeaveRequest| l.status == Approval::Approved;
        let mine: Vec<&LeaveRequest> = changed.filter_map(|id| self.get::<LeaveRequest>(id)).filter(approved).collect();
        if mine.is_empty() {
            return;
        }
        let mut by_employee: HashMap<Option<Id>, Vec<&LeaveRequest>> = HashMap::new();
        for l in self.leave_requests.iter().filter(approved) {
            by_employee.entry(l.employee_id).or_default().push(l);
        }
        let end = |l: &LeaveRequest| if l.end_date.is_empty() { l.start_date.clone() } else { l.end_date.clone() };
        for l in mine {
            let others = by_employee.get(&l.employee_id).map_or(&[][..], Vec::as_slice);
            if let Some(o) = others.iter().find(|o| o.id != l.id && o.start_date <= end(l) && l.start_date <= end(o)) {
                out.push(format!("Leave {} – {} overlaps approved leave {} – {}", l.start_date, end(l), o.start_date, end(o)));
            }
        }
    }

    /// Returns stay within what their invoice sold.
    fn check_returns(&self, changed: impl Iterator<Item = Id>, out: &mut Vec<String>) {
        // A credit note only takes nothing back from the invoice's lines.
        let open = |r: &&ReturnOrder| r.status != ReturnStatus::Cancelled && r.invoice_id.is_some() && !r.credit_only;
        let mine: Vec<&ReturnOrder> = changed.filter_map(|id| self.get::<ReturnOrder>(id)).filter(open).collect();
        if mine.is_empty() {
            return;
        }
        let mut by_invoice: HashMap<Option<Id>, Vec<&ReturnOrder>> = HashMap::new();
        for r in self.return_orders.iter().filter(open) {
            by_invoice.entry(r.invoice_id).or_default().push(r);
        }
        for r in mine {
            let Some(inv) = r.invoice_id.and_then(|i| self.get::<Invoice>(i)) else { continue };
            let others = by_invoice.get(&r.invoice_id).into_iter().flatten().copied().filter(|o| o.id != r.id);
            if let Err(e) = return_within(inv, r, others) {
                out.push(format!("Return {}: {e}", r.number));
            }
        }
    }
}

/// The quantities of return `r`, together with the `others` of the same
/// invoice, stay within what each invoice line sold; each returned line names
/// the invoice line it takes back ([`DocLine::source_line`]).
fn return_within<'a>(inv: &Invoice, r: &ReturnOrder, others: impl Iterator<Item = &'a ReturnOrder>) -> Result<(), String> {
    let before = returned_per_line(inv, others.flat_map(|o| &o.lines));
    let mut now = vec![0.0; inv.lines.len()];
    for l in &r.lines {
        let Some(i) = source_of(inv, l) else {
            return Err(format!("'{}' is not on invoice {}", l.description, inv.number));
        };
        now[i] += l.quantity;
    }
    for (i, sold) in inv.lines.iter().enumerate() {
        if now[i] > 0.0 && before[i] + now[i] > sold.quantity + QTY_EPS {
            return Err(format!(
                "only {} of '{}' can still be returned (invoice {} line {} sold {}, {} already returned)",
                quantity((sold.quantity - before[i]).max(0.0)),
                sold.description,
                inv.number,
                i + 1,
                quantity(sold.quantity),
                quantity(before[i])
            ));
        }
    }
    Ok(())
}

/// The invoice line a return line takes back: the one it names, if that line
/// exists and is for the same product.
pub(crate) fn source_of(inv: &Invoice, l: &DocLine) -> Option<usize> {
    let i = l.source_line? as usize;
    inv.lines.get(i).filter(|s| line_key(s) == line_key(l)).map(|_| i)
}

/// How much of each line of `inv` the given return lines take back.
pub(crate) fn returned_per_line<'a>(inv: &Invoice, lines: impl IntoIterator<Item = &'a DocLine>) -> Vec<f64> {
    let mut taken = vec![0.0; inv.lines.len()];
    for l in lines {
        if let Some(i) = source_of(inv, l) {
            taken[i] += l.quantity;
        }
    }
    taken
}

impl Database {
    /// What can still be returned of invoice `id`: one line per invoice line
    /// with something left after the invoice's other returns, linked to it
    /// (the lines a new return starts with).
    pub fn returnable_lines(&self, id: Id) -> Vec<DocLine> {
        let Some(inv) = self.get::<Invoice>(id) else { return Vec::new() };
        let others = self.return_orders.iter().filter(|r| r.invoice_id == Some(id) && r.status != ReturnStatus::Cancelled);
        let taken = returned_per_line(inv, others.flat_map(|r| &r.lines));
        inv.lines
            .iter()
            .zip(taken)
            .enumerate()
            .filter(|(_, (l, t))| l.quantity - t > QTY_EPS)
            .map(|(i, (l, t))| DocLine { quantity: l.quantity - t, source_line: Some(i as u32), ..l.clone() })
            .collect()
    }
}

/// Link return lines to the invoice lines they take back. A line that names
/// no (matching) invoice line takes from the lines of the same product in
/// invoice order, and is split when one invoice line does not hold enough;
/// `left` (what each invoice line can still give back) goes down as lines
/// are linked. More than is left stays on the last matching line, so that
/// validation reports it. Prices are not changed.
pub(crate) fn link_return_lines(inv: &Invoice, left: &mut [f64], lines: Vec<DocLine>) -> Vec<DocLine> {
    // Lines that already name their invoice line keep it.
    let linked: Vec<Option<usize>> = lines.iter().map(|l| source_of(inv, l)).collect();
    for (l, i) in lines.iter().zip(&linked) {
        if let Some(i) = i {
            left[*i] -= l.quantity;
        }
    }
    let mut out = Vec::with_capacity(lines.len());
    for (mut l, i) in lines.into_iter().zip(linked) {
        if i.is_some() {
            out.push(l);
            continue;
        }
        l.source_line = None;
        let key = line_key(&l);
        let candidates: Vec<usize> = (0..inv.lines.len()).filter(|&i| line_key(&inv.lines[i]) == key).collect();
        let Some(&last) = candidates.last() else {
            out.push(l); // not on the invoice: validation says so
            continue;
        };
        let mut want = l.quantity;
        let first_part = out.len();
        for &i in &candidates {
            let take = want.min(left[i].max(0.0));
            if take > QTY_EPS {
                out.push(DocLine { quantity: take, source_line: Some(i as u32), ..l.clone() });
                left[i] -= take;
                want -= take;
            }
            if want <= QTY_EPS {
                break;
            }
        }
        if want > QTY_EPS || out.len() == first_part {
            left[last] -= want;
            match out[first_part..].iter_mut().find(|p| p.source_line == Some(last as u32)) {
                Some(p) => p.quantity += want,
                None => out.push(DocLine { quantity: want, source_line: Some(last as u32), ..l.clone() }),
            }
        }
    }
    out
}

/// What identifies a document line when lines are matched across documents
/// (returns against invoices, receipts against orders): its product, or for
/// lines without one, its description.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum LineKey {
    Product(Id),
    Text(String),
}

pub(crate) fn line_key(l: &DocLine) -> LineKey {
    match l.product_id {
        Some(p) => LineKey::Product(p),
        None => LineKey::Text(l.description.trim().to_lowercase()),
    }
}

/// Fields that hold a date (`YYYY-MM-DD`; only timestamp fields, see
/// [`is_timestamp_field`], keep a time of day).
pub(crate) fn is_date_field(k: &str) -> bool {
    matches!(k, "date" | "at" | "created" | "last_service" | "next_service" | "last_reminder")
        || ["_date", "_until", "_from", "_to", "_at", "_on"].iter().any(|s| k.ends_with(s))
}

/// Ranges of the company settings that calculations rely on.
fn check_settings(s: &Settings) -> Vec<String> {
    let mut out = Vec::new();
    if s.currency.len() != 3 || !s.currency.chars().all(|c| c.is_ascii_uppercase()) {
        out.push("Currency must be a 3-letter ISO code such as EUR or USD".to_string());
    }
    for (name, rate) in [
        ("Default VAT rate", s.default_tax_rate),
        ("Income tax rate", s.income_tax_rate),
        ("Social security rate", s.social_security_rate),
    ] {
        if !(0.0..=100.0).contains(&rate) {
            out.push(format!("{name} must be between 0 and 100 %"));
        }
    }
    for (i, l) in s.approval_limits.iter().enumerate() {
        let what = match l.kind {
            EntityKind::ExpenseClaim => "expenses",
            EntityKind::Requisition => "purchase requests",
            _ => {
                out.push(format!("Approval limits are for expenses and purchase requests, not {}", l.kind));
                continue;
            }
        };
        if !l.above.is_finite() || l.above < 0.0 {
            out.push(format!("The amount of an approval limit for {what} must be 0 or more"));
        }
        if !l.approver.can_approve(l.kind) {
            out.push(format!("The role {} cannot approve {what}", crate::schema::humanize(l.approver.as_str())));
        }
        if s.approval_limits[..i].iter().any(|o| o.kind == l.kind && o.above == l.above) {
            out.push(format!("There are two approval limits for {what} above {:.2}", l.above));
        }
    }
    if s.candidate_retention_months > MAX_RETENTION_MONTHS {
        out.push(format!("Rejected candidates can be kept for at most {MAX_RETENTION_MONTHS} months"));
    }
    let st = &s.stock;
    for (name, pct) in [
        ("Over-delivery tolerance", st.over_delivery_pct),
        ("Over-receipt tolerance", st.over_receipt_pct),
        ("Bill quantity tolerance", st.bill_quantity_tolerance_pct),
        ("Bill price tolerance", st.price_tolerance_pct),
    ] {
        if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
            out.push(format!("{name} must be between 0 and 100 %"));
        }
    }
    if st.expiry_warning_days > 3650 {
        out.push("Warn about expiring lots at most 3650 days ahead".into());
    }
    out
}

/// Whether records exist: looked up one by one, or from a set of all ids
/// once a kind is looked up often (imports).
#[derive(Default)]
struct Known(HashMap<EntityKind, (usize, Option<HashSet<Id>>)>);

impl Known {
    fn exists(&mut self, db: &Database, kind: EntityKind, id: Id) -> bool {
        let (lookups, all) = self.0.entry(kind).or_default();
        *lookups += 1;
        if all.is_none() && *lookups > 64 {
            *all = Some(with_type!(kind, T => T::coll(db).iter().map(|r| r.id()).collect()));
        }
        match all {
            Some(ids) => ids.contains(&id),
            None => with_type!(kind, T => db.get::<T>(id).is_some()),
        }
    }
}

/// The kind of record a reference field points to: `sales_order_id` →
/// SalesOrder, and the fields named after what the record is there for.
pub(crate) fn reference(field: &str) -> Option<EntityKind> {
    use EntityKind as K;
    Some(match field {
        "owner_id" | "recruiter_id" | "user_id" | "requested_by" => K::User,
        "manager_id" | "hiring_manager_id" | "interviewer_id" | "assignee_id" | "assigned_to" | "referred_by" | "inspector_id"
        | "reviewer_id" => K::Employee,
        "journal_id" | "reversed_by" | "match_journal_id" | "landed_journal_id" => K::JournalEntry,
        "quote_id" => K::SalesOrder,
        "expense_account_id" | "revenue_account_id" => K::Account,
        "from_warehouse_id" | "to_warehouse_id" => K::Warehouse,
        "reverses_id" | "reversed_by_id" => K::Transfer,
        "credits_bill_id" => K::Bill,
        "supersedes_id" | "superseded_by_id" => K::SalesOrder,
        _ => {
            let words = field.strip_suffix("_id")?.split('_');
            let name: String = words
                .map(|w| {
                    let mut c = w.chars();
                    c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
                })
                .collect();
            return K::parse(&name);
        }
    })
}

/// Call `f(field, kind, id)` for every reference in a record (as JSON), its
/// lines included.
pub(crate) fn references(v: &Value, f: &mut dyn FnMut(&str, EntityKind, Id)) {
    match v {
        Value::Object(map) => {
            for (k, x) in map {
                match x {
                    Value::Number(n) => {
                        if let (Some(id), Some(t)) = (n.as_u64(), reference(k)) {
                            f(k, t, id);
                        }
                    }
                    _ => references(x, f),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|x| references(x, f)),
        _ => {}
    }
}

fn quantity(x: f64) -> String {
    crate::integrity::quantity(x)
}

fn label(key: &str) -> String {
    crate::schema::humanize(key.strip_suffix("_id").unwrap_or(key))
}

fn humanize_kind(k: EntityKind) -> String {
    crate::schema::humanize(&format!("{k:?}")).to_lowercase()
}

fn describe(kind: EntityKind, title: &str) -> String {
    if title.trim().is_empty() {
        crate::schema::humanize(&format!("{kind:?}"))
    } else {
        title.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Command, Envelope};
    use serde_json::json;

    fn run(db: &mut Database, cmd: Command) -> Result<crate::db::Outcome, String> {
        db.execute(Envelope { user: "admin".into(), now: "2026-12-13T10:00:00".into(), cmd })
    }

    #[test]
    fn invalid_dates_are_refused_everywhere() {
        let mut db = Database::demo("2026-12-13");
        let mut c = serde_json::to_value(&db.contracts[0]).unwrap();
        c["end_date"] = json!("2030-02-30");
        let err = run(&mut db, Command::Save { kind: EntityKind::Contract, record: c }).unwrap_err();
        assert!(err.contains("not a valid date"), "{err}");
        let mut lead = serde_json::to_value(&db.leads[0]).unwrap();
        lead["notes"] = json!("2024-02-30 call back"); // free text stays free
        run(&mut db, Command::Save { kind: EntityKind::Lead, record: lead }).unwrap();
    }

    #[test]
    fn references_must_exist_and_dates_must_be_in_order() {
        let mut db = Database::demo("2026-12-13");
        let mut inv = serde_json::to_value(db.invoices.iter().find(|i| i.status == InvoiceStatus::Draft).unwrap()).unwrap();
        inv["customer_id"] = json!(999_999);
        let err = run(&mut db, Command::Save { kind: EntityKind::Invoice, record: inv.clone() }).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
        inv["customer_id"] = json!(db.customers[0].id);
        inv["due_date"] = json!("2000-01-01");
        let err = run(&mut db, Command::Save { kind: EntityKind::Invoice, record: inv }).unwrap_err();
        assert!(err.contains("before"), "{err}");
    }

    #[test]
    fn an_import_with_broken_data_is_refused_and_nothing_changes() {
        let mut db = Database::demo("2026-12-13");
        let before = serde_json::to_value(&db).unwrap();
        let mut backup = db.clone();
        backup.contracts[0].start_date = "2025-13-01".into();
        let err = run(&mut db, Command::Import { data: Box::new(backup), confirm: String::new() }).unwrap_err();
        assert!(err.contains("not a valid date"), "{err}");
        let mut after = serde_json::to_value(&db).unwrap();
        after["audit_log"] = before["audit_log"].clone();
        assert_eq!(before, after);
    }

    #[test]
    fn old_broken_values_do_not_block_unrelated_work_but_new_ones_are_refused() {
        let mut db = Database::demo("2026-12-13");
        let inv = db.invoices.iter_mut().find(|i| i.status == InvoiceStatus::Posted).unwrap();
        inv.due_date = "2024-02-30".into(); // stored by an older version
        let (id, open) = (inv.id, inv.open_amount());
        let pay = |amount| Command::RegisterPayment {
            direction: PaymentDirection::Incoming,
            doc_id: id,
            amount,
            method: String::new(),
            date: "2026-12-13".into(),
            reference: String::new(),
        };
        run(&mut db, pay(round2(open / 2.0))).unwrap();
        // A number that is not a number is refused wherever it comes from.
        let before = db.clone();
        db.get_mut::<Customer>(db.customers[0].id).unwrap().credit_limit = f64::NAN;
        let err = db.validate_changes(&before).unwrap_err();
        assert!(err.contains("not a valid number"), "{err}");
    }

    #[test]
    fn stored_records_keep_plain_dates_and_closed_periods() {
        let mut db = Database::demo("2026-12-13");
        db.settings.books_closed_until = "2026-11-30".into();
        let before = db.clone();
        // A business date with a time of day is refused; a timestamp keeps it.
        db.payments[0].date = "2026-12-01T12:00".into();
        let err = db.validate_changes(&before).unwrap_err();
        assert!(err.contains("not a plain date") && err.contains("2026-12-01"), "{err}");
        db = before.clone();
        db.audit_log.push(AuditEntry { at: "2026-12-13T10:00:00".into(), ..Default::default() });
        db.validate_changes(&before).unwrap();
        // An entry that arrives posted on the last closed day is refused...
        db = before.clone();
        let mut je = db.journal_entries.iter().find(|j| j.status == DocStatus::Posted).unwrap().clone();
        je.date = "2026-11-30".into();
        db.add(je.clone());
        let err = db.validate_changes(&before).unwrap_err();
        assert!(err.contains("closed up to 2026-11-30"), "{err}");
        // ...but not when the whole data set is replaced (a restored backup).
        db.validate_changes(&Database::default()).unwrap();
        // The day after is open.
        db = before.clone();
        je.date = "2026-12-01".into();
        db.add(je);
        db.validate_changes(&before).unwrap();
    }

    #[test]
    fn the_demo_company_passes_validation() {
        let db = Database::demo("2026-12-13");
        db.validate_changes(&Database::default()).unwrap();
    }

    fn returns_db() -> (Database, Id) {
        let db = Database::demo("2026-12-13");
        let inv = db
            .invoices
            .iter()
            .find(|i| matches!(i.status, InvoiceStatus::Posted | InvoiceStatus::Partial | InvoiceStatus::Paid) && i.lines.iter().any(|l| l.product_id.is_some()))
            .unwrap()
            .id;
        (db, inv)
    }

    fn return_of(db: &Database, inv: Id, qty: f64, price: f64) -> serde_json::Value {
        let i = db.get::<Invoice>(inv).unwrap();
        let l = i.lines.iter().find(|l| l.product_id.is_some()).unwrap();
        json!({"customer_id": i.customer_id, "invoice_id": inv, "date": "2026-12-13", "restock": true,
               "lines": [{"product_id": l.product_id, "description": "", "quantity": qty, "unit_price": price, "discount_pct": 0.0, "tax_rate": 0.0}]})
    }

    #[test]
    fn returns_cannot_exceed_what_was_sold_and_use_invoice_prices() {
        let (mut db, inv) = returns_db();
        let sold = db.get::<Invoice>(inv).unwrap().lines.iter().find(|l| l.product_id.is_some()).unwrap().clone();
        let err = { let record = return_of(&db, inv, 1_000_000.0, 1.0); run(&mut db, Command::Save { kind: EntityKind::ReturnOrder, record }) }.unwrap_err();
        assert!(err.contains("can still be returned"), "{err}");
        // A return within the quantity is credited at the invoice price, whatever was typed.
        { let record = return_of(&db, inv, sold.quantity, 999_999.0); run(&mut db, Command::Save { kind: EntityKind::ReturnOrder, record }) }.unwrap();
        let r = db.return_orders.last().unwrap().clone();
        assert_eq!(r.lines[0].unit_price, sold.unit_price);
        assert_eq!(r.lines[0].tax_rate, sold.tax_rate);
        // Nothing more of that product can be returned on this invoice.
        let err = { let record = return_of(&db, inv, 1.0, 1.0); run(&mut db, Command::Save { kind: EntityKind::ReturnOrder, record }) }.unwrap_err();
        assert!(err.contains("can still be returned"), "{err}");
    }

    #[test]
    fn a_credit_settles_the_open_amount_first_and_keeps_the_rest_as_customer_credit() {
        let (mut db, inv) = returns_db();
        db.settings.refund_needs_second_person = false;
        let total = db.get::<Invoice>(inv).unwrap().total();
        // The customer paid all but 10.00.
        let i = db.get_mut::<Invoice>(inv).unwrap();
        i.paid = round2(total - 10.0);
        i.status = InvoiceStatus::Partial;
        let line = db.get::<Invoice>(inv).unwrap().lines.iter().find(|l| l.product_id.is_some()).unwrap().clone();
        { let record = return_of(&db, inv, line.quantity, 0.0); run(&mut db, Command::Save { kind: EntityKind::ReturnOrder, record }) }.unwrap();
        let rid = db.return_orders.last().unwrap().id;
        run(&mut db, Command::ReceiveReturn { id: rid }).unwrap();
        let bank_before = db.balance_of_code("1000", None);
        run(&mut db, Command::CreditReturn { id: rid }).unwrap();
        let r = db.get::<ReturnOrder>(rid).unwrap().clone();
        let value = totals(&r.lines).2;
        assert_eq!(r.credit_applied, 10.0);
        assert!(same_amount(r.customer_credit, value - 10.0));
        let i = db.get::<Invoice>(inv).unwrap();
        assert!(same_amount(i.open_amount(), 0.0) && i.status == InvoiceStatus::Paid);
        assert!(same_amount(db.balance_of_code("1000", None), bank_before), "a credit note is not a bank refund");
        // Refunding is a separate step for managers.
        let err = db.execute(Envelope { user: "emma".into(), now: "2026-12-13T10:00:00".into(), cmd: Command::RefundReturn { id: rid } }).unwrap_err();
        assert!(err.contains("manager"), "{err}");
        run(&mut db, Command::RefundReturn { id: rid }).unwrap();
        assert!(same_amount(db.balance_of_code("1000", None), bank_before - r.customer_credit));
        assert!(run(&mut db, Command::RefundReturn { id: rid }).is_err(), "refunded only once");
    }

    /// Demo company plus 100k posted, paid invoices with their payments and
    /// journal entries.
    fn large_company() -> Database {
        let mut db = Database::demo("2026-12-13");
        let inv = db.invoices.iter().find(|i| i.status == InvoiceStatus::Paid).unwrap().clone();
        let je = db.journal_entries.iter().find(|j| Some(j.id) == inv.journal_id).unwrap().clone();
        let (next_inv, next_pay, next_je) = (
            db.invoices.iter().map(|i| i.id).max().unwrap(),
            db.payments.iter().map(|p| p.id).max().unwrap(),
            db.journal_entries.iter().map(|j| j.id).max().unwrap(),
        );
        for k in 1..=100_000u64 {
            let (je_inv, je_pay) = (next_je + 2 * k - 1, next_je + 2 * k);
            db.journal_entries.push(JournalEntry { id: je_inv, number: format!("JB-{je_inv}"), ..je.clone() });
            db.journal_entries.push(JournalEntry { id: je_pay, number: format!("JB-{je_pay}"), ..je.clone() });
            db.invoices.push(Invoice { id: next_inv + k, number: format!("BULK-{k}"), journal_id: Some(je_inv), ..inv.clone() });
            db.payments.push(Payment {
                id: next_pay + k,
                number: format!("PB-{k}"),
                invoice_id: Some(next_inv + k),
                amount: inv.paid,
                direction: PaymentDirection::Incoming,
                journal_id: Some(je_pay),
                date: inv.date.clone(),
                ..Default::default()
            });
        }
        db
    }

    /// A command, validation included, costs what it changed, not the size of
    /// the company. Only an import checks everything.
    /// Run in release: `cargo test --release -p jerp-core --lib validation_is_fast -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn validation_is_fast_in_a_large_company() {
        let mut db = large_company();
        let timed = |name: &str, db: &mut Database, cmd: Command| {
            let t = std::time::Instant::now();
            run(db, cmd).unwrap();
            let took = t.elapsed();
            println!("{name}: {took:?}");
            took
        };
        let mut c = serde_json::to_value(&db.customers[0]).unwrap();
        c["phone"] = json!("+49 30 1234567");
        let save = timed("save customer", &mut db, Command::Save { kind: EntityKind::Customer, record: c });
        let open = db.invoices.iter().find(|i| matches!(i.status, InvoiceStatus::Posted | InvoiceStatus::Partial)).unwrap().clone();
        let pay = timed(
            "register payment",
            &mut db,
            Command::RegisterPayment {
                direction: PaymentDirection::Incoming,
                doc_id: open.id,
                amount: round2(open.open_amount() / 2.0),
                method: String::new(),
                date: "2026-12-13".into(),
                reference: String::new(),
            },
        );
        // A delete looks for references in every record.
        let new = run(&mut db, Command::Save { kind: EntityKind::Customer, record: json!({"name": "Brief"}) }).unwrap().id.unwrap();
        let t = std::time::Instant::now();
        run(&mut db, Command::Delete { kind: EntityKind::Customer, id: new }).unwrap();
        let delete = t.elapsed();
        println!("delete customer: {delete:?}");
        assert!(delete.as_secs() < 3, "delete {delete:?}");
        let t = std::time::Instant::now();
        db.validate_changes(&Database::default()).unwrap();
        let import = t.elapsed();
        println!("whole company (import): {import:?}");
        assert!(import.as_secs() < 5, "import {import:?}");
        // Well under 1 ms. Looking at every record takes far longer than the limit.
        assert!(save.as_millis() < 20 && pay.as_millis() < 20, "save {save:?}, payment {pay:?}");
    }

    /// Payroll adds a payslip per employee: the cost grows with those, not
    /// with every payslip and entry of the years before. Run in release.
    #[test]
    #[ignore]
    fn payroll_is_fast_in_a_large_company() {
        const EMPLOYEES: u64 = 8_000;
        let mut db = Database::demo("2026-12-13");
        let (e, s) = (db.employees[0].clone(), db.payslips[0].clone());
        for k in 0..EMPLOYEES {
            db.employees.push(Employee { id: 1_000 + k, employee_no: format!("X{k}"), ..e.clone() });
        }
        for k in 0..EMPLOYEES * 12 {
            let period = format!("2025-{:02}", k / EMPLOYEES + 1);
            db.payslips.push(Payslip { id: 10_000 + k, employee_id: Some(1_000 + k % EMPLOYEES), period, ..s.clone() });
        }
        let t = std::time::Instant::now();
        run(&mut db, Command::RunPayroll { period: "2026-12".into() }).unwrap();
        let took = t.elapsed();
        println!("payroll for {EMPLOYEES} employees: {took:?}");
        assert!(took.as_millis() < 1_000, "payroll {took:?}");
    }

    /// One save costs what it changes, not the size of the company: the
    /// command with its rollback copy and validation, then working out the
    /// rows to store. Run in release:
    /// `cargo test --release -p jerp-core --lib a_save_is_fast -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_save_is_fast_in_a_large_company() {
        use crate::store::Snapshot;
        let mut db = large_company();
        let m = db.stock_moves.iter().find(|m| m.quantity > 0.0).unwrap().clone();
        let next = db.stock_moves.iter().map(|m| m.id).max().unwrap();
        for k in 1..=1_000_000u64 {
            db.stock_moves.push(StockMove { id: next + k, reference: format!("LOAD-{k}"), ..m.clone() });
        }
        let e = db.employees[0].clone();
        let next = db.employees.iter().map(|e| e.id).max().unwrap();
        for k in 1..=10_000u64 {
            db.employees.push(Employee { id: next + k, email: format!("e{k}@example.com"), ..e.clone() });
        }
        let mut snap = Snapshot::default();
        snap.commit(snap.diff(&db).unwrap().1);
        let mut timed = |name: &str, db: &mut Database, cmd: Command| {
            let t = std::time::Instant::now();
            let (_, undo) = db.execute_undoable(Envelope { user: "admin".into(), now: "2026-12-13T10:00:00".into(), cmd }).unwrap();
            let command = t.elapsed();
            let (ch, next) = snap.diff_since(undo.before(), db).unwrap();
            let total = t.elapsed();
            snap.commit(next);
            println!("{name}: {total:?} (command {command:?}, {} rows to write)", ch.upserts.len() + ch.deletes.len());
            assert!(!ch.upserts.is_empty(), "{name}");
            total
        };
        let mut c = serde_json::to_value(&db.customers[0]).unwrap();
        c["phone"] = json!("+49 30 1234567");
        let customer = timed("save customer", &mut db, Command::Save { kind: EntityKind::Customer, record: c });
        let new = timed("new customer", &mut db, Command::Save { kind: EntityKind::Customer, record: json!({"name": "New"}) });
        let mut i = serde_json::to_value(db.invoices.iter().find(|i| i.status == InvoiceStatus::Draft).unwrap()).unwrap();
        i["notes"] = json!("Deliver to the back door");
        let invoice = timed("save draft invoice", &mut db, Command::Save { kind: EntityKind::Invoice, record: i });
        let mv = json!({"product_id": m.product_id, "warehouse_id": m.warehouse_id, "date": "2026-12-13", "quantity": 1.0, "kind": "Adjustment"});
        let stock = timed("new stock move", &mut db, Command::Save { kind: EntityKind::StockMove, record: mv });
        let open = db.invoices.iter().find(|i| matches!(i.status, InvoiceStatus::Posted | InvoiceStatus::Partial)).unwrap().clone();
        let pay = timed(
            "register payment",
            &mut db,
            Command::RegisterPayment {
                direction: PaymentDirection::Incoming,
                doc_id: open.id,
                amount: round2(open.open_amount() / 2.0),
                method: String::new(),
                date: "2026-12-13".into(),
                reference: String::new(),
            },
        );
        // A failed command is rolled back from the same journal.
        let t = std::time::Instant::now();
        let bad = json!({"product_id": m.product_id, "warehouse_id": m.warehouse_id, "date": "2026-02-30", "quantity": 1.0});
        run(&mut db, Command::Save { kind: EntityKind::StockMove, record: bad }).unwrap_err();
        let failed = t.elapsed();
        println!("refused stock move: {failed:?}");
        let most = [customer, new, invoice, pay].into_iter().max().unwrap();
        // A few ms on 8 cores; the margin is for 2-core CI runners.
        assert!(most.as_millis() < 50, "slowest save {most:?}");
        // Goods coming in change the average cost, which adds up the moves of
        // that product (here a million): about 65 ms.
        let most = stock.max(failed);
        assert!(most.as_millis() < 300, "slowest stock move {most:?}");
    }

    #[test]
    fn contract_renewal_stops_instead_of_looping_on_a_broken_date() {
        let mut db = Database::demo("2026-12-13");
        let c = db.contracts.iter_mut().find(|c| c.status == ContractStatus::Active).unwrap();
        c.auto_renew = true;
        c.end_date = "2024-02-30".into(); // stored by an older version
        let err = run(&mut db, Command::BillContracts { date: "2026-12-13".into() }).unwrap_err();
        assert!(err.contains("not a valid date"), "{err}");
    }
}
