//! The supplier portal: contacts of a vendor sign in on the company server
//! and see that vendor's requests for quotation, orders, deliveries, bills
//! and payments, and nothing else. It works like the customer portal
//! ([`crate::portal`]).
//!
//! * **Accounts.** A supplier portal account is a [`User`] with the role
//!   [`Role::Supplier`], linked to exactly one vendor (`User::vendor_id`).
//!   Purchasing staff invite a person ([`SupplierAction::Invite`]): the
//!   account has no password until the person chooses one with the link the
//!   company server sends. Staff switch accounts off and on again
//!   ([`SupplierAction::SetAccess`]). The role opens no module, so every
//!   check of the staff side refuses it; on top of that,
//!   [`Database::authorize_supplier`] lets a supplier account run nothing but
//!   the portal's own commands and a change of its own password.
//! * **What it sees.** [`Database::supplier_view`] builds the portal's data
//!   from nothing instead of filtering the company's: the vendor itself
//!   (without notes, accounts or bank details), the requests for quotation
//!   sent to it (their items, and of the vendors asked only itself), its own
//!   quotes, the purchase orders sent to it (never drafts; without notes,
//!   accounts or cost centers), the goods receipts of those orders
//!   (quantities and dates), its posted bills and the invoices it sent in the
//!   portal, the payments on its bills, the products and warehouses named on
//!   them (name and address only) and of the settings what documents print.
//!   No attachments, no comments, no notifications, no other accounts.
//!   Changes since a revision come whole (see `sync`), so no list of what
//!   changed names other vendors' records.
//! * **What it does.** Quote for a request it was asked for, until its due
//!   date and while it is open (a quote of status *Received*, which it may
//!   update until it is decided); confirm a purchase order, with the delivery
//!   date asked or another one (a proposal: the expected date changes only
//!   when staff accept it); announce a shipment (when, carrier, tracking,
//!   quantities per line); tell about an invoice (number, date, total): a
//!   *draft* bill for staff to check, never posted by the vendor; and ask for
//!   a change of its details (a to-do for staff: the vendor record does not
//!   change by itself). Every action is in the audit log, leaves a note on
//!   the record for staff and, where staff have something to do, gives the
//!   purchasing contact a to-do (their notifications show it). An account
//!   sends at most [`ACTIONS_PER_DAY`] of them a day (counted on the account,
//!   see [`crate::portal::PortalDay`]); a vendor has at most
//!   [`crate::portal::MAX_ACCOUNTS`] accounts.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::db::{Command, Ctx, Database, Outcome};
use crate::model::*;
use crate::records::Hooks;
use crate::rfq::{QuoteLine, Rfq, RfqLine, VendorQuote};
use crate::util::{is_canonical_date, is_email, round2};

/// Longest name, reference or number typed in the portal.
const SHORT: usize = 200;
/// Longest note or address.
const LONG: usize = 5000;
/// Largest price, quantity or amount typed in the portal.
const MAX_AMOUNT: f64 = 1e10;
/// Most shipment notices on one purchase order.
const MAX_NOTICES: usize = 50;
/// Longest payment period a quote can give, in days (ten years).
const MAX_DAYS: u32 = 3650;
/// Most answers, notices and requests one account sends a day, so that
/// nobody floods the company with to-dos and draft bills.
pub const ACTIONS_PER_DAY: u32 = 60;

const REFUSED: &str = "This is not available in the supplier portal";
const NOT_LINKED: &str = "This portal account is not linked to a vendor any more. Ask your contact at the company";
const RFQ_NOT_FOUND: &str = "Request for quotation not found";
const ORDER_NOT_FOUND: &str = "Purchase order not found";

impl Role {
    /// An account of a portal (customer or supplier): it opens no module and
    /// gets only the documents of its own customer or vendor.
    pub fn is_portal(&self) -> bool {
        matches!(self, Role::Customer | Role::Supplier)
    }
}

// ───────────────────────────── records ─────────────────────────────

/// A line of a shipment notice: the order line (its position, from 0) and
/// the quantity shipped, in the order line's unit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoticeLine {
    pub order_line: u32,
    pub quantity: f64,
}

/// Goods a vendor announced in the supplier portal.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShipmentNotice {
    /// When and by which portal account it was sent (set by the engine).
    pub sent_at: String,
    pub sent_by: String,
    /// When the goods left (empty: not said) and when they arrive.
    pub shipped_on: String,
    pub expected_on: String,
    pub carrier: String,
    pub tracking: String,
    pub note: String,
    pub lines: Vec<NoticeLine>,
}

/// What the vendor answered about a purchase order in the supplier portal.
/// Only the portal's commands change it (a save by staff keeps it).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SupplierAnswer {
    /// When and by which portal account the order was confirmed (empty: not yet).
    pub acknowledged_at: String,
    pub acknowledged_by: String,
    /// The delivery date both sides agreed (the expected date confirmed, or
    /// a proposal staff accepted).
    pub confirmed_on: String,
    /// Another delivery date the vendor proposed: the expected date stays
    /// until staff accept it.
    pub proposed_on: String,
    /// The last proposal staff declined.
    pub declined_proposal: String,
    /// The vendor's note with the confirmation.
    pub note: String,
    pub shipments: Vec<ShipmentNotice>,
}

impl SupplierAnswer {
    pub fn is_empty(&self) -> bool {
        *self == SupplierAnswer::default()
    }
}

/// A vendor's quote, as typed in the supplier portal.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuoteForm {
    /// The vendor's own number of the quote.
    pub vendor_reference: String,
    /// The prices hold until this date (empty: not stated).
    pub valid_until: String,
    /// Per line of the request (`rfq_line`, 1 for the first) a price; a line
    /// without a price is not offered.
    pub lines: Vec<QuoteLine>,
    pub freight: f64,
    pub other_costs: f64,
    pub payment_days: u32,
    pub payment_terms: String,
    pub notes: String,
}

/// The commands of the supplier portal (inside [`Command::SupplierPortal`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum SupplierAction {
    // ── staff (purchasing) ──
    /// Make a portal account for a person at a vendor (empty e-mail: the
    /// vendor's). It signs in with its e-mail address once the person chose
    /// a password (the company server sends the link).
    Invite {
        vendor_id: Id,
        #[serde(default)]
        name: String,
        #[serde(default)]
        email: String,
    },
    /// Switch a supplier portal account off (it can no longer sign in) or on again.
    SetAccess { user_id: Id, active: bool },
    /// Accept the delivery date the vendor proposed for a purchase order
    /// (it becomes the expected date), or decline it.
    DecideDate { id: Id, accept: bool },
    // ── the vendor's own ──
    /// Quote for a request for quotation, or update the quote sent.
    SubmitQuote { rfq_id: Id, quote: QuoteForm },
    /// Confirm a purchase order; `delivery_on` another delivery date (empty:
    /// the one asked).
    AcknowledgeOrder {
        id: Id,
        #[serde(default)]
        delivery_on: String,
        #[serde(default)]
        note: String,
    },
    /// Announce goods of a purchase order.
    ShipmentNotice { id: Id, notice: ShipmentNotice },
    /// Tell about an invoice: a draft bill for staff to check.
    BillNotice {
        #[serde(default)]
        purchase_order_id: Option<Id>,
        invoice_number: String,
        invoice_date: String,
        amount: f64,
        #[serde(default)]
        note: String,
    },
    /// New contact details: a request staff carry out.
    ChangeDetails {
        #[serde(default)]
        contact_person: String,
        #[serde(default)]
        phone: String,
        #[serde(default)]
        email: String,
        #[serde(default)]
        address: String,
        #[serde(default)]
        note: String,
    },
}

impl SupplierAction {
    /// Done by the vendor's portal account (else by purchasing staff).
    pub fn by_supplier(&self) -> bool {
        use SupplierAction as S;
        matches!(self, S::SubmitQuote { .. } | S::AcknowledgeOrder { .. } | S::ShipmentNotice { .. } | S::BillNotice { .. } | S::ChangeDetails { .. })
    }

    pub fn label(&self) -> String {
        use SupplierAction as S;
        let label = match self {
            S::Invite { .. } => "Invite to the supplier portal",
            S::SetAccess { active: true, .. } => "Switch on supplier portal access",
            S::SetAccess { .. } => "Switch off supplier portal access",
            S::DecideDate { accept: true, .. } => "Accept the delivery date proposed by the vendor",
            S::DecideDate { .. } => "Decline the delivery date proposed by the vendor",
            S::SubmitQuote { .. } => "Quote sent in the supplier portal",
            S::AcknowledgeOrder { .. } => "Purchase order confirmed in the supplier portal",
            S::ShipmentNotice { .. } => "Shipment announced in the supplier portal",
            S::BillNotice { .. } => "Invoice sent in the supplier portal",
            S::ChangeDetails { .. } => "Change of details requested in the supplier portal",
        };
        label.into()
    }

