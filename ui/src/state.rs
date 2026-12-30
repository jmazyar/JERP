//! Global application state, navigation and the command runner.

use std::sync::Arc;

use jerp_core::{Command, Database, EntityKind, Id, ImportKind, Module, Outcome, PaymentDirection, Role, User};
use leptos::prelude::*;
use serde_json::Value;

use crate::api;

// ───────────────────────────── pages ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Dashboard,
    Leads,
    Opportunities,
    Customers,
    Contacts,
    Activities,
    Campaigns,
    Forecast,
    Cases,
    SalesOrders,
    Vendors,
    PurchaseOrders,
    Products,
    Stock,
    StockMoves,
    Transfers,
    Warehouses,
    Boms,
    WorkOrders,
    Invoices,
    Bills,
    Payments,
    Journal,
    Accounts,
    CostCenters,
    Reports,
    Assets,
    Employees,
    Departments,
    Leave,
    Expenses,
    Payroll,
    Pipeline,
    Jobs,
    Candidates,
    Interviews,
    Careers,
    Projects,
    Board,
    Timesheets,
    Users,
    Settings,
    Data,
    Audit,
    // added with the full ERP / CRM feature set
    Calendar,
    Approvals,
    ReportBuilder,
    Contracts,
    PriceLists,
    Returns,
    Quotas,
    Knowledge,
    Requisitions,
    Planning,
    Inspections,
    Equipment,
    Maintenance,
    Bank,
    Budgets,
    /// The 13-week cash forecast (Finance).
    CashForecast,
    Reviews,
    Offers,
    EmailTemplates,
    RecruitingReports,
    PayrollRules,
    PayItems,
    // operations & data health
    Integrity,
    ServerConsole,
    // people: history, holidays, working time, certificates, leavers, org chart
    EmploymentHistory,
    Holidays,
    WorkingTime,
    Trainings,
    Leavers,
    OrgChart,
    // deliveries, receipts, counts, vendor prices, inventory reports
    Deliveries,
    Receipts,
    StockCounts,
    VendorPrices,
    InventoryReports,
    // requests for quotation and the vendors' quotes
    Rfqs,
    VendorQuotes,
    // self-service: the signed-in employee's own time off, expenses, pay …
    Me,
    // everybody's own work list, and the management exceptions
    MyDay,
    // routings, work centers and the capacity board
    Production,
    WorkCenters,
    Routings,
    // warehouse mode for handheld scanners and phones
    WarehouseMode,
}

pub struct PageInfo {
    pub slug: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    pub module: Module,
}

impl Page {
    pub const ALL: [Page; 87] = [
        Page::Dashboard, Page::Leads, Page::Opportunities, Page::Customers, Page::Contacts,
        Page::Activities, Page::Campaigns, Page::Forecast, Page::Cases, Page::SalesOrders, Page::Vendors,
        Page::PurchaseOrders, Page::Products, Page::Stock, Page::StockMoves, Page::Transfers, Page::Warehouses,
        Page::Boms, Page::WorkOrders, Page::Invoices, Page::Bills, Page::Payments, Page::Journal,
        Page::Accounts, Page::CostCenters, Page::Reports, Page::Assets, Page::Employees,
        Page::Departments, Page::Leave, Page::Expenses, Page::Payroll, Page::PayItems, Page::PayrollRules, Page::Pipeline, Page::Jobs,
        Page::Candidates, Page::Interviews, Page::Careers, Page::Projects, Page::Board,
        Page::Timesheets, Page::Users, Page::Settings, Page::Data, Page::Audit,
        Page::Calendar, Page::Approvals, Page::ReportBuilder, Page::Contracts, Page::PriceLists,
        Page::Returns, Page::Quotas, Page::Knowledge, Page::Requisitions, Page::Planning,
        Page::Inspections, Page::Equipment, Page::Maintenance, Page::Bank, Page::Budgets, Page::CashForecast, Page::Reviews,
        Page::Offers, Page::EmailTemplates, Page::RecruitingReports, Page::Integrity, Page::ServerConsole,
        Page::EmploymentHistory, Page::Holidays, Page::WorkingTime, Page::Trainings, Page::Leavers, Page::OrgChart,
        Page::Deliveries, Page::Receipts, Page::StockCounts, Page::VendorPrices, Page::InventoryReports, Page::Me,
        Page::MyDay, Page::Rfqs, Page::VendorQuotes,
        Page::Production, Page::WorkCenters, Page::Routings,
        Page::WarehouseMode,
    ];

