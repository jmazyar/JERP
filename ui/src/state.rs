//! Global application state, navigation and the command runner.

use jerp_core::{Command, Database, EntityKind, Id, Module, Outcome, PaymentDirection, User};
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
    Reviews,
    Offers,
    EmailTemplates,
    RecruitingReports,
    // operations & data health
    Integrity,
    ServerConsole,
}

pub struct PageInfo {
    pub slug: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    pub module: Module,
}

impl Page {
    pub const ALL: [Page; 64] = [
        Page::Dashboard, Page::Leads, Page::Opportunities, Page::Customers, Page::Contacts,
        Page::Activities, Page::Campaigns, Page::Forecast, Page::Cases, Page::SalesOrders, Page::Vendors,
        Page::PurchaseOrders, Page::Products, Page::Stock, Page::StockMoves, Page::Warehouses,
        Page::Boms, Page::WorkOrders, Page::Invoices, Page::Bills, Page::Payments, Page::Journal,
        Page::Accounts, Page::CostCenters, Page::Reports, Page::Assets, Page::Employees,
        Page::Departments, Page::Leave, Page::Expenses, Page::Payroll, Page::Pipeline, Page::Jobs,
        Page::Candidates, Page::Interviews, Page::Careers, Page::Projects, Page::Board,
        Page::Timesheets, Page::Users, Page::Settings, Page::Data, Page::Audit,
        Page::Calendar, Page::Approvals, Page::ReportBuilder, Page::Contracts, Page::PriceLists,
        Page::Returns, Page::Quotas, Page::Knowledge, Page::Requisitions, Page::Planning,
        Page::Inspections, Page::Equipment, Page::Maintenance, Page::Bank, Page::Budgets, Page::Reviews,
        Page::Offers, Page::EmailTemplates, Page::RecruitingReports, Page::Integrity, Page::ServerConsole,
    ];

    pub fn info(self) -> PageInfo {
        use Module as M;
        let i = |slug, title, icon, module| PageInfo { slug, title, icon, module };
        match self {
            Page::Dashboard => i("dashboard", "Dashboard", "grid", M::Dashboard),
            Page::Leads => i("leads", "Leads", "target", M::Sales),
            Page::Opportunities => i("opportunities", "Opportunities", "trending-up", M::Sales),
            Page::Customers => i("customers", "Accounts", "building", M::Sales),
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
            Page::Reviews => i("reviews", "Performance reviews", "award", M::Hr),
            Page::Offers => i("offers", "Offers", "send", M::Recruiting),
            Page::EmailTemplates => i("email-templates", "E-mail templates", "mail", M::Recruiting),
            Page::RecruitingReports => i("recruiting-reports", "Recruiting reports", "chart", M::Recruiting),
            // Finance people check the figures; administrators see it anyway.
            Page::Integrity => i("integrity", "Data integrity", "shield-check", M::Finance),
            Page::ServerConsole => i("server", "Server console", "server", M::Admin),
        }
    }

    /// Offered where the app runs (the server console only on a company server).
    pub fn available(self) -> bool {
        self != Page::ServerConsole || api::is_server()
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
            E::Inspection => Page::Inspections,
            E::Equipment => Page::Equipment,
            E::MaintenanceOrder => Page::Maintenance,
            E::BankTransaction => Page::Bank,
            E::Budget => Page::Budgets,
            E::Review => Page::Reviews,
            E::Comment => Page::Dashboard,
        }
    }
}

/// Sidebar groups.
pub fn nav_groups() -> Vec<(&'static str, Vec<Page>)> {
    use Page::*;
    vec![
        ("Overview", vec![Dashboard, Calendar, Approvals, ReportBuilder]),
        (
            "Sales & CRM",
            vec![
                Activities, Leads, Opportunities, Customers, Contacts, SalesOrders, Contracts, PriceLists, Returns,
                Campaigns, Quotas, Forecast,
            ],
        ),
        ("Service", vec![Cases, Knowledge]),
        ("Purchasing", vec![Requisitions, Vendors, PurchaseOrders]),
        ("Inventory", vec![Products, Stock, StockMoves, Warehouses]),
        ("Manufacturing", vec![Planning, Boms, WorkOrders, Inspections]),
        ("Maintenance", vec![Equipment, Maintenance]),
        ("Finance", vec![Invoices, Bills, Payments, Bank, Journal, Accounts, CostCenters, Budgets, Reports, Assets]),
        ("People", vec![Employees, Departments, Leave, Expenses, Reviews, Payroll]),
        ("Recruiting", vec![Pipeline, Jobs, Candidates, Interviews, Offers, EmailTemplates, RecruitingReports, Careers]),
        ("Projects", vec![Projects, Board, Timesheets]),
        ("Administration", vec![Users, Settings, Data, Audit, Integrity, ServerConsole]),
    ]
}

pub fn hash_page() -> Option<Page> {
    let hash = window().location().hash().ok()?;
    Page::from_slug(hash.trim_start_matches('#'))
}

// ───────────────────────────── toasts & modals ─────────────────────────────

#[derive(Clone, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub ok: bool,
    pub text: String,
}

