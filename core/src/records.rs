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
use crate::util::{AccountingPeriod, add_days, is_email};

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
    /// The values of the fields of your own (see [`crate::custom_fields`]);
    /// `None` for kinds of record without them.
    fn custom(&self) -> Option<&crate::custom_fields::CustomValues> {
        None
    }
    fn custom_mut(&mut self) -> Option<&mut crate::custom_fields::CustomValues> {
        None
    }
}

/// `record!(Type, collection, Kind)`; with `, custom` the type has fields of
/// your own (a `custom` map of values).
macro_rules! record {
    ($t:ty, $field:ident, $kind:ident) => {
        record!($t, $field, $kind, {});
    };
    ($t:ty, $field:ident, $kind:ident, custom) => {
        record!($t, $field, $kind, {
            fn custom(&self) -> Option<&crate::custom_fields::CustomValues> {
                Some(&self.custom)
            }
            fn custom_mut(&mut self) -> Option<&mut crate::custom_fields::CustomValues> {
                Some(&mut self.custom)
            }
        });
    };
    ($t:ty, $field:ident, $kind:ident, { $($extra:tt)* }) => {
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
            $($extra)*
        }
    };
}

record!(Customer, customers, Customer, custom);
record!(Contact, contacts, Contact, custom);
record!(Lead, leads, Lead, custom);
record!(Opportunity, opportunities, Opportunity, custom);
record!(Activity, activities, Activity, custom);
record!(Case, cases, Case, custom);
record!(Campaign, campaigns, Campaign, custom);
record!(SalesOrder, sales_orders, SalesOrder, custom);
record!(Vendor, vendors, Vendor, custom);
record!(PurchaseOrder, purchase_orders, PurchaseOrder, custom);
record!(Product, products, Product, custom);
record!(Warehouse, warehouses, Warehouse);
record!(StockMove, stock_moves, StockMove);
record!(Transfer, transfers, Transfer, custom);
record!(Delivery, deliveries, Delivery);
record!(Receipt, receipts, Receipt);
record!(StockCount, stock_counts, StockCount, custom);
record!(VendorPrice, vendor_prices, VendorPrice, custom);
record!(Bom, boms, Bom, custom);
record!(WorkOrder, work_orders, WorkOrder, custom);
record!(Account, accounts, Account);
record!(CostCenter, cost_centers, CostCenter);
record!(JournalEntry, journal_entries, JournalEntry);
record!(Invoice, invoices, Invoice, custom);
record!(Bill, bills, Bill, custom);
record!(Payment, payments, Payment);
record!(Asset, assets, Asset, custom);
record!(Department, departments, Department, custom);
record!(Employee, employees, Employee, custom);
record!(LeaveRequest, leave_requests, LeaveRequest, custom);
record!(ExpenseClaim, expense_claims, ExpenseClaim, custom);
record!(Payslip, payslips, Payslip);
record!(PayrollRules, payroll_rules, PayrollRules);
record!(PayItem, pay_items, PayItem);
record!(Job, jobs, Job, custom);
record!(Candidate, candidates, Candidate, custom);
record!(Interview, interviews, Interview, custom);
record!(Offer, offers, Offer, custom);
record!(EmailTemplate, email_templates, EmailTemplate);
record!(Project, projects, Project, custom);
record!(Task, tasks, Task, custom);
record!(TimeEntry, time_entries, TimeEntry, custom);
record!(User, users, User);
record!(Contract, contracts, Contract, custom);
record!(PriceList, price_lists, PriceList, custom);
record!(ReturnOrder, return_orders, ReturnOrder, custom);
record!(Quota, quotas, Quota);
record!(Article, articles, Article, custom);
record!(Requisition, requisitions, Requisition, custom);
record!(crate::rfq::Rfq, rfqs, Rfq, custom);
record!(crate::rfq::VendorQuote, vendor_quotes, VendorQuote, custom);
record!(Inspection, inspections, Inspection, custom);
record!(Equipment, equipment, Equipment, custom);
record!(MaintenanceOrder, maintenance_orders, MaintenanceOrder, custom);
record!(crate::production::WorkCenter, work_centers, WorkCenter, custom);
record!(crate::production::Routing, routings, Routing, custom);
record!(BankTransaction, bank_transactions, BankTransaction);
record!(Budget, budgets, Budget);
record!(Review, reviews, Review, custom);
record!(Employment, employments, Employment);
record!(Holiday, holidays, Holiday);
record!(Attendance, attendance, Attendance);
record!(Training, trainings, Training, custom);
record!(Termination, terminations, Termination, custom);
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
            EntityKind::Transfer => { type $t = Transfer; $e }
            EntityKind::Delivery => { type $t = Delivery; $e }
            EntityKind::Receipt => { type $t = Receipt; $e }
            EntityKind::StockCount => { type $t = StockCount; $e }
            EntityKind::VendorPrice => { type $t = VendorPrice; $e }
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
            EntityKind::Rfq => { type $t = crate::rfq::Rfq; $e }
            EntityKind::VendorQuote => { type $t = crate::rfq::VendorQuote; $e }
            EntityKind::Inspection => { type $t = Inspection; $e }
            EntityKind::Equipment => { type $t = Equipment; $e }
            EntityKind::MaintenanceOrder => { type $t = MaintenanceOrder; $e }
            EntityKind::WorkCenter => { type $t = crate::production::WorkCenter; $e }
            EntityKind::Routing => { type $t = crate::production::Routing; $e }
            EntityKind::BankTransaction => { type $t = BankTransaction; $e }
            EntityKind::Budget => { type $t = Budget; $e }
            EntityKind::Review => { type $t = Review; $e }
            EntityKind::Employment => { type $t = Employment; $e }
            EntityKind::Holiday => { type $t = Holiday; $e }
            EntityKind::Attendance => { type $t = Attendance; $e }
            EntityKind::Training => { type $t = Training; $e }
            EntityKind::Termination => { type $t = Termination; $e }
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