    pub fn info(self) -> PageInfo {
        use Module as M;
        let i = |slug, title, icon, module| PageInfo { slug, title, icon, module };
        match self {
            Page::Dashboard => i("dashboard", "Dashboard", "grid", M::Dashboard),
            Page::Leads => i("leads", "Leads", "target", M::Sales),
            Page::Opportunities => i("opportunities", "Opportunities", "trending-up", M::Sales),
            Page::Customers => i("customers", "Customers", "building", M::Sales),
            Page::Contacts => i("contacts", "Contacts", "user", M::Sales),
            Page::Activities => i("activities", "Activities", "activity", M::Dashboard),
            Page::Campaigns => i("campaigns", "Campaigns", "megaphone", M::Sales),
            Page::Forecast => i("forecast", "Sales forecast", "chart", M::Sales),
            Page::Cases => i("cases", "Cases", "headset", M::Service),
            Page::SalesOrders => i("sales-orders", "Quotes & orders", "cart", M::Sales),
            Page::Vendors => i("vendors", "Vendors", "truck", M::Purchasing),
            Page::PurchaseOrders => i("purchase-orders", "Purchase orders", "clipboard", M::Purchasing),
            Page::Products => i("products", "Products", "box", M::Inventory),
            Page::Stock => i("stock", "Stock levels", "bars", M::Inventory),
            Page::StockMoves => i("stock-moves", "Stock moves", "arrows", M::Inventory),
            Page::Transfers => i("transfers", "Stock transfers", "truck", M::Inventory),
            Page::Warehouses => i("warehouses", "Warehouses", "warehouse", M::Inventory),
            Page::Boms => i("boms", "Bills of materials", "layers", M::Manufacturing),
            Page::WorkOrders => i("work-orders", "Work orders", "factory", M::Manufacturing),
            Page::Invoices => i("invoices", "Customer invoices", "receipt", M::Finance),
            Page::Bills => i("bills", "Vendor bills", "file", M::Finance),
            Page::Payments => i("payments", "Payments", "wallet", M::Finance),
            Page::Journal => i("journal", "Journal entries", "journal", M::Finance),
            Page::Accounts => i("accounts", "Chart of accounts", "book", M::Finance),
            Page::CostCenters => i("cost-centers", "Cost centers", "pie", M::Finance),
            Page::Reports => i("reports", "Financial reports", "chart", M::Finance),
            Page::Assets => i("assets", "Fixed assets", "monitor", M::Assets),
            Page::Employees => i("employees", "Employees", "users", M::Hr),
            Page::Departments => i("departments", "Departments", "sitemap", M::Hr),
            Page::Leave => i("leave", "Time off", "calendar", M::Hr),
            Page::Expenses => i("expenses", "Expenses", "coins", M::Hr),
            Page::Payroll => i("payroll", "Payroll", "banknote", M::Payroll),
            Page::PayItems => i("pay-items", "Pay items", "coins", M::Payroll),
            Page::PayrollRules => i("payroll-rules", "Payroll rules", "sliders", M::Payroll),
            Page::Pipeline => i("pipeline", "Hiring pipeline", "kanban", M::Recruiting),
            Page::Jobs => i("jobs", "Jobs", "briefcase", M::Recruiting),
            Page::Candidates => i("candidates", "Candidates", "user-plus", M::Recruiting),
            Page::Interviews => i("interviews", "Interviews", "video", M::Recruiting),
            Page::Careers => i("careers", "Careers page", "globe", M::Recruiting),
            Page::Projects => i("projects", "Projects", "folder", M::Projects),
            Page::Board => i("tasks", "Task board", "check-square", M::Projects),
            Page::Timesheets => i("timesheets", "Timesheets", "clock", M::Projects),
            Page::Users => i("users", "Users & roles", "shield", M::Admin),
            Page::Settings => i("settings", "Company settings", "settings", M::Admin),
            Page::Data => i("data", "Data & backup", "database", M::Admin),
            Page::Audit => i("audit", "Audit log", "history", M::Admin),
            Page::Calendar => i("calendar", "Calendar", "calendar", M::Dashboard),
            Page::Approvals => i("approvals", "Approvals", "check-circle", M::Dashboard),
            Page::ReportBuilder => i("report-builder", "Report builder", "sliders", M::Dashboard),
            Page::Contracts => i("contracts", "Contracts", "file-text", M::Sales),
            Page::PriceLists => i("price-lists", "Price lists", "tag", M::Sales),
            Page::Returns => i("returns", "Returns", "rotate", M::Sales),
            Page::Quotas => i("quotas", "Sales quotas", "flag", M::Sales),
            Page::Knowledge => i("knowledge", "Knowledge base", "book-open", M::Service),
            Page::Requisitions => i("requisitions", "Purchase requests", "inbox", M::Dashboard),
            Page::Planning => i("planning", "Material planning", "workflow", M::Manufacturing),
            Page::Inspections => i("inspections", "Quality inspections", "badge-check", M::Manufacturing),
            Page::Equipment => i("equipment", "Equipment", "wrench", M::Manufacturing),
            Page::Maintenance => i("maintenance", "Maintenance orders", "tool", M::Manufacturing),
            Page::Bank => i("bank", "Bank reconciliation", "landmark", M::Finance),
            Page::Budgets => i("budgets", "Budgets", "target", M::Finance),
            Page::CashForecast => i("cash-forecast", "Cash forecast", "trending-up", M::Finance),
            Page::Reviews => i("reviews", "Performance reviews", "award", M::Hr),
            Page::Offers => i("offers", "Offers", "send", M::Recruiting),
            Page::EmailTemplates => i("email-templates", "E-mail templates", "mail", M::Recruiting),
            Page::RecruitingReports => i("recruiting-reports", "Recruiting reports", "chart", M::Recruiting),
            // Finance people check the figures; administrators see it anyway.
            Page::Integrity => i("integrity", "Data integrity", "shield-check", M::Finance),
            Page::ServerConsole => i("server", "Server console", "server", M::Admin),
            Page::EmploymentHistory => i("employment-history", "Employment history", "history", M::Hr),
            Page::Holidays => i("holidays", "Holiday calendar", "sun", M::Hr),
            Page::WorkingTime => i("working-time", "Working time", "clock", M::Hr),
            Page::Trainings => i("trainings", "Training & certificates", "badge-check", M::Hr),
            Page::Leavers => i("leavers", "Leavers", "logout", M::Hr),
            Page::OrgChart => i("org-chart", "Org chart", "sitemap", M::Hr),
            Page::Deliveries => i("deliveries", "Deliveries", "truck", M::Inventory),
            Page::Receipts => i("goods-receipts", "Goods receipts", "box", M::Purchasing),
            Page::StockCounts => i("stock-counts", "Stock counts", "check-square", M::Inventory),
            Page::VendorPrices => i("vendor-prices", "Vendor prices", "tag", M::Purchasing),
            Page::Rfqs => i("rfqs", "Requests for quotation", "send", M::Purchasing),
            Page::VendorQuotes => i("vendor-quotes", "Vendor quotes", "file-text", M::Purchasing),
            Page::InventoryReports => i("inventory-reports", "Inventory reports", "chart", M::Inventory),
            Page::Me => i("me", "My HR", "user", M::Dashboard),
            Page::MyDay => i("my-day", "My day", "home", M::Dashboard),
            Page::WarehouseMode => i("warehouse-mode", "Warehouse mode", "warehouse", M::Inventory),
            Page::Production => i("production", "Production planning", "activity", M::Manufacturing),
            Page::WorkCenters => i("work-centers", "Work centers", "factory", M::Manufacturing),
            Page::Routings => i("routings", "Routings", "workflow", M::Manufacturing),
        }
    }

