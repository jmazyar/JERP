//! Every business entity in JERP.
//!
//! All structs use `#[serde(default)]` so that older backups keep loading
//! when new fields are added. Dates are ISO strings (`YYYY-MM-DD`), which
//! sort correctly as text and round-trip through HTML date inputs untouched.

use serde::{Deserialize, Serialize};

use crate::util::round2;

pub type Id = u64;

/// Declares a simple string-backed enum with `ALL`, `as_str` and `parse`.
macro_rules! str_enum {
    ($(#[$m:meta])* $name:ident { $(#[$fm:meta])* $first:ident $(, $(#[$rm:meta])* $rest:ident)* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
        pub enum $name {
            $(#[$fm])*
            #[default]
            $first,
            $($(#[$rm])* $rest,)*
        }

        impl $name {
            pub const ALL: &'static [&'static str] = &[stringify!($first) $(, stringify!($rest))*];

            pub fn as_str(&self) -> &'static str {
                match self {
                    $name::$first => stringify!($first),
                    $($name::$rest => stringify!($rest),)*
                }
            }

            pub fn parse(s: &str) -> Option<Self> {
                if s == stringify!($first) {
                    return Some($name::$first);
                }
                $(
                    if s == stringify!($rest) {
                        return Some($name::$rest);
                    }
                )*
                None
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

// ───────────────────────────── enums ─────────────────────────────

str_enum!(
    /// Every kind of record that can be listed, created and edited generically.
    EntityKind {
        Customer, Contact, Lead, Opportunity, Activity, Case, Campaign, SalesOrder,
        Contract, PriceList, ReturnOrder, Quota, Article,
        Vendor, PurchaseOrder, Requisition,
        Product, Warehouse, StockMove,
        Bom, WorkOrder, Inspection, Equipment, MaintenanceOrder,
        Account, CostCenter, JournalEntry, Invoice, Bill, Payment, BankTransaction, Budget,
        Asset,
        Department, Employee, LeaveRequest, ExpenseClaim, Payslip, PayrollRules, PayItem, Review,
        Job, Candidate, Interview, Offer, EmailTemplate,
        Project, Task, TimeEntry,
        User, Comment, Attachment,
    }
);

str_enum!(
    /// How income tax is withheld over the year.
    TaxMethod {
        /// Each month for itself, as if the whole year were like it.
        Annualised,
        /// On all pay since the tax year began, with the same part of the
        /// yearly limits. Too much tax is paid back.
        Cumulative,
        /// On all pay since the tax year began, with the limits of the whole
        /// year and the allowance of the months employed. Nothing is paid back.
        CumulativeYearly,
    }
);

str_enum!(
    /// What a line of the payroll rules is.
    RuleKind { Tax, Allowance, Credit, Surcharge, Social, Employer }
);

str_enum!(RulePeriod { Year, Month });

str_enum!(PayItemKind { Pay, TaxFreePay, Deduction, DeductionBeforeTax, EmployerContribution });

str_enum!(PayLineKind { Earning, Deduction, Employer });

str_enum!(
    /// Functional areas, used for navigation and access control.
    Module {
        Dashboard, Sales, Service, Purchasing, Inventory, Manufacturing, Finance, Assets,
        Hr, Payroll, Recruiting, Projects, Admin,
    }
);

str_enum!(Role { Employee, Admin, Manager, Accountant, Sales, Purchasing, Warehouse, Hr, Recruiter, Support });
str_enum!(AccountKind { Asset, Liability, Equity, Income, Expense });
str_enum!(DocStatus { Draft, Posted, Cancelled });
str_enum!(InvoiceStatus { Draft, Posted, Partial, Paid, Cancelled });
str_enum!(OrderStatus { Quotation, Confirmed, Delivered, Invoiced, Cancelled });
str_enum!(PoStatus { Draft, Ordered, Received, Billed, Cancelled });
// CRM
str_enum!(LeadStatus { New, Working, Nurturing, Qualified, Unqualified, Converted });
str_enum!(Rating { Warm, Hot, Cold });
str_enum!(LeadSource { Website, Referral, Event, Campaign, ColdCall, Partner, Other });
str_enum!(OppStage { Prospecting, Qualification, NeedsAnalysis, Proposal, Negotiation, ClosedWon, ClosedLost });
str_enum!(ActivityKind { Call, Email, Meeting, Todo, Note });
str_enum!(ActivityStatus { Open, Done });
str_enum!(CaseStatus { New, Working, Waiting, Resolved, Closed });
str_enum!(CaseOrigin { Email, Phone, Web, Chat, InPerson });
str_enum!(CampaignKind { Email, Event, Webinar, Advertising, Social, Referral });
str_enum!(CampaignStatus { Planned, Active, Completed, Aborted });
str_enum!(ProductKind { Stockable, Service, Consumable });
str_enum!(MoveKind { Adjustment, Receipt, Delivery, Production, Consumption, Transfer, Return });
str_enum!(WoStatus { Planned, InProgress, Done, Cancelled });
str_enum!(EmploymentType { FullTime, PartTime, Contract, Intern });
str_enum!(EmployeeStatus { Active, OnLeave, Terminated });
str_enum!(LeaveKind {
    Vacation,
    Sick,
    Unpaid,
    Parental,
    Other,
    /// Never stored: how colleagues who may not know why see time off
    /// that is not a vacation (see `Database::view_for`).
    Absent,
});
str_enum!(
    /// An order over the customer's credit limit: confirm it and say so, let
    /// only finance and managers confirm it, or refuse it.
    CreditRule { Warn, Approve, Block }
);
str_enum!(Approval { Pending, Approved, Rejected });
str_enum!(JobStatus { Draft, Published, Closed });
str_enum!(
    /// The kind of contract a job ad offers.
    ContractTerm { Permanent, FixedTerm, Temporary, Freelance, Apprenticeship, Internship }
);
str_enum!(Stage { Applied, Screening, Interview, Offer, Hired, Rejected });
str_enum!(CandidateSource { CareersPage, LinkedIn, Referral, Agency, JobBoard, Other });
str_enum!(InterviewKind { Video, Phone, Onsite, Technical });
str_enum!(
    /// What an attached document is.
    DocCategory { Resume, CoverLetter, Certificate, Contract, Receipt, Other }
);
str_enum!(InterviewStatus { Scheduled, Completed, Cancelled });
str_enum!(ProjectStatus { Planned, Active, OnHold, Completed });
str_enum!(TaskStatus { Todo, InProgress, Review, Done });
str_enum!(Priority { Medium, Low, High, Urgent });
str_enum!(AssetStatus { Active, Disposed });
str_enum!(PaymentDirection { Incoming, Outgoing });
// finance, supply chain, maintenance, service, HR additions
str_enum!(BankStatus { Unmatched, Matched, Booked });
str_enum!(ReturnStatus { Draft, Received, Credited, Cancelled });
str_enum!(ReqStatus { Draft, Submitted, Approved, Rejected, Ordered });
str_enum!(InspectionKind { Incoming, InProcess, Final });
str_enum!(InspectionStatus { Planned, Passed, Failed });
str_enum!(EquipmentStatus { Operational, Down, Retired });
str_enum!(MaintenanceKind { Preventive, Corrective, Inspection });
str_enum!(ContractKind { Service, Subscription, Maintenance, Support });
str_enum!(ContractStatus { Draft, Active, Expired, Cancelled });
str_enum!(BillingCycle { Monthly, Quarterly, Yearly });
str_enum!(ArticleStatus { Draft, Published, Archived });
str_enum!(ReviewStatus { Planned, InProgress, Completed });
str_enum!(QuestionKind { YesNo, Number, Text });
str_enum!(RejectReason {
    Unspecified, NotQualified, Overqualified, SalaryExpectations, OfferDeclined, Withdrew, PositionFilled, NoShow, Other
});
str_enum!(Recommendation { Pending, StrongYes, Yes, No, StrongNo });
str_enum!(OfferStatus { Draft, PendingApproval, Approved, Sent, Accepted, Declined, Withdrawn });

// ──────────────────────────── settings ───────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub company_name: String,
    pub address: String,
    pub city: String,
    pub country: String,
    pub email: String,
    pub phone: String,
    pub website: String,
    pub tax_id: String,
    pub currency: String,
    pub default_tax_rate: f64,
    pub income_tax_rate: f64,
    pub social_security_rate: f64,
    /// A payroll provider calculates the payroll and its results are
    /// imported, instead of the flat rates above.
    pub payroll_by_provider: bool,
    /// The company's bank account, for payment files.
    pub bank_iban: String,
    pub bank_bic: String,
    /// Spreadsheet (CSV) exports are separated by semicolons and written with
    /// a decimal comma, as spreadsheets set up for most of Europe expect.
    /// Off: commas and a decimal point (UK and US settings).
    pub csv_semicolon: bool,
    pub payment_terms_days: u32,
    pub invoice_footer: String,
    pub careers_intro: String,
    /// One onboarding task per line, created for every new hire.
    pub onboarding_checklist: String,
    /// Rejected candidates are anonymized after this many months (0 = never).
    pub candidate_retention_months: u32,
    /// The books are closed up to and including this date (`YYYY-MM-DD`;
    /// empty: every period is open). Nothing can be posted on or before it.
    pub books_closed_until: String,

    // Approval rules. Strict unless the company decides otherwise.
    /// An offer is sent, and a candidate hired, only after a manager or HR
    /// approved the offer.
    pub require_offer_approval: bool,
    /// Candidates are hired only after they accepted an offer.
    pub require_candidate_acceptance: bool,
    /// An approved offer that is changed has to be approved again.
    pub require_reapproval_on_change: bool,
    /// People may approve what they asked for or wrote themselves: time off,
    /// expenses, purchase requests, hours and offers. The audit log says so.
    pub allow_self_approval: bool,
    /// Everybody with access to a project may create its draft invoices, not
    /// only finance and the project's manager.
    pub employees_can_invoice_projects: bool,
    /// The manager of a project may create its draft invoices.
    pub project_managers_can_invoice: bool,
    /// Only hours approved by the project's manager are invoiced.
    pub require_time_approval: bool,
    /// Whoever ran a month's payroll cannot pay it too.
    pub payroll_needs_second_person: bool,
    /// Whoever issued a credit note cannot refund it too.
    pub refund_needs_second_person: bool,
    /// Stricter rules for large expenses and purchase requests. Of those that
    /// apply to an amount, the highest counts.
    pub approval_limits: Vec<ApprovalLimit>,
    /// What happens when an order takes a customer over the credit limit.
    pub credit_rule: CreditRule,
    /// After Start fresh: the administrator still has to enter the
    /// company's details (and choose their own password).
    pub setup_pending: bool,
}

/// Who has to approve expenses or purchase requests above an amount.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalLimit {
    /// ExpenseClaim or Requisition.
    pub kind: EntityKind,
    /// Applies to amounts above this one.
    pub above: f64,
    /// This role has to approve (an administrator may stand in).
    pub approver: Role,
    /// And another person who may approve such requests.
    pub two_people: bool,
}

pub const DEFAULT_ONBOARDING: &str = "Send welcome e-mail and first-day schedule\nPrepare laptop and accounts\nSign employment contract\nAdd to payroll\nIntroduce team and buddy\n30-day check-in";

impl Default for Settings {
    fn default() -> Self {
        Self {
            company_name: "My Company".into(),
            address: String::new(),
            city: String::new(),
            country: String::new(),
            email: String::new(),
            phone: String::new(),
            website: String::new(),
            tax_id: String::new(),
            currency: "EUR".into(),
            default_tax_rate: 19.0,
            income_tax_rate: 20.0,
            social_security_rate: 9.5,
            payroll_by_provider: false,
            bank_iban: String::new(),
            bank_bic: String::new(),
            csv_semicolon: true,
            payment_terms_days: 30,
            invoice_footer: "Thank you for your business!".into(),
            careers_intro: "Join our team and help us build something great.".into(),
            onboarding_checklist: DEFAULT_ONBOARDING.into(),
            candidate_retention_months: 12,
            books_closed_until: String::new(),
            require_offer_approval: true,
            require_candidate_acceptance: true,
            require_reapproval_on_change: true,
            allow_self_approval: false,
            employees_can_invoice_projects: false,
            project_managers_can_invoice: true,
            require_time_approval: true,
            payroll_needs_second_person: true,
            refund_needs_second_person: true,
            approval_limits: Vec::new(),
            credit_rule: CreditRule::Warn,
            setup_pending: false,
        }
    }
}

// ───────────────────────────── admin ─────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    pub id: Id,
    pub username: String,
    pub full_name: String,
    pub email: String,
    pub role: Role,
    pub active: bool,
    pub employee_id: Option<Id>,
    pub password_hash: String,
    pub salt: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuditEntry {
    pub id: Id,
    pub at: String,
    pub user: String,
    pub action: String,
    pub entity: String,
    pub entity_id: Option<Id>,
    pub details: String,
}

// ──────────────────────────── finance ────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub id: Id,
    pub code: String,
    pub name: String,
    pub kind: AccountKind,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CostCenter {
    pub id: Id,
    pub code: String,
    pub name: String,
    pub manager: String,
    pub budget: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JournalLine {
    pub account_id: Option<Id>,
    pub description: String,
    pub debit: f64,
    pub credit: f64,
    pub cost_center_id: Option<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JournalEntry {
    pub id: Id,
    pub number: String,
    pub date: String,
    pub memo: String,
    pub reference: String,
    pub source: String,
    pub status: DocStatus,
    pub lines: Vec<JournalLine>,
    /// The entry that reversed this one. A reversed entry stays in the books
    /// together with its mirror image, so both cancel out.
    pub reversed_by: Option<Id>,
}

impl JournalEntry {
    /// Whether the entry affects balances.
    pub fn counts(&self) -> bool {
        self.status == DocStatus::Posted || (self.status == DocStatus::Cancelled && self.reversed_by.is_some())
    }
    pub fn total_debit(&self) -> f64 {
        crate::money::sum(self.lines.iter().map(|l| l.debit))
    }
    pub fn total_credit(&self) -> f64 {
        crate::money::sum(self.lines.iter().map(|l| l.credit))
    }
}

/// A commercial document line (quotes, orders, invoices, bills).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocLine {
    pub product_id: Option<Id>,
    pub description: String,
    pub quantity: f64,
    pub unit_price: f64,
    pub discount_pct: f64,
    pub tax_rate: f64,
    /// On a return: the invoice line it takes back, by its position on the
    /// invoice (from 0). A posted invoice's lines never change, so the
    /// position identifies the line even when a product is on it twice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_line: Option<u32>,
}

impl DocLine {
    pub fn subtotal(&self) -> f64 {
        crate::money::line_net(self.quantity, self.unit_price, self.discount_pct)
    }
    pub fn tax(&self) -> f64 {
        crate::money::percent_of(self.subtotal(), self.tax_rate)
    }
    pub fn total(&self) -> f64 {
        crate::money::add(self.subtotal(), self.tax())
    }
}

/// `(subtotal, tax, total)` of a set of lines.
pub fn totals(lines: &[DocLine]) -> (f64, f64, f64) {
    use crate::money::SumExact;
    let sub = lines.iter().map(|l| l.subtotal()).sum_exact();
    let tax = lines.iter().map(|l| l.tax()).sum_exact();
    (sub, tax, crate::money::add(sub, tax))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Invoice {
    pub id: Id,
    pub number: String,
    pub customer_id: Option<Id>,
    pub sales_order_id: Option<Id>,
    pub date: String,
    pub due_date: String,
    pub status: InvoiceStatus,
    pub lines: Vec<DocLine>,
    pub paid: f64,
    pub notes: String,
    pub journal_id: Option<Id>,
    /// Dunning: how many payment reminders were sent, and when the last one was.
    pub reminder_level: u32,
    pub last_reminder: String,
    /// Set when the invoice was created from a contract or a project.
    pub contract_id: Option<Id>,
    pub project_id: Option<Id>,
}

impl Invoice {
    pub fn total(&self) -> f64 {
        totals(&self.lines).2
    }
    pub fn open_amount(&self) -> f64 {
        match self.status {
            InvoiceStatus::Posted | InvoiceStatus::Partial => round2(self.total() - self.paid),
            _ => 0.0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bill {
    pub id: Id,
    pub number: String,
    pub vendor_id: Option<Id>,
    pub purchase_order_id: Option<Id>,
    pub vendor_reference: String,
    pub date: String,
    pub due_date: String,
    pub status: InvoiceStatus,
    pub expense_account_id: Option<Id>,
    pub lines: Vec<DocLine>,
    pub paid: f64,
    pub notes: String,
    pub journal_id: Option<Id>,
}

impl Bill {
    pub fn total(&self) -> f64 {
        totals(&self.lines).2
    }
    pub fn open_amount(&self) -> f64 {
        match self.status {
            InvoiceStatus::Posted | InvoiceStatus::Partial => round2(self.total() - self.paid),
            _ => 0.0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Payment {
    pub id: Id,
    pub number: String,
    pub date: String,
    pub direction: PaymentDirection,
    pub invoice_id: Option<Id>,
    pub bill_id: Option<Id>,
    pub amount: f64,
    pub method: String,
    pub reference: String,
    pub journal_id: Option<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Asset {
    pub id: Id,
    pub code: String,
    pub name: String,
    pub category: String,
    pub purchase_date: String,
    pub cost: f64,
    pub salvage_value: f64,
    pub useful_life_months: u32,
    pub accumulated_depreciation: f64,
    pub last_depreciation_period: String,
    pub location: String,
    pub assigned_to: Option<Id>,
    pub status: AssetStatus,
    pub notes: String,
}

impl Asset {
    /// Whether a depreciation run has charged it: its cost, life and
    /// purchase date are then in the books and stay as they are.
    pub fn depreciated(&self) -> bool {
        !self.last_depreciation_period.is_empty()
    }
    pub fn book_value(&self) -> f64 {
        round2(self.cost - self.accumulated_depreciation)
    }
    pub fn monthly_depreciation(&self) -> f64 {
        if self.useful_life_months == 0 {
            return 0.0;
        }
        round2((self.cost - self.salvage_value).max(0.0) / self.useful_life_months as f64)
    }
}

// ───────────────────────────── sales ─────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Customer {
    pub id: Id,
    pub name: String,
    pub contact_person: String,
    pub email: String,
    pub phone: String,
    pub address: String,
    pub city: String,
    pub country: String,
    pub tax_id: String,
    pub credit_limit: f64,
    pub payment_terms_days: u32,
    pub industry: String,
    pub website: String,
    pub owner_id: Option<Id>,
    /// Customer-specific prices and discounts.
    pub price_list_id: Option<Id>,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SalesOrder {
    pub id: Id,
    pub number: String,
    pub customer_id: Option<Id>,
    pub date: String,
    pub delivery_date: String,
    pub warehouse_id: Option<Id>,
    pub status: OrderStatus,
    pub lines: Vec<DocLine>,
    pub invoice_id: Option<Id>,
    /// The CRM opportunity this quote was created from.
    pub opportunity_id: Option<Id>,
    pub notes: String,
}

// ────────────────────────────── CRM ──────────────────────────────
//
// Modelled on the classic CRM objects: a *lead* is an unqualified
// prospect; converting it creates an *account* (customer), a *contact* and
// an *opportunity*. Activities and cases hang off accounts and contacts,
// and opportunities turn into quotes, orders and invoices in the ERP.

/// An unqualified prospect.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lead {
    pub id: Id,
    pub first_name: String,
    pub last_name: String,
    pub job_title: String,
    pub company: String,
    pub email: String,
    pub phone: String,
    pub website: String,
    pub city: String,
    pub country: String,
    pub industry: String,
    pub source: LeadSource,
    pub status: LeadStatus,
    pub rating: Rating,
    pub estimated_value: f64,
    pub owner_id: Option<Id>,
    pub campaign_id: Option<Id>,
    pub description: String,
    // set by conversion
    pub converted_on: String,
    pub customer_id: Option<Id>,
    pub contact_id: Option<Id>,
    pub opportunity_id: Option<Id>,
}

impl Lead {
    pub fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name).trim().to_string()
    }
}

/// A person at a customer account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contact {
    pub id: Id,
    pub first_name: String,
    pub last_name: String,
    pub job_title: String,
    pub customer_id: Option<Id>,
    pub email: String,
    pub phone: String,
    pub mobile: String,
    pub department: String,
    pub primary: bool,
    pub email_opt_out: bool,
    pub owner_id: Option<Id>,
    pub notes: String,
}

impl Contact {
    pub fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name).trim().to_string()
    }
}

/// A potential deal with an account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opportunity {
    pub id: Id,
    pub number: String,
    pub name: String,
    pub customer_id: Option<Id>,
    pub contact_id: Option<Id>,
    pub owner_id: Option<Id>,
    pub campaign_id: Option<Id>,
    pub stage: OppStage,
    /// Net amount. Calculated from the product lines when there are any.
    pub amount: f64,
    /// Net value of the confirmed orders of a won deal, which counts instead
    /// of the estimate in `amount`. `None`: won without an order in JERP.
    pub won_amount: Option<f64>,
    pub probability: f64,
    pub close_date: String,
    pub source: LeadSource,
    pub next_step: String,
    pub lost_reason: String,
    pub lines: Vec<DocLine>,
    /// Quotation (sales order) created from this opportunity.
    pub quote_id: Option<Id>,
    pub description: String,
}

impl OppStage {
    /// Default win probability of a stage, in percent.
    pub fn probability(&self) -> f64 {
        match self {
            OppStage::Prospecting => 10.0,
            OppStage::Qualification => 20.0,
            OppStage::NeedsAnalysis => 40.0,
            OppStage::Proposal => 60.0,
            OppStage::Negotiation => 80.0,
            OppStage::ClosedWon => 100.0,
            OppStage::ClosedLost => 0.0,
        }
    }
    pub fn is_closed(&self) -> bool {
        matches!(self, OppStage::ClosedWon | OppStage::ClosedLost)
    }
    /// Forecast category (Pipeline, Best case, Commit, Closed).
    pub fn forecast_category(&self) -> &'static str {
        match self {
            OppStage::Prospecting | OppStage::Qualification | OppStage::NeedsAnalysis => "Pipeline",
            OppStage::Proposal => "Best case",
            OppStage::Negotiation => "Commit",
            OppStage::ClosedWon => "Closed",
            OppStage::ClosedLost => "Omitted",
        }
    }
}

impl Opportunity {
    /// What the deal is worth: the confirmed orders once it is won, the
    /// estimate before.
    pub fn value(&self) -> f64 {
        match self.stage {
            OppStage::ClosedWon => self.won_amount.unwrap_or(self.amount),
            _ => self.amount,
        }
    }
    pub fn weighted(&self) -> f64 {
        round2(self.amount * self.probability / 100.0)
    }
}

/// A call, e-mail, meeting, to-do or note, linked to CRM records.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Activity {
    pub id: Id,
    pub kind: ActivityKind,
    pub subject: String,
    pub status: ActivityStatus,
    pub date: String,
    pub time: String,
    pub duration_min: u32,
    pub owner_id: Option<Id>,
    pub customer_id: Option<Id>,
    pub contact_id: Option<Id>,
    pub lead_id: Option<Id>,
    pub opportunity_id: Option<Id>,
    pub case_id: Option<Id>,
    pub notes: String,
}

/// A customer service request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Case {
    pub id: Id,
    pub number: String,
    pub subject: String,
    pub customer_id: Option<Id>,
    pub contact_id: Option<Id>,
    pub product_id: Option<Id>,
    pub owner_id: Option<Id>,
    pub status: CaseStatus,
    pub priority: Priority,
    pub origin: CaseOrigin,
    pub opened_on: String,
    /// Service-level deadline, derived from the priority when left empty.
    pub due_date: String,
    pub resolved_on: String,
    pub description: String,
    pub resolution: String,
}

impl Case {
    pub fn is_open(&self) -> bool {
        !matches!(self.status, CaseStatus::Resolved | CaseStatus::Closed)
    }
}

impl Priority {
    /// Days allowed to resolve a case of this priority.
    pub fn sla_days(&self) -> i64 {
        match self {
            Priority::Urgent => 1,
            Priority::High => 2,
            Priority::Medium => 3,
            Priority::Low => 5,
        }
    }
}

/// A marketing campaign that generates leads and opportunities.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Campaign {
    pub id: Id,
    pub name: String,
    pub kind: CampaignKind,
    pub status: CampaignStatus,
    pub start_date: String,
    pub end_date: String,
    pub budget: f64,
    pub actual_cost: f64,
    pub expected_revenue: f64,
    pub owner_id: Option<Id>,
    pub description: String,
}

// ─────────────────────────── purchasing ──────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vendor {
    pub id: Id,
    pub name: String,
    pub contact_person: String,
    pub email: String,
    pub phone: String,
    pub address: String,
    pub city: String,
    pub country: String,
    pub tax_id: String,
    pub payment_terms_days: u32,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PurchaseOrder {
    pub id: Id,
    pub number: String,
    pub vendor_id: Option<Id>,
    pub date: String,
    pub expected_date: String,
    pub warehouse_id: Option<Id>,
    pub status: PoStatus,
    pub lines: Vec<DocLine>,
    pub bill_id: Option<Id>,
    pub notes: String,
}

// ─────────────────────────── inventory ───────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Product {
    pub id: Id,
    pub sku: String,
    pub name: String,
    pub category: String,
    pub kind: ProductKind,
    pub unit: String,
    pub sale_price: f64,
    pub cost_price: f64,
    pub tax_rate: f64,
    pub reorder_level: f64,
    pub barcode: String,
    pub description: String,
    pub active: bool,
    /// Preferred supplier and replenishment lead time, used by planning (MRP).
    pub vendor_id: Option<Id>,
    pub lead_time_days: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Warehouse {
    pub id: Id,
    pub code: String,
    pub name: String,
    pub address: String,
}

/// One line of the (immutable) stock ledger. Positive quantity = stock in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StockMove {
    pub id: Id,
    pub date: String,
    pub product_id: Option<Id>,
    pub warehouse_id: Option<Id>,
    pub quantity: f64,
    pub unit_cost: f64,
    pub kind: MoveKind,
    pub reference: String,
}

// ───────────────────────── manufacturing ─────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BomLine {
    pub product_id: Option<Id>,
    pub quantity: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bom {
    pub id: Id,
    pub name: String,
    pub product_id: Option<Id>,
    pub quantity: f64,
    pub components: Vec<BomLine>,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkOrder {
    pub id: Id,
    pub number: String,
    pub bom_id: Option<Id>,
    pub quantity: f64,
    pub warehouse_id: Option<Id>,
    pub planned_date: String,
    pub status: WoStatus,
    pub notes: String,
}

// ─────────────────────────────── HR ──────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Department {
    pub id: Id,
    pub code: String,
    pub name: String,
    pub manager_id: Option<Id>,
    pub cost_center_id: Option<Id>,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Employee {
    pub id: Id,
    pub employee_no: String,
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub phone: String,
    pub job_title: String,
    pub department_id: Option<Id>,
    pub manager_id: Option<Id>,
    pub employment_type: EmploymentType,
    pub status: EmployeeStatus,
    pub hire_date: String,
    /// Last working day (leavers). Payroll pays up to this date.
    pub exit_date: String,
    pub birth_date: String,
    pub salary: f64,
    pub annual_leave_days: f64,
    pub address: String,
    /// IBAN, or the account number where there is none.
    pub iban: String,
    /// BIC, sort code or routing number.
    pub bank_code: String,
    /// None: the default payroll rules.
    pub payroll_rules_id: Option<Id>,
    /// Added to the yearly tax allowance of the rules; may be negative.
    pub extra_allowance: f64,
    /// Taken off the yearly income tax.
    pub tax_credit: f64,
    /// Pay of a tax year from before JERP was used: the year it began in,
    /// the pay that counts for contributions, taxable pay and tax withheld.
    pub opening_year: String,
    pub opening_gross: f64,
    pub opening_taxable: f64,
    pub opening_tax: f64,
    pub emergency_contact: String,
    pub notes: String,
}

impl Employee {
    pub fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name).trim().to_string()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeaveRequest {
    pub id: Id,
    pub employee_id: Option<Id>,
    pub kind: LeaveKind,
    pub start_date: String,
    pub end_date: String,
    pub days: f64,
    pub reason: String,
    pub status: Approval,
}

impl LeaveRequest {
    /// The days of this request per calendar year, `(YYYY, days)`. A request
    /// over New Year is split by its working days in each year; the last year
    /// gets the remainder, so the parts always add up to `days`.
    pub fn days_by_year(&self) -> Vec<(String, f64)> {
        let start = self.start_date.as_str();
        let end = if self.end_date.is_empty() { start } else { self.end_date.as_str() };
        let (Some(first), Some(last)) = (start.get(..4).and_then(|y| y.parse::<i32>().ok()), end.get(..4).and_then(|y| y.parse::<i32>().ok())) else {
            return vec![(start.get(..4).unwrap_or("").to_string(), self.days)];
        };
        let total = crate::util::working_days(start, end);
        if last <= first || total <= 0.0 {
            return vec![(first.to_string(), self.days)];
        }
        let mut parts = Vec::new();
        let mut given = 0.0;
        for year in first..=last {
            let days = if year == last {
                crate::money::round2(self.days - given)
            } else {
                let from = if year == first { start.to_string() } else { format!("{year}-01-01") };
                let part = crate::util::working_days(&from, &format!("{year}-12-31"));
                crate::money::round2(self.days * part / total)
            };
            given = crate::money::add(given, days);
            parts.push((year.to_string(), days));
        }
        parts
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExpenseClaim {
    pub id: Id,
    pub number: String,
    pub employee_id: Option<Id>,
    pub date: String,
    pub category: String,
    pub amount: f64,
    pub description: String,
    pub status: Approval,
    /// The first of two approvals (username), when the amount needs two.
    pub first_approval: String,
    /// Who decided (username).
    pub decided_by: String,
    pub journal_id: Option<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Payslip {
    pub id: Id,
    pub number: String,
    pub employee_id: Option<Id>,
    pub period: String,
    pub date: String,
    pub gross: f64,
    pub income_tax: f64,
    pub social_security: f64,
    /// Withheld for others (pension, garnishment …).
    pub other_deductions: f64,
    pub net: f64,
    /// Paid by the employer on top of the gross pay.
    pub employer_contributions: f64,
    /// Calculated by a payroll provider, not by JERP.
    pub by_provider: bool,
    /// The provider's file it was imported from (a fingerprint).
    pub import_fingerprint: String,
    /// Who and where the net pay goes to, as when the payroll was booked.
    pub payee: String,
    pub account: String,
    pub bank_code: String,
    /// The payroll rules used; empty for the flat rates.
    pub rules: String,
    /// The part of the gross pay that contributions are paid on.
    pub contribution_base: f64,
    /// Pay subject to income tax, before allowances.
    pub taxable: f64,
    /// How the amounts above came about.
    pub details: Vec<PayslipLine>,
    /// Who ran the payroll (username).
    pub run_by: String,
    pub journal_id: Option<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PayslipLine {
    pub kind: PayLineKind,
    pub name: String,
    pub amount: f64,
}

/// How payroll is calculated in a country, for one tax year. Rules with the
/// same name are versions of each other.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PayrollRules {
    pub id: Id,
    pub name: String,
    pub country: String,
    /// The months of these dates are the first and last that the rates are for.
    pub valid_from: String,
    pub valid_to: String,
    /// For everybody without rules of their own.
    pub is_default: bool,
    pub method: TaxMethod,
    /// 1–12: the month the tax year begins in.
    pub year_start_month: u32,
    /// Where the rates are from.
    pub source: String,
    pub lines: Vec<PayrollRule>,
}

/// `amount` plus `rate` % of what is between `above` and `up_to`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PayrollRule {
    pub name: String,
    pub kind: RuleKind,
    /// What the limits and the amount are for.
    pub per: RulePeriod,
    pub above: f64,
    /// 0: no limit.
    pub up_to: f64,
    pub rate: f64,
    pub amount: f64,
    /// Contributions are paid on at least this much a month.
    pub minimum: f64,
    /// This contribution is deducted before income tax.
    pub lowers_tax: bool,
}

/// Something paid or deducted besides the salary: a bonus, a car, a pension.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PayItem {
    pub id: Id,
    pub employee_id: Option<Id>,
    pub name: String,
    pub kind: PayItemKind,
    pub amount: f64,
    /// In % of the month's salary, added to the amount.
    pub percent: f64,
    /// Every month from the start to the end date, not only in the first.
    pub monthly: bool,
    pub start_date: String,
    pub end_date: String,
}

// ─────────────────────────── recruiting ──────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Job {
    pub id: Id,
    pub title: String,
    pub department_id: Option<Id>,
    pub location: String,
    pub employment_type: EmploymentType,
    pub remote: bool,
    pub salary_min: f64,
    pub salary_max: f64,
    pub openings: u32,
    pub status: JobStatus,
    pub hiring_manager_id: Option<Id>,
    /// The recruiter (user) who owns the job.
    pub recruiter_id: Option<Id>,
    pub created: String,
    pub published_on: String,
    pub description: String,
    /// What the role does: the tasks and responsibilities, one per line.
    pub responsibilities: String,
    /// What applicants must bring, one per line.
    pub requirements: String,
    /// What is a plus but not needed, one per line.
    pub nice_to_have: String,
    /// What the company offers, one per line.
    pub benefits: String,
    pub contract: ContractTerm,
    /// Length of a fixed-term contract (0: not stated).
    pub contract_months: u32,
    /// Working hours per week (0: not stated).
    pub hours_per_week: f64,
    /// Who applicants can ask about the job.
    pub contact_name: String,
    pub contact_email: String,
    /// The last day applications are accepted (empty: until the job is closed).
    pub closes_on: String,
    /// The steps of the hiring process, one per line, as applicants see them.
    pub hiring_steps: String,
    /// Screening questions shown on the careers page.
    pub questions: Vec<JobQuestion>,
    /// Interview scorecard criteria, one per line.
    pub scorecard: String,
    /// Applicants may apply without attaching a CV (by default it is required).
    pub resume_optional: bool,
}

impl Job {
    /// Does the job take applications on `today`? Published, and the
    /// closing date (if any) has not passed. Applications are accepted on
    /// the closing date itself.
    pub fn accepts_applications(&self, today: &str) -> bool {
        self.status == JobStatus::Published && (self.closes_on.is_empty() || today <= self.closes_on.as_str())
    }

    /// The job ad as everybody may see it on the careers page: without what
    /// is internal (the knockout answers, the scorecard, who is in charge).
    pub fn public_ad(&self) -> Job {
        Job {
            id: self.id,
            title: self.title.clone(),
            department_id: self.department_id,
            location: self.location.clone(),
            employment_type: self.employment_type,
            remote: self.remote,
            salary_min: self.salary_min,
            salary_max: self.salary_max,
            openings: self.openings,
            status: self.status,
            published_on: self.published_on.clone(),
            description: self.description.clone(),
            responsibilities: self.responsibilities.clone(),
            requirements: self.requirements.clone(),
            nice_to_have: self.nice_to_have.clone(),
            benefits: self.benefits.clone(),
            contract: self.contract,
            contract_months: self.contract_months,
            hours_per_week: self.hours_per_week,
            contact_name: self.contact_name.clone(),
            contact_email: self.contact_email.clone(),
            closes_on: self.closes_on.clone(),
            hiring_steps: self.hiring_steps.clone(),
            questions: self.questions.iter().map(|q| JobQuestion { must_be: String::new(), ..q.clone() }).collect(),
            resume_optional: self.resume_optional,
            ..Default::default()
        }
    }
}

/// A screening question. Applicants whose answer does not match `must_be`
/// are disqualified automatically (Yes/No: the expected answer, Number: the minimum).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobQuestion {
    pub question: String,
    pub kind: QuestionKind,
    pub required: bool,
    pub must_be: String,
}

impl JobQuestion {
    /// Does `answer` pass the knockout rule?
    pub fn passes(&self, answer: &str) -> bool {
        let want = self.must_be.trim();
        if want.is_empty() {
            return true;
        }
        let a = answer.trim();
        match self.kind {
            QuestionKind::YesNo => a.eq_ignore_ascii_case(want),
            QuestionKind::Number => {
                let min = want.replace(',', ".").parse::<f64>().unwrap_or(0.0);
                a.replace(',', ".").parse::<f64>().map(|x| x >= min).unwrap_or(false)
            }
            QuestionKind::Text => true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuestionAnswer {
    pub question: String,
    pub answer: String,
    pub passed: bool,
}

/// One step in a candidate's journey through the pipeline.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageEvent {
    pub date: String,
    pub stage: Stage,
    pub by: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CriterionScore {
    pub criterion: String,
    pub score: u32,
}

/// A job offer with approval, sending and the candidate's answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offer {
    pub id: Id,
    pub number: String,
    pub candidate_id: Option<Id>,
    pub job_id: Option<Id>,
    pub salary: f64,
    /// Paid once, with the first salary.
    pub bonus: f64,
    /// Vacation days per year; they become the new employee's allowance.
    pub vacation_days: f64,
    pub employment_type: EmploymentType,
    pub start_date: String,
    pub expires_on: String,
    pub status: OfferStatus,
    /// Who entered the terms, or changed them last (username).
    pub prepared_by: String,
    pub approved_by: String,
    pub sent_on: String,
    pub responded_on: String,
    pub terms: String,
}

/// Reusable candidate e-mail with {placeholders}.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmailTemplate {
    pub id: Id,
    pub name: String,
    pub stage: Stage,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Candidate {
    pub id: Id,
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub phone: String,
    pub job_id: Option<Id>,
    pub stage: Stage,
    pub source: CandidateSource,
    pub rating: u32,
    pub current_company: String,
    /// Gross per year.
    pub expected_salary: f64,
    /// As the applicant states it, e.g. "3 months".
    pub notice_period: String,
    /// The earliest date the applicant can start.
    pub available_from: String,
    pub linkedin: String,
    pub resume_url: String,
    pub tags: String,
    pub applied_on: String,
    pub notes: String,
    pub employee_id: Option<Id>,
    pub cover_letter: String,
    pub answers: Vec<QuestionAnswer>,
    pub referred_by: Option<Id>,
    pub reject_reason: RejectReason,
    /// Date the applicant agreed to the privacy notice.
    pub consent_on: String,
    pub history: Vec<StageEvent>,
    pub anonymized: bool,
}

impl Candidate {
    pub fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name).trim().to_string()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Interview {
    pub id: Id,
    pub candidate_id: Option<Id>,
    pub date: String,
    pub time: String,
    pub kind: InterviewKind,
    pub interviewer_id: Option<Id>,
    pub status: InterviewStatus,
    pub score: u32,
    pub feedback: String,
    pub ratings: Vec<CriterionScore>,
    pub recommendation: Recommendation,
    /// Who recorded the feedback with Record feedback (username), and when.
    pub feedback_by: String,
    pub feedback_on: String,
}

// ──────────────────────────── projects ───────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub id: Id,
    pub code: String,
    pub name: String,
    pub customer_id: Option<Id>,
    pub manager_id: Option<Id>,
    pub start_date: String,
    pub end_date: String,
    pub budget: f64,
    pub status: ProjectStatus,
    /// Rate for billable hours.
    pub hourly_rate: f64,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub id: Id,
    pub project_id: Option<Id>,
    pub title: String,
    pub assignee_id: Option<Id>,
    pub due_date: String,
    pub priority: Priority,
    pub status: TaskStatus,
    pub estimate_hours: f64,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeEntry {
    pub id: Id,
    pub employee_id: Option<Id>,
    pub project_id: Option<Id>,
    pub task_id: Option<Id>,
    pub date: String,
    pub hours: f64,
    pub billable: bool,
    pub description: String,
    /// Approved hours are final; returned ones (Rejected) are corrected by
    /// the employee and wait for approval again.
    pub status: Approval,
    /// Who decided (username).
    pub approved_by: String,
    /// Invoice that billed this time.
    pub invoice_id: Option<Id>,
}

// ──────────────────────── bank & budgets ────────────────────────

/// One line of a bank statement, reconciled against payments.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BankTransaction {
    pub id: Id,
    pub date: String,
    pub description: String,
    pub reference: String,
    /// Positive = money in, negative = money out.
    pub amount: f64,
    pub status: BankStatus,
    /// The payment this line was matched to.
    pub payment_id: Option<Id>,
    /// Counter account when the line was booked directly (fees, interest …).
    pub account_id: Option<Id>,
    pub journal_id: Option<Id>,
    pub notes: String,
}

/// Planned amount for an account (and optionally a cost center) in a year.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Budget {
    pub id: Id,
    pub name: String,
    pub year: String,
    pub account_id: Option<Id>,
    pub cost_center_id: Option<Id>,
    pub amount: f64,
    pub notes: String,
}

// ──────────────────────── sales additions ────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PriceListLine {
    pub product_id: Option<Id>,
    pub unit_price: f64,
    pub discount_pct: f64,
    pub min_qty: f64,
}

