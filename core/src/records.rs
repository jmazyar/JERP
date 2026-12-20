//! Validation and workflow guards for every entity.
//!
//! * [`Record`] gives generic access to an entity's collection.
//! * [`Hooks`] holds per-entity rules: a display title, validation,
//!   automatic numbering, locking of posted documents and protection of
//!   workflow-controlled fields (status, journal links …) against edits.

use serde::{de::DeserializeOwned, Serialize};

use crate::db::{Database, Table};
use crate::model::*;
use crate::seed::ENGINE_ACCOUNTS;
use crate::util::{AccountingPeriod, add_days, is_email, working_days};

pub trait Hooks {
    /// Human readable label (used in dropdowns, search and audit log).
    fn title(&self) -> String;

    /// Validate and normalise before saving.
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        Ok(())
    }

    /// Give the record a document number once its id is known.
    fn assign_number(&mut self, _id: Id) {}

    /// Locked records cannot be edited or deleted any more.
    fn locked(&self) -> bool {
        false
    }

    /// Protect workflow fields. `old` is the stored version when updating,
    /// `None` when creating.
    fn guard(&mut self, _old: Option<&Self>)
    where
        Self: Sized,
    {
    }
}

pub trait Record: Serialize + DeserializeOwned + Clone + Default + PartialEq + Hooks + Send + Sync + 'static {
    const KIND: EntityKind;
    /// Name of the collection in the data file (`"invoices"`).
    const FIELD: &'static str;
    fn id(&self) -> Id;
    fn set_id(&mut self, id: Id);
    fn coll(db: &Database) -> &Table<Self>;
    fn coll_mut(db: &mut Database) -> &mut Table<Self>;
}

macro_rules! record {
    ($t:ty, $field:ident, $kind:ident) => {
        impl Record for $t {
            const KIND: EntityKind = EntityKind::$kind;
            const FIELD: &'static str = stringify!($field);
            fn id(&self) -> Id {
                self.id
            }
            fn set_id(&mut self, id: Id) {
                self.id = id;
            }
            fn coll(db: &Database) -> &Table<Self> {
                &db.$field
            }
            fn coll_mut(db: &mut Database) -> &mut Table<Self> {
                &mut db.$field
            }
        }
    };
}

record!(Customer, customers, Customer);
record!(Contact, contacts, Contact);
record!(Lead, leads, Lead);
record!(Opportunity, opportunities, Opportunity);
record!(Activity, activities, Activity);
record!(Case, cases, Case);
record!(Campaign, campaigns, Campaign);
record!(SalesOrder, sales_orders, SalesOrder);
record!(Vendor, vendors, Vendor);
record!(PurchaseOrder, purchase_orders, PurchaseOrder);
record!(Product, products, Product);
record!(Warehouse, warehouses, Warehouse);
record!(StockMove, stock_moves, StockMove);
record!(Bom, boms, Bom);
record!(WorkOrder, work_orders, WorkOrder);
record!(Account, accounts, Account);
record!(CostCenter, cost_centers, CostCenter);
record!(JournalEntry, journal_entries, JournalEntry);
record!(Invoice, invoices, Invoice);
record!(Bill, bills, Bill);
record!(Payment, payments, Payment);
record!(Asset, assets, Asset);
record!(Department, departments, Department);
record!(Employee, employees, Employee);
record!(LeaveRequest, leave_requests, LeaveRequest);
record!(ExpenseClaim, expense_claims, ExpenseClaim);
record!(Payslip, payslips, Payslip);
record!(PayrollRules, payroll_rules, PayrollRules);
record!(PayItem, pay_items, PayItem);
record!(Job, jobs, Job);
record!(Candidate, candidates, Candidate);
record!(Interview, interviews, Interview);
record!(Offer, offers, Offer);
record!(EmailTemplate, email_templates, EmailTemplate);
record!(Project, projects, Project);
record!(Task, tasks, Task);
record!(TimeEntry, time_entries, TimeEntry);
record!(User, users, User);
record!(Contract, contracts, Contract);
record!(PriceList, price_lists, PriceList);
record!(ReturnOrder, return_orders, ReturnOrder);
record!(Quota, quotas, Quota);
record!(Article, articles, Article);
record!(Requisition, requisitions, Requisition);
record!(Inspection, inspections, Inspection);
record!(Equipment, equipment, Equipment);
record!(MaintenanceOrder, maintenance_orders, MaintenanceOrder);
record!(BankTransaction, bank_transactions, BankTransaction);
record!(Budget, budgets, Budget);
record!(Review, reviews, Review);
record!(Comment, comments, Comment);
record!(Attachment, attachments, Attachment);

/// Runs `$e` with `$t` bound to the concrete type behind an [`EntityKind`].
macro_rules! with_type {
    ($kind:expr, $t:ident => $e:expr) => {
        match $kind {
            EntityKind::Customer => { type $t = Customer; $e }
            EntityKind::Contact => { type $t = Contact; $e }
            EntityKind::Lead => { type $t = Lead; $e }
            EntityKind::Opportunity => { type $t = Opportunity; $e }
            EntityKind::Activity => { type $t = Activity; $e }
            EntityKind::Case => { type $t = Case; $e }
            EntityKind::Campaign => { type $t = Campaign; $e }
            EntityKind::SalesOrder => { type $t = SalesOrder; $e }
            EntityKind::Vendor => { type $t = Vendor; $e }
            EntityKind::PurchaseOrder => { type $t = PurchaseOrder; $e }
            EntityKind::Product => { type $t = Product; $e }
            EntityKind::Warehouse => { type $t = Warehouse; $e }
            EntityKind::StockMove => { type $t = StockMove; $e }
            EntityKind::Bom => { type $t = Bom; $e }
            EntityKind::WorkOrder => { type $t = WorkOrder; $e }
            EntityKind::Account => { type $t = Account; $e }
            EntityKind::CostCenter => { type $t = CostCenter; $e }
            EntityKind::JournalEntry => { type $t = JournalEntry; $e }
            EntityKind::Invoice => { type $t = Invoice; $e }
            EntityKind::Bill => { type $t = Bill; $e }
            EntityKind::Payment => { type $t = Payment; $e }
            EntityKind::Asset => { type $t = Asset; $e }
            EntityKind::Department => { type $t = Department; $e }
            EntityKind::Employee => { type $t = Employee; $e }
            EntityKind::LeaveRequest => { type $t = LeaveRequest; $e }
            EntityKind::ExpenseClaim => { type $t = ExpenseClaim; $e }
            EntityKind::Payslip => { type $t = Payslip; $e }
            EntityKind::PayrollRules => { type $t = PayrollRules; $e }
            EntityKind::PayItem => { type $t = PayItem; $e }
            EntityKind::Job => { type $t = Job; $e }
            EntityKind::Candidate => { type $t = Candidate; $e }
            EntityKind::Interview => { type $t = Interview; $e }
            EntityKind::Offer => { type $t = Offer; $e }
            EntityKind::EmailTemplate => { type $t = EmailTemplate; $e }
            EntityKind::Project => { type $t = Project; $e }
            EntityKind::Task => { type $t = Task; $e }
            EntityKind::TimeEntry => { type $t = TimeEntry; $e }
            EntityKind::User => { type $t = User; $e }
            EntityKind::Contract => { type $t = Contract; $e }
            EntityKind::PriceList => { type $t = PriceList; $e }
            EntityKind::ReturnOrder => { type $t = ReturnOrder; $e }
            EntityKind::Quota => { type $t = Quota; $e }
            EntityKind::Article => { type $t = Article; $e }
            EntityKind::Requisition => { type $t = Requisition; $e }
            EntityKind::Inspection => { type $t = Inspection; $e }
            EntityKind::Equipment => { type $t = Equipment; $e }
            EntityKind::MaintenanceOrder => { type $t = MaintenanceOrder; $e }
            EntityKind::BankTransaction => { type $t = BankTransaction; $e }
            EntityKind::Budget => { type $t = Budget; $e }
            EntityKind::Review => { type $t = Review; $e }
            EntityKind::Comment => { type $t = Comment; $e }
            EntityKind::Attachment => { type $t = Attachment; $e }
        }
    };
}
pub(crate) use with_type;