/// What a document is called: its number, or for a draft (numbered when it
/// is posted) "Draft" and its record number.
fn draft_or_number(number: &str, id: Id) -> String {
    if number.trim().is_empty() {
        format!("Draft #{id}")
    } else {
        number.to_string()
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
        check_partner(&self.name, &self.email, &mut self.payment_terms_days, db)?;
        crate::tax::check_partner_tax(self.tax_position, &mut self.tax_id, db)?;
        self.buyer_reference = self.buyer_reference.trim().to_string();
        if self.public_sector && self.buyer_reference.is_empty() {
            return Err("A public authority needs its buyer reference (routing ID) for e-invoices".into());
        }
        self.number = self.number.trim().to_string();
        if !self.number.is_empty() && db.customers.iter().any(|c| c.id != self.id && c.number == self.number) {
            return Err(format!("Customer number {} is already in use", self.number));
        }
        self.language = self.language.trim().to_lowercase();
        if !self.language.is_empty() && crate::lang::language_name(&self.language).is_none() {
            return Err(format!("Documents cannot be printed in '{}' yet", self.language));
        }
        check_payment_term(&mut self.payment_term, db)?;
        db.check_doc_currency(&mut self.currency, &mut 0.0)?;
        check_mandate(self)?;
        check_addresses(&mut self.addresses)
    }
}

/// A payment term must be one of Company settings → Finance (any case).
fn check_payment_term(code: &mut String, db: &Database) -> Result<(), String> {
    let c = code.trim();
    if c.is_empty() {
        code.clear();
        return Ok(());
    }
    let t = db.payment_term(c).ok_or_else(|| format!("Payment term '{c}' does not exist. Choose one from Company settings → Finance"))?;
    *code = t.code.trim().to_string();
    Ok(())
}

/// A SEPA direct debit mandate in use needs its reference, the date it was
/// signed and the account to collect from.
fn check_mandate(c: &mut Customer) -> Result<(), String> {
    c.mandate_reference = c.mandate_reference.trim().to_string();
    c.mandate_bic = c.mandate_bic.trim().to_uppercase();
    if !c.mandate_iban.trim().is_empty() {
        c.mandate_iban = crate::payroll::iban(&c.mandate_iban).ok_or("The IBAN of the direct debit mandate is not valid")?;
    }
    crate::payroll::checked_bic(&c.mandate_bic, "the direct debit mandate")?;
    if !c.mandate_active {
        return Ok(());
    }
    if c.mandate_reference.is_empty() || c.mandate_reference.len() > 35 {
        return Err("A direct debit mandate needs its reference (up to 35 characters)".into());
    }
    c.mandate_signed_on = crate::util::canonical_date(&c.mandate_signed_on).ok_or("Enter the date the direct debit mandate was signed")?;
    if c.mandate_iban.is_empty() {
        return Err("A direct debit mandate needs the IBAN to collect from".into());
    }
    Ok(())
}

/// Addresses need a street or a city; one default per kind at most (the
/// first marked one wins).
fn check_addresses(addresses: &mut Vec<Address>) -> Result<(), String> {
    addresses.retain(|a| !(a.name.trim().is_empty() && a.street.trim().is_empty() && a.city.trim().is_empty() && a.postcode.trim().is_empty()));
    for a in addresses.iter() {
        if a.street.trim().is_empty() && a.city.trim().is_empty() {
            return Err("Each address needs a street or a city".into());
        }
    }
    for kind in AddressKind::ALL.iter().filter_map(|k| AddressKind::parse(k)) {
        let mut seen = false;
        for a in addresses.iter_mut().filter(|a| a.kind == kind && a.is_default) {
            a.is_default = !seen;
            seen = true;
        }
    }
    Ok(())
}