/// Special prices for some customers (a price book).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PriceList {
    pub id: Id,
    pub name: String,
    /// Discount on every product that has no line of its own.
    pub discount_pct: f64,
    pub valid_from: String,
    pub valid_to: String,
    pub active: bool,
    pub lines: Vec<PriceListLine>,
    pub notes: String,
}

/// Goods sent back by a customer (RMA) and the credit for them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReturnOrder {
    pub id: Id,
    pub number: String,
    pub customer_id: Option<Id>,
    pub invoice_id: Option<Id>,
    pub date: String,
    pub warehouse_id: Option<Id>,
    pub status: ReturnStatus,
    pub reason: String,
    /// Put returned goods back into stock (otherwise they are scrapped).
    pub restock: bool,
    pub lines: Vec<DocLine>,
    pub journal_id: Option<Id>,
    pub notes: String,
    /// Who issued the credit note (username).
    pub credited_by: String,
    /// Of the credit: the part set against the invoice's open amount.
    pub credit_applied: f64,
    /// Of the credit: the part kept as the customer's credit (account 2150).
    pub customer_credit: f64,
    /// Of the customer credit: the part paid back from the bank.
    pub refunded: f64,
}

/// A recurring agreement: service, subscription, maintenance or support.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contract {
    pub id: Id,
    pub number: String,
    pub name: String,
    pub customer_id: Option<Id>,
    pub contact_id: Option<Id>,
    pub owner_id: Option<Id>,
    pub kind: ContractKind,
    pub status: ContractStatus,
    pub start_date: String,
    pub end_date: String,
    pub term_months: u32,
    pub auto_renew: bool,
    pub billing: BillingCycle,
    /// Net amount per billing period.
    pub amount: f64,
    pub tax_rate: f64,
    /// Billed up to and including this date.
    pub billed_until: String,
    pub description: String,
}