// ───────────────────────────── helpers ─────────────────────────────

fn required(value: &str, label: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        Err(format!("{label} is required"))
    } else {
        Ok(())
    }
}

fn optional_email(value: &str) -> Result<(), String> {
    if !value.trim().is_empty() && !is_email(value) {
        Err(format!("'{value}' is not a valid e-mail address"))
    } else {
        Ok(())
    }
}

fn need<T>(value: &Option<T>, label: &str) -> Result<(), String> {
    if value.is_none() {
        Err(format!("{label} is required"))
    } else {
        Ok(())
    }
}

fn number(prefix: &str, id: Id, current: &mut String) {
    if current.trim().is_empty() {
        *current = format!("{prefix}-{id:05}");
    }
}

/// The due date of a document dated `date`: after the partner's payment
/// terms, or the company's when the partner has none.
fn due_after_terms(date: &str, partner_terms: Option<u32>, db: &Database) -> String {
    let terms = partner_terms.filter(|t| *t > 0).unwrap_or(db.settings.payment_terms_days);
    add_days(date, i64::from(terms))
}

/// Name, e-mail and payment terms of a customer or vendor.
fn check_partner(name: &str, email: &str, terms: &mut u32, db: &Database) -> Result<(), String> {
    required(name, "Name")?;
    optional_email(email)?;
    if *terms == 0 {
        *terms = db.settings.payment_terms_days;
    }
    Ok(())
}

fn check_lines(lines: &mut Vec<DocLine>, db: &Database) -> Result<(), String> {
    lines.retain(|l| l.product_id.is_some() || !l.description.trim().is_empty() || l.unit_price != 0.0);
    for l in lines.iter_mut() {
        if l.quantity <= 0.0 {
            return Err("Line quantities must be greater than zero".into());
        }
        if !(0.0..=100.0).contains(&l.discount_pct) {
            return Err("Line discounts must be between 0 and 100 %".into());
        }
        if l.tax_rate < 0.0 {
            return Err("Tax rates cannot be negative".into());
        }
        if l.description.trim().is_empty() {
            if let Some(p) = l.product_id.and_then(|id| db.get::<Product>(id)) {
                l.description = p.name.clone();
            }
        }
    }
    Ok(())
}

// ─────────────────────────────── hooks ───────────────────────────────

impl Hooks for Customer {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        check_partner(&self.name, &self.email, &mut self.payment_terms_days, db)
    }
}

impl Hooks for Vendor {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        check_partner(&self.name, &self.email, &mut self.payment_terms_days, db)
    }
}

impl Hooks for Lead {
    fn title(&self) -> String {
        let name = self.full_name();
        match (name.is_empty(), self.company.is_empty()) {
            (false, false) => format!("{name} · {}", self.company),
            (true, _) => self.company.clone(),
            (false, true) => name,
        }
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        if self.last_name.trim().is_empty() && self.company.trim().is_empty() {
            return Err("Enter at least a last name or a company".into());
        }
        optional_email(&self.email)?;
        if self.estimated_value < 0.0 {
            return Err("Estimated value cannot be negative".into());
        }
        let email = self.email.trim().to_lowercase();
        if !email.is_empty() {
            let dup = db.leads.iter().find(|l| {
                l.id != self.id && l.status != LeadStatus::Converted && l.email.trim().to_lowercase() == email
            });
            if let Some(d) = dup {
                return Err(format!("Possible duplicate: lead '{}' already uses {}", d.title(), self.email));
            }
        }
        Ok(())
    }
    fn locked(&self) -> bool {
        self.status == LeadStatus::Converted
    }
    fn guard(&mut self, old: Option<&Self>) {
        // Conversion fields are set by the ConvertLead command only.
        let (on, c, p, o) = old
            .map(|o| (o.converted_on.clone(), o.customer_id, o.contact_id, o.opportunity_id))
            .unwrap_or_default();
        self.converted_on = on;
        self.customer_id = c;
        self.contact_id = p;
        self.opportunity_id = o;
        if self.status == LeadStatus::Converted && old.map(|o| o.status) != Some(LeadStatus::Converted) {
            self.status = old.map(|o| o.status).unwrap_or_default();
        }
    }
}

impl Hooks for Contact {
    fn title(&self) -> String {
        self.full_name()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.last_name, "Last name")?;
        optional_email(&self.email)?;
        let email = self.email.trim().to_lowercase();
        if !email.is_empty() {
            if let Some(d) = db.contacts.iter().find(|c| c.id != self.id && c.email.trim().to_lowercase() == email) {
                return Err(format!("Duplicate: contact '{}' already uses {}", d.full_name(), self.email));
            }
        }
        Ok(())
    }
}

