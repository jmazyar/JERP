//! # jerp-core
//!
//! The heart of JERP. Everything that is *business* lives here, in plain Rust,
//! with no UI and no I/O:
//!
//! * [`model`]   – all entities (customers, invoices, employees, candidates …)
//! * [`records`] – validation and workflow guards for each entity
//! * [`db`]      – the [`Database`] aggregate, the command processor and
//!   reading data files
//! * [`validation`] – the rules every write must pass; [`integrity`] – a
//!   full health check of the books and records
//! * [`table`]   – record lists that journal what a command changed, so it
//!   can be validated, stored ([`store`]) and taken back cheaply
//! * [`accounting`] – finance settings: bank, cash and card accounts,
//!   payment terms, dunning levels, matching rules, the accounts of each
//!   role, fiscal year, asset classes and recurring entries;
//!   [`banking`] – bank statements (CAMT.053, MT940, CSV), matching open
//!   items, reversals and write-offs, payment runs and direct debits (SEPA)
//!   and dunning; [`ledger`] – year-end closing, accruals and deferred
//!   revenue, fixed assets from bills, the general ledger, statements of
//!   account, cash flow and the exports for tax advisers and auditors
//! * [`finance`], [`sales`], [`supply`], [`people`], [`hiring`] – the
//!   workflows of each business area (posting, order to cash, purchasing and
//!   manufacturing, payroll, recruiting)
//! * [`hr`] – dated terms of employment, working days and public holidays
//!   ([`holidays`]), leave balances, overtime, leavers, certificates and
//!   travel expenses
//! * [`payroll`] – payroll by the rules of a country, templates and payment
//!   files; [`payroll_import`] reads the results of a payroll provider
//! * [`tax`]     – tax codes, tax positions, VAT IDs, the VAT return by box,
//!   the EU sales list and the legal details of invoices; [`einvoice`] –
//!   e-invoices (EN 16931 in CII and UBL), written and read
//! * [`forecast`] – the 13-week cash forecast: open invoices and bills,
//!   contracts, salaries, VAT, recurring entries and planned items, week by week
//! * [`money`]   – exact decimal arithmetic and rounding for amounts;
//!   [`currency`] – other currencies, exchange rates, exchange differences
//!   and the revaluation of open items; [`fx_bank`] – bank accounts in
//!   other currencies, vendor credit notes and customer credit in them
//! * [`numbering`] – document numbers given when invoices, credit notes and
//!   bills are posted, from sequences without gaps
//! * [`store`]   – saving the data as individual records (SQLite on desktop);
//!   [`sync`] – sending a screen only what changed
//! * [`util`]    – ISO dates and accounting periods
//! * [`reports`] – financial statements, aging, KPIs, stock levels
//! * [`crm`]     – lead conversion, quotes from opportunities, forecasts
//!   and service cases
//! * [`customers`] – customer and vendor numbers, addresses, quotation
//!   validity and versions, merging duplicates, personal data (export,
//!   anonymization, retention) and meetings as calendar files;
//!   [`sales_analysis`] – revenue, cost and margin by customer, product,
//!   category, salesperson or month; [`lang`] – the languages of documents
//! * [`stock`]   – order progress and back orders, units of measure, lots,
//!   serial numbers, bins, reservation, stock counts, vendor prices and the
//!   inventory reports; [`logistics`] – deliveries, goods receipts, returns
//!   to vendors, three-way matching of bills and landed costs
//! * [`ops`]     – bank reconciliation, dunning, budgets, VAT, price lists,
//!   returns, contracts, requisitions, MRP, maintenance, project billing
//! * [`import`]  – bringing master data and opening balances over from a
//!   previous system (CSV files)
//! * [`files`]   – documents attached to records: checking uploaded files,
//!   who may see them, and which stored contents a command released
//! * [`schema`]  – field metadata used to render generic forms and tables
//! * [`seed`]    – realistic demo data
//! * [`automation`] – e-mail of documents, notifications, the daily jobs
//!   of a company server, sign-in security and the history of changes
//! * [`auth`]    – password hashing, role based access control and the
//!   data each role may see
//! * [`portal`]  – the customer portal: contacts of a customer who sign in
//!   on the company server, see their own documents and answer quotations
//! * [`supplier_portal`] – the supplier portal: contacts of a vendor who
//!   quote for requests, confirm orders, announce shipments and send invoices
//! * [`workday`] – My day, everybody's own work list, and the management
//!   exceptions
//! * [`custom_fields`] – fields of your own that administrators add to
//!   records
//! * [`scanning`] – warehouse mode for handheld scanners: what a scanned
//!   code stands for, and receiving, putting away, picking, packing,
//!   shipping, counting and returns by scanning; [`picking`] – put-away
//!   bins, pick lists and packages; [`code128`] – barcodes for labels
//! * [`workflows`] – workflow rules of your own ("when … if … then …")
//!   that administrators set up without code
//! * [`rfq`]     – requests for quotation to several vendors, comparing
//!   their quotes, awarding them to purchase orders, and vendor scorecards
//! * [`production`] – work centers, routings and their revisions, the
//!   operations of work orders, capacity planning and production costing
//!   (work in progress, standard cost and variances)
//!
//! The same crate is compiled natively (inside the Tauri backend) and to
//! WebAssembly (inside the browser build), so every platform runs the exact
//! same rules.

