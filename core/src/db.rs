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

use crate::files::NewFile;
use crate::hiring::Application;
use crate::import::{ImportKind, ImportReport, ImportRequest};
use crate::model::*;
use crate::records::{with_type, Hooks, Record};
use crate::store::kinds;
use crate::table::{position, Before, Journal, Was};
pub use crate::table::Table;
use crate::util::*;
use crate::money::SumExact;

/// The version of the data format, stored in every data file and backup.
/// Files from a newer version are refused. Older data is not upgraded yet
/// (nobody runs an older version); when the format changes once JERP is in
/// use, raise this and upgrade older data in [`Database::from_value`].
pub const SCHEMA_VERSION: u32 = 7;

/// The newest audit entries kept in memory (and on screen).
pub const AUDIT_KEPT: usize = 5000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Database {
    pub schema_version: u32,
    pub settings: Settings,
    /// Last id handed out per record type, so ids of deleted records are never reused.
    pub next_ids: std::collections::BTreeMap<String, Id>,
    pub users: Table<User>,
    pub audit_log: Vec<AuditEntry>,
    /// What the workflow rules did: their log, their notices and the dates
    /// they acted on (see [`crate::workflows::WorkflowState`]). Stored on its
    /// own, apart from the settings.
    pub workflow_state: crate::workflows::WorkflowState,
    /// Anonymizations of the command being run, for the store (see
    /// [`crate::automation::AuditScrub`]); never saved.
    #[serde(skip)]
    pub(crate) audit_scrubs: Vec<crate::automation::AuditScrub>,
    /// The audit entries those changed, as they were.
    #[serde(skip)]
    pub(crate) audit_unscrubbed: Vec<AuditEntry>,
    /// E-mails the workflow rules of the command being run wrote, for a
    /// company server to send once it is saved (see
    /// [`crate::workflows`]); never saved.
    #[serde(skip)]
    pub(crate) rule_mail: Vec<crate::workflows::RuleMail>,
    // finance
    pub accounts: Table<Account>,
    pub cost_centers: Table<CostCenter>,
    pub journal_entries: Table<JournalEntry>,
    pub invoices: Table<Invoice>,
    pub bills: Table<Bill>,
    pub payments: Table<Payment>,
    pub bank_transactions: Table<BankTransaction>,
    pub budgets: Table<Budget>,
    pub assets: Table<Asset>,
    // sales & purchasing
    pub customers: Table<Customer>,
    pub sales_orders: Table<SalesOrder>,
    pub vendors: Table<Vendor>,
    pub purchase_orders: Table<PurchaseOrder>,
    pub requisitions: Table<Requisition>,
    /// Requests for quotation and the vendors' quotes (see [`crate::rfq`]).
    pub rfqs: Table<crate::rfq::Rfq>,
    pub vendor_quotes: Table<crate::rfq::VendorQuote>,
    pub price_lists: Table<PriceList>,
    pub return_orders: Table<ReturnOrder>,
    pub contracts: Table<Contract>,
    pub quotas: Table<Quota>,
    // inventory & manufacturing
    pub products: Table<Product>,
    pub warehouses: Table<Warehouse>,
    pub stock_moves: Table<StockMove>,
    pub transfers: Table<Transfer>,
    pub deliveries: Table<Delivery>,
    pub receipts: Table<Receipt>,
    pub stock_counts: Table<StockCount>,
    pub vendor_prices: Table<VendorPrice>,
    pub boms: Table<Bom>,
    pub work_orders: Table<WorkOrder>,
    pub inspections: Table<Inspection>,
    pub equipment: Table<Equipment>,
    pub maintenance_orders: Table<MaintenanceOrder>,
    /// Work centers and routings (see [`crate::production`]).
    pub work_centers: Table<crate::production::WorkCenter>,
    pub routings: Table<crate::production::Routing>,
    // people
    pub departments: Table<Department>,
    pub employees: Table<Employee>,
    pub leave_requests: Table<LeaveRequest>,
    pub expense_claims: Table<ExpenseClaim>,
    pub payslips: Table<Payslip>,
    pub payroll_rules: Table<PayrollRules>,
    pub pay_items: Table<PayItem>,
    pub reviews: Table<Review>,
    /// Dated terms of employment (salary, job, hours, contract).
    pub employments: Table<Employment>,
    /// The company's own days off (public holidays come from templates).
    pub holidays: Table<Holiday>,
    pub attendance: Table<Attendance>,
    pub trainings: Table<Training>,
    pub terminations: Table<Termination>,
    pub jobs: Table<Job>,
    pub candidates: Table<Candidate>,
    pub interviews: Table<Interview>,
    pub offers: Table<Offer>,
    pub email_templates: Table<EmailTemplate>,
    // CRM & service
    pub leads: Table<Lead>,
    pub contacts: Table<Contact>,
    pub opportunities: Table<Opportunity>,
    pub activities: Table<Activity>,
    pub cases: Table<Case>,
    pub campaigns: Table<Campaign>,
    pub articles: Table<Article>,
    pub comments: Table<Comment>,
    /// What describes the documents attached to records (their contents are
    /// stored apart: see [`crate::files`]).
    pub attachments: Table<Attachment>,
    // projects
    pub projects: Table<Project>,
    pub tasks: Table<Task>,
    pub time_entries: Table<TimeEntry>,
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
    /// [`Command::ImportRecords`]: what it did (or, in a dry run, would do) row by row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<ImportReport>,
}

impl Outcome {
    pub fn new(message: impl Into<String>, entity: Option<EntityKind>, id: Option<Id>) -> Self {
        Outcome { message: message.into(), entity, id, import: None }
    }
}

/// What the backend returns after a command: the result and the new state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecResult {
    pub outcome: Outcome,
    pub db: Database,
}