impl Hooks for Opportunity {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        need(&self.customer_id, "Account")?;
        required(&self.close_date, "Close date")?;
        if let (Some(c), Some(cust)) = (self.contact_id.and_then(|c| db.get::<Contact>(c)), self.customer_id) {
            if c.customer_id.is_some() && c.customer_id != Some(cust) {
                return Err(format!("{} works for another account", c.full_name()));
            }
        }
        check_lines(&mut self.lines, db)?;
        if !self.lines.is_empty() {
            self.amount = totals(&self.lines).0;
        }
        if self.amount < 0.0 {
            return Err("Amount cannot be negative".into());
        }
        self.won_amount = match self.stage {
            OppStage::ClosedWon => self.won_amount.or_else(|| db.confirmed_value(self.id)),
            _ => None,
        };
        self.probability = match self.stage {
            OppStage::ClosedWon => 100.0,
            OppStage::ClosedLost => 0.0,
            s if self.probability <= 0.0 => s.probability(),
            _ => self.probability.clamp(0.0, 100.0),
        };
        if self.stage == OppStage::ClosedLost && self.lost_reason.trim().is_empty() {
            self.lost_reason = "Not specified".into();
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("OPP", id, &mut self.number)
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.quote_id = o.quote_id;
                self.won_amount = o.won_amount;
            }
            None => {
                self.quote_id = None;
                self.won_amount = None;
            }
        }
    }
}

impl Hooks for Activity {
    fn title(&self) -> String {
        self.subject.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        if self.subject.trim().is_empty() {
            let first = self.notes.lines().next().unwrap_or("").trim();
            self.subject = if first.is_empty() {
                crate::schema::humanize(self.kind.as_str())
            } else {
                first.chars().take(80).collect()
            };
        }
        required(&self.date, "Date")?;
        if self.kind == ActivityKind::Note {
            self.status = ActivityStatus::Done;
        }
        // Roll the activity up to its account so it shows on the account timeline.
        if self.customer_id.is_none() {
            self.customer_id = self
                .contact_id
                .and_then(|c| db.get::<Contact>(c))
                .and_then(|c| c.customer_id)
                .or_else(|| self.opportunity_id.and_then(|o| db.get::<Opportunity>(o)).and_then(|o| o.customer_id))
                .or_else(|| self.case_id.and_then(|c| db.get::<Case>(c)).and_then(|c| c.customer_id))
                .or_else(|| self.lead_id.and_then(|l| db.get::<Lead>(l)).and_then(|l| l.customer_id));
        }
        Ok(())
    }
}

impl Hooks for Case {
    fn title(&self) -> String {
        if self.number.is_empty() {
            self.subject.clone()
        } else {
            format!("{} · {}", self.number, self.subject)
        }
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.subject, "Subject")?;
        required(&self.opened_on, "Opened on")?;
        if self.customer_id.is_none() {
            self.customer_id = self.contact_id.and_then(|c| db.get::<Contact>(c)).and_then(|c| c.customer_id);
        }
        if self.due_date.trim().is_empty() {
            self.due_date = add_days(&self.opened_on, self.priority.sla_days());
        }
        if self.is_open() {
            self.resolved_on.clear();
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("CS", id, &mut self.number)
    }
    fn guard(&mut self, old: Option<&Self>) {
        if let Some(o) = old {
            self.number = o.number.clone();
            if o.priority != self.priority && o.due_date == self.due_date {
                // priority changed: recompute the deadline
                self.due_date.clear();
            }
        }
    }
}

impl Hooks for Campaign {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        if !self.start_date.is_empty() && !self.end_date.is_empty() && self.end_date < self.start_date {
            return Err("The end date is before the start date".into());
        }
        if self.budget < 0.0 || self.actual_cost < 0.0 {
            return Err("Amounts cannot be negative".into());
        }
        Ok(())
    }
}

impl Hooks for SalesOrder {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.customer_id, "Customer")?;
        required(&self.date, "Date")?;
        check_lines(&mut self.lines, db)?;
        db.apply_prices(self.customer_id, &self.date, &mut self.lines);
        if self.warehouse_id.is_none() {
            self.warehouse_id = db.warehouses.first().map(|w| w.id);
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("SO", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != OrderStatus::Quotation
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.status = o.status;
                self.invoice_id = o.invoice_id;
                self.number = o.number.clone();
                self.opportunity_id = o.opportunity_id;
            }
            None => {
                self.status = OrderStatus::Quotation;
                self.invoice_id = None;
            }
        }
    }
}

impl Hooks for PurchaseOrder {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.vendor_id, "Vendor")?;
        required(&self.date, "Date")?;
        check_lines(&mut self.lines, db)?;
        if self.warehouse_id.is_none() {
            self.warehouse_id = db.warehouses.first().map(|w| w.id);
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("PO", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != PoStatus::Draft
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.status = o.status;
                self.bill_id = o.bill_id;
                self.number = o.number.clone();
            }
            None => {
                self.status = PoStatus::Draft;
                self.bill_id = None;
            }
        }
    }
}

impl Hooks for Product {
    fn title(&self) -> String {
        if self.sku.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {}", self.sku, self.name)
        }
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.sku, "SKU")?;
        required(&self.name, "Name")?;
        if db.products.iter().any(|p| p.id != self.id && p.sku.eq_ignore_ascii_case(&self.sku)) {
            return Err(format!("SKU '{}' is already used by another product", self.sku));
        }
        if self.unit.trim().is_empty() {
            self.unit = "pcs".into();
        }
        if self.sale_price < 0.0 || self.cost_price < 0.0 {
            return Err("Prices cannot be negative".into());
        }
        // Goods in stock are in the books (account 1200) at quantity × cost.
        // Changing either side here would leave the account behind.
        if let Some(old) = db.get::<Product>(self.id) {
            let now_service = self.kind == ProductKind::Service && old.kind != ProductKind::Service;
            if now_service || self.cost_price != old.cost_price {
                let on_hand = db.on_hand(self.id, None);
                if on_hand != 0.0 && now_service {
                    return Err(format!(
                        "{} cannot become a service while {on_hand} {} are in stock. Take them out with a stock adjustment first.",
                        old.name, old.unit
                    ));
                }
                if on_hand != 0.0 {
                    return Err(format!(
                        "The cost price of {} cannot be changed while {on_hand} {} are in stock: it is their average cost. To revalue them, take the stock out with an adjustment and book it in again at the new unit cost.",
                        old.name, old.unit
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Hooks for Warehouse {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.name, "Name")
    }
}

impl Hooks for StockMove {
    fn title(&self) -> String {
        format!("{} {} · {}", self.kind, self.quantity, self.reference)
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.product_id, "Product")?;
        need(&self.warehouse_id, "Warehouse")?;
        required(&self.date, "Date")?;
        if self.quantity == 0.0 {
            return Err("Quantity cannot be zero".into());
        }
        let product = self.product_id.and_then(|id| db.get::<Product>(id)).ok_or("Unknown product")?;
        if product.kind == ProductKind::Service {
            return Err("Services are not kept in stock".into());
        }
        if self.unit_cost < 0.0 {
            return Err("The unit cost cannot be negative".into());
        }
        // Goods leave at the average cost; only goods coming in can have
        // their own.
        if self.unit_cost == 0.0 || self.quantity < 0.0 {
            self.unit_cost = product.cost_price;
        }
        if self.quantity < 0.0 {
            let on_hand = db.on_hand(product.id, self.warehouse_id);
            if on_hand + self.quantity < -0.0001 {
                return Err(format!("Only {on_hand} {} of {} in stock", product.unit, product.name));
            }
        }
        Ok(())
    }
    fn locked(&self) -> bool {
        true // the stock ledger is append-only; correct with a new adjustment
    }
}

impl Hooks for Bom {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.product_id, "Finished product")?;
        if self.quantity <= 0.0 {
            self.quantity = 1.0;
        }
        self.components.retain(|c| c.product_id.is_some());
        if self.components.is_empty() {
            return Err("Add at least one component".into());
        }
        if self.components.iter().any(|c| c.quantity <= 0.0) {
            return Err("Component quantities must be greater than zero".into());
        }
        if self.components.iter().any(|c| c.product_id == self.product_id) {
            return Err("A product cannot be a component of itself".into());
        }
        if let Some(part) = self.cycle_through(db) {
            let name = |id: Id| db.get::<Product>(id).map(|p| p.name.clone()).unwrap_or_else(|| format!("#{id}"));
            let made = self.product_id.map(name).unwrap_or_default();
            return Err(format!(
                "{} is made from {made} (through its own bill of materials), so {made} cannot contain it: the bills of materials would go round in a circle",
                name(part)
            ));
        }
        if self.name.trim().is_empty() {
            if let Some(p) = self.product_id.and_then(|id| db.get::<Product>(id)) {
                self.name = format!("BOM {}", p.name);
            }
        }
        Ok(())
    }
}