impl Hooks for Vendor {
    fn title(&self) -> String {
        self.name.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        check_partner(&self.name, &self.email, &mut self.payment_terms_days, db)?;
        crate::tax::check_partner_tax(self.tax_position, &mut self.tax_id, db)?;
        self.number = self.number.trim().to_string();
        if !self.number.is_empty() && db.vendors.iter().any(|v| v.id != self.id && v.number == self.number) {
            return Err(format!("Vendor number {} is already in use", self.number));
        }
        check_payment_term(&mut self.payment_term, db)?;
        // Paid by bank transfer (payment runs).
        if !self.iban.trim().is_empty() {
            self.iban = crate::payroll::iban(&self.iban).ok_or("The vendor's IBAN is not valid")?;
        }
        self.bic = self.bic.trim().to_uppercase();
        crate::payroll::checked_bic(&self.bic, "the vendor")?;
        db.check_doc_currency(&mut self.currency, &mut 0.0)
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
            s if self.probability <= 0.0 => db.stage_probability(s),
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
        // "2026-12-03 09:30" and "2026-12-03T09:30" both work; a bare date
        // reminds in the morning.
        self.remind_at = self.remind_at.trim().replacen(' ', "T", 1);
        if self.remind_at.len() == 10 {
            self.remind_at.push_str("T08:00");
        }
        self.attendee_ids.sort_unstable();
        self.attendee_ids.dedup();
        self.attendee_user_ids.sort_unstable();
        self.attendee_user_ids.dedup();
        // Attendees removed since are left out.
        self.attendee_ids.retain(|id| db.get::<Contact>(*id).is_some());
        self.attendee_user_ids.retain(|id| db.users.iter().any(|u| u.id == *id));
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
        // The customer's currency, unless the order has one.
        if self.currency.trim().is_empty() {
            self.currency = db.customer_currency(self.customer_id);
        }
        db.check_doc_currency(&mut self.currency, &mut self.exchange_rate)?;
        db.apply_units(&mut self.lines)?;
        db.apply_prices_in(self.customer_id, &self.date, &self.currency, &mut self.lines);
        db.apply_tax_codes(&mut self.lines, db.customer_position(self.customer_id), false)?;
        if self.warehouse_id.is_none() {
            self.warehouse_id = db.warehouses.first().map(|w| w.id);
        }
        db.complete_parties(self.customer_id, self.contact_id, &mut self.owner_id, &mut self.billing_address, &mut self.ship_address)?;
        self.customer_reference = self.customer_reference.trim().to_string();
        let days = db.settings.sales.quote_validity_days;
        if self.status == OrderStatus::Quotation && self.valid_until.is_empty() && days > 0 {
            self.valid_until = add_days(&self.date, days as i64);
        }
        if !self.valid_until.is_empty() && self.valid_until < self.date {
            // A quotation dated later keeps its validity period.
            if self.status != OrderStatus::Quotation || days == 0 {
                return Err("A quotation cannot be valid only until before its date".into());
            }
            self.valid_until = add_days(&self.date, days as i64);
        }
        self.version = self.version.max(1);
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        number("SO", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        // A quotation the customer accepted in the portal stays as accepted:
        // confirm it, or revise it into a new version.
        self.status != OrderStatus::Quotation || !self.accepted_at.is_empty()
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.status = o.status;
                self.invoice_id = o.invoice_id;
                self.number = o.number.clone();
                self.opportunity_id = o.opportunity_id;
                self.back_order_closed = o.back_order_closed;
                self.version = o.version;
                self.supersedes_id = o.supersedes_id;
                self.superseded_by_id = o.superseded_by_id;
                // Only the portal commands set these (see `portal`).
                crate::portal::keep_answer(self, o);
                // Another customer: its own addresses, not the old one's.
                if self.customer_id != o.customer_id {
                    if self.billing_address == o.billing_address {
                        self.billing_address.clear();
                    }
                    if self.ship_address == o.ship_address {
                        self.ship_address.clear();
                    }
                }
            }
            None => {
                self.status = OrderStatus::Quotation;
                self.invoice_id = None;
                self.back_order_closed = false;
                self.supersedes_id = None;
                self.superseded_by_id = None;
                crate::portal::keep_answer(self, &SalesOrder::default());
                self.version = 1;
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
        if self.currency.trim().is_empty() {
            self.currency = db.vendor_currency(self.vendor_id);
        }
        db.check_doc_currency(&mut self.currency, &mut self.exchange_rate)?;
        db.apply_units(&mut self.lines)?;
        // Vendor prices are in the company's currency: converted for an
        // order in another.
        let unpriced: Vec<bool> = self.lines.iter().map(|l| l.unit_price == 0.0).collect();
        db.apply_vendor_prices(self.vendor_id, &self.date, &mut self.lines);
        if db.is_foreign(&self.currency) {
            for (l, was) in self.lines.iter_mut().zip(unpriced) {
                if was && l.unit_price != 0.0 {
                    l.unit_price = db.from_company(&self.currency, l.unit_price, &self.date);
                }
            }
        }
        db.apply_tax_codes(&mut self.lines, db.vendor_position(self.vendor_id), true)?;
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
                self.back_order_closed = o.back_order_closed;
                // Only the supplier portal's commands change the vendor's answer.
                self.supplier = o.supplier.clone();
            }
            None => {
                self.status = PoStatus::Draft;
                self.bill_id = None;
                self.back_order_closed = false;
                self.supplier = Default::default();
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
        db.check_product_units(self)?;
        db.check_barcodes(self)?;
        if self.sale_price < 0.0 || self.cost_price < 0.0 {
            return Err("Prices cannot be negative".into());
        }
        for (what, code) in [("sales", &mut self.sales_tax_code), ("purchases", &mut self.purchase_tax_code)] {
            if code.trim().is_empty() {
                code.clear();
                continue;
            }
            let found = db.tax_code(code).ok_or_else(|| format!("Tax code '{}' for {what} does not exist (Company settings → Taxes)", code.trim()))?;
            *code = found.code.clone();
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
        // The first revision as before revisions came.
        if self.revision > 1 {
            format!("{} · rev. {}", self.name, self.revision)
        } else {
            self.name.clone()
        }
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
        // Revisions: see `production`.
        crate::production::check_bom_revision(self, db)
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
        crate::production::check_wo_routing(self, db)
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
        self.keep_production(old);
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
        // Only closing a fiscal year writes its entries (period reports leave them out).
        if self.source == crate::ledger::YEAR_END_SOURCE && old.is_none_or(|o| o.source != self.source) {
            self.source = "Manual".into();
        }
    }
}

impl Hooks for Invoice {
    fn title(&self) -> String {
        draft_or_number(&self.number, self.id)
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.customer_id, "Customer")?;
        required(&self.date, "Date")?;
        check_lines(&mut self.lines, db)?;
        if self.total() < 0.0 {
            return Err("An invoice cannot total below zero: to give money back, issue a credit note".into());
        }
        // In the currency of its order, else the customer's (unless it has one).
        let partner = db.customer_currency(self.customer_id);
        if let Some(so) = self.sales_order_id.and_then(|o| db.get::<SalesOrder>(o)) {
            self.currency = db.inherited_currency(&so.currency, &partner);
        } else if self.currency.trim().is_empty() {
            self.currency = partner;
        }
        db.check_doc_currency(&mut self.currency, &mut self.exchange_rate)?;
        // An order is invoiced at the prices it was confirmed with.
        if self.sales_order_id.is_none() {
            db.apply_prices_in(self.customer_id, &self.date, &self.currency, &mut self.lines);
        }
        db.check_invoice_fields(self)?;
        db.complete_parties(self.customer_id, self.contact_id, &mut self.owner_id, &mut self.billing_address, &mut self.ship_address)?;
        self.customer_reference = self.customer_reference.trim().to_string();
        // The payment term: due date and early-payment discounts.
        let partner = self.customer_id.and_then(|id| db.get::<Customer>(id)).map(|c| c.payment_term.clone()).unwrap_or_default();
        db.apply_term(
            &mut self.payment_term,
            &partner,
            &self.date,
            &self.date,
            &mut self.due_date,
            (&mut self.early_pct, &mut self.early_until),
            (&mut self.early2_pct, &mut self.early2_until),
        )?;
        if self.due_date.is_empty() {
            let terms = self.customer_id.and_then(|id| db.get::<Customer>(id)).map(|c| c.payment_terms_days);
            self.due_date = due_after_terms(&self.date, terms, db);
        }
        Ok(())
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
                self.credit_note = o.credit_note.clone();
                self.credit_note_date = o.credit_note_date.clone();
                self.collected_on = o.collected_on.clone();
                self.deferrals = o.deferrals.clone();
                self.deferral_journal_id = o.deferral_journal_id;
                (self.company_total, self.paid_company) = (o.company_total, o.paid_company);
                // Another customer: its own addresses, not the old one's.
                if self.customer_id != o.customer_id {
                    if self.billing_address == o.billing_address {
                        self.billing_address.clear();
                    }
                    if self.ship_address == o.ship_address {
                        self.ship_address.clear();
                    }
                }
            }
            None => {
                self.status = InvoiceStatus::Draft;
                self.paid = 0.0;
                self.journal_id = None;
                self.reminder_level = 0;
                self.last_reminder.clear();
                // Numbers are given when posting.
                self.number.clear();
                self.credit_note.clear();
                self.credit_note_date.clear();
                self.collected_on.clear();
                self.deferrals.clear();
                self.deferral_journal_id = None;
                (self.company_total, self.paid_company) = (0.0, 0.0);
            }
        }
    }
}

