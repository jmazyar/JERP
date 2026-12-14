//! Central validation: rules every write must pass.
//!
//! [`Database::execute_undoable`] calls [`Database::validate_changes`] after
//! every command (form saves, workflows, imports, background jobs alike) with
//! the data as it was before. If anything fails, the command is taken back as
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
//! The cost follows what changed: unchanged collections are compared once,
//! everything else looks only at the changed records.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::db::Database;
use crate::model::*;
use crate::money::cents;
use crate::records::{with_type, Hooks, Record};
use crate::store::kinds;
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
        let mut changes = Changes::default();
        let mut problems = Vec::new();
        let mut known = Known::default();
        for kind in kinds() {
            with_type!(kind, T => self.diff::<T>(before, &mut changes, &mut problems, &mut known));
        }
        if self.settings != before.settings {
            let (new, old) = (serde_json::to_value(&self.settings), serde_json::to_value(&before.settings));
            if let (Ok(new), Ok(old)) = (new, old) {
                let mut found = Vec::new();
                self.check_value(&new, Some(&old), &mut known, &mut found);
                problems.extend(found.into_iter().map(|p| format!("Company settings: {p}")));
            }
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
    /// fields. Records are matched by position while the ids line up (the
    /// usual case: records changed in place or appended), else by id.
    fn diff<T: Record>(&self, before: &Database, changes: &mut Changes, problems: &mut Vec<String>, known: &mut Known) {
        let (old, new) = (T::coll(before), T::coll(self));
        let mut differ = differing(old, new);
        let aligned = new.len() >= old.len() && differ.iter().all(|&i| old[i].id() == new[i].id());
        let by_id: HashMap<Id, &T> = if aligned {
            differ.extend(old.len()..new.len());
            HashMap::new()
        } else {
            differ = (0..new.len()).collect();
            old.iter().map(|r| (r.id(), r)).collect()
        };
        for i in differ {
            let r = &new[i];
            let o = if aligned { old.get(i) } else { by_id.get(&r.id()).copied() };
            if o == Some(r) {
                continue;
            }
            changes.changed.entry(T::KIND).or_default().push(r.id());
            if problems.len() < MAX_LISTED {
                let mut found = Vec::new();
                let v = serde_json::to_value(r).unwrap_or(Value::Null);
                // A NaN or infinite number is written as null and cannot be read back.
                if T::deserialize(&v).is_err() {
                    found.push("a number is not a valid number".to_string());
                }
                let ov = o.and_then(|o| serde_json::to_value(o).ok());
                self.check_value(&v, ov.as_ref(), known, &mut found);
                problems.extend(found.into_iter().map(|p| format!("{}: {p}", describe(T::KIND, &r.title()))));
            }
        }
        if !aligned {
            let now: HashSet<Id> = new.iter().map(|r| r.id()).collect();
            let gone = old.iter().map(|r| r.id()).filter(|id| !now.contains(id));
            changes.removed.entry(T::KIND).or_default().extend(gone);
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
                Value::Number(n) => {
                    let x = n.as_f64().unwrap_or(0.0);
                    if !x.is_finite() || x.abs() > MAX_NUMBER {
                        out.push(format!("{} is out of range", label(key)));
                    } else if let Some(kind) = key.strip_suffix("_id").and_then(reference_kind) {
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
    fn check_posted(&self, before: &Database, changes: &Changes) -> Vec<String> {
        let mut out = Vec::new();
        fn frozen<T: Record, K: PartialEq>(
            (db, before, changes): (&Database, &Database, &Changes),
            posted: impl Fn(&T) -> bool,
            content: impl Fn(&T) -> K,
            what: &str,
            out: &mut Vec<String>,
        ) {
            for &id in changes.changed(T::KIND).iter().chain(changes.removed(T::KIND)) {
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
        frozen(ctx, |i: &Invoice| posted_doc(i.status), |i| (i.date.clone(), i.customer_id, i.lines.clone()), "Invoice", &mut out);
        frozen(ctx, |b: &Bill| posted_doc(b.status), |b| (b.date.clone(), b.vendor_id, b.lines.clone()), "Bill", &mut out);
        frozen(ctx, |_: &Payment| true, Payment::clone, "Payment", &mut out);
        frozen(ctx, |_: &Payslip| true, Payslip::clone, "Payslip", &mut out);
        frozen(ctx, |_: &StockMove| true, StockMove::clone, "Stock movement", &mut out);
        out
    }

    /// Business rules affected by the changed records.
    fn check_rules(&self, changes: &Changes) -> Vec<String> {
        use EntityKind as K;
        let mut out = Vec::new();
        let changed = |k: K| changes.changed(k).iter().copied();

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
            let mut seen: HashMap<(Option<Id>, &str), &str> = HashMap::new();
            for s in &self.payslips {
                if let Some(first) = seen.insert((s.employee_id, s.period.as_str()), &s.number) {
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
        let open = |r: &&ReturnOrder| r.status != ReturnStatus::Cancelled && r.invoice_id.is_some();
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

/// Positions (below the shorter length) where `old` and `new` differ. Long
/// collections are compared on several threads: comparing every record is
/// most of the cost of validating a command in a large company.
fn differing<T: PartialEq + Sync>(old: &[T], new: &[T]) -> Vec<usize> {
    let n = old.len().min(new.len());
    let scan = |from: usize, to: usize| (from..to).filter(|&i| old[i] != new[i]).collect::<Vec<usize>>();
    #[cfg(not(target_arch = "wasm32"))]
    {
        const PARALLEL_FROM: usize = 20_000;
        let threads = if n < PARALLEL_FROM { 1 } else { std::thread::available_parallelism().map_or(1, |t| t.get()).min(8) };
        if threads > 1 {
            let step = n.div_ceil(threads);
            return std::thread::scope(|s| {
                let parts: Vec<_> = (0..n).step_by(step).map(|from| s.spawn(move || scan(from, (from + step).min(n)))).collect();
                parts.into_iter().flat_map(|p| p.join().unwrap_or_else(|_| (0..n).collect())).collect()
            });
        }
    }
    scan(0, n)
}

/// The quantities of return `r`, together with the `others` of the same
/// invoice, stay within what the invoice sold; each returned line matches an
/// invoice line.
fn return_within<'a>(inv: &Invoice, r: &ReturnOrder, others: impl Iterator<Item = &'a ReturnOrder>) -> Result<(), String> {
    let sold = quantities(&inv.lines);
    let earlier = quantities(others.flat_map(|o| &o.lines));
    for (key, qty) in quantities(&r.lines) {
        let name = r.lines.iter().find(|l| line_key(l) == key).map(|l| l.description.as_str()).unwrap_or_default();
        let Some(&max) = sold.get(&key) else {
            return Err(format!("'{name}' is not on invoice {}", inv.number));
        };
        let before = earlier.get(&key).copied().unwrap_or(0.0);
        if before + qty > max + QTY_EPS {
            return Err(format!(
                "only {} of '{name}' can still be returned (invoice {} sold {}, {} already returned)",
                quantity((max - before).max(0.0)),
                inv.number,
                quantity(max),
                quantity(before)
            ));
        }
    }
    Ok(())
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

/// Total quantity per line key.
pub(crate) fn quantities<'a>(lines: impl IntoIterator<Item = &'a DocLine>) -> HashMap<LineKey, f64> {
    let mut m: HashMap<LineKey, f64> = HashMap::new();
    for l in lines {
        *m.entry(line_key(l)).or_default() += l.quantity;
    }
    m
}

/// Fields that hold a date (`YYYY-MM-DD`, a time may follow).
pub(crate) fn is_date_field(k: &str) -> bool {
    matches!(k, "date" | "at" | "created" | "last_service" | "next_service" | "last_reminder")
        || ["_date", "_until", "_from", "_to", "_at", "_on"].iter().any(|s| k.ends_with(s))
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

/// The record kind a reference field `<stem>_id` points to: `sales_order` →
/// SalesOrder, plus names that differ from the record kind.
pub(crate) fn reference_kind(stem: &str) -> Option<EntityKind> {
    let name: String = match stem {
        "journal" => "JournalEntry".to_string(),
        other => other
            .split('_')
            .map(|w| {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
            })
            .collect(),
    };
    EntityKind::parse(&name)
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
        let err = run(&mut db, Command::Import { data: Box::new(backup) }).unwrap_err();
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

    /// Validation cost follows what changed, not the size of the company.
    /// Run in release: `cargo test --release -p jerp-core --lib validation_is_fast -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn validation_is_fast_in_a_large_company() {
        let mut db = large_company();
        let timed = |name: &str, db: &mut Database, cmd: Command| {
            let before = db.clone();
            let t = std::time::Instant::now();
            run(db, cmd).unwrap();
            let total = t.elapsed();
            let t = std::time::Instant::now();
            db.validate_changes(&before).unwrap();
            let validation = t.elapsed();
            println!("{name}: command {total:?}, of which validation {validation:?}");
            validation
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
        let t = std::time::Instant::now();
        db.validate_changes(&Database::default()).unwrap();
        let import = t.elapsed();
        println!("whole company (import): {import:?}");
        assert!(import.as_secs() < 5, "import {import:?}");
        // About 12 ms on 8 cores; the margin is for 2-core CI runners.
        assert!(save.as_millis() < 50 && pay.as_millis() < 50, "save {save:?}, payment {pay:?}");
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
