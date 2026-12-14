//! Accounting core: journal entries, posting invoices and bills, payments,
//! stock adjustments and depreciation.

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::util::*;
use crate::money::{self, SumExact};

impl Database {
    // ───────────────────────── accounting core ─────────────────────────

    /// Post a balanced journal entry. Zero lines are dropped; returns `None`
    /// when nothing remains to post.
    pub fn post_je(
        &mut self,
        date: &str,
        memo: &str,
        source: &str,
        reference: &str,
        lines: Vec<(Id, f64, f64)>,
    ) -> Result<Option<Id>, String> {
        let lines: Vec<JournalLine> = lines
            .into_iter()
            .filter(|(_, d, c)| money::cents(*d) != 0 || money::cents(*c) != 0)
            .map(|(a, d, c)| JournalLine {
                account_id: Some(a),
                description: String::new(),
                debit: round2(d),
                credit: round2(c),
                cost_center_id: None,
            })
            .collect();
        if lines.is_empty() {
            return Ok(None);
        }
        self.check_open(date)?;
        let dr: f64 = lines.iter().map(|l| l.debit).sum_exact();
        let cr: f64 = lines.iter().map(|l| l.credit).sum_exact();
        if !same_amount(dr, cr) {
            return Err(format!("Journal is not balanced: debit {dr:.2} ≠ credit {cr:.2}"));
        }
        let je = JournalEntry {
            date: date.to_string(),
            memo: memo.to_string(),
            reference: reference.to_string(),
            source: source.to_string(),
            status: DocStatus::Posted,
            lines,
            ..Default::default()
        };
        Ok(Some(self.add(je)))
    }

    /// Refuse postings in a closed period.
    pub(crate) fn check_open(&self, date: &str) -> Result<(), String> {
        let closed = self.settings.books_closed_until.as_str();
        if !closed.is_empty() && date <= closed {
            return Err(format!(
                "The books are closed up to {closed}. Use a later date, or ask an administrator to reopen the period."
            ));
        }
        Ok(())
    }

    /// Close the books up to `until` (inclusive). An earlier date (or none)
    /// reopens periods, which only administrators may do.
    pub(crate) fn close_books(&mut self, ctx: &Ctx, until: &str) -> Result<Outcome, String> {
        let until = match until.trim() {
            "" => String::new(),
            d => fmt_iso(parse_date(d).ok_or("Enter the closing date like 2026-11-30")?),
        };
        let until = until.as_str();
        // Today is still open: goods arrive and are shipped today.
        if until >= ctx.today.as_str() {
            return Err("The books can only be closed up to yesterday".into());
        }
        let current = self.settings.books_closed_until.clone();
        if until == current {
            return Err(if until.is_empty() { "All periods are already open".into() } else { format!("The books are already closed up to {until}") });
        }
        let reopening = until < current.as_str();
        if reopening && !self.user_by_name(&ctx.user).is_some_and(|u| u.role == Role::Admin) {
            return Err("Only an administrator can reopen a closed period".into());
        }
        if !reopening {
            // Drafts in the period could never be posted afterwards.
            let drafts: Vec<String> = self
                .invoices
                .iter()
                .filter(|d| d.status == InvoiceStatus::Draft && !d.date.is_empty() && d.date.as_str() <= until)
                .map(|d| d.number.clone())
                .chain(self.bills.iter().filter(|d| d.status == InvoiceStatus::Draft && !d.date.is_empty() && d.date.as_str() <= until).map(|d| d.number.clone()))
                .chain(
                    self.journal_entries
                        .iter()
                        .filter(|d| d.status == DocStatus::Draft && !d.date.is_empty() && d.date.as_str() <= until)
                        .map(|d| d.number.clone()),
                )
                .collect();
            if !drafts.is_empty() {
                let shown: Vec<&str> = drafts.iter().take(5).map(|s| s.as_str()).collect();
                return Err(format!(
                    "{} draft document(s) are dated on or before {until}: {}{}. Post them or change their date first.",
                    drafts.len(),
                    shown.join(", "),
                    if drafts.len() > 5 { " …" } else { "" }
                ));
            }
        }
        self.settings.books_closed_until = until.to_string();
        let msg = match (until.is_empty(), reopening) {
            (true, _) => "All periods are open again".to_string(),
            (false, true) => format!("Books reopened: now closed up to {until}"),
            (false, false) => format!("Books closed up to {until}"),
        };
        Ok(Outcome::new(msg, None, None))
    }