    /// The existing record it works on (see [`Command::target`]).
    pub fn target(&self) -> Option<(EntityKind, Id)> {
        use SupplierAction as S;
        match self {
            S::SetAccess { user_id, .. } => Some((EntityKind::User, *user_id)),
            S::DecideDate { id, .. } | S::AcknowledgeOrder { id, .. } | S::ShipmentNotice { id, .. } => Some((EntityKind::PurchaseOrder, *id)),
            S::SubmitQuote { rfq_id, .. } => Some((EntityKind::Rfq, *rfq_id)),
            S::Invite { .. } | S::BillNotice { .. } | S::ChangeDetails { .. } => None,
        }
    }

    /// The module staff need (`None`: the vendor's own, see
    /// [`Database::authorize_supplier`]).
    pub fn module(&self) -> Option<Module> {
        (!self.by_supplier()).then_some(Module::Purchasing)
    }
}

/// What the overview of the supplier portal shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupplierSummary {
    /// The vendor's currency, which the amounts are in.
    pub currency: String,
    /// Requests for quotation open for an answer and not quoted yet.
    pub requests_to_answer: usize,
    /// Purchase orders not confirmed yet, and all those still open.
    pub orders_to_confirm: usize,
    pub open_orders: usize,
    /// Posted bills not paid in full.
    pub open_bills: usize,
    /// What is still to be paid on those in the vendor's currency, and of it
    /// past the due date.
    pub to_be_paid: f64,
    pub overdue: f64,
}

/// Is this purchase order shown to its vendor? Once sent; a cancelled one
/// only if the vendor had confirmed it. Never a draft.
pub fn shows_order(o: &PurchaseOrder) -> bool {
    match o.status {
        PoStatus::Ordered | PoStatus::Received | PoStatus::Billed => true,
        PoStatus::Cancelled => !o.supplier.acknowledged_at.is_empty(),
        PoStatus::Draft => false,
    }
}

/// Is this bill shown to its vendor? Posted ones, and the invoices it sent
/// in the portal (a draft while staff check it).
pub fn shows_bill(b: &Bill) -> bool {
    match b.status {
        InvoiceStatus::Posted | InvoiceStatus::Partial | InvoiceStatus::Paid => true,
        InvoiceStatus::Draft | InvoiceStatus::Cancelled => !b.portal_by.is_empty(),
    }
}

/// Was this request for quotation sent to `vendor`?
pub fn invited(r: &Rfq, vendor: Id) -> bool {
    r.status != RfqStatus::Draft && r.vendors.iter().any(|v| v.vendor_id == Some(vendor) && !v.sent_on.is_empty())
}

/// A user saved with the users form: a supplier portal account stays one, of
/// the same vendor, and no new account becomes one (that is what inviting is for).
pub(crate) fn guard_account(u: &mut User, old: Option<&User>) {
    match old {
        Some(o) => {
            u.vendor_id = o.vendor_id;
            if o.role == Role::Supplier {
                u.role = Role::Supplier;
            }
        }
        None => u.vendor_id = None,
    }
}

/// A supplier portal account has the role Supplier and its vendor; nobody
/// else has either, and it is no employee and no customer's contact.
pub(crate) fn check_account(u: &User) -> Result<(), String> {
    let portal = u.role == Role::Supplier;
    if portal && u.vendor_id.is_none() {
        return Err("The role Supplier is for supplier portal accounts: invite a person from the vendor's record instead".into());
    }
    if !portal && u.vendor_id.is_some() {
        return Err("A supplier portal account keeps the role Supplier".into());
    }
    if portal && (u.employee_id.is_some() || u.customer_id.is_some() || u.contact_id.is_some()) {
        return Err("A supplier portal account cannot be linked to an employee or a customer".into());
    }
    Ok(())
}

/// A text typed in the portal, trimmed, at most `max` characters.
fn typed(text: &str, max: usize, what: &str) -> Result<String, String> {
    let t = text.trim();
    if t.chars().count() > max {
        return Err(format!("The {what} is too long (at most {max} characters)"));
    }
    Ok(t.to_string())
}

// ───────────────────────── what a supplier account sees ─────────────────────────

/// Of the company settings, what the documents for a vendor show.
fn supplier_settings(s: &Settings) -> Settings {
    Settings {
        company_name: s.company_name.clone(),
        address: s.address.clone(),
        city: s.city.clone(),
        country: s.country.clone(),
        email: s.email.clone(),
        phone: s.phone.clone(),
        website: s.website.clone(),
        tax_id: s.tax_id.clone(),
        currency: s.currency.clone(),
        invoice_footer: s.invoice_footer.clone(),
        // The password rules, for choosing a new password.
        security: s.security.clone(),
        // Tax codes print their legal notes (reverse charge …).
        tax: s.tax.clone(),
        legal: s.legal.clone(),
        branding: s.branding.clone(),
        sales: crate::customers::SalesSettings { default_language: s.sales.default_language.clone(), ..Default::default() },
        ..Default::default()
    }
}

/// Lines with what the vendor agreed to, without the company's accounts,
/// cost centers and projects.
fn doc_lines(lines: &[DocLine]) -> Vec<DocLine> {
    lines
        .iter()
        .map(|l| DocLine {
            product_id: l.product_id,
            description: l.description.clone(),
            quantity: l.quantity,
            unit_price: l.unit_price,
            discount_pct: l.discount_pct,
            tax_rate: l.tax_rate,
            source_line: l.source_line,
            tax_code: l.tax_code.clone(),
            unit: l.unit.clone(),
            unit_factor: l.unit_factor,
            ..Default::default()
        })
        .collect()
}

fn vendor_record(x: &Vendor) -> Vendor {
    Vendor {
        id: x.id,
        name: x.name.clone(),
        number: x.number.clone(),
        contact_person: x.contact_person.clone(),
        email: x.email.clone(),
        phone: x.phone.clone(),
        address: x.address.clone(),
        city: x.city.clone(),
        country: x.country.clone(),
        tax_id: x.tax_id.clone(),
        payment_terms_days: x.payment_terms_days,
        payment_term: x.payment_term.clone(),
        currency: x.currency.clone(),
        ..Default::default()
    }
}

/// A request as the vendor got it: its items, and of the vendors asked only
/// itself. Which lines went to its own quotes once awarded.
fn rfq_record(r: &Rfq, vendor: Id, quotes: &HashSet<Id>) -> Rfq {
    let lines = r
        .lines
        .iter()
        .map(|l| {
            let won = l.vendor_quote_id.filter(|q| quotes.contains(q));
            RfqLine {
                product_id: l.product_id,
                description: l.description.clone(),
                quantity: l.quantity,
                unit: l.unit.clone(),
                needed_on: l.needed_on.clone(),
                vendor_quote_id: won,
                purchase_order_id: won.and(l.purchase_order_id),
                ..Default::default()
            }
        })
        .collect();
    Rfq {
        id: r.id,
        number: r.number.clone(),
        date: r.date.clone(),
        due_date: r.due_date.clone(),
        status: r.status,
        lines,
        vendors: r.vendors.iter().filter(|v| v.vendor_id == Some(vendor)).cloned().collect(),
        // Printed on the request it got.
        notes: r.notes.clone(),
        awarded_on: r.awarded_on.clone(),
        ..Default::default()
    }
}

/// The vendor's own quote, without the company's notes on it.
fn quote_record(q: &VendorQuote) -> VendorQuote {
    VendorQuote {
        id: q.id,
        number: q.number.clone(),
        rfq_id: q.rfq_id,
        vendor_id: q.vendor_id,
        vendor_reference: q.vendor_reference.clone(),
        received_on: q.received_on.clone(),
        valid_until: q.valid_until.clone(),
        status: q.status,
        lines: q.lines.clone(),
        currency: q.currency.clone(),
        freight: q.freight,
        other_costs: q.other_costs,
        payment_days: q.payment_days,
        payment_terms: q.payment_terms.clone(),
        ..Default::default()
    }
}

fn order_record(o: &PurchaseOrder, bills: &HashSet<Id>) -> PurchaseOrder {
    PurchaseOrder {
        id: o.id,
        number: o.number.clone(),
        vendor_id: o.vendor_id,
        date: o.date.clone(),
        expected_date: o.expected_date.clone(),
        // Where to deliver.
        warehouse_id: o.warehouse_id,
        status: o.status,
        lines: doc_lines(&o.lines),
        bill_id: o.bill_id.filter(|b| bills.contains(b)),
        // The rest of a partly received order will not come.
        back_order_closed: o.back_order_closed,
        currency: o.currency.clone(),
        supplier: o.supplier.clone(),
        ..Default::default()
    }
}

fn receipt_record(r: &Receipt) -> Receipt {
    let lines = r
        .lines
        .iter()
        .map(|l| ShipLine {
            order_line: l.order_line,
            product_id: l.product_id,
            description: l.description.clone(),
            quantity: l.quantity,
            unit: l.unit.clone(),
            unit_factor: l.unit_factor,
            lot: l.lot.clone(),
            expiry_date: l.expiry_date.clone(),
            ..Default::default()
        })
        .collect();
    Receipt {
        id: r.id,
        number: r.number.clone(),
        purchase_order_id: r.purchase_order_id,
        vendor_id: r.vendor_id,
        date: r.date.clone(),
        status: r.status,
        vendor_reference: r.vendor_reference.clone(),
        receipt_id: r.receipt_id,
        lines,
        ..Default::default()
    }
}

