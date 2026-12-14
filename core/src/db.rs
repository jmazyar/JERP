//! The [`Database`] aggregate and the command processor.
//!
//! Every change goes through [`Database::execute`], which
//! 1. checks the acting user's role,
//! 2. applies the command atomically (all or nothing),
//! 3. writes an audit log entry.
//!
//! The UI never mutates data directly; it sends a [`Command`] and receives a
//! fresh snapshot. This keeps desktop, mobile and web perfectly consistent.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::model::*;
use crate::records::{with_type, Hooks, Record};
use crate::util::*;
use crate::money::SumExact;

/// Version 2 split leads from opportunities and added the CRM objects.
/// Version 3 added banking, budgets, contracts, price lists, returns,
/// requisitions, planning, quality, maintenance, knowledge, quotas,
/// reviews and comments (all new fields default, so no data changes).
/// Older files are upgraded by [`Database::from_json`].
pub const SCHEMA_VERSION: u32 = 4;

/// The newest audit entries kept in memory (and on screen).
pub const AUDIT_KEPT: usize = 5000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Database {
    pub schema_version: u32,
    pub settings: Settings,
    /// Last id handed out per record type, so ids of deleted records are never reused.
    pub next_ids: std::collections::BTreeMap<String, Id>,
    pub users: Vec<User>,
    pub audit_log: Vec<AuditEntry>,
    // finance
    pub accounts: Vec<Account>,
    pub cost_centers: Vec<CostCenter>,
    pub journal_entries: Vec<JournalEntry>,
    pub invoices: Vec<Invoice>,
    pub bills: Vec<Bill>,
    pub payments: Vec<Payment>,
    pub bank_transactions: Vec<BankTransaction>,
    pub budgets: Vec<Budget>,
    pub assets: Vec<Asset>,
    // sales & purchasing
    pub customers: Vec<Customer>,
    pub sales_orders: Vec<SalesOrder>,
    pub vendors: Vec<Vendor>,
    pub purchase_orders: Vec<PurchaseOrder>,
    pub requisitions: Vec<Requisition>,
    pub price_lists: Vec<PriceList>,
    pub return_orders: Vec<ReturnOrder>,
    pub contracts: Vec<Contract>,
    pub quotas: Vec<Quota>,
    // inventory & manufacturing
    pub products: Vec<Product>,
    pub warehouses: Vec<Warehouse>,
    pub stock_moves: Vec<StockMove>,
    pub boms: Vec<Bom>,
    pub work_orders: Vec<WorkOrder>,
    pub inspections: Vec<Inspection>,
    pub equipment: Vec<Equipment>,
    pub maintenance_orders: Vec<MaintenanceOrder>,
    // people
    pub departments: Vec<Department>,
    pub employees: Vec<Employee>,
    pub leave_requests: Vec<LeaveRequest>,
    pub expense_claims: Vec<ExpenseClaim>,
    pub payslips: Vec<Payslip>,
    pub reviews: Vec<Review>,
    pub jobs: Vec<Job>,
    pub candidates: Vec<Candidate>,
    pub interviews: Vec<Interview>,
    pub offers: Vec<Offer>,
    pub email_templates: Vec<EmailTemplate>,
    // CRM & service
    pub leads: Vec<Lead>,
    pub contacts: Vec<Contact>,
    pub opportunities: Vec<Opportunity>,
    pub activities: Vec<Activity>,
    pub cases: Vec<Case>,
    pub campaigns: Vec<Campaign>,
    pub articles: Vec<Article>,
    pub comments: Vec<Comment>,
    // projects
    pub projects: Vec<Project>,
    pub tasks: Vec<Task>,
    pub time_entries: Vec<TimeEntry>,
}

/// Who is acting, and when.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub user: String,
    pub now: String,
    pub today: String,
}

impl Ctx {
    pub fn new(user: &str, now: &str) -> Self {
        Ctx {
            user: user.to_string(),
            now: now.to_string(),
            today: now.get(..10).unwrap_or("1970-01-01").to_string(),
        }
    }
}

/// A command plus the acting user and timestamp (`YYYY-MM-DDTHH:MM:SS`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub user: String,
    pub now: String,
    pub cmd: Command,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Outcome {
    pub message: String,
    pub entity: Option<EntityKind>,
    pub id: Option<Id>,
}

impl Outcome {
    pub fn new(message: impl Into<String>, entity: Option<EntityKind>, id: Option<Id>) -> Self {
        Outcome { message: message.into(), entity, id }
    }
}

/// What the backend returns after a command: the result and the new state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecResult {
    pub outcome: Outcome,
    pub db: Database,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Command {
    // generic
    Save { kind: EntityKind, record: Value },
    Delete { kind: EntityKind, id: Id },
    SetStage { kind: EntityKind, id: Id, stage: String },
    Cancel { kind: EntityKind, id: Id },
    // sales
    ConfirmSalesOrder { id: Id },
    DeliverSalesOrder { id: Id },
    InvoiceSalesOrder { id: Id },
    ConvertLead { id: Id },
    QuoteOpportunity { id: Id },
    // purchasing
    OrderPurchase { id: Id },
    ReceivePurchase { id: Id },
    BillPurchase { id: Id },
    // finance
    PostInvoice { id: Id },
    PostBill { id: Id },
    PostJournal { id: Id },
    RegisterPayment {
        direction: PaymentDirection,
        doc_id: Id,
        amount: f64,
        method: String,
        date: String,
        reference: String,
    },
    RunDepreciation { period: String },
    /// Close the books up to a date (an earlier date reopens: administrators only).
    CloseBooks { until: String },
    ImportBank { csv: String },
    AutoReconcile,
    MatchBank { id: Id, payment_id: Id },
    BookBank { id: Id, account_id: Id },
    UnmatchBank { id: Id },
    RemindInvoice { id: Id },
    // sales additions
    ReceiveReturn { id: Id },
    CreditReturn { id: Id },
    /// Pay a return's customer credit back from the bank (managers and administrators).
    RefundReturn { id: Id },
    BillContracts { date: String },
    RenewContract { id: Id },
    // purchasing additions
    SubmitRequisition { id: Id },
    DecideRequisition { id: Id, approve: bool },
    OrderRequisition { id: Id },
    // planning, quality & maintenance
    RunMrp,
    PlanMaintenance { days: u32 },
    CompleteMaintenance { id: Id },
    // projects
    InvoiceProject { id: Id },
    // recruiting
    RejectCandidate { id: Id, reason: String },
    SubmitOffer { id: Id },
    DecideOffer { id: Id, approve: bool },
    SendOffer { id: Id },
    RespondOffer { id: Id, accept: bool },
    EmailCandidate { id: Id, subject: String, body: String },
    AnonymizeCandidate { id: Id },
    PurgeCandidates { months: u32 },
    // manufacturing
    StartWorkOrder { id: Id },
    CompleteWorkOrder { id: Id },
    // people
    DecideLeave { id: Id, approve: bool },
    DecideExpense { id: Id, approve: bool },
    RunPayroll { period: String },
    PayPayroll { period: String },
    HireCandidate { id: Id },
    Apply {
        job_id: Id,
        first_name: String,
        last_name: String,
        email: String,
        phone: String,
        linkedin: String,
        notes: String,
        #[serde(default)]
        cover_letter: String,
        #[serde(default)]
        answers: Vec<QuestionAnswer>,
        #[serde(default)]
        consent: bool,
    },
    // admin
    SetPassword { user_id: Id, password: String },
    UpdateSettings { settings: Settings },
    ResetDemo,
    ClearAll,
    /// A backup of any version: older backups are upgraded on the way in.
    Import {
        #[serde(deserialize_with = "upgraded_backup")]
        data: Box<Database>,
    },
}

/// Read the backup in [`Command::Import`] through [`Database::from_value`], so
/// a backup from an older version is upgraded whoever sends it.
fn upgraded_backup<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Box<Database>, D::Error> {
    Database::from_value(Value::deserialize(d)?).map(Box::new).map_err(serde::de::Error::custom)
}

/// How to take back a command, from [`Database::execute_undoable`].
pub struct Undo {
    before: Box<Database>,
    audit_len: usize,
    replaced_log: Option<Vec<AuditEntry>>,
}