impl Bom {
    /// The component through which this bill of materials would contain its
    /// own product again, via the bills of materials of its components.
    fn cycle_through(&self, db: &Database) -> Option<Id> {
        let target = self.product_id?;
        let mut parts: std::collections::BTreeMap<Id, Vec<Id>> = std::collections::BTreeMap::new();
        for b in db.boms.iter().filter(|b| b.id != self.id) {
            if let Some(p) = b.product_id {
                parts.entry(p).or_default().extend(b.components.iter().filter_map(|c| c.product_id));
            }
        }
        for first in self.components.iter().filter_map(|c| c.product_id) {
            let mut seen = std::collections::BTreeSet::new();
            let mut todo = vec![first];
            while let Some(p) = todo.pop() {
                if p == target {
                    return Some(first);
                }
                if seen.insert(p) {
                    todo.extend(parts.get(&p).into_iter().flatten().copied());
                }
            }
        }
        None
    }
}

impl Hooks for WorkOrder {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.bom_id, "Bill of materials")?;
        if self.quantity <= 0.0 {
            return Err("Quantity must be greater than zero".into());
        }
        if self.warehouse_id.is_none() {
            self.warehouse_id = db.warehouses.first().map(|w| w.id);
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("WO", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        matches!(self.status, WoStatus::Done | WoStatus::Cancelled)
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.status = o.status;
                self.number = o.number.clone();
            }
            None => self.status = WoStatus::Planned,
        }
    }
}

impl Hooks for Account {
    fn title(&self) -> String {
        format!("{} {}", self.code, self.name)
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.code, "Code")?;
        required(&self.name, "Name")?;
        if db.accounts.iter().any(|a| a.id != self.id && a.code == self.code) {
            return Err(format!("Account code {} already exists", self.code));
        }
        if let Some(old) = db.get::<Account>(self.id).filter(|a| ENGINE_ACCOUNTS.contains(&a.code.as_str())) {
            if self.code != old.code || self.kind != old.kind {
                return Err(format!(
                    "The code and type of account {} cannot be changed: JERP posts to it automatically. You can change its name.",
                    old.code
                ));
            }
        }
        Ok(())
    }
}

impl Hooks for CostCenter {
    fn title(&self) -> String {
        format!("{} {}", self.code, self.name)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.code, "Code")?;
        required(&self.name, "Name")
    }
}

impl Hooks for JournalEntry {
    fn title(&self) -> String {
        format!("{} {}", self.number, self.memo)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.date, "Date")?;
        for l in &mut self.lines {
            (l.debit, l.credit) = (crate::util::round2(l.debit), crate::util::round2(l.credit));
        }
        self.lines.retain(|l| l.account_id.is_some() || l.debit != 0.0 || l.credit != 0.0);
        if self.lines.iter().any(|l| l.debit < 0.0 || l.credit < 0.0) {
            return Err("Debit and credit amounts cannot be negative".into());
        }
        if self.source.is_empty() {
            self.source = "Manual".into();
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("JE", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != DocStatus::Draft
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.status = o.status;
                self.number = o.number.clone();
                self.reversed_by = o.reversed_by;
            }
            None => {
                self.status = DocStatus::Draft;
                self.reversed_by = None;
            }
        }
    }
}

impl Hooks for Invoice {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.customer_id, "Customer")?;
        required(&self.date, "Date")?;
        check_lines(&mut self.lines, db)?;
        if self.total() < 0.0 {
            return Err("An invoice cannot total below zero: to give money back, issue a credit note".into());
        }
        // An order is invoiced at the prices it was confirmed with.
        if self.sales_order_id.is_none() {
            db.apply_prices(self.customer_id, &self.date, &mut self.lines);
        }
        if self.due_date.is_empty() {
            let terms = self.customer_id.and_then(|id| db.get::<Customer>(id)).map(|c| c.payment_terms_days);
            self.due_date = due_after_terms(&self.date, terms, db);
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("INV", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != InvoiceStatus::Draft
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.status = o.status;
                self.paid = o.paid;
                self.journal_id = o.journal_id;
                self.number = o.number.clone();
                self.reminder_level = o.reminder_level;
                self.last_reminder = o.last_reminder.clone();
                self.contract_id = o.contract_id;
                self.project_id = o.project_id;
            }
            None => {
                self.status = InvoiceStatus::Draft;
                self.paid = 0.0;
                self.journal_id = None;
                self.reminder_level = 0;
                self.last_reminder.clear();
            }
        }
    }
}

impl Hooks for Bill {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.vendor_id, "Vendor")?;
        required(&self.date, "Date")?;
        check_lines(&mut self.lines, db)?;
        if self.total() < 0.0 {
            return Err("A bill cannot total below zero: record what the vendor gives back as a refund".into());
        }
        if self.due_date.is_empty() {
            let terms = self.vendor_id.and_then(|id| db.get::<Vendor>(id)).map(|v| v.payment_terms_days);
            self.due_date = due_after_terms(&self.date, terms, db);
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("BILL", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != InvoiceStatus::Draft
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.status = o.status;
                self.paid = o.paid;
                self.journal_id = o.journal_id;
                self.number = o.number.clone();
            }
            None => {
                self.status = InvoiceStatus::Draft;
                self.paid = 0.0;
                self.journal_id = None;
            }
        }
    }
}