// Commands are few and short-lived, so the size gap between them is harmless.
#[allow(clippy::large_enum_variant)]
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
    // deliveries, receipts and stock
    /// Prepare a delivery note of what is left to deliver on a sales order.
    CreateDelivery { id: Id },
    /// Ship a prepared delivery: stock out, cost of goods sold booked.
    ShipDelivery { id: Id },
    /// Prepare a goods receipt of what is left to receive on a purchase order.
    CreateReceipt { id: Id },
    /// Book a prepared goods receipt (or a prepared return to the vendor).
    ValidateReceipt { id: Id },
    /// Prepare a return to the vendor of goods of a goods receipt.
    ReturnToVendor { id: Id },
    /// Take back a goods receipt nothing of which has been billed.
    ReverseReceipt { id: Id },
    /// A draft bill of what was received on a purchase order (or one
    /// receipt of it) and not billed yet.
    DraftVendorBill {
        id: Id,
        #[serde(default)]
        receipt_id: Option<Id>,
    },
    /// Approve prices of a draft bill that differ from its order by more
    /// than the company's tolerance.
    ApproveBillVariance { id: Id },
    /// Post the differences of a stock count.
    PostCount { id: Id },
    /// A scanned barcode (or SKU) on a delivery, receipt or stock count:
    /// adds `quantity` of the product to it.
    ScanItem {
        kind: EntityKind,
        id: Id,
        #[serde(default)]
        code: String,
        quantity: f64,
    },
    /// Material planning for one warehouse.
    RunMrpFor { warehouse_id: Id },
    // finance
    PostInvoice { id: Id },
    PostBill { id: Id },
    /// Use what is left of a vendor credit note: against the vendor's open
    /// bills, or (`refund`) as paid back by the vendor into bank account
    /// `bank` (empty: the default one, or of a credit note in another
    /// currency the first account in that currency).
    SettleVendorCredit {
        id: Id,
        #[serde(default)]
        refund: bool,
        #[serde(default)]
        bank: String,
    },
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
    /// A draft request for quotation of approved purchase requests (see [`crate::rfq`]).
    RequestQuotes {
        #[serde(default)]
        ids: Vec<Id>,
    },
    /// Send a request for quotation to the vendors it did not go to yet.
    SendRfq { id: Id },
    /// Give lines of a request for quotation to quotes: draft purchase
    /// orders, one per vendor; with `update_prices` the vendor prices too.
    AwardRfq {
        id: Id,
        #[serde(default)]
        awards: Vec<crate::rfq::RfqAward>,
        #[serde(default)]
        update_prices: bool,
    },
    // planning, quality & maintenance
    RunMrp,
    PlanMaintenance { days: u32 },
    CompleteMaintenance { id: Id },
    // projects
    InvoiceProject { id: Id },
    /// Approve hours, or return them to the employee (also approved ones that
    /// are not invoiced yet).
    DecideTime { id: Id, approve: bool },
    /// Approve all hours waiting on a project: `hours` in total, as the user
    /// saw them (if they changed since, it is refused).
    ApproveProjectTime { id: Id, hours: f64 },
    // recruiting
    RejectCandidate { id: Id, reason: String },
    SubmitOffer { id: Id },
    DecideOffer { id: Id, approve: bool },
    /// Take an approved or sent offer back to draft, to change it.
    ReviseOffer { id: Id },
    SendOffer { id: Id },
    RespondOffer { id: Id, accept: bool },
    EmailCandidate { id: Id, subject: String, body: String },
    AnonymizeCandidate { id: Id },
    PurgeCandidates { months: u32 },
    /// The interviewer's scorecard, recommendation and notes: completes the
    /// interview. Also for interviewers without access to recruiting.
    RecordFeedback {
        id: Id,
        #[serde(default)]
        ratings: Vec<CriterionScore>,
        #[serde(default)]
        recommendation: Recommendation,
        #[serde(default)]
        feedback: String,
        /// The overall score when no criterion is rated (0–5).
        #[serde(default)]
        score: u32,
    },
    // inventory
    /// Send the goods of a transfer on their way (two-step transfers): they
    /// leave the source warehouse and are in transit.
    ShipTransfer { id: Id },
    /// Move the goods of a draft transfer at once (one-step transfers), or
    /// receive those in transit into the destination warehouse.
    CompleteTransfer { id: Id },
    /// Take a transfer back: a done one by a counter-transfer, one in transit
    /// by returning the goods to the source warehouse.
    ReverseTransfer { id: Id },
    // manufacturing
    StartWorkOrder { id: Id },
    /// Complete a work order. One made by a routing whose operations were
    /// never reported is confirmed all at standard times only with
    /// `at_standard` (the screen asks first).
    CompleteWorkOrder {
        id: Id,
        #[serde(default)]
        at_standard: bool,
    },
    // people
    DecideLeave { id: Id, approve: bool },
    DecideExpense { id: Id, approve: bool },
    /// Pay approved expense claims out from the bank (none named: all that
    /// are waiting), on `date` (empty: today).
    PayExpenses {
        #[serde(default)]
        ids: Vec<Id>,
        #[serde(default)]
        date: String,
    },
    RunPayroll { period: String },
    /// The results of the payroll provider: a table with a header line.
    ImportPayroll {
        period: String,
        csv: String,
        /// The employees who are not in the file are not paid this month.
        #[serde(default)]
        partial: bool,
    },
    PayPayroll { period: String },
    /// Take back a payroll that has not been paid.
    UndoPayroll { period: String },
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
        /// The CV, a cover letter, certificates: their contents travel next
        /// to the command and are checked by the backend that receives them.
        #[serde(default)]
        documents: Vec<NewFile>,
        /// Gross per year (0: not stated).
        #[serde(default)]
        expected_salary: f64,
        #[serde(default)]
        notice_period: String,
        /// `YYYY-MM-DD`, or empty.
        #[serde(default)]
        available_from: String,
    },
    /// Attach a document to a record (its contents travel next to the command).
    Attach { kind: EntityKind, id: Id, file: NewFile },
    /// E-mail a document (a quote, order confirmation, invoice, credit note,
    /// payment reminder or purchase order) with its printable page attached.
    /// The record gets a note of it; a company server sends the e-mail.
    SendDocument {
        #[serde(default)]
        doc: crate::automation::DocMail,
        id: Id,
        #[serde(default)]
        to: String,
        #[serde(default)]
        cc: String,
        #[serde(default)]
        subject: String,
        #[serde(default)]
        body: String,
        /// The printable page of the document (HTML), sent as the attachment.
        #[serde(default)]
        attachment: String,
    },
    /// The signed-in user's choice of notifications.
    SetNotifyPrefs {
        #[serde(default)]
        prefs: crate::automation::NotifyPrefs,
    },
    /// The signed-in user's own preferences: theme, row density, date
    /// format and start page (see [`crate::prefs`]).
    SetPrefs {
        #[serde(default)]
        prefs: crate::prefs::UserPrefs,
    },
    /// Merge a duplicate customer, vendor, contact or lead (`other`) into
    /// `keep`: everything that refers to it moves over and it is removed.
    /// `fill_empty`: empty fields of `keep` take the values of `other`.
    MergeRecords {
        kind: EntityKind,
        keep: Id,
        other: Id,
        #[serde(default)]
        fill_empty: bool,
    },
    /// A new version of a quotation; the old one is kept as superseded.
    ReviseQuote { id: Id },
    /// Quotations whose validity ended before `date` (empty: today) expire.
    ExpireQuotes {
        #[serde(default)]
        date: String,
    },
    /// Remove the personal data of a contact or lead (the right to be
    /// forgotten); documents of the books are kept.
    AnonymizePerson { kind: EntityKind, id: Id },
    /// Anonymize contacts and leads nothing was done with for `months`.
    PurgePersonalData { months: u32 },
    /// Records or opening balances from a previous system: a table read with
    /// [`crate::import::read_csv`]. A dry run checks every row and changes
    /// nothing; otherwise all rows are imported, or none when one is wrong.
    ImportRecords {
        kind: ImportKind,
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
        #[serde(default)]
        decimal_comma: bool,
        /// Opening stock and opening balances: the date they are booked on
        /// (empty: today).
        #[serde(default)]
        date: String,
        #[serde(default)]
        dry_run: bool,
    },
    /// Banking, payment terms, dunning, year-end and fixed assets (see
    /// [`crate::accounting::FinanceAction`]).
    Finance { action: crate::accounting::FinanceAction },
    /// The customer portal: inviting contacts, switching their accounts,
    /// showing quotations there, and what customers do in it (see
    /// [`crate::portal::PortalAction`]).
    Portal { action: crate::portal::PortalAction },
    /// The supplier portal: inviting vendors' contacts, switching their
    /// accounts, deciding about proposed delivery dates, and what vendors do
    /// in it (see [`crate::supplier_portal::SupplierAction`]).
    SupplierPortal { action: crate::supplier_portal::SupplierAction },
    /// Operations of work orders on the shop floor and production planning
    /// (see [`crate::production::ProductionAction`]).
    Production { action: crate::production::ProductionAction },
    /// Warehouse mode on handheld scanners: receiving, putting away,
    /// picking, packing, shipping, transfers, counts and returns (see
    /// [`crate::scanning::WarehouseAction`]).
    Warehouse { action: crate::scanning::WarehouseAction },
    /// Run the workflow rules that wait for a date (a date field coming up
    /// or passed) for `date` (empty: today). The daily job of a company
    /// server; administrators can run it any time (see [`crate::workflows`]).
    RunDateRules {
        #[serde(default)]
        date: String,
    },
    // admin
    SetPassword { user_id: Id, password: String },
    UpdateSettings { settings: Settings },
    /// Load the demo company again. `confirm`: as for [`Command::ClearAll`].
    ResetDemo {
        #[serde(default)]
        confirm: String,
    },
    /// Start fresh. `confirm`: the company name, typed by the administrator
    /// when the books hold postings (see [`Database::confirm_replacing`]).
    ClearAll {
        #[serde(default)]
        confirm: String,
    },
    /// A backup (one from a newer version is refused). `confirm`: as for
    /// [`Command::ClearAll`].
    Import {
        #[serde(deserialize_with = "checked_backup")]
        data: Box<Database>,
        #[serde(default)]
        confirm: String,
    },
}

/// Read the backup in [`Command::Import`] through [`Database::from_value`], so
/// a backup from a newer version is refused whoever sends it.
fn checked_backup<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Box<Database>, D::Error> {
    Database::from_value(Value::deserialize(d)?).map(Box::new).map_err(serde::de::Error::custom)
}

/// How to take back a command, from [`Database::execute_undoable`].
pub struct Undo {
    before: Before,
    /// The newest audit entry before the command: newer ones are taken back.
    audit_last: Id,
    /// Old entries the command's own entry pushed out of the kept log.
    audit_dropped: Vec<AuditEntry>,
    replaced_log: Option<Vec<AuditEntry>>,
}

