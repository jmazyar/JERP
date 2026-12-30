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
        Vendor, PurchaseOrder, Requisition, Rfq, VendorQuote,
        Product, Warehouse, StockMove, Transfer, Delivery, Receipt, StockCount, VendorPrice,
        Bom, WorkOrder, Inspection, Equipment, MaintenanceOrder, WorkCenter, Routing,
        Account, CostCenter, JournalEntry, Invoice, Bill, Payment, BankTransaction, Budget,
        Asset,
        Department, Employee, LeaveRequest, ExpenseClaim, Payslip, PayrollRules, PayItem, Review,
        Employment, Holiday, Attendance, Training, Termination,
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

str_enum!(Role {
    Employee, Admin, Manager, Accountant, Sales, Purchasing, Warehouse, Hr, Recruiter, Support,
    /// A contact of a customer in the customer portal (company server): no
    /// module, only the documents of its customer (see [`crate::portal`]).
    Customer,
    /// A contact of a vendor in the supplier portal (company server): no
    /// module, only the requests, orders and bills of its vendor (see
    /// [`crate::supplier_portal`]).
    Supplier,
});
str_enum!(AccountKind { Asset, Liability, Equity, Income, Expense });
str_enum!(DocStatus { Draft, Posted, Cancelled });
str_enum!(InvoiceStatus { Draft, Posted, Partial, Paid, Cancelled });
str_enum!(
    /// A quotation becomes an order when it is confirmed; it runs out
    /// (`Expired`) after its validity date, and a revised quotation replaces
    /// the version before it (`Superseded`).
    OrderStatus { Quotation, Confirmed, Delivered, Invoiced, Cancelled, Expired, Superseded }
);
str_enum!(
    /// What an address of a customer is for.
    AddressKind { Billing, Shipping, Other }
);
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
str_enum!(MoveKind {
    Adjustment, Receipt, Delivery, Production, Consumption, Transfer, Return,
    /// Goods sent back to a vendor (out of stock at the received cost).
    VendorReturn,
    /// The differences of a stock count, posted together.
    Count,
    /// A landed cost (freight, duty) added to the goods still in stock: the
    /// same quantity out at the old and in at the new average cost.
    Revaluation,
});
str_enum!(
    /// A delivery or goods receipt: being prepared, done (stock moved and
    /// posted), or cancelled before it was done.
    ShipStatus { Draft, Done, Cancelled }
);
str_enum!(
    /// A stock count: counting (the expected quantities are a snapshot),
    /// posted, or cancelled.
    CountStatus { Counting, Posted, Cancelled }
);
str_enum!(
    /// What is invoiced of a sales order: what was delivered, or what was
    /// ordered (also before it is delivered).
    InvoicePolicy { Delivered, Ordered }
);
str_enum!(
    /// Confirming an order for more than is available (on hand less what
    /// other confirmed orders reserve): warn, refuse, or do not check.
    AvailabilityRule { Warn, Refuse, Ignore }
);
str_enum!(
    /// How a landed cost (freight, duty) is shared between the received goods.
    LandedSplit { ByValue, ByQuantity }
);
str_enum!(
    /// Whether a product's stock is kept by lot (batch) or by serial number.
    Tracking { None, Lot, Serial }
);
str_enum!(
    /// A stock transfer: a draft, goods on the way (shipped, not received
    /// yet), done, or a shipment taken back before it arrived.
    TransferStatus { Draft, InTransit, Done, Cancelled }
);
str_enum!(WoStatus { Planned, InProgress, Done, Cancelled });
str_enum!(EmploymentType { FullTime, PartTime, Contract, Intern });
str_enum!(EmployeeStatus { Active, OnLeave, Terminated });
str_enum!(LeaveKind {
    Vacation,
    Sick,
    Unpaid,
    Parental,
    Other,
    /// Time off in lieu: paid, taken from the overtime balance.
    TimeInLieu,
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
str_enum!(
    /// How a leave entitlement becomes available: all of it on 1 January,
    /// or a twelfth each month.
    Accrual { Yearly, Monthly }
);
str_enum!(
    /// Whether and how working time is recorded.
    TimeTracking { Off, HoursPerDay, ClockInOut }
);
str_enum!(
    /// Vacation left when somebody leaves: paid out with the last salary,
    /// or to be taken before the last working day.
    ExitLeave { PayOut, TakeBeforeLeaving }
);
str_enum!(ExitReason { Resignation, Dismissal, MutualAgreement, EndOfContract, Retirement, Other });
str_enum!(ExitInitiator { Employee, Employer, Mutual });
str_enum!(Rehire { Unknown, Yes, No });
str_enum!(
    /// An expense with a receipt, a trip by private car (km × rate), or a
    /// daily allowance for a business trip.
    ExpenseKind { Receipt, Mileage, PerDiem }
);
str_enum!(TrainingKind { Training, Certificate, License });
str_enum!(
    /// How approved expense claims are paid out: on their own (Pay claims),
    /// or together with the next salary payment.
    ExpensePayout { Separately, WithSalaries }
);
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
str_enum!(
    /// What settled an invoice or bill: money through a bank, cash or card
    /// account, an early-payment discount, a written-off remainder, or the
    /// customer's credit (an unapplied payment set against it).
    PaymentKind { Bank, Discount, WriteOff, Credit }
);
str_enum!(
    /// A bank account of the company, a cash box, a credit card, or money
    /// in transit between two of them.
    BankAccountKind { Bank, Cash, Card, Transit }
);
str_enum!(
    /// SEPA direct debit scheme: CORE (consumers and businesses) or B2B.
    MandateScheme { Core, B2b }
);
str_enum!(
    /// The next collection under a SEPA mandate: the first one, or a recurring one.
    MandateSequence { First, Recurring }
);
str_enum!(
    /// The layout of a bank statement file.
    StatementFormat { Csv, Camt053, Mt940 }
);
// finance, supply chain, maintenance, service, HR additions
str_enum!(BankStatus { Unmatched, Matched, Booked });
str_enum!(ReturnStatus { Draft, Received, Credited, Cancelled });
str_enum!(ReqStatus { Draft, Submitted, Approved, Rejected, Ordered });
str_enum!(RfqStatus { Draft, Sent, Closed, Cancelled });
str_enum!(QuoteStatus { Received, Selected, Rejected });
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
    /// Managers may approve or reject the time off of anyone, not only of
    /// the people who report to them (directly or through others).
    pub managers_approve_any_leave: bool,
    /// Stock transfers go in two steps: shipped (the goods are in transit)
    /// and received. Off: one step, the goods move at once.
    pub transfers_in_transit: bool,
    /// Deliveries, receipts, invoicing, matching of vendor bills, stock
    /// reservation, landed costs, counts and quarantine.
    pub stock: StockSettings,

    // Document numbers. Invoices, credit notes and bills get theirs when they
    // are posted, from a sequence without gaps per type (and year).
    /// Tokens: `{YYYY}` `{YY}` `{MM}` (of the document's date) and `{seq}`
    /// or `{seq:5}` (the sequence, padded with zeros to 5 digits).
    pub invoice_number_format: String,
    pub credit_note_number_format: String,
    pub bill_number_format: String,
    pub vendor_credit_number_format: String,
    /// The sequences start again at 1 every year.
    pub numbers_restart_yearly: bool,
    /// How approved expense claims are paid out.
    pub expense_payout: ExpensePayout,
    /// Start fresh, a demo reset and restoring a backup may replace posted
    /// books without typing the company name to confirm.
    pub allow_start_fresh_with_postings: bool,
    /// Administrators may delete documents attached to posted or paid records.
    pub admins_delete_posted_documents: bool,
    /// Browser edition (no server): the documents kept in the browser may
    /// take up to this many MB together (0: as much as the browser allows).
    pub browser_documents_mb: u32,
    /// E-mail of documents: templates, signature, copies.
    pub mail: crate::automation::MailSettings,
    /// Passwords and two-factor sign-in.
    pub security: crate::automation::SecuritySettings,
    /// What a company server does by itself every day.
    pub jobs: crate::automation::JobSettings,
    /// People: holidays, leave policies, working time, leavers, certificates
    /// and travel expenses.
    pub hr: crate::hr::HrSettings,
    /// VAT: tax codes, tax positions, defaults and e-invoices.
    pub tax: crate::tax::TaxSettings,
    /// The company's legal details, printed on invoices and sent in e-invoices.
    pub legal: crate::tax::LegalSettings,
    /// Sales and CRM: customer and vendor numbers, quote validity, pipeline
    /// stages, document languages and how long personal data is kept.
    pub sales: crate::customers::SalesSettings,
    /// After Start fresh: the administrator still has to enter the
    /// company's details (and choose their own password).
    pub setup_pending: bool,
    /// Finance: bank accounts, payment terms, dunning, bank matching, the
    /// fiscal year, accounts per role, asset classes and recurring entries.
    pub finance: crate::accounting::FinanceSettings,
    /// The company's logo, brand color, document layout and careers page.
    pub branding: crate::branding::Branding,
    /// Fields of your own that administrators add to records.
    pub custom_fields: Vec<crate::custom_fields::CustomField>,
    /// The other currencies the company works with, and exchange rates.
    pub currencies: crate::currency::CurrencySettings,
    /// Workflow rules of your own ("when … if … then …"); what they did is
    /// kept apart ([`crate::db::Database::workflow_state`]).
    pub workflows: crate::workflows::WorkflowSettings,
    /// The add-ons switched off (see [`crate::addons`]); empty: all on.
    pub addons_off: Vec<Module>,
}

/// Company settings for the flow of goods.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StockSettings {
    /// Invoice what was delivered (default) or what was ordered.
    pub invoice_policy: InvoicePolicy,
    /// How much more than ordered may be delivered, in % of the ordered quantity.
    pub over_delivery_pct: f64,
    /// How much more than ordered may be received, in % of the ordered quantity.
    pub over_receipt_pct: f64,
    /// How much more than received may be billed, in % of the received quantity.
    pub bill_quantity_tolerance_pct: f64,
    /// A billed price this far (in %) from the order price is booked to
    /// purchase price variances; further off, the bill needs an approver.
    pub price_tolerance_pct: f64,
    /// Confirming an order beyond the available stock.
    pub availability: AvailabilityRule,
    /// How landed costs are shared out, unless the bill says otherwise.
    pub landed_split: LandedSplit,
    /// No stock moves in a warehouse while it is being counted.
    pub freeze_during_count: bool,
    /// Received goods wait in quarantine until their incoming inspection passes.
    pub quarantine_receipts: bool,
    /// Lots that expire within this many days are shown as expiring.
    pub expiry_warning_days: u32,
}