impl Hooks for Payment {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn assign_number(&mut self, id: Id) {
        number("PAY", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        true
    }
}

impl Hooks for Asset {
    fn title(&self) -> String {
        format!("{} {}", self.code, self.name)
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        required(&self.purchase_date, "Purchase date")?;
        if self.cost <= 0.0 {
            return Err("Cost must be greater than zero".into());
        }
        if self.salvage_value > self.cost {
            return Err("Salvage value cannot exceed cost".into());
        }
        if self.useful_life_months == 0 {
            return Err("Useful life (months) is required".into());
        }
        // Depreciation already in the books was worked out from these.
        if let Some(o) = db.get::<Asset>(self.id).filter(|o| o.depreciated()) {
            if o.cost != self.cost
                || o.salvage_value != self.salvage_value
                || o.useful_life_months != self.useful_life_months
                || o.purchase_date != self.purchase_date
            {
                return Err(format!(
                    "{} has been depreciated (last month {}): its cost, salvage value, useful life and purchase date can no longer change. Set it to Disposed and enter it again instead.",
                    o.code, o.last_depreciation_period
                ));
            }
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("FA", id, &mut self.code)
    }
    fn guard(&mut self, old: Option<&Self>) {
        if let Some(o) = old {
            self.accumulated_depreciation = o.accumulated_depreciation;
            self.last_depreciation_period = o.last_depreciation_period.clone();
        }
    }
}

impl Hooks for Department {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.name, "Name")
    }
}

impl Hooks for Employee {
    fn title(&self) -> String {
        self.full_name()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.first_name, "First name")?;
        required(&self.last_name, "Last name")?;
        optional_email(&self.email)?;
        if self.manager_id.is_some() && self.manager_id == Some(self.id) && self.id != 0 {
            return Err("An employee cannot be their own manager".into());
        }
        if self.salary < 0.0 {
            return Err("Salary cannot be negative".into());
        }
        if self.tax_credit < 0.0 || self.opening_gross < 0.0 || self.opening_taxable < 0.0 {
            return Err("The tax credit and the pay before JERP cannot be negative".into());
        }
        self.opening_year = self.opening_year.trim().to_string();
        let year = &self.opening_year;
        if !year.is_empty() && (year.len() != 4 || year.parse::<u32>().is_err()) {
            return Err("The tax year of the pay before JERP must look like 2026".into());
        }
        if year.is_empty() && [self.opening_gross, self.opening_taxable, self.opening_tax].iter().any(|x| *x != 0.0) {
            return Err("Enter the tax year of the pay before JERP".into());
        }
        if !self.exit_date.is_empty() && !self.hire_date.is_empty() && self.exit_date < self.hire_date {
            return Err("The last working day cannot be before the hire date".into());
        }
        if self.annual_leave_days == 0.0 {
            self.annual_leave_days = 25.0;
        }
        if !self.employee_no.is_empty()
            && db.employees.iter().any(|e| e.id != self.id && e.employee_no == self.employee_no)
        {
            return Err(format!("Employee number {} is already used", self.employee_no));
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        if self.employee_no.trim().is_empty() {
            self.employee_no = format!("E{id:04}");
        }
    }
}

impl Hooks for LeaveRequest {
    fn title(&self) -> String {
        format!("{} {} → {}", self.kind, self.start_date, self.end_date)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        required(&self.start_date, "Start date")?;
        if self.kind == LeaveKind::Absent {
            return Err("Choose the type of time off: vacation, sick, unpaid, parental or other".into());
        }
        if self.end_date.is_empty() {
            self.end_date = self.start_date.clone();
        }
        if self.end_date < self.start_date {
            return Err("End date must be on or after the start date".into());
        }
        if self.days <= 0.0 {
            self.days = working_days(&self.start_date, &self.end_date);
        }
        Ok(())
    }
    fn locked(&self) -> bool {
        self.status != Approval::Pending
    }
    fn guard(&mut self, old: Option<&Self>) {
        self.status = old.map(|o| o.status).unwrap_or(Approval::Pending);
    }
}

impl Hooks for ExpenseClaim {
    fn title(&self) -> String {
        format!("{} {}", self.number, self.category)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        required(&self.date, "Date")?;
        if self.amount <= 0.0 {
            return Err("Amount must be greater than zero".into());
        }
        if self.category.trim().is_empty() {
            self.category = "General".into();
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("EXP", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != Approval::Pending
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.status = o.status;
                self.journal_id = o.journal_id;
                self.number = o.number.clone();
            }
            None => {
                self.status = Approval::Pending;
                self.journal_id = None;
            }
        }
        // A first approval was for the claim as it was.
        self.first_approval.clear();
        self.decided_by.clear();
    }
}

impl Hooks for Payslip {
    fn title(&self) -> String {
        format!("{} {}", self.number, self.period)
    }
    fn assign_number(&mut self, id: Id) {
        number("PS", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        true
    }
}

impl Hooks for PayrollRules {
    fn title(&self) -> String {
        format!("{} from {}", self.name, self.valid_from.get(..7).unwrap_or("?"))
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        self.name = self.name.trim().to_string();
        required(&self.name, "Name")?;
        required(&self.valid_from, "Valid from")?;
        if self.year_start_month == 0 {
            self.year_start_month = 1;
        }
        if self.year_start_month > 12 {
            return Err("The tax year begins in a month from 1 to 12".into());
        }
        let month = |s: &str| AccountingPeriod::of_date(s);
        for r in db.payroll_rules.iter().filter(|r| r.id != self.id) {
            if r.name == self.name && month(&r.valid_from) == month(&self.valid_from) {
                return Err(format!("There are already rates of '{}' for this time", self.name));
            }
            if self.is_default && r.is_default && r.name != self.name {
                return Err(format!("'{}' is the default already. Change that first", r.name));
            }
        }
        if !self.lines.iter().any(|l| l.kind != RuleKind::Allowance) {
            return Err("Add at least one rate".into());
        }
        for l in &mut self.lines {
            l.name = l.name.trim().to_string();
            if l.name.is_empty() {
                l.name = crate::schema::humanize(l.kind.as_str());
            }
            let contribution = matches!(l.kind, RuleKind::Social | RuleKind::Employer);
            let problem = if l.above < 0.0 || l.up_to < 0.0 || l.amount < 0.0 || l.minimum < 0.0 {
                "amounts cannot be negative"
            } else if !(0.0..=100.0).contains(&l.rate) {
                "the rate must be from 0 to 100 %"
            } else if l.up_to > 0.0 && l.up_to <= l.above {
                "'Up to' must be more than 'Above', or 0 for no limit"
            } else if l.minimum > 0.0 && (!contribution || l.per != RulePeriod::Month) {
                "only monthly contributions can have a lowest base"
            } else if l.lowers_tax && l.kind != RuleKind::Social {
                "only what employees contribute can lower the tax"
            } else {
                continue;
            };
            return Err(format!("{}: {problem}", l.name));
        }
        Ok(())
    }
}

impl Hooks for PayItem {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        self.name = self.name.trim().to_string();
        required(&self.name, "Name")?;
        required(&self.start_date, "From")?;
        if self.amount < 0.0 || self.percent < 0.0 {
            return Err("Enter a positive amount, and choose whether it is paid or deducted".into());
        }
        if self.amount == 0.0 && self.percent == 0.0 {
            return Err("Enter an amount or a percentage of the salary".into());
        }
        if !self.monthly {
            self.end_date.clear();
        }
        Ok(())
    }
}