    /// Offered where the app runs (the server console only on a company server).
    pub fn available(self) -> bool {
        self != Page::ServerConsole || api::is_server()
    }

    /// May this role open the page? (Some pages depend on the user: see
    /// [`opens`].)
    pub fn allowed(self, role: Role) -> bool {
        self != Page::Me
            && role.can(self.info().module)
            && (self != Page::Reviews || role.sees(EntityKind::Review))
            // Pay and contracts, and leavers: HR (and administrators).
            && (!matches!(self, Page::EmploymentHistory | Page::Leavers) || matches!(role, Role::Admin | Role::Hr | Role::Manager | Role::Accountant))
    }

    pub fn from_slug(slug: &str) -> Option<Page> {
        Page::ALL.iter().copied().find(|p| p.info().slug == slug)
    }

    /// The list page of an entity kind.
    pub fn for_kind(kind: EntityKind) -> Page {
        use EntityKind as E;
        match kind {
            E::Customer => Page::Customers,
            E::Lead => Page::Leads,
            E::Contact => Page::Contacts,
            E::Opportunity => Page::Opportunities,
            E::Activity => Page::Activities,
            E::Case => Page::Cases,
            E::Campaign => Page::Campaigns,
            E::SalesOrder => Page::SalesOrders,
            E::Vendor => Page::Vendors,
            E::PurchaseOrder => Page::PurchaseOrders,
            E::Product => Page::Products,
            E::Warehouse => Page::Warehouses,
            E::StockMove => Page::StockMoves,
            E::Transfer => Page::Transfers,
            E::Delivery => Page::Deliveries,
            E::Receipt => Page::Receipts,
            E::StockCount => Page::StockCounts,
            E::VendorPrice => Page::VendorPrices,
            E::Bom => Page::Boms,
            E::WorkOrder => Page::WorkOrders,
            E::Account => Page::Accounts,
            E::CostCenter => Page::CostCenters,
            E::JournalEntry => Page::Journal,
            E::Invoice => Page::Invoices,
            E::Bill => Page::Bills,
            E::Payment => Page::Payments,
            E::Asset => Page::Assets,
            E::Department => Page::Departments,
            E::Employee => Page::Employees,
            E::LeaveRequest => Page::Leave,
            E::ExpenseClaim => Page::Expenses,
            E::Payslip => Page::Payroll,
            E::PayItem => Page::PayItems,
            E::PayrollRules => Page::PayrollRules,
            E::Job => Page::Jobs,
            E::Candidate => Page::Candidates,
            E::Interview => Page::Interviews,
            E::Offer => Page::Offers,
            E::EmailTemplate => Page::EmailTemplates,
            E::Project => Page::Projects,
            E::Task => Page::Board,
            E::TimeEntry => Page::Timesheets,
            E::User => Page::Users,
            E::Contract => Page::Contracts,
            E::PriceList => Page::PriceLists,
            E::ReturnOrder => Page::Returns,
            E::Quota => Page::Quotas,
            E::Article => Page::Knowledge,
            E::Requisition => Page::Requisitions,
            E::Rfq => Page::Rfqs,
            E::VendorQuote => Page::VendorQuotes,
            E::Inspection => Page::Inspections,
            E::Equipment => Page::Equipment,
            E::MaintenanceOrder => Page::Maintenance,
            E::WorkCenter => Page::WorkCenters,
            E::Routing => Page::Routings,
            E::BankTransaction => Page::Bank,
            E::Budget => Page::Budgets,
            E::Review => Page::Reviews,
            E::Employment => Page::EmploymentHistory,
            E::Holiday => Page::Holidays,
            E::Attendance => Page::WorkingTime,
            E::Training => Page::Trainings,
            E::Termination => Page::Leavers,
            E::Comment | E::Attachment => Page::Dashboard,
        }
    }
}

/// Sidebar groups.
pub fn nav_groups() -> Vec<(&'static str, Vec<Page>)> {
    use Page::*;
    vec![
        ("Overview", vec![Dashboard, MyDay, Calendar, Approvals, ReportBuilder]),
        ("Me", vec![Me]),
        (
            "Sales & CRM",
            vec![
                Activities, Leads, Opportunities, Customers, Contacts, SalesOrders, Contracts, PriceLists, Returns,
                Campaigns, Quotas, Forecast,
            ],
        ),
        ("Service", vec![Cases, Knowledge]),
        ("Purchasing", vec![Requisitions, Rfqs, VendorQuotes, Vendors, VendorPrices, PurchaseOrders, Receipts]),
        ("Inventory", vec![Products, Stock, WarehouseMode, Deliveries, StockMoves, Transfers, StockCounts, Warehouses, InventoryReports]),
        ("Manufacturing", vec![Planning, Production, Boms, Routings, WorkCenters, WorkOrders, Inspections]),
        ("Maintenance", vec![Equipment, Maintenance]),
        ("Finance", vec![Invoices, Bills, Payments, Bank, Journal, Accounts, CostCenters, Budgets, CashForecast, Reports, Assets]),
        (
            "People",
            vec![
                Employees, OrgChart, Departments, Leave, Holidays, WorkingTime, Expenses, Reviews, Trainings, EmploymentHistory, Leavers, Payroll,
                PayItems, PayrollRules,
            ],
        ),
        ("Recruiting", vec![Pipeline, Jobs, Candidates, Interviews, Offers, EmailTemplates, RecruitingReports, Careers]),
        ("Projects", vec![Projects, Board, Timesheets]),
        ("Administration", vec![Users, Settings, Data, Audit, Integrity, ServerConsole]),
    ]
}