pub mod accounting;
pub mod addons;

/// When this build was made (`YYYY-MM-DD`), set by the release workflow
/// through `JERP_BUILD`: there are no version numbers, the one release is
/// "latest". `None`: built elsewhere (a developer's machine, the checks).
pub const BUILD: Option<&str> = match option_env!("JERP_BUILD") {
    Some(date) if !date.is_empty() => Some(date),
    _ => None,
};

/// [`BUILD`] for people: "built 2026-12-31", or "development build".
pub fn build_label() -> String {
    match BUILD {
        Some(date) => format!("built {date}"),
        None => "development build".to_string(),
    }
}
pub mod auth;
pub mod automation;
pub mod banking;
pub mod branding;
pub mod code128;
pub mod crm;
pub mod currency;
pub mod custom_fields;
pub mod customers;
pub mod db;
pub mod einvoice;
pub mod files;
pub mod finance;
pub mod forecast;
pub mod fx_bank;
pub mod hiring;
pub mod holidays;
pub mod hr;
pub mod import;
pub mod integrity;
pub mod lang;
pub mod ledger;
pub mod logistics;
pub mod model;
pub mod money;
pub mod numbering;
pub mod ops;
pub mod payroll;
pub mod payroll_import;
pub mod people;
pub mod picking;
pub mod portal;
pub mod prefs;
pub mod production;
pub mod records;
pub mod reports;
pub mod rfq;
pub mod sales;
pub mod sales_analysis;
pub mod scanning;
pub mod schema;
pub mod seed;
pub mod stock;
pub mod store;
pub mod supplier_portal;
pub mod supply;
pub mod sync;
pub mod tax;
pub mod table;
pub mod util;
pub mod validation;
pub mod workday;
pub mod workflows;