impl Hooks for Job {
    fn title(&self) -> String {
        self.title.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.title, "Title")?;
        if self.salary_max > 0.0 && self.salary_max < self.salary_min {
            return Err("Maximum salary must be at least the minimum salary".into());
        }
        if self.openings == 0 {
            self.openings = 1;
        }
        self.contact_name = self.contact_name.trim().to_string();
        self.contact_email = self.contact_email.trim().to_string();
        optional_email(&self.contact_email)?;
        if !(0.0..=80.0).contains(&self.hours_per_week) {
            return Err("Hours per week must be between 0 and 80".into());
        }
        if self.contract != ContractTerm::FixedTerm {
            self.contract_months = 0;
        }
        if self.contract_months > 120 {
            return Err("A fixed-term contract can be at most 120 months".into());
        }
        self.questions.retain(|q| !q.question.trim().is_empty());
        for q in self.questions.iter_mut() {
            q.question = q.question.trim().to_string();
            q.must_be = q.must_be.trim().to_string();
            match q.kind {
                QuestionKind::YesNo if !q.must_be.is_empty() => {
                    if q.must_be.eq_ignore_ascii_case("yes") {
                        q.must_be = "Yes".into();
                    } else if q.must_be.eq_ignore_ascii_case("no") {
                        q.must_be = "No".into();
                    } else {
                        return Err(format!("'{}': the required answer must be Yes or No", q.question));
                    }
                }
                QuestionKind::Number if !q.must_be.is_empty() && q.must_be.replace(',', ".").parse::<f64>().is_err() => {
                    return Err(format!("'{}': the minimum must be a number", q.question));
                }
                QuestionKind::Text => q.must_be.clear(),
                _ => {}
            }
        }
        Ok(())
    }
    fn guard(&mut self, old: Option<&Self>) {
        self.published_on = old.map(|o| o.published_on.clone()).unwrap_or_default();
    }
}

impl Hooks for Candidate {
    fn title(&self) -> String {
        self.full_name()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.first_name, "First name")?;
        required(&self.last_name, "Last name")?;
        required(&self.email, "E-mail")?;
        optional_email(&self.email)?;
        if self.expected_salary < 0.0 {
            return Err("The expected salary cannot be negative".into());
        }
        self.notice_period = self.notice_period.trim().to_string();
        self.rating = self.rating.min(5);
        if self.referred_by.is_some() && self.source == CandidateSource::CareersPage {
            self.source = CandidateSource::Referral;
        }
        Ok(())
    }
    fn locked(&self) -> bool {
        self.anonymized
    }
    fn guard(&mut self, old: Option<&Self>) {
        self.employee_id = old.and_then(|o| o.employee_id);
        // Hiring only through the Hire action, which creates the employee.
        // Once hired, the candidate stays hired.
        if self.employee_id.is_some() {
            self.stage = Stage::Hired;
        } else if self.stage == Stage::Hired {
            self.stage = old.map(|o| o.stage).filter(|s| *s != Stage::Hired).unwrap_or(Stage::Applied);
        }
        if let Some(o) = old {
            self.history = o.history.clone();
            self.answers = o.answers.clone();
            self.consent_on = o.consent_on.clone();
            self.anonymized = o.anonymized;
        } else {
            self.history.clear();
            self.anonymized = false;
        }
    }
}

impl Hooks for Interview {
    fn title(&self) -> String {
        format!("{} interview {} {}", self.kind, self.date, self.time)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        need(&self.candidate_id, "Candidate")?;
        required(&self.date, "Date")?;
        self.score = self.score.min(5);
        self.ratings.retain(|r| !r.criterion.trim().is_empty());
        for r in self.ratings.iter_mut() {
            r.score = r.score.min(5);
        }
        // The overall score follows the scorecard when criteria are rated.
        let rated: Vec<u32> = self.ratings.iter().map(|r| r.score).filter(|s| *s > 0).collect();
        if self.score == 0 && !rated.is_empty() {
            self.score = ((rated.iter().sum::<u32>() as f64 / rated.len() as f64).round() as u32).clamp(1, 5);
        }
        Ok(())
    }
    fn guard(&mut self, old: Option<&Self>) {
        // Set only by Record feedback.
        self.feedback_by = old.map(|o| o.feedback_by.clone()).unwrap_or_default();
        self.feedback_on = old.map(|o| o.feedback_on.clone()).unwrap_or_default();
    }
}

impl Hooks for Offer {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.candidate_id, "Candidate")?;
        let c = self.candidate_id.and_then(|c| db.get::<Candidate>(c)).ok_or("Candidate not found")?;
        if c.anonymized {
            return Err("This candidate has been anonymized".into());
        }
        if self.status == OfferStatus::Draft {
            if c.employee_id.is_some() {
                return Err(format!("{} has already been hired", c.full_name()));
            }
            if c.stage == Stage::Rejected {
                return Err(format!("{} was disqualified. Move them back into the pipeline before making an offer", c.full_name()));
            }
        }
        if self.job_id.is_none() {
            self.job_id = c.job_id;
        }
        if self.salary <= 0.0 {
            return Err("Enter the offered salary".into());
        }
        if self.bonus < 0.0 {
            return Err("The bonus cannot be negative".into());
        }
        if !(0.0..=366.0).contains(&self.vacation_days) {
            return Err("Vacation days must be between 0 and 366 per year".into());
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("OFF", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != OfferStatus::Draft
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.status = o.status;
                self.prepared_by = o.prepared_by.clone();
                self.approved_by = o.approved_by.clone();
                self.sent_on = o.sent_on.clone();
                self.responded_on = o.responded_on.clone();
                self.candidate_id = o.candidate_id;
            }
            None => {
                self.status = OfferStatus::Draft;
                self.prepared_by.clear();
                self.approved_by.clear();
                self.sent_on.clear();
                self.responded_on.clear();
            }
        }
    }
}

impl Hooks for EmailTemplate {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        required(&self.subject, "Subject")?;
        required(&self.body, "Message")?;
        Ok(())
    }
}