impl Default for StockSettings {
    fn default() -> Self {
        Self {
            invoice_policy: InvoicePolicy::Delivered,
            over_delivery_pct: 0.0,
            over_receipt_pct: 0.0,
            bill_quantity_tolerance_pct: 0.0,
            price_tolerance_pct: 5.0,
            availability: AvailabilityRule::Warn,
            landed_split: LandedSplit::ByValue,
            freeze_during_count: true,
            quarantine_receipts: false,
            expiry_warning_days: 30,
        }
    }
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

pub const DEFAULT_INVOICE_NUMBER: &str = "INV-{YYYY}-{seq:5}";
/// See [`Settings::browser_documents_mb`].
pub const DEFAULT_BROWSER_DOCUMENTS_MB: u32 = 200;
pub const DEFAULT_CREDIT_NOTE_NUMBER: &str = "CN-{YYYY}-{seq:5}";
pub const DEFAULT_BILL_NUMBER: &str = "BILL-{YYYY}-{seq:5}";
pub const DEFAULT_VENDOR_CREDIT_NUMBER: &str = "VC-{YYYY}-{seq:5}";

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
            managers_approve_any_leave: false,
            transfers_in_transit: false,
            stock: StockSettings::default(),
            invoice_number_format: DEFAULT_INVOICE_NUMBER.into(),
            credit_note_number_format: DEFAULT_CREDIT_NOTE_NUMBER.into(),
            bill_number_format: DEFAULT_BILL_NUMBER.into(),
            vendor_credit_number_format: DEFAULT_VENDOR_CREDIT_NUMBER.into(),
            numbers_restart_yearly: true,
            expense_payout: ExpensePayout::Separately,
            allow_start_fresh_with_postings: false,
            admins_delete_posted_documents: false,
            browser_documents_mb: DEFAULT_BROWSER_DOCUMENTS_MB,
            mail: Default::default(),
            security: Default::default(),
            jobs: Default::default(),
            hr: Default::default(),
            tax: Default::default(),
            legal: Default::default(),
            sales: Default::default(),
            setup_pending: false,
            finance: Default::default(),
            branding: Default::default(),
            custom_fields: Vec::new(),
            currencies: Default::default(),
            workflows: Default::default(),
            addons_off: Vec::new(),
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
    /// When the password was last set (`YYYY-MM-DD`), for the company's
    /// maximum password age.
    pub password_set_on: String,
    /// What the user wants to hear about, and how.
    pub notify: crate::automation::NotifyPrefs,
    /// Their own theme, row density, date format and start page (see
    /// [`crate::prefs`]); changed only by themselves.
    #[serde(skip_serializing_if = "crate::prefs::UserPrefs::is_default")]
    pub prefs: crate::prefs::UserPrefs,
    /// A customer portal account (role Customer): the customer whose
    /// documents it sees, and the contact person it belongs to. Set only by
    /// inviting a contact (see [`crate::portal`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact_id: Option<Id>,
    /// A supplier portal account (role Supplier): the vendor whose requests,
    /// orders and bills it sees. Set only by inviting a person (see
    /// [`crate::supplier_portal`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor_id: Option<Id>,
    /// A portal account (customer or supplier): what it sent today, counted
    /// by the portals' own commands for their daily limit (see
    /// [`crate::portal::PortalDay`]). Staff edits keep it.
    #[serde(skip_serializing_if = "crate::portal::PortalDay::is_empty")]
    pub portal_day: crate::portal::PortalDay,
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
    /// The fields a save changed (old → new).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<crate::automation::FieldChange>,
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
    /// Of a posting from an invoice or bill line: the project it is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<Id>,
    /// Of a posting from a document: its tax code and what the amount is
    /// for it (net amount or VAT), for the VAT return by box.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax: Option<crate::tax::TaxTag>,
    /// Of a receivable, payable or revaluation posting of a document in
    /// another currency: that currency, and the amount in it (signed like
    /// debit − credit; the debit and credit are in the company's currency).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub amount_currency: f64,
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
    /// An accrual: when it is posted, its mirror image is posted on the
    /// first day of the next month.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_reverse: bool,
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
    /// The tax code (Company settings → Taxes). `tax_rate` is the rate it
    /// charges; a line without a code is taxed by its rate alone.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tax_code: String,
    /// Invoices and bills: the revenue or expense account of the line
    /// (none: the product's, the bill's or the vendor's, else the standard one).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Id>,
    /// Invoices and bills: the cost center (none: the project's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_center_id: Option<Id>,
    /// Invoices and bills: the project the line is for (none: the invoice's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<Id>,
    /// The unit the quantity and price are in (empty: the product's stock
    /// unit), for example a box of 12.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// Stock units in one `unit` (0: 1), set from the product when the
    /// document is saved.
    #[serde(skip_serializing_if = "is_zero")]
    pub unit_factor: f64,
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

impl DocLine {
    /// Stock units in one unit of the line.
    pub fn factor(&self) -> f64 {
        if self.unit_factor > 0.0 {
            self.unit_factor
        } else {
            1.0
        }
    }
    /// The quantity in the product's stock unit.
    pub fn stock_quantity(&self) -> f64 {
        self.quantity * self.factor()
    }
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// A posted invoice that was cancelled: the number and date of the
    /// credit note that cancelled it in full.
    pub credit_note: String,
    pub credit_note_date: String,
    /// When the goods were delivered or the service was done (one day), or
    /// the period of the service (from – to). Printed on the invoice.
    pub service_date: String,
    pub service_from: String,
    pub service_to: String,
    /// The buyer's reference for e-invoices (for public authorities their
    /// routing ID). Taken from the customer when empty.
    pub buyer_reference: String,
    /// The customer's own reference (their purchase order number).
    pub customer_reference: String,
    /// The person at the customer the invoice is for.
    pub contact_id: Option<Id>,
    /// The salesperson (none: the order's, else the customer's owner).
    pub owner_id: Option<Id>,
    /// Bill-to and ship-to addresses as printed, copied from the customer's
    /// addresses when the document is made, so later changes of the customer
    /// do not change an issued document.
    pub billing_address: String,
    pub ship_address: String,
    /// The payment term (its code in Company settings → Finance; empty: the
    /// customer's, else the company's default) and the early-payment
    /// discounts it gives: `early_pct` % if paid by `early_until`, a second
    /// tier `early2_pct` % by `early2_until`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub payment_term: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub early_pct: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub early_until: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub early2_pct: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub early2_until: String,
    /// Paid by SEPA direct debit (the customer's mandate); when it was
    /// collected (put in a direct debit file).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub direct_debit: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub collected_on: String,
    /// Revenue of a service period spread over its months (deferred
    /// revenue), when the company settings say so.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub deferrals: Vec<Deferral>,
    /// The entry that moved the deferred revenue out of the revenue accounts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deferral_journal_id: Option<Id>,
    /// The currency of the document (ISO 4217; empty: the company's). Its
    /// lines, totals and what was paid are in it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
    /// Units of the company's currency for one unit of `currency` (0: not
    /// fixed yet). Fixed when the document is posted: the rate entered, else
    /// the rate of its date (Company settings → Currencies).
    #[serde(skip_serializing_if = "is_zero")]
    pub exchange_rate: f64,
    /// Of a posted document in another currency: its total and what of it
    /// was settled, in the company's currency at the values booked.
    #[serde(skip_serializing_if = "is_zero")]
    pub company_total: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub paid_company: f64,
}

/// One month's share of deferred revenue.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Deferral {
    /// `YYYY-MM`
    pub period: String,
    pub account_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_center_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<Id>,
    pub amount: f64,
    /// The entry that released it (none: not yet).
    pub journal_id: Option<Id>,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Of a bill: what was settled, by payments and vendor credits. Of a
    /// vendor credit note: what of the credit was used (set against bills or
    /// refunded by the vendor).
    pub paid: f64,
    pub notes: String,
    pub journal_id: Option<Id>,
    /// A credit note from the vendor: it reduces what the company owes.
    pub credit_note: bool,
    /// Of a vendor credit note: the bill it credits (none: a credit on account).
    pub credits_bill_id: Option<Id>,
    /// Of a bill: the part of `paid` settled by vendor credit notes.
    pub credited: f64,
    /// Of a vendor credit note: the part of `paid` the vendor paid back.
    pub refunded: f64,
    /// When the goods were delivered or the service was done, or its period.
    pub service_date: String,
    pub service_from: String,
    pub service_to: String,
    /// The date on the vendor's invoice (`date` is the posting date).
    pub vendor_invoice_date: String,
    /// Of a bill entered from a goods receipt: that receipt.
    pub receipt_id: Option<Id>,
    /// Who approved prices beyond the company's tolerance (bills of
    /// purchase orders); cleared when the lines change.
    pub variance_approved_by: String,
    /// Of a bill of a purchase order: the entry that books price
    /// differences and other charges out of GR/IR clearing.
    pub match_journal_id: Option<Id>,
    /// Freight, duty and other landed costs: the goods receipts whose goods
    /// the bill's costs are added to.
    pub landed_receipts: Vec<LandedLine>,
    /// How they are shared: "ByValue", "ByQuantity" (empty: company settings).
    pub landed_split: String,
    /// The entry that moved the landed cost into stock (and cost of goods sold).
    pub landed_journal_id: Option<Id>,
    /// The payment term and its early-payment discounts (see [`Invoice`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub payment_term: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub early_pct: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub early_until: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub early2_pct: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub early2_until: String,
    /// Not to be paid for now (disputed): left out of payment runs.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub payment_block: bool,
    /// When the bill was put into a payment file.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub payment_run: String,
    /// The currency of the document (ISO 4217; empty: the company's). Its
    /// lines, totals and what was paid are in it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
    /// Units of the company's currency for one unit of `currency` (0: not
    /// fixed yet). Fixed when the document is posted: the rate entered, else
    /// the rate of its date (Company settings → Currencies).
    #[serde(skip_serializing_if = "is_zero")]
    pub exchange_rate: f64,
    /// Of a posted document in another currency: its total and what of it
    /// was settled, in the company's currency at the values booked.
    #[serde(skip_serializing_if = "is_zero")]
    pub company_total: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub paid_company: f64,
    /// An invoice the vendor sent in the supplier portal: the portal account
    /// that sent it (the vendor sees the draft while staff check it).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub portal_by: String,
}