    /// Post the mirror image of an existing entry.
    pub(crate) fn reverse_je(&mut self, je_id: Option<Id>, date: &str, memo: &str) -> Result<(), String> {
        let Some(je) = je_id.and_then(|id| self.get::<JournalEntry>(id)).cloned() else {
            return Ok(());
        };
        if je.reversed_by.is_some() {
            return Err(format!("{} has already been reversed", je.number));
        }
        let lines = je
            .lines
            .iter()
            .filter_map(|l| l.account_id.map(|a| (a, l.credit, l.debit)))
            .collect();
        let mirror = self.post_je(date, memo, &je.source, &je.number, lines)?;
        if let Some(j) = self.get_mut::<JournalEntry>(je.id) {
            j.reversed_by = mirror;
        }
        Ok(())
    }

    pub(crate) fn post_adjustment(&mut self, move_id: Id) -> Result<(), String> {
        let m = self.get::<StockMove>(move_id).cloned().ok_or("Stock move not found")?;
        let value = round2(m.quantity * m.unit_cost);
        let inv = self.acct("1200")?;
        let adj = self.acct("5100")?;
        let reference = if m.reference.is_empty() { format!("ADJ-{move_id}") } else { m.reference.clone() };
        let lines = if value >= 0.0 {
            vec![(inv, value, 0.0), (adj, 0.0, value)]
        } else {
            vec![(adj, -value, 0.0), (inv, 0.0, -value)]
        };
        self.post_je(&m.date, "Inventory adjustment", "Inventory", &reference, lines)?;
        Ok(())
    }

    pub(crate) fn post_journal(&mut self, id: Id) -> Result<Outcome, String> {
        let je = self.get::<JournalEntry>(id).cloned().ok_or("Journal entry not found")?;
        if je.status != DocStatus::Draft {
            return Err("Only draft entries can be posted".into());
        }
        self.check_open(&je.date)?;
        if je.lines.len() < 2 {
            return Err("A journal entry needs at least two lines".into());
        }
        if je.lines.iter().any(|l| l.account_id.is_none()) {
            return Err("Every line needs an account".into());
        }
        let (dr, cr) = (je.total_debit(), je.total_credit());
        if dr <= 0.0 || !same_amount(dr, cr) {
            return Err(format!("Debits ({dr:.2}) must equal credits ({cr:.2})"));
        }
        if let Some(j) = self.get_mut::<JournalEntry>(id) {
            j.status = DocStatus::Posted;
        }
        Ok(Outcome::new(format!("{} posted", je.number), Some(EntityKind::JournalEntry), Some(id)))
    }

    pub fn post_invoice(&mut self, id: Id) -> Result<Outcome, String> {
        let inv = self.get::<Invoice>(id).cloned().ok_or("Invoice not found")?;
        if inv.status != InvoiceStatus::Draft {
            return Err("Only draft invoices can be posted".into());
        }
        if inv.lines.is_empty() {
            return Err("The invoice has no lines".into());
        }
        let (sub, tax, total) = totals(&inv.lines);
        let customer = inv.customer_id.map(|c| self.title_of(EntityKind::Customer, c)).unwrap_or_default();
        let lines = vec![
            (self.acct("1100")?, total, 0.0),
            (self.acct("4000")?, 0.0, sub),
            (self.acct("2100")?, 0.0, tax),
        ];
        let je = self.post_je(&inv.date, &format!("Invoice {} · {customer}", inv.number), "Sales", &inv.number, lines)?;
        if let Some(i) = self.get_mut::<Invoice>(id) {
            i.status = InvoiceStatus::Posted;
            i.journal_id = je;
        }
        Ok(Outcome::new(format!("{} posted", inv.number), Some(EntityKind::Invoice), Some(id)))
    }