fn bill_record(b: &Bill, orders: &HashSet<Id>, bills: &HashSet<Id>) -> Bill {
    Bill {
        id: b.id,
        number: b.number.clone(),
        vendor_id: b.vendor_id,
        purchase_order_id: b.purchase_order_id.filter(|o| orders.contains(o)),
        vendor_reference: b.vendor_reference.clone(),
        date: b.date.clone(),
        due_date: b.due_date.clone(),
        status: b.status,
        lines: doc_lines(&b.lines),
        paid: b.paid,
        credit_note: b.credit_note,
        credits_bill_id: b.credits_bill_id.filter(|x| bills.contains(x)),
        credited: b.credited,
        refunded: b.refunded,
        service_date: b.service_date.clone(),
        service_from: b.service_from.clone(),
        service_to: b.service_to.clone(),
        vendor_invoice_date: b.vendor_invoice_date.clone(),
        payment_term: b.payment_term.clone(),
        early_pct: b.early_pct,
        early_until: b.early_until.clone(),
        early2_pct: b.early2_pct,
        early2_until: b.early2_until.clone(),
        currency: b.currency.clone(),
        portal_by: b.portal_by.clone(),
        ..Default::default()
    }
}

fn payment_record(p: &Payment, vendor: Id) -> Payment {
    Payment {
        id: p.id,
        number: p.number.clone(),
        date: p.date.clone(),
        direction: p.direction,
        bill_id: p.bill_id,
        amount: p.amount,
        method: p.method.clone(),
        reference: p.reference.clone(),
        kind: p.kind,
        vendor_id: p.vendor_id.filter(|v| *v == vendor),
        reversed_by_payment: p.reversed_by_payment,
        reverses_payment: p.reverses_payment,
        currency: p.currency.clone(),
        ..Default::default()
    }
}

impl Database {
    /// The vendor of a supplier portal account (none: not one, or its vendor is gone).
    pub fn portal_vendor(&self, user: &User) -> Option<Id> {
        user.vendor_id.filter(|v| user.role == Role::Supplier && self.get::<Vendor>(*v).is_some())
    }

    /// The supplier portal accounts of a vendor.
    pub fn supplier_accounts(&self, vendor: Id) -> Vec<&User> {
        self.users.iter().filter(|u| u.role == Role::Supplier && u.vendor_id == Some(vendor)).collect()
    }

    /// What supplier account `u` gets of `d` (all of this data, or a part of
    /// it): built from nothing, with only what the vendor may see. Which
    /// records belong to the vendor is decided on all of this data.
    pub(crate) fn supplier_view(&self, d: &Database, u: &User) -> Database {
        let mut v = Database { schema_version: d.schema_version, settings: supplier_settings(&self.settings), ..Default::default() };
        let me = self.get::<User>(u.id).cloned().unwrap_or_else(|| u.clone()).without_secrets();
        let Some(vendor) = self.portal_vendor(u) else {
            v.users = vec![me].into();
            return v;
        };
        let mine = Some(vendor);
        let orders: HashSet<Id> = self.purchase_orders.iter().filter(|o| o.vendor_id == mine && shows_order(o)).map(|o| o.id).collect();
        let rfqs: HashSet<Id> = self.rfqs.iter().filter(|r| invited(r, vendor)).map(|r| r.id).collect();
        let quotes: HashSet<Id> =
            self.vendor_quotes.iter().filter(|q| q.vendor_id == mine && q.rfq_id.is_some_and(|r| rfqs.contains(&r))).map(|q| q.id).collect();
        let bills: HashSet<Id> = self.bills.iter().filter(|b| b.vendor_id == mine && shows_bill(b)).map(|b| b.id).collect();
        // Payments only on bills the company booked.
        let booked: HashSet<Id> = self
            .bills
            .iter()
            .filter(|b| bills.contains(&b.id) && matches!(b.status, InvoiceStatus::Posted | InvoiceStatus::Partial | InvoiceStatus::Paid))
            .map(|b| b.id)
            .collect();
        v.vendors = d.vendors.iter().filter(|x| x.id == vendor).map(vendor_record).collect();
        v.rfqs = d.rfqs.iter().filter(|r| rfqs.contains(&r.id)).map(|r| rfq_record(r, vendor, &quotes)).collect();
        v.vendor_quotes = d.vendor_quotes.iter().filter(|q| quotes.contains(&q.id)).map(quote_record).collect();
        v.purchase_orders = d.purchase_orders.iter().filter(|o| orders.contains(&o.id)).map(|o| order_record(o, &bills)).collect();
        v.receipts = d
            .receipts
            .iter()
            .filter(|r| r.status == ShipStatus::Done && r.purchase_order_id.is_some_and(|o| orders.contains(&o)))
            .map(receipt_record)
            .collect();
        v.bills = d.bills.iter().filter(|b| bills.contains(&b.id)).map(|b| bill_record(b, &orders, &bills)).collect();
        v.payments = d.payments.iter().filter(|p| p.bill_id.is_some_and(|b| booked.contains(&b))).map(|p| payment_record(p, vendor)).collect();
        // Where the goods go: name and address.
        let places: HashSet<Id> = v.purchase_orders.iter().filter_map(|o| o.warehouse_id).collect();
        v.warehouses = self
            .warehouses
            .iter()
            .filter(|w| places.contains(&w.id))
            .map(|w| Warehouse { id: w.id, name: w.name.clone(), address: w.address.clone(), ..Default::default() })
            .collect();
        // The products named on them: their number, name and unit only.
        let mut named: HashSet<Id> = HashSet::new();
        for lines in v.purchase_orders.iter().map(|o| &o.lines).chain(v.bills.iter().map(|b| &b.lines)) {
            named.extend(lines.iter().filter_map(|l| l.product_id));
        }
        named.extend(v.rfqs.iter().flat_map(|r| r.lines.iter().filter_map(|l| l.product_id)));
        named.extend(v.receipts.iter().flat_map(|r| r.lines.iter().filter_map(|l| l.product_id)));
        v.products = self
            .products
            .iter()
            .filter(|p| named.contains(&p.id))
            .map(|p| Product { id: p.id, sku: p.sku.clone(), name: p.name.clone(), unit: p.unit.clone(), kind: p.kind, active: p.active, ..Default::default() })
            .collect();
        v.users = vec![me].into();
        v
    }

    /// The overview of a vendor's portal, on the data its account sees.
    pub fn supplier_summary(&self, vendor: Id, today: &str) -> SupplierSummary {
        let mine = Some(vendor);
        let currency = self.currency_of(&self.vendor_currency(mine)).to_string();
        let mut s = SupplierSummary { currency: currency.clone(), ..Default::default() };
        for r in self.rfqs.iter().filter(|r| r.status == RfqStatus::Sent && invited(r, vendor)) {
            let late = !r.due_date.is_empty() && r.due_date.as_str() < today;
            let quoted = self.vendor_quotes.iter().any(|q| q.rfq_id == Some(r.id) && q.vendor_id == mine);
            if !late && !quoted {
                s.requests_to_answer += 1;
            }
        }
        for o in self.purchase_orders.iter().filter(|o| o.vendor_id == mine && o.status == PoStatus::Ordered) {
            s.open_orders += 1;
            if o.supplier.acknowledged_at.is_empty() {
                s.orders_to_confirm += 1;
            }
        }
        for b in self.bills.iter().filter(|b| b.vendor_id == mine) {
            let open = b.open_amount();
            if open <= 0.0 {
                continue;
            }
            s.open_bills += 1;
            if self.currency_of(&b.currency).eq_ignore_ascii_case(&currency) {
                s.to_be_paid += open;
                if !b.due_date.is_empty() && b.due_date.as_str() < today {
                    s.overdue += open;
                }
            }
        }
        s.to_be_paid = round2(s.to_be_paid);
        s.overdue = round2(s.overdue);
        s
    }

    // ───────────────────────── who may do what ─────────────────────────

    /// The rule for supplier accounts, and for the supplier portal's commands
    /// (`None`: neither: the usual rules apply).
    pub(crate) fn authorize_supplier(&self, user: &User, cmd: &Command) -> Option<Result<(), String>> {
        let action = match cmd {
            Command::SupplierPortal { action } => Some(action),
            _ => None,
        };
        if user.role != Role::Supplier {
            return action.map(|a| self.check_purchasing_action(user, a));
        }
        // A supplier account: what the portal offers, for its own vendor.
        let Some(vendor) = self.portal_vendor(user) else {
            return Some(Err(NOT_LINKED.into()));
        };
        Some(match (cmd, action) {
            (Command::SetPassword { user_id, .. }, _) if *user_id == user.id => Ok(()),
            // Their own theme and date format (see `prefs`).
            (Command::SetPrefs { .. }, _) => Ok(()),
            (_, Some(a)) if a.by_supplier() => self.check_supplier_action(vendor, a),
            _ => Err(REFUSED.into()),
        })
    }