/// The page shown first without an address: the dashboard, or My day when
/// this browser chose to start there.
fn start_page() -> Page {
    if crate::pages::my_day::starts_on_my_day() {
        Page::MyDay
    } else {
        Page::Dashboard
    }
}

pub fn hash_page() -> Option<Page> {
    let hash = window().location().hash().ok()?;
    Page::from_slug(hash.trim_start_matches('#'))
}

fn set_address(page: Page) {
    let slug = format!("#{}", page.info().slug);
    if window().location().hash().ok().as_deref() != Some(slug.as_str()) {
        let _ = window().location().set_hash(&slug);
    }
}

// ───────────────────────────── toasts & modals ─────────────────────────────

#[derive(Clone, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub ok: bool,
    pub text: String,
}

/// Dialogs that send a command carry `base`: the data revision the screen
/// behind them was opened at, so the company server can refuse to overwrite
/// what a colleague changed since.
// Modals are short-lived and rare, so the size gap between variants is harmless.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub enum Modal {
    Confirm {
        title: String,
        message: String,
        confirm: String,
        cmd: Command,
        base: u64,
        danger: bool,
        /// Runs after success.
        then: Option<Arc<dyn Fn() + Send + Sync>>,
    },
    Password {
        user_id: Id,
        name: String,
        base: u64,
        refresh: Option<RwSignal<Option<Value>>>,
    },
    Payment {
        direction: PaymentDirection,
        doc_id: Id,
        number: String,
        open: f64,
        base: u64,
        refresh: Option<RwSignal<Option<Value>>>,
    },
    PrintDoc {
        kind: EntityKind,
        id: Id,
    },
    Payslip {
        id: Id,
    },
    /// Compose an e-mail to a candidate from a template.
    Email {
        candidate_id: Id,
        base: u64,
        refresh: Option<RwSignal<Option<Value>>>,
    },
    /// Disqualify a candidate with a reason.
    Reject {
        candidate_id: Id,
        name: String,
        base: u64,
        refresh: Option<RwSignal<Option<Value>>>,
    },
    /// The interviewer's scorecard and recommendation for an interview.
    Feedback {
        interview_id: Id,
        base: u64,
        refresh: Option<RwSignal<Option<Value>>>,
    },
    /// Bring data over from a previous system, starting with `kind`.
    Import {
        kind: ImportKind,
    },
    /// Ask before replacing posted books: the button works once the
    /// administrator typed `expected` (the company name); `cmd` makes the
    /// command from what they typed.
    TypeToConfirm {
        title: String,
        message: String,
        expected: String,
        confirm: String,
        cmd: Arc<dyn Fn(String) -> Command + Send + Sync>,
        base: u64,
    },
    /// E-mail a document (company server).
    SendDocument {
        doc: jerp_core::DocMail,
        id: Id,
    },
    /// The signed-in user's choice of notifications.
    Notifications,
    /// The signed-in user's own preferences (theme, dates, start page).
    Preferences,
    /// Two-factor sign-in of the signed-in user (company server).
    TwoFactor,
    /// Ask before an action that is not a data command (e.g. a server
    /// administration request); `action` runs on confirm.
    Ask {
        title: String,
        message: String,
        confirm: String,
        danger: bool,
        action: Arc<dyn Fn() + Send + Sync>,
    },
}

/// Does `user` see interviews only as their interviewer, without access to
/// recruiting? (The engine sends them those interviews only.)
pub fn interviews_only(user: &User, d: &Database) -> bool {
    !user.role.can(Module::Recruiting) && user.employee_id.is_some() && d.interviews.iter().any(|i| i.interviewer_id == user.employee_id)
}

/// May `user` open the page? Their role says so; interviewers outside
/// recruiting open their own interviews; and every employee their own HR
/// (self-service: time off, expenses, working time, certificates). Nobody
/// opens the pages of a switched-off add-on.
pub fn opens(user: &User, d: &Database, page: Page) -> bool {
    if !d.module_on(page.info().module) {
        return false;
    }
    page.allowed(user.role) || (page == Page::Interviews && interviews_only(user, d)) || self_service_page(user, d, page)
}

/// Is the page open to `user` through self-service, for their own records?
pub fn self_service_page(user: &User, d: &Database, page: Page) -> bool {
    use EntityKind as E;
    match page {
        Page::Me => user.employee_id.is_some() && (d.settings.hr.self_service || user.role.can(Module::Hr)),
        Page::Leave => d.self_service(user, E::LeaveRequest),
        Page::Expenses => d.self_service(user, E::ExpenseClaim),
        Page::WorkingTime => d.self_service(user, E::Attendance),
        Page::Trainings => d.self_service(user, E::Training),
        // Their own employment history, to read (the list holds only theirs).
        Page::EmploymentHistory => user.employee_id.is_some() && d.user_sees(user, E::Employment),
        _ => false,
    }
}

/// May this role create, change and delete records of `kind`? (same rule as the engine)
pub fn can_edit(role: Role, kind: EntityKind) -> bool {
    let people = matches!(kind, EntityKind::Employee | EntityKind::Department | EntityKind::Review | EntityKind::Holiday);
    // Pay, contracts and leavers: HR only.
    let hr_only = matches!(kind, EntityKind::Employment | EntityKind::Termination);
    role.can(kind.module()) && (!people || role.manages_people()) && (!hr_only || matches!(role, Role::Admin | Role::Hr))
}