impl Undo {
    /// The data before the command, without its audit log (for
    /// [`crate::store::Snapshot::diff_since`]).
    pub fn before(&self) -> &Before {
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
            C::CreateDelivery { id } => (K::SalesOrder, *id),
            C::ShipDelivery { id } => (K::Delivery, *id),
            C::CreateReceipt { id } | C::DraftVendorBill { id, .. } => (K::PurchaseOrder, *id),
            C::ValidateReceipt { id } | C::ReturnToVendor { id } | C::ReverseReceipt { id } => (K::Receipt, *id),
            C::ApproveBillVariance { id } => (K::Bill, *id),
            C::PostCount { id } => (K::StockCount, *id),
            C::ScanItem { kind, id, .. } => (*kind, *id),
            C::PostInvoice { id } | C::RemindInvoice { id } => (K::Invoice, *id),
            C::PostBill { id } | C::SettleVendorCredit { id, .. } => (K::Bill, *id),
            C::PostJournal { id } => (K::JournalEntry, *id),
            C::RegisterPayment { direction: PaymentDirection::Incoming, doc_id, .. } => (K::Invoice, *doc_id),
            C::RegisterPayment { direction: PaymentDirection::Outgoing, doc_id, .. } => (K::Bill, *doc_id),
            C::MatchBank { id, .. } | C::BookBank { id, .. } | C::UnmatchBank { id } => (K::BankTransaction, *id),
            C::ReceiveReturn { id } | C::CreditReturn { id } | C::RefundReturn { id } => (K::ReturnOrder, *id),
            C::RenewContract { id } => (K::Contract, *id),
            C::SubmitRequisition { id } | C::DecideRequisition { id, .. } | C::OrderRequisition { id } => (K::Requisition, *id),
            C::SendRfq { id } | C::AwardRfq { id, .. } => (K::Rfq, *id),
            C::CompleteMaintenance { id } => (K::MaintenanceOrder, *id),
            C::InvoiceProject { id } | C::ApproveProjectTime { id, .. } => (K::Project, *id),
            C::DecideTime { id, .. } => (K::TimeEntry, *id),
            C::MergeRecords { kind, keep, .. } => (*kind, *keep),
            C::AnonymizePerson { kind, id } => (*kind, *id),
            C::ReviseQuote { id } => (K::SalesOrder, *id),
            C::RejectCandidate { id, .. }
            | C::EmailCandidate { id, .. }
            | C::AnonymizeCandidate { id }
            | C::HireCandidate { id } => (K::Candidate, *id),
            C::RecordFeedback { id, .. } => (K::Interview, *id),
            C::SubmitOffer { id } | C::DecideOffer { id, .. } | C::ReviseOffer { id } | C::SendOffer { id } | C::RespondOffer { id, .. } => (K::Offer, *id),
            C::StartWorkOrder { id } | C::CompleteWorkOrder { id, .. } => (K::WorkOrder, *id),
            C::ShipTransfer { id } | C::CompleteTransfer { id } | C::ReverseTransfer { id } => (K::Transfer, *id),
            C::DecideLeave { id, .. } => (K::LeaveRequest, *id),
            C::DecideExpense { id, .. } => (K::ExpenseClaim, *id),
            C::SetPassword { user_id, .. } => (K::User, *user_id),
            C::Finance { action } => return action.target(),
            C::Portal { action } => return action.target(),
            C::SupplierPortal { action } => return action.target(),
            C::Production { action } => return action.target(),
            C::Warehouse { action } => return action.target(),
            C::RunDepreciation { .. }
            | C::CloseBooks { .. }
            | C::ImportBank { .. }
            | C::AutoReconcile
            | C::BillContracts { .. }
            | C::RunMrp
            | C::RunMrpFor { .. }
            // A new request for quotation; the purchase requests stay as they are.
            | C::RequestQuotes { .. }
            | C::PlanMaintenance { .. }
            | C::PurgeCandidates { .. }
            | C::ExpireQuotes { .. }
            | C::PurgePersonalData { .. }
            | C::RunPayroll { .. }
            | C::ImportPayroll { .. }
            | C::PayPayroll { .. }
            | C::UndoPayroll { .. }
            | C::Apply { .. }
            // A document does not change its record: no conflict with a colleague's edit.
            | C::Attach { .. }
            // An e-mail and a person's own preferences change no record anyone edits.
            | C::SendDocument { .. }
            | C::SetNotifyPrefs { .. }
            | C::SetPrefs { .. }
            | C::ImportRecords { .. }
            | C::RunDateRules { .. }
            | C::UpdateSettings { .. }
            | C::ResetDemo { .. }
            | C::PayExpenses { .. }
            | C::ClearAll { .. }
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
            C::CreateDelivery { .. } => "Prepare delivery".into(),
            C::ShipDelivery { .. } => "Ship delivery".into(),
            C::CreateReceipt { .. } => "Prepare goods receipt".into(),
            C::ValidateReceipt { .. } => "Validate goods receipt".into(),
            C::ReturnToVendor { .. } => "Return to vendor".into(),
            C::ReverseReceipt { .. } => "Reverse goods receipt".into(),
            C::DraftVendorBill { .. } => "Enter vendor bill".into(),
            C::ApproveBillVariance { .. } => "Approve price difference".into(),
            C::PostCount { .. } => "Post stock count".into(),
            C::ScanItem { .. } => "Scan item".into(),
            C::RunMrpFor { .. } => "Run material planning for a warehouse".into(),
            C::PostInvoice { .. } => "Post invoice".into(),
            C::PostBill { .. } => "Post bill".into(),
            C::SettleVendorCredit { refund: false, .. } => "Use vendor credit".into(),
            C::SettleVendorCredit { refund: true, .. } => "Vendor refund received".into(),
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
            C::RequestQuotes { .. } => "Request quotations".into(),
            C::SendRfq { .. } => "Send request for quotation".into(),
            C::AwardRfq { .. } => "Award request for quotation".into(),
            C::RunMrp => "Run material planning".into(),
            C::PlanMaintenance { .. } => "Plan maintenance".into(),
            C::CompleteMaintenance { .. } => "Complete maintenance".into(),
            C::InvoiceProject { .. } => "Invoice project time".into(),
            C::DecideTime { approve, .. } => (if *approve { "Approve hours" } else { "Return hours" }).into(),
            C::ApproveProjectTime { .. } => "Approve project hours".into(),
            C::RejectCandidate { .. } => "Disqualify candidate".into(),
            C::SubmitOffer { .. } => "Submit offer".into(),
            C::DecideOffer { approve, .. } => (if *approve { "Approve offer" } else { "Return offer" }).into(),
            C::ReviseOffer { .. } => "Change offer".into(),
            C::SendOffer { .. } => "Send offer".into(),
            C::RespondOffer { accept, .. } => (if *accept { "Offer accepted" } else { "Offer declined" }).into(),
            C::EmailCandidate { .. } => "E-mail candidate".into(),
            C::AnonymizeCandidate { .. } => "Anonymize candidate".into(),
            C::PurgeCandidates { .. } => "Anonymize old candidates".into(),
            C::RecordFeedback { .. } => "Record interview feedback".into(),
            C::ShipTransfer { .. } => "Ship transfer".into(),
            C::CompleteTransfer { .. } => "Complete transfer".into(),
            C::ReverseTransfer { .. } => "Reverse transfer".into(),
            C::StartWorkOrder { .. } => "Start work order".into(),
            C::CompleteWorkOrder { .. } => "Complete work order".into(),
            C::DecideLeave { approve, .. } => (if *approve { "Approve leave" } else { "Reject leave" }).into(),
            C::DecideExpense { approve, .. } => (if *approve { "Approve expense" } else { "Reject expense" }).into(),
            C::PayExpenses { .. } => "Pay expense claims".into(),
            C::RunPayroll { .. } => "Run payroll".into(),
            C::ImportPayroll { .. } => "Import payroll".into(),
            C::PayPayroll { .. } => "Pay salaries".into(),
            C::UndoPayroll { .. } => "Undo payroll".into(),
            C::HireCandidate { .. } => "Hire candidate".into(),
            C::Apply { .. } => "Job application".into(),
            C::Attach { .. } => "Attach document".into(),
            C::SendDocument { doc, .. } => format!("E-mail {}", doc.label().to_lowercase()),
            C::SetNotifyPrefs { .. } => "Change notifications".into(),
            C::SetPrefs { .. } => "Change preferences".into(),
            C::MergeRecords { kind, .. } => format!("Merge {}", crate::schema::meta(*kind).plural.to_lowercase()),
            C::ReviseQuote { .. } => "Revise quotation".into(),
            C::ExpireQuotes { .. } => "Expire quotations".into(),
            C::AnonymizePerson { kind, .. } => format!("Anonymize {}", crate::schema::meta(*kind).singular.to_lowercase()),
            C::PurgePersonalData { .. } => "Remove old personal data".into(),
            C::ImportRecords { kind, dry_run: true, .. } => format!("Check {} to import", kind.label().to_lowercase()),
            C::ImportRecords { kind, .. } => format!("Import {}", kind.label().to_lowercase()),
            C::SetPassword { .. } => "Set password".into(),
            C::Finance { action } => action.label(),
            C::Portal { action } => action.label(),
            C::SupplierPortal { action } => action.label(),
            C::Production { action } => action.label(),
            C::Warehouse { action } => action.label(),
            C::UpdateSettings { .. } => "Update settings".into(),
            C::RunDateRules { .. } => "Run date rules".into(),
            C::ResetDemo { .. } => "Reset demo data".into(),
            C::ClearAll { .. } => "Clear all data".into(),
            C::Import { .. } => "Import backup".into(),
        }
    }

    /// The request this command decides about, and whether it approves it.
    fn decision(&self) -> Option<(EntityKind, Id, bool)> {
        match self {
            Command::DecideLeave { id, approve } => Some((EntityKind::LeaveRequest, *id, *approve)),
            Command::DecideExpense { id, approve } => Some((EntityKind::ExpenseClaim, *id, *approve)),
            Command::DecideRequisition { id, approve } => Some((EntityKind::Requisition, *id, *approve)),
            Command::DecideOffer { id, approve } => Some((EntityKind::Offer, *id, *approve)),
            Command::DecideTime { id, approve } => Some((EntityKind::TimeEntry, *id, *approve)),
            _ => None,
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
            C::CreateDelivery { .. } | C::ShipDelivery { .. } | C::PostCount { .. } => Module::Inventory,
            C::CreateReceipt { .. }
            | C::ValidateReceipt { .. }
            | C::ReturnToVendor { .. }
            | C::ReverseReceipt { .. }
            | C::DraftVendorBill { .. } => Module::Purchasing,
            C::ApproveBillVariance { .. } => Module::Finance,
            C::ScanItem { kind, .. } => kind.module(),
            C::RunMrpFor { .. } => Module::Manufacturing,
            C::PostInvoice { .. }
            | C::PostBill { .. }
            | C::SettleVendorCredit { .. }
            | C::PostJournal { .. }
            | C::RegisterPayment { .. }
            | C::PayExpenses { .. } => {
                Module::Finance
            }
            C::RunDepreciation { .. } => Module::Assets,
            C::Finance { action } => action.module(),
            // Checked in `authorize_portal` (customers' own actions have none).
            C::Portal { action } => return action.module(),
            // Checked in `authorize_supplier` (vendors' own actions have none).
            C::SupplierPortal { action } => return action.module(),
            C::Production { .. } => Module::Manufacturing,
            C::Warehouse { action } => action.module(),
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
            C::RequestQuotes { .. } | C::SendRfq { .. } | C::AwardRfq { .. } => Module::Purchasing,
            C::RunMrp | C::PlanMaintenance { .. } | C::CompleteMaintenance { .. } => Module::Manufacturing,
            C::InvoiceProject { .. } | C::DecideTime { .. } | C::ApproveProjectTime { .. } => Module::Projects,
            C::StartWorkOrder { .. } | C::CompleteWorkOrder { .. } => Module::Manufacturing,
            C::ShipTransfer { .. } | C::CompleteTransfer { .. } | C::ReverseTransfer { .. } => Module::Inventory,
            C::DecideLeave { .. } | C::DecideExpense { .. } => Module::Hr,
            C::RunPayroll { .. } | C::ImportPayroll { .. } | C::PayPayroll { .. } | C::UndoPayroll { .. } => Module::Payroll,
            C::HireCandidate { .. }
            | C::RejectCandidate { .. }
            | C::SubmitOffer { .. }
            | C::DecideOffer { .. }
            | C::ReviseOffer { .. }
            | C::SendOffer { .. }
            | C::RespondOffer { .. }
            | C::EmailCandidate { .. }
            | C::AnonymizeCandidate { .. }
            | C::PurgeCandidates { .. } => Module::Recruiting,
            C::UpdateSettings { .. } | C::ResetDemo { .. } | C::ClearAll { .. } | C::Import { .. } | C::RunDateRules { .. } => Module::Admin,
            C::Attach { kind, .. } => kind.module(),
            C::ImportRecords { kind, .. } => kind.module(),
            // Interviewers without access to recruiting too: see authorize_own.
            C::SendDocument { doc, .. } => doc.module(),
            // Everybody keeps their own notifications.
            C::SetNotifyPrefs { .. } | C::SetPrefs { .. } => return None,
            C::MergeRecords { kind, .. } | C::AnonymizePerson { kind, .. } => kind.module(),
            C::ReviseQuote { .. } | C::ExpireQuotes { .. } => Module::Sales,
            C::PurgePersonalData { .. } => Module::Admin,
            C::SetPassword { .. } | C::Apply { .. } | C::RecordFeedback { .. } => return None,
        })
    }
}

/// Suggested hourly rate of a new project.
const NEW_PROJECT_RATE: f64 = 95.0;

/// A stock quantity to 4 decimals (what [`Database::on_hand`] reports).
fn round_qty(q: f64) -> f64 {
    (q * 10_000.0).round() / 10_000.0
}

/// Does a field of `r` (its lines included) refer to the record?
fn refers_to<T: Record>(r: &T, kind: EntityKind, id: Id) -> bool {
    let mut found = false;
    let v = serde_json::to_value(r).unwrap_or(Value::Null);
    crate::validation::references(&v, &mut |_, k, i| found |= k == kind && i == id);
    found
}

/// What to do with a record that is in use, for the error message.
fn instead_of_deleting(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Employee => ". Set the status to Terminated instead",
        EntityKind::User | EntityKind::Product => ". Untick Active instead",
        EntityKind::Candidate => ". Use Disqualify or Anonymize instead",
        EntityKind::Invoice | EntityKind::Bill | EntityKind::PurchaseOrder => ". Cancel it instead",
        _ => "",
    }
}

impl Database {
    // ───────────────────────── generic access ─────────────────────────

    pub fn get<T: Record>(&self, id: Id) -> Option<&T> {
        position(T::coll(self), id).map(|i| &T::coll(self)[i])
    }

    pub fn get_mut<T: Record>(&mut self, id: Id) -> Option<&mut T> {
        position(T::coll(self), id).map(|i| T::coll_mut(self).at_mut(i))
    }