    fn check_purchasing_action(&self, user: &User, a: &SupplierAction) -> Result<(), String> {
        if a.by_supplier() {
            return Err("Only the vendor's own portal accounts answer in the supplier portal".into());
        }
        if user.role.is_portal() || !user.role.can(Module::Purchasing) {
            return Err(format!("Your role ({}) has no access to {}", user.role, crate::schema::module_label(Module::Purchasing)));
        }
        match a {
            // Never a colleague's account, nor a customer's.
            SupplierAction::SetAccess { user_id, .. } if self.get::<User>(*user_id).is_none_or(|u| u.role != Role::Supplier) => {
                Err("Only supplier portal accounts are switched on and off here".into())
            }
            _ => Ok(()),
        }
    }

    /// The record a vendor's action is about must be theirs, and shown to
    /// them (else it is "not found": nothing tells it exists).
    fn check_supplier_action(&self, vendor: Id, a: &SupplierAction) -> Result<(), String> {
        use SupplierAction as S;
        match a {
            S::SubmitQuote { rfq_id, .. } => match self.get::<Rfq>(*rfq_id) {
                Some(r) if invited(r, vendor) => Ok(()),
                _ => Err(RFQ_NOT_FOUND.into()),
            },
            S::AcknowledgeOrder { id, .. } | S::ShipmentNotice { id, .. } | S::BillNotice { purchase_order_id: Some(id), .. } => {
                self.my_order(vendor, *id).map(|_| ())
            }
            _ => Ok(()),
        }
    }

    /// A purchase order of `vendor` shown to it.
    fn my_order(&self, vendor: Id, id: Id) -> Result<&PurchaseOrder, String> {
        self.get::<PurchaseOrder>(id).filter(|o| o.vendor_id == Some(vendor) && shows_order(o)).ok_or_else(|| ORDER_NOT_FOUND.to_string())
    }

    // ───────────────────────── the commands ─────────────────────────