/// For records that `user` may only enter for themselves: the field that names
/// the person, and the user's own value for it. (same rule as the engine)
pub fn own_field(user: &User, kind: EntityKind) -> Option<(&'static str, Option<Id>)> {
    match kind {
        EntityKind::LeaveRequest | EntityKind::ExpenseClaim | EntityKind::Attendance | EntityKind::Training if !user.role.manages_people() => {
            Some(("employee_id", user.employee_id))
        }
        EntityKind::TimeEntry if !user.role.names_project_managers() => Some(("employee_id", user.employee_id)),
        EntityKind::Requisition if !user.role.can_approve(kind) => Some(("requested_by", Some(user.id))),
        _ => None,
    }
}

/// May `user` create, change and delete records of `kind`: through their
/// role, or their own through self-service? (same rule as the engine)
pub fn can_edit_as(user: &User, d: &Database, kind: EntityKind) -> bool {
    d.module_on(kind.module()) && (can_edit(user.role, kind) || d.self_service(user, kind))
}

/// May `user` create, change or delete this record?
pub fn can_change(user: &User, d: &Database, kind: EntityKind, record: &Value) -> bool {
    can_edit_as(user, d, kind)
        && own_field(user, kind).is_none_or(|(field, me)| me.is_some() && record.get(field).and_then(Value::as_u64) == me)
}

// ───────────────────────────── state ─────────────────────────────

#[derive(Clone, Copy)]
pub struct AppState {
    pub db: RwSignal<Database>,
    /// The add-ons switched off: changes only when the setting does, so what
    /// depends on it is not drawn again on every change of the data.
    addons_off: Memo<Vec<Module>>,
    pub ready: RwSignal<bool>,
    pub load_error: RwSignal<Option<String>>,
    pub user: RwSignal<Option<User>>,
    /// Set while signing out: the app shell is removed first, and the user
    /// is cleared on the next tick, so no page widget re-runs half torn down.
    pub leaving: RwSignal<bool>,
    pub page: RwSignal<Page>,
    pub toasts: RwSignal<Vec<Toast>>,
    pub modal: RwSignal<Option<Modal>>,
    pub dark: RwSignal<bool>,
    pub nav_open: RwSignal<bool>,
    pub focus: RwSignal<Option<(EntityKind, Id)>>,
    /// Field values to pre-fill when the next "new record" form opens.
    pub prefill: RwSignal<Option<Value>>,
    pub busy: RwSignal<bool>,
    /// Commands still running (busy stays on until all are done).
    pending: RwSignal<u32>,
    pub esc: RwSignal<u32>,
    pub show_careers: RwSignal<bool>,
    /// Answers whether the open form has changes that are not saved (none: no form open).
    unsaved: StoredValue<Option<Arc<dyn Fn() -> bool + Send + Sync>>>,
    /// Last time the user did something (ms since 1970), for signing out idle screens.
    pub active_at: StoredValue<f64>,
    /// Last time the company server was told the user is active.
    touched_at: StoredValue<f64>,
}

/// Sign out after this long without any activity (30 minutes), so an
/// unattended screen does not keep showing company data.
const IDLE_MS: f64 = 30.0 * 60_000.0;

pub fn use_app() -> AppState {
    expect_context::<AppState>()
}

impl AppState {
    pub fn new() -> Self {
        let dark = api::store_get("jerp.theme").map(|t| t == "dark").unwrap_or_else(|| {
            window()
                .match_media("(prefers-color-scheme: dark)")
                .ok()
                .flatten()
                .map(|m| m.matches())
                .unwrap_or(false)
        });
        let start = hash_page();
        let db = RwSignal::new(Database::default());
        AppState {
            db,
            addons_off: Memo::new(move |_| db.with(|d| d.settings.addons_off.clone())),
            ready: RwSignal::new(false),
            load_error: RwSignal::new(None),
            user: RwSignal::new(None),
            leaving: RwSignal::new(false),
            page: RwSignal::new(start.filter(|p| *p != Page::Careers).unwrap_or_else(start_page)),
            toasts: RwSignal::new(Vec::new()),
            modal: RwSignal::new(None),
            dark: RwSignal::new(dark),
            nav_open: RwSignal::new(false),
            focus: RwSignal::new(None),
            prefill: RwSignal::new(None),
            busy: RwSignal::new(false),
            pending: RwSignal::new(0),
            esc: RwSignal::new(0),
            show_careers: RwSignal::new(start == Some(Page::Careers)),
            unsaved: StoredValue::new(None),
            active_at: StoredValue::new(js_sys::Date::now()),
            touched_at: StoredValue::new(0.0),
        }
    }

    pub fn username(&self) -> String {
        self.user.with_untracked(|u| u.as_ref().map(|u| u.username.clone())).unwrap_or_else(|| "guest".into())
    }

    /// Is this area switched on for the company? (see Add-ons; reactive)
    pub fn module_on(&self, module: Module) -> bool {
        self.addons_off.with(|off| !off.contains(&module))
    }

    /// Reactive permission check.
    pub fn can(&self, module: Module) -> bool {
        self.user.with(|u| u.as_ref().map(|u| u.role.can(module)).unwrap_or(false)) && self.module_on(module)
    }

    /// Does the signed-in user get records of `kind`? (same rule as the engine)
    pub fn sees(&self, kind: EntityKind) -> bool {
        self.user.with(|u| u.as_ref().is_some_and(|u| u.role.sees(kind))) && self.module_on(kind.module())
    }