/// A goods receipt a landed cost is added to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LandedLine {
    pub receipt_id: Option<Id>,
}

impl Bill {
    pub fn total(&self) -> f64 {
        totals(&self.lines).2
    }
    /// What the company still owes on a bill (a credit note owes nothing).
    pub fn open_amount(&self) -> f64 {
        match self.status {
            InvoiceStatus::Posted | InvoiceStatus::Partial if !self.credit_note => round2(self.total() - self.paid),
            _ => 0.0,
        }
    }
    /// What is left of a vendor credit note to use (account 1450).
    pub fn credit_left(&self) -> f64 {
        match self.status {
            InvoiceStatus::Posted | InvoiceStatus::Partial if self.credit_note => round2(self.total() - self.paid),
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
    /// The company's bank, cash or card account (its code in Company
    /// settings → Finance; empty: the default bank account).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bank_account: String,
    /// Money (Bank), or a settlement without money: an early-payment
    /// discount, a write-off, or customer credit set against the invoice.
    pub kind: PaymentKind,
    /// Of an unapplied payment, a reversal or a refund: the customer or vendor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor_id: Option<Id>,
    /// Of an unapplied customer payment (customer credit, account 2150):
    /// what of it was set against invoices since.
    #[serde(skip_serializing_if = "is_zero")]
    pub applied: f64,
    /// The payment that reversed this one (it no longer settles its document).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reversed_by_payment: Option<Id>,
    /// Of a reversal: the payment it reverses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reverses_payment: Option<Id>,
    /// Of a payment of a document in another currency: that currency (the
    /// amount is in it), what the bank booked in the company's currency, and
    /// the value the settled part of the document was booked at. Their
    /// difference was booked as a realized exchange gain or loss.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub amount_company: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub settled_company: f64,
}

impl Payment {
    /// Money that moved through a bank, cash or card account.
    pub fn is_bank(&self) -> bool {
        self.kind == PaymentKind::Bank
    }
    /// Whether it still settles its document (it was not reversed).
    pub fn settles(&self) -> bool {
        self.reversed_by_payment.is_none()
    }
    /// What the customer or vendor really paid (not a discount or write-off).
    pub fn received(&self) -> bool {
        matches!(self.kind, PaymentKind::Bank | PaymentKind::Credit) && self.settles()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Asset {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// The asset class (Company settings → Finance): its accounts and useful life.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub asset_class: String,
    /// The bill (and its line, from 0) the asset was bought with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bill_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bill_line: Option<u32>,
    /// Sold or scrapped: when, for how much (net), and the entry that took
    /// it out of the books.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub disposed_on: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub proceeds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disposal_journal_id: Option<Id>,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// How sales to the customer are taxed: the tax codes of its lines follow it.
    pub tax_position: crate::tax::TaxPosition,
    /// A public authority: its invoices need its buyer reference (routing ID).
    pub public_sector: bool,
    /// The reference the customer wants on e-invoices (for public
    /// authorities their routing ID).
    pub buyer_reference: String,
    /// The customer number, given from the format in Company settings when
    /// empty.
    pub number: String,
    /// Billing, shipping and other addresses (the default of each kind is
    /// used on new documents; without any, the address above).
    pub addresses: Vec<Address>,
    /// The language of printed documents and e-mails (`en`, `de`; empty: the
    /// company's default).
    pub language: String,
    /// The payment term (its code in Company settings → Finance; empty: the
    /// company's default).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub payment_term: String,
    /// The customer pays by SEPA direct debit under the mandate they signed
    /// (see [`SepaMandate`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mandate_active: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mandate_reference: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mandate_signed_on: String,
    pub mandate_scheme: MandateScheme,
    pub mandate_sequence: MandateSequence,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mandate_iban: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mandate_bic: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mandate_holder: String,
    /// The currency of the documents (ISO 4217; empty: the company's).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
}

impl Customer {
    /// The customer's direct debit mandate.
    pub fn mandate(&self) -> SepaMandate {
        SepaMandate {
            active: self.mandate_active,
            reference: self.mandate_reference.clone(),
            signed_on: self.mandate_signed_on.clone(),
            scheme: self.mandate_scheme,
            sequence: self.mandate_sequence,
            iban: self.mandate_iban.clone(),
            bic: self.mandate_bic.clone(),
            holder: self.mandate_holder.clone(),
        }
    }
}

/// A SEPA direct debit mandate the customer signed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SepaMandate {
    /// Invoices of the customer are collected by direct debit.
    pub active: bool,
    /// The mandate reference (unique per creditor).
    pub reference: String,
    /// When the customer signed it (`YYYY-MM-DD`).
    pub signed_on: String,
    pub scheme: MandateScheme,
    /// First or recurring: set to recurring after the first collection.
    pub sequence: MandateSequence,
    /// The customer's account.
    pub iban: String,
    pub bic: String,
    /// The account holder, when not the customer.
    pub holder: String,
}

impl SepaMandate {
    pub fn is_empty(&self) -> bool {
        *self == SepaMandate::default()
    }
}

/// An address of a customer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Address {
    pub kind: AddressKind,
    /// The recipient or a name for the address ("Warehouse Hamburg").
    pub name: String,
    pub street: String,
    pub postcode: String,
    pub city: String,
    pub country: String,
    /// The default address of its kind.
    pub is_default: bool,
}

impl Address {
    /// The address as printed, one part per line.
    pub fn text(&self, company: &str) -> String {
        let place = format!("{} {}", self.postcode.trim(), self.city.trim()).trim().to_string();
        let mut lines: Vec<&str> = Vec::new();
        let name = if self.name.trim().is_empty() { company.trim() } else { self.name.trim() };
        for l in [name, self.street.trim(), place.as_str(), self.country.trim()] {
            if !l.is_empty() {
                lines.push(l);
            }
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SalesOrder {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Where the goods go (empty: the customer's address).
    pub ship_address: String,
    /// The rest of a partly delivered order will not be delivered (the
    /// back order was closed).
    pub back_order_closed: bool,
    /// The customer's own reference (their purchase order number).
    pub customer_reference: String,
    /// The person at the customer the quote or order is for.
    pub contact_id: Option<Id>,
    /// The salesperson (none: the customer's owner, else who entered it).
    pub owner_id: Option<Id>,
    /// Bill-to address as printed, copied from the customer's default
    /// billing address (see [`Invoice::billing_address`]).
    pub billing_address: String,
    /// A quotation is valid until this day; then it expires.
    pub valid_until: String,
    /// The version of a revised quotation (1 for the first).
    pub version: u32,
    /// A revised quotation: the version it replaces, and of a replaced one
    /// the version that replaced it.
    pub supersedes_id: Option<Id>,
    pub superseded_by_id: Option<Id>,
    /// Customer portal: the day the quotation was shown there (empty: not
    /// shown; orders always are), and the customer's answer: which portal
    /// account gave it, when it was accepted (with the full name typed as
    /// the signature) or declined (and why).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub portal_shared_on: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub answered_by: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub accepted_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub signed_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub declined_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub decline_reason: String,
    /// The currency of the document (ISO 4217; empty: the company's). Its
    /// lines, totals and what was paid are in it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
    /// Units of the company's currency for one unit of `currency` (0: not
    /// fixed yet). For information: its invoices are posted at the rate of their date.
    #[serde(skip_serializing_if = "is_zero")]
    pub exchange_rate: f64,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Consent to keep and use the person's data: when, how it was given
    /// (web form, event, phone …) and for what.
    pub consent_on: String,
    pub consent_source: String,
    pub consent_purpose: String,
    /// Personal data removed on this day (it stays for statistics).
    pub anonymized_on: String,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Consent to keep and use the person's data (see [`Lead::consent_on`]).
    pub consent_on: String,
    pub consent_source: String,
    pub consent_purpose: String,
    /// Personal data removed on this day.
    pub anonymized_on: String,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// When the owner is reminded (`YYYY-MM-DDTHH:MM`; empty: no reminder).
    /// The reminder shows among their notifications from then on, until the
    /// activity is done.
    pub remind_at: String,
    /// Meetings: the contacts taking part (the main contact is `contact_id`).
    pub attendee_ids: Vec<Id>,
    /// Meetings: colleagues taking part.
    pub attendee_user_ids: Vec<Id>,
    /// Meetings: where (an address, a room or a video link).
    pub location: String,
}

/// A customer service request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Case {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// How purchases from the vendor are taxed (reverse charge, intra-EU).
    pub tax_position: crate::tax::TaxPosition,
    /// Where the vendor's bills are booked when their lines name no account.
    pub expense_account_id: Option<Id>,
    /// The vendor number, given from the format in Company settings when empty.
    pub number: String,
    /// The vendor's bank account, for SEPA credit transfers.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub iban: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bic: String,
    /// The payment term (its code in Company settings → Finance).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub payment_term: String,
    /// The currency of the documents (ISO 4217; empty: the company's).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PurchaseOrder {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// The rest of a partly received order will not come (the back order
    /// was closed).
    pub back_order_closed: bool,
    /// The currency of the document (ISO 4217; empty: the company's). Its
    /// lines, totals and what was paid are in it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
    /// Units of the company's currency for one unit of `currency` (0: not
    /// fixed yet). Fixed when the order goes to the vendor: its goods are received at
    /// this rate.
    #[serde(skip_serializing_if = "is_zero")]
    pub exchange_rate: f64,
    /// What the vendor answered in the supplier portal: its confirmation,
    /// the delivery date and shipment notices (see [`crate::supplier_portal`]).
    #[serde(skip_serializing_if = "crate::supplier_portal::SupplierAnswer::is_empty")]
    pub supplier: crate::supplier_portal::SupplierAnswer,
}

// ─────────────────────────── inventory ───────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Product {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Tax codes for sales and purchases of the product (empty: by its rate).
    pub sales_tax_code: String,
    pub purchase_tax_code: String,
    /// Where its sales and purchases are booked (none: the standard accounts).
    pub revenue_account_id: Option<Id>,
    pub expense_account_id: Option<Id>,
    /// Stock kept by lot or by serial number.
    pub tracking: Tracking,
    /// Other units it is bought or sold in, with how many stock units each holds.
    pub units: Vec<ProductUnit>,
    /// The unit of purchase and sales lines (empty: the stock unit).
    pub purchase_unit: String,
    pub sales_unit: String,
    /// Planning: stock to keep at least, the smallest order, and the
    /// multiple orders are rounded up to (all in stock units, 0: none).
    pub safety_stock: f64,
    pub min_order_qty: f64,
    pub order_multiple: f64,
}

/// Another unit of a product: `factor` stock units in one `unit`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProductUnit {
    pub unit: String,
    pub factor: f64,
    /// The barcode on the package of this unit.
    pub barcode: String,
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
    /// The lot or serial number (products tracked by lot or serial).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lot: String,
    /// When the lot expires.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub expiry_date: String,
    /// The bin (storage location) in the warehouse.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bin: String,
    /// The delivery, goods receipt or count that moved the goods.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub document: String,
}

/// A product and quantity moved by a stock transfer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferLine {
    pub product_id: Option<Id>,
    pub quantity: f64,
    /// The lot, or the serial numbers (one per piece), that are moved
    /// (empty: goods without a lot).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lot: String,
    /// The bin they are taken from in the source warehouse, and the bin
    /// they go into in the destination (empty: no bin).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from_bin: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub to_bin: String,
}

/// Goods moved from one warehouse to another. Completing it writes paired
/// stock moves (out of one warehouse, into the other) at the average cost;
/// nothing is posted, as the value stays in the inventory account. With
/// two steps (company settings), the goods are in transit between shipping
/// and receiving: their moves then have no warehouse.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transfer {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub number: String,
    pub date: String,
    pub from_warehouse_id: Option<Id>,
    pub to_warehouse_id: Option<Id>,
    pub lines: Vec<TransferLine>,
    pub status: TransferStatus,
    /// When the goods left the source warehouse.
    pub shipped_on: String,
    /// When they arrived in the destination warehouse.
    pub received_on: String,
    /// The transfer this one takes back (a counter-transfer).
    pub reverses_id: Option<Id>,
    /// The counter-transfer that took this one back.
    pub reversed_by_id: Option<Id>,
    pub notes: String,
}

/// A line of a delivery or goods receipt: how much of an order line goes
/// out or comes in, in the order line's unit, with its lot and bin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShipLine {
    /// The order line (position on the order, from 0). None: a product
    /// not on the order (only on drafts; refused when done).
    pub order_line: Option<u32>,
    pub product_id: Option<Id>,
    pub description: String,
    pub quantity: f64,
    /// The order line's unit (empty: the stock unit) and stock units in one.
    pub unit: String,
    pub unit_factor: f64,
    /// Lot or serial number(s): several serial numbers separated by commas
    /// or spaces, one per piece.
    pub lot: String,
    pub expiry_date: String,
    pub bin: String,
    /// Of a done goods receipt line: the cost of one stock unit.
    pub unit_cost: f64,
}