// Modals are short-lived and rare, so the size gap between variants is harmless.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub enum Modal {
    Confirm {
        title: String,
        message: String,
        confirm: String,
        cmd: Command,
        danger: bool,
        close: Option<RwSignal<Option<Value>>>,
        /// After success, show this record again in `close` instead of closing it.
        reopen: Option<(EntityKind, Id)>,
    },
    Password {
        user_id: Id,
        name: String,
    },
    Payment {
        direction: PaymentDirection,
        doc_id: Id,
        number: String,
        open: f64,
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
        refresh: Option<RwSignal<Option<Value>>>,
    },
    /// Disqualify a candidate with a reason.
    Reject {
        candidate_id: Id,
        name: String,
        refresh: Option<RwSignal<Option<Value>>>,
    },
    /// Ask before an action that is not a data command (e.g. a server
    /// administration request); `action` runs on confirm.
    Ask {
        title: String,
        message: String,
        confirm: String,
        danger: bool,
        action: std::sync::Arc<dyn Fn() + Send + Sync>,
    },
}

// ───────────────────────────── state ─────────────────────────────

#[derive(Clone, Copy)]
pub struct AppState {
    pub db: RwSignal<Database>,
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
        AppState {
            db: RwSignal::new(Database::default()),
            ready: RwSignal::new(false),
            load_error: RwSignal::new(None),
            user: RwSignal::new(None),
            leaving: RwSignal::new(false),
            page: RwSignal::new(start.filter(|p| *p != Page::Careers).unwrap_or(Page::Dashboard)),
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
            active_at: StoredValue::new(js_sys::Date::now()),
            touched_at: StoredValue::new(0.0),
        }
    }

    pub fn username(&self) -> String {
        self.user.with_untracked(|u| u.as_ref().map(|u| u.username.clone())).unwrap_or_else(|| "guest".into())
    }

    /// Reactive permission check.
    pub fn can(&self, module: Module) -> bool {
        self.user.with(|u| u.as_ref().map(|u| u.role.can(module)).unwrap_or(false))
    }

    /// May the signed-in user approve requests of `kind`? (same rule as the engine)
    pub fn can_approve(&self, kind: EntityKind) -> bool {
        self.user.with(|u| u.as_ref().map(|u| u.role.can_approve(kind)).unwrap_or(false))
    }

    pub fn go(&self, page: Page) {
        self.page.set(page);
        self.nav_open.set(false);
        let slug = format!("#{}", page.info().slug);
        if window().location().hash().ok().as_deref() != Some(slug.as_str()) {
            let _ = window().location().set_hash(&slug);
        }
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
        v
    }

    /// Open a new record form with some fields pre-filled.
    pub fn open_new(&self, kind: EntityKind, prefill: Value) {
        self.prefill.set(Some(prefill));
        self.open(kind, 0);
    }

    /// Navigate to a record (or to a new record when `id` is 0).
    pub fn open(&self, kind: EntityKind, id: Id) {
        self.focus.set(Some((kind, id)));
        self.go(Page::for_kind(kind));
    }

    pub fn toast(&self, ok: bool, text: impl Into<String>) {
        let id = js_sys::Date::now() as u64 + self.toasts.with_untracked(|t| t.len() as u64);
        self.toasts.update(|t| t.push(Toast { id, ok, text: text.into() }));
        let toasts = self.toasts;
        api::after(if ok { 3500 } else { 6500 }, move || toasts.update(|t| t.retain(|x| x.id != id)));
    }

    pub fn login(&self, user: User) {
        self.active_at.set_value(js_sys::Date::now());
        self.user.set(Some(user));
        self.show_careers.set(false);
    }

    pub fn logout(&self) {
        self.modal.set(None);
        self.leaving.set(true);
        let (db, user, leaving) = (self.db, self.user, self.leaving);
        leptos::task::spawn_local(async move {
            api::sleep(0).await;
            user.set(None);
            leaving.set(false);
            // Drop the company data from the screen straight away.
            db.update(|d| *d = d.view_for(None));
            // Desktop: drop the data of the signed-out user from memory.
            if let Some(public) = api::logout().await {
                db.set(public);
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
        let user = self.username();
        self.pending.update_untracked(|n| *n += 1);
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let audit_after = self.last_audit_id();
            let res = api::exec(user, cmd, base, audit_after).await;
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
                    self.toast(true, outcome.message.clone());
                    on_ok(outcome);
                }
                Err(e) => {
                    // Company server: the session ended (idle, new password, restored backup, restart).
                    if api::session_expired(&e) {
                        self.session_ended("Your session has ended. Please sign in again.");
                    } else {
                        // A colleague changed it, or the screen is out of date: fetch their changes now.
                        if api::is_server() && (e.starts_with("Someone else changed") || e.contains("out of date")) {
                            self.refresh_from_server();
                        }
                        self.toast(false, e)
                    }
                }
            }
        });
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
        self.refresh_from_server();
    }

    /// A request failed: sign out when the session has ended, else show the error.
    pub fn fail(self, error: impl Into<String>) {
        let error = error.into();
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

    /// Company server: pick up colleagues' changes when the data moved on,
    /// and notice a session that ended. Skipped while a command is running
    /// (its reply brings fresh data anyway).
    pub fn refresh_from_server(self) {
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

    pub fn money(&self, x: f64) -> String {
        crate::fmt::money(x, &self.currency())
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}