impl Hooks for Bill {
    fn title(&self) -> String {
        draft_or_number(&self.number, self.id)
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.vendor_id, "Vendor")?;
        required(&self.date, "Date")?;
        check_lines(&mut self.lines, db)?;
        // In the currency of its order, else the vendor's (unless it has one).
        let partner = db.vendor_currency(self.vendor_id);
        if let Some(po) = self.purchase_order_id.and_then(|o| db.get::<PurchaseOrder>(o)) {
            self.currency = db.inherited_currency(&po.currency, &partner);
        } else if self.currency.trim().is_empty() {
            self.currency = partner;
        }
        db.check_doc_currency(&mut self.currency, &mut self.exchange_rate)?;
        db.check_bill_fields(self)?;
        if self.total() < 0.0 {
            return Err(if self.credit_note {
                "A vendor credit note cannot total below zero: enter what the vendor credits as positive amounts".into()
            } else {
                "A bill cannot total below zero: enter what the vendor gives back as a vendor credit note (tick Vendor credit note)".into()
            });
        }
        if self.credit_note {
            if self.purchase_order_id.is_some() {
                return Err("A vendor credit note is entered on its own, not from a purchase order".into());
            }
            if let Some(b) = self.credits_bill_id {
                let bill = db.get::<Bill>(b).ok_or("The bill this credit note is for no longer exists")?;
                if bill.credit_note {
                    return Err(format!("{} is a credit note itself: choose the vendor's bill", bill.title()));
                }
                if bill.vendor_id != self.vendor_id {
                    return Err(format!("Bill {} is from another vendor", bill.title()));
                }
            }
        } else {
            self.credits_bill_id = None;
        }
        // The vendor's payment term counts from the date of their invoice.
        if !self.credit_note {
            let partner = self.vendor_id.and_then(|id| db.get::<Vendor>(id)).map(|v| v.payment_term.clone()).unwrap_or_default();
            db.apply_term(
                &mut self.payment_term,
                &partner,
                &self.vendor_invoice_date,
                &self.date,
                &mut self.due_date,
                (&mut self.early_pct, &mut self.early_until),
                (&mut self.early2_pct, &mut self.early2_until),
            )?;
        }
        if self.due_date.is_empty() {
            let terms = self.vendor_id.and_then(|id| db.get::<Vendor>(id)).map(|v| v.payment_terms_days);
            self.due_date = due_after_terms(&self.date, terms, db);
        }
        Ok(())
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
                (self.credited, self.refunded) = (o.credited, o.refunded);
                (self.match_journal_id, self.landed_journal_id) = (o.match_journal_id, o.landed_journal_id);
                self.purchase_order_id = o.purchase_order_id.or(self.purchase_order_id.filter(|_| o.status == InvoiceStatus::Draft));
                // An approval of price differences holds for the lines approved.
                self.variance_approved_by = if self.lines == o.lines { o.variance_approved_by.clone() } else { String::new() };
                self.payment_run = o.payment_run.clone();
                (self.company_total, self.paid_company) = (o.company_total, o.paid_company);
                // Who sent it in the supplier portal (only the portal sets it).
                self.portal_by = o.portal_by.clone();
            }
            None => {
                self.status = InvoiceStatus::Draft;
                self.paid = 0.0;
                self.journal_id = None;
                self.number.clear();
                (self.credited, self.refunded) = (0.0, 0.0);
                (self.match_journal_id, self.landed_journal_id) = (None, None);
                self.variance_approved_by.clear();
                self.payment_run.clear();
                (self.company_total, self.paid_company) = (0.0, 0.0);
                self.portal_by.clear();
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
        // The asset class gives the useful life when none is entered.
        self.asset_class = self.asset_class.trim().to_string();
        if !self.asset_class.is_empty() {
            let class = db
                .settings
                .finance
                .asset_classes
                .iter()
                .find(|c| c.code.trim().eq_ignore_ascii_case(&self.asset_class))
                .ok_or_else(|| format!("Asset class {} does not exist. Choose one from Company settings → Finance", self.asset_class))?;
            self.asset_class = class.code.trim().to_string();
            if self.useful_life_months == 0 {
                self.useful_life_months = class.useful_life_months;
            }
            if self.category.trim().is_empty() {
                self.category = class.name.clone();
            }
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
                || o.asset_class != self.asset_class
            {
                return Err(format!(
                    "{} has been depreciated (last month {}): its cost, salvage value, useful life, purchase date and asset class can no longer change. Set it to Disposed and enter it again instead.",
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
        match old {
            Some(o) => {
                self.accumulated_depreciation = o.accumulated_depreciation;
                self.last_depreciation_period = o.last_depreciation_period.clone();
                // Bought with a bill, sold or scrapped: through commands only.
                (self.bill_id, self.bill_line) = (o.bill_id, o.bill_line);
                self.disposed_on = o.disposed_on.clone();
                self.disposal_journal_id = o.disposal_journal_id;
                // The sale price may be entered before the asset is sold.
                if o.disposal_journal_id.is_some() || !self.proceeds.is_finite() || self.proceeds < 0.0 {
                    self.proceeds = o.proceeds;
                }
                if o.disposal_journal_id.is_some() {
                    self.status = o.status;
                }
            }
            None => {
                (self.bill_id, self.bill_line) = (None, None);
                self.disposed_on.clear();
                self.proceeds = 0.0;
                self.disposal_journal_id = None;
            }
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
        check_terms(self.weekly_hours, &self.work_days, self.annual_leave_days)?;
        self.region = self.region.trim().to_string();
        if !crate::holidays::HOLIDAY_REGIONS.contains(&self.region.as_str()) {
            return Err(format!("Unknown holiday region '{}'", self.region));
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
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        required(&self.start_date, "Start date")?;
        if self.kind == LeaveKind::Absent {
            return Err("Choose the type of time off: vacation, sick, unpaid, parental, time in lieu or other".into());
        }
        if self.end_date.is_empty() {
            self.end_date = self.start_date.clone();
        }
        if self.end_date < self.start_date {
            return Err("End date must be on or after the start date".into());
        }
        if crate::util::days_between(&self.start_date, &self.end_date) > 3660 {
            return Err("Time off can last at most ten years; enter longer absences in parts".into());
        }
        // Counted from the dates (working days of the employee, without
        // public holidays), unless HR entered them by hand.
        if !self.manual_days || self.days <= 0.0 {
            self.manual_days = false;
            self.days = db.leave_days_for(self);
            if self.days <= 0.0 {
                return Err("These days are all days off (weekends, public holidays or days the employee does not work)".into());
            }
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
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        required(&self.date, "Date")?;
        let s = &db.settings.hr;
        match self.kind {
            ExpenseKind::Receipt => {}
            ExpenseKind::Mileage => {
                let distance_ok = self.distance_km > 0.0 && self.distance_km <= 100_000.0;
                if !distance_ok {
                    return Err("Enter the kilometres driven".into());
                }
                if self.km_rate <= 0.0 {
                    self.km_rate = s.mileage_rate;
                }
                let rate_ok = self.km_rate > 0.0 && self.km_rate <= 100.0;
                if !rate_ok {
                    return Err("Enter the rate per kilometre (Company settings → People)".into());
                }
                self.amount = crate::money::round2(self.distance_km * self.km_rate);
                self.vat_amount = 0.0;
            }
            ExpenseKind::PerDiem => {
                let Some((full, partial)) = s.per_diem(&self.per_diem_country) else {
                    let known: Vec<String> = s.per_diem_table().into_iter().map(|(c, ..)| c).collect();
                    return Err(if known.is_empty() {
                        "Enter the per diem rates under Company settings → People first".to_string()
                    } else {
                        format!("Choose a country of the per diem rates: {}", known.join(", "))
                    });
                };
                if self.full_days == 0 && self.partial_days == 0 {
                    return Err("Enter the full days and the days of arrival or departure".into());
                }
                if self.full_days > 366 || self.partial_days > 366 {
                    return Err("A trip can last at most a year".into());
                }
                if self.per_diem_country.trim().is_empty() {
                    self.per_diem_country = s.per_diem_table().first().map(|(c, ..)| c.clone()).unwrap_or_default();
                }
                self.amount = crate::money::round2(f64::from(self.full_days) * full + f64::from(self.partial_days) * partial);
                self.vat_amount = 0.0;
            }
        }
        if self.amount <= 0.0 {
            return Err("Amount must be greater than zero".into());
        }
        if self.vat_amount < 0.0 || self.vat_amount > self.amount {
            return Err("The VAT must be between 0 and the amount".into());
        }
        if self.category.trim().is_empty() || (self.kind != ExpenseKind::Receipt && self.category == "General") {
            self.category = if self.kind == ExpenseKind::Receipt { "General".into() } else { "Travel".into() };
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
                self.paid_on = o.paid_on.clone();
                self.vat_reclaimed = o.vat_reclaimed;
            }
            None => {
                self.status = Approval::Pending;
                self.journal_id = None;
                self.paid_on.clear();
                self.vat_reclaimed = 0.0;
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
        crate::portal::check_account(self)?;
        crate::supplier_portal::check_account(self)
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.password_hash = o.password_hash.clone();
                self.salt = o.salt.clone();
                // Only the person changes their own preferences (see `prefs`).
                self.prefs = o.prefs.clone();
            }
            None => {
                self.password_hash.clear();
                self.salt.clear();
                self.prefs = Default::default();
            }
        }
        // Customer portal accounts are made by inviting a contact, and stay
        // what they are (see `portal`).
        crate::portal::guard_account(self, old);
        crate::supplier_portal::guard_account(self, old);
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
        self.payment_ids = old.map(|o| o.payment_ids.clone()).unwrap_or_default();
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
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        db.check_doc_currency(&mut self.currency, &mut 0.0)?;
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
        // A return credits in its invoice's currency, at the invoice's rate.
        match self.invoice_id.and_then(|i| db.get::<Invoice>(i)) {
            Some(inv) => {
                self.currency = inv.currency.clone();
                self.exchange_rate = inv.exchange_rate;
            }
            None if self.currency.trim().is_empty() => self.currency = db.customer_currency(self.customer_id),
            None => {}
        }
        db.check_doc_currency(&mut self.currency, &mut self.exchange_rate)?;
        if let Some(inv) = self.invoice_id.and_then(|i| db.get::<Invoice>(i)) {
            if inv.customer_id != self.customer_id {
                return Err(format!("Invoice {} belongs to another customer", inv.number));
            }
            if matches!(inv.status, InvoiceStatus::Draft | InvoiceStatus::Cancelled) {
                return Err(format!("Invoice {} is not posted: nothing was sold yet", inv.title()));
            }
        }
        if self.credit_only {
            // Amounts to credit, at the prices entered: nothing is taken
            // back from the invoice's lines, and no goods come back.
            for l in &mut self.lines {
                l.source_line = None;
            }
            self.restock = false;
            // Within what is still creditable on the invoice (its total less
            // earlier credit notes), unless the company allows more.
            if let Some(inv) = self.invoice_id.and_then(|i| db.get::<Invoice>(i)) {
                let total = totals(&self.lines).2;
                let before = crate::money::sum(
                    db.return_orders
                        .iter()
                        .filter(|o| o.id != self.id && o.invoice_id == Some(inv.id) && o.status == ReturnStatus::Credited)
                        .map(|o| db.credited_amounts(o).2),
                );
                let left = crate::money::add(inv.total(), -before).max(0.0);
                let rounding = 0.01 * self.lines.len() as f64 + 0.001;
                if !db.settings.sales.credit_notes_above_invoice && total > left + rounding {
                    return Err(format!(
                        "This credit note of {total:.2} is more than is still creditable on invoice {}: {left:.2} (the invoice total {:.2} less {before:.2} already credited). Company settings can allow credit notes above the invoice, the excess becoming customer credit.",
                        inv.number,
                        inv.total()
                    ));
                }
            }
        } else if let Some(inv) = self.invoice_id.and_then(|i| db.get::<Invoice>(i)) {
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
                self.credit_number = o.credit_number.clone();
            }
            None => {
                self.status = ReturnStatus::Draft;
                self.journal_id = None;
                self.credited_by.clear();
                self.credit_number.clear();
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
    fn check(&mut self, db: &Database) -> Result<(), String> {
        required(&self.name, "Name")?;
        need(&self.customer_id, "Account")?;
        required(&self.start_date, "Start date")?;
        if self.currency.trim().is_empty() {
            self.currency = db.customer_currency(self.customer_id);
        }
        db.check_doc_currency(&mut self.currency, &mut 0.0)?;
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

/// Hours, working days and leave of a contract.
fn check_terms(weekly_hours: f64, work_days: &str, leave_days: f64) -> Result<(), String> {
    if !(0.0..=168.0).contains(&weekly_hours) {
        return Err("Hours per week must be between 0 and 168".into());
    }
    if !work_days.chars().all(|c| c.is_whitespace() || matches!(c, '1'..='7' | ',' | '-')) {
        return Err("Working days are weekday numbers, 1 = Monday … 7 = Sunday, such as 12345".into());
    }
    if !(0.0..=366.0).contains(&leave_days) {
        return Err("Leave days per year must be between 0 and 366".into());
    }
    Ok(())
}

impl Hooks for Employment {
    fn title(&self) -> String {
        let what = if self.job_title.is_empty() { "Terms".to_string() } else { self.job_title.clone() };
        format!("{what} from {}", self.valid_from)
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        required(&self.valid_from, "Valid from")?;
        let e = self.employee_id.and_then(|id| db.get::<Employee>(id)).ok_or("Employee not found")?;
        if self.manager_id.is_some() && self.manager_id == self.employee_id {
            return Err("An employee cannot be their own manager".into());
        }
        if db.employments.iter().any(|x| x.id != self.id && x.employee_id == self.employee_id && x.valid_from == self.valid_from) {
            return Err(format!("{} already has terms from {}; change those instead", e.full_name(), self.valid_from));
        }
        // A new entry changes what it names; the rest stays as it was.
        if self.id == 0 {
            let was = db.terms_at(e, &self.valid_from);
            if self.job_title.trim().is_empty() {
                self.job_title = was.job_title.clone();
            }
            if self.department_id.is_none() {
                self.department_id = was.department_id;
            }
            if self.manager_id.is_none() && was.manager_id != self.employee_id {
                self.manager_id = was.manager_id;
            }
            if self.salary == 0.0 {
                self.salary = was.salary;
            }
            if self.weekly_hours == 0.0 {
                self.weekly_hours = was.weekly_hours;
            }
            if self.work_days.trim().is_empty() {
                self.work_days = was.work_days.clone();
            }
            if self.contract_until.is_empty() && self.contract_type == was.contract_type {
                self.contract_until = was.contract_until.clone();
            }
            if self.probation_until.is_empty() {
                self.probation_until = was.probation_until.clone();
            }
        }
        if self.annual_leave_days == 0.0 {
            self.annual_leave_days = if e.annual_leave_days > 0.0 { e.annual_leave_days } else { 25.0 };
        }
        if self.salary < 0.0 {
            return Err("Salary cannot be negative".into());
        }
        check_terms(self.weekly_hours, &self.work_days, self.annual_leave_days)
    }
}

impl Hooks for Holiday {
    fn title(&self) -> String {
        format!("{} {}", self.date, self.name)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        required(&self.date, "Date")?;
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            self.name = if self.working_day { "Working day".into() } else { "Holiday".into() };
        }
        self.region = self.region.trim().to_string();
        if !crate::holidays::HOLIDAY_REGIONS.contains(&self.region.as_str()) {
            return Err(format!("Unknown holiday region '{}'", self.region));
        }
        if self.working_day && self.half_day {
            return Err("A working day is not half a holiday: choose one".into());
        }
        Ok(())
    }
}

impl Hooks for Attendance {
    fn title(&self) -> String {
        format!("{} · {} h", self.date, self.hours)
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        required(&self.date, "Date")?;
        if !self.clock_in.trim().is_empty() || !self.clock_out.trim().is_empty() {
            let (Some(a), Some(b)) = (crate::hr::clock_minutes(&self.clock_in), crate::hr::clock_minutes(&self.clock_out)) else {
                return Err("Clock times look like 08:30; enter both or none".into());
            };
            // Past midnight: a night shift.
            let mut minutes = b - a;
            if minutes <= 0 {
                minutes += 24 * 60;
            }
            minutes -= i64::from(self.break_minutes.min(24 * 60));
            if minutes <= 0 {
                return Err("The break is longer than the time between the clock times".into());
            }
            self.hours = crate::money::round2(minutes as f64 / 60.0);
        }
        let hours_ok = self.hours > 0.0 && self.hours <= 24.0;
        if !hours_ok {
            return Err("Enter the hours worked (up to 24), or the clock times".into());
        }
        Ok(())
    }
}

impl Hooks for Training {
    fn title(&self) -> String {
        self.title.clone()
    }
    fn check(&mut self, _db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        self.title = self.title.trim().to_string();
        required(&self.title, "Title")?;
        if !self.valid_until.is_empty() && !self.issued_on.is_empty() && self.valid_until < self.issued_on {
            return Err("Valid until is before the date it was issued".into());
        }
        if self.cost < 0.0 {
            return Err("The cost cannot be negative".into());
        }
        Ok(())
    }
}

impl Hooks for Termination {
    fn title(&self) -> String {
        format!("Leaving on {}", self.exit_date)
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        need(&self.employee_id, "Employee")?;
        required(&self.exit_date, "Last working day")?;
        let e = self.employee_id.and_then(|id| db.get::<Employee>(id)).ok_or("Employee not found")?;
        if !e.hire_date.is_empty() && self.exit_date < e.hire_date {
            return Err("The last working day cannot be before the hire date".into());
        }
        if !self.notice_date.is_empty() && self.notice_date > self.exit_date {
            return Err("Notice is given on or before the last working day".into());
        }
        if db.terminations.iter().any(|t| t.id != self.id && t.employee_id == self.employee_id) {
            return Err(format!("{} already has a termination; change that one", e.full_name()));
        }
        Ok(())
    }
    fn guard(&mut self, old: Option<&Self>) {
        self.checklist_on = old.map(|o| o.checklist_on.clone()).unwrap_or_default();
        self.leave_days_left = old.map_or(0.0, |o| o.leave_days_left);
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