    /// May the signed-in user open this page? Interviewers outside
    /// recruiting open their own interviews too. Nobody opens the pages of a
    /// switched-off add-on.
    pub fn allows(&self, page: Page) -> bool {
        if !self.module_on(page.info().module) {
            return false;
        }
        self.user.with(|u| {
            u.as_ref().is_some_and(|u| {
                page.allowed(u.role)
                    || (page == Page::Interviews && self.db.with(|d| interviews_only(u, d)))
                    || self.db.with_untracked(|d| self_service_page(u, d, page))
            })
        })
    }

    /// May the signed-in user approve requests of `kind`? (same rule as the engine)
    pub fn can_approve(&self, kind: EntityKind) -> bool {
        self.user.with(|u| u.as_ref().map(|u| u.role.can_approve(kind)).unwrap_or(false))
    }

    /// May the signed-in user create and change records of `kind`?
    pub fn can_edit(&self, kind: EntityKind) -> bool {
        self.user.with(|u| u.as_ref().is_some_and(|u| self.db.with_untracked(|d| can_edit_as(u, d, kind))))
    }

    /// A form announces how to tell whether it has unsaved changes; withdrawn
    /// when the form goes away.
    pub fn watch_unsaved(&self, dirty: impl Fn() -> bool + Send + Sync + 'static) {
        let mine: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(dirty);
        let unsaved = self.unsaved;
        unsaved.set_value(Some(mine.clone()));
        on_cleanup(move || {
            // A newer form may have announced itself already.
            if unsaved.with_value(|u| u.as_ref().is_some_and(|u| Arc::ptr_eq(u, &mine))) {
                unsaved.set_value(None);
            }
        });
    }

    /// Does the open form have changes that are not saved?
    pub fn dirty(&self) -> bool {
        self.unsaved.get_value().is_some_and(|f| f())
    }

    /// Leave the open form with `then`; with unsaved changes, only after asking.
    pub fn leave(&self, then: impl Fn() + Send + Sync + 'static) {
        if !self.dirty() {
            return then();
        }
        self.modal.set(Some(Modal::Ask {
            title: "Discard changes?".into(),
            message: "What you entered here has not been saved.".into(),
            confirm: "Discard".into(),
            danger: true,
            action: Arc::new(then),
        }));
    }

    /// Go to another page (asks first when the open form has unsaved changes).
    pub fn go(&self, page: Page) {
        let st = *self;
        self.leave(move || st.show_page(page));
    }

    /// The address changed (back and forward buttons, links): show its page.
    /// With unsaved changes the address goes back until the user has decided.
    pub fn follow_address(&self, page: Page) {
        if self.dirty() {
            set_address(self.page.get_untracked());
        }
        self.go(page);
    }

    fn show_page(&self, page: Page) {
        self.page.set(page);
        self.nav_open.set(false);
        set_address(page);
    }

    /// Id of the signed-in user.
    pub fn my_id(&self) -> Option<Id> {
        self.user.with_untracked(|u| u.as_ref().map(|u| u.id))
    }

    /// A blank record for a "New" form, owned by the signed-in user.
    pub fn blank(&self, kind: EntityKind) -> Value {
        let mut v = self.db.with_untracked(|d| d.new_record(kind, &api::today()));
        if v.get("owner_id").map(|o| o.is_null()).unwrap_or(false) {
            if let Some(me) = self.my_id() {
                v["owner_id"] = me.into();
            }
        }
        if let Some((field, me)) = self.user.with_untracked(|u| u.as_ref().and_then(|u| own_field(u, kind))) {
            v[field] = me.into();
        }
        v
    }

    /// Open a new record form with some fields pre-filled.
    pub fn open_new(&self, kind: EntityKind, prefill: Value) {
        self.open_with(kind, 0, Some(prefill));
    }

    /// Navigate to a record (or to a new record when `id` is 0). Asks first
    /// when the open form has unsaved changes.
    pub fn open(&self, kind: EntityKind, id: Id) {
        self.open_with(kind, id, None);
    }

    fn open_with(&self, kind: EntityKind, id: Id, prefill: Option<Value>) {
        let st = *self;
        self.leave(move || st.show_record(kind, id, prefill.clone()));
    }

    /// Like [`open`](Self::open) and [`open_new`](Self::open_new), once the
    /// user has agreed to leave the open form.
    pub fn show_record(&self, kind: EntityKind, id: Id, prefill: Option<Value>) {
        self.prefill.set(prefill);
        self.focus.set(Some((kind, id)));
        // Setting the page that is shown already would build it again, and
        // close the form that it has just opened.
        let page = Page::for_kind(kind);
        if self.page.get_untracked() != page {
            self.show_page(page);
        }
    }

    pub fn toast(&self, ok: bool, text: impl Into<String>) {
        let id = js_sys::Date::now() as u64 + self.toasts.with_untracked(|t| t.len() as u64);
        self.toasts.update(|t| t.push(Toast { id, ok, text: text.into() }));
        let toasts = self.toasts;
        api::after(if ok { 3500 } else { 6500 }, move || toasts.update(|t| t.retain(|x| x.id != id)));
    }

    /// Offer a file to the user and say where it went.
    pub fn save_file(self, name: String, content: String, mime: &'static str) {
        leptos::task::spawn_local(async move {
            match api::save_file(&name, &content, mime).await {
                Ok(msg) => self.toast(true, msg),
                Err(e) => self.toast(false, e),
            }
        });
    }

    pub fn login(&self, user: User) {
        self.active_at.set_value(js_sys::Date::now());
        self.user.set(Some(user));
        self.show_careers.set(false);
    }