impl Hooks for Project {
    fn title(&self) -> String {
        format!("{} {}", self.code, self.name)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        if !self.end_date.is_empty() && !self.start_date.is_empty() && self.end_date < self.start_date {
            return Err("End date must be after the start date".into());
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("PRJ", id, &mut self.code)
    }
}

impl Hooks for Task {
    fn title(&self) -> String {
        self.title.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.title, "Title")?;
        need(&self.project_id, "Project")
    }
}

impl Hooks for TimeEntry {
    fn title(&self) -> String {
        format!("{} h · {}", self.hours, self.date)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        need(&self.project_id, "Project")?;
        required(&self.date, "Date")?;
        if self.hours <= 0.0 || self.hours > 24.0 {
            return Err("Hours must be between 0 and 24".into());
        }
        Ok(())
    }
    fn locked(&self) -> bool {
        self.invoice_id.is_some() || self.status == Approval::Approved
    }
    fn guard(&mut self, old: Option<&Self>) {
        self.invoice_id = old.and_then(|o| o.invoice_id);
        // New or corrected hours wait for approval.
        self.status = Approval::Pending;
        self.approved_by.clear();
    }
}

impl Hooks for User {
    fn title(&self) -> String {
        if self.full_name.is_empty() {
            self.username.clone()
        } else {
            self.full_name.clone()
        }
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        self.username = self.username.trim().to_lowercase();
        required(&self.username, "Username")?;
        optional_email(&self.email)?;
        if db.users.iter().any(|u| u.id != self.id && u.username == self.username) {
            return Err(format!("Username '{}' is taken", self.username));
        }
        Ok(())
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.password_hash = o.password_hash.clone();
                self.salt = o.salt.clone();
            }
            None => {
                self.password_hash.clear();
                self.salt.clear();
            }
        }
    }
}

// ───────────────────────── finance additions ─────────────────────────

impl Hooks for BankTransaction {
    fn title(&self) -> String {
        format!("{} · {} · {:.2}", self.date, self.description, self.amount)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.date, "Date")?;
        if self.amount == 0.0 {
            return Err("Amount cannot be zero".into());
        }
        if self.description.trim().is_empty() {
            self.description = if self.amount > 0.0 { "Incoming transfer".into() } else { "Outgoing transfer".into() };
        }
        Ok(())
    }
    fn locked(&self) -> bool {
        self.status != BankStatus::Unmatched
    }
    fn guard(&mut self, old: Option<&Self>) {
        // Matching and booking happen through commands only.
        self.status = old.map(|o| o.status).unwrap_or(BankStatus::Unmatched);
        self.payment_id = old.and_then(|o| o.payment_id);
        self.journal_id = old.and_then(|o| o.journal_id);
        if old.is_none() {
            self.account_id = None;
        }
    }
}

impl Hooks for Budget {
    fn title(&self) -> String {
        if self.name.trim().is_empty() {
            format!("Budget {}", self.year)
        } else {
            format!("{} {}", self.name, self.year)
        }
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.account_id, "Account")?;
        if self.year.len() != 4 || self.year.parse::<u32>().is_err() {
            return Err("Year must look like 2026".into());
        }
        if self.amount <= 0.0 {
            return Err("Budget amount must be greater than zero".into());
        }
        if self.name.trim().is_empty() {
            if let Some(a) = self.account_id.and_then(|a| db.get::<Account>(a)) {
                self.name = a.name.clone();
            }
        }
        if db.budgets.iter().any(|b| {
            b.id != self.id && b.year == self.year && b.account_id == self.account_id && b.cost_center_id == self.cost_center_id
        }) {
            return Err("There is already a budget for this account, cost center and year".into());
        }
        Ok(())
    }
}

// ───────────────────────── sales additions ─────────────────────────

impl Hooks for PriceList {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        self.lines.retain(|l| l.product_id.is_some());
        if self.lines.iter().any(|l| l.unit_price < 0.0 || !(0.0..=100.0).contains(&l.discount_pct)) {
            return Err("Prices cannot be negative and discounts must be between 0 and 100 %".into());
        }
        if !(0.0..=100.0).contains(&self.discount_pct) {
            return Err("The general discount must be between 0 and 100 %".into());
        }
        if !self.valid_from.is_empty() && !self.valid_to.is_empty() && self.valid_to < self.valid_from {
            return Err("'Valid to' is before 'valid from'".into());
        }
        Ok(())
    }
}

impl Hooks for ReturnOrder {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.customer_id, "Customer")?;
        required(&self.date, "Date")?;
        check_lines(&mut self.lines, db)?;
        if let Some(inv) = self.invoice_id.and_then(|i| db.get::<Invoice>(i)) {
            if inv.customer_id != self.customer_id {
                return Err(format!("Invoice {} belongs to another customer", inv.number));
            }
            if matches!(inv.status, InvoiceStatus::Draft | InvoiceStatus::Cancelled) {
                return Err(format!("Invoice {} is not posted: nothing was sold yet", inv.number));
            }
            // Each line takes back a line of the invoice (split over several
            // when the product is on the invoice more than once), and is
            // credited at that line's price, discount and tax. Quantities are
            // checked against each invoice line by central validation.
            let others = db
                .return_orders
                .iter()
                .filter(|o| o.id != self.id && o.invoice_id == self.invoice_id && o.status != ReturnStatus::Cancelled);
            let taken = crate::validation::returned_per_line(inv, others.flat_map(|o| &o.lines));
            let mut left: Vec<f64> = inv.lines.iter().zip(taken).map(|(s, t)| s.quantity - t).collect();
            self.lines = crate::validation::link_return_lines(inv, &mut left, std::mem::take(&mut self.lines));
            for l in &mut self.lines {
                if let Some(sold) = crate::validation::source_of(inv, l).map(|i| &inv.lines[i]) {
                    l.unit_price = sold.unit_price;
                    l.discount_pct = sold.discount_pct;
                    l.tax_rate = sold.tax_rate;
                    if l.description.trim().is_empty() {
                        l.description = sold.description.clone();
                    }
                }
            }
        } else {
            for l in &mut self.lines {
                l.source_line = None;
            }
        }
        if self.warehouse_id.is_none() {
            self.warehouse_id = db.warehouses.first().map(|w| w.id);
        }
        if self.reason.trim().is_empty() {
            self.reason = "Not specified".into();
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("RMA", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != ReturnStatus::Draft
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.status = o.status;
                self.number = o.number.clone();
                self.journal_id = o.journal_id;
                self.credited_by = o.credited_by.clone();
                (self.credit_applied, self.customer_credit, self.refunded) = (o.credit_applied, o.customer_credit, o.refunded);
            }
            None => {
                self.status = ReturnStatus::Draft;
                self.journal_id = None;
                self.credited_by.clear();
                (self.credit_applied, self.customer_credit, self.refunded) = (0.0, 0.0, 0.0);
            }
        }
    }
}