impl Undo {
    /// The data before the command, without its audit log (for
    /// [`crate::store::Snapshot::diff_since`]).
    pub fn before(&self) -> &Database {
        &self.before
    }
}

impl Command {
    /// The existing record this command works on, if it works on one record.
    /// A shared server uses it to refuse acting on a record that someone else
    /// changed after the user opened it.
    pub fn target(&self) -> Option<(EntityKind, Id)> {
        use Command as C;
        use EntityKind as K;
        let t = match self {
            C::Save { kind, record } => (*kind, record.get("id").and_then(|v| v.as_u64()).filter(|id| *id != 0)?),
            C::Delete { kind, id } | C::SetStage { kind, id, .. } | C::Cancel { kind, id } => (*kind, *id),
            C::ConfirmSalesOrder { id } | C::DeliverSalesOrder { id } | C::InvoiceSalesOrder { id } => (K::SalesOrder, *id),
            C::ConvertLead { id } => (K::Lead, *id),
            C::QuoteOpportunity { id } => (K::Opportunity, *id),
            C::OrderPurchase { id } | C::ReceivePurchase { id } | C::BillPurchase { id } => (K::PurchaseOrder, *id),
            C::PostInvoice { id } | C::RemindInvoice { id } => (K::Invoice, *id),
            C::PostBill { id } => (K::Bill, *id),
            C::PostJournal { id } => (K::JournalEntry, *id),
            C::RegisterPayment { direction: PaymentDirection::Incoming, doc_id, .. } => (K::Invoice, *doc_id),
            C::RegisterPayment { direction: PaymentDirection::Outgoing, doc_id, .. } => (K::Bill, *doc_id),
            C::MatchBank { id, .. } | C::BookBank { id, .. } | C::UnmatchBank { id } => (K::BankTransaction, *id),
            C::ReceiveReturn { id } | C::CreditReturn { id } | C::RefundReturn { id } => (K::ReturnOrder, *id),
            C::RenewContract { id } => (K::Contract, *id),
            C::SubmitRequisition { id } | C::DecideRequisition { id, .. } | C::OrderRequisition { id } => (K::Requisition, *id),
            C::CompleteMaintenance { id } => (K::MaintenanceOrder, *id),
            C::InvoiceProject { id } => (K::Project, *id),
            C::RejectCandidate { id, .. }
            | C::EmailCandidate { id, .. }
            | C::AnonymizeCandidate { id }
            | C::HireCandidate { id } => (K::Candidate, *id),
            C::SubmitOffer { id } | C::DecideOffer { id, .. } | C::SendOffer { id } | C::RespondOffer { id, .. } => (K::Offer, *id),
            C::StartWorkOrder { id } | C::CompleteWorkOrder { id } => (K::WorkOrder, *id),
            C::DecideLeave { id, .. } => (K::LeaveRequest, *id),
            C::DecideExpense { id, .. } => (K::ExpenseClaim, *id),
            C::SetPassword { user_id, .. } => (K::User, *user_id),
            C::RunDepreciation { .. }
            | C::CloseBooks { .. }
            | C::ImportBank { .. }
            | C::AutoReconcile
            | C::BillContracts { .. }
            | C::RunMrp
            | C::PlanMaintenance { .. }
            | C::PurgeCandidates { .. }
            | C::RunPayroll { .. }
            | C::PayPayroll { .. }
            | C::Apply { .. }
            | C::UpdateSettings { .. }
            | C::ResetDemo
            | C::ClearAll
            | C::Import { .. } => return None,
        };
        Some(t)
    }

    pub fn label(&self) -> String {
        use Command as C;
        match self {
            C::Save { kind, record } => {
                let new = record.get("id").and_then(|v| v.as_u64()).unwrap_or(0) == 0;
                format!("{} {}", if new { "Create" } else { "Update" }, kind)
            }
            C::Delete { kind, .. } => format!("Delete {kind}"),
            C::SetStage { kind, stage, .. } => format!("Move {kind} to {stage}"),
            C::Cancel { kind, .. } => format!("Cancel {kind}"),
            C::ConfirmSalesOrder { .. } => "Confirm sales order".into(),
            C::DeliverSalesOrder { .. } => "Deliver sales order".into(),
            C::InvoiceSalesOrder { .. } => "Invoice sales order".into(),
            C::ConvertLead { .. } => "Convert lead".into(),
            C::QuoteOpportunity { .. } => "Create quote".into(),
            C::OrderPurchase { .. } => "Send purchase order".into(),
            C::ReceivePurchase { .. } => "Receive goods".into(),
            C::BillPurchase { .. } => "Bill purchase order".into(),
            C::PostInvoice { .. } => "Post invoice".into(),
            C::PostBill { .. } => "Post bill".into(),
            C::PostJournal { .. } => "Post journal entry".into(),
            C::RegisterPayment { .. } => "Register payment".into(),
            C::RunDepreciation { .. } => "Run depreciation".into(),
            C::CloseBooks { .. } => "Close books".into(),
            C::ImportBank { .. } => "Import bank statement".into(),
            C::AutoReconcile => "Reconcile bank automatically".into(),
            C::MatchBank { .. } => "Match bank line".into(),
            C::BookBank { .. } => "Book bank line".into(),
            C::UnmatchBank { .. } => "Undo bank match".into(),
            C::RemindInvoice { .. } => "Send payment reminder".into(),
            C::ReceiveReturn { .. } => "Receive return".into(),
            C::CreditReturn { .. } => "Credit return".into(),
            C::RefundReturn { .. } => "Refund to customer".into(),
            C::BillContracts { .. } => "Bill contracts".into(),
            C::RenewContract { .. } => "Renew contract".into(),
            C::SubmitRequisition { .. } => "Submit requisition".into(),
            C::DecideRequisition { approve, .. } => (if *approve { "Approve requisition" } else { "Reject requisition" }).into(),
            C::OrderRequisition { .. } => "Order requisition".into(),
            C::RunMrp => "Run material planning".into(),
            C::PlanMaintenance { .. } => "Plan maintenance".into(),
            C::CompleteMaintenance { .. } => "Complete maintenance".into(),
            C::InvoiceProject { .. } => "Invoice project time".into(),
            C::RejectCandidate { .. } => "Disqualify candidate".into(),
            C::SubmitOffer { .. } => "Submit offer".into(),
            C::DecideOffer { approve, .. } => (if *approve { "Approve offer" } else { "Return offer" }).into(),
            C::SendOffer { .. } => "Send offer".into(),
            C::RespondOffer { accept, .. } => (if *accept { "Offer accepted" } else { "Offer declined" }).into(),
            C::EmailCandidate { .. } => "E-mail candidate".into(),
            C::AnonymizeCandidate { .. } => "Anonymize candidate".into(),
            C::PurgeCandidates { .. } => "Anonymize old candidates".into(),
            C::StartWorkOrder { .. } => "Start work order".into(),
            C::CompleteWorkOrder { .. } => "Complete work order".into(),
            C::DecideLeave { approve, .. } => (if *approve { "Approve leave" } else { "Reject leave" }).into(),
            C::DecideExpense { approve, .. } => (if *approve { "Approve expense" } else { "Reject expense" }).into(),
            C::RunPayroll { .. } => "Run payroll".into(),
            C::PayPayroll { .. } => "Pay salaries".into(),
            C::HireCandidate { .. } => "Hire candidate".into(),
            C::Apply { .. } => "Job application".into(),
            C::SetPassword { .. } => "Set password".into(),
            C::UpdateSettings { .. } => "Update settings".into(),
            C::ResetDemo => "Reset demo data".into(),
            C::ClearAll => "Clear all data".into(),
            C::Import { .. } => "Import backup".into(),
        }
    }