    pub fn logout(&self) {
        self.modal.set(None);
        self.leaving.set(true);
        let st = *self;
        let (db, user, leaving) = (self.db, self.user, self.leaving);
        leptos::task::spawn_local(async move {
            api::sleep(0).await;
            user.set(None);
            leaving.set(false);
            // Drop the company data from the screen straight away.
            db.update(|d| *d = d.view_for(None));
            match api::logout().await {
                // Desktop and server: what everybody may see (the careers page).
                Ok(Some(public)) => db.set(public),
                Ok(None) => {}
                Err(e) if api::unreachable(&e) => st.toast(
                    false,
                    "The company server could not be reached to sign you out: you may still be signed in there. Sign in and out again once it answers.",
                ),
                Err(_) => {} // the session had ended already
            }
        });
    }

    /// Send a command to the backend; on success update state, toast and
    /// call `on_ok`.
    pub fn run(self, cmd: Command, on_ok: impl FnOnce(Outcome) + 'static) {
        self.run_from(None, cmd, on_ok)
    }

    /// Like [`run`](Self::run), for a form opened at server revision `base`:
    /// the company server refuses to save over a colleague's newer changes.
    pub fn run_from(self, base: Option<u64>, cmd: Command, on_ok: impl FnOnce(Outcome) + 'static) {
        self.run_files(base, cmd, Vec::new(), on_ok)
    }

    /// Like [`run_from`](Self::run_from), with the contents of the documents
    /// the command names (an application with its CV, an attached contract).
    pub fn run_files(self, base: Option<u64>, cmd: Command, files: Vec<Vec<u8>>, on_ok: impl FnOnce(Outcome) + 'static) {
        self.run_with(base, cmd, files, on_ok, None::<fn(String)>)
    }

    /// Like [`run`](Self::run), without a message: `on_ok` hears what was
    /// done and `on_err` why the command was refused, and the caller shows
    /// it (warehouse mode shows it large). Refusals that ask the user to act
    /// first (sign in again, two-factor sign-in) are still shown as messages.
    pub fn run_or(self, cmd: Command, on_ok: impl FnOnce(Outcome) + 'static, on_err: impl FnOnce(String) + 'static) {
        self.run_with(None, cmd, Vec::new(), on_ok, Some(on_err))
    }