impl BillingCycle {
    pub fn months(&self) -> i32 {
        match self {
            BillingCycle::Monthly => 1,
            BillingCycle::Quarterly => 3,
            BillingCycle::Yearly => 12,
        }
    }
}

impl Contract {
    /// Monthly recurring revenue.
    pub fn mrr(&self) -> f64 {
        round2(self.amount / self.billing.months() as f64)
    }
}

/// A sales target for a salesperson in a quarter (or a whole year when `quarter` is 0).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Quota {
    pub id: Id,
    pub user_id: Option<Id>,
    pub year: String,
    pub quarter: u32,
    pub amount: f64,
}

impl Quota {
    /// First and last day the quota covers.
    pub fn range(&self) -> (String, String) {
        match self.quarter {
            q @ 1..=4 => {
                let m = (q - 1) * 3 + 1;
                let from = format!("{}-{:02}-01", self.year, m);
                let to = crate::util::add_days(&crate::util::add_months(&from, 3), -1);
                (from, to)
            }
            _ => (format!("{}-01-01", self.year), format!("{}-12-31", self.year)),
        }
    }
    pub fn label(&self) -> String {
        if (1..=4).contains(&self.quarter) {
            format!("Q{} {}", self.quarter, self.year)
        } else {
            self.year.clone()
        }
    }
}