    /// The module whose permission is needed. `None` = handled specially.
    pub fn module(&self) -> Option<Module> {
        use Command as C;
        Some(match self {
            C::Save { kind, .. } | C::Delete { kind, .. } | C::SetStage { kind, .. } | C::Cancel { kind, .. } => {
                kind.module()
            }
            C::ConfirmSalesOrder { .. }
            | C::DeliverSalesOrder { .. }
            | C::InvoiceSalesOrder { .. }
            | C::ConvertLead { .. }
            | C::QuoteOpportunity { .. } => Module::Sales,
            C::OrderPurchase { .. } | C::ReceivePurchase { .. } | C::BillPurchase { .. } => Module::Purchasing,
            C::PostInvoice { .. } | C::PostBill { .. } | C::PostJournal { .. } | C::RegisterPayment { .. } => {
                Module::Finance
            }
            C::RunDepreciation { .. } => Module::Assets,
            C::CloseBooks { .. } => Module::Finance,
            C::ImportBank { .. }
            | C::AutoReconcile
            | C::MatchBank { .. }
            | C::BookBank { .. }
            | C::UnmatchBank { .. }
            | C::RemindInvoice { .. } => Module::Finance,
            C::ReceiveReturn { .. } | C::CreditReturn { .. } | C::RefundReturn { .. } | C::BillContracts { .. } | C::RenewContract { .. } => {
                Module::Sales
            }
            C::SubmitRequisition { .. } => Module::Dashboard,
            C::DecideRequisition { .. } | C::OrderRequisition { .. } => Module::Purchasing,
            C::RunMrp | C::PlanMaintenance { .. } | C::CompleteMaintenance { .. } => Module::Manufacturing,
            C::InvoiceProject { .. } => Module::Projects,
            C::StartWorkOrder { .. } | C::CompleteWorkOrder { .. } => Module::Manufacturing,
            C::DecideLeave { .. } | C::DecideExpense { .. } => Module::Hr,
            C::RunPayroll { .. } | C::PayPayroll { .. } => Module::Payroll,
            C::HireCandidate { .. }
            | C::RejectCandidate { .. }
            | C::SubmitOffer { .. }
            | C::DecideOffer { .. }
            | C::SendOffer { .. }
            | C::RespondOffer { .. }
            | C::EmailCandidate { .. }
            | C::AnonymizeCandidate { .. }
            | C::PurgeCandidates { .. } => Module::Recruiting,
            C::UpdateSettings { .. } | C::ResetDemo | C::ClearAll | C::Import { .. } => Module::Admin,
            C::SetPassword { .. } | C::Apply { .. } => return None,
        })
    }
}

/// Where the record with `id` is. Records are normally kept in id order
/// (new ones get the next id), so a binary search finds them; a collection
/// out of order (old data) falls back to a scan.
fn position<T: Record>(coll: &[T], id: Id) -> Option<usize> {
    coll.binary_search_by_key(&id, |r| r.id()).ok().or_else(|| coll.iter().position(|r| r.id() == id))
}

impl Database {
    // ───────────────────────── generic access ─────────────────────────

    pub fn get<T: Record>(&self, id: Id) -> Option<&T> {
        position(T::coll(self), id).map(|i| &T::coll(self)[i])
    }

    pub fn get_mut<T: Record>(&mut self, id: Id) -> Option<&mut T> {
        position(T::coll(self), id).map(|i| &mut T::coll_mut(self)[i])
    }

    /// Append a record without validation (used by workflows).
    pub fn add<T: Record>(&mut self, mut rec: T) -> Id {
        let used = T::coll(self).iter().map(|r| r.id()).max().unwrap_or(0);
        let last = self.next_ids.entry(format!("{:?}", T::KIND)).or_insert(0);
        *last = (*last).max(used) + 1;
        let id = *last;
        rec.set_id(id);
        rec.assign_number(id);
        T::coll_mut(self).push(rec);
        id
    }

    /// Validate and append a new record.
    pub fn insert<T: Record>(&mut self, mut rec: T) -> Result<Id, String> {
        rec.set_id(0);
        rec.guard(None);
        rec.check(self)?;
        Ok(self.add(rec))
    }

    /// Create or update a record from JSON (generic forms).
    pub fn save<T: Record>(&mut self, value: Value) -> Result<Id, String> {
        let mut rec: T = serde_json::from_value(value).map_err(|e| format!("Invalid data: {e}"))?;
        let id = rec.id();
        if id == 0 {
            rec.guard(None);
            rec.check(self)?;
            return Ok(self.add(rec));
        }
        let old = self
            .get::<T>(id)
            .cloned()
            .ok_or_else(|| format!("{} #{id} no longer exists", T::KIND))?;
        if old.locked() {
            return Err("This record has been processed and is locked. Cancel or reverse it instead.".into());
        }
        rec.guard(Some(&old));
        rec.check(self)?;
        if let Some(slot) = self.get_mut::<T>(id) {
            *slot = rec;
        }
        Ok(id)
    }

    pub fn delete<T: Record>(&mut self, id: Id) -> Result<String, String> {
        let rec = self.get::<T>(id).ok_or("Record not found")?;
        if rec.locked() {
            return Err("Processed records cannot be deleted. Cancel or reverse them instead.".into());
        }
        let title = rec.title();
        if let Some(reason) = self.in_use(T::KIND, id) {
            return Err(format!("'{title}' cannot be deleted because {reason}"));
        }
        T::coll_mut(self).retain(|r| r.id() != id);
        Ok(title)
    }

    fn in_use(&self, kind: EntityKind, id: Id) -> Option<String> {
        use EntityKind as E;
        let s = Some(id);
        let in_lines = |lines: &Vec<DocLine>| lines.iter().any(|l| l.product_id == s);
        match kind {
            E::Customer
                if self.invoices.iter().any(|i| i.customer_id == s)
                    || self.sales_orders.iter().any(|o| o.customer_id == s) =>
            {
                Some("it has orders or invoices".into())
            }
            E::Customer
                if self.opportunities.iter().any(|o| o.customer_id == s)
                    || self.cases.iter().any(|c| c.customer_id == s)
                    || self.contacts.iter().any(|c| c.customer_id == s) =>
            {
                Some("it has contacts, opportunities or cases".into())
            }
            E::Contact
                if self.opportunities.iter().any(|o| o.contact_id == s) || self.cases.iter().any(|c| c.contact_id == s) =>
            {
                Some("it is linked to opportunities or cases".into())
            }
            E::Customer
                if self.contracts.iter().any(|c| c.customer_id == s)
                    || self.return_orders.iter().any(|r| r.customer_id == s) =>
            {
                Some("it has contracts or returns".into())
            }
            E::PriceList if self.customers.iter().any(|c| c.price_list_id == s) => {
                Some("customers use this price list".into())
            }
            E::Contract if self.invoices.iter().any(|i| i.contract_id == s) => Some("invoices were created from it".into()),
            E::Equipment if self.maintenance_orders.iter().any(|m| m.equipment_id == s) => {
                Some("it has maintenance orders".into())
            }
            E::Product
                if self.return_orders.iter().any(|d| in_lines(&d.lines))
                    || self.requisitions.iter().any(|d| in_lines(&d.lines))
                    || self.inspections.iter().any(|i| i.product_id == s) =>
            {
                Some("it is used in returns, requisitions or inspections".into())
            }
            E::Campaign
                if self.leads.iter().any(|l| l.campaign_id == s) || self.opportunities.iter().any(|o| o.campaign_id == s) =>
            {
                Some("leads or opportunities are attributed to it".into())
            }
            E::Opportunity if self.get::<Opportunity>(id).map(|o| o.quote_id.is_some()).unwrap_or(false) => {
                Some("a quote was created from it".into())
            }
            E::Vendor
                if self.bills.iter().any(|b| b.vendor_id == s)
                    || self.purchase_orders.iter().any(|o| o.vendor_id == s) =>
            {
                Some("it has purchase orders or bills".into())
            }
            E::Product
                if self.stock_moves.iter().any(|m| m.product_id == s)
                    || self.invoices.iter().any(|d| in_lines(&d.lines))
                    || self.sales_orders.iter().any(|d| in_lines(&d.lines))
                    || self.purchase_orders.iter().any(|d| in_lines(&d.lines))
                    || self.bills.iter().any(|d| in_lines(&d.lines))
                    || self.opportunities.iter().any(|d| in_lines(&d.lines)) =>
            {
                Some("it is used in stock moves or documents".into())
            }
            E::Warehouse if self.stock_moves.iter().any(|m| m.warehouse_id == s) => {
                Some("it holds stock movements".into())
            }
            E::Account
                if self
                    .journal_entries
                    .iter()
                    .any(|j| j.lines.iter().any(|l| l.account_id == s)) =>
            {
                Some("it has journal postings".into())
            }
            E::Department if self.employees.iter().any(|e| e.department_id == s) => {
                Some("employees are assigned to it".into())
            }
            E::Employee if self.payslips.iter().any(|p| p.employee_id == s) => {
                Some("payslips exist for this employee (set the status to Terminated instead)".into())
            }
            E::Job if self.candidates.iter().any(|c| c.job_id == s) => Some("it has candidates".into()),
            E::Candidate if self.get::<Candidate>(id).map(|c| c.employee_id.is_some()).unwrap_or(false) => {
                Some("the candidate has been hired".into())
            }
            E::Candidate if self.offers.iter().any(|o| o.candidate_id == s) => {
                Some("it has offers (use Disqualify or Anonymize instead)".into())
            }
            E::Candidate if self.interviews.iter().any(|i| i.candidate_id == s) => {
                Some("it has interviews (use Disqualify or Anonymize instead)".into())
            }
            E::Job if self.offers.iter().any(|o| o.job_id == s) => Some("it has offers".into()),
            E::Project
                if self.tasks.iter().any(|t| t.project_id == s)
                    || self.time_entries.iter().any(|t| t.project_id == s) =>
            {
                Some("it has tasks or time entries".into())
            }
            E::Bom if self.work_orders.iter().any(|w| w.bom_id == s) => Some("work orders use it".into()),
            E::User
                if self.get::<User>(id).map(|u| u.role == Role::Admin).unwrap_or(false)
                    && self.users.iter().filter(|u| u.role == Role::Admin && u.active).count() <= 1 =>
            {
                Some("it is the last administrator".into())
            }
            _ => None,
        }
    }