impl ShipLine {
    /// The quantity in the product's stock unit.
    pub fn stock_quantity(&self) -> f64 {
        self.quantity * if self.unit_factor > 0.0 { self.unit_factor } else { 1.0 }
    }
}

/// Goods sent to a customer for a sales order: a delivery note. Several
/// deliveries may ship one order bit by bit; what is left is the back order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Delivery {
    pub id: Id,
    pub number: String,
    pub sales_order_id: Option<Id>,
    pub customer_id: Option<Id>,
    pub date: String,
    pub warehouse_id: Option<Id>,
    pub status: ShipStatus,
    /// Where the goods go (printed on the delivery note).
    pub ship_address: String,
    pub carrier: String,
    pub tracking_number: String,
    pub lines: Vec<ShipLine>,
    pub notes: String,
    /// The packages the goods go in (warehouse mode: packing).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<crate::picking::Package>,
}

/// Goods received for a purchase order, or (`receipt_id` set) sent back to
/// the vendor from an earlier receipt.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Receipt {
    pub id: Id,
    pub number: String,
    pub purchase_order_id: Option<Id>,
    pub vendor_id: Option<Id>,
    pub date: String,
    pub warehouse_id: Option<Id>,
    pub status: ShipStatus,
    /// The vendor's delivery note number.
    pub vendor_reference: String,
    /// A return to the vendor: the receipt whose goods go back.
    pub receipt_id: Option<Id>,
    /// Of a return of goods already billed: the vendor credit note drafted for it.
    pub bill_id: Option<Id>,
    /// The goods were received into quarantine, to wait for their inspection.
    pub quarantine: bool,
    pub lines: Vec<ShipLine>,
    pub journal_id: Option<Id>,
    pub notes: String,
}