    pub(crate) fn apply_supplier(&mut self, ctx: &Ctx, action: SupplierAction) -> Result<Outcome, String> {
        use SupplierAction as S;
        match action {
            S::Invite { vendor_id, name, email } => self.invite_supplier(vendor_id, &name, &email),
            S::SetAccess { user_id, active } => {
                let u = self.get_mut::<User>(user_id).filter(|u| u.role == Role::Supplier).ok_or("Portal account not found")?;
                u.active = active;
                let name = u.username.clone();
                let done = if active { "can sign in again" } else { "can no longer sign in" };
                Ok(Outcome::new(format!("{name} {done}"), Some(EntityKind::User), Some(user_id)))
            }
            S::DecideDate { id, accept } => self.decide_date(ctx, id, accept),
            S::SubmitQuote { rfq_id, quote } => self.submit_quote(ctx, rfq_id, quote),
            S::AcknowledgeOrder { id, delivery_on, note } => self.acknowledge_order(ctx, id, &delivery_on, &note),
            S::ShipmentNotice { id, notice } => self.shipment_notice(ctx, id, notice),
            S::BillNotice { purchase_order_id, invoice_number, invoice_date, amount, note } => {
                self.bill_notice(ctx, purchase_order_id, &invoice_number, &invoice_date, amount, &note)
            }
            S::ChangeDetails { contact_person, phone, email, address, note } => {
                let (user, vendor) = self.supplier_account(ctx)?;
                self.check_today(ctx, user.id)?;
                let email = typed(&email, SHORT, "e-mail address")?;
                if !email.is_empty() && !is_email(&email) {
                    return Err(format!("'{email}' is not a valid e-mail address"));
                }
                let parts = [
                    ("Contact person", typed(&contact_person, SHORT, "name")?),
                    ("Phone", typed(&phone, SHORT, "phone number")?),
                    ("E-mail", email),
                    ("Address", typed(&address, LONG, "address")?),
                    ("Note", typed(&note, LONG, "note")?),
                ];
                let text: Vec<String> = parts.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}: {v}")).collect();
                if text.is_empty() {
                    return Err("Enter what changed".into());
                }
                let name = self.title_of(EntityKind::Vendor, vendor);
                let body = format!("Please change our details:\n{}", text.join("\n"));
                self.supplier_note(ctx, EntityKind::Vendor, vendor, format!("Supplier portal ({}): {body}", user.username));
                let owner = self.purchasing_contact(None);
                let notes = format!(
                    "{body}\n\nChange the vendor record after checking. Never change bank details on such a request alone: confirm them by phone with a contact you know."
                );
                self.supplier_todo(ctx, owner, format!("{name}: change of details requested in the supplier portal"), notes);
                Ok(Outcome::new("Thank you. We update our records and confirm it", Some(EntityKind::Vendor), Some(vendor)))
            }
        }
    }

    /// The signed-in supplier account and its vendor.
    fn supplier_account(&self, ctx: &Ctx) -> Result<(User, Id), String> {
        let user = self.user_by_name(&ctx.user).filter(|u| u.role == Role::Supplier).cloned().ok_or(REFUSED)?;
        let vendor = self.portal_vendor(&user).ok_or(NOT_LINKED)?;
        Ok((user, vendor))
    }

    /// An account sends at most [`ACTIONS_PER_DAY`] answers a day, counted
    /// on the account itself (see [`crate::portal::PortalDay`]): notes staff
    /// delete do not give it more.
    fn check_today(&mut self, ctx: &Ctx, user: Id) -> Result<(), String> {
        self.count_portal_day(ctx, user, ACTIONS_PER_DAY, "answers and notices")
    }

    /// The colleague to tell: who last worked on the record (with access to
    /// purchasing), else a purchasing person, else an administrator.
    fn purchasing_contact(&self, record: Option<(EntityKind, Id)>) -> Option<Id> {
        let staff = |u: &User| u.active && !u.role.is_portal() && u.role.can(Module::Purchasing);
        let from_log = record.and_then(|(kind, id)| {
            let entity = kind.as_str();
            self.audit_log
                .iter()
                .rev()
                .filter(|a| a.entity == entity && a.entity_id == Some(id))
                .find_map(|a| self.user_by_name(&a.user).filter(|u| staff(u)).map(|u| u.id))
        });
        from_log.or_else(|| self.users.iter().filter(|u| staff(u)).min_by_key(|u| (u.role != Role::Purchasing, u.role != Role::Admin, u.id)).map(|u| u.id))
    }

    /// A note on the record for staff, by the portal account.
    fn supplier_note(&mut self, ctx: &Ctx, kind: EntityKind, id: Id, body: String) {
        self.add(Comment { record_kind: kind, record_id: id, author: ctx.user.clone(), at: ctx.now.clone(), body, ..Default::default() });
    }

    /// A to-do for staff: their notifications show it today.
    fn supplier_todo(&mut self, ctx: &Ctx, owner: Option<Id>, subject: String, notes: String) {
        self.add(Activity {
            kind: ActivityKind::Todo,
            subject,
            status: ActivityStatus::Open,
            date: ctx.today.clone(),
            owner_id: owner,
            notes,
            ..Default::default()
        });
    }

    /// Make a portal account for a person at a vendor. The account has no
    /// password: the person chooses one with the link the company server
    /// e-mails (or staff pass on).
    fn invite_supplier(&mut self, vendor_id: Id, name: &str, email: &str) -> Result<Outcome, String> {
        let vendor = self.get::<Vendor>(vendor_id).cloned().ok_or("Vendor not found")?;
        let most = crate::portal::MAX_ACCOUNTS;
        if self.supplier_accounts(vendor_id).len() >= most {
            return Err(format!("{} has {most} supplier portal accounts already. Switch one of them on again instead", vendor.name));
        }
        let email = typed(email, SHORT, "e-mail address")?.to_lowercase();
        let email = if email.is_empty() { vendor.email.trim().to_lowercase() } else { email };
        if email.is_empty() {
            return Err("Enter the e-mail address of the person to invite: it is their username".into());
        }
        if !is_email(&email) {
            return Err(format!("'{email}' is not a valid e-mail address"));
        }
        if self.user_by_name(&email).is_some() {
            return Err(format!("There is an account named {email} already"));
        }
        let name = typed(name, SHORT, "name")?;
        let full_name = match (name.is_empty(), vendor.contact_person.trim()) {
            (false, _) => name,
            (true, "") => email.clone(),
            (true, person) => person.to_string(),
        };
        let mut user = User {
            username: email.clone(),
            full_name: full_name.clone(),
            email,
            role: Role::Supplier,
            active: true,
            vendor_id: Some(vendor_id),
            ..Default::default()
        };
        user.check(self)?;
        let id = self.add(user);
        Ok(Outcome::new(
            format!("{full_name} of {} is invited to the supplier portal. They choose a password with the link sent to them", vendor.name),
            Some(EntityKind::User),
            Some(id),
        ))
    }

    fn submit_quote(&mut self, ctx: &Ctx, rfq_id: Id, form: QuoteForm) -> Result<Outcome, String> {
        let (user, vendor) = self.supplier_account(ctx)?;
        self.check_today(ctx, user.id)?;
        let rfq = self.get::<Rfq>(rfq_id).filter(|r| invited(r, vendor)).cloned().ok_or(RFQ_NOT_FOUND)?;
        let title = rfq.title();
        match rfq.status {
            RfqStatus::Sent => {}
            RfqStatus::Closed => return Err(format!("{title} was awarded and takes no more quotes")),
            RfqStatus::Cancelled => return Err(format!("{title} was cancelled")),
            RfqStatus::Draft => return Err(RFQ_NOT_FOUND.into()),
        }
        if !rfq.due_date.is_empty() && rfq.due_date.as_str() < ctx.today.as_str() {
            return Err(format!("Quotes for {title} were due by {}. Ask your contact whether they still take one", rfq.due_date));
        }
        let old = self.vendor_quotes.iter().find(|q| q.rfq_id == Some(rfq_id) && q.vendor_id == Some(vendor)).cloned();
        if let Some(o) = old.as_ref().filter(|o| o.status != QuoteStatus::Received) {
            return Err(format!("Your quote {} was {} already", o.number, o.status.as_str().to_lowercase()));
        }
        let valid_until = form.valid_until.trim().to_string();
        if !valid_until.is_empty() && !is_canonical_date(&valid_until) {
            return Err("Enter the date your prices hold until as a date".into());
        }
        if !valid_until.is_empty() && valid_until.as_str() < ctx.today.as_str() {
            return Err("Your prices must hold until today at least".into());
        }
        if form.lines.len() > rfq.lines.len() {
            return Err(format!("{title} has {} lines", rfq.lines.len()));
        }
        for (what, x) in [("Freight", form.freight), ("Other costs", form.other_costs)] {
            if !x.is_finite() || !(0.0..=MAX_AMOUNT).contains(&x) {
                return Err(format!("{what} is out of range"));
            }
        }
        if form.payment_days > MAX_DAYS {
            return Err(format!("A payment period of more than {MAX_DAYS} days is not a quote"));
        }
        let mut lines = Vec::with_capacity(form.lines.len());
        for l in &form.lines {
            if [l.unit_price, l.quantity, l.min_qty].iter().any(|x| !x.is_finite() || x.abs() > MAX_AMOUNT) {
                return Err("A price or quantity is out of range".into());
            }
            lines.push(QuoteLine { description: typed(&l.description, SHORT, "description")?, ..l.clone() });
        }
        let notes = typed(&form.notes, LONG, "note")?;
        let mut quote = VendorQuote {
            rfq_id: Some(rfq_id),
            vendor_id: Some(vendor),
            vendor_reference: typed(&form.vendor_reference, SHORT, "reference")?,
            received_on: ctx.today.clone(),
            valid_until,
            status: QuoteStatus::Received,
            lines,
            freight: form.freight,
            other_costs: form.other_costs,
            payment_days: form.payment_days,
            payment_terms: typed(&form.payment_terms, SHORT, "payment terms")?,
            notes: notes.clone(),
            ..Default::default()
        };
        let (id, first) = match old {
            Some(o) => {
                // The company's notes and fields on it stay (the vendor does not see them).
                quote.id = o.id;
                quote.custom = o.custom.clone();
                quote.currency = o.currency.clone();
                quote.notes = match (o.notes.trim().is_empty(), notes.is_empty()) {
                    (_, true) => o.notes.clone(),
                    (true, false) => notes,
                    (false, false) => format!("{}\n{notes}", o.notes.trim_end()),
                };
                quote.guard(Some(&o));
                quote.check(self)?;
                let slot = self.get_mut::<VendorQuote>(o.id).ok_or("Quote not found")?;
                *slot = quote;
                (o.id, false)
            }
            None => (self.insert(quote)?, true),
        };
        let number = self.get::<VendorQuote>(id).map(|q| q.number.clone()).unwrap_or_default();
        let vendor_name = self.title_of(EntityKind::Vendor, vendor);
        let verb = if first { "sent" } else { "updated" };
        self.supplier_note(ctx, EntityKind::Rfq, rfq_id, format!("Supplier portal ({}): quote {number} of {vendor_name} {verb}", user.username));
        if first {
            let owner = self.purchasing_contact(Some((EntityKind::Rfq, rfq_id)));
            let notes = format!("Quote {number}, sent by {} on {}. Compare the quotes on the request.", user.username, ctx.now);
            self.supplier_todo(ctx, owner, format!("{title}: quote of {vendor_name} from the supplier portal"), notes);
        }
        Ok(Outcome::new(format!("Your quote {number} for {title} is {verb}. Thank you"), Some(EntityKind::VendorQuote), Some(id)))
    }

    fn acknowledge_order(&mut self, ctx: &Ctx, id: Id, delivery_on: &str, note: &str) -> Result<Outcome, String> {
        let (user, vendor) = self.supplier_account(ctx)?;
        self.check_today(ctx, user.id)?;
        let po = self.my_order(vendor, id)?.clone();
        if po.status != PoStatus::Ordered {
            return Err(format!("{} is {} already: there is nothing to confirm", po.number, po.status.as_str().to_lowercase()));
        }
        let date = delivery_on.trim().to_string();
        if !date.is_empty() && !is_canonical_date(&date) {
            return Err("Enter the delivery date as a date".into());
        }
        if !date.is_empty() && date < po.date {
            return Err(format!("The delivery date cannot be before the order date ({})", po.date));
        }
        let note = typed(note, LONG, "note")?;
        // Another date is a proposal: the expected date stays until staff accept it.
        let proposes = !date.is_empty() && date != po.expected_date;
        let o = self.get_mut::<PurchaseOrder>(id).ok_or(ORDER_NOT_FOUND)?;
        o.supplier.acknowledged_at = ctx.now.clone();
        o.supplier.acknowledged_by = user.username.clone();
        o.supplier.note = note.clone();
        o.supplier.declined_proposal.clear();
        if proposes {
            o.supplier.proposed_on = date.clone();
        } else {
            o.supplier.proposed_on.clear();
            o.supplier.confirmed_on = po.expected_date.clone();
        }
        let vendor_name = self.title_of(EntityKind::Vendor, vendor);
        let asked = if po.expected_date.is_empty() { "no date".to_string() } else { po.expected_date.clone() };
        let mut text = if proposes {
            format!("{vendor_name} confirmed {} for delivery on {date} (asked: {asked})", po.number)
        } else {
            format!("{vendor_name} confirmed {}", po.number)
        };
        if !note.is_empty() {
            text.push_str(&format!(". Their note: {note}"));
        }
        self.supplier_note(ctx, EntityKind::PurchaseOrder, id, format!("Supplier portal ({}): {text}", user.username));
        if proposes {
            let owner = self.purchasing_contact(Some((EntityKind::PurchaseOrder, id)));
            let notes = format!("{text}. Accept or decline the date on the purchase order: the expected date stays {asked} until you accept it.");
            self.supplier_todo(ctx, owner, format!("{}: {vendor_name} proposes delivery on {date}", po.number), notes);
            return Ok(Outcome::new(
                format!("Thank you: {} is confirmed. We answer your delivery date {date} shortly", po.number),
                Some(EntityKind::PurchaseOrder),
                Some(id),
            ));
        }
        Ok(Outcome::new(format!("Thank you: {} is confirmed", po.number), Some(EntityKind::PurchaseOrder), Some(id)))
    }

    /// Staff: the delivery date the vendor proposed becomes the expected
    /// date, or stays a declined proposal.
    fn decide_date(&mut self, ctx: &Ctx, id: Id, accept: bool) -> Result<Outcome, String> {
        let po = self.get::<PurchaseOrder>(id).cloned().ok_or(ORDER_NOT_FOUND)?;
        let proposed = po.supplier.proposed_on.clone();
        if proposed.is_empty() {
            return Err(format!("The vendor proposed no delivery date for {}", po.number));
        }
        if po.status != PoStatus::Ordered {
            return Err(format!("{} is {} already", po.number, po.status.as_str().to_lowercase()));
        }
        let o = self.get_mut::<PurchaseOrder>(id).ok_or(ORDER_NOT_FOUND)?;
        o.supplier.proposed_on.clear();
        let msg = if accept {
            o.expected_date = proposed.clone();
            o.supplier.confirmed_on = proposed.clone();
            o.supplier.declined_proposal.clear();
            format!("{}: delivery on {proposed} accepted; it is the expected date now", po.number)
        } else {
            o.supplier.declined_proposal = proposed.clone();
            format!("{}: delivery on {proposed} declined; the expected date stays {}", po.number, po.expected_date)
        };
        self.note(ctx, EntityKind::PurchaseOrder, id, msg.clone());
        Ok(Outcome::new(msg, Some(EntityKind::PurchaseOrder), Some(id)))
    }

    fn shipment_notice(&mut self, ctx: &Ctx, id: Id, n: ShipmentNotice) -> Result<Outcome, String> {
        let (user, vendor) = self.supplier_account(ctx)?;
        self.check_today(ctx, user.id)?;
        let po = self.my_order(vendor, id)?.clone();
        if po.status != PoStatus::Ordered {
            return Err(format!("{} is {} already: no more goods are expected on it", po.number, po.status.as_str().to_lowercase()));
        }
        if po.supplier.shipments.len() >= MAX_NOTICES {
            return Err(format!("{} has {MAX_NOTICES} shipment notices already. Please call or e-mail us", po.number));
        }
        let expected = n.expected_on.trim().to_string();
        if !is_canonical_date(&expected) {
            return Err("Enter when the goods arrive, as a date".into());
        }
        if expected < po.date {
            return Err(format!("The goods cannot arrive before the order date ({})", po.date));
        }
        let shipped = n.shipped_on.trim().to_string();
        if !shipped.is_empty() && (!is_canonical_date(&shipped) || shipped > expected) {
            return Err("Enter the shipping date as a date, on or before the arrival".into());
        }
        if n.lines.is_empty() {
            return Err("Enter what you ship".into());
        }
        let mut seen = HashSet::new();
        let mut lines = Vec::with_capacity(n.lines.len());
        let mut what = Vec::with_capacity(n.lines.len());
        for l in &n.lines {
            let ordered = po.lines.get(l.order_line as usize).ok_or("A line of the notice is not on the order")?;
            if !seen.insert(l.order_line) {
                return Err("A line is on the notice twice".into());
            }
            if !l.quantity.is_finite() || l.quantity <= 0.0 {
                return Err("Enter the quantity shipped of each line".into());
            }
            if l.quantity > ordered.quantity + 1e-9 {
                return Err(format!("The order has {} of {}", ordered.quantity, ordered.description));
            }
            lines.push(NoticeLine { order_line: l.order_line, quantity: l.quantity });
            what.push(format!("{} × {}", round2(l.quantity), ordered.description));
        }
        lines.sort_by_key(|l| l.order_line);
        let notice = ShipmentNotice {
            sent_at: ctx.now.clone(),
            sent_by: user.username.clone(),
            shipped_on: shipped,
            expected_on: expected.clone(),
            carrier: typed(&n.carrier, SHORT, "carrier")?,
            tracking: typed(&n.tracking, SHORT, "tracking number")?,
            note: typed(&n.note, LONG, "note")?,
            lines,
        };
        let mut text = format!("arriving {expected}: {}", what.join(", "));
        let via: Vec<&str> = [notice.carrier.as_str(), notice.tracking.as_str()].into_iter().filter(|x| !x.is_empty()).collect();
        if !via.is_empty() {
            text.push_str(&format!(" ({})", via.join(", ")));
        }
        if !notice.note.is_empty() {
            text.push_str(&format!(". Their note: {}", notice.note));
        }
        let o = self.get_mut::<PurchaseOrder>(id).ok_or(ORDER_NOT_FOUND)?;
        o.supplier.shipments.push(notice);
        let vendor_name = self.title_of(EntityKind::Vendor, vendor);
        self.supplier_note(ctx, EntityKind::PurchaseOrder, id, format!("Supplier portal ({}): shipment {text}", user.username));
        let owner = self.purchasing_contact(Some((EntityKind::PurchaseOrder, id)));
        self.supplier_todo(ctx, owner, format!("{}: {vendor_name} ships, arriving {expected}", po.number), format!("Shipment {text}"));
        Ok(Outcome::new(format!("Thank you: the shipment for {} is announced", po.number), Some(EntityKind::PurchaseOrder), Some(id)))
    }

    /// A vendor tells about its invoice: a draft bill for staff to check
    /// (what was received of the order and is not billed yet, at the order's
    /// prices; else one line with the total). Posting it is up to finance.
    fn bill_notice(&mut self, ctx: &Ctx, po_id: Option<Id>, number: &str, date: &str, amount: f64, note: &str) -> Result<Outcome, String> {
        let (user, vendor) = self.supplier_account(ctx)?;
        self.check_today(ctx, user.id)?;
        let po = match po_id {
            Some(id) => Some(self.my_order(vendor, id)?.clone()),
            None => None,
        };
        if let Some(p) = po.as_ref().filter(|p| p.status == PoStatus::Cancelled) {
            return Err(format!("{} was cancelled", p.number));
        }
        let number = typed(number, SHORT, "invoice number")?;
        if number.is_empty() {
            return Err("Enter your invoice number".into());
        }
        let date = date.trim().to_string();
        if !is_canonical_date(&date) {
            return Err("Enter the date of your invoice".into());
        }
        if date.as_str() > ctx.today.as_str() {
            return Err("The invoice date cannot be in the future".into());
        }
        if !amount.is_finite() || amount <= 0.0 || amount > MAX_AMOUNT {
            return Err("Enter the total of your invoice".into());
        }
        let amount = round2(amount);
        let note = typed(note, LONG, "note")?;
        let known = |b: &Bill| {
            b.vendor_id == Some(vendor) && !b.credit_note && b.status != InvoiceStatus::Cancelled && b.vendor_reference.trim().eq_ignore_ascii_case(&number)
        };
        if self.bills.iter().any(known) {
            return Err(format!("We have your invoice {number} already"));
        }
        let currency = match &po {
            Some(p) => self.currency_of(&p.currency).to_string(),
            None => self.currency_of(&self.vendor_currency(Some(vendor))).to_string(),
        };
        let mut notes = format!(
            "Sent in the supplier portal by {} on {}: invoice {number} of {date}, total {amount:.2} {currency} as stated by the vendor. Check it against the invoice and the order before posting",
            user.username, ctx.today
        );
        if !note.is_empty() {
            notes.push_str(&format!(". Their note: {note}"));
        }
        // From the order when it has goods to bill; else one line with the total.
        let from_order = po.as_ref().and_then(|p| self.draft_vendor_bill(ctx, p.id, None).ok());
        let id = match from_order {
            Some(id) => id,
            None => {
                let what = match &po {
                    Some(p) => format!("Invoice {number} for purchase order {}", p.number),
                    None => format!("Invoice {number}"),
                };
                self.insert(Bill {
                    vendor_id: Some(vendor),
                    date: ctx.today.clone(),
                    lines: vec![DocLine {
                        description: format!("{what}: total as stated in the supplier portal (enter the lines and tax before posting)"),
                        quantity: 1.0,
                        unit_price: amount,
                        ..Default::default()
                    }],
                    ..Default::default()
                })?
            }
        };
        let mut bill = self.get::<Bill>(id).cloned().ok_or("Bill not found")?;
        bill.vendor_reference = number.clone();
        bill.vendor_invoice_date = date;
        bill.notes = notes;
        // The vendor's payment term counts from the date of its invoice.
        bill.due_date.clear();
        bill.check(self)?;
        bill.portal_by = user.username.clone();
        let total = bill.total();
        if let Some(slot) = self.get_mut::<Bill>(id) {
            *slot = bill;
        }
        let vendor_name = self.title_of(EntityKind::Vendor, vendor);
        let order = po.as_ref().map(|p| format!(" for {}", p.number)).unwrap_or_default();
        self.supplier_note(ctx, EntityKind::Bill, id, format!("Supplier portal ({}): invoice {number}{order}, {amount:.2} {currency}", user.username));
        let owner = self.purchasing_contact(po.as_ref().map(|p| (EntityKind::PurchaseOrder, p.id)));
        let check = if crate::money::same(total, amount) { String::new() } else { format!(" The draft totals {total:.2}: check the difference.") };
        self.supplier_todo(
            ctx,
            owner,
            format!("Check invoice {number} of {vendor_name}{order} (supplier portal)"),
            format!("A draft bill was made from it: {amount:.2} {currency} as stated.{check} Post it once it matches the invoice and the goods."),
        );
        Ok(Outcome::new(format!("Thank you: we received your invoice {number} and check it"), Some(EntityKind::Bill), Some(id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Envelope;
    use serde_json::{json, Value};

    const TODAY: &str = "2026-12-13";

    fn run(db: &mut Database, user: &str, cmd: Command) -> Outcome {
        let label = format!("{cmd:?}");
        db.execute(Envelope { user: user.into(), now: format!("{TODAY}T10:00:00"), cmd }).unwrap_or_else(|e| panic!("{user}: {label} failed: {e}"))
    }

    fn without_audit(db: &Database) -> Value {
        let mut v = serde_json::to_value(db).unwrap();
        v["audit_log"] = Value::Null;
        v
    }

    /// Refused, and nothing changed.
    fn refused(db: &mut Database, user: &str, cmd: Command) -> String {
        let before = without_audit(db);
        let label = format!("{cmd:?}");
        let result = db.execute(Envelope { user: user.into(), now: format!("{TODAY}T10:00:00"), cmd });
        assert_eq!(before, without_audit(db), "{user}: refused {label} but changed data");
        match result {
            Err(e) => e,
            Ok(_) => panic!("{user}: {label} should have been refused"),
        }
    }

    fn act(action: SupplierAction) -> Command {
        Command::SupplierPortal { action }
    }

    /// Invite a person at `vendor`; their username.
    fn supplier(db: &mut Database, vendor: Id, email: &str) -> String {
        let id = run(db, "admin", act(SupplierAction::Invite { vendor_id: vendor, name: String::new(), email: email.into() })).id.expect("the account");
        db.get::<User>(id).unwrap().username.clone()
    }

    fn save(db: &mut Database, kind: EntityKind, record: Value) -> Id {
        run(db, "admin", Command::Save { kind, record }).id.expect("saved")
    }

    /// A purchase order of `vendor`, sent to it unless `draft`.
    fn order(db: &mut Database, vendor: Id, notes: &str, draft: bool) -> Id {
        let product = db.products[0].id;
        let lines = json!([{"product_id": product, "description": "Aluminium sheet", "quantity": 10.0, "unit_price": 5.0, "tax_rate": 19.0}]);
        let id = save(db, EntityKind::PurchaseOrder, json!({"vendor_id": vendor, "date": TODAY, "expected_date": "2026-12-20", "lines": lines, "notes": notes}));
        if !draft {
            run(db, "admin", Command::OrderPurchase { id });
        }
        id
    }

    /// A request for quotation of one product, sent to `vendors`.
    fn request(db: &mut Database, vendors: &[Id], due: &str) -> Id {
        let product = db.products[0].id;
        let vendors: Vec<Value> = vendors.iter().map(|v| json!({"vendor_id": v})).collect();
        let id = save(db, EntityKind::Rfq, json!({"date": "2026-12-01", "due_date": due, "lines": [{"product_id": product, "quantity": 50.0}], "vendors": vendors}));
        run(db, "admin", Command::SendRfq { id });
        id
    }

    fn quote(rfq_id: Id, price: f64, reference: &str) -> Command {
        let line = QuoteLine { rfq_line: 1, unit_price: price, lead_time_days: 5, ..Default::default() };
        act(SupplierAction::SubmitQuote { rfq_id, quote: QuoteForm { vendor_reference: reference.into(), lines: vec![line], payment_terms: format!("{reference} terms"), ..Default::default() } })
    }

    fn two_vendors(db: &Database) -> (Id, Id) {
        (db.vendors[0].id, db.vendors[1].id)
    }

    #[test]
    fn supplier_accounts_see_only_their_own_vendor() {
        let mut db = Database::demo(TODAY);
        let (a, b) = two_vendors(&db);
        let ua = supplier(&mut db, a, "Sales@Vendor-A.example");
        assert_eq!(ua, "sales@vendor-a.example", "the e-mail address is the username");
        let ub = supplier(&mut db, b, "sales@vendor-b.example");
        let u = db.user_by_name(&ua).unwrap().clone();
        assert_eq!((u.role, u.vendor_id, u.active, u.password_hash.is_empty()), (Role::Supplier, Some(a), true, true));
        refused(&mut db, "admin", act(SupplierAction::Invite { vendor_id: a, name: String::new(), email: ua.clone() }));

        let rfq = request(&mut db, &[a, b], "2026-12-31");
        run(&mut db, &ub, quote(rfq, 4.25, "SECRET-B-QUOTE"));
        let mine = order(&mut db, a, "Internal: negotiate the price down next time", false);
        let draft = order(&mut db, a, "Draft for A", true);
        let theirs = order(&mut db, b, "Order for the other vendor", false);
        let staff_draft = save(&mut db, EntityKind::Bill, json!({"vendor_id": a, "date": TODAY, "lines": [{"description": "Not checked yet", "quantity": 1.0, "unit_price": 99.0}]}));

        let view = db.view_for(Some(&u));
        assert!(view.vendors.len() == 1 && view.vendors[0].id == a && view.vendors[0].notes.is_empty());
        assert!(view.purchase_orders.iter().any(|o| o.id == mine), "the order sent to it");
        assert!(
            view.purchase_orders.iter().all(|o| db.get::<PurchaseOrder>(o.id).is_some_and(|x| x.vendor_id == Some(a) && shows_order(x))),
            "only orders sent to it"
        );
        assert!(view.purchase_orders.iter().all(|o| o.notes.is_empty() && o.lines.iter().all(|l| l.account_id.is_none())));
        assert!(!view.purchase_orders.iter().any(|o| o.id == draft || o.id == theirs));
        assert!(!view.bills.iter().any(|x| x.id == staff_draft), "drafts staff are working on stay hidden");
        assert!(view.bills.iter().all(|x| x.vendor_id == Some(a) && x.notes.is_empty() && x.expense_account_id.is_none()));
        assert!(view.payments.iter().all(|p| p.bill_id.is_some_and(|x| view.bills.iter().any(|v| v.id == x))));
        assert!(view.receipts.iter().all(|r| r.purchase_order_id.is_some_and(|o| view.purchase_orders.iter().any(|p| p.id == o))));
        let r = view.rfqs.iter().find(|r| r.id == rfq).expect("the request sent to it");
        assert!(r.vendors.len() == 1 && r.vendors[0].vendor_id == Some(a), "of the vendors asked only itself");
        assert!(view.vendor_quotes.iter().all(|q| q.vendor_id == Some(a)), "not the other vendor's quote");
        assert!(view.customers.is_empty() && view.employees.is_empty() && view.journal_entries.is_empty() && view.audit_log.is_empty());
        assert!(view.comments.is_empty() && view.attachments.is_empty() && view.activities.is_empty());
        assert!(view.users.len() == 1 && view.users[0].id == u.id && view.users[0].password_hash.is_empty());
        // Serialized, nothing of the other vendor is in it, nor in what changed.
        let b_name = db.get::<Vendor>(b).unwrap().name.clone();
        let text = serde_json::to_string(&view).unwrap();
        for secret in [b_name.as_str(), "SECRET-B", ub.as_str(), "Internal: negotiate", "Order for the other vendor", "Not checked yet"] {
            assert!(!text.contains(secret), "the view shows {secret}");
        }
        let keys = [(EntityKind::PurchaseOrder, theirs), (EntityKind::Vendor, b), (EntityKind::Rfq, rfq), (EntityKind::User, db.user_by_name(&ub).unwrap().id)];
        let delta = serde_json::to_string(&db.delta(&keys, 0, &u)).unwrap();
        assert!(!delta.contains(&b_name) && !delta.contains("SECRET-B") && !delta.contains(&ub));
        // And the other way round: the other vendor sees its quote, not this one's order.
        let them = db.user_by_name(&ub).unwrap().clone();
        let text = serde_json::to_string(&db.view_for(Some(&them))).unwrap();
        assert!(text.contains("SECRET-B") && !text.contains(&ua) && !text.contains(&db.get::<Vendor>(a).unwrap().name));
        assert!(db.notifications_for(&u, TODAY).is_empty(), "no staff notices");
        db.validate_changes(&Database::default()).unwrap();
    }

    #[test]
    fn quotes_follow_the_request() {
        let mut db = Database::demo(TODAY);
        let (a, b) = two_vendors(&db);
        let c = db.vendors[2].id;
        let ua = supplier(&mut db, a, "a@vendor.example");
        let uc = supplier(&mut db, c, "c@vendor.example");
        let rfq = request(&mut db, &[a, b], "2026-12-31");
        let todos = db.activities.len();

        refused(&mut db, &uc, quote(rfq, 4.0, "C")); // not asked
        refused(&mut db, "admin", quote(rfq, 4.0, "Staff")); // staff do not quote here
        let e = refused(&mut db, &ua, quote(rfq, -1.0, "A"));
        assert!(e.contains("price"), "{e}");
        let id = run(&mut db, &ua, quote(rfq, 4.0, "A-1")).id.expect("the quote");
        let q = db.get::<VendorQuote>(id).unwrap().clone();
        assert_eq!((q.status, q.vendor_id, q.rfq_id, q.received_on.as_str()), (QuoteStatus::Received, Some(a), Some(rfq), TODAY));
        assert_eq!(db.activities.len(), todos + 1, "purchasing is told");
        // Updated in place until it is decided.
        assert_eq!(run(&mut db, &ua, quote(rfq, 3.5, "A-2")).id, Some(id));
        assert_eq!((db.vendor_quotes.iter().filter(|x| x.rfq_id == Some(rfq)).count(), db.get::<VendorQuote>(id).unwrap().lines[0].unit_price), (1, 3.5));
        // Awarded: no more quotes.
        run(&mut db, "admin", Command::AwardRfq { id: rfq, awards: vec![crate::rfq::RfqAward { line: 1, quote_id: id }], update_prices: false });
        let e = refused(&mut db, &ua, quote(rfq, 3.0, "A-3"));
        assert!(e.contains("awarded"), "{e}");
        let view = db.view_for(db.user_by_name(&ua));
        let line = &view.rfqs.iter().find(|r| r.id == rfq).unwrap().lines[0];
        assert!(line.vendor_quote_id == Some(id) && line.purchase_order_id.is_some(), "it sees what it won");
        // Past the due date: refused.
        let late = request(&mut db, &[a], "2026-12-10");
        let e = refused(&mut db, &ua, quote(late, 4.0, "A-late"));
        assert!(e.contains("due"), "{e}");
        // A draft request was never sent: it does not exist for the vendor.
        let product = db.products[0].id;
        let unsent = save(&mut db, EntityKind::Rfq, json!({"date": TODAY, "lines": [{"product_id": product, "quantity": 1.0}], "vendors": [{"vendor_id": a}]}));
        let e = refused(&mut db, &ua, quote(unsent, 4.0, "A"));
        assert!(e.contains("not found"), "{e}");
        db.validate_changes(&Database::default()).unwrap();
    }

    #[test]
    fn orders_are_confirmed_and_shipments_announced() {
        let mut db = Database::demo(TODAY);
        let (a, b) = two_vendors(&db);
        let ua = supplier(&mut db, a, "a@vendor.example");
        let po = order(&mut db, a, "", false);
        let draft = order(&mut db, a, "", true);
        let theirs = order(&mut db, b, "", false);
        let ack = |id: Id, date: &str| act(SupplierAction::AcknowledgeOrder { id, delivery_on: date.into(), note: String::new() });

        let e = refused(&mut db, &ua, ack(theirs, ""));
        assert!(e.contains("not found"), "{e}");
        refused(&mut db, &ua, ack(draft, ""));
        refused(&mut db, &ua, ack(po, "2026-12-01")); // before the order date
        run(&mut db, &ua, ack(po, ""));
        let s = db.get::<PurchaseOrder>(po).unwrap().supplier.clone();
        assert_eq!((s.acknowledged_by.as_str(), s.confirmed_on.as_str(), s.proposed_on.as_str()), (ua.as_str(), "2026-12-20", ""));
        // Another date is a proposal: the expected date changes when staff accept it.
        let todos = db.activities.len();
        run(&mut db, &ua, ack(po, "2026-12-27"));
        let p = db.get::<PurchaseOrder>(po).unwrap();
        assert_eq!((p.expected_date.as_str(), p.supplier.proposed_on.as_str()), ("2026-12-20", "2026-12-27"));
        assert_eq!(db.activities.len(), todos + 1, "purchasing is asked");
        refused(&mut db, &ua, act(SupplierAction::DecideDate { id: po, accept: true }));
        refused(&mut db, "lukas", act(SupplierAction::DecideDate { id: po, accept: true })); // sales has no purchasing
        run(&mut db, "admin", act(SupplierAction::DecideDate { id: po, accept: true }));
        let p = db.get::<PurchaseOrder>(po).unwrap();
        assert_eq!((p.expected_date.as_str(), p.supplier.confirmed_on.as_str(), p.supplier.proposed_on.as_str()), ("2026-12-27", "2026-12-27", ""));
        let notice = |quantity: f64| ShipmentNotice {
            expected_on: "2026-12-26".into(),
            carrier: "Parcel Express".into(),
            tracking: "TRK-1".into(),
            lines: vec![NoticeLine { order_line: 0, quantity }],
            ..Default::default()
        };
        refused(&mut db, &ua, act(SupplierAction::ShipmentNotice { id: po, notice: notice(11.0) }));
        refused(&mut db, &ua, act(SupplierAction::ShipmentNotice { id: theirs, notice: notice(1.0) }));
        run(&mut db, &ua, act(SupplierAction::ShipmentNotice { id: po, notice: notice(10.0) }));
        let n = &db.get::<PurchaseOrder>(po).unwrap().supplier.shipments;
        assert_eq!((n.len(), n[0].sent_by.as_str(), n[0].tracking.as_str()), (1, ua.as_str(), "TRK-1"));
        assert!(db.comments.iter().any(|c| c.record_kind == EntityKind::PurchaseOrder && c.record_id == po && c.body.contains("TRK-1")), "staff see it on the order");
        db.validate_changes(&Database::default()).unwrap();
    }

    #[test]
    fn invoices_become_draft_bills_for_staff() {
        let mut db = Database::demo(TODAY);
        let (a, b) = two_vendors(&db);
        let ua = supplier(&mut db, a, "a@vendor.example");
        let po = order(&mut db, a, "", false);
        let theirs = order(&mut db, b, "", false);
        let notice = |po: Option<Id>, number: &str, amount: f64| {
            act(SupplierAction::BillNotice { purchase_order_id: po, invoice_number: number.into(), invoice_date: "2026-12-12".into(), amount, note: String::new() })
        };
        refused(&mut db, &ua, notice(None, "INV-1", 0.0));
        refused(&mut db, &ua, notice(None, "", 10.0));
        refused(&mut db, &ua, notice(Some(theirs), "INV-1", 10.0));
        let id = run(&mut db, &ua, notice(None, "INV-1", 119.0)).id.expect("the bill");
        let bill = db.get::<Bill>(id).unwrap().clone();
        assert_eq!((bill.status, bill.vendor_id, bill.vendor_reference.as_str(), bill.portal_by.as_str()), (InvoiceStatus::Draft, Some(a), "INV-1", ua.as_str()));
        assert_eq!((bill.lines.len(), bill.lines[0].unit_price), (1, 119.0), "one line with the total stated");
        let e = refused(&mut db, &ua, notice(None, "inv-1", 119.0));
        assert!(e.contains("already"), "{e}");
        refused(&mut db, &ua, Command::PostBill { id });
        // On an order with nothing received: one line too, named after the order.
        let id = run(&mut db, &ua, notice(Some(po), "INV-2", 59.5)).id.unwrap();
        assert!(db.get::<Bill>(id).unwrap().lines[0].description.contains(&db.get::<PurchaseOrder>(po).unwrap().number));
        // Received: the draft comes from the order.
        run(&mut db, "admin", Command::ReceivePurchase { id: po });
        let id = run(&mut db, &ua, notice(Some(po), "INV-3", 59.5)).id.unwrap();
        let bill = db.get::<Bill>(id).unwrap();
        assert_eq!((bill.purchase_order_id, bill.status), (Some(po), InvoiceStatus::Draft));
        let view = db.view_for(db.user_by_name(&ua));
        assert!(view.bills.iter().any(|x| x.id == id && x.vendor_reference == "INV-3"), "it sees the invoices it sent");
        db.validate_changes(&Database::default()).unwrap();
    }

    #[test]
    fn the_supplier_portal_refuses_everything_else() {
        let mut db = Database::demo(TODAY);
        let (a, b) = two_vendors(&db);
        let ua = supplier(&mut db, a, "a@vendor.example");
        let uid = db.user_by_name(&ua).unwrap().id;
        let po = order(&mut db, a, "", false);
        let own = serde_json::to_value(db.get::<Vendor>(a).unwrap()).unwrap();
        let settings = db.settings.clone();
        refused(&mut db, &ua, Command::Save { kind: EntityKind::Vendor, record: own });
        refused(&mut db, &ua, Command::UpdateSettings { settings });
        refused(&mut db, &ua, Command::ReceivePurchase { id: po });
        refused(&mut db, &ua, act(SupplierAction::Invite { vendor_id: a, name: String::new(), email: "friend@vendor.example".into() }));
        refused(&mut db, &ua, act(SupplierAction::SetAccess { user_id: uid, active: true }));
        refused(&mut db, &ua, Command::Portal { action: crate::portal::PortalAction::OpenCase { subject: "Hi".into(), description: String::new() } });
        // Files are refused: no uploads, and no documents to download.
        let attach: Command = serde_json::from_value(json!({"type": "Attach", "kind": "PurchaseOrder", "id": po, "file": {"name": "invoice.pdf", "size": 10}})).unwrap();
        refused(&mut db, &ua, attach);
        let u = db.user_by_name(&ua).unwrap().clone();
        assert!(db.attachments.iter().all(|x| !db.may_see_document(&u, x)));
        // Their own theme and date format, nothing of the staff app's.
        let prefs: Command = serde_json::from_value(json!({"type": "SetPrefs", "prefs": {"theme": "Dark", "compact": true}})).unwrap();
        run(&mut db, &ua, prefs);
        let p = &db.get::<User>(uid).unwrap().prefs;
        assert!(p.theme == crate::prefs::Theme::Dark && !p.compact, "{p:?}");
        // Staff without purchasing do not invite; nobody makes a supplier account in the users form.
        refused(&mut db, "lukas", act(SupplierAction::Invite { vendor_id: b, name: String::new(), email: "x@vendor.example".into() }));
        refused(&mut db, "admin", Command::Save { kind: EntityKind::User, record: json!({"username": "sneaky", "role": "Supplier", "vendor_id": a}) });
        let mut record = serde_json::to_value(db.get::<User>(uid).unwrap()).unwrap();
        record["role"] = json!("Admin");
        run(&mut db, "admin", Command::Save { kind: EntityKind::User, record });
        assert_eq!(db.get::<User>(uid).unwrap().role, Role::Supplier, "a portal account stays one");
        // Not a colleague's account; a switched-off account does nothing.
        let lea = db.user_by_name("lea").unwrap().id;
        refused(&mut db, "admin", act(SupplierAction::SetAccess { user_id: lea, active: false }));
        run(&mut db, "lea", act(SupplierAction::SetAccess { user_id: uid, active: false }));
        refused(&mut db, &ua, act(SupplierAction::AcknowledgeOrder { id: po, delivery_on: String::new(), note: String::new() }));
        assert!(Role::Supplier.is_portal() && !Role::STAFF.contains(&"Supplier"));
        db.validate_changes(&Database::default()).unwrap();
    }

    #[test]
    fn an_account_sends_a_limited_number_a_day() {
        let mut db = Database::demo(TODAY);
        let (a, _) = two_vendors(&db);
        let ua = supplier(&mut db, a, "a@vendor.example");
        let change = || act(SupplierAction::ChangeDetails { phone: "+49 30 1234".into(), contact_person: String::new(), email: String::new(), address: String::new(), note: String::new() });
        let before = db.get::<Vendor>(a).unwrap().clone();
        for _ in 0..ACTIONS_PER_DAY {
            run(&mut db, &ua, change());
        }
        assert_eq!(db.get::<Vendor>(a).unwrap(), &before, "a request: the vendor record stays as it is");
        let e = refused(&mut db, &ua, change());
        assert!(e.contains("tomorrow"), "{e}");
    }
}