/// A knowledge-base article for customer service.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Article {
    pub id: Id,
    pub number: String,
    pub title: String,
    pub category: String,
    pub product_id: Option<Id>,
    pub status: ArticleStatus,
    pub keywords: String,
    pub body: String,
}

// ──────────────────────── purchasing additions ────────────────────────

/// An internal request to buy something, approved before it becomes a purchase order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Requisition {
    pub id: Id,
    pub number: String,
    pub requested_by: Option<Id>,
    pub date: String,
    pub needed_by: String,
    pub vendor_id: Option<Id>,
    pub status: ReqStatus,
    pub reason: String,
    pub lines: Vec<DocLine>,
    /// The first of two approvals (username), when the amount needs two.
    pub first_approval: String,
    pub decided_by: String,
    pub purchase_order_id: Option<Id>,
}

// ──────────────────────── quality & maintenance ────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Inspection {
    pub id: Id,
    pub number: String,
    pub date: String,
    pub kind: InspectionKind,
    pub product_id: Option<Id>,
    pub purchase_order_id: Option<Id>,
    pub work_order_id: Option<Id>,
    pub inspector_id: Option<Id>,
    pub sample_size: f64,
    pub defects: f64,
    pub status: InspectionStatus,
    pub notes: String,
}

impl Inspection {
    pub fn defect_rate(&self) -> f64 {
        if self.sample_size <= 0.0 {
            0.0
        } else {
            round2(self.defects / self.sample_size * 100.0)
        }
    }
}