impl Receipt {
    /// A return to the vendor rather than a receipt.
    pub fn is_return(&self) -> bool {
        self.receipt_id.is_some()
    }
}

/// A counted line of a stock count.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CountLine {
    pub product_id: Option<Id>,
    pub lot: String,
    pub bin: String,
    /// In stock when the count began (a snapshot).
    pub expected: f64,
    /// What was counted (none: not counted yet; left as it is).
    pub counted: Option<f64>,
}

/// A physical stock count of a warehouse (all products, or one category or bin).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StockCount {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub number: String,
    pub date: String,
    pub warehouse_id: Option<Id>,
    /// Only products of this category (empty: all).
    pub category: String,
    /// Only this bin (empty: all).
    pub bin: String,
    pub status: CountStatus,
    pub lines: Vec<CountLine>,
    pub journal_id: Option<Id>,
    pub notes: String,
}

/// A vendor's price for a product: their item number, price, smallest order
/// and delivery time.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VendorPrice {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub vendor_id: Option<Id>,
    pub product_id: Option<Id>,
    pub vendor_sku: String,
    /// Net price of one `unit`.
    pub price: f64,
    /// The unit the price is for (empty: the stock unit).
    pub unit: String,
    /// The price applies from this quantity (in `unit`).
    pub min_qty: f64,
    pub lead_time_days: u32,
    pub valid_to: String,
    pub notes: String,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub name: String,
    pub product_id: Option<Id>,
    pub quantity: f64,
    pub components: Vec<BomLine>,
    pub notes: String,
    /// The engineering revision (given when empty: the next one of the same
    /// product and name; see [`crate::production`]).
    pub revision: u32,
    /// From this day on it replaces the revisions before it for work orders
    /// that start (empty: it replaces none).
    pub valid_from: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkOrder {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub number: String,
    pub bom_id: Option<Id>,
    pub quantity: f64,
    pub warehouse_id: Option<Id>,
    pub planned_date: String,
    pub status: WoStatus,
    pub notes: String,
    /// The routing whose operations it is made by (empty: the one valid when
    /// it starts, if the product has one; see [`crate::production`]).
    pub routing_id: Option<Id>,
    /// The operations, copied from the routing when it started. None: made
    /// without a routing, in one step (as before routings).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<crate::production::WoOperation>,
    /// Good units taken into stock so far, and units scrapped.
    pub produced: f64,
    pub scrapped: f64,
    /// Standard cost of a good unit, and its materials, fixed when it started.
    pub standard_cost: f64,
    pub standard_material: f64,
}