    /// Run a command; with `on_err` the caller shows the outcome, else a message does.
    fn run_with(self, base: Option<u64>, cmd: Command, files: Vec<Vec<u8>>, on_ok: impl FnOnce(Outcome) + 'static, on_err: Option<impl FnOnce(String) + 'static>) {
        let user = self.username();
        self.pending.update_untracked(|n| *n += 1);
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let audit_after = self.last_audit_id();
            let res = api::exec(user, cmd, base, audit_after, files).await;
            self.pending.update_untracked(|n| *n = n.saturating_sub(1));
            if self.pending.get_untracked() == 0 {
                self.busy.set(false);
            }
            match res {
                Ok((outcome, delta, newest)) => {
                    // A colleague's newer data may already be on screen: keep it.
                    if newest {
                        self.db.update_untracked(|d| d.merge(delta));
                        self.sync_user();
                        self.db.notify();
                    }
                    if on_err.is_none() {
                        self.toast(true, self.with_name(&outcome));
                    }
                    on_ok(outcome);
                }
                Err(e) => {
                    if let Some(msg) = self.special_refusal(&e) {
                        self.toast(false, msg);
                        return;
                    }
                    // Company server: the session ended (idle, new password, restored backup, restart).
                    if api::session_expired(&e) {
                        self.session_ended("Your session has ended. Please sign in again.");
                    } else {
                        // A colleague changed it, or the screen is out of date: fetch their changes now.
                        if !api::is_server() || e.starts_with("Someone else changed") || e.contains("out of date") {
                            self.refresh();
                        }
                        match on_err {
                            Some(tell) => tell(e),
                            None => self.toast(false, e),
                        }
                    }
                }
            }
        });
    }

    /// The message of a command. The engine writes "Candidate #7", so that no
    /// applicant's name stays in the audit log; the screen shows the name.
    fn with_name(self, outcome: &Outcome) -> String {
        match (outcome.entity, outcome.id) {
            (Some(EntityKind::Candidate), Some(id)) => {
                let name = self.db.with_untracked(|d| d.title_of(EntityKind::Candidate, id));
                match outcome.message.strip_prefix(&format!("Candidate #{id}")) {
                    Some(rest) if !name.trim().is_empty() => format!("{name}{rest}"),
                    _ => outcome.message.clone(),
                }
            }
            _ => outcome.message.clone(),
        }
    }

    /// Every 15 seconds and when the window gets focus: sign out an idle
    /// screen, keep an active session alive and pick up colleagues' changes.
    pub fn tick(self) {
        let signed_in = self.user.with_untracked(|u| u.is_some());
        let now = js_sys::Date::now();
        let idle = now - self.active_at.get_value();
        if signed_in && idle > IDLE_MS {
            self.session_ended("You were signed out after 30 minutes without activity.");
            return;
        }
        // Reading and scrolling send no commands: tell the server now and then.
        if api::is_server() && signed_in && idle < 60_000.0 && now - self.touched_at.get_value() > 300_000.0 {
            self.touched_at.set_value(now);
            leptos::task::spawn_local(async move {
                if !api::touch().await {
                    self.session_ended("Your session has ended. Please sign in again.");
                }
            });
        }
        self.refresh();
    }

    /// A refusal that asks the user to act first (company server): the
    /// role must use two-factor sign-in, or the password has expired. Opens
    /// the dialog for it and returns the message without its marker.
    pub fn special_refusal(self, error: &str) -> Option<String> {
        if let Some(msg) = error.strip_prefix("TWO_FACTOR_SETUP:") {
            self.modal.set(Some(Modal::TwoFactor));
            return Some(msg.trim().to_string());
        }
        let msg = error.strip_prefix("PASSWORD_EXPIRED:")?;
        if let Some(u) = self.user.get_untracked() {
            self.modal.set(Some(Modal::Password { user_id: u.id, name: u.username.clone(), base: api::rev(), refresh: None }));
        }
        Some(msg.trim().to_string())
    }

    /// A request failed: sign out when the session has ended, else show the error.
    pub fn fail(self, error: impl Into<String>) {
        let error = error.into();
        if let Some(msg) = self.special_refusal(&error) {
            self.toast(false, msg);
            return;
        }
        if api::session_expired(&error) {
            self.session_ended("Your session has ended. Please sign in again.");
        } else {
            self.toast(false, error);
        }
    }

    /// Sign out and drop the company data from the screen.
    pub fn session_ended(self, message: &str) {
        if self.user.with_untracked(|u| u.is_some()) {
            self.logout();
            self.toast(false, message.to_string());
        }
    }

    /// Pick up what others changed. Browser edition: another tab of this
    /// browser. Company server: colleagues; also notices a session that
    /// ended. Skipped while a command is running (its reply brings fresh
    /// data anyway).
    pub fn refresh(self) {
        if let Some(db) = api::newer_local() {
            let signed_in = self.user.with_untracked(|u| u.is_some());
            self.db.update_untracked(|d| *d = if signed_in { db } else { db.view_for(None) });
            self.sync_user();
            self.db.notify();
            return;
        }
        if !api::is_server() || self.pending.get_untracked() > 0 {
            return;
        }
        leptos::task::spawn_local(async move {
            let Some((latest, signed_in)) = api::server_rev().await else { return };
            if !signed_in && self.user.with_untracked(|u| u.is_some()) {
                self.session_ended("Your session has ended. Please sign in again.");
                return;
            }
            if latest <= api::rev() {
                return; // the screen is up to date
            }
            // Shown straight away: an older reply can no longer replace it (see api::exec).
            if let Ok(Some(delta)) = api::load_newer(self.last_audit_id()).await {
                self.db.update_untracked(|d| d.merge(delta));
                self.sync_user();
                self.db.notify();
            }
        });
    }

    /// Keep the signed-in user in step with the data (role or name changes).
    fn sync_user(self) {
        let Some(id) = self.user.with_untracked(|u| u.as_ref().map(|u| u.id)) else { return };
        let fresh = self.db.with_untracked(|d| d.users.iter().find(|u| u.id == id && u.active).cloned());
        // Only write when something changed: the app shell depends on the user.
        if self.user.with_untracked(|cur| *cur != fresh) {
            self.user.set(fresh);
        }
    }

    /// The newest audit entry on screen (changes from the server bring the later ones).
    fn last_audit_id(&self) -> jerp_core::Id {
        self.db.with_untracked(|d| d.audit_log.last().map(|a| a.id).unwrap_or(0))
    }

    pub fn currency(&self) -> String {
        self.db.with(|d| d.settings.currency.clone())
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn people_change_only_their_own_requests() {
        let user = |role, employee_id| User { id: 5, role, employee_id, ..Default::default() };
        let d = Database::default();
        let employee = user(Role::Employee, Some(9));
        let manager = user(Role::Manager, None);
        for (kind, own, other) in [
            (EntityKind::LeaveRequest, json!({"employee_id": 9}), json!({"employee_id": 8})),
            (EntityKind::ExpenseClaim, json!({"employee_id": 9}), json!({"employee_id": null})),
            (EntityKind::Requisition, json!({"requested_by": 5}), json!({"requested_by": 6})),
        ] {
            assert!(can_change(&employee, &d, kind, &own), "{kind}");
            assert!(!can_change(&employee, &d, kind, &other), "{kind}");
            assert!(can_change(&manager, &d, kind, &other), "{kind}");
        }
        // A user without an employee record has no time off of their own.
        assert!(!can_change(&user(Role::Employee, None), &d, EntityKind::LeaveRequest, &json!({"employee_id": null})));
        assert!(!Page::Reviews.allowed(Role::Employee) && Page::Reviews.allowed(Role::Hr));
        // Self-service: a salesperson keeps their own time off and expenses,
        // not a colleague's, and opens those pages; without an employee
        // record, or with self-service off, they do not.
        let sales = user(Role::Sales, Some(9));
        for kind in [EntityKind::LeaveRequest, EntityKind::ExpenseClaim, EntityKind::Attendance] {
            assert!(can_change(&sales, &d, kind, &json!({"employee_id": 9})), "{kind}");
            assert!(!can_change(&sales, &d, kind, &json!({"employee_id": 8})), "{kind}");
        }
        assert!(opens(&sales, &d, Page::Leave) && opens(&sales, &d, Page::Me) && !opens(&sales, &d, Page::Employees));
        assert!(!opens(&user(Role::Sales, None), &d, Page::Me) && !opens(&user(Role::Sales, None), &d, Page::Leave));
        let mut off = Database::default();
        off.settings.hr.self_service = false;
        assert!(!opens(&sales, &off, Page::Leave) && !can_change(&sales, &off, EntityKind::LeaveRequest, &json!({"employee_id": 9})));
    }

    #[test]
    fn employees_read_their_own_employment_history() {
        let user = |role, employee_id| User { id: 5, role, employee_id, ..Default::default() };
        let d = Database::default();
        for role in [Role::Employee, Role::Sales] {
            let me = user(role, Some(9));
            assert!(opens(&me, &d, Page::EmploymentHistory), "{role}");
            assert!(!can_change(&me, &d, EntityKind::Employment, &json!({"employee_id": 9})), "{role}: read-only");
            assert!(!opens(&user(role, None), &d, Page::EmploymentHistory), "{role} without an employee record");
        }
    }
}