/// A machine or installation that needs servicing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Equipment {
    pub id: Id,
    pub code: String,
    pub name: String,
    pub category: String,
    pub location: String,
    pub asset_id: Option<Id>,
    /// Days between preventive services (0 = no plan).
    pub interval_days: u32,
    pub last_service: String,
    pub next_service: String,
    pub status: EquipmentStatus,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaintenanceOrder {
    pub id: Id,
    pub number: String,
    pub equipment_id: Option<Id>,
    pub kind: MaintenanceKind,
    pub priority: Priority,
    pub planned_date: String,
    pub assigned_to: Option<Id>,
    pub status: WoStatus,
    pub cost: f64,
    pub completed_on: String,
    pub description: String,
    pub resolution: String,
}

// ──────────────────────────── HR additions ────────────────────────────

/// A performance review.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Review {
    pub id: Id,
    pub employee_id: Option<Id>,
    pub reviewer_id: Option<Id>,
    pub period: String,
    pub due_date: String,
    pub status: ReviewStatus,
    /// 1–5, 0 = not rated yet.
    pub rating: u32,
    pub goals: String,
    pub strengths: String,
    pub improvements: String,
}

// ──────────────────────────── collaboration ────────────────────────────

/// A comment on any record (a simple activity feed).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    pub id: Id,
    pub record_kind: EntityKind,
    pub record_id: Id,
    pub author: String,
    pub at: String,
    pub body: String,
}

/// A document attached to a record: a CV, a certificate, a signed contract,
/// a scanned bill. Only what describes the file is kept here; its contents
/// are stored by each edition next to the data, by their SHA-256 fingerprint
/// (see [`crate::files`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub id: Id,
    pub record_kind: EntityKind,
    pub record_id: Id,
    /// The file name, made safe ([`crate::files::clean_name`]).
    pub name: String,
    /// The type found in the contents (one of [`crate::files::FILE_TYPES`]).
    pub mime: String,
    /// Bytes.
    pub size: u64,
    /// Fingerprint of the contents (lowercase hex): where they are stored.
    pub sha256: String,
    pub category: DocCategory,
    pub uploaded_on: String,
    /// User name of whoever attached it (empty: an applicant on the careers page).
    pub uploaded_by: String,
}