// ─────────────────────────────── HR ──────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Department {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Public holidays: a region code (empty: the company's).
    pub region: String,
    /// Contract hours per week (0: the company's usual hours).
    pub weekly_hours: f64,
    /// Working weekdays, 1 = Monday … 7 = Sunday, such as `12345` (empty:
    /// the company's usual days).
    pub work_days: String,
    pub contract_type: ContractTerm,
    /// A fixed-term contract ends on this day.
    pub contract_until: String,
    pub probation_until: String,
}

impl Employee {
    pub fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name).trim().to_string()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeaveRequest {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub employee_id: Option<Id>,
    pub kind: LeaveKind,
    pub start_date: String,
    pub end_date: String,
    pub days: f64,
    pub reason: String,
    pub status: Approval,
    /// Starts at noon / ends at noon: half a day less each.
    pub half_day_start: bool,
    pub half_day_end: bool,
    /// HR entered the days by hand; otherwise they are counted from the
    /// dates (working days of the employee, without public holidays).
    pub manual_days: bool,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// When the claim was paid out to the employee (empty: not yet).
    pub paid_on: String,
    pub kind: ExpenseKind,
    /// Mileage: kilometres driven and the rate per km (from the company
    /// settings when left at 0).
    pub distance_km: f64,
    pub km_rate: f64,
    /// Per diem: the country (or zone) of the rate table, full days and
    /// days of arrival or departure.
    pub per_diem_country: String,
    pub full_days: u32,
    pub partial_days: u32,
    /// VAT included in the receipt (optional).
    pub vat_amount: f64,
    /// The VAT booked as input tax when the claim was approved.
    pub vat_reclaimed: f64,
}