    /// Put every list in id order and note the highest id in use, so that new
    /// records get an id of their own. Refuses records that share an id (only
    /// one of them could be stored) or have none.
    pub(crate) fn settle_ids(&mut self) -> Result<(), String> {
        for kind in kinds() {
            with_type!(kind, T => {
                if !T::coll(self).windows(2).all(|w| w[0].id() < w[1].id()) {
                    T::coll_mut(self).sort_by_key(|r| r.id());
                }
                let list = T::coll(self);
                let name = crate::schema::meta(kind).singular.to_lowercase();
                if let Some(w) = list.windows(2).find(|w| w[0].id() == w[1].id()) {
                    return Err(format!("The data file is damaged: more than one {name} has the number {}", w[0].id()));
                }
                if list.first().is_some_and(|r| r.id() == 0) {
                    return Err(format!("The data file is damaged: a {name} has no number"));
                }
                if let Some(max) = list.last().map(|r| r.id()) {
                    let last = self.next_ids.entry(format!("{kind:?}")).or_insert(0);
                    *last = (*last).max(max);
                }
            });
        }
        if !self.audit_log.windows(2).all(|w| w[0].id < w[1].id) {
            return Err("The data file is damaged: the audit log is not in order".into());
        }
        Ok(())
    }

    /// Append a record without validation (used by workflows).
    pub fn add<T: Record>(&mut self, mut rec: T) -> Id {
        let key = format!("{:?}", T::KIND);
        // The last id given out is never below an id in use (see `settle_ids`),
        // so the list is only searched before the first one is given out.
        let used = match self.next_ids.contains_key(&key) {
            true => T::coll(self).last().map(|r| r.id()),
            false => T::coll(self).iter().map(|r| r.id()).max(),
        };
        let last = self.next_ids.entry(key).or_insert(0);
        *last = (*last).max(used.unwrap_or(0)) + 1;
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

    /// Delete a record, with its activities and comments. An error can leave
    /// it half done: the command is then taken back as a whole.
    pub(crate) fn delete<T: Record>(&mut self, id: Id) -> Result<String, String> {
        let rec = self.get::<T>(id).ok_or("Record not found")?;
        if rec.locked() {
            return Err("Processed records cannot be deleted. Cancel or reverse them instead.".into());
        }
        let title = rec.title();
        let refused = |reason: String| Err(format!("'{title}' cannot be deleted because {reason}"));
        if let Some(reason) = self.kept_because(T::KIND, id) {
            return refused(reason);
        }
        T::coll_mut(self).retain(|r| r.id() != id);
        self.drop_activities(T::KIND, id);
        self.on_delete_ops(T::KIND, id);
        // Whatever still points to the record now would point to nothing.
        if let Some(users) = self.used_by(T::KIND, id) {
            return refused(format!("it is used by {users}{}", instead_of_deleting(T::KIND)));
        }
        Ok(title)
    }

    /// Why a record must stay although no other record refers to it.
    fn kept_because(&self, kind: EntityKind, id: Id) -> Option<String> {
        match kind {
            EntityKind::Account => {
                let code = &self.get::<Account>(id)?.code;
                crate::seed::ENGINE_ACCOUNTS.contains(&code.as_str()).then(|| "JERP posts to it automatically".into())
            }
            EntityKind::Candidate => self.get::<Candidate>(id)?.employee_id.map(|_| "the candidate has been hired".into()),
            EntityKind::Asset => self
                .get::<Asset>(id)
                .filter(|a| a.depreciated())
                .map(|_| "it has been depreciated and its depreciation is in the books; set it to Disposed instead".into()),
            // Its materials and time are in work in progress (see `production`).
            EntityKind::WorkOrder => self.get::<WorkOrder>(id)?.is_routed().then(|| "it was started on a routing; cancel it instead".into()),
            _ => None,
        }
    }

    /// The records that refer to a record, as text: "2 invoices (INV-0001,
    /// INV-0002) and 1 contract (…)".
    fn used_by(&self, kind: EntityKind, id: Id) -> Option<String> {
        /// Titles listed per kind of record.
        const NAMED: usize = 3;
        let mut parts: Vec<String> = Vec::new();
        for k in kinds() {
            with_type!(k, T => {
                let users: Vec<&T> = T::coll(self).iter().filter(|r| refers_to(*r, kind, id)).collect();
                if !users.is_empty() {
                    let m = crate::schema::meta(k);
                    let mut names = users.iter().take(NAMED).map(|r| r.title()).collect::<Vec<_>>().join(", ");
                    if users.len() > NAMED {
                        names.push_str(", …");
                    }
                    let what = if users.len() == 1 { m.singular } else { m.plural };
                    parts.push(format!("{} {} ({names})", users.len(), what.to_lowercase()));
                }
            });
        }
        let last = parts.pop()?;
        Some(if parts.is_empty() { last } else { format!("{} and {last}", parts.join(", ")) })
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

    /// Fields of a record (`None`: a new one) that `user` cannot change right
    /// now, so that forms can show them as read-only. The checks are in
    /// `records.rs` and [`authorize_own`](Self::authorize_own).
    pub fn fixed_fields(&self, user: &User, kind: EntityKind, id: Option<Id>) -> Vec<&'static str> {
        match (kind, id) {
            (EntityKind::Product, Some(id)) if self.on_hand(id, None) != 0.0 => vec!["cost_price"],
            (EntityKind::Account, Some(id)) if self.kept_because(kind, id).is_some() => vec!["code", "kind"],
            (EntityKind::Asset, Some(id)) if self.get::<Asset>(id).is_some_and(|a| a.depreciated()) => {
                vec!["purchase_date", "cost", "salvage_value", "useful_life_months"]
            }
            (EntityKind::Project, _) => self.fixed_project_fields(user, id),
            // Shown as Absent: the type stays as it is.
            (EntityKind::LeaveRequest, Some(id)) if self.leave_kind_hidden(user, id) => vec!["kind"],
            (EntityKind::Customer, _) if !user.role.can(Module::Finance) => vec!["credit_limit"],
            _ => Vec::new(),
        }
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
            E::StockCount => {
                v["date"] = today.into();
                v["warehouse_id"] = json!(wh);
            }
            E::VendorPrice => v["min_qty"] = 1.0.into(),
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
                v["hourly_rate"] = NEW_PROJECT_RATE.into();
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
            E::Transfer => {
                v["date"] = today.into();
                v["from_warehouse_id"] = json!(wh);
                v["to_warehouse_id"] = json!(self.warehouses.get(1).map(|w| w.id));
                v["lines"] = json!([{"product_id": null, "quantity": 1.0}]);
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
                // A month out of range (a malformed `today`) must not underflow below.
                let month: u32 = today.get(5..7).and_then(|m| m.parse().ok()).filter(|m| (1..=12).contains(m)).unwrap_or(1);
                v["quarter"] = ((month - 1) / 3 + 1).into();
            }
            E::PayrollRules => {
                v["valid_from"] = year_start(today).into();
                v["valid_to"] = format!("{}-12-31", today.get(..4).unwrap_or("2026")).into();
                v["year_start_month"] = 1.into();
                v["lines"] = json!([PayrollRule::default()]);
            }
            E::PayItem => v["start_date"] = today.into(),
            E::Requisition => {
                v["date"] = today.into();
                v["needed_by"] = add_days(today, 14).into();
                v["lines"] = json!([line]);
            }
            E::Inspection => {
                v["date"] = today.into();
                v["sample_size"] = 10.0.into();
            }
            E::Rfq => {
                v["date"] = today.into();
                v["due_date"] = add_days(today, 7).into();
                v["lines"] = json!([{"product_id": null, "description": "", "quantity": 1.0, "unit": "", "needed_on": add_days(today, 14)}]);
                v["vendors"] = json!([{"vendor_id": null}]);
            }
            E::VendorQuote => {
                v["received_on"] = today.into();
                v["valid_until"] = add_days(today, 30).into();
            }
            E::Equipment => {
                v["interval_days"] = 90.into();
                v["last_service"] = today.into();
            }
            E::MaintenanceOrder => v["planned_date"] = add_days(today, 1).into(),
            E::WorkCenter => {
                for day in ["mon", "tue", "wed", "thu", "fri"] {
                    v[day] = 8.0.into();
                }
                v["machines"] = 1.into();
                v["efficiency_pct"] = 100.0.into();
            }
            E::Routing => {
                v["valid_from"] = today.into();
                v["operations"] = json!([{"sequence": 10, "name": "", "work_center_id": null, "setup_minutes": 0.0, "run_minutes": 0.0, "yield_pct": 100.0}]);
            }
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
        self.people_defaults(kind, today, &mut v);
        self.custom_defaults(kind, &mut v);
        v
    }

    // ───────────────────────── loading ─────────────────────────

    /// Read a data file or backup (refused if a newer version made it).
    pub fn from_json(text: &str) -> Result<Database, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("This is not a JERP data file: {e}"))?;
        Database::from_value(v)
    }

    /// Like [`Database::from_json`], from parsed JSON.
    pub fn from_value(mut v: Value) -> Result<Database, String> {
        let version = v.get("schema_version").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        if version > SCHEMA_VERSION {
            return Err("This file was made by a newer version of JERP. Please update the app.".into());
        }
        // No upgrades of older data yet: nobody runs an older version. Once
        // the format changes after JERP is in use, upgrade older data here
        // (by `version`) before and after reading it.
        // What workflow rules did was kept in the settings before it had a place of its own.
        crate::workflows::lift_state(&mut v);
        let mut db: Database = serde_json::from_value(v).map_err(|e| format!("The data file is damaged: {e}"))?;
        db.schema_version = SCHEMA_VERSION;
        db.settle_ids()?;
        Ok(db)
    }

    // ───────────────────────── lookups ─────────────────────────

    /// The account with `code` from the standard chart, added first if this
    /// company's chart (from an imported file) lacks it.
    /// A standard code stands for the account of its role (Company settings →
    /// Finance → Accounts by role), which is added under the company's code.
    pub(crate) fn standard_acct(&mut self, code: &str) -> Result<Id, String> {
        if let Ok(id) = self.acct(code) {
            return Ok(id);
        }
        let mapped = self.mapped_code(code).to_string();
        let mut a = crate::seed::default_accounts()
            .into_iter()
            .find(|a| a.code == code)
            .or_else(|| {
                crate::accounting::ROLES.iter().find(|r| r.standard == code).map(|r| Account {
                    code: code.to_string(),
                    name: r.label.to_string(),
                    kind: r.kind,
                    ..Default::default()
                })
            })
            .ok_or_else(|| format!("Unknown account {code}"))?;
        a.code = mapped;
        Ok(self.add(a))
    }

    /// The account JERP posts to for a standard code: the account of its
    /// role, when the company mapped the role to an account of its own.
    pub fn acct(&self, code: &str) -> Result<Id, String> {
        self.code_acct(self.mapped_code(code))
    }

    /// The account with exactly this code (codes the user entered).
    pub fn code_acct(&self, code: &str) -> Result<Id, String> {
        self.accounts
            .iter()
            .find(|a| a.code == code)
            .map(|a| a.id)
            .ok_or_else(|| format!("Account {code} is missing from the chart of accounts"))
    }

    /// The warehouse a document names, or else the first one.
    pub(crate) fn warehouse_or_first(&self, chosen: Option<Id>) -> Result<Id, String> {
        chosen.or_else(|| self.warehouses.first().map(|w| w.id)).ok_or_else(|| "Create a warehouse first".into())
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
        round_qty(q)
    }

    /// [`on_hand`](Self::on_hand) in all warehouses of every product that has
    /// moves, in one pass over the moves instead of one per product.
    pub(crate) fn on_hand_all(&self) -> std::collections::HashMap<Id, f64> {
        let mut q: std::collections::HashMap<Id, crate::money::Total> = std::collections::HashMap::new();
        for m in &self.stock_moves {
            if let Some(p) = m.product_id {
                q.entry(p).or_default().push(m.quantity);
            }
        }
        q.into_iter().map(|(p, t)| (p, round_qty(t.value()))).collect()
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
        self.run_undoable(env, true)
    }

    /// Like [`execute_undoable`](Self::execute_undoable), for work a company
    /// server does by itself (its daily jobs, a password reset by e-mail): no
    /// user's permissions are checked, and the audit log names `env.user`
    /// (e.g. `system`). Never for commands that come with a request.
    pub fn execute_system(&mut self, env: Envelope) -> Result<(Outcome, Undo), String> {
        self.run_undoable(env, false)
    }

    fn run_undoable(&mut self, env: Envelope, check: bool) -> Result<(Outcome, Undo), String> {
        let ctx = Ctx::new(&env.user, &env.now);
        // Anonymizations of an earlier command are stored by now.
        self.audit_scrubs.clear();
        self.audit_unscrubbed.clear();
        self.rule_mail.clear();
        // Nobody uses a switched-off add-on, nor the server by itself (see `addons`).
        let module = match &env.cmd {
            // Applying on the careers page, and interview feedback.
            Command::Apply { .. } | Command::RecordFeedback { .. } => Some(Module::Recruiting),
            cmd => cmd.module(),
        };
        if let Some(m) = module {
            self.check_module_on(m)?;
        }
        if check {
            self.authorize(&ctx, &env.cmd)?;
        }
        let own = check && self.approves_own(&ctx, &env.cmd);
        let label = env.cmd.label();
        let audit_last = self.audit_log.last().map_or(0, |a| a.id);
        // Replacing the whole data set (an admin action, audited and done after
        // a checkpoint on the server) validates the new data as a whole: posted
        // documents may go, as long as what is left is consistent.
        if matches!(env.cmd, Command::Import { .. } | Command::ClearAll { .. } | Command::ResetDemo { .. }) {
            // A backup import replaces the audit log too.
            let replaced_log = matches!(env.cmd, Command::Import { .. }).then(|| self.audit_log.clone());
            // The copy shares the records (see [`Table`]); the audit log is
            // only appended to, so it is kept out.
            let log = std::mem::take(&mut self.audit_log);
            let backup = self.clone();
            self.audit_log = log;
            let result = self.apply(&ctx, env.cmd).and_then(|out| self.validate_changes(&Database::default()).map(|_| out));
            return match result {
                Ok(out) => {
                    let audit_dropped = self.audit(&ctx, label, &out);
                    Ok((out, Undo { before: Before(Was::All(Box::new(backup))), audit_last, audit_dropped, replaced_log }))
                }
                Err(e) => {
                    // An import that was refused leaves the company's own log.
                    let log = std::mem::take(&mut self.audit_log);
                    *self = backup;
                    self.audit_log = replaced_log.unwrap_or(log);
                    Err(e)
                }
            };
        }
        // Every other command changes the data in place: the tables keep a
        // journal of what it changed, to validate, store and take back just
        // that.
        let dry_run = matches!(env.cmd, Command::ImportRecords { dry_run: true, .. });
        // A save notes the fields it changed (old → new) with its audit entry.
        let saved_before = match &env.cmd {
            Command::Save { kind, record } => record
                .get("id")
                .and_then(Value::as_u64)
                .filter(|id| *id != 0)
                .and_then(|id| self.get_value(*kind, id).map(|v| (*kind, id, v))),
            _ => None,
        };
        // Date rules run once the command that asks for them succeeded.
        let date_run = match &env.cmd {
            Command::RunDateRules { date } => crate::workflows::run_day(date, &ctx.today),
            _ => None,
        };
        let journal = Journal::begin(self);
        let result = self.apply(&ctx, env.cmd);
        let journal = journal.finish(self);
        // A dry run only reports what the command would do: nothing stays,
        // and nothing is audited.
        if dry_run {
            let result = result.and_then(|out| self.validate_since(&journal).map(|_| out));
            journal.restore(self);
            self.unscrub_audit();
            let nothing = Journal::begin(self).finish(self);
            let undo = Undo { before: Before(Was::Changed(Box::new(nothing))), audit_last, audit_dropped: Vec::new(), replaced_log: None };
            return result.map(|out| (out, undo));
        }
        // Every write passes central validation, or the command is taken back.
        match result.and_then(|out| self.validate_since(&journal).map(|_| out)) {
            Ok(mut out) => {
                if own {
                    out.message += " (own request)";
                }
                let mut audit_dropped = self.audit(&ctx, label, &out);
                if let Some((kind, id, old)) = saved_before {
                    let changes = self.get_value(kind, id).map(|new| crate::automation::field_changes(&old, &new)).unwrap_or_default();
                    if let Some(entry) = self.audit_log.last_mut() {
                        entry.changes = changes;
                    }
                }
                // The company's workflow rules, as part of the same command:
                // their changes join its journal (a rule that fails is taken
                // back on its own and only noted in the rule log).
                let mut journal = journal;
                audit_dropped.extend(crate::workflows::after_command(self, &ctx, &mut journal, date_run.as_deref(), &mut out));
                Ok((out, Undo { before: Before(Was::Changed(Box::new(journal))), audit_last, audit_dropped, replaced_log: None }))
            }
            Err(e) => {
                journal.restore(self);
                self.unscrub_audit();
                Err(e)
            }
        }
    }

    /// Take back the command that returned `undo` (nothing may have run since).
    pub fn undo(&mut self, undo: Undo) {
        self.unscrub_audit();
        self.rule_mail.clear();
        let mut log = std::mem::take(&mut self.audit_log);
        match undo.before.0 {
            Was::All(before) => *self = *before,
            Was::Changed(journal) => (*journal).restore(self),
        }
        match undo.replaced_log {
            Some(old) => log = old,
            None => {
                // By id, not by length: at the cap the log is as long before as after.
                log.retain(|a| a.id <= undo.audit_last);
                if !undo.audit_dropped.is_empty() {
                    log.splice(0..0, undo.audit_dropped);
                }
            }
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
        if self.access_ended(user, &ctx.today) {
            return Err("Your access ended with your last working day".into());
        }
        // Portal accounts (customers', vendors') may do only what their
        // portal offers, and the portals' commands have rules of their own
        // (see `supplier_portal` and `portal`).
        if let Some(rule) = self.authorize_supplier(user, cmd) {
            return rule;
        }
        if let Some(rule) = self.authorize_portal(user, cmd) {
            return rule;
        }
        match cmd {
            Command::SetPassword { user_id, .. } => {
                if user.role == Role::Admin || user.id == *user_id {
                    Ok(())
                } else {
                    Err("Only administrators can change other users' passwords".into())
                }
            }
            _ if cmd.decision().is_some() => self.check_decision(user, cmd).map(|_| ()),
            Command::ApproveProjectTime { id, .. } if !self.leads_project(user, *id) => {
                Err("Only the project's manager, managers and administrators can approve these hours".into())
            }
            Command::InvoiceProject { id } if user.role.can(Module::Projects) && !self.may_invoice_project(user, *id) => {
                Err("Only finance and the manager of this project can create its invoices".into())
            }
            // Self-service: everybody keeps the contact details of their own
            // employee record (only those change, see `keep_hidden`).
            Command::Save { kind: EntityKind::Employee, record } if !user.role.manages_people() && self.own_details(user, record) => Ok(()),
            // Employees use the HR module for their own time off and expenses,
            // but only managers and HR maintain people records.
            Command::Save { kind: EntityKind::Employee | EntityKind::Department | EntityKind::Review, .. }
            | Command::Delete { kind: EntityKind::Employee | EntityKind::Department | EntityKind::Review, .. }
                if !user.role.manages_people() =>
            {
                Err("Only managers and HR can change employee records".into())
            }
            Command::ImportRecords { kind: ImportKind::Employees, .. } if !user.role.manages_people() => {
                Err("Only managers and HR can change employee records".into())
            }
            Command::Delete { kind: EntityKind::Comment, id }
                if user.role != Role::Admin
                    && self.get::<Comment>(*id).map(|c| c.author != user.username).unwrap_or(false) =>
            {
                Err("You can only delete your own comments".into())
            }
            // Self-service: their own time off, expenses, working time and
            // certificates, whatever their role.
            _ if self.self_serves(user, cmd) => self.authorize_own(user, cmd),
            _ => match cmd.module() {
                Some(m) if !user.role.can(m) => Err(format!(
                    "Your role ({}) has no access to {}",
                    user.role,
                    crate::schema::module_label(m)
                )),
                _ => self.authorize_own(user, cmd),
            },
        }
    }

    /// Who may decide about a request; true when it is the user's own.
    fn check_decision(&self, user: &User, cmd: &Command) -> Result<bool, String> {
        match (cmd.decision(), cmd.module()) {
            (Some(_), Some(m)) if !user.role.can(m) => {
                Err(format!("Your role ({}) has no access to {}", user.role, crate::schema::module_label(m)))
            }
            (Some((kind, id, approve)), _) => self.check_approval(user, kind, id, approve),
            (None, _) => Ok(false),
        }
    }

    /// Does this command approve a request of the user who sends it? (Allowed
    /// by the company settings: the audit log points it out.)
    fn approves_own(&self, ctx: &Ctx, cmd: &Command) -> bool {
        self.user_by_name(&ctx.user).is_some_and(|u| self.check_decision(u, cmd).unwrap_or(false))
    }

    /// Records that belong to one person: everybody may keep their own, only
    /// some roles those of others.
    fn authorize_own(&self, user: &User, cmd: &Command) -> Result<(), String> {
        use EntityKind as E;
        // The record as stored and as sent (one that cannot be read is refused
        // when it is saved).
        fn versions<T: Record>(db: &Database, cmd: &Command) -> Vec<T> {
            let (id, sent) = match cmd {
                Command::Save { record, .. } => (record.get("id").and_then(Value::as_u64), T::deserialize(record).ok()),
                Command::Delete { id, .. } | Command::Cancel { id, .. } | Command::SubmitRequisition { id } => (Some(*id), None),
                _ => (None, None),
            };
            id.and_then(|id| db.get::<T>(id)).cloned().into_iter().chain(sent).collect()
        }
        let me = |employee: Option<Id>| employee.is_some() && employee == user.employee_id;
        // Employment history, leavers, holidays, working time, certificates.
        if let Some(rule) = self.authorize_people(user, cmd) {
            return rule;
        }
        match cmd {
            Command::Save { kind: E::LeaveRequest, .. } | Command::Delete { kind: E::LeaveRequest, .. }
                if !user.role.manages_people() && !versions::<LeaveRequest>(self, cmd).iter().all(|l| me(l.employee_id)) =>
            {
                Err("You can only enter and change your own time off".into())
            }
            Command::Save { kind: E::ExpenseClaim, .. } | Command::Delete { kind: E::ExpenseClaim, .. }
                if !user.role.manages_people() && !versions::<ExpenseClaim>(self, cmd).iter().all(|c| me(c.employee_id)) =>
            {
                Err("You can only enter and change your own expense claims".into())
            }
            // Managers: those of their team (the ones they see).
            Command::Save { kind: E::ExpenseClaim, .. } | Command::Delete { kind: E::ExpenseClaim, .. }
                if !versions::<ExpenseClaim>(self, cmd).iter().all(|c| me(c.employee_id) || self.may_see_expense(user, c)) =>
            {
                Err("Managers can only enter and change the expense claims of their team".into())
            }
            Command::PayPayroll { period } => self.check_pays_salaries(user, period),
            Command::RecordFeedback { id, .. } => match self.get::<Interview>(*id) {
                None => Err("Interview not found".into()),
                Some(_) if self.may_give_feedback(user, *id) => Ok(()),
                Some(_) => Err("Only the interviewer and recruiting can record feedback on this interview".into()),
            },
            // Who may refund at all is checked with the refund.
            Command::RefundReturn { id } if matches!(user.role, Role::Admin | Role::Manager) && !self.may_refund(user, *id) => {
                Err("You issued this credit note, so someone else has to refund it. An administrator can change this in Company settings".into())
            }
            Command::Save { kind: E::TimeEntry, .. } | Command::Delete { kind: E::TimeEntry, .. }
                if !user.role.names_project_managers() && !versions::<TimeEntry>(self, cmd).iter().all(|t| me(t.employee_id)) =>
            {
                Err("You can only enter and change your own hours".into())
            }
            // Approvers too: they could approve a request in another name.
            Command::Save { kind: E::Requisition, record }
                if record.get("id").and_then(Value::as_u64).unwrap_or(0) == 0
                    && versions::<Requisition>(self, cmd).iter().any(|r| r.requested_by.is_some_and(|u| u != user.id)) =>
            {
                Err("You can only enter purchase requests in your own name".into())
            }
            Command::Save { kind: E::Requisition, .. }
            | Command::Delete { kind: E::Requisition, .. }
            | Command::Cancel { kind: E::Requisition, .. }
            | Command::SubmitRequisition { .. }
                if !user.role.can_approve(E::Requisition) =>
            {
                // A new request without a name gets the user's.
                let is_new = matches!(cmd, Command::Save { record, .. } if record.get("id").and_then(Value::as_u64).unwrap_or(0) == 0);
                let mine = |r: &Requisition| r.requested_by == Some(user.id) || (is_new && r.requested_by.is_none());
                match versions::<Requisition>(self, cmd).iter().all(mine) {
                    true => Ok(()),
                    false => Err("You can only enter and change your own purchase requests".into()),
                }
            }
            Command::Save { kind: E::Project, record } => {
                let id = record.get("id").and_then(Value::as_u64).filter(|id| *id != 0);
                let Ok(sent) = Project::deserialize(record) else { return Ok(()) };
                let old = match id {
                    Some(id) => self.get::<Project>(id).cloned().unwrap_or_default(),
                    // The form suggests a rate.
                    None => Project { hourly_rate: if sent.hourly_rate == NEW_PROJECT_RATE { NEW_PROJECT_RATE } else { 0.0 }, ..Default::default() },
                };
                for field in self.fixed_project_fields(user, id) {
                    let (same, what, who) = match field {
                        "manager_id" => (sent.manager_id == old.manager_id, "project manager", "Only managers and administrators"),
                        "budget" => (sent.budget == old.budget, "budget", "Only managers and finance"),
                        "customer_id" => (sent.customer_id == old.customer_id, "customer", "Only the project's manager and finance"),
                        _ => (sent.hourly_rate == old.hourly_rate, "hourly rate", "Only the project's manager and finance"),
                    };
                    if !same {
                        return Err(format!("{who} can change the {what} of a project"));
                    }
                }
                Ok(())
            }
            // Whoever sells does not decide how much credit a customer gets.
            Command::Save { kind: E::Customer, record } if !user.role.can(Module::Finance) => {
                let old = record.get("id").and_then(Value::as_u64).and_then(|id| self.get::<Customer>(id)).map_or(0.0, |c| c.credit_limit);
                match Customer::deserialize(record) {
                    Ok(c) if c.credit_limit != old => Err("Only managers and finance can change a customer's credit limit".into()),
                    _ => Ok(()),
                }
            }
            Command::Save { kind: E::Attachment, .. } => {
                Err("Documents are added by uploading a file and cannot be changed. Delete it and upload it again".into())
            }
            Command::Attach { kind, id, .. } => self.check_attach(user, *kind, *id),
            Command::Delete { kind: E::Attachment, id } => match self.get::<Attachment>(*id) {
                Some(a) if self.may_remove_document(user, a) && self.may_see_document(user, a) => {
                    match self.document_kept_because(a) {
                        Some(why) if !(user.role == Role::Admin && self.settings.admins_delete_posted_documents) => Err(format!(
                            "This document belongs to {why}, so it is kept with the books. An administrator can allow deleting such documents in Company settings"
                        )),
                        _ => Ok(()),
                    }
                }
                Some(_) => Err("You cannot delete this document".into()),
                None => Err("This document no longer exists".into()),
            },
            Command::Save { kind: E::Comment, .. } => {
                let versions = versions::<Comment>(self, cmd);
                let Some(c) = versions.first() else { return Ok(()) };
                // With an id, the first version is the stored one.
                if c.id != 0 && c.author != user.username && user.role != Role::Admin {
                    return Err("You can only edit your own comments".into());
                }
                // Their own records through self-service too (time off, expenses …).
                if !self.sees_record(user, c.record_kind, c.record_id) {
                    return Err(format!("Your role ({}) cannot see the record you comment on", user.role));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Log a command; returns the oldest entries that no longer fit.
    fn audit(&mut self, ctx: &Ctx, action: String, out: &Outcome) -> Vec<AuditEntry> {
        let id = self.audit_log.last().map(|a| a.id).unwrap_or(0) + 1;
        self.audit_log.push(AuditEntry {
            id,
            at: ctx.now.clone(),
            user: ctx.user.clone(),
            action,
            entity: out.entity.map(|k| k.to_string()).unwrap_or_default(),
            entity_id: out.id,
            details: out.message.clone(),
            ..Default::default()
        });
        let len = self.audit_log.len();
        if len > AUDIT_KEPT {
            return self.audit_log.drain(..len - AUDIT_KEPT).collect();
        }
        Vec::new()
    }

    pub(crate) fn apply(&mut self, ctx: &Ctx, cmd: Command) -> Result<Outcome, String> {
        use Command as C;
        match cmd {
            C::Save { kind, mut record } => {
                let is_new = record.get("id").and_then(|v| v.as_u64()).unwrap_or(0) == 0;
                // What the user does not see stays as it is stored.
                if let Some(user) = self.user_by_name(&ctx.user) {
                    self.keep_hidden(user, kind, &mut record);
                }
                // Fields of your own: checked, and kept as stored where the user may not change them.
                crate::custom_fields::check_input(self, self.user_by_name(&ctx.user), kind, &mut record)?;
                // Business dates are stored as plain YYYY-MM-DD (a time of day is dropped).
                normalize_dates(&mut record);
                let before = self.before_save_people(kind, &record);
                let id = with_type!(kind, T => self.save::<T>(record))?;
                if is_new && kind == EntityKind::StockMove {
                    self.post_adjustment(id)?;
                }
                self.after_save(ctx, kind, id);
                self.after_save_ops(ctx, kind, id, is_new);
                self.after_save_hiring(ctx, kind, id, is_new);
                self.after_save_people(ctx, kind, id, is_new, before);
                if is_new && kind == EntityKind::User {
                    return Ok(Outcome::new(
                        "User created. Choose Set password, so that they can sign in",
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
                let employee = self.before_delete_people(kind, id);
                let title = with_type!(kind, T => self.delete::<T>(id))?;
                self.after_delete_people(ctx, employee);
                // The audit log is kept for good, so it never names a candidate
                // (they can be anonymized) or repeats a comment.
                let what = match kind {
                    EntityKind::Candidate => format!("candidate #{id}"),
                    EntityKind::Comment => format!("comment #{id}"),
                    // A file name may name an applicant.
                    EntityKind::Attachment => format!("document #{id}"),
                    _ => title,
                };
                Ok(Outcome::new(format!("Deleted {what}"), Some(kind), Some(id)))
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
            C::CreateDelivery { id } => self.cmd_create_delivery(ctx, id),
            C::ShipDelivery { id } => self.ship_delivery(id),
            C::CreateReceipt { id } => self.cmd_create_receipt(ctx, id),
            C::ValidateReceipt { id } => self.validate_receipt(ctx, id),
            C::ReturnToVendor { id } => self.cmd_return_to_vendor(ctx, id),
            C::ReverseReceipt { id } => self.reverse_receipt(ctx, id),
            C::DraftVendorBill { id, receipt_id } => self.cmd_draft_vendor_bill(ctx, id, receipt_id),
            C::ApproveBillVariance { id } => self.approve_bill_variance(ctx, id),
            C::PostCount { id } => self.post_count(ctx, id),
            C::ScanItem { kind, id, code, quantity } => self.scan_item(kind, id, &code, quantity),
            C::RunMrpFor { warehouse_id } => self.run_mrp_for(ctx, warehouse_id),
            C::PostInvoice { id } => self.post_invoice(id),
            C::PostBill { id } => self.post_bill_checked(id, true),
            C::SettleVendorCredit { id, refund, bank } => self.settle_vendor_credit(ctx, id, refund, &bank),
            C::PostJournal { id } => self.post_journal(id),
            C::RegisterPayment { direction, doc_id, amount, method, date, reference } => {
                self.register_payment(ctx, direction, doc_id, amount, method, date, reference)
            }
            C::RunDepreciation { period } => self.run_depreciation(ctx, &period),
            C::CloseBooks { until } => self.close_books(ctx, &until),
            C::Finance { action } => self.apply_finance(ctx, action),
            C::Portal { action } => self.apply_portal(ctx, action),
            C::SupplierPortal { action } => self.apply_supplier(ctx, action),
            C::Production { action } => self.apply_production(ctx, action),
            C::Warehouse { action } => self.apply_warehouse(ctx, action),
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
            C::RequestQuotes { ids } => self.request_quotes(ctx, &ids),
            C::SendRfq { id } => self.send_rfq(ctx, id),
            C::AwardRfq { id, awards, update_prices } => self.award_rfq(ctx, id, &awards, update_prices),
            C::RunMrp => self.run_mrp(ctx),
            C::PlanMaintenance { days } => self.plan_maintenance(ctx, days),
            C::CompleteMaintenance { id } => self.complete_maintenance(ctx, id),
            C::InvoiceProject { id } => self.invoice_project(ctx, id),
            C::DecideTime { id, approve } => self.decide_time(ctx, id, approve),
            C::ApproveProjectTime { id, hours } => self.approve_project_time(ctx, id, hours),
            C::RejectCandidate { id, reason } => self.reject_candidate(ctx, id, &reason),
            C::SubmitOffer { id } => self.submit_offer(id),
            C::DecideOffer { id, approve } => self.decide_offer(ctx, id, approve),
            C::ReviseOffer { id } => self.revise_offer(id),
            C::SendOffer { id } => self.send_offer(ctx, id),
            C::RespondOffer { id, accept } => self.respond_offer(ctx, id, accept),
            C::EmailCandidate { id, subject, body } => self.email_candidate(ctx, id, &subject, &body),
            C::AnonymizeCandidate { id } => self.anonymize_candidate(id),
            C::PurgeCandidates { months } => self.purge_candidates(ctx, months),
            C::ShipTransfer { id } => self.ship_transfer(ctx, id),
            C::CompleteTransfer { id } => self.complete_transfer(ctx, id),
            C::ReverseTransfer { id } => self.reverse_transfer(ctx, id),
            C::StartWorkOrder { id } => self.start_work_order(ctx, id),
            C::CompleteWorkOrder { id, at_standard } => self.complete_work_order(ctx, id, at_standard),
            C::DecideLeave { id, approve } => self.decide_leave(ctx, id, approve),
            C::DecideExpense { id, approve } => self.decide_expense(ctx, id, approve),
            C::PayExpenses { ids, date } => self.pay_expenses(ctx, &ids, &date),
            C::RunPayroll { period } => self.run_payroll(ctx, &period),
            C::ImportPayroll { period, csv, partial } => self.import_payroll(ctx, &period, &csv, partial),
            C::PayPayroll { period } => self.pay_payroll(&period),
            C::UndoPayroll { period } => self.undo_payroll(&period),
            C::HireCandidate { id } => self.hire_candidate(ctx, id),
            C::Apply {
                job_id,
                first_name,
                last_name,
                email,
                phone,
                linkedin,
                notes,
                cover_letter,
                answers,
                consent,
                documents,
                expected_salary,
                notice_period,
                available_from,
            } => {
                if !consent {
                    return Err("Please agree to the privacy notice to apply".into());
                }
                let application = Application {
                    job_id,
                    first_name,
                    last_name,
                    email,
                    phone,
                    linkedin,
                    notes,
                    cover_letter,
                    answers,
                    documents,
                    expected_salary,
                    notice_period,
                    available_from,
                };
                self.apply_for_job(ctx, application)
            }
            C::RecordFeedback { id, ratings, recommendation, feedback, score } => {
                self.record_feedback(ctx, id, ratings, recommendation, feedback, score)
            }
            C::ImportRecords { kind, columns, rows, decimal_comma, date, dry_run } => {
                self.import_records(ctx, ImportRequest { kind, columns, rows, decimal_comma, date, dry_run })
            }
            C::SendDocument { doc, id, to, cc, subject, body, attachment } => {
                self.send_document(ctx, doc, id, &to, &cc, &subject, &body, &attachment)
            }
            C::MergeRecords { kind, keep, other, fill_empty } => self.merge_records(ctx, kind, keep, other, fill_empty),
            C::ReviseQuote { id } => self.revise_quote(ctx, id),
            C::ExpireQuotes { date } => self.expire_quotes(ctx, &date),
            C::AnonymizePerson { kind, id } => self.anonymize_person(ctx, kind, id),
            C::PurgePersonalData { months } => self.purge_personal_data(ctx, months),
            C::SetNotifyPrefs { prefs } => {
                let me = self.user_by_name(&ctx.user).map(|u| u.id).ok_or("Please sign in again")?;
                if let Some(u) = self.get_mut::<User>(me) {
                    u.notify = prefs;
                }
                Ok(Outcome::new("Notifications saved", Some(EntityKind::User), Some(me)))
            }
            C::SetPrefs { prefs } => self.set_prefs(ctx, prefs),
            C::Attach { kind, id, file } => {
                let aid = self.attach(ctx, kind, id, file)?;
                Ok(Outcome::new(format!("Document #{aid} attached"), Some(EntityKind::Attachment), Some(aid)))
            }
            C::SetPassword { user_id, password } => {
                self.set_password(ctx, user_id, &password)?;
                Ok(Outcome::new("Password updated", Some(EntityKind::User), Some(user_id)))
            }
            C::UpdateSettings { settings } => {
                crate::automation::check_settings(&settings)?;
                crate::hr::check_hr_settings(&settings.hr)?;
                crate::tax::check_tax_settings(&settings.tax, self)?;
                crate::customers::check_sales_settings(&settings.sales)?;
                crate::accounting::check_finance_settings(&settings.finance, self)?;
                crate::branding::check_branding(&settings.branding)?;
                if settings.company_name.trim().is_empty() {
                    return Err("Company name is required".into());
                }
                // Setting up the company after Start fresh: not with a password
                // everybody can look up.
                if self.settings.setup_pending && self.has_published_password(&ctx.user) {
                    return Err("Choose a new password for your account first".into());
                }
                for (label, format) in [
                    ("invoice", &settings.invoice_number_format),
                    ("credit note", &settings.credit_note_number_format),
                    ("bill", &settings.bill_number_format),
                    ("vendor credit note", &settings.vendor_credit_number_format),
                ] {
                    crate::numbering::check_number_format(label, format)?;
                }
                let mut s = settings;
                crate::addons::check_addons(&mut s.addons_off)?;
                s.currency = s.currency.trim().to_uppercase();
                let company_currency = s.currency.clone();
                crate::currency::check_currency_settings(&mut s.currencies, &company_currency, self)?;
                crate::fx_bank::check_bank_currencies(&mut s, self)?;
                // Only "Close books" moves the closing date.
                s.books_closed_until = self.settings.books_closed_until.clone();
                crate::accounting::keep_command_fields(&mut s.finance, &self.settings.finance);
                crate::custom_fields::settle(&mut s.custom_fields, self)?;
                // After the fields of your own: rules may use new ones.
                crate::workflows::settle(&mut s, self, &ctx.now)?;
                s.setup_pending = false;
                self.settings = s;
                Ok(Outcome::new("Settings saved", None, None))
            }
            C::RunDateRules { date } => self.run_date_rules(ctx, &date),
            C::ResetDemo { confirm } => {
                self.confirm_replacing(&confirm, "load the demo company")?;
                let log = std::mem::take(&mut self.audit_log);
                *self = Database::demo(&ctx.today);
                self.audit_log = log;
                Ok(Outcome::new("Demo data restored", None, None))
            }
            C::ClearAll { confirm } => {
                self.confirm_replacing(&confirm, "start fresh")?;
                // Only the administrator who starts fresh stays: the other
                // users (in the demo, with the published password "demo") and
                // the company's details and rules go with the business data.
                let mut me = self.user_by_name(&ctx.user).cloned().ok_or("Please sign in again")?;
                // The employee they were linked to is gone with the rest.
                me.employee_id = None;
                let mut fresh = Database::fresh(&ctx.today);
                fresh.users = vec![me].into();
                // The real company details are asked for next.
                fresh.settings.setup_pending = true;
                fresh.settings.company_name = String::new();
                fresh.audit_log = std::mem::take(&mut self.audit_log);
                *self = fresh;
                Ok(Outcome::new("All data cleared. Only your account was kept. Enter your company's details next.", None, None))
            }
            C::Import { data, confirm } => {
                self.confirm_replacing(&confirm, "restore this backup")?;
                let mut data = *data;
                data.settle_ids()?;
                if data.users.is_empty() {
                    return Err("This backup contains no users and cannot be imported".into());
                }
                if data.users.iter().all(|u| u.password_hash.is_empty()) {
                    return Err("This backup contains no passwords, so nobody could sign in. Use a backup made with Export backup".into());
                }
                // Already checked on the way in (see `checked_backup`).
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
                Ok(Outcome::new(format!("Candidate #{id} moved to {s}"), Some(kind), Some(id)))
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

    /// Why an entry that JERP posted itself cannot be cancelled, and what to do instead.
    fn how_to_undo(&self, je: &JournalEntry) -> String {
        let open = |s: InvoiceStatus, j: Option<Id>| s == InvoiceStatus::Posted && j == Some(je.id);
        let invoice = self.invoices.iter().find(|i| open(i.status, i.journal_id)).map(|i| format!("invoice {}", i.number));
        let document = invoice.or_else(|| self.bills.iter().find(|b| open(b.status, b.journal_id)).map(|b| format!("bill {}", b.number)));
        let todo = if let Some(d) = document {
            format!("Cancel {d} instead.")
        } else if self.bank_transactions.iter().any(|t| t.journal_id == Some(je.id)) {
            "Open its line in Bank reconciliation and click Undo instead.".into()
        } else {
            "To correct it, post a new journal entry with debit and credit swapped.".into()
        };
        format!("{} was posted automatically ({}) and cannot be cancelled here. {todo}", je.number, je.source)
    }

    fn cancel(&mut self, ctx: &Ctx, kind: EntityKind, id: Id) -> Result<Outcome, String> {
        use EntityKind as E;
        let done = |s: &str| -> Result<Outcome, String> { Ok(Outcome::new(format!("{s} cancelled"), Some(kind), Some(id))) };
        match kind {
            // Partly delivered or invoiced: the rest will not be delivered.
            E::SalesOrder if self.get::<SalesOrder>(id).is_some_and(|o| o.status == OrderStatus::Confirmed) && self.so_started(id) => {
                self.close_back_order(kind, id)
            }
            E::PurchaseOrder if self.get::<PurchaseOrder>(id).is_some_and(|o| o.status == PoStatus::Ordered) && self.po_started(id) => {
                self.close_back_order(kind, id)
            }
            E::SalesOrder => {
                for d in self.deliveries.iter_mut().filter(|d| d.sales_order_id == Some(id) && d.status == ShipStatus::Draft) {
                    d.status = ShipStatus::Cancelled;
                }
                let o = self.get_mut::<SalesOrder>(id).ok_or("Order not found")?;
                if !matches!(o.status, OrderStatus::Quotation | OrderStatus::Confirmed) {
                    return Err("Delivered or invoiced orders cannot be cancelled".into());
                }
                let confirmed = o.status == OrderStatus::Confirmed;
                o.status = OrderStatus::Cancelled;
                let (n, opportunity) = (o.number.clone(), o.opportunity_id);
                let note = if confirmed { self.unwin_order(opportunity) } else { String::new() };
                done(&n).map(|o| Outcome { message: o.message + &note, ..o })
            }
            E::PurchaseOrder => {
                for r in self.receipts.iter_mut().filter(|r| r.purchase_order_id == Some(id) && r.status == ShipStatus::Draft) {
                    r.status = ShipStatus::Cancelled;
                }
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
                self.check_no_returns(id)?;
                // A posted invoice is cancelled by a credit note of its own
                // number, for the whole invoice.
                let mut credit_note = String::new();
                match inv.status {
                    InvoiceStatus::Draft => {}
                    InvoiceStatus::Posted => {
                        self.check_open(&ctx.today)?;
                        credit_note = self.next_doc_number(crate::numbering::DocSeq::CreditNote, &ctx.today);
                        self.reverse_je(inv.journal_id, &ctx.today, &format!("Credit note {credit_note} for invoice {}", inv.number))?;
                        self.undo_deferrals(id, &ctx.today)?
                    }
                    _ => {
                        return Err(
                            "Invoices with payments cannot be cancelled. Issue a credit note instead (Credit note on the invoice): what was paid stays with the customer as credit, to refund or keep."
                                .into(),
                        )
                    }
                }
                if let Some(i) = self.get_mut::<Invoice>(id) {
                    i.status = InvoiceStatus::Cancelled;
                    if !credit_note.is_empty() {
                        i.credit_note = credit_note.clone();
                        i.credit_note_date = ctx.today.clone();
                    }
                }
                self.release_time(id);
                // What was billed can be billed again.
                self.release_order_invoice(&inv);
                let mut note = self.release_contract_period(&inv);
                if !credit_note.is_empty() {
                    note = format!(": credit note {credit_note} issued. Print it from the invoice{note}");
                }
                done(&inv.title()).map(|o| Outcome { message: o.message + &note, ..o })
            }
            E::Bill => {
                let bill = self.get::<Bill>(id).cloned().ok_or("Bill not found")?;
                self.before_cancel_bill(&bill)?;
                match bill.status {
                    InvoiceStatus::Draft => {}
                    InvoiceStatus::Posted => {
                        self.reverse_je(bill.journal_id, &ctx.today, &format!("Reversal of {}", bill.number))?;
                        self.reverse_je(bill.match_journal_id, &ctx.today, &format!("Reversal of {}: price differences and other charges", bill.number))?
                    }
                    _ if bill.credit_note => return Err("A vendor credit note that was used cannot be cancelled".into()),
                    _ => return Err("Bills with payments or vendor credits cannot be cancelled. Enter the vendor's credit note instead".into()),
                }
                if let Some(b) = self.get_mut::<Bill>(id) {
                    b.status = InvoiceStatus::Cancelled;
                }
                // The goods are still received: the order can be billed again.
                let tracked = bill.lines.iter().any(|l| l.source_line.is_some());
                let credited = bill.credits_bill_id.filter(|_| bill.credit_note).and_then(|b| self.get::<Bill>(b)).and_then(|b| b.purchase_order_id);
                let orders: Vec<Id> = self
                    .purchase_orders
                    .iter()
                    .filter(|o| o.bill_id == Some(id) || (!bill.credit_note && bill.purchase_order_id == Some(o.id)) || credited == Some(o.id))
                    .map(|o| o.id)
                    .collect();
                for po in orders {
                    if let Some(o) = self.get_mut::<PurchaseOrder>(po).filter(|o| !tracked && o.status == PoStatus::Billed) {
                        o.status = PoStatus::Received;
                        o.bill_id = None;
                    }
                    self.refresh_po(po);
                }
                done(&bill.title())
            }
            E::JournalEntry => {
                let je = self.get::<JournalEntry>(id).cloned().ok_or("Entry not found")?;
                match je.status {
                    DocStatus::Draft => {}
                    // Opening balances too, to import them again.
                    DocStatus::Posted if je.source == "Manual" || je.source == crate::import::OPENING_SOURCE => {
                        self.reverse_je(Some(id), &ctx.today, &format!("Reversal of {}", je.number))?
                    }
                    DocStatus::Posted => {
                        return Err(self.how_to_undo(&je))
                    }
                    DocStatus::Cancelled => return Err("Already cancelled".into()),
                }
                if let Some(j) = self.get_mut::<JournalEntry>(id) {
                    j.status = DocStatus::Cancelled;
                }
                done(&je.number)
            }
            // With a routing: what is in work in progress is written off.
            E::WorkOrder if self.get::<WorkOrder>(id).is_some_and(WorkOrder::is_routed) => self.cancel_routed_wo(ctx, id),
            E::WorkOrder => {
                let w = self.get_mut::<WorkOrder>(id).ok_or("Work order not found")?;
                if w.status == WoStatus::Done {
                    return Err("Completed work orders cannot be cancelled".into());
                }
                w.status = WoStatus::Cancelled;
                let n = w.number.clone();
                done(&n)
            }
            E::Delivery => {
                let d = self.get_mut::<Delivery>(id).ok_or("Delivery not found")?;
                if d.status != ShipStatus::Draft {
                    return Err("A shipped delivery cannot be cancelled: goods the customer sends back come in with a return order".into());
                }
                d.status = ShipStatus::Cancelled;
                let n = d.number.clone();
                done(&n)
            }
            E::Receipt => {
                let r = self.get_mut::<Receipt>(id).ok_or("Goods receipt not found")?;
                if r.status != ShipStatus::Draft {
                    return Err("A done goods receipt cannot be cancelled: use Reverse (nothing billed yet) or Return to vendor".into());
                }
                r.status = ShipStatus::Cancelled;
                let n = r.number.clone();
                done(&n)
            }
            E::StockCount => {
                let c = self.get_mut::<StockCount>(id).ok_or("Stock count not found")?;
                if c.status != CountStatus::Counting {
                    return Err("A posted stock count cannot be cancelled: count again to correct it".into());
                }
                c.status = CountStatus::Cancelled;
                let n = c.number.clone();
                done(&n)
            }
            E::Rfq | E::VendorQuote => self.cancel_quotation(kind, id),
            _ => self.cancel_ops(kind, id),
        }
    }
}

impl Database {
    /// Is this the demo company as it was made, or reset? Only what the
    /// demo's users did since the last reset counts: changing passwords or
    /// settings leaves the books as they were.
    pub fn is_untouched_demo(&self) -> bool {
        const HARMLESS: [&str; 3] = ["Reset demo data", "Set password", "Update settings"];
        if self.settings.company_name != crate::seed::DEMO_COMPANY {
            return false;
        }
        let since_reset = match self.audit_log.iter().rposition(|a| a.action == "Reset demo data") {
            Some(i) => &self.audit_log[i..],
            None => &self.audit_log[..],
        };
        since_reset.iter().all(|a| HARMLESS.contains(&a.action.as_str()))
    }

    /// Must an administrator type the company name before Start fresh, a demo reset or a
    /// backup replaces these books? When they hold posted entries, unless
    /// they are the untouched demo or the company settings allow it.
    pub fn replacing_needs_name(&self) -> bool {
        !self.settings.allow_start_fresh_with_postings
            && self.journal_entries.iter().any(|j| j.status != DocStatus::Draft)
            && !self.is_untouched_demo()
    }

    /// Refuse to replace posted books unless `confirm` is the company name
    /// ("DELETE" for a company without a name).
    pub(crate) fn confirm_replacing(&self, confirm: &str, what: &str) -> Result<(), String> {
        if !self.replacing_needs_name() {
            return Ok(());
        }
        let name = self.settings.company_name.trim();
        let expected = if name.is_empty() { "DELETE" } else { name };
        if confirm.trim().to_lowercase() == expected.to_lowercase() {
            return Ok(());
        }
        Err(format!(
            "These books hold posted entries. To {what} anyway, type \"{expected}\" to confirm. A safety backup of the current data is made first where the edition supports it; an administrator can turn this check off in Company settings."
        ))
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
        db.settings.require_offer_approval = false;
        db.settings.require_candidate_acceptance = false;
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
        // Their own payslips only (self-service), and nobody's salary.
        assert!(v.payslips.iter().all(|p| p.employee_id.is_some() && p.employee_id == sales.employee_id) && v.employees.iter().all(|e| e.salary == 0.0));
        // Of candidates, only the names of those they interview.
        let interviewee = |c: &Candidate| c.email.is_empty() && c.phone.is_empty() && v.interviews.iter().any(|i| i.candidate_id == Some(c.id));
        assert!(v.candidates.iter().all(interviewee) && v.audit_log.is_empty());
        assert!(v.interviews.iter().all(|i| i.interviewer_id.is_some() && i.interviewer_id == sales.employee_id));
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
        let (_, undo) = db.execute_undoable(env(Command::Import { data: Box::new(other), confirm: crate::seed::DEMO_COMPANY.into() })).unwrap();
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
        // The 5 days carried over from 2025 (the default policy) cover it.
        decide(&mut db.clone()).expect("carried-over days are left in 2026");
        // Without carrying over, each year's own allowance counts.
        db.settings.hr.leave_policies[0].carry_over_days = 0.0;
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
        db.execute(Envelope { now: "2027-02-28T10:00:00".into(), ..env(Command::RunPayroll { period: "2027-01".into() }) }).unwrap();
        let gross = |id: Id| db.payslips.iter().find(|p| p.employee_id == Some(id)).map(|p| p.gross);
        assert_eq!(gross(joiner), Some(round2(3000.0 / 31.0)), "one day of January");
        assert_eq!(gross(leaver), Some(round2(3000.0 * 15.0 / 31.0)), "paid until the exit date");
        db.execute(Envelope { now: "2027-02-28T10:00:00".into(), ..env(Command::RunPayroll { period: "2027-02".into() }) }).unwrap();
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
    fn files_from_a_newer_version_are_refused() {
        assert!(Database::from_json(r#"{"schema_version": 99}"#).is_err());
        assert_eq!(Database::from_json("{}").unwrap().schema_version, SCHEMA_VERSION);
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
