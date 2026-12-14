//! Operations beyond the core document flows:
//!
//! * **Finance** – bank statement import and reconciliation, payment
//!   reminders (dunning), budgets versus actuals and the VAT return.
//! * **Sales** – price lists, customer returns with credit notes, recurring
//!   contracts with automatic billing and renewal, sales quotas.
//! * **Supply chain** – purchase requisitions with approval and material
//!   requirements planning (MRP) that suggests purchase and work orders.
//! * **Quality & maintenance** – inspections, equipment with preventive
//!   service intervals and maintenance orders.
//! * **Projects** – invoicing billable time.
//! * **Collaboration** – comments on any record and knowledge suggestions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::records::Hooks;
use crate::schema::humanize;
use crate::util::*;
use crate::money::SumExact;

// ───────────────────────────── result types ─────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BankSummary {
    /// Balance of the bank account in the books.
    pub book_balance: f64,
    pub lines: usize,
    pub unmatched: usize,
    pub unmatched_in: f64,
    pub unmatched_out: f64,
    /// Payments in the books that no statement line has confirmed yet.
    pub open_payments: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BudgetRow {
    pub id: Id,
    pub name: String,
    pub account: String,
    pub cost_center: String,
    pub budget: f64,
    /// Budget for the months elapsed so far this year.
    pub budget_to_date: f64,
    pub actual: f64,
    /// Positive = under budget (good for costs).
    pub variance: f64,
    pub used_pct: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VatReturn {
    pub from: String,
    pub to: String,
    pub sales_net: f64,
    pub output_vat: f64,
    pub purchases_net: f64,
    pub input_vat: f64,
    /// Positive = to pay to the tax office, negative = refund.
    pub payable: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MrpRow {
    pub product_id: Id,
    pub sku: String,
    pub name: String,
    pub unit: String,
    pub on_hand: f64,
    pub demand: f64,
    pub supply: f64,
    pub projected: f64,
    pub reorder_level: f64,
    pub suggested: f64,
    /// "Buy", "Make" or "" when nothing is needed.
    pub action: String,
    pub vendor_id: Option<Id>,
    pub bom_id: Option<Id>,
    pub due: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QuotaRow {
    pub quota_id: Id,
    pub user_id: Option<Id>,
    pub user: String,
    pub period: String,
    pub target: f64,
    pub won: f64,
    pub pct: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ContractStats {
    pub active: usize,
    pub mrr: f64,
    pub arr: f64,
    pub expiring_30: usize,
    /// Periods that are due for billing today.
    pub to_bill: usize,
}

// ───────────────────────────── helpers ─────────────────────────────

/// Split one CSV line, honouring double quotes.
fn split_csv(line: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => out.push(std::mem::take(&mut cur).trim().to_string()),
            c => cur.push(c),
        }
    }
    out.push(cur.trim().to_string());
    out
}

/// `2026-12-01`, `01.12.2026` or `01/12/2026` → `2026-12-01`.
fn norm_date(s: &str) -> Option<String> {
    let s = s.trim();
    if parse_date(s).is_some() {
        return Some(s[..10].to_string());
    }
    let parts: Vec<&str> = s.split(['.', '/']).collect();
    if parts.len() == 3 && parts[2].len() == 4 {
        let iso = format!("{}-{:0>2}-{:0>2}", parts[2], parts[1], parts[0]);
        return parse_date(&iso).map(|_| iso);
    }
    None
}

/// `1,234.56`, `1.234,56`, `-45`, `€ 12,00` → number.
fn parse_amount(s: &str) -> Option<f64> {
    let mut t: String = s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+')).collect();
    if t.is_empty() {
        return None;
    }
    match (t.rfind('.'), t.rfind(',')) {
        (Some(d), Some(c)) if c > d => t = t.replace('.', "").replace(',', "."),
        (Some(_), Some(_)) => t = t.replace(',', ""),
        (None, Some(_)) => t = t.replace(',', "."),
        _ => {}
    }
    t.parse::<f64>().ok().map(round2)
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .map(str::to_string)
        .collect()
}

/// Most renewals of one contract in a single billing run (a safety limit:
/// dates far in the past would otherwise create years of renewals at once).
const MAX_RENEWALS: usize = 100;

impl Database {
    // ───────────────────────── generic hooks ─────────────────────────

    pub(crate) fn after_save_ops(&mut self, ctx: &Ctx, kind: EntityKind, id: Id, is_new: bool) {
        let me = self.user_by_name(&ctx.user).map(|u| u.id);
        match kind {
            EntityKind::Comment if is_new => {
                if let Some(c) = self.get_mut::<Comment>(id) {
                    c.author = ctx.user.clone();
                    c.at = ctx.now.clone();
                }
            }
            EntityKind::Contract => {
                if let Some(c) = self.get_mut::<Contract>(id) {
                    if c.owner_id.is_none() {
                        c.owner_id = me;
                    }
                }
            }
            EntityKind::Requisition if is_new => {
                if let Some(r) = self.get_mut::<Requisition>(id) {
                    if r.requested_by.is_none() {
                        r.requested_by = me;
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn on_delete_ops(&mut self, kind: EntityKind, id: Id) {
        self.comments.retain(|c| !(c.record_kind == kind && c.record_id == id));
        if kind == EntityKind::Invoice {
            self.release_time(id);
        }
    }

    /// Time entries billed on an invoice become billable again.
    pub(crate) fn release_time(&mut self, invoice_id: Id) {
        for t in self.time_entries.iter_mut().filter(|t| t.invoice_id == Some(invoice_id)) {
            t.invoice_id = None;
        }
    }

    pub(crate) fn set_ops_stage(&mut self, ctx: &Ctx, kind: EntityKind, id: Id, stage: &str) -> Result<Outcome, String> {
        match kind {
            EntityKind::Inspection => {
                let s = InspectionStatus::parse(stage).ok_or("Unknown result")?;
                let i = self.get_mut::<Inspection>(id).ok_or("Inspection not found")?;
                if i.status != InspectionStatus::Planned && s != InspectionStatus::Planned {
                    return Err("This inspection already has a result".into());
                }
                i.status = s;
                let n = i.number.clone();
                Ok(Outcome::new(format!("{n}: {}", humanize(s.as_str()).to_lowercase()), Some(kind), Some(id)))
            }
            EntityKind::MaintenanceOrder => match stage {
                "Done" => self.complete_maintenance(ctx, id),
                "InProgress" => {
                    let m = self.get_mut::<MaintenanceOrder>(id).ok_or("Maintenance order not found")?;
                    if m.status != WoStatus::Planned {
                        return Err("Only planned orders can be started".into());
                    }
                    m.status = WoStatus::InProgress;
                    let (n, eq, corrective) = (m.number.clone(), m.equipment_id, m.kind == MaintenanceKind::Corrective);
                    if corrective {
                        if let Some(e) = eq.and_then(|e| self.get_mut::<Equipment>(e)) {
                            e.status = EquipmentStatus::Down;
                        }
                    }
                    Ok(Outcome::new(format!("{n} started"), Some(kind), Some(id)))
                }
                _ => Err("Unknown status".into()),
            },
            EntityKind::Contract => {
                let s = ContractStatus::parse(stage).ok_or("Unknown status")?;
                if s != ContractStatus::Active {
                    return Err("Use Cancel to end a contract".into());
                }
                let c = self.get_mut::<Contract>(id).ok_or("Contract not found")?;
                match c.status {
                    ContractStatus::Draft => {}
                    ContractStatus::Active => return Err("The contract is already active".into()),
                    _ => return Err("Use Renew to restart an expired contract".into()),
                }
                c.status = ContractStatus::Active;
                let t = c.title();
                Ok(Outcome::new(format!("{t} is active"), Some(kind), Some(id)))
            }
            _ => Err("This record has no board".into()),
        }
    }

    pub(crate) fn cancel_ops(&mut self, kind: EntityKind, id: Id) -> Result<Outcome, String> {
        let done = |s: String| -> Result<Outcome, String> { Ok(Outcome::new(format!("{s} cancelled"), Some(kind), Some(id))) };
        match kind {
            EntityKind::Contract => {
                let c = self.get_mut::<Contract>(id).ok_or("Contract not found")?;
                if matches!(c.status, ContractStatus::Cancelled | ContractStatus::Expired) {
                    return Err("This contract has already ended".into());
                }
                c.status = ContractStatus::Cancelled;
                c.auto_renew = false;
                done(c.title())
            }
            EntityKind::MaintenanceOrder => {
                let m = self.get_mut::<MaintenanceOrder>(id).ok_or("Maintenance order not found")?;
                if m.status == WoStatus::Done {
                    return Err("Completed orders cannot be cancelled".into());
                }
                m.status = WoStatus::Cancelled;
                done(m.number.clone())
            }
            EntityKind::ReturnOrder => {
                let r = self.get_mut::<ReturnOrder>(id).ok_or("Return not found")?;
                if r.status != ReturnStatus::Draft {
                    return Err("Only draft returns can be cancelled".into());
                }
                r.status = ReturnStatus::Cancelled;
                done(r.number.clone())
            }
            EntityKind::Requisition => {
                let r = self.get_mut::<Requisition>(id).ok_or("Requisition not found")?;
                if r.status == ReqStatus::Ordered {
                    return Err("This request has already been ordered".into());
                }
                r.status = ReqStatus::Rejected;
                done(r.number.clone())
            }
            EntityKind::Offer => self.withdraw_offer(id),
            _ => Err("This record cannot be cancelled".into()),
        }
    }

    // ───────────────────────── bank reconciliation ─────────────────────────

    /// Import statement lines: `date, description, amount[, reference]`.
    pub(crate) fn import_bank(&mut self, _ctx: &Ctx, csv: &str) -> Result<Outcome, String> {
        let (mut added, mut skipped, mut bad) = (0, 0, 0);
        for raw in csv.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            let sep = if line.contains(';') { ';' } else if line.contains('\t') { '\t' } else { ',' };
            let f = split_csv(line, sep);
            let Some(date) = f.first().and_then(|d| norm_date(d)) else {
                bad += 1; // header or unreadable line
                continue;
            };
            let (description, amount, reference) = match f.len() {
                0..=2 => {
                    bad += 1;
                    continue;
                }
                3 => (f[1].clone(), parse_amount(&f[2]), String::new()),
                _ => (f[1].clone(), parse_amount(&f[2]), f[3].clone()),
            };
            let Some(amount) = amount.filter(|a| *a != 0.0) else {
                bad += 1;
                continue;
            };
            let dup = self.bank_transactions.iter().any(|t| {
                t.date == date && same_amount(t.amount, amount) && t.reference == reference && t.description == description
            });
            if dup {
                skipped += 1;
                continue;
            }
            self.add(BankTransaction { date, description, reference, amount, ..Default::default() });
            added += 1;
        }
        if added == 0 {
            return Err(if skipped > 0 {
                format!("All {skipped} lines were imported before")
            } else {
                "No lines found. Use one line per transaction: date, description, amount, reference".into()
            });
        }
        let matched = self.reconcile_all();
        let mut msg = format!("{added} statement lines imported, {matched} matched to payments");
        if skipped > 0 {
            msg.push_str(&format!(", {skipped} duplicates skipped"));
        }
        if bad > 0 {
            msg.push_str(&format!(", {bad} lines ignored"));
        }
        Ok(Outcome::new(msg, Some(EntityKind::BankTransaction), None))
    }

    /// Payment ids already confirmed by a statement line.
    fn matched_payments(&self) -> Vec<Id> {
        self.bank_transactions.iter().filter_map(|t| t.payment_id).collect()
    }

    /// Match every unmatched line that has exactly one plausible payment.
    fn reconcile_all(&mut self) -> usize {
        let mut taken = self.matched_payments();
        let mut n = 0;
        let open: Vec<BankTransaction> =
            self.bank_transactions.iter().filter(|t| t.status == BankStatus::Unmatched).cloned().collect();
        for t in open {
            let incoming = t.amount > 0.0;
            let text = format!("{} {}", t.description, t.reference).to_lowercase();
            let candidates: Vec<&Payment> = self
                .payments
                .iter()
                .filter(|p| {
                    !taken.contains(&p.id)
                        && (p.direction == PaymentDirection::Incoming) == incoming
                        && same_amount(p.amount, t.amount.abs())
                        && days_between(&p.date, &t.date).abs() <= 10
                })
                .collect();
            let doc_no = |p: &Payment| -> String {
                p.invoice_id
                    .and_then(|i| self.get::<Invoice>(i).map(|x| x.number.clone()))
                    .or_else(|| p.bill_id.and_then(|b| self.get::<Bill>(b).map(|x| x.number.clone())))
                    .unwrap_or_default()
                    .to_lowercase()
            };
            let by_ref: Vec<&&Payment> = candidates
                .iter()
                .filter(|p| {
                    let d = doc_no(p);
                    text.contains(&p.number.to_lowercase())
                        || (!d.is_empty() && text.contains(&d))
                        || (!p.reference.trim().is_empty() && text.contains(&p.reference.trim().to_lowercase()))
                })
                .collect();
            let pick = match (by_ref.len(), candidates.len()) {
                (1, _) => Some(by_ref[0].id),
                (_, 1) => Some(candidates[0].id),
                _ => None,
            };
            if let Some(pid) = pick {
                if let Some(x) = self.get_mut::<BankTransaction>(t.id) {
                    x.status = BankStatus::Matched;
                    x.payment_id = Some(pid);
                }
                taken.push(pid);
                n += 1;
            }
        }
        n
    }

    pub(crate) fn auto_reconcile(&mut self) -> Result<Outcome, String> {
        let open = self.bank_transactions.iter().filter(|t| t.status == BankStatus::Unmatched).count();
        if open == 0 {
            return Err("Every statement line is already reconciled".into());
        }
        let n = self.reconcile_all();
        Ok(Outcome::new(
            format!("{n} of {open} open lines matched. Book the rest (fees, interest) to an account."),
            Some(EntityKind::BankTransaction),
            None,
        ))
    }

    pub(crate) fn match_bank(&mut self, id: Id, payment_id: Id) -> Result<Outcome, String> {
        let t = self.get::<BankTransaction>(id).cloned().ok_or("Statement line not found")?;
        if t.status != BankStatus::Unmatched {
            return Err("This line is already reconciled".into());
        }
        let p = self.get::<Payment>(payment_id).cloned().ok_or("Payment not found")?;
        if self.matched_payments().contains(&payment_id) {
            return Err(format!("{} is already matched to another statement line", p.number));
        }
        if (p.direction == PaymentDirection::Incoming) != (t.amount > 0.0) {
            return Err("Money in can only match incoming payments, and money out outgoing ones".into());
        }
        if !same_amount(p.amount, t.amount.abs()) {
            return Err(format!("Amounts differ: statement {:.2}, payment {:.2}", t.amount.abs(), p.amount));
        }
        if let Some(x) = self.get_mut::<BankTransaction>(id) {
            x.status = BankStatus::Matched;
            x.payment_id = Some(payment_id);
        }
        Ok(Outcome::new(format!("Matched to {}", p.number), Some(EntityKind::BankTransaction), Some(id)))
    }

    pub(crate) fn book_bank(&mut self, id: Id, account_id: Id) -> Result<Outcome, String> {
        let t = self.get::<BankTransaction>(id).cloned().ok_or("Statement line not found")?;
        if t.status != BankStatus::Unmatched {
            return Err("This line is already reconciled".into());
        }
        let bank = self.acct("1000")?;
        let acc = self.get::<Account>(account_id).cloned().ok_or("Account not found")?;
        if acc.id == bank {
            return Err("Choose the counter account, not the bank account itself".into());
        }
        let a = t.amount.abs();
        let lines = if t.amount > 0.0 { vec![(bank, a, 0.0), (acc.id, 0.0, a)] } else { vec![(acc.id, a, 0.0), (bank, 0.0, a)] };
        let je = self.post_je(&t.date, &t.description, "Bank", &format!("BANK-{id}"), lines)?;
        if let Some(x) = self.get_mut::<BankTransaction>(id) {
            x.status = BankStatus::Booked;
            x.account_id = Some(acc.id);
            x.journal_id = je;
        }
        Ok(Outcome::new(format!("Booked to {} {}", acc.code, acc.name), Some(EntityKind::BankTransaction), Some(id)))
    }

    pub(crate) fn unmatch_bank(&mut self, id: Id) -> Result<Outcome, String> {
        let t = self.get::<BankTransaction>(id).cloned().ok_or("Statement line not found")?;
        match t.status {
            BankStatus::Unmatched => return Err("This line is not reconciled".into()),
            BankStatus::Booked => {
                let today = t.date.clone();
                self.reverse_je(t.journal_id, &today, &format!("Undo bank booking {}", t.description))?;
                if let Some(j) = t.journal_id.and_then(|j| self.get_mut::<JournalEntry>(j)) {
                    j.status = DocStatus::Cancelled;
                }
            }
            BankStatus::Matched => {}
        }
        if let Some(x) = self.get_mut::<BankTransaction>(id) {
            x.status = BankStatus::Unmatched;
            x.payment_id = None;
            x.account_id = None;
            x.journal_id = None;
        }
        Ok(Outcome::new("Reconciliation undone", Some(EntityKind::BankTransaction), Some(id)))
    }

    pub fn bank_summary(&self) -> BankSummary {
        let taken = self.matched_payments();
        let open: Vec<&BankTransaction> = self.bank_transactions.iter().filter(|t| t.status == BankStatus::Unmatched).collect();
        BankSummary {
            book_balance: self.balance_of_code("1000", None),
            lines: self.bank_transactions.len(),
            unmatched: open.len(),
            unmatched_in: round2(open.iter().filter(|t| t.amount > 0.0).map(|t| t.amount).sum_exact()),
            unmatched_out: round2(open.iter().filter(|t| t.amount < 0.0).map(|t| -t.amount).sum_exact()),
            open_payments: self.payments.iter().filter(|p| !taken.contains(&p.id)).count(),
        }
    }

    /// Payments a statement line could be matched to (same direction and amount first).
    pub fn bank_candidates(&self, id: Id) -> Vec<(Id, String, bool)> {
        let Some(t) = self.get::<BankTransaction>(id) else { return Vec::new() };
        let taken = self.matched_payments();
        let incoming = t.amount > 0.0;
        let mut v: Vec<(Id, String, bool, i64)> = self
            .payments
            .iter()
            .filter(|p| !taken.contains(&p.id) && (p.direction == PaymentDirection::Incoming) == incoming)
            .map(|p| {
                let exact = same_amount(p.amount, t.amount.abs());
                let gap = days_between(&p.date, &t.date).abs();
                (p.id, format!("{} · {} · {:.2}", p.number, p.date, p.amount), exact, gap)
            })
            .collect();
        v.sort_by_key(|x| (!x.2, x.3));
        v.into_iter().take(8).map(|(a, b, c, _)| (a, b, c)).collect()
    }

    // ───────────────────────── dunning ─────────────────────────

    pub(crate) fn remind_invoice(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let inv = self.get::<Invoice>(id).cloned().ok_or("Invoice not found")?;
        if inv.open_amount() <= 0.0 {
            return Err("This invoice has nothing left to pay".into());
        }
        if inv.due_date.as_str() >= ctx.today.as_str() {
            return Err(format!("{} is not overdue yet (due {})", inv.number, inv.due_date));
        }
        if inv.last_reminder == ctx.today {
            return Err("A reminder was already sent today".into());
        }
        let level = (inv.reminder_level + 1).min(3);
        if let Some(i) = self.get_mut::<Invoice>(id) {
            i.reminder_level = level;
            i.last_reminder = ctx.today.clone();
        }
        // keep the CRM timeline complete
        let owner = self.user_by_name(&ctx.user).map(|u| u.id);
        self.add(Activity {
            kind: ActivityKind::Email,
            subject: format!("Payment reminder {level} for {}", inv.number),
            status: ActivityStatus::Done,
            date: ctx.today.clone(),
            owner_id: owner,
            customer_id: inv.customer_id,
            notes: format!("Open amount {:.2}, due since {}", inv.open_amount(), inv.due_date),
            ..Default::default()
        });
        let what = match level {
            1 => "Friendly reminder",
            2 => "Second reminder",
            _ => "Final notice",
        };
        Ok(Outcome::new(format!("{what} recorded for {}. Print it to send.", inv.number), Some(EntityKind::Invoice), Some(id)))
    }

    // ───────────────────────── returns ─────────────────────────

    pub(crate) fn receive_return(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let r = self.get::<ReturnOrder>(id).cloned().ok_or("Return not found")?;
        if r.status != ReturnStatus::Draft {
            return Err("This return has already been received".into());
        }
        if r.lines.is_empty() {
            return Err("Add the returned items first".into());
        }
        let wh = r.warehouse_id.or_else(|| self.warehouses.first().map(|w| w.id)).ok_or("Create a warehouse first")?;
        let mut value = 0.0;
        if r.restock {
            for l in &r.lines {
                let Some(p) = l.product_id.and_then(|p| self.get::<Product>(p)).cloned() else { continue };
                if p.kind == ProductKind::Service {
                    continue;
                }
                value += p.cost_price * l.quantity;
                self.add(StockMove {
                    date: ctx.today.clone(),
                    product_id: Some(p.id),
                    warehouse_id: Some(wh),
                    quantity: l.quantity,
                    unit_cost: p.cost_price,
                    kind: MoveKind::Return,
                    reference: r.number.clone(),
                    ..Default::default()
                });
            }
            let lines = vec![(self.acct("1200")?, value, 0.0), (self.acct("5000")?, 0.0, value)];
            self.post_je(&ctx.today, &format!("Customer return {}", r.number), "Sales", &r.number, lines)?;
        }
        if let Some(x) = self.get_mut::<ReturnOrder>(id) {
            x.status = ReturnStatus::Received;
        }
        let how = if r.restock { "back in stock" } else { "recorded as scrapped" };
        Ok(Outcome::new(format!("{} received, goods {how}", r.number), Some(EntityKind::ReturnOrder), Some(id)))
    }

    /// Issue the credit note of a return. It is set against what the invoice
    /// still has open; the rest is kept as the customer's credit (account
    /// 2150) until it is refunded ([`Database::refund_return`]) or used.
    /// Returns without an invoice are exceptional: only managers and
    /// administrators may credit them.
    pub(crate) fn credit_return(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let r = self.get::<ReturnOrder>(id).cloned().ok_or("Return not found")?;
        let has_goods = r
            .lines
            .iter()
            .any(|l| l.product_id.and_then(|p| self.get::<Product>(p)).map(|p| p.kind != ProductKind::Service).unwrap_or(false));
        match r.status {
            ReturnStatus::Received => {}
            ReturnStatus::Draft if !has_goods => {}
            ReturnStatus::Draft => return Err("Receive the goods before issuing the credit".into()),
            _ => return Err("This return has already been credited or cancelled".into()),
        }
        let invoice = r.invoice_id.and_then(|i| self.get::<Invoice>(i)).cloned();
        if invoice.is_none() && !self.is_manager(ctx) {
            return Err("A return without an invoice needs a manager or administrator to issue the credit".into());
        }
        let (sub, tax, total) = totals(&r.lines);
        if total <= 0.0 {
            return Err("The return has no value to credit".into());
        }
        if let Some(inv) = &invoice {
            let credited_before = crate::money::sum(
                self.return_orders
                    .iter()
                    .filter(|o| o.id != r.id && o.invoice_id == r.invoice_id && o.status == ReturnStatus::Credited)
                    .map(|o| totals(&o.lines).2),
            );
            if crate::money::cents(credited_before + total) > crate::money::cents(inv.total()) {
                return Err(format!(
                    "Credits for invoice {} would exceed its total {:.2} ({credited_before:.2} already credited)",
                    inv.number,
                    inv.total()
                ));
            }
        }
        // Never more than the credit or what is open (`max`/`min`: no panic on odd numbers).
        let applied = round2(invoice.as_ref().map_or(0.0, |i| i.open_amount().min(total).max(0.0)));
        let kept = round2(total - applied);
        let mut lines = vec![(self.acct("4000")?, sub, 0.0), (self.acct("2100")?, tax, 0.0)];
        if applied > 0.0 {
            lines.push((self.acct("1100")?, 0.0, applied));
        }
        if kept > 0.0 {
            lines.push((self.standard_acct(crate::seed::CUSTOMER_CREDITS)?, 0.0, kept));
        }
        let je = self.post_je(&ctx.today, &format!("Credit note {}", r.number), "Sales", &r.number, lines)?;
        let mut msg = format!("Credit of {total:.2} issued for {}", r.number);
        if applied > 0.0 {
            if let Some(inv) = r.invoice_id.and_then(|i| self.get_mut::<Invoice>(i)) {
                inv.paid = round2(inv.paid + applied);
                inv.status = if same_amount(inv.paid, inv.total()) { InvoiceStatus::Paid } else { InvoiceStatus::Partial };
                msg = format!("{msg}: {applied:.2} set against invoice {}", inv.number);
            }
        }
        if kept > 0.0 {
            msg.push_str(&format!("{}{kept:.2} kept as customer credit (refund it from the return)", if applied > 0.0 { ", " } else { ": " }));
        }
        if let Some(x) = self.get_mut::<ReturnOrder>(id) {
            x.status = ReturnStatus::Credited;
            x.journal_id = je;
            x.credit_applied = applied;
            x.customer_credit = kept;
        }
        Ok(Outcome::new(msg, Some(EntityKind::ReturnOrder), Some(id)))
    }

    /// Pay a return's remaining customer credit back from the bank. A real
    /// payment, so only managers and administrators may do it.
    pub(crate) fn refund_return(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let r = self.get::<ReturnOrder>(id).cloned().ok_or("Return not found")?;
        if !self.is_manager(ctx) {
            return Err("Only a manager or administrator can refund money to a customer".into());
        }
        if r.status != ReturnStatus::Credited {
            return Err("Issue the credit note first".into());
        }
        let amount = round2(r.customer_credit - r.refunded);
        if amount <= 0.0 {
            return Err("Nothing left to refund for this return".into());
        }
        let lines = vec![(self.standard_acct(crate::seed::CUSTOMER_CREDITS)?, amount, 0.0), (self.acct("1000")?, 0.0, amount)];
        self.post_je(&ctx.today, &format!("Refund {}", r.number), "Sales", &r.number, lines)?;
        if let Some(x) = self.get_mut::<ReturnOrder>(id) {
            x.refunded = round2(x.refunded + amount);
        }
        Ok(Outcome::new(format!("{amount:.2} refunded from the bank for {}", r.number), Some(EntityKind::ReturnOrder), Some(id)))
    }

    fn is_manager(&self, ctx: &Ctx) -> bool {
        self.user_by_name(&ctx.user).is_some_and(|u| matches!(u.role, Role::Admin | Role::Manager))
    }

    // ───────────────────────── contracts ─────────────────────────

    pub(crate) fn bill_contracts(&mut self, ctx: &Ctx, date: &str) -> Result<Outcome, String> {
        let date = if date.trim().is_empty() { ctx.today.clone() } else { date.trim().to_string() };
        let (mut invoices, mut renewed, mut expired) = (0, 0, 0);
        let ids: Vec<Id> = self.contracts.iter().filter(|c| c.status == ContractStatus::Active).map(|c| c.id).collect();
        for cid in ids {
            // renew contracts that ran out, or let them expire
            for round in 0.. {
                let Some(c) = self.get::<Contract>(cid).cloned() else { break };
                if c.end_date.is_empty() || c.end_date.as_str() >= date.as_str() || !c.auto_renew {
                    break;
                }
                if round >= MAX_RENEWALS {
                    return Err(format!("{}: more than {MAX_RENEWALS} renewals would be needed; check its dates", c.title()));
                }
                self.extend_contract(cid)?;
                renewed += 1;
            }
            let mut guard = 0;
            loop {
                guard += 1;
                let Some(c) = self.get::<Contract>(cid).cloned() else { break };
                let start = if c.billed_until.is_empty() { c.start_date.clone() } else { add_days(&c.billed_until, 1) };
                if c.amount <= 0.0 || start.as_str() > date.as_str() || start.as_str() > c.end_date.as_str() || guard > 120 {
                    break;
                }
                let mut end = add_days(&add_months(&start, c.billing.months()), -1);
                if end.as_str() > c.end_date.as_str() {
                    end = c.end_date.clone();
                }
                let inv = Invoice {
                    customer_id: c.customer_id,
                    date: start.clone().max(c.start_date.clone()).min(date.clone()),
                    contract_id: Some(cid),
                    lines: vec![DocLine {
                        product_id: None,
                        description: format!("{} · {} – {}", c.name, start, end),
                        quantity: 1.0,
                        unit_price: c.amount,
                        discount_pct: 0.0,
                        tax_rate: c.tax_rate,
                    }],
                    notes: format!("Contract {}", c.number),
                    ..Default::default()
                };
                let inv_id = self.insert(inv)?;
                self.post_invoice(inv_id)?;
                if let Some(x) = self.get_mut::<Contract>(cid) {
                    x.billed_until = end;
                }
                invoices += 1;
            }
            if let Some(c) = self.get_mut::<Contract>(cid) {
                if !c.end_date.is_empty()
                    && c.end_date.as_str() < date.as_str()
                    && (c.amount <= 0.0 || c.billed_until.as_str() >= c.end_date.as_str())
                {
                    c.status = ContractStatus::Expired;
                    expired += 1;
                }
            }
        }
        if invoices == 0 && renewed == 0 && expired == 0 {
            return Err("Nothing to bill: every active contract is billed up to date".into());
        }
        let mut msg = format!("{invoices} contract invoices created and posted");
        if renewed > 0 {
            msg.push_str(&format!(", {renewed} renewals"));
        }
        if expired > 0 {
            msg.push_str(&format!(", {expired} contracts expired"));
        }
        Ok(Outcome::new(msg, Some(EntityKind::Invoice), None))
    }

    /// Extend a contract by one term. Fails (changing nothing) unless the end
    /// date really moves on, so a broken date can never make renewal loop.
    fn extend_contract(&mut self, id: Id) -> Result<(), String> {
        let c = self.get::<Contract>(id).ok_or("Contract not found")?;
        let end = parse_date(&c.end_date).ok_or_else(|| format!("{}: the end date '{}' is not a valid date", c.title(), c.end_date))?;
        let term = if c.term_months == 0 { 12 } else { c.term_months } as i32;
        let next = add_days(&add_months(&add_days(&c.end_date, 1), term), -1);
        if parse_date(&next).is_none_or(|n| n <= end) {
            return Err(format!("{}: renewing did not move the end date on", c.title()));
        }
        if let Some(c) = self.get_mut::<Contract>(id) {
            c.end_date = next;
            c.status = ContractStatus::Active;
        }
        Ok(())
    }

    pub(crate) fn renew_contract(&mut self, id: Id) -> Result<Outcome, String> {
        let c = self.get::<Contract>(id).cloned().ok_or("Contract not found")?;
        if !matches!(c.status, ContractStatus::Active | ContractStatus::Expired) {
            return Err("Only active or expired contracts can be renewed".into());
        }
        self.extend_contract(id)?;
        let end = self.get::<Contract>(id).map(|c| c.end_date.clone()).unwrap_or_default();
        Ok(Outcome::new(format!("{} renewed until {end}", c.title()), Some(EntityKind::Contract), Some(id)))
    }

    pub fn contract_stats(&self, today: &str) -> ContractStats {
        let soon = add_days(today, 30);
        let active: Vec<&Contract> = self.contracts.iter().filter(|c| c.status == ContractStatus::Active).collect();
        let mrr = round2(active.iter().map(|c| c.mrr()).sum_exact());
        ContractStats {
            active: active.len(),
            mrr,
            arr: round2(mrr * 12.0),
            expiring_30: active.iter().filter(|c| !c.auto_renew && !c.end_date.is_empty() && c.end_date.as_str() <= soon.as_str()).count(),
            to_bill: active
                .iter()
                .filter(|c| {
                    let next = if c.billed_until.is_empty() { c.start_date.clone() } else { add_days(&c.billed_until, 1) };
                    c.amount > 0.0 && next.as_str() <= today && next.as_str() <= c.end_date.as_str()
                })
                .count(),
        }
    }

    // ───────────────────────── prices & quotas ─────────────────────────

    /// Unit price and discount for a customer from their price list, if any applies.
    pub fn price_for(&self, customer_id: Option<Id>, product_id: Id, qty: f64, date: &str) -> Option<(f64, f64)> {
        let pl_id = customer_id.and_then(|c| self.get::<Customer>(c)).and_then(|c| c.price_list_id)?;
        let pl = self.get::<PriceList>(pl_id)?;
        if !pl.active
            || (!pl.valid_from.is_empty() && date < pl.valid_from.as_str())
            || (!pl.valid_to.is_empty() && date > pl.valid_to.as_str())
        {
            return None;
        }
        let line = pl
            .lines
            .iter()
            .filter(|l| l.product_id == Some(product_id) && qty + 1e-9 >= l.min_qty)
            .max_by(|a, b| a.min_qty.partial_cmp(&b.min_qty).unwrap_or(std::cmp::Ordering::Equal));
        let list_price = self.get::<Product>(product_id).map(|p| p.sale_price).unwrap_or(0.0);
        match line {
            Some(l) => Some((if l.unit_price > 0.0 { l.unit_price } else { list_price }, l.discount_pct)),
            None if pl.discount_pct > 0.0 => Some((list_price, pl.discount_pct)),
            None => None,
        }
    }

    /// Fill prices from the customer's price list on lines that have none.
    pub fn apply_prices(&self, customer_id: Option<Id>, date: &str, lines: &mut [DocLine]) {
        for l in lines.iter_mut() {
            let Some(pid) = l.product_id else { continue };
            if l.unit_price == 0.0 && l.discount_pct == 0.0 {
                if let Some((price, disc)) = self.price_for(customer_id, pid, l.quantity, date) {
                    l.unit_price = price;
                    l.discount_pct = disc;
                }
            }
        }
    }

    pub fn quota_rows(&self, year: &str) -> Vec<QuotaRow> {
        let mut rows: Vec<QuotaRow> = self
            .quotas
            .iter()
            .filter(|q| q.year == year)
            .map(|q| {
                let (from, to) = q.range();
                let won: f64 = self
                    .opportunities
                    .iter()
                    .filter(|o| {
                        o.stage == OppStage::ClosedWon
                            && o.owner_id == q.user_id
                            && o.close_date.as_str() >= from.as_str()
                            && o.close_date.as_str() <= to.as_str()
                    })
                    .map(|o| o.amount)
                    .sum_exact();
                QuotaRow {
                    quota_id: q.id,
                    user_id: q.user_id,
                    user: q.user_id.map(|u| self.title_of(EntityKind::User, u)).unwrap_or_default(),
                    period: q.label(),
                    target: q.amount,
                    won: round2(won),
                    pct: if q.amount > 0.0 { round2(won / q.amount * 100.0) } else { 0.0 },
                }
            })
            .collect();
        rows.sort_by(|a, b| (a.period.as_str(), a.user.as_str()).cmp(&(b.period.as_str(), b.user.as_str())));
        rows
    }

    // ───────────────────────── requisitions ─────────────────────────

    pub(crate) fn submit_requisition(&mut self, id: Id) -> Result<Outcome, String> {
        let r = self.get_mut::<Requisition>(id).ok_or("Requisition not found")?;
        if !matches!(r.status, ReqStatus::Draft | ReqStatus::Rejected) {
            return Err("Only draft or rejected requests can be submitted".into());
        }
        if r.lines.is_empty() {
            return Err("Add at least one line first".into());
        }
        r.status = ReqStatus::Submitted;
        Ok(Outcome::new(format!("{} submitted for approval", r.number), Some(EntityKind::Requisition), Some(id)))
    }

    pub(crate) fn decide_requisition(&mut self, ctx: &Ctx, id: Id, approve: bool) -> Result<Outcome, String> {
        let r = self.get_mut::<Requisition>(id).ok_or("Requisition not found")?;
        if r.status != ReqStatus::Submitted {
            return Err("Only submitted requests can be approved or rejected".into());
        }
        r.status = if approve { ReqStatus::Approved } else { ReqStatus::Rejected };
        r.decided_by = ctx.user.clone();
        let verb = if approve { "approved" } else { "rejected" };
        Ok(Outcome::new(format!("{} {verb}", r.number), Some(EntityKind::Requisition), Some(id)))
    }

    /// The vendor a product was last bought from.
    fn usual_vendor(&self, product_id: Id) -> Option<Id> {
        self.get::<Product>(product_id).and_then(|p| p.vendor_id).or_else(|| {
            self.purchase_orders
                .iter()
                .rev()
                .find(|po| po.status != PoStatus::Cancelled && po.lines.iter().any(|l| l.product_id == Some(product_id)))
                .and_then(|po| po.vendor_id)
        })
    }

    pub(crate) fn order_requisition(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let r = self.get::<Requisition>(id).cloned().ok_or("Requisition not found")?;
        if r.status != ReqStatus::Approved {
            return Err("The request must be approved first".into());
        }
        let vendor = r
            .vendor_id
            .or_else(|| r.lines.iter().find_map(|l| l.product_id.and_then(|p| self.usual_vendor(p))))
            .ok_or("Choose a vendor on the request first")?;
        let mut lines = r.lines.clone();
        for l in lines.iter_mut() {
            if l.unit_price == 0.0 {
                l.unit_price = l.product_id.and_then(|p| self.get::<Product>(p)).map(|p| p.cost_price).unwrap_or(0.0);
            }
        }
        let po = self.insert(PurchaseOrder {
            vendor_id: Some(vendor),
            date: ctx.today.clone(),
            expected_date: if r.needed_by.is_empty() { add_days(&ctx.today, 14) } else { r.needed_by.clone() },
            lines,
            notes: format!("From purchase request {}: {}", r.number, r.reason),
            ..Default::default()
        })?;
        if let Some(x) = self.get_mut::<Requisition>(id) {
            x.status = ReqStatus::Ordered;
            x.purchase_order_id = Some(po);
        }
        let number = self.get::<PurchaseOrder>(po).map(|p| p.number.clone()).unwrap_or_default();
        Ok(Outcome::new(format!("Draft purchase order {number} created"), Some(EntityKind::PurchaseOrder), Some(po)))
    }

    // ───────────────────────── MRP ─────────────────────────

    /// Material requirements: what to buy or make so stock covers demand and
    /// stays at the reorder level.
    pub fn mrp(&self, today: &str) -> Vec<MrpRow> {
        let mut demand: BTreeMap<Id, f64> = BTreeMap::new();
        let mut supply: BTreeMap<Id, f64> = BTreeMap::new();
        for so in self.sales_orders.iter().filter(|o| o.status == OrderStatus::Confirmed) {
            for l in &so.lines {
                if let Some(p) = l.product_id {
                    *demand.entry(p).or_default() += l.quantity;
                }
            }
        }
        for po in self.purchase_orders.iter().filter(|o| matches!(o.status, PoStatus::Draft | PoStatus::Ordered)) {
            for l in &po.lines {
                if let Some(p) = l.product_id {
                    *supply.entry(p).or_default() += l.quantity;
                }
            }
        }
        for wo in self.work_orders.iter().filter(|w| matches!(w.status, WoStatus::Planned | WoStatus::InProgress)) {
            let Some(bom) = wo.bom_id.and_then(|b| self.get::<Bom>(b)) else { continue };
            let factor = wo.quantity / bom.quantity.max(0.0001);
            if let Some(p) = bom.product_id {
                *supply.entry(p).or_default() += wo.quantity;
            }
            for c in &bom.components {
                if let Some(p) = c.product_id {
                    *demand.entry(p).or_default() += c.quantity * factor;
                }
            }
        }
        let bom_of = |pid: Id| self.boms.iter().find(|b| b.product_id == Some(pid));
        let products: Vec<&Product> =
            self.products.iter().filter(|p| p.active && p.kind != ProductKind::Service).collect();
        // finished goods first, so planned production adds component demand
        let (made, bought): (Vec<&Product>, Vec<&Product>) = products.into_iter().partition(|p| bom_of(p.id).is_some());
        let mut rows = Vec::new();
        for p in made.into_iter().chain(bought) {
            let on_hand = self.on_hand(p.id, None);
            let d = round2(*demand.get(&p.id).unwrap_or(&0.0));
            let s = round2(*supply.get(&p.id).unwrap_or(&0.0));
            let projected = round2(on_hand + s - d);
            let suggested = if projected < p.reorder_level {
                let target = if p.reorder_level > 0.0 { p.reorder_level * 2.0 } else { 0.0 };
                (target - projected).ceil().max(0.0)
            } else {
                0.0
            };
            let bom = bom_of(p.id);
            if suggested > 0.0 {
                if let Some(b) = bom {
                    let factor = suggested / b.quantity.max(0.0001);
                    for c in &b.components {
                        if let Some(cp) = c.product_id {
                            *demand.entry(cp).or_default() += c.quantity * factor;
                        }
                    }
                }
            }
            rows.push(MrpRow {
                product_id: p.id,
                sku: p.sku.clone(),
                name: p.name.clone(),
                unit: p.unit.clone(),
                on_hand,
                demand: d,
                supply: s,
                projected,
                reorder_level: p.reorder_level,
                suggested,
                action: match (suggested > 0.0, bom.is_some()) {
                    (false, _) => String::new(),
                    (true, true) => "Make".into(),
                    (true, false) => "Buy".into(),
                },
                vendor_id: if bom.is_none() { self.usual_vendor(p.id) } else { None },
                bom_id: bom.map(|b| b.id),
                due: add_days(today, p.lead_time_days.max(if bom.is_some() { 3 } else { 7 }) as i64),
            });
        }
        rows.sort_by(|a, b| (a.action.is_empty(), a.sku.as_str()).cmp(&(b.action.is_empty(), b.sku.as_str())));
        rows
    }

    pub(crate) fn run_mrp(&mut self, ctx: &Ctx) -> Result<Outcome, String> {
        let rows: Vec<MrpRow> = self.mrp(&ctx.today).into_iter().filter(|r| r.suggested > 0.0).collect();
        if rows.is_empty() {
            return Err("Nothing to plan: stock and open orders cover all demand".into());
        }
        let (mut pos, mut wos, mut no_vendor) = (0, 0, Vec::new());
        let mut by_vendor: BTreeMap<Id, Vec<&MrpRow>> = BTreeMap::new();
        for r in &rows {
            match (r.action.as_str(), r.vendor_id) {
                ("Buy", Some(v)) => by_vendor.entry(v).or_default().push(r),
                ("Buy", None) => no_vendor.push(r.sku.clone()),
                _ => {}
            }
        }
        for (vendor, items) in by_vendor {
            let lines = items
                .iter()
                .map(|r| {
                    let p = self.get::<Product>(r.product_id);
                    DocLine {
                        product_id: Some(r.product_id),
                        description: r.name.clone(),
                        quantity: r.suggested,
                        unit_price: p.map(|p| p.cost_price).unwrap_or(0.0),
                        discount_pct: 0.0,
                        tax_rate: p.map(|p| p.tax_rate).unwrap_or(self.settings.default_tax_rate),
                    }
                })
                .collect();
            let due = items.iter().map(|r| r.due.clone()).max().unwrap_or_else(|| add_days(&ctx.today, 7));
            self.insert(PurchaseOrder {
                vendor_id: Some(vendor),
                date: ctx.today.clone(),
                expected_date: due,
                lines,
                notes: "Suggested by material planning (MRP)".into(),
                ..Default::default()
            })?;
            pos += 1;
        }
        for r in rows.iter().filter(|r| r.action == "Make") {
            self.insert(WorkOrder {
                bom_id: r.bom_id,
                quantity: r.suggested,
                planned_date: r.due.clone(),
                notes: "Suggested by material planning (MRP)".into(),
                ..Default::default()
            })?;
            wos += 1;
        }
        let mut msg = format!("Planning created {pos} draft purchase orders and {wos} work orders");
        if !no_vendor.is_empty() {
            msg.push_str(&format!(". Set a preferred vendor for: {}", no_vendor.join(", ")));
        }
        if pos == 0 && wos == 0 {
            return Err(msg);
        }
        Ok(Outcome::new(msg, Some(EntityKind::PurchaseOrder), None))
    }

    // ───────────────────────── maintenance ─────────────────────────

    pub(crate) fn plan_maintenance(&mut self, ctx: &Ctx, days: u32) -> Result<Outcome, String> {
        let horizon = add_days(&ctx.today, days as i64);
        let due: Vec<Equipment> = self
            .equipment
            .iter()
            .filter(|e| {
                e.status != EquipmentStatus::Retired
                    && e.interval_days > 0
                    && !e.next_service.is_empty()
                    && e.next_service.as_str() <= horizon.as_str()
                    && !self.maintenance_orders.iter().any(|m| {
                        m.equipment_id == Some(e.id)
                            && m.kind == MaintenanceKind::Preventive
                            && matches!(m.status, WoStatus::Planned | WoStatus::InProgress)
                    })
            })
            .cloned()
            .collect();
        if due.is_empty() {
            return Err(format!("No preventive services due in the next {days} days"));
        }
        for e in &due {
            let date = if e.next_service.as_str() < ctx.today.as_str() { ctx.today.clone() } else { e.next_service.clone() };
            self.insert(MaintenanceOrder {
                equipment_id: Some(e.id),
                kind: MaintenanceKind::Preventive,
                planned_date: date,
                description: format!("Preventive service ({} days)", e.interval_days),
                ..Default::default()
            })?;
        }
        Ok(Outcome::new(format!("{} preventive maintenance orders planned", due.len()), Some(EntityKind::MaintenanceOrder), None))
    }

    pub(crate) fn complete_maintenance(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let m = self.get::<MaintenanceOrder>(id).cloned().ok_or("Maintenance order not found")?;
        if !matches!(m.status, WoStatus::Planned | WoStatus::InProgress) {
            return Err("This order is closed".into());
        }
        if m.cost > 0.0 {
            let expense = self.acct("6700").or_else(|_| self.acct("6900"))?;
            let lines = vec![(expense, m.cost, 0.0), (self.acct("1000")?, 0.0, m.cost)];
            self.post_je(&ctx.today, &format!("Maintenance {}", m.number), "Maintenance", &m.number, lines)?;
        }
        if let Some(x) = self.get_mut::<MaintenanceOrder>(id) {
            x.status = WoStatus::Done;
            x.completed_on = ctx.today.clone();
        }
        if let Some(e) = m.equipment_id.and_then(|e| self.get_mut::<Equipment>(e)) {
            e.last_service = ctx.today.clone();
            if e.interval_days > 0 {
                e.next_service = add_days(&ctx.today, e.interval_days as i64);
            }
            if e.status == EquipmentStatus::Down {
                e.status = EquipmentStatus::Operational;
            }
        }
        Ok(Outcome::new(format!("{} completed", m.number), Some(EntityKind::MaintenanceOrder), Some(id)))
    }

    // ───────────────────────── projects ─────────────────────────

    pub(crate) fn invoice_project(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let p = self.get::<Project>(id).cloned().ok_or("Project not found")?;
        let customer = p.customer_id.ok_or("Set the project's customer first")?;
        if p.hourly_rate <= 0.0 {
            return Err("Set an hourly rate on the project first".into());
        }
        let entries: Vec<TimeEntry> = self
            .time_entries
            .iter()
            .filter(|t| t.project_id == Some(id) && t.billable && t.invoice_id.is_none())
            .cloned()
            .collect();
        if entries.is_empty() {
            return Err("There is no unbilled billable time on this project".into());
        }
        // one line per task
        let mut by_task: BTreeMap<Option<Id>, f64> = BTreeMap::new();
        for t in &entries {
            *by_task.entry(t.task_id).or_default() += t.hours;
        }
        let tax = self.settings.default_tax_rate;
        let lines = by_task
            .into_iter()
            .map(|(task, hours)| DocLine {
                product_id: None,
                description: match task.and_then(|t| self.get::<Task>(t)) {
                    Some(t) => format!("{} · {}", p.name, t.title),
                    None => format!("{} · consulting", p.name),
                },
                quantity: round2(hours),
                unit_price: p.hourly_rate,
                discount_pct: 0.0,
                tax_rate: tax,
            })
            .collect();
        let inv = self.insert(Invoice {
            customer_id: Some(customer),
            date: ctx.today.clone(),
            project_id: Some(id),
            lines,
            notes: format!("Project {} · time up to {}", p.code, ctx.today),
            ..Default::default()
        })?;
        let hours: f64 = entries.iter().map(|t| t.hours).sum_exact();
        let billed: std::collections::BTreeSet<Id> = entries.iter().map(|e| e.id).collect();
        for t in self.time_entries.iter_mut().filter(|t| billed.contains(&t.id)) {
            t.invoice_id = Some(inv);
        }
        let number = self.get::<Invoice>(inv).map(|i| i.number.clone()).unwrap_or_default();
        Ok(Outcome::new(
            format!("Draft invoice {number} created for {} hours. Check it and click Post.", round2(hours)),
            Some(EntityKind::Invoice),
            Some(inv),
        ))
    }

    /// Billable hours not invoiced yet.
    pub fn unbilled_hours(&self, project_id: Id) -> f64 {
        round2(
            self.time_entries
                .iter()
                .filter(|t| t.project_id == Some(project_id) && t.billable && t.invoice_id.is_none())
                .map(|t| t.hours)
                .sum_exact(),
        )
    }

    // ───────────────────────── budgets & VAT ─────────────────────────

    /// Actual amount booked on a budget's account (and cost center) in its year.
    pub fn budget_actual(&self, b: &Budget) -> f64 {
        let Some(acc) = b.account_id.and_then(|a| self.get::<Account>(a)) else { return 0.0 };
        let natural_debit = matches!(acc.kind, AccountKind::Asset | AccountKind::Expense);
        let mut sum = 0.0;
        for je in self.journal_entries.iter().filter(|j| j.counts() && j.date.starts_with(&b.year)) {
            for l in je.lines.iter().filter(|l| l.account_id == Some(acc.id)) {
                if b.cost_center_id.is_some() && l.cost_center_id != b.cost_center_id {
                    continue;
                }
                sum += if natural_debit { l.debit - l.credit } else { l.credit - l.debit };
            }
        }
        round2(sum)
    }

    pub fn budget_report(&self, year: &str, today: &str) -> Vec<BudgetRow> {
        let elapsed = if today.starts_with(year) {
            today.get(5..7).and_then(|m| m.parse::<f64>().ok()).unwrap_or(12.0)
        } else if today < year {
            0.0
        } else {
            12.0
        };
        let mut rows: Vec<BudgetRow> = self
            .budgets
            .iter()
            .filter(|b| b.year == year)
            .map(|b| {
                let actual = self.budget_actual(b);
                BudgetRow {
                    id: b.id,
                    name: b.name.clone(),
                    account: b.account_id.map(|a| self.title_of(EntityKind::Account, a)).unwrap_or_default(),
                    cost_center: b.cost_center_id.map(|c| self.title_of(EntityKind::CostCenter, c)).unwrap_or_default(),
                    budget: b.amount,
                    budget_to_date: round2(b.amount * elapsed / 12.0),
                    actual,
                    variance: round2(b.amount * elapsed / 12.0 - actual),
                    used_pct: if b.amount > 0.0 { round2(actual / b.amount * 100.0) } else { 0.0 },
                }
            })
            .collect();
        rows.sort_by(|a, b| a.account.cmp(&b.account));
        rows
    }

    pub fn vat_return(&self, from: &str, to: &str) -> VatReturn {
        let tb = self.trial_balance(Some(from), Some(to));
        let get = |code: &str| tb.iter().find(|r| r.code == code).map(|r| r.balance()).unwrap_or(0.0);
        let output_vat = get("2100");
        let input_vat = get("1400");
        let purchases_net: f64 = self
            .bills
            .iter()
            .filter(|b| !matches!(b.status, InvoiceStatus::Draft | InvoiceStatus::Cancelled))
            .filter(|b| b.date.as_str() >= from && b.date.as_str() <= to)
            .map(|b| totals(&b.lines).0)
            .sum_exact();
        VatReturn {
            from: from.to_string(),
            to: to.to_string(),
            sales_net: get("4000"),
            output_vat,
            purchases_net: round2(purchases_net),
            input_vat,
            payable: round2(output_vat - input_vat),
        }
    }

    // ───────────────────────── service & collaboration ─────────────────────────

    /// Published articles that share words with `text` (a case subject, for example).
    pub fn article_suggestions(&self, text: &str, product: Option<Id>, limit: usize) -> Vec<(Id, String)> {
        let wanted = words(text);
        let mut scored: Vec<(usize, Id, String)> = self
            .articles
            .iter()
            .filter(|a| a.status == ArticleStatus::Published)
            .map(|a| {
                let have = words(&format!("{} {} {}", a.title, a.keywords, a.category));
                let mut score = wanted.iter().filter(|w| have.iter().any(|h| h.starts_with(w.as_str()) || w.starts_with(h.as_str()))).count();
                if product.is_some() && a.product_id == product {
                    score += 2;
                }
                (score, a.id, a.title.clone())
            })
            .filter(|x| x.0 > 0)
            .collect();
        scored.sort_by_key(|a| std::cmp::Reverse(a.0));
        scored.into_iter().take(limit).map(|(_, id, t)| (id, t)).collect()
    }

    /// Comments on a record, oldest first.
    pub fn comments_for(&self, kind: EntityKind, id: Id) -> Vec<Comment> {
        let mut v: Vec<Comment> = self.comments.iter().filter(|c| c.record_kind == kind && c.record_id == id).cloned().collect();
        v.sort_by(|a, b| a.at.cmp(&b.at));
        v
    }

    /// Requests waiting for a decision: leave, expenses and purchase requisitions.
    pub fn pending_approvals(&self) -> usize {
        self.leave_requests.iter().filter(|l| l.status == Approval::Pending).count()
            + self.expense_claims.iter().filter(|e| e.status == Approval::Pending).count()
            + self.requisitions.iter().filter(|r| r.status == ReqStatus::Submitted).count()
            + self.offers.iter().filter(|o| o.status == OfferStatus::PendingApproval).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Command, Envelope};
    use serde_json::json;

    const NOW: &str = "2026-12-13T10:00:00";
    const TODAY: &str = "2026-12-13";

    fn env(cmd: Command) -> Envelope {
        Envelope { user: "admin".into(), now: NOW.into(), cmd }
    }

    fn balanced(db: &Database) -> bool {
        let tb = db.trial_balance(None, None);
        let d: f64 = tb.iter().map(|r| r.debit).sum_exact();
        let c: f64 = tb.iter().map(|r| r.credit).sum_exact();
        same_amount(d, c)
    }

    #[test]
    fn csv_and_amount_parsing() {
        assert_eq!(split_csv("a,\"b, c\",d", ','), vec!["a", "b, c", "d"]);
        assert_eq!(parse_amount("1.234,56"), Some(1234.56));
        assert_eq!(parse_amount("1,234.56"), Some(1234.56));
        assert_eq!(parse_amount("-45"), Some(-45.0));
        assert_eq!(norm_date("01.12.2026").as_deref(), Some("2026-12-01"));
    }

    #[test]
    fn demo_extras_are_consistent() {
        let db = Database::demo(TODAY);
        assert!(balanced(&db));
        assert!(!db.contracts.is_empty());
        assert!(!db.bank_transactions.is_empty());
        assert!(!db.equipment.is_empty());
        assert!(!db.articles.is_empty());
        assert!(!db.budgets.is_empty());
    }

    #[test]
    fn bank_import_and_reconcile() {
        let mut db = Database::demo(TODAY);
        let p = db.payments.iter().find(|p| p.direction == PaymentDirection::Incoming).unwrap().clone();
        let before = db.bank_transactions.len();
        let csv = format!("Date;Text;Amount;Ref\n{};Customer transfer;{};{}\n{};Account fee;-12,50;\n", p.date, p.amount, p.number, p.date);
        // the demo may already hold this payment's line; import a new day to be sure
        let csv = csv.replace(&p.date, TODAY);
        let out = db.execute(env(Command::ImportBank { csv: csv.clone() })).unwrap();
        assert!(out.message.contains("2 statement lines"));
        assert_eq!(db.bank_transactions.len(), before + 2);
        // importing again skips duplicates
        assert!(db.execute(env(Command::ImportBank { csv })).is_err());
        let fee = db.bank_transactions.iter().find(|t| t.amount < 0.0 && t.status == BankStatus::Unmatched).unwrap().id;
        let acc = db.acct("6800").unwrap();
        db.execute(env(Command::BookBank { id: fee, account_id: acc })).unwrap();
        assert_eq!(db.get::<BankTransaction>(fee).unwrap().status, BankStatus::Booked);
        db.execute(env(Command::UnmatchBank { id: fee })).unwrap();
        assert!(balanced(&db));
    }

    #[test]
    fn requisition_to_purchase_order() {
        let mut db = Database::demo(TODAY);
        let product = db.products.iter().find(|p| p.sku == "LED-MOD").unwrap().id;
        let vendor = db.vendors[1].id;
        let mut r = db.new_record(EntityKind::Requisition, TODAY);
        r["vendor_id"] = json!(vendor);
        r["reason"] = json!("Stock for spring");
        r["lines"] = json!([{"product_id": product, "quantity": 50.0, "unit_price": 0.0, "tax_rate": 19.0}]);
        let id = db.execute(env(Command::Save { kind: EntityKind::Requisition, record: r })).unwrap().id.unwrap();
        assert!(db.execute(env(Command::OrderRequisition { id })).is_err());
        db.execute(env(Command::SubmitRequisition { id })).unwrap();
        db.execute(env(Command::DecideRequisition { id, approve: true })).unwrap();
        let po = db.execute(env(Command::OrderRequisition { id })).unwrap().id.unwrap();
        let po = db.get::<PurchaseOrder>(po).unwrap();
        assert_eq!(po.vendor_id, Some(vendor));
        assert!(po.lines[0].unit_price > 0.0);
        assert_eq!(db.get::<Requisition>(id).unwrap().status, ReqStatus::Ordered);
    }

    #[test]
    fn contract_billing_and_renewal() {
        let mut db = Database::demo(TODAY);
        let customer = db.customers[0].id;
        let mut c = db.new_record(EntityKind::Contract, TODAY);
        c["name"] = json!("Lighting service");
        c["customer_id"] = json!(customer);
        c["start_date"] = json!("2026-10-01");
        c["amount"] = json!(500.0);
        c["auto_renew"] = json!(false);
        let id = db.execute(env(Command::Save { kind: EntityKind::Contract, record: c })).unwrap().id.unwrap();
        db.execute(env(Command::SetStage { kind: EntityKind::Contract, id, stage: "Active".into() })).unwrap();
        let before = db.invoices.len();
        db.execute(env(Command::BillContracts { date: TODAY.into() })).unwrap_or_else(|e| panic!("{e}"));
        // October, November and December are billed in advance
        let created = db.invoices.iter().filter(|i| i.contract_id == Some(id)).count();
        assert_eq!(created, 3);
        assert!(db.invoices.len() - before >= 3);
        assert_eq!(db.get::<Contract>(id).unwrap().billed_until, "2026-12-31");
        db.execute(env(Command::RenewContract { id })).unwrap();
        assert_eq!(db.get::<Contract>(id).unwrap().end_date, "2028-09-30");
        assert!(balanced(&db));
    }

    #[test]
    fn return_and_credit_against_invoice() {
        let mut db = Database::demo(TODAY);
        let goods = |l: &DocLine, db: &Database| {
            l.product_id.and_then(|p| db.get::<Product>(p)).map(|p| p.kind != ProductKind::Service).unwrap_or(false)
        };
        let (inv, line) = db
            .invoices
            .iter()
            .find_map(|i| {
                i.lines
                    .iter()
                    .find(|l| goods(l, &db) && i.open_amount() > l.unit_price * 1.3)
                    .map(|l| (i.clone(), l.clone()))
            })
            .expect("an open invoice with goods");
        let mut r = db.new_record(EntityKind::ReturnOrder, TODAY);
        r["customer_id"] = json!(inv.customer_id);
        r["invoice_id"] = json!(inv.id);
        r["reason"] = json!("Damaged in transit");
        r["lines"] = json!([{"product_id": line.product_id, "quantity": 1.0, "unit_price": line.unit_price, "tax_rate": line.tax_rate}]);
        let id = db.execute(env(Command::Save { kind: EntityKind::ReturnOrder, record: r })).unwrap().id.unwrap();
        let pid = line.product_id.unwrap();
        let stock = db.on_hand(pid, None);
        assert!(db.execute(env(Command::CreditReturn { id })).is_err());
        db.execute(env(Command::ReceiveReturn { id })).unwrap();
        assert!(same_amount(db.on_hand(pid, None), stock + 1.0));
        db.execute(env(Command::CreditReturn { id })).unwrap();
        let after = db.get::<Invoice>(inv.id).unwrap();
        assert!(after.open_amount() < inv.open_amount());
        assert!(balanced(&db));
    }

    #[test]
    fn mrp_suggests_and_creates_orders() {
        let mut db = Database::demo(TODAY);
        let p = db.products.iter().find(|p| p.sku == "CABLE-3M").unwrap().id;
        if let Some(x) = db.get_mut::<Product>(p) {
            x.reorder_level = 100_000.0;
        }
        let rows = db.mrp(TODAY);
        let row = rows.iter().find(|r| r.product_id == p).unwrap();
        assert_eq!(row.action, "Buy");
        assert!(row.suggested > 0.0);
        let pos = db.purchase_orders.len();
        db.execute(env(Command::RunMrp)).unwrap();
        assert!(db.purchase_orders.len() > pos);
        // the new draft order now counts as supply
        let again = db.mrp(TODAY);
        assert_eq!(again.iter().find(|r| r.product_id == p).unwrap().suggested, 0.0);
    }

    #[test]
    fn maintenance_cycle() {
        let mut db = Database::demo(TODAY);
        let e = db.equipment.iter().find(|e| e.interval_days > 0).unwrap().id;
        if let Some(x) = db.get_mut::<Equipment>(e) {
            x.next_service = TODAY.into();
        }
        db.maintenance_orders.retain(|m| m.equipment_id != Some(e));
        db.execute(env(Command::PlanMaintenance { days: 7 })).unwrap();
        let mo = db.maintenance_orders.iter().find(|m| m.equipment_id == Some(e)).unwrap().id;
        db.execute(env(Command::CompleteMaintenance { id: mo })).unwrap();
        let eq = db.get::<Equipment>(e).unwrap();
        assert_eq!(eq.last_service, TODAY);
        assert!(eq.next_service.as_str() > TODAY);
    }

    #[test]
    fn project_time_is_invoiced_once() {
        let mut db = Database::demo(TODAY);
        let p = db.projects.iter().find(|p| p.customer_id.is_some() && db.unbilled_hours(p.id) > 0.0).map(|p| p.id);
        let Some(p) = p else { return };
        let inv = db.execute(env(Command::InvoiceProject { id: p })).unwrap().id.unwrap();
        assert_eq!(db.unbilled_hours(p), 0.0);
        assert!(db.execute(env(Command::InvoiceProject { id: p })).is_err());
        // deleting the draft makes the time billable again
        db.execute(env(Command::Delete { kind: EntityKind::Invoice, id: inv })).unwrap();
        assert!(db.unbilled_hours(p) > 0.0);
    }

    #[test]
    fn comments_are_stamped_and_owned() {
        let mut db = Database::demo(TODAY);
        let cust = db.customers[0].id;
        let rec = json!({"record_kind": "Customer", "record_id": cust, "body": "  Called about the renewal  "});
        let id = db.execute(env(Command::Save { kind: EntityKind::Comment, record: rec })).unwrap().id.unwrap();
        let c = db.get::<Comment>(id).unwrap();
        assert_eq!(c.author, "admin");
        assert_eq!(c.body, "Called about the renewal");
        let other = Envelope { user: "lukas".into(), now: NOW.into(), cmd: Command::Delete { kind: EntityKind::Comment, id } };
        assert!(db.execute(other).is_err());
    }

    #[test]
    fn price_list_applies() {
        let mut db = Database::demo(TODAY);
        let product = db.products.iter().find(|p| p.sku == "LAMP-PRO").unwrap().clone();
        let pl = db.add(PriceList {
            name: "Partners".into(),
            active: true,
            discount_pct: 5.0,
            lines: vec![PriceListLine { product_id: Some(product.id), unit_price: 199.0, discount_pct: 0.0, min_qty: 10.0 }],
            ..Default::default()
        });
        let c = db.customers[0].id;
        if let Some(x) = db.get_mut::<Customer>(c) {
            x.price_list_id = Some(pl);
        }
        assert_eq!(db.price_for(Some(c), product.id, 12.0, TODAY), Some((199.0, 0.0)));
        assert_eq!(db.price_for(Some(c), product.id, 2.0, TODAY), Some((product.sale_price, 5.0)));
    }

    #[test]
    fn vat_return_matches_ledger() {
        let db = Database::demo(TODAY);
        let v = db.vat_return("2026-01-01", TODAY);
        assert!(v.output_vat > 0.0);
        assert!(same_amount(v.payable, v.output_vat - v.input_vat));
    }
}