impl ExpenseClaim {
    /// Approved and booked, but not paid out yet.
    pub fn to_pay(&self) -> bool {
        self.status == Approval::Approved && self.journal_id.is_some() && self.paid_on.is_empty()
    }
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// The cost center of its invoice and bill lines.
    pub cost_center_id: Option<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// The company's bank account the statement is of (its code; empty: the
    /// default bank account).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bank_account: String,
    /// The value date, when the bank gives one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value_date: String,
    /// Who paid or was paid, as the bank names them, and their IBAN.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub counterparty: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub counterparty_iban: String,
    /// Every payment this line settled (one line can pay several invoices
    /// and bills); `payment_id` is the first of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub payment_ids: Vec<Id>,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub name: String,
    /// Discount on every product that has no line of its own.
    pub discount_pct: f64,
    pub valid_from: String,
    pub valid_to: String,
    pub active: bool,
    pub lines: Vec<PriceListLine>,
    pub notes: String,
    /// The currency of its prices (empty: the company's). Documents in
    /// another currency take the products' prices converted at the rate of
    /// their date.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
}

/// Goods sent back by a customer (RMA) and the credit for them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReturnOrder {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// A credit note only: no goods come back (a price reduction, a
    /// service not delivered, goodwill). Its lines are amounts to credit, not
    /// lines taken back from the invoice.
    pub credit_only: bool,
    /// The number of the credit note, given when it is issued.
    pub credit_number: String,
    /// The currency of the return (its invoice's; empty: the company's) and
    /// the rate its credit note is booked at (the invoice's). Of a return in
    /// another currency, `customer_credit` and `refunded` are in the
    /// company's currency: they are money on account 2150.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub exchange_rate: f64,
}