pub use accounting::{
    default_dunning_levels, role_info, AccountRole, AssetClass, BankAccount, ChartTemplate, CsvProfile, DunningLevel, FinanceAction, FinanceSettings, ItemRest,
    LineRest, MatchRule, PaymentTerm, RecurringEntry, RecurringLine, RoleAccount, RoleInfo, SettleItem, YearEnd, ROLES,
};
pub use auth::*;
pub use banking::{parse_camt053, parse_csv_statement, parse_mt940, DebitProposal, DunningRow, MatchSuggestion, PaymentProposal, StatementLine};
pub use ledger::{months_between, CashFlow, ChecklistItem, ExportFile, GeneralLedger, GlRow, PartnerLine, PartnerStatement};
pub use automation::*;
pub use crm::*;
pub use customers::{default_stages, SalesSettings, StageSetting, MERGEABLE};
pub use currency::{check_currency_settings, is_iso_code, parse_rates, CurrencySettings, ExchangeRate, REVALUATION_SOURCE};
pub use custom_fields::{CustomField, CustomType, CustomValues};
pub use db::*;
pub use files::{FileLimits, NewFile};
pub use forecast::{
    check_cash_forecast_settings, week_start, CashCategory, CashForecast, CashForecastOptions, CashForecastSettings, CashItem, CashScenario, CashWeek, PlannedCash,
    PlannedRepeat, VatFilingPeriod, FORECAST_WEEKS,
};
pub use hiring::*;
pub use holidays::{easter, public_holidays, region_name, HOLIDAY_REGIONS};
pub use hr::{CertificateAlert, HrSettings, LeaveBalance, LeavePolicy, Overtime, OWN_DETAILS, SELF_SERVICE};
pub use import::{read_csv, CellType, ColumnMatch, CsvTable, ImportColumn, ImportKind, ImportReport, RowAction, RowResult, MAX_IMPORT_ROWS, OPENING_ACCOUNT};
pub use model::*;
pub use numbering::{format_number, DocSeq};
pub use ops::*;
pub use payroll::{iban, payroll_templates, PayrollRun, SalaryTransfer};
pub use payroll_import::{PayrollFile, PayrollInput, PayrollLine};
pub use records::{Hooks, Record};
pub use reports::*;
pub use rfq::{LineComparison, LineOffer, QuoteComparison, QuoteLine, QuoteSummary, Rfq, RfqAward, RfqLine, RfqVendor, VendorScorecard, VendorQuote, DEFAULT_RFQ_NUMBER};
pub use sales_analysis::{SalesGroup, SalesRow};
pub use schema::*;
pub use stock::{serials, StockAgeRow, LineProgress, LotRow, MovementRow, TraceRow, ValuationRow, STOCK_AGE_BUCKETS, PRICE_VARIANCE, QUARANTINE_BIN};
pub use sync::{Delta, SyncResult};
pub use picking::{natural_cmp, Package, PackedItem, PickFor, PickLine, PickList, PickShortage, PickedLine, PutAwayReason, PutAwaySuggestion};
pub use scanning::{ReturnDisposition, ScanContext, ScanHit, ScanWant, WarehouseAction};
pub use portal::{PortalAction, PortalSummary};
pub use supplier_portal::{NoticeLine, QuoteForm, ShipmentNotice, SupplierAction, SupplierAnswer, SupplierSummary};
pub use production::{
    forward_schedule, CapacityBoard, CenterLoad, LoadCell, OpEntry, OpLoad, OpStatus, OperationReport, PlannedOp, PlannedOrder, ProductionAction, ProductionPlan, Routing,
    RoutingOperation, Slot, StdCost, WoCosts, WoOperation, WorkCenter, WorkCenterEquipment, PLANNING_HORIZON_DAYS, PRODUCTION_SOURCE, short_day,
};
pub use prefs::{DateFormat, StartPage, Theme, UserPrefs};
pub use einvoice::{EInvoiceData, EInvoiceImport};
pub use tax::{
    check_vat_id, country_iso, legal_footer, legal_problems, normalize_vat_id, vat_breakdown, DimensionRow, EInvoiceFormat, EuSalesRow, LegalSettings,
    TaxCode, TaxKind, TaxMapping, TaxPosition, TaxRole, TaxSettings, TaxTag, TaxTemplate, VatBoxReport, VatBoxRow, VatCodeRow,
};
pub use integrity::{AreaReport, Finding, IntegrityReport, Severity};
pub use workday::{Urgency, WorkArea, WorkItem, WorkRecord};
pub use workflows::{
    rule_fields, rule_kinds, status_field, statuses_of, ActionKind, ConditionOp, Recipient, RuleAction, RuleCondition, RuleField, RuleLogEntry, RuleMail, RuleTest,
    RuleTrigger, WorkflowRule, WorkflowSettings, WorkflowState,
};