    /// All records of a kind as JSON objects (for generic tables).
    pub fn list_values(&self, kind: EntityKind) -> Vec<Value> {
        with_type!(kind, T => T::coll(self).iter().filter_map(|r| serde_json::to_value(r).ok()).collect())
    }

    pub fn get_value(&self, kind: EntityKind, id: Id) -> Option<Value> {
        with_type!(kind, T => self.get::<T>(id).and_then(|r| serde_json::to_value(r).ok()))
    }

    pub fn title_of(&self, kind: EntityKind, id: Id) -> String {
        with_type!(kind, T => self.get::<T>(id).map(|r| r.title()).unwrap_or_default())
    }

    pub fn is_locked(&self, kind: EntityKind, id: Id) -> bool {
        with_type!(kind, T => self.get::<T>(id).map(|r| r.locked()).unwrap_or(false))
    }

    /// `(id, title)` pairs for dropdowns, sorted by title.
    pub fn options(&self, kind: EntityKind) -> Vec<(Id, String)> {
        let mut v: Vec<(Id, String)> =
            with_type!(kind, T => T::coll(self).iter().map(|r| (r.id(), r.title())).collect());
        v.sort_by_key(|a| a.1.to_lowercase());
        v
    }

    /// A blank record with sensible defaults, ready for a "New" form.
    pub fn new_record(&self, kind: EntityKind, today: &str) -> Value {
        use EntityKind as E;
        let mut v = with_type!(kind, T => serde_json::to_value(T::default()).unwrap_or(Value::Null));
        let tax = self.settings.default_tax_rate;
        let terms = self.settings.payment_terms_days as i64;
        let wh = self.warehouses.first().map(|w| w.id);
        let line = json!({"product_id": null, "description": "", "quantity": 1.0, "unit_price": 0.0, "discount_pct": 0.0, "tax_rate": tax});
        match kind {
            E::SalesOrder => {
                v["date"] = today.into();
                v["delivery_date"] = add_days(today, 7).into();
                v["warehouse_id"] = json!(wh);
                v["lines"] = json!([line]);
            }
            E::PurchaseOrder => {
                v["date"] = today.into();
                v["expected_date"] = add_days(today, 14).into();
                v["warehouse_id"] = json!(wh);
                v["lines"] = json!([line]);
            }
            E::Invoice | E::Bill => {
                v["date"] = today.into();
                v["due_date"] = add_days(today, terms).into();
                v["lines"] = json!([line]);
            }
            E::JournalEntry => {
                v["date"] = today.into();
                let l = json!({"account_id": null, "description": "", "debit": 0.0, "credit": 0.0, "cost_center_id": null});
                v["lines"] = json!([l.clone(), l]);
            }
            E::Product => {
                v["active"] = true.into();
                v["unit"] = "pcs".into();
                v["tax_rate"] = tax.into();
            }
            E::Customer | E::Vendor => v["payment_terms_days"] = terms.into(),
            E::Article => v["category"] = "General".into(),
            E::Employee => {
                v["hire_date"] = today.into();
                v["annual_leave_days"] = 25.0.into();
            }
            E::Candidate => v["applied_on"] = today.into(),
            E::Interview => {
                v["date"] = add_days(today, 1).into();
                v["time"] = "10:00".into();
            }
            E::LeaveRequest => {
                v["start_date"] = add_days(today, 7).into();
                v["end_date"] = add_days(today, 7).into();
            }
            E::ExpenseClaim => v["date"] = today.into(),
            E::Asset => {
                v["purchase_date"] = today.into();
                v["useful_life_months"] = 36.into();
            }
            E::Project => {
                v["start_date"] = today.into();
                v["hourly_rate"] = 95.0.into();
            }
            E::Task => v["due_date"] = add_days(today, 7).into(),
            E::TimeEntry => {
                v["date"] = today.into();
                v["hours"] = 8.0.into();
                v["billable"] = true.into();
            }
            E::StockMove => {
                v["date"] = today.into();
                v["warehouse_id"] = json!(wh);
            }
            E::WorkOrder => {
                v["planned_date"] = today.into();
                v["quantity"] = 1.0.into();
                v["warehouse_id"] = json!(wh);
            }
            E::Bom => {
                v["quantity"] = 1.0.into();
                v["components"] = json!([{"product_id": null, "quantity": 1.0}]);
            }
            E::User => v["active"] = true.into(),
            E::Opportunity => {
                v["close_date"] = add_days(today, 30).into();
                v["probability"] = 10.0.into();
            }
            E::Activity => v["date"] = today.into(),
            E::Case => v["opened_on"] = today.into(),
            E::Campaign => {
                v["start_date"] = today.into();
                v["end_date"] = add_days(today, 30).into();
            }
            E::BankTransaction => v["date"] = today.into(),
            E::Budget => v["year"] = today.get(..4).unwrap_or("2026").into(),
            E::PriceList => {
                v["active"] = true.into();
                v["valid_from"] = today.into();
                v["lines"] = json!([{"product_id": null, "unit_price": 0.0, "discount_pct": 0.0, "min_qty": 1.0}]);
            }
            E::ReturnOrder => {
                v["date"] = today.into();
                v["warehouse_id"] = json!(wh);
                v["restock"] = true.into();
                v["lines"] = json!([line]);
            }
            E::Contract => {
                v["start_date"] = today.into();
                v["term_months"] = 12.into();
                v["auto_renew"] = true.into();
                v["tax_rate"] = tax.into();
            }
            E::Quota => {
                v["year"] = today.get(..4).unwrap_or("2026").into();
                let month: u32 = today.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);
                v["quarter"] = ((month - 1) / 3 + 1).into();
            }
            E::Requisition => {
                v["date"] = today.into();
                v["needed_by"] = add_days(today, 14).into();
                v["lines"] = json!([line]);
            }
            E::Inspection => {
                v["date"] = today.into();
                v["sample_size"] = 10.0.into();
            }
            E::Equipment => {
                v["interval_days"] = 90.into();
                v["last_service"] = today.into();
            }
            E::MaintenanceOrder => v["planned_date"] = add_days(today, 1).into(),
            E::Review => {
                v["period"] = today.get(..4).unwrap_or("2026").into();
                v["due_date"] = add_days(today, 30).into();
            }
            E::Offer => {
                v["start_date"] = add_days(today, 30).into();
                v["expires_on"] = add_days(today, 10).into();
                v["terms"] = "This offer is subject to the signature of an employment contract. \
Probation period: 6 months. Vacation: 30 days per year."
                    .into();
            }
            E::Job => {
                v["created"] = today.into();
                v["openings"] = 1.into();
                v["scorecard"] = "Skills and experience\nCommunication\nTeamwork\nMotivation".into();
            }
            _ => {}
        }
        v
    }

    // ───────────────────────── lookups ─────────────────────────

    /// The account with `code` from the standard chart, added first if this
    /// company's chart (made by an older version) lacks it.
    pub(crate) fn standard_acct(&mut self, code: &str) -> Result<Id, String> {
        if let Ok(id) = self.acct(code) {
            return Ok(id);
        }
        let a = crate::seed::default_accounts().into_iter().find(|a| a.code == code).ok_or_else(|| format!("Unknown account {code}"))?;
        Ok(self.add(a))
    }

    pub fn acct(&self, code: &str) -> Result<Id, String> {
        self.accounts
            .iter()
            .find(|a| a.code == code)
            .map(|a| a.id)
            .ok_or_else(|| format!("Account {code} is missing from the chart of accounts"))
    }

    pub fn user_by_name(&self, username: &str) -> Option<&User> {
        let u = username.trim().to_lowercase();
        self.users.iter().find(|x| x.username == u)
    }

    /// Stock on hand of a product, in one warehouse or all of them.
    pub fn on_hand(&self, product_id: Id, warehouse: Option<Id>) -> f64 {
        let q: f64 = self
            .stock_moves
            .iter()
            .filter(|m| m.product_id == Some(product_id) && (warehouse.is_none() || m.warehouse_id == warehouse))
            .map(|m| m.quantity)
            .sum_exact();
        (q * 10_000.0).round() / 10_000.0
    }

    /// Approved vacation days of an employee in a year (`YYYY`). Leave over
    /// New Year counts in both years (see [`LeaveRequest::days_by_year`]).
    pub fn leave_taken(&self, employee_id: Id, year: &str) -> f64 {
        self.leave_requests
            .iter()
            .filter(|l| l.employee_id == Some(employee_id) && l.status == Approval::Approved && l.kind == LeaveKind::Vacation)
            .flat_map(|l| l.days_by_year())
            .filter(|(y, _)| y == year)
            .map(|(_, d)| d)
            .sum_exact()
    }

    // ───────────────────────── command processing ─────────────────────────

    /// Authorise, apply atomically and audit a command.
    pub fn execute(&mut self, env: Envelope) -> Result<Outcome, String> {
        self.execute_undoable(env).map(|(out, _)| out)
    }

    /// Like [`execute`](Self::execute), and also return how to take the
    /// command back (when it could not be saved): see [`undo`](Self::undo).
    pub fn execute_undoable(&mut self, env: Envelope) -> Result<(Outcome, Undo), String> {
        let ctx = Ctx::new(&env.user, &env.now);
        self.authorize(&ctx, &env.cmd)?;
        let label = env.cmd.label();
        // Roll back on error. The audit log is only appended to, so it is kept
        // out of the copy (it is the largest part of the data), except when a
        // backup import replaces it.
        let replaced_log = matches!(env.cmd, Command::Import { .. }).then(|| self.audit_log.clone());
        // Replacing the whole data set (an admin action, audited and done after
        // a checkpoint on the server) validates the new data as a whole: posted
        // documents may go, as long as what is left is consistent.
        let replaces_all = matches!(env.cmd, Command::Import { .. } | Command::ClearAll | Command::ResetDemo);
        let log = std::mem::take(&mut self.audit_log);
        let audit_len = log.len();
        let backup = self.clone();
        self.audit_log = log;
        // Every write passes central validation, or the command is taken back.
        let empty = Database::default();
        let base = if replaces_all { &empty } else { &backup };
        let result = self.apply(&ctx, env.cmd).and_then(|out| self.validate_changes(base).map(|_| out));
        match result {
            Ok(out) => {
                self.audit(&ctx, label, &out);
                Ok((out, Undo { before: Box::new(backup), audit_len, replaced_log }))
            }
            Err(e) => {
                let log = std::mem::take(&mut self.audit_log);
                *self = backup;
                self.audit_log = log;
                Err(e)
            }
        }
    }

    /// Take back the command that returned `undo` (nothing may have run since).
    pub fn undo(&mut self, undo: Undo) {
        let mut log = std::mem::take(&mut self.audit_log);
        *self = *undo.before;
        match undo.replaced_log {
            Some(old) => log = old,
            None => log.truncate(undo.audit_len),
        }
        self.audit_log = log;
    }

    fn authorize(&self, ctx: &Ctx, cmd: &Command) -> Result<(), String> {
        if matches!(cmd, Command::Apply { .. }) {
            return Ok(()); // public careers page
        }
        let user = self
            .user_by_name(&ctx.user)
            .filter(|u| u.active)
            .ok_or("Please sign in again")?;
        match cmd {
            Command::SetPassword { user_id, .. } => {
                if user.role == Role::Admin || user.id == *user_id {
                    Ok(())
                } else {
                    Err("Only administrators can change other users' passwords".into())
                }
            }
            Command::DecideLeave { .. } | Command::DecideExpense { .. }
                if !user.role.can_approve(EntityKind::LeaveRequest) =>
            {
                Err("Only managers and HR can approve requests".into())
            }
            Command::DecideRequisition { .. } if !user.role.can_approve(EntityKind::Requisition) => {
                Err("Only managers, purchasing and accounting can approve purchase requests".into())
            }
            Command::DecideOffer { .. } if !user.role.can_approve(EntityKind::Offer) => {
                Err("Only managers and HR can approve offers".into())
            }
            // Employees use the HR module for their own time off and expenses,
            // but only managers and HR maintain people records.
            Command::Save { kind: EntityKind::Employee | EntityKind::Department | EntityKind::Review, .. }
            | Command::Delete { kind: EntityKind::Employee | EntityKind::Department | EntityKind::Review, .. }
                if !user.role.manages_people() =>
            {
                Err("Only managers and HR can change employee records".into())
            }
            Command::Delete { kind: EntityKind::Comment, id }
                if user.role != Role::Admin
                    && self.get::<Comment>(*id).map(|c| c.author != user.username).unwrap_or(false) =>
            {
                Err("You can only delete your own comments".into())
            }
            _ => match cmd.module() {
                Some(m) if !user.role.can(m) => Err(format!(
                    "Your role ({}) has no access to {}",
                    user.role,
                    crate::schema::module_label(m)
                )),
                _ => Ok(()),
            },
        }
    }

    fn audit(&mut self, ctx: &Ctx, action: String, out: &Outcome) {
        let id = self.audit_log.last().map(|a| a.id).unwrap_or(0) + 1;
        self.audit_log.push(AuditEntry {
            id,
            at: ctx.now.clone(),
            user: ctx.user.clone(),
            action,
            entity: out.entity.map(|k| k.to_string()).unwrap_or_default(),
            entity_id: out.id,
            details: out.message.clone(),
        });
        let len = self.audit_log.len();
        if len > AUDIT_KEPT {
            self.audit_log.drain(..len - AUDIT_KEPT);
        }
    }

    pub(crate) fn apply(&mut self, ctx: &Ctx, cmd: Command) -> Result<Outcome, String> {
        use Command as C;
        match cmd {
            C::Save { kind, record } => {
                let is_new = record.get("id").and_then(|v| v.as_u64()).unwrap_or(0) == 0;
                let id = with_type!(kind, T => self.save::<T>(record))?;
                if is_new && kind == EntityKind::StockMove {
                    self.post_adjustment(id)?;
                }
                self.after_save(ctx, kind, id);
                self.after_save_ops(ctx, kind, id, is_new);
                self.after_save_hiring(ctx, kind, id, is_new);
                if is_new && kind == EntityKind::User {
                    self.set_password(ctx, id, "welcome")?;
                    return Ok(Outcome::new(
                        "User created. Initial password: welcome",
                        Some(kind),
                        Some(id),
                    ));
                }
                let verb = if is_new { "created" } else { "saved" };
                Ok(Outcome::new(
                    format!("{} {verb}", crate::schema::meta(kind).singular),
                    Some(kind),
                    Some(id),
                ))
            }
            C::Delete { kind, id } => {
                let title = with_type!(kind, T => self.delete::<T>(id))?;
                self.drop_activities(kind, id);
                self.on_delete_ops(kind, id);
                Ok(Outcome::new(format!("Deleted {title}"), Some(kind), Some(id)))
            }
            C::SetStage { kind, id, stage } => self.set_stage(ctx, kind, id, &stage),
            C::Cancel { kind, id } => self.cancel(ctx, kind, id),
            C::ConfirmSalesOrder { id } => self.confirm_so(ctx, id),
            C::DeliverSalesOrder { id } => self.deliver_so(ctx, id),
            C::InvoiceSalesOrder { id } => self.invoice_so(ctx, id),
            C::ConvertLead { id } => self.convert_lead(ctx, id),
            C::QuoteOpportunity { id } => self.quote_opportunity(ctx, id),
            C::OrderPurchase { id } => self.order_po(id),
            C::ReceivePurchase { id } => self.receive_po(ctx, id),
            C::BillPurchase { id } => self.bill_po(ctx, id),
            C::PostInvoice { id } => self.post_invoice(id),
            C::PostBill { id } => self.post_bill(id),
            C::PostJournal { id } => self.post_journal(id),
            C::RegisterPayment { direction, doc_id, amount, method, date, reference } => {
                self.register_payment(ctx, direction, doc_id, amount, method, date, reference)
            }
            C::RunDepreciation { period } => self.run_depreciation(&period),
            C::CloseBooks { until } => self.close_books(ctx, &until),
            C::ImportBank { csv } => self.import_bank(ctx, &csv),
            C::AutoReconcile => self.auto_reconcile(),
            C::MatchBank { id, payment_id } => self.match_bank(id, payment_id),
            C::BookBank { id, account_id } => self.book_bank(id, account_id),
            C::UnmatchBank { id } => self.unmatch_bank(id),
            C::RemindInvoice { id } => self.remind_invoice(ctx, id),
            C::ReceiveReturn { id } => self.receive_return(ctx, id),
            C::CreditReturn { id } => self.credit_return(ctx, id),
            C::RefundReturn { id } => self.refund_return(ctx, id),
            C::BillContracts { date } => self.bill_contracts(ctx, &date),
            C::RenewContract { id } => self.renew_contract(id),
            C::SubmitRequisition { id } => self.submit_requisition(id),
            C::DecideRequisition { id, approve } => self.decide_requisition(ctx, id, approve),
            C::OrderRequisition { id } => self.order_requisition(ctx, id),
            C::RunMrp => self.run_mrp(ctx),
            C::PlanMaintenance { days } => self.plan_maintenance(ctx, days),
            C::CompleteMaintenance { id } => self.complete_maintenance(ctx, id),
            C::InvoiceProject { id } => self.invoice_project(ctx, id),
            C::RejectCandidate { id, reason } => self.reject_candidate(ctx, id, &reason),
            C::SubmitOffer { id } => self.submit_offer(id),
            C::DecideOffer { id, approve } => self.decide_offer(ctx, id, approve),
            C::SendOffer { id } => self.send_offer(ctx, id),
            C::RespondOffer { id, accept } => self.respond_offer(ctx, id, accept),
            C::EmailCandidate { id, subject, body } => self.email_candidate(ctx, id, &subject, &body),
            C::AnonymizeCandidate { id } => self.anonymize_candidate(id),
            C::PurgeCandidates { months } => self.purge_candidates(ctx, months),
            C::StartWorkOrder { id } => self.start_wo(id),
            C::CompleteWorkOrder { id } => self.complete_wo(ctx, id),
            C::DecideLeave { id, approve } => self.decide_leave(id, approve),
            C::DecideExpense { id, approve } => self.decide_expense(id, approve),
            C::RunPayroll { period } => self.run_payroll(&period),
            C::PayPayroll { period } => self.pay_payroll(&period),
            C::HireCandidate { id } => self.hire_candidate(ctx, id),
            C::Apply { job_id, first_name, last_name, email, phone, linkedin, notes, cover_letter, answers, consent } => {
                if !consent {
                    return Err("Please agree to the privacy notice to apply".into());
                }
                self.apply_for_job(ctx, job_id, first_name, last_name, email, phone, linkedin, notes, cover_letter, answers)
            }
            C::SetPassword { user_id, password } => {
                self.set_password(ctx, user_id, &password)?;
                Ok(Outcome::new("Password updated", Some(EntityKind::User), Some(user_id)))
            }
            C::UpdateSettings { settings } => {
                if settings.company_name.trim().is_empty() {
                    return Err("Company name is required".into());
                }
                if settings.currency.trim().len() != 3 {
                    return Err("Currency must be a 3-letter ISO code such as EUR or USD".into());
                }
                let mut s = settings;
                s.currency = s.currency.trim().to_uppercase();
                // Only "Close books" moves the closing date.
                s.books_closed_until = self.settings.books_closed_until.clone();
                self.settings = s;
                Ok(Outcome::new("Settings saved", None, None))
            }
            C::ResetDemo => {
                let log = std::mem::take(&mut self.audit_log);
                *self = Database::demo(&ctx.today);
                self.audit_log = log;
                Ok(Outcome::new("Demo data restored", None, None))
            }
            C::ClearAll => {
                let fresh = Database::fresh(&ctx.today);
                let mut users = std::mem::take(&mut self.users);
                // The employees they were linked to are gone with the rest.
                for u in &mut users {
                    u.employee_id = None;
                }
                let settings = self.settings.clone();
                let log = std::mem::take(&mut self.audit_log);
                *self = fresh;
                self.users = users;
                self.settings = settings;
                self.audit_log = log;
                Ok(Outcome::new("All business data cleared. Users and settings were kept.", None, None))
            }
            C::Import { data } => {
                let data = *data;
                if data.users.is_empty() {
                    return Err("This backup contains no users and cannot be imported".into());
                }
                if data.users.iter().all(|u| u.password_hash.is_empty()) {
                    return Err("This backup contains no passwords, so nobody could sign in. Use a backup made with Export backup".into());
                }
                // Already upgraded on the way in (see `upgraded_backup`).
                *self = data;
                Ok(Outcome::new("Backup imported", None, None))
            }
        }
    }

    fn set_stage(&mut self, ctx: &Ctx, kind: EntityKind, id: Id, stage: &str) -> Result<Outcome, String> {
        match kind {
            EntityKind::Lead | EntityKind::Opportunity | EntityKind::Case | EntityKind::Activity => {
                self.set_crm_stage(ctx, kind, id, stage)
            }
            EntityKind::Candidate => {
                let s = Stage::parse(stage).ok_or("Unknown stage")?;
                let c = self.get::<Candidate>(id).cloned().ok_or("Candidate not found")?;
                if c.employee_id.is_some() {
                    return Err(format!("{} has already been hired", c.full_name()));
                }
                if c.anonymized {
                    return Err("This candidate has been anonymized".into());
                }
                if s == Stage::Hired {
                    return self.hire_candidate(ctx, id);
                }
                if s == Stage::Rejected {
                    return self.reject_candidate(ctx, id, "Unspecified");
                }
                self.move_candidate(ctx, id, s, RejectReason::Unspecified);
                Ok(Outcome::new(format!("{} moved to {s}", c.full_name()), Some(kind), Some(id)))
            }
            EntityKind::Task => {
                let s = TaskStatus::parse(stage).ok_or("Unknown status")?;
                let t = self.get_mut::<Task>(id).ok_or("Task not found")?;
                t.status = s;
                Ok(Outcome::new(format!("'{}' moved to {}", t.title, crate::schema::humanize(s.as_str())), Some(kind), Some(id)))
            }
            _ => self.set_ops_stage(ctx, kind, id, stage),
        }
    }

    fn cancel(&mut self, ctx: &Ctx, kind: EntityKind, id: Id) -> Result<Outcome, String> {
        use EntityKind as E;
        let done = |s: &str| -> Result<Outcome, String> { Ok(Outcome::new(format!("{s} cancelled"), Some(kind), Some(id))) };
        match kind {
            E::SalesOrder => {
                let o = self.get_mut::<SalesOrder>(id).ok_or("Order not found")?;
                if !matches!(o.status, OrderStatus::Quotation | OrderStatus::Confirmed) {
                    return Err("Delivered or invoiced orders cannot be cancelled".into());
                }
                o.status = OrderStatus::Cancelled;
                let n = o.number.clone();
                done(&n)
            }
            E::PurchaseOrder => {
                let o = self.get_mut::<PurchaseOrder>(id).ok_or("Order not found")?;
                if !matches!(o.status, PoStatus::Draft | PoStatus::Ordered) {
                    return Err("Received purchase orders cannot be cancelled".into());
                }
                o.status = PoStatus::Cancelled;
                let n = o.number.clone();
                done(&n)
            }
            E::Invoice => {
                let inv = self.get::<Invoice>(id).cloned().ok_or("Invoice not found")?;
                match inv.status {
                    InvoiceStatus::Draft => {}
                    InvoiceStatus::Posted => {
                        self.reverse_je(inv.journal_id, &ctx.today, &format!("Credit note for {}", inv.number))?
                    }
                    _ => return Err("Invoices with payments cannot be cancelled".into()),
                }
                if let Some(i) = self.get_mut::<Invoice>(id) {
                    i.status = InvoiceStatus::Cancelled;
                }
                self.release_time(id);
                done(&inv.number)
            }
            E::Bill => {
                let bill = self.get::<Bill>(id).cloned().ok_or("Bill not found")?;
                match bill.status {
                    InvoiceStatus::Draft => {}
                    InvoiceStatus::Posted => {
                        self.reverse_je(bill.journal_id, &ctx.today, &format!("Reversal of {}", bill.number))?
                    }
                    _ => return Err("Bills with payments cannot be cancelled".into()),
                }
                if let Some(b) = self.get_mut::<Bill>(id) {
                    b.status = InvoiceStatus::Cancelled;
                }
                done(&bill.number)
            }
            E::JournalEntry => {
                let je = self.get::<JournalEntry>(id).cloned().ok_or("Entry not found")?;
                match je.status {
                    DocStatus::Draft => {}
                    DocStatus::Posted if je.source == "Manual" => {
                        self.reverse_je(Some(id), &ctx.today, &format!("Reversal of {}", je.number))?
                    }
                    DocStatus::Posted => {
                        return Err(format!("This entry was created by {}. Cancel the source document instead.", je.source))
                    }
                    DocStatus::Cancelled => return Err("Already cancelled".into()),
                }
                if let Some(j) = self.get_mut::<JournalEntry>(id) {
                    j.status = DocStatus::Cancelled;
                }
                done(&je.number)
            }
            E::WorkOrder => {
                let w = self.get_mut::<WorkOrder>(id).ok_or("Work order not found")?;
                if w.status == WoStatus::Done {
                    return Err("Completed work orders cannot be cancelled".into());
                }
                w.status = WoStatus::Cancelled;
                let n = w.number.clone();
                done(&n)
            }
            _ => self.cancel_ops(kind, id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(cmd: Command) -> Envelope {
        Envelope { user: "admin".into(), now: "2026-12-13T10:00:00".into(), cmd }
    }

    fn balanced(db: &Database) -> bool {
        let tb = db.trial_balance(None, None);
        let d: f64 = tb.iter().map(|r| r.debit).sum_exact();
        let c: f64 = tb.iter().map(|r| r.credit).sum_exact();
        same_amount(d, c)
    }

    #[test]
    fn demo_is_consistent() {
        let db = Database::demo("2026-12-13");
        assert!(!db.customers.is_empty());
        assert!(!db.journal_entries.is_empty());
        assert!(balanced(&db));
        assert!(db.authenticate("admin", "admin").is_some());
        for p in &db.products {
            assert!(db.on_hand(p.id, None) >= -0.0001, "negative stock for {}", p.name);
        }
    }

    #[test]
    fn order_to_cash() {
        let mut db = Database::demo("2026-12-13");
        let product = db.products.iter().find(|p| p.kind == ProductKind::Stockable && db.on_hand(p.id, None) > 2.0).unwrap().clone();
        let customer = db.customers[0].id;
        let mut so = db.new_record(EntityKind::SalesOrder, "2026-12-13");
        so["customer_id"] = json!(customer);
        so["lines"] = json!([{"product_id": product.id, "quantity": 2.0, "unit_price": 100.0, "tax_rate": 19.0}]);
        let out = db.execute(env(Command::Save { kind: EntityKind::SalesOrder, record: so })).unwrap();
        let id = out.id.unwrap();
        db.execute(env(Command::ConfirmSalesOrder { id })).unwrap();
        db.execute(env(Command::DeliverSalesOrder { id })).unwrap();
        let inv = db.execute(env(Command::InvoiceSalesOrder { id })).unwrap().id.unwrap();
        let total = db.get::<Invoice>(inv).unwrap().total();
        assert!(same_amount(total, 238.0));
        db.execute(env(Command::RegisterPayment {
            direction: PaymentDirection::Incoming,
            doc_id: inv,
            amount: total,
            method: "Bank".into(),
            date: String::new(),
            reference: String::new(),
        }))
        .unwrap();
        assert_eq!(db.get::<Invoice>(inv).unwrap().status, InvoiceStatus::Paid);
        assert!(balanced(&db));
    }

    #[test]
    fn failed_command_rolls_back() {
        let mut db = Database::demo("2026-12-13");
        let before = db.journal_entries.len();
        let err = db.execute(env(Command::RunPayroll { period: "bad".into() }));
        assert!(err.is_err());
        assert_eq!(before, db.journal_entries.len());
    }

    #[test]
    fn posted_documents_are_locked() {
        let mut db = Database::demo("2026-12-13");
        let inv = db.invoices.iter().find(|i| i.status != InvoiceStatus::Draft).unwrap().clone();
        let v = serde_json::to_value(&inv).unwrap();
        assert!(db.execute(env(Command::Save { kind: EntityKind::Invoice, record: v })).is_err());
    }

    #[test]
    fn hire_creates_employee() {
        let mut db = Database::demo("2026-12-13");
        let c = db
            .candidates
            .iter()
            .find(|c| c.employee_id.is_none() && !c.anonymized && c.stage != Stage::Rejected)
            .unwrap()
            .id;
        let n = db.employees.len();
        db.execute(env(Command::HireCandidate { id: c })).unwrap();
        assert_eq!(db.employees.len(), n + 1);
    }

    #[test]
    fn view_hides_secrets_by_role() {
        let db = Database::demo("2026-12-13");
        let public = db.view_for(None);
        assert!(public.users.is_empty() && public.employees.is_empty() && public.candidates.is_empty());
        assert!(public.jobs.iter().all(|j| j.questions.iter().all(|q| q.must_be.is_empty())));
        let sales = db.users.iter().find(|u| u.role == Role::Sales).unwrap();
        let v = db.view_for(Some(sales));
        assert!(v.users.iter().all(|u| u.password_hash.is_empty() && u.salt.is_empty()));
        assert!(v.payslips.is_empty() && v.employees.iter().all(|e| e.salary == 0.0));
        assert!(v.candidates.is_empty() && v.audit_log.is_empty());
        let admin = db.users.iter().find(|u| u.role == Role::Admin).unwrap();
        assert_eq!(db.view_for(Some(admin)).payslips.len(), db.payslips.len());
    }

    #[test]
    fn closed_books_refuse_postings_and_only_admins_reopen() {
        let mut db = Database::demo("2026-12-13");
        let run = |db: &mut Database, user: &str, cmd| db.execute(Envelope { user: user.into(), now: "2026-12-20T10:00:00".into(), cmd });
        // Drafts in the period block closing.
        let draft = db.invoices.iter().find(|i| i.status == InvoiceStatus::Draft).map(|i| (i.id, i.date.clone()));
        if let Some((id, date)) = draft {
            let err = run(&mut db, "emma", Command::CloseBooks { until: date.clone() }).unwrap_err();
            assert!(err.contains("draft"), "{err}");
            db.get_mut::<Invoice>(id).unwrap().date = "2026-12-13".into();
        }
        for j in db.journal_entries.iter_mut().filter(|j| j.status == DocStatus::Draft) {
            j.date = "2026-12-13".into();
        }
        for b in db.bills.iter_mut().filter(|b| b.status == InvoiceStatus::Draft) {
            b.date = "2026-12-13".into();
        }
        run(&mut db, "emma", Command::CloseBooks { until: "2026-11-30".into() }).unwrap();
        assert!(run(&mut db, "emma", Command::CloseBooks { until: "2026-12-31".into() }).is_err(), "not after today");

        // A payment dated in the closed period is refused; one after it works.
        let inv = db.invoices.iter().find(|i| i.open_amount() > 1.0).unwrap().id;
        let pay = |date: &str| Command::RegisterPayment {
            direction: PaymentDirection::Incoming,
            doc_id: inv,
            amount: 1.0,
            method: "Bank transfer".into(),
            date: date.into(),
            reference: String::new(),
        };
        let err = run(&mut db, "emma", pay("2026-11-15")).unwrap_err();
        assert!(err.contains("closed up to 2026-11-30"), "{err}");
        run(&mut db, "emma", pay("2026-12-01")).unwrap();
        // Settings changes keep the closing date.
        let mut s = db.settings.clone();
        s.books_closed_until.clear();
        run(&mut db, "admin", Command::UpdateSettings { settings: s }).unwrap();
        assert_eq!(db.settings.books_closed_until, "2026-11-30");
        // Reopening needs an administrator.
        let err = run(&mut db, "emma", Command::CloseBooks { until: "2026-10-31".into() }).unwrap_err();
        assert!(err.contains("administrator"), "{err}");
        run(&mut db, "admin", Command::CloseBooks { until: "2026-10-31".into() }).unwrap();
        run(&mut db, "emma", pay("2026-11-15")).unwrap();
    }

    #[test]
    fn undo_restores_the_state_before_a_command() {
        let mut db = Database::demo("2026-12-13");
        let env = |cmd| Envelope { user: "admin".into(), now: "2026-12-13T10:00:00".into(), cmd };
        db.execute(env(Command::RunMrp)).ok();
        let before = serde_json::to_string(&db).unwrap();
        let cid = db.customers[0].id;
        let mut c = db.get_value(EntityKind::Customer, cid).unwrap();
        c["notes"] = Value::String("changed".into());
        let (_, undo) = db.execute_undoable(env(Command::Save { kind: EntityKind::Customer, record: c })).unwrap();
        assert_ne!(serde_json::to_string(&db).unwrap(), before);
        db.undo(undo);
        assert_eq!(serde_json::to_string(&db).unwrap(), before, "a normal command");

        let mut other = Database::demo("2026-12-13");
        other.audit_log.clear();
        let (_, undo) = db.execute_undoable(env(Command::Import { data: Box::new(other) })).unwrap();
        db.undo(undo);
        assert_eq!(serde_json::to_string(&db).unwrap(), before, "a backup import, which replaces the audit log");

        let u = db.users[0].clone();
        let key = u.session_key();
        db.execute(env(Command::SetPassword { user_id: u.id, password: "a-new-password".into() })).unwrap();
        assert_ne!(db.users[0].session_key(), key, "a new password ends sessions");
    }

    #[test]
    fn leave_over_new_year_uses_both_allowances() {
        let mut db = Database::demo("2026-12-13");
        let emp = db.add(Employee {
            first_name: "Nia".into(),
            last_name: "Newyear".into(),
            annual_leave_days: 30.0,
            hire_date: "2020-01-01".into(),
            ..Default::default()
        });
        let leave = |db: &mut Database, start: &str, end: &str, days: f64, status| {
            db.add(LeaveRequest {
                employee_id: Some(emp),
                kind: LeaveKind::Vacation,
                start_date: start.into(),
                end_date: end.into(),
                days,
                status,
                ..Default::default()
            })
        };
        // Tue 29 Dec 2026 – Wed 6 Jan 2027: 3 working days in 2026, 4 in 2027.
        let req = leave(&mut db, "2026-12-29", "2027-01-06", 7.0, Approval::Pending);
        let parts = db.get::<LeaveRequest>(req).unwrap().days_by_year();
        assert_eq!(parts, vec![("2026".to_string(), 3.0), ("2027".to_string(), 4.0)]);
        let half = LeaveRequest { start_date: "2026-12-31".into(), end_date: "2027-01-04".into(), days: 1.0, ..Default::default() };
        assert_eq!(half.days_by_year().iter().map(|p| p.1).sum::<f64>(), 1.0, "parts add up");

        let decide = |db: &mut Database| {
            db.execute(Envelope { user: "admin".into(), now: "2026-12-13T10:00:00".into(), cmd: Command::DecideLeave { id: req, approve: true } })
        };
        leave(&mut db, "2026-03-02", "2026-04-07", 28.0, Approval::Approved);
        let err = decide(&mut db).unwrap_err();
        assert!(err.contains("2 vacation days left in 2026"), "{err}");

        db.get_mut::<LeaveRequest>(db.leave_requests.last().unwrap().id).unwrap().days = 27.0;
        decide(&mut db).unwrap();
        assert_eq!(db.leave_taken(emp, "2026"), 30.0);
        assert_eq!(db.leave_taken(emp, "2027"), 4.0);
    }

    #[test]
    fn payroll_prorates_joiners_and_pays_leavers_until_exit() {
        let mut db = Database::demo("2026-12-13");
        db.payslips.clear();
        let joiner = db.add(Employee {
            first_name: "June".into(),
            last_name: "Joiner".into(),
            salary: 36_000.0,
            hire_date: "2027-01-31".into(),
            ..Default::default()
        });
        let leaver = db.add(Employee {
            first_name: "Lee".into(),
            last_name: "Leaver".into(),
            salary: 36_000.0,
            hire_date: "2020-01-01".into(),
            exit_date: "2027-01-15".into(),
            status: EmployeeStatus::Terminated,
            ..Default::default()
        });
        db.execute(env(Command::RunPayroll { period: "2027-01".into() })).unwrap();
        let gross = |id: Id| db.payslips.iter().find(|p| p.employee_id == Some(id)).map(|p| p.gross);
        assert_eq!(gross(joiner), Some(round2(3000.0 / 31.0)), "one day of January");
        assert_eq!(gross(leaver), Some(round2(3000.0 * 15.0 / 31.0)), "paid until the exit date");
        db.execute(env(Command::RunPayroll { period: "2027-02".into() })).unwrap();
        assert!(db.payslips.iter().all(|p| !(p.period == "2027-02" && p.employee_id == Some(leaver))));
    }

    #[test]
    fn lost_opportunity_cancels_and_blocks_its_quote() {
        let mut db = Database::demo("2026-12-13");
        let q = db.sales_orders.iter().find(|q| q.status == OrderStatus::Quotation && q.opportunity_id.is_some()).cloned();
        let Some(q) = q else { return };
        let opp = q.opportunity_id.unwrap();
        // Confirming is refused while the deal is lost …
        if let Some(o) = db.get_mut::<Opportunity>(opp) {
            o.stage = OppStage::ClosedLost;
        }
        assert!(db.execute(env(Command::ConfirmSalesOrder { id: q.id })).is_err());
        // … and marking it lost cancels its open quotes.
        if let Some(o) = db.get_mut::<Opportunity>(opp) {
            o.stage = OppStage::Negotiation;
        }
        db.execute(env(Command::SetStage { kind: EntityKind::Opportunity, id: opp, stage: "ClosedLost".into() })).unwrap();
        assert_eq!(db.get::<SalesOrder>(q.id).unwrap().status, OrderStatus::Cancelled);
    }

    #[test]
    fn ids_are_never_reused() {
        let mut db = Database::demo("2026-12-13");
        let last = db.candidates.iter().map(|c| c.id).max().unwrap();
        db.candidates.retain(|c| c.id != last);
        let id = db.add(Candidate { first_name: "New".into(), ..Default::default() });
        assert!(id > last);
    }
}