/// A recurring agreement: service, subscription, maintenance or support.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contract {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// The currency it is billed in (empty: the company's).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub number: String,
    pub date: String,
    pub kind: InspectionKind,
    pub product_id: Option<Id>,
    pub purchase_order_id: Option<Id>,
    /// The goods receipt it checks (goods in quarantine wait for it).
    pub receipt_id: Option<Id>,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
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

/// The terms of employment from a date on: job, pay, hours and contract.
/// The newest entry that has started is what the employee record shows;
/// payroll pays each day of a month by the entry valid that day.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Employment {
    pub id: Id,
    pub employee_id: Option<Id>,
    pub valid_from: String,
    pub job_title: String,
    pub department_id: Option<Id>,
    pub manager_id: Option<Id>,
    pub employment_type: EmploymentType,
    pub contract_type: ContractTerm,
    pub contract_until: String,
    pub probation_until: String,
    /// Annual salary.
    pub salary: f64,
    /// Hours per week (0: the company's usual hours).
    pub weekly_hours: f64,
    /// Working weekdays, 1 = Monday … 7 = Sunday (empty: the company's).
    pub work_days: String,
    pub annual_leave_days: f64,
    /// Why: a raise, a promotion, a new contract …
    pub reason: String,
}

/// A day off for the company (or a region), on top of the public holidays
/// of the templates, or a template holiday that is worked after all.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Holiday {
    pub id: Id,
    pub date: String,
    pub name: String,
    /// A region code; empty: everybody.
    pub region: String,
    /// Only half a day off (Christmas Eve, New Year's Eve).
    pub half_day: bool,
    /// Not a day off after all: a template holiday that is worked.
    pub working_day: bool,
}

/// Time worked on a day: clock times and a break, or just the hours.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attendance {
    pub id: Id,
    pub employee_id: Option<Id>,
    pub date: String,
    /// `HH:MM`, or empty when only the hours are entered.
    pub clock_in: String,
    pub clock_out: String,
    pub break_minutes: u32,
    pub hours: f64,
    pub note: String,
}

/// A course taken, or a certificate or licence held.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Training {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub employee_id: Option<Id>,
    pub title: String,
    pub kind: TrainingKind,
    pub provider: String,
    pub issued_on: String,
    /// Empty: does not expire.
    pub valid_until: String,
    pub cost: f64,
    pub notes: String,
}

/// Somebody leaves: when, why, and what happens with their vacation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Termination {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub employee_id: Option<Id>,
    /// When notice was given.
    pub notice_date: String,
    /// The last working day.
    pub exit_date: String,
    pub reason: ExitReason,
    pub initiated_by: ExitInitiator,
    /// HR only.
    pub rehire: Rehire,
    pub unused_leave: ExitLeave,
    /// Vacation days left on the last working day (worked out when saved).
    pub leave_days_left: f64,
    /// When the offboarding checklist was created.
    pub checklist_on: String,
    /// HR only.
    pub notes: String,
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
