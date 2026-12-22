//! Accounting core: journal entries, posting invoices and bills, payments,
//! stock adjustments and depreciation.

use chrono::NaiveDate;

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::numbering::DocSeq;
use crate::records::Hooks;
use crate::tax::Part;
use crate::util::*;
use crate::money::{self, SumExact};

/// Control accounts: their balance is the sum of open documents (customer
/// invoices, vendor bills, stock, goods received but not billed), so only
/// those documents post to them. For each, what to enter instead.
pub(crate) const CONTROL_ACCOUNTS: [(&str, &str); 5] = [
    ("1100", "customer invoices, credit notes (customer returns) and customer payments"),
    ("1200", "stock adjustments, goods receipts, deliveries and work orders"),
    ("2000", "vendor bills and vendor payments"),
    ("2050", "goods receipts and the bills of purchase orders"),
    ("1250", "work orders made by routings (materials, time, finished goods and variances)"),
];

/// Why an account cannot be posted to by hand, if it is a control account.
pub(crate) fn control_account_refusal(acc: &Account) -> Option<String> {
    let (_, docs) = CONTROL_ACCOUNTS.iter().find(|(code, _)| *code == acc.code)?;
    Some(format!(
        "{} {} is a control account: only {docs} post to it, so that it always agrees with the open documents. Enter the matching document instead (balances from a previous system: as invoices, bills or a stock adjustment dated before the start).",
        acc.code, acc.name
    ))
}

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
        let lines = lines
            .into_iter()
            .map(|(a, d, c)| JournalLine { account_id: Some(a), debit: d, credit: c, ..Default::default() })
            .collect();
        self.post_je_lines(date, memo, source, reference, lines)
    }

    /// Post a balanced journal entry of full lines (with cost centers,
    /// projects and tax codes). Amounts are rounded to cents and zero lines
    /// dropped; returns `None` when nothing remains to post.
    pub(crate) fn post_je_lines(&mut self, date: &str, memo: &str, source: &str, reference: &str, lines: Vec<JournalLine>) -> Result<Option<Id>, String> {
        let lines: Vec<JournalLine> = lines
            .into_iter()
            .map(|l| JournalLine { debit: round2(l.debit), credit: round2(l.credit), ..l })
            .filter(|l| money::cents(l.debit) != 0 || money::cents(l.credit) != 0)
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

    /// Refuse postings in a closed period. Dates are compared as calendar
    /// dates, so a time of day on the last closed day does not slip through.
    pub(crate) fn check_open(&self, date: &str) -> Result<(), String> {
        let Some(day) = parse_date(date) else {
            return Err(match date.trim() {
                "" => "A posting needs a date".into(),
                d => format!("'{d}' is not a valid date; enter it like 2026-12-31"),
            });
        };
        if let Some(closed) = self.closed_until() {
            if day <= closed {
                return Err(format!(
                    "The books are closed up to {}. Use a later date, or ask an administrator to reopen the period.",
                    fmt_iso(closed)
                ));
            }
        }
        Ok(())
    }

    /// The last day of the closed periods, if any are closed.
    pub(crate) fn closed_until(&self) -> Option<NaiveDate> {
        parse_date(&self.settings.books_closed_until)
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
        // A closed fiscal year's result is in retained earnings: postings in
        // it would stay out of that. Its closing is taken back first.
        if let Some(y) = self.settings.finance.year_ends.iter().filter(|y| until < y.end.as_str()).max_by_key(|y| y.year) {
            return Err(format!("Fiscal year {} is closed (up to {}): reopen the fiscal year first", y.year, y.end));
        }
        if !reopening {
            // Drafts in the period could never be posted afterwards.
            let closes = |date: &str| parse_date(date).is_some_and(|d| fmt_iso(d).as_str() <= until);
            let drafts: Vec<String> = self
                .invoices
                .iter()
                .filter(|d| d.status == InvoiceStatus::Draft && closes(&d.date))
                .map(|d| format!("invoice {}", d.title()))
                .chain(self.bills.iter().filter(|d| d.status == InvoiceStatus::Draft && closes(&d.date)).map(|d| format!("bill {}", d.title())))
                .chain(self.journal_entries.iter().filter(|d| d.status == DocStatus::Draft && closes(&d.date)).map(|d| d.number.clone()))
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
        // The same lines with their cost centers and texts, so that reports by
        // cost center go back to zero as well.
        if let Some(m) = mirror.and_then(|m| self.get_mut::<JournalEntry>(m)) {
            m.lines = je
                .lines
                .iter()
                .map(|l| JournalLine { debit: round2(l.credit), credit: round2(l.debit), amount_currency: -l.amount_currency, ..l.clone() })
                .filter(|l| l.debit != 0.0 || l.credit != 0.0)
                .collect();
        }
        if let Some(j) = self.get_mut::<JournalEntry>(je.id) {
            j.reversed_by = mirror;
        }
        Ok(())
    }

    pub(crate) fn post_adjustment(&mut self, move_id: Id) -> Result<(), String> {
        let m = self.get::<StockMove>(move_id).cloned().ok_or("Stock move not found")?;
        if let Some(p) = m.product_id.filter(|_| m.quantity > 0.0) {
            self.average_in(p, m.quantity, m.unit_cost);
        }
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
        if let Some(why) = je.lines.iter().filter_map(|l| l.account_id.and_then(|a| self.get::<Account>(a))).find_map(|a| self.manual_posting_refusal(a, true)) {
            return Err(why);
        }
        let (dr, cr) = (je.total_debit(), je.total_credit());
        if dr <= 0.0 || !same_amount(dr, cr) {
            return Err(format!("Debits ({dr:.2}) must equal credits ({cr:.2})"));
        }
        if let Some(j) = self.get_mut::<JournalEntry>(id) {
            j.status = DocStatus::Posted;
        }
        // An accrual: taken back on the first day of the next month.
        let mut note = String::new();
        if je.auto_reverse {
            let on = add_months(&month_start(&je.date), 1);
            self.reverse_je(Some(id), &on, &format!("Reversal of accrual {}", je.number))?;
            note = format!(", reversed on {on}");
        }
        Ok(Outcome::new(format!("{} posted{note}", je.number), Some(EntityKind::JournalEntry), Some(id)))
    }

    pub fn post_invoice(&mut self, id: Id) -> Result<Outcome, String> {
        let mut inv = self.get::<Invoice>(id).cloned().ok_or("Invoice not found")?;
        if inv.status != InvoiceStatus::Draft {
            return Err("Only draft invoices can be posted".into());
        }
        if inv.lines.is_empty() {
            return Err("The invoice has no lines".into());
        }
        let total = totals(&inv.lines).2;
        if money::cents(total) <= 0 {
            return Err(format!(
                "{} totals {total:.2}: an invoice must come to more than zero. Money owed back to a customer is a credit note (Credit note on the invoice, or a customer return).",
                inv.title()
            ));
        }
        self.check_invoice_tax(&inv)?;
        // The number is given now, in the order invoices are posted. One that
        // already has a number (from an older version) keeps it.
        if inv.number.trim().is_empty() {
            self.check_open(&inv.date)?;
            inv.number = self.next_doc_number(DocSeq::Invoice, &inv.date);
        }
        let customer = inv.customer_id.map(|c| self.title_of(EntityKind::Customer, c)).unwrap_or_default();
        // In another currency: booked at the rate entered, else of its date.
        let foreign = self.is_foreign(&inv.currency);
        let rate = if foreign { self.posting_rate(&inv.currency, inv.exchange_rate, &inv.date, "invoice")? } else { 0.0 };
        // Revenue per line (account, cost center, project) and VAT per code.
        let mut parts = self.sale_parts(&inv.lines, inv.project_id)?;
        let receivables = self.acct("1100")?;
        parts.push(Part::plain(receivables, total));
        let company_total = if foreign { crate::currency::convert_parts(&mut parts, rate, receivables, None) } else { 0.0 };
        self.check_subledger_open(true, &inv.date)?;
        let je = self.post_parts(&inv.date, &format!("Invoice {} · {customer}", inv.number), "Sales", &inv.number, parts)?;
        if foreign {
            self.tag_currency(je, receivables, &inv.currency, total);
        }
        if let Some(i) = self.get_mut::<Invoice>(id) {
            i.number = inv.number.clone();
            i.status = InvoiceStatus::Posted;
            i.journal_id = je;
            if foreign {
                i.exchange_rate = rate;
                i.company_total = company_total;
                i.paid_company = 0.0;
            }
        }
        // Revenue of a service period over several months (if the company defers it).
        let note = self.defer_invoice(id)?;
        Ok(Outcome::new(format!("{} posted{note}", inv.number), Some(EntityKind::Invoice), Some(id)))
    }

    pub fn post_bill(&mut self, id: Id) -> Result<Outcome, String> {
        let mut bill = self.get::<Bill>(id).cloned().ok_or("Bill not found")?;
        if bill.status != InvoiceStatus::Draft {
            return Err("Only draft bills can be posted".into());
        }
        if bill.lines.is_empty() {
            return Err("The bill has no lines".into());
        }
        let total = totals(&bill.lines).2;
        if money::cents(total) <= 0 {
            return Err(format!(
                "{} totals {total:.2}: a bill must come to more than zero. For money the vendor owes you, enter the vendor's credit note: a new vendor bill with Vendor credit note ticked (against the bill it corrects, or on its own).",
                bill.title()
            ));
        }
        if bill.number.trim().is_empty() {
            self.check_open(&bill.date)?;
            let seq = if bill.credit_note { DocSeq::VendorCredit } else { DocSeq::Bill };
            bill.number = self.next_doc_number(seq, &bill.date);
        }
        self.check_subledger_open(false, &bill.date)?;
        let foreign = self.is_foreign(&bill.currency);
        if bill.credit_note {
            return self.post_vendor_credit(bill, total);
        }
        let rate = if foreign { self.posting_rate(&bill.currency, bill.exchange_rate, &bill.date, "bill")? } else { 0.0 };
        // Goods received for a purchase order are already in the books
        // against GR/IR clearing (2050): the bill settles that.
        let fixed = if bill.purchase_order_id.is_some() { Some(self.acct("2050")?) } else { None };
        let vendor = bill.vendor_id.map(|v| self.title_of(EntityKind::Vendor, v)).unwrap_or_default();
        let mut parts = self.purchase_parts(&bill.lines, fixed, bill.expense_account_id, bill.vendor_id)?;
        let payables = self.acct("2000")?;
        parts.push(Part::plain(payables, -total));
        let company_total = if foreign { -crate::currency::convert_parts(&mut parts, rate, payables, None) } else { 0.0 };
        let je = self.post_parts(&bill.date, &format!("Bill {} · {vendor}", bill.number), "Purchasing", &bill.number, parts)?;
        if foreign {
            self.tag_currency(je, payables, &bill.currency, -total);
        }
        if let Some(b) = self.get_mut::<Bill>(id) {
            b.number = bill.number.clone();
            b.status = InvoiceStatus::Posted;
            b.journal_id = je;
            if foreign {
                b.exchange_rate = rate;
                b.company_total = company_total;
                b.paid_company = 0.0;
            }
        }
        Ok(Outcome::new(format!("{} posted", bill.number), Some(EntityKind::Bill), Some(id)))
    }

    /// Post a vendor's credit note: it first settles what the bill it credits
    /// still has open (accounts payable); the rest stays as a credit with the
    /// vendor (account 1450) until it is set against other bills or the
    /// vendor pays it back ([`Database::settle_vendor_credit`]). In another
    /// currency it is in the currency of the bill it credits and booked at
    /// that bill's rate (else at the rate of its date), as a customer's
    /// credit note is: what it sets against the bill takes the bill's booked
    /// value off payables, what is kept stays at that rate.
    fn post_vendor_credit(&mut self, credit: Bill, total: f64) -> Result<Outcome, String> {
        let id = credit.id;
        let target = credit.credits_bill_id.and_then(|b| self.get::<Bill>(b)).cloned();
        if let Some(b) = &target {
            if b.status == InvoiceStatus::Draft || b.status == InvoiceStatus::Cancelled || b.credit_note {
                return Err(format!("Bill {} is not posted: there is nothing to credit. Post it first, or remove it from the credit note.", b.title()));
            }
            let (mine, theirs) = (self.currency_of(&credit.currency).to_uppercase(), self.currency_of(&b.currency).to_uppercase());
            if mine != theirs {
                return Err(format!("{} is in {mine}, but bill {} is in {theirs}: enter the credit note in {theirs}", credit.title(), b.title()));
            }
        }
        let foreign = self.is_foreign(&credit.currency);
        let rate = match target.as_ref().filter(|b| foreign && b.at_rate()) {
            Some(b) => b.exchange_rate,
            None if foreign => self.posting_rate(&credit.currency, credit.exchange_rate, &credit.date, "credit note")?,
            None => 0.0,
        };
        // What it credits: its lines' accounts, else its own account, else
        // the credited bill's costs (of a purchase order: cost of goods sold).
        let account = match credit.expense_account_id.filter(|a| self.get::<Account>(*a).is_some()) {
            Some(a) => Some(a),
            None => match &target {
                Some(b) if b.purchase_order_id.is_some() => Some(self.acct("5000")?),
                Some(b) => b.expense_account_id.filter(|a| self.get::<Account>(*a).is_some()),
                None => None,
            },
        };
        let applied = round2(target.as_ref().map_or(0.0, |b| b.open_amount().min(total).max(0.0)));
        let kept = round2(total - applied);
        // The bill's postings in reverse: costs, input VAT, VAT owed.
        let mut parts: Vec<Part> = self.purchase_parts(&credit.lines, None, account, credit.vendor_id)?.into_iter().map(Part::negated).collect();
        let payables = if applied > 0.0 { Some(self.acct("2000")?) } else { None };
        let credits = if kept > 0.0 { Some(self.standard_acct(crate::seed::VENDOR_CREDITS)?) } else { None };
        if let Some(a) = payables {
            parts.push(Part::plain(a, applied));
        }
        if let Some(a) = credits {
            parts.push(Part::plain(a, kept));
        }
        let (mut applied_company, mut kept_company) = (applied, kept);
        if foreign {
            applied_company = target
                .as_ref()
                .filter(|_| applied > 0.0)
                .map_or(0.0, |b| crate::fx_bank::booked_share(b.total_company(), b.paid_company, b.total(), b.open_amount(), applied));
            // Payables take the bill's booked value; without them the credit kept takes what balances.
            if let Some(a) = payables {
                crate::currency::convert_parts(&mut parts, rate, a, Some(applied_company));
            } else if let Some(a) = credits {
                crate::currency::convert_parts(&mut parts, rate, a, None);
            }
            kept_company = credits.map_or(0.0, |a| money::sum(parts.iter().filter(|p| p.account == a).map(|p| p.amount)));
        }
        let vendor = credit.vendor_id.map(|v| self.title_of(EntityKind::Vendor, v)).unwrap_or_default();
        let je = self.post_parts(&credit.date, &format!("Vendor credit note {} · {vendor}", credit.number), "Purchasing", &credit.number, parts)?;
        if foreign {
            for (account, amount) in [(payables, applied), (credits, kept)] {
                if let Some(a) = account {
                    self.tag_currency(je, a, &credit.currency, amount);
                }
            }
        }
        let mut msg = format!("{} posted: credit of {total:.2}", credit.number);
        if foreign {
            msg = format!("{msg} {}", credit.currency);
        }
        if let Some(b) = target.as_ref().filter(|_| applied > 0.0) {
            self.settle_bill_by_credit(b.id, applied);
            if foreign {
                if let Some(x) = self.get_mut::<Bill>(b.id) {
                    x.paid_company = money::add(x.paid_company, applied_company);
                }
            }
            msg = format!("{msg}, {applied:.2} set against bill {}", b.number);
        }
        if kept > 0.0 {
            msg.push_str(&format!(
                "{}{kept:.2} kept as credit with the vendor (set it against other bills or record the vendor's refund)",
                if applied > 0.0 { "; " } else { ", " }
            ));
        }
        if let Some(c) = self.get_mut::<Bill>(id) {
            c.number = credit.number.clone();
            c.journal_id = je;
            c.paid = applied;
            c.status = if same_amount(applied, total) { InvoiceStatus::Paid } else if applied > 0.0 { InvoiceStatus::Partial } else { InvoiceStatus::Posted };
            if foreign {
                c.exchange_rate = rate;
                c.company_total = money::add(applied_company, kept_company);
                c.paid_company = applied_company;
            }
        }
        Ok(Outcome::new(msg, Some(EntityKind::Bill), Some(id)))
    }

    /// A bill settled by `amount` of vendor credit.
    fn settle_bill_by_credit(&mut self, bill: Id, amount: f64) {
        if let Some(b) = self.get_mut::<Bill>(bill) {
            b.paid = round2(b.paid + amount);
            b.credited = round2(b.credited + amount);
            b.status = if same_amount(b.paid, b.total()) { InvoiceStatus::Paid } else { InvoiceStatus::Partial };
        }
    }

    /// Use what is left of a vendor credit note: set it against the vendor's
    /// open bills, oldest due first, or (`refund`) record that the vendor
    /// paid it back into bank account `bank` (empty: the default one; of a
    /// credit note in another currency, its first account in that currency).
    pub(crate) fn settle_vendor_credit(&mut self, ctx: &Ctx, id: Id, refund: bool, bank: &str) -> Result<Outcome, String> {
        let credit = self.get::<Bill>(id).cloned().ok_or("Vendor credit note not found")?;
        if !credit.credit_note {
            return Err(format!("{} is a bill, not a vendor credit note", credit.title()));
        }
        let left = credit.credit_left();
        if left <= 0.0 {
            return Err(match credit.status {
                InvoiceStatus::Draft => "Post the credit note first".to_string(),
                _ => format!("Nothing is left of {} to use", credit.number),
            });
        }
        // In another currency: with the exchange difference (crate::fx_bank).
        if credit.at_rate() && self.is_foreign(&credit.currency) {
            return self.settle_foreign_vendor_credit(ctx, credit, refund, bank);
        }
        let vendor = credit.vendor_id.map(|v| self.title_of(EntityKind::Vendor, v)).unwrap_or_default();
        let credits = self.standard_acct(crate::seed::VENDOR_CREDITS)?;
        if refund {
            let key = self.bank_key(bank)?;
            // Money in the company's currency goes into an account in it.
            let into = self.bank_currency(&key);
            if !into.is_empty() {
                return Err(format!("Bank account {} is in {into}, and {} is in {}: choose an account in {}", self.bank_account(&key).label(), credit.number, self.company_currency(), self.company_currency()));
            }
            let payment = Payment {
                date: ctx.today.clone(),
                direction: PaymentDirection::Incoming,
                amount: left,
                method: "Bank transfer".into(),
                reference: credit.number.clone(),
                bank_account: key,
                vendor_id: credit.vendor_id,
                ..Default::default()
            };
            self.book_payment(payment, credits, &format!("Refund of vendor credit {} · {vendor}", credit.number), "Purchasing", Some(&credit.number))?;
            if let Some(c) = self.get_mut::<Bill>(id) {
                c.paid = round2(c.paid + left);
                c.refunded = round2(c.refunded + left);
                c.status = InvoiceStatus::Paid;
            }
            return Ok(Outcome::new(format!("{left:.2} received back from {vendor} for {}", credit.number), Some(EntityKind::Bill), Some(id)));
        }
        let mut open: Vec<Bill> = self
            .bills
            .iter()
            .filter(|b| b.vendor_id == credit.vendor_id && !b.credit_note && b.open_amount() > 0.0 && !b.at_rate())
            .cloned()
            .collect();
        open.sort_by_key(|b| (b.due_date.clone(), b.id));
        if open.is_empty() {
            return Err(format!("{vendor} has no open bills to set the credit against. When the vendor pays it back, use Refund received."));
        }
        let payables = self.acct("2000")?;
        let (mut rest, mut used) = (left, Vec::new());
        for b in open {
            if rest <= 0.0 {
                break;
            }
            let amount = round2(b.open_amount().min(rest));
            self.post_je(&ctx.today, &format!("Vendor credit {} set against bill {}", credit.number, b.number), "Purchasing", &credit.number, vec![(payables, amount, 0.0), (credits, 0.0, amount)])?;
            self.settle_bill_by_credit(b.id, amount);
            rest = round2(rest - amount);
            used.push(format!("{} ({amount:.2})", b.number));
        }
        let applied = round2(left - rest);
        if let Some(c) = self.get_mut::<Bill>(id) {
            c.paid = round2(c.paid + applied);
            c.status = if same_amount(c.paid, c.total()) { InvoiceStatus::Paid } else { InvoiceStatus::Partial };
        }
        let mut msg = format!("{applied:.2} of {} set against {}", credit.number, used.join(", "));
        if rest > 0.0 {
            msg.push_str(&format!("; {rest:.2} is still left"));
        }
        Ok(Outcome::new(msg, Some(EntityKind::Bill), Some(id)))
    }

    /// Pay approved expense claims out to the employees from the bank
    /// (none named: all that are waiting). Each claim is one payment, so its
    /// bank line can be matched.
    pub(crate) fn pay_expenses(&mut self, ctx: &Ctx, ids: &[Id], date: &str) -> Result<Outcome, String> {
        let date = match date.trim() {
            "" => ctx.today.clone(),
            d => canonical_date(d).ok_or_else(|| format!("'{d}' is not a valid payment date; enter it like 2026-12-31"))?,
        };
        let claims: Vec<ExpenseClaim> = if ids.is_empty() {
            self.expense_claims.iter().filter(|c| c.to_pay()).cloned().collect()
        } else {
            let mut list = Vec::new();
            for id in ids {
                let c = self.get::<ExpenseClaim>(*id).cloned().ok_or_else(|| format!("Expense claim #{id} not found"))?;
                if !c.paid_on.is_empty() {
                    return Err(format!("{} was already paid on {}", c.number, c.paid_on));
                }
                if !c.to_pay() {
                    return Err(format!("{} is not approved, so it cannot be paid", c.number));
                }
                if !list.iter().any(|x: &ExpenseClaim| x.id == c.id) {
                    list.push(c);
                }
            }
            list
        };
        if claims.is_empty() {
            return Err("No approved expense claims are waiting to be paid".into());
        }
        let total = self.pay_claims(&claims, &date, "HR")?;
        let what = if claims.len() == 1 { claims[0].number.clone() } else { format!("{} expense claims", claims.len()) };
        Ok(Outcome::new(format!("{what} paid out: {total:.2}"), Some(EntityKind::ExpenseClaim), claims.first().filter(|_| claims.len() == 1).map(|c| c.id)))
    }

    /// Pay claims from the bank and mark them paid; returns the total.
    pub(crate) fn pay_claims(&mut self, claims: &[ExpenseClaim], date: &str, source: &str) -> Result<f64, String> {
        let reimbursements = self.acct("2400")?;
        let mut total = 0.0;
        for c in claims {
            let who = c.employee_id.map(|e| self.title_of(EntityKind::Employee, e)).unwrap_or_default();
            self.pay_out(date, c.amount, reimbursements, &format!("Expense claim {} · {who}", c.number), source, &c.number)?;
            if let Some(x) = self.get_mut::<ExpenseClaim>(c.id) {
                x.paid_on = date.to_string();
            }
            total = money::add(total, c.amount);
        }
        Ok(round2(total))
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
        let date = match date.trim() {
            "" => ctx.today.clone(),
            d => canonical_date(d).ok_or_else(|| format!("'{d}' is not a valid payment date; enter it like 2026-12-31"))?,
        };
        let method = if method.trim().is_empty() { "Bank transfer".to_string() } else { method };
        let incoming = direction == PaymentDirection::Incoming;
        // A document in another currency: the bank books the amount at the
        // rate of the payment's date, the difference is an exchange gain or loss.
        let foreign = if incoming { self.get::<Invoice>(doc_id).is_some_and(|i| i.at_rate()) } else { self.get::<Bill>(doc_id).is_some_and(|b| b.at_rate()) };
        if foreign {
            let d = if incoming { crate::banking::Doc::Invoice(doc_id) } else { crate::banking::Doc::Bill(doc_id) };
            let number = if incoming { self.title_of(EntityKind::Invoice, doc_id) } else { self.title_of(EntityKind::Bill, doc_id) };
            let pid = self.settle_document_at(d, amount, None, PaymentKind::Bank, &date, "", &reference, &method)?;
            let fx = self.fx_note(pid);
            let note = self.after_registered_payment(incoming, doc_id, &date)?;
            let kind = if incoming { EntityKind::Invoice } else { EntityKind::Bill };
            return Ok(Outcome::new(format!("Payment of {amount:.2} recorded for {number}{fx}{note}"), Some(kind), Some(doc_id)));
        }
        let (kind, number, open) = if incoming {
            let inv = self.get::<Invoice>(doc_id).ok_or("Invoice not found")?;
            (EntityKind::Invoice, inv.number.clone(), inv.open_amount())
        } else {
            let bill = self.get::<Bill>(doc_id).ok_or("Bill not found")?;
            (EntityKind::Bill, bill.number.clone(), bill.open_amount())
        };
        if open <= 0.0 {
            return Err(format!("This {} has no open amount (is it posted?)", if incoming { "invoice" } else { "bill" }));
        }
        if amount > open + 0.005 {
            return Err(format!("Amount exceeds the open balance of {open:.2}"));
        }
        let payment = Payment {
            date: date.clone(),
            direction,
            invoice_id: incoming.then_some(doc_id),
            bill_id: (!incoming).then_some(doc_id),
            amount,
            method,
            reference,
            ..Default::default()
        };
        let (account, memo) = if incoming { ("1100", "Customer payment for") } else { ("2000", "Vendor payment for") };
        self.book_payment(payment, self.acct(account)?, &format!("{memo} {number}"), "Payments", None)?;
        let settle = |paid: &mut f64, status: &mut InvoiceStatus, total: f64| {
            *paid = round2(*paid + amount);
            *status = if same_amount(*paid, total) { InvoiceStatus::Paid } else { InvoiceStatus::Partial };
        };
        if incoming {
            if let Some(i) = self.get_mut::<Invoice>(doc_id) {
                let total = i.total();
                settle(&mut i.paid, &mut i.status, total);
            }
        } else if let Some(b) = self.get_mut::<Bill>(doc_id) {
            let total = b.total();
            settle(&mut b.paid, &mut b.status, total);
        }
        // Closed receivables or payables; the early-payment discount when
        // this leaves exactly the discount open.
        let note = self.after_registered_payment(incoming, doc_id, &date)?;
        Ok(Outcome::new(format!("Payment of {amount:.2} recorded for {number}{note}"), Some(kind), Some(doc_id)))
    }

    /// Record a payment and post it: the bank account against `account`.
    /// Everything JERP pays or receives goes through here, so that its bank
    /// statement line can be matched. The journal entry refers to
    /// `je_reference`, or to the payment itself.
    fn book_payment(&mut self, p: Payment, account: Id, memo: &str, source: &str, je_reference: Option<&str>) -> Result<(), String> {
        let bank = self.bank_ledger(&p.bank_account)?;
        let (date, amount) = (p.date.clone(), p.amount);
        let lines = match p.direction {
            PaymentDirection::Incoming => vec![(bank, amount, 0.0), (account, 0.0, amount)],
            PaymentDirection::Outgoing => vec![(account, amount, 0.0), (bank, 0.0, amount)],
        };
        let pid = self.add(p);
        let number = self.get::<Payment>(pid).map(|p| p.number.clone()).unwrap_or_default();
        let je = self.post_je(&date, memo, source, je_reference.unwrap_or(&number), lines)?;
        if let Some(p) = self.get_mut::<Payment>(pid) {
            p.journal_id = je;
        }
        Ok(())
    }

    /// Pay money out for something other than a bill (a refund, salaries, a
    /// repair), booked to `account`. `reference` names what was paid.
    pub(crate) fn pay_out(&mut self, date: &str, amount: f64, account: Id, memo: &str, source: &str, reference: &str) -> Result<(), String> {
        let payment = Payment {
            date: date.to_string(),
            direction: PaymentDirection::Outgoing,
            amount: round2(amount),
            method: "Bank transfer".into(),
            reference: reference.to_string(),
            ..Default::default()
        };
        self.book_payment(payment, account, memo, source, Some(reference))
    }

    /// The month of a payroll or depreciation run. Months that have not
    /// started yet are refused: their staff, salaries and assets can change.
    pub(crate) fn run_month(ctx: &Ctx, period: &str) -> Result<AccountingPeriod, String> {
        let month = AccountingPeriod::parse(period).ok_or("Period must look like 2026-12")?;
        match AccountingPeriod::of_date(&ctx.today) {
            Some(now) if month > now => Err(format!("{month} has not started yet. Choose a month up to {now}.")),
            _ => Ok(month),
        }
    }

    /// Charge every asset for all months since its last run (or since its
    /// purchase) up to `period`, so a skipped month is not lost.
    pub(crate) fn run_depreciation(&mut self, ctx: &Ctx, period: &str) -> Result<Outcome, String> {
        let month = Self::run_month(ctx, period)?;
        let period = &month.to_string();
        let mut total = 0.0;
        let mut count = 0;
        // The accounts of each asset class (Company settings → Finance).
        let mut classes: std::collections::BTreeMap<String, (Id, Id, Id)> = std::collections::BTreeMap::new();
        let names: std::collections::BTreeSet<String> = self.assets.iter().map(|a| a.asset_class.clone()).collect();
        for c in names {
            let accounts = self.asset_accounts(&c)?;
            classes.insert(c, accounts);
        }
        let mut by_accounts: std::collections::BTreeMap<(Id, Id), f64> = std::collections::BTreeMap::new();
        for a in self.assets.iter_mut() {
            let Some(amount) = depreciation_due(a, month) else { continue };
            a.accumulated_depreciation = round2(a.accumulated_depreciation + amount);
            a.last_depreciation_period = period.to_string();
            total = money::add(total, amount);
            count += 1;
            if let Some((_, accumulated, expense)) = classes.get(&a.asset_class) {
                let e = by_accounts.entry((*expense, *accumulated)).or_insert(0.0);
                *e = money::add(*e, amount);
            }
        }
        if count == 0 {
            return Err(format!("Nothing left to depreciate for {period}"));
        }
        let mut lines = Vec::new();
        for ((expense, accumulated), amount) in by_accounts {
            lines.push((expense, amount, 0.0));
            lines.push((accumulated, 0.0, amount));
        }
        self.post_je(&period_end(period), &format!("Depreciation {period}"), "Assets", &format!("DEP-{period}"), lines)?;
        Ok(Outcome::new(format!("Depreciation for {period}: {count} assets, {total:.2}"), Some(EntityKind::Asset), None))
    }
}

/// The depreciation `a` is due for all months since its last run (or since
/// its purchase) up to `month`; `None` when it has nothing left to charge.
pub(crate) fn depreciation_due(a: &Asset, month: AccountingPeriod) -> Option<f64> {
    let bought = AccountingPeriod::of_date(&a.purchase_date);
    let last = AccountingPeriod::parse(&a.last_depreciation_period);
    if a.status != AssetStatus::Active || bought.is_some_and(|p| p > month) || last.is_some_and(|p| p >= month) {
        return None;
    }
    let remaining = round2(a.cost - a.salvage_value - a.accumulated_depreciation);
    if remaining <= 0.004 {
        return None;
    }
    // Months in use so far, the purchase month included.
    let age = bought.map_or(1, |b| month.months_since(b) + 1);
    let monthly = a.monthly_depreciation();
    let months = match last {
        Some(l) => month.months_since(l),
        None if a.accumulated_depreciation == 0.0 => age,
        // Taken over with earlier depreciation: that covers as many
        // months as it amounts to; the months since are charged now.
        None if monthly > 0.0 => (age - ((a.accumulated_depreciation + 0.005) / monthly).floor() as i64).max(1),
        None => 1,
    };
    // The last month takes the rest, with the cents lost to rounding.
    let amount = if age >= i64::from(a.useful_life_months) { remaining } else { round2(monthly * months as f64).min(remaining) };
    Some(amount)
}