impl Hooks for Contract {
    fn title(&self) -> String {
        if self.number.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {}", self.number, self.name)
        }
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        need(&self.customer_id, "Account")?;
        required(&self.start_date, "Start date")?;
        if self.amount < 0.0 {
            return Err("Amount cannot be negative".into());
        }
        if self.term_months == 0 {
            self.term_months = 12;
        }
        if self.end_date.trim().is_empty() {
            self.end_date = add_days(&crate::util::add_months(&self.start_date, self.term_months as i32), -1);
        }
        if self.end_date < self.start_date {
            return Err("The end date is before the start date".into());
        }
        // 0 % stays 0 %: tax-exempt and reverse-charge customers pay no VAT.
        if self.tax_rate < 0.0 {
            return Err("Tax rates cannot be negative".into());
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("CTR", id, &mut self.number)
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.billed_until = o.billed_until.clone();
            }
            None => self.billed_until.clear(),
        }
    }
}

impl Hooks for Quota {
    fn title(&self) -> String {
        self.label()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.user_id, "Salesperson")?;
        if self.year.len() != 4 || self.year.parse::<u32>().is_err() {
            return Err("Year must look like 2026".into());
        }
        if self.quarter > 4 {
            return Err("Quarter must be 1–4, or 0 for the whole year".into());
        }
        if self.amount <= 0.0 {
            return Err("Quota amount must be greater than zero".into());
        }
        if db.quotas.iter().any(|q| q.id != self.id && q.user_id == self.user_id && q.year == self.year && q.quarter == self.quarter) {
            return Err("This salesperson already has a quota for that period".into());
        }
        Ok(())
    }
}

impl Hooks for Article {
    fn title(&self) -> String {
        self.title.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.title, "Title")?;
        if self.category.trim().is_empty() {
            self.category = "General".into();
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("KB", id, &mut self.number)
    }
    fn guard(&mut self, old: Option<&Self>) {
        if let Some(o) = old {
            self.number = o.number.clone();
        }
    }
}

// ───────────────────────── purchasing additions ─────────────────────────

impl Hooks for Requisition {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.date, "Date")?;
        check_lines(&mut self.lines, db)?;
        if self.lines.is_empty() {
            return Err("Add at least one line".into());
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("REQ", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        !matches!(self.status, ReqStatus::Draft | ReqStatus::Rejected)
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.decided_by = o.decided_by.clone();
                self.purchase_order_id = o.purchase_order_id;
                self.requested_by = o.requested_by;
                // editing a rejected request makes it a draft again
                self.status = if o.status == ReqStatus::Rejected { ReqStatus::Draft } else { o.status };
            }
            None => {
                self.status = ReqStatus::Draft;
                self.decided_by.clear();
                self.purchase_order_id = None;
            }
        }
        self.first_approval.clear();
    }
}

// ───────────────────────── quality & maintenance ─────────────────────────

impl Hooks for Inspection {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.date, "Date")?;
        if self.product_id.is_none() {
            // take the first product of the work order or purchase order
            self.product_id = self
                .work_order_id
                .and_then(|w| db.get::<WorkOrder>(w))
                .and_then(|w| w.bom_id)
                .and_then(|b| db.get::<Bom>(b))
                .and_then(|b| b.product_id)
                .or_else(|| {
                    self.purchase_order_id
                        .and_then(|p| db.get::<PurchaseOrder>(p))
                        .and_then(|p| p.lines.iter().find_map(|l| l.product_id))
                });
        }
        need(&self.product_id, "Product")?;
        if self.sample_size < 0.0 || self.defects < 0.0 {
            return Err("Sample size and defects cannot be negative".into());
        }
        if self.defects > self.sample_size && self.sample_size > 0.0 {
            return Err("There cannot be more defects than items checked".into());
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("QI", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != InspectionStatus::Planned
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.status = o.status;
            }
            None => self.status = InspectionStatus::Planned,
        }
    }
}

impl Hooks for Equipment {
    fn title(&self) -> String {
        if self.code.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {}", self.code, self.name)
        }
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        if self.interval_days > 0 && self.next_service.trim().is_empty() && !self.last_service.is_empty() {
            self.next_service = add_days(&self.last_service, self.interval_days as i64);
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("EQ", id, &mut self.code)
    }
}

impl Hooks for MaintenanceOrder {
    fn title(&self) -> String {
        if self.description.trim().is_empty() {
            self.number.clone()
        } else {
            format!("{} · {}", self.number, self.description.lines().next().unwrap_or(""))
        }
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        need(&self.equipment_id, "Equipment")?;
        required(&self.planned_date, "Planned date")?;
        if self.cost < 0.0 {
            return Err("Cost cannot be negative".into());
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("MO", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        matches!(self.status, WoStatus::Done | WoStatus::Cancelled)
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.status = o.status;
                self.completed_on = o.completed_on.clone();
            }
            None => {
                self.status = WoStatus::Planned;
                self.completed_on.clear();
            }
        }
    }
}

// ───────────────────────── HR & collaboration ─────────────────────────

impl Hooks for Review {
    fn title(&self) -> String {
        format!("Review {}", self.period)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        required(&self.period, "Period")?;
        if self.employee_id.is_some() && self.employee_id == self.reviewer_id {
            return Err("Employees cannot review themselves".into());
        }
        self.rating = self.rating.min(5);
        if self.status == ReviewStatus::Completed && self.rating == 0 {
            return Err("Give a rating (1–5) before completing the review".into());
        }
        Ok(())
    }
}

impl Hooks for Comment {
    fn title(&self) -> String {
        self.body.chars().take(60).collect()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        self.body = self.body.trim().to_string();
        required(&self.body, "Comment")?;
        if self.record_id == 0 {
            return Err("A comment must belong to a record".into());
        }
        let on = self.record_id;
        if !with_type!(self.record_kind, T => db.get::<T>(on).is_some()) {
            return Err("The record you comment on no longer exists".into());
        }
        Ok(())
    }
    fn guard(&mut self, old: Option<&Self>) {
        // author and time are stamped by the engine
        if let Some(o) = old {
            self.author = o.author.clone();
            self.at = o.at.clone();
            self.record_kind = o.record_kind;
            self.record_id = o.record_id;
        }
    }
}

impl Hooks for Attachment {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        crate::files::check_described(&self.name, &self.mime, self.size, &self.sha256)?;
        if !crate::files::attachable(self.record_kind) || self.record_id == 0 {
            return Err("A document must belong to a record".into());
        }
        let on = self.record_id;
        if !with_type!(self.record_kind, T => db.get::<T>(on).is_some()) {
            return Err("The record for this document no longer exists".into());
        }
        Ok(())
    }
}