    pub fn post_bill(&mut self, id: Id) -> Result<Outcome, String> {
        let bill = self.get::<Bill>(id).cloned().ok_or("Bill not found")?;
        if bill.status != InvoiceStatus::Draft {
            return Err("Only draft bills can be posted".into());
        }
        if bill.lines.is_empty() {
            return Err("The bill has no lines".into());
        }
        let (sub, tax, total) = totals(&bill.lines);
        let debit = if bill.purchase_order_id.is_some() {
            self.acct("2050")?
        } else {
            match bill.expense_account_id {
                Some(a) if self.get::<Account>(a).is_some() => a,
                _ => self.acct("6900")?,
            }
        };
        let vendor = bill.vendor_id.map(|v| self.title_of(EntityKind::Vendor, v)).unwrap_or_default();
        let lines = vec![(debit, sub, 0.0), (self.acct("1400")?, tax, 0.0), (self.acct("2000")?, 0.0, total)];
        let je = self.post_je(&bill.date, &format!("Bill {} · {vendor}", bill.number), "Purchasing", &bill.number, lines)?;
        if let Some(b) = self.get_mut::<Bill>(id) {
            b.status = InvoiceStatus::Posted;
            b.journal_id = je;
        }
        Ok(Outcome::new(format!("{} posted", bill.number), Some(EntityKind::Bill), Some(id)))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn register_payment(
        &mut self,
        ctx: &Ctx,
        direction: PaymentDirection,
        doc_id: Id,
        amount: f64,
        method: String,
        date: String,
        reference: String,
    ) -> Result<Outcome, String> {
        let amount = round2(amount);
        if amount <= 0.0 {
            return Err("Amount must be greater than zero".into());
        }
        let date = if date.trim().is_empty() { ctx.today.clone() } else { date };
        let method = if method.trim().is_empty() { "Bank transfer".to_string() } else { method };
        let cash = self.acct("1000")?;
        match direction {
            PaymentDirection::Incoming => {
                let inv = self.get::<Invoice>(doc_id).cloned().ok_or("Invoice not found")?;
                let open = inv.open_amount();
                if open <= 0.0 {
                    return Err("This invoice has no open amount (is it posted?)".into());
                }
                if amount > open + 0.005 {
                    return Err(format!("Amount exceeds the open balance of {open:.2}"));
                }
                let pid = self.add(Payment {
                    date: date.clone(),
                    direction,
                    invoice_id: Some(doc_id),
                    amount,
                    method,
                    reference,
                    ..Default::default()
                });
                let number = self.get::<Payment>(pid).map(|p| p.number.clone()).unwrap_or_default();
                let ar = self.acct("1100")?;
                let je = self.post_je(
                    &date,
                    &format!("Customer payment for {}", inv.number),
                    "Payments",
                    &number,
                    vec![(cash, amount, 0.0), (ar, 0.0, amount)],
                )?;
                if let Some(p) = self.get_mut::<Payment>(pid) {
                    p.journal_id = je;
                }
                if let Some(i) = self.get_mut::<Invoice>(doc_id) {
                    i.paid = round2(i.paid + amount);
                    i.status = if same_amount(i.paid, i.total()) { InvoiceStatus::Paid } else { InvoiceStatus::Partial };
                }
                Ok(Outcome::new(format!("Payment of {amount:.2} recorded for {}", inv.number), Some(EntityKind::Invoice), Some(doc_id)))
            }
            PaymentDirection::Outgoing => {
                let bill = self.get::<Bill>(doc_id).cloned().ok_or("Bill not found")?;
                let open = bill.open_amount();
                if open <= 0.0 {
                    return Err("This bill has no open amount (is it posted?)".into());
                }
                if amount > open + 0.005 {
                    return Err(format!("Amount exceeds the open balance of {open:.2}"));
                }
                let pid = self.add(Payment {
                    date: date.clone(),
                    direction,
                    bill_id: Some(doc_id),
                    amount,
                    method,
                    reference,
                    ..Default::default()
                });
                let number = self.get::<Payment>(pid).map(|p| p.number.clone()).unwrap_or_default();
                let ap = self.acct("2000")?;
                let je = self.post_je(
                    &date,
                    &format!("Vendor payment for {}", bill.number),
                    "Payments",
                    &number,
                    vec![(ap, amount, 0.0), (cash, 0.0, amount)],
                )?;
                if let Some(p) = self.get_mut::<Payment>(pid) {
                    p.journal_id = je;
                }
                if let Some(b) = self.get_mut::<Bill>(doc_id) {
                    b.paid = round2(b.paid + amount);
                    b.status = if same_amount(b.paid, b.total()) { InvoiceStatus::Paid } else { InvoiceStatus::Partial };
                }
                Ok(Outcome::new(format!("Payment of {amount:.2} recorded for {}", bill.number), Some(EntityKind::Bill), Some(doc_id)))
            }
        }
    }

    pub(crate) fn run_depreciation(&mut self, period: &str) -> Result<Outcome, String> {
        if parse_date(&format!("{period}-01")).is_none() {
            return Err("Period must look like 2026-12".into());
        }
        let mut total = 0.0;
        let mut count = 0;
        for a in self.assets.iter_mut() {
            if a.status != AssetStatus::Active
                || period_of(&a.purchase_date).as_str() > period
                || a.last_depreciation_period.as_str() >= period
            {
                continue;
            }
            let remaining = round2(a.cost - a.salvage_value - a.accumulated_depreciation);
            if remaining <= 0.004 {
                continue;
            }
            let amount = round2(a.monthly_depreciation().min(remaining));
            a.accumulated_depreciation = round2(a.accumulated_depreciation + amount);
            a.last_depreciation_period = period.to_string();
            total = money::add(total, amount);
            count += 1;
        }
        if count == 0 {
            return Err(format!("Nothing left to depreciate for {period}"));
        }
        let lines = vec![(self.acct("6400")?, total, 0.0), (self.acct("1590")?, 0.0, total)];
        self.post_je(&period_end(period), &format!("Depreciation {period}"), "Assets", &format!("DEP-{period}"), lines)?;
        Ok(Outcome::new(format!("Depreciation for {period}: {count} assets, {total:.2}"), Some(EntityKind::Asset), None))
    }
}
