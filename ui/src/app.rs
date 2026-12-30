//! Application shell: loading, sign-in, sidebar, top bar and routing.

use jerp_core::{EntityKind, Id, Module};
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::api;
use crate::components::{Avatar, Empty};
use crate::entity::EntityPage;
use crate::branding::{has_logo, CompanyMark};
use crate::icons::{Icon, Logo};
use crate::modals::ModalHost;
use crate::pages::{
    admin, board::Board, builder::ReportBuilder, calendar::CalendarPage, careers::Careers,
    crm::{ActivitiesPage, ForecastPage}, dashboard::Dashboard,
    hiring::RecruitingReports, integrity::IntegrityPage, ops::{pending, ApprovalsPage, BankPage, ContractsPage, MaintenancePage, PlanningPage}, people,
    payroll::{Payroll, PayrollRulesPage}, reports::Reports, server::ServerConsole,
    stock::StockPage,
};
use crate::state::{hash_page, nav_groups, opens, use_app, AppState, Modal, Page};

#[component]
pub fn App() -> impl IntoView {
    let st = AppState::new();
    provide_context(st);

    // Load data, then restore the last session.
    let load = move || {
        st.load_error.set(None);
        leptos::task::spawn_local(async move {
            match api::load().await {
                Ok(db) => {
                    if let Some(u) = api::session(&db).await {
                        st.user.set(Some(u));
                    }
                    st.db.set(db);
                    st.ready.set(true);
                    if let Some(msg) = api::startup_notice().await {
                        st.toast(false, msg);
                    }
                }
                Err(e) => st.load_error.set(Some(e)),
            }
        })
    };
    load();

    // Theme (this browser remembers it with the other preferences).
    Effect::new(move |_| {
        let dark = st.dark.get();
        if let Some(el) = document().document_element() {
            let _ = el.set_attribute("data-theme", if dark { "dark" } else { "light" });
        }
    });

    // The person's own theme, date format and start page.
    crate::prefs::follow(st);

    // The company's color, document layout and tab icon.
    crate::branding::apply_look(st);

    // Back/forward buttons and deep links.
    let on_hash = Closure::<dyn Fn()>::new(move || {
        if let Some(p) = hash_page() {
            if p == Page::Careers && st.user.get_untracked().is_none() {
                st.show_careers.set(true);
            } else if st.page.get_untracked() != p {
                st.follow_address(p);
            }
        }
    });
    window().set_onhashchange(Some(on_hash.as_ref().unchecked_ref()));
    on_hash.forget();

    // Note activity, for signing out idle screens.
    let active = Closure::<dyn Fn()>::new(move || st.active_at.set_value(js_sys::Date::now()));
    for ev in ["pointerdown", "pointermove", "keydown", "wheel", "touchstart"] {
        let _ = document().add_event_listener_with_callback(ev, active.as_ref().unchecked_ref());
    }
    active.forget();

    // Browser edition: another tab saved something.
    let stored = Closure::<dyn Fn()>::new(move || st.refresh());
    let _ = window().add_event_listener_with_callback("storage", stored.as_ref().unchecked_ref());
    stored.forget();

    // Every 15 s and when the window gets focus: idle sign-out, colleagues' changes.
    let refresh = Closure::<dyn Fn()>::new(move || st.tick());
    let _ = window().set_interval_with_callback_and_timeout_and_arguments_0(refresh.as_ref().unchecked_ref(), 15_000);
    let _ = window().add_event_listener_with_callback("focus", refresh.as_ref().unchecked_ref());
    refresh.forget();

    // Keyboard shortcuts: Esc closes, Ctrl/Cmd+K or "/" focuses search.
    let on_key = Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
        let key = e.key();
        if key == "Escape" {
            if st.modal.get_untracked().is_some() {
                st.modal.set(None);
            } else {
                st.esc.update(|n| *n += 1);
            }
        } else if (key == "k" && (e.ctrl_key() || e.meta_key())) || (key == "/" && !typing()) {
            e.prevent_default();
            if let Some(el) = document().get_element_by_id("global-search") {
                if let Ok(el) = el.dyn_into::<web_sys::HtmlElement>() {
                    let _ = el.focus();
                }
            }
        }
    });
    let _ = document().add_event_listener_with_callback("keydown", on_key.as_ref().unchecked_ref());
    on_key.forget();

    // Re-render the root only when signing in or out, not on every user update.
    let signed_in = Memo::new(move |_| !st.leaving.get() && st.user.with(|u| u.is_some()));
    // A customer's portal account gets the customer portal, not the staff app.
    let customer = Memo::new(move |_| st.user.with(|u| u.as_ref().is_some_and(|u| u.role == jerp_core::Role::Customer)));
    // A vendor's portal account gets the supplier portal.
    let supplier = Memo::new(move |_| st.user.with(|u| u.as_ref().is_some_and(|u| u.role == jerp_core::Role::Supplier)));
    view! {
        // First, so that printing a document can leave out everything after it.
        <ModalHost/>
        {move || {
            if let Some(e) = st.load_error.get() {
                let title = if api::unreachable(&e) { "Cannot reach the company server" } else { "Could not open your company data" };
                view! {
                    <div class="splash" role="alert">
                        <Logo size=64/>
                        <h2>{title}</h2>
                        <p class="muted">{e}</p>
                        <button class="btn primary" on:click=move |_| load()><Icon name="refresh"/><span>"Try again"</span></button>
                    </div>
                }
                .into_any()
            } else if !st.ready.get() {
                view! {
                    <div class="splash">
                        <Logo size=64/>
                        <div class="spinner"></div>
                        <p class="muted">"Loading JERP…"</p>
                    </div>
                }
                .into_any()
            } else if st.show_careers.get() && !signed_in.get() && st.db.with(|d| d.module_on(Module::Recruiting)) {
                view! { <Careers public=true/> }.into_any()
            } else if !signed_in.get() {
                view! { <Login/> }.into_any()
            } else if customer.get() {
                view! { <crate::pages::portal::Portal/> }.into_any()
            } else if supplier.get() {
                view! { <crate::pages::supplier_portal::SupplierPortal/> }.into_any()
            } else {
                view! { <Shell/> }.into_any()
            }
        }}
        <Toasts/>
    }
}

fn typing() -> bool {
    document()
        .active_element()
        .map(|el| matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"))
        .unwrap_or(false)
}

// ───────────────────────────── sign in ─────────────────────────────

#[component]
fn Login() -> impl IntoView {
    let st = use_app();
    let username = RwSignal::new(if api::is_server() { String::new() } else { String::from("admin") });
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let signing_in = RwSignal::new(false);
    // Two-factor sign-in: the code field appears when the server asks for it.
    let code = RwSignal::new(String::new());
    let need_code = RwSignal::new(false);
    // Company server: forgotten passwords, and the form of a reset link.
    let reset_offered = RwSignal::new(false);
    let forgot = RwSignal::new(false);
    let reset = RwSignal::new(crate::account::reset_token());
    let info = RwSignal::new(None::<String>);
    if api::is_server() {
        leptos::task::spawn_local(async move {
            let offered = crate::account::password_reset_offered().await;
            let _ = reset_offered.try_set(offered);
        });
    }
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if signing_in.get_untracked() {
            return;
        }
        let (u, p, c) = (username.get_untracked(), password.get_untracked(), code.get_untracked());
        signing_in.set(true);
        info.set(None);
        leptos::task::spawn_local(async move {
            match api::login(&u, &p, &c).await {
                Ok((user, db)) => {
                    error.set(None);
                    signing_in.set(false);
                    st.db.set(db);
                    // Signing in removes this form: touch none of its signals after this.
                    st.login(user);
                }
                Err(e) => {
                    match crate::account::two_factor_asked(&e) {
                        Some(msg) => {
                            need_code.set(true);
                            code.set(String::new());
                            error.set(Some(if msg.is_empty() { "Enter the code from your authenticator app.".into() } else { msg }));
                        }
                        None => error.set(Some(e)),
                    }
                    signing_in.set(false);
                }
            }
        });
    };
    let logo = Memo::new(move |_| has_logo(st));
    let demo = [
        ("admin", "admin", "Administrator"),
        ("emma", "demo", "Finance"),
        ("lukas", "demo", "Sales"),
        ("felix", "demo", "HR"),
        ("amira", "demo", "Recruiting"),
        ("lea", "demo", "Warehouse"),
    ];
    view! {
        <div class="login">
            <div class="login-art">
                <div class="login-art-inner">
                    <CompanyMark size=72/>
                    <h1>{move || if logo.get() { st.db.with(|d| d.settings.company_name.clone()) } else { "JERP".to_string() }}</h1>
                    <p>"Finance, sales, inventory, manufacturing, people and hiring — in one beautiful app."</p>
                    <ul class="feature-list">
                        <li><Icon name="receipt"/>"Invoices, bills, payments & live financial statements"</li>
                        <li><Icon name="box"/>"Stock, purchasing and production"</li>
                        <li><Icon name="users"/>"HR, time off, expenses and payroll"</li>
                        <li><Icon name="kanban"/>"Recruiting pipeline with a public careers page"</li>
                    </ul>
                </div>
            </div>
            <div class="login-panel">
                <form class="login-card" on:submit=submit style:display=move || if forgot.get() || reset.with(Option::is_some) { "none" } else { "flex" }>
                    <h2>"Welcome back"</h2>
                    <p class="muted">"Sign in to your workspace"</p>
                    <label class="field">
                        <span class="label">"Username"</span>
                        <input type="text" autocomplete="username" required prop:value=move || username.get() on:input=move |ev| username.set(event_target_value(&ev))/>
                    </label>
                    <label class="field">
                        <span class="label">"Password"</span>
                        <input type="password" autocomplete="current-password" prop:value=move || password.get() on:input=move |ev| password.set(event_target_value(&ev))/>
                    </label>
                    {move || need_code.get().then(|| view! {
                        <label class="field">
                            <span class="label">"Code from your authenticator app"</span>
                            <input type="text" inputmode="numeric" autocomplete="one-time-code" required autofocus
                                prop:value=move || code.get() on:input=move |ev| code.set(event_target_value(&ev))/>
                            <span class="muted small">"Lost your phone? Enter one of your recovery codes instead."</span>
                        </label>
                    })}
                    {move || info.get().map(|t| view! { <div class="form-info" role="status"><Icon name="check"/>{t}</div> })}
                    {move || error.get().map(|e| view! { <div class="form-error" role="alert"><Icon name="alert"/>{e}</div> })}
                    <button type="submit" class="btn primary block" disabled=move || signing_in.get()>
                        {move || if signing_in.get() { "Signing in…" } else { "Sign in" }}
                    </button>
                    // Company server: single sign-on, when set up.
                    <crate::sso::SsoSignIn error=error/>
                    // A company server holds real accounts: no demo shortcuts there.
                    {(!api::is_server()).then(|| view! {
                        <div class="demo-users">
                            <span class="muted small">"Demo accounts — click to fill in:"</span>
                            <div class="chips">
                                {demo.into_iter().map(|(u, p, role)| view! {
                                    <button type="button" class="chip" on:click=move |_| { username.set(u.into()); password.set(p.into()); }>
                                        <strong>{u}</strong>" · "{role}
                                    </button>
                                }).collect_view()}
                            </div>
                        </div>
                    })}
                    {move || reset_offered.get().then(|| view! {
                        <button type="button" class="link-btn center" on:click=move |_| { error.set(None); info.set(None); forgot.set(true); }>
                            <Icon name="key"/>" Forgot password?"
                        </button>
                    })}
                    {move || st.db.with(|d| d.module_on(Module::Recruiting)).then(|| view! {
                        <button type="button" class="link-btn center" on:click=move |_| st.show_careers.set(true)>
                            <Icon name="globe"/>" View our careers page"
                        </button>
                    })}
                </form>
                {move || forgot.get().then(|| view! { <crate::account::ForgotPassword open=forgot info=info/> })}
                {move || reset.get().map(|token| view! { <crate::account::ResetPassword token=token open=reset info=info/> })}
                {api::desktop_home().map(|_| view! {
                    <button type="button" class="link-btn center" on:click=move |_| api::use_device_data()>
                        <Icon name="undo"/>" Use this device's data instead"
                    </button>
                })}
                <p class="muted small center">{if api::is_tauri() { "Data is stored on this device." } else if api::is_server() { "Company server · your team shares the same data." } else { "Web edition · data is stored in this browser." }}</p>
            </div>
        </div>
    }
}

// ───────────────────────────── shell ─────────────────────────────

#[component]
fn Shell() -> impl IntoView {
    let st = use_app();
    // A memo, so that the page is rebuilt only when this answer changes, not
    // with every change to the data (which would close open forms).
    let setup_pending = Memo::new(move |_| {
        st.db.with(|d| d.settings.setup_pending) && st.user.with(|u| u.as_ref().is_some_and(|u| u.role == jerp_core::Role::Admin))
    });
    let compact = crate::prefs::compact(st);
    // Desktop and browser: workflow rules that wait for a date, once a day.
    crate::pages::workflows::date_rules_at_start();
    view! {
        <div class=move || match (st.nav_open.get(), compact.get()) {
            (true, true) => "shell nav-open compact",
            (true, false) => "shell nav-open",
            (false, true) => "shell compact",
            (false, false) => "shell",
        }>
            <Sidebar/>
            <div class="scrim" on:click=move |_| st.nav_open.set(false)></div>
            <div class="main">
                <Topbar/>
                <main class="content">{move || match setup_pending.get() {
                    // After Start fresh: the company's details come first.
                    true => view! { <admin::CompanySetup/> }.into_any(),
                    false => page_view(st.page.get()),
                }}</main>
            </div>
        </div>
    }
}

fn page_view(page: Page) -> AnyView {
    let st = use_app();
    if !page.available() {
        return view! {
            <div class="page">
                <Empty icon="server" title="Only on a company server" text="This page is available when JERP runs on your company server."/>
            </div>
        }
        .into_any();
    }
    let allowed = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| st.db.with_untracked(|d| opens(u, d, page))));
    if !allowed {
        return view! {
            <div class="page">
                <Empty icon="lock" title="No access" text="Your role does not include this area. Ask an administrator if you need it."/>
            </div>
        }
        .into_any();
    }
    use EntityKind as E;
    match page {
        Page::Dashboard => view! { <Dashboard/> }.into_any(),
        Page::Leads => view! { <EntityPage kind=E::Lead/> }.into_any(),
        Page::Opportunities => view! { <Board kind=E::Opportunity/> }.into_any(),
        Page::Customers => view! { <EntityPage kind=E::Customer/> }.into_any(),
        Page::Contacts => view! { <EntityPage kind=E::Contact/> }.into_any(),
        Page::Activities => view! { <ActivitiesPage/> }.into_any(),
        Page::Campaigns => view! { <EntityPage kind=E::Campaign/> }.into_any(),
        Page::Forecast => view! { <ForecastPage/> }.into_any(),
        Page::Cases => view! { <Board kind=E::Case/> }.into_any(),
        Page::SalesOrders => view! { <EntityPage kind=E::SalesOrder/> }.into_any(),
        Page::Vendors => view! { <EntityPage kind=E::Vendor/> }.into_any(),
        Page::PurchaseOrders => view! { <EntityPage kind=E::PurchaseOrder/> }.into_any(),
        Page::Products => view! { <EntityPage kind=E::Product/> }.into_any(),
        Page::Stock => view! { <StockPage/> }.into_any(),
        Page::StockMoves => view! { <EntityPage kind=E::StockMove/> }.into_any(),
        Page::Transfers => view! { <EntityPage kind=E::Transfer/> }.into_any(),
        Page::Warehouses => view! { <EntityPage kind=E::Warehouse/> }.into_any(),
        Page::Boms => view! { <EntityPage kind=E::Bom/> }.into_any(),
        Page::WorkOrders => view! { <EntityPage kind=E::WorkOrder/> }.into_any(),
        Page::Invoices => view! { <EntityPage kind=E::Invoice/> }.into_any(),
        Page::Bills => view! { <EntityPage kind=E::Bill/> }.into_any(),
        Page::Payments => view! { <EntityPage kind=E::Payment/> }.into_any(),
        Page::Journal => view! { <EntityPage kind=E::JournalEntry/> }.into_any(),
        Page::Accounts => view! { <EntityPage kind=E::Account/> }.into_any(),
        Page::CostCenters => view! { <EntityPage kind=E::CostCenter/> }.into_any(),
        Page::Reports => view! { <Reports/> }.into_any(),
        Page::Assets => view! { <admin::AssetsPage/> }.into_any(),
        Page::Employees => view! { <EntityPage kind=E::Employee/> }.into_any(),
        Page::Departments => view! { <EntityPage kind=E::Department/> }.into_any(),
        Page::Leave => view! { <EntityPage kind=E::LeaveRequest/> }.into_any(),
        Page::Expenses => view! { <EntityPage kind=E::ExpenseClaim/> }.into_any(),
        Page::Payroll => view! { <Payroll/> }.into_any(),
        Page::PayItems => view! { <EntityPage kind=E::PayItem/> }.into_any(),
        Page::PayrollRules => view! { <PayrollRulesPage/> }.into_any(),
        Page::Pipeline => view! { <Board kind=E::Candidate/> }.into_any(),
        Page::Jobs => view! { <EntityPage kind=E::Job/> }.into_any(),
        Page::Candidates => view! { <EntityPage kind=E::Candidate/> }.into_any(),
        Page::Interviews => view! { <EntityPage kind=E::Interview/> }.into_any(),
        Page::Careers => view! { <Careers/> }.into_any(),
        Page::Projects => view! { <EntityPage kind=E::Project/> }.into_any(),
        Page::Board => view! { <Board kind=E::Task/> }.into_any(),
        Page::Timesheets => view! { <EntityPage kind=E::TimeEntry/> }.into_any(),
        Page::Users => view! { <EntityPage kind=E::User/> }.into_any(),
        Page::Settings => view! { <admin::SettingsPage/> }.into_any(),
        Page::Data => view! { <admin::DataPage/> }.into_any(),
        Page::Audit => view! { <admin::AuditPage/> }.into_any(),
        Page::Calendar => view! { <CalendarPage/> }.into_any(),
        Page::Approvals => view! { <ApprovalsPage/> }.into_any(),
        Page::ReportBuilder => view! { <ReportBuilder/> }.into_any(),
        Page::Contracts => view! { <ContractsPage/> }.into_any(),
        Page::PriceLists => view! { <EntityPage kind=E::PriceList/> }.into_any(),
        Page::Returns => view! { <EntityPage kind=E::ReturnOrder/> }.into_any(),
        Page::Quotas => view! { <EntityPage kind=E::Quota/> }.into_any(),
        Page::Knowledge => view! { <EntityPage kind=E::Article/> }.into_any(),
        Page::Requisitions => view! { <EntityPage kind=E::Requisition/> }.into_any(),
        Page::Planning => view! { <PlanningPage/> }.into_any(),
        Page::Inspections => view! { <EntityPage kind=E::Inspection/> }.into_any(),
        Page::Equipment => view! { <EntityPage kind=E::Equipment/> }.into_any(),
        Page::Maintenance => view! { <MaintenancePage/> }.into_any(),
        Page::Bank => view! { <BankPage/> }.into_any(),
        Page::Budgets => view! { <EntityPage kind=E::Budget/> }.into_any(),
        Page::CashForecast => view! { <crate::pages::forecast::CashForecastPage/> }.into_any(),
        Page::Reviews => view! { <EntityPage kind=E::Review/> }.into_any(),
        Page::Offers => view! { <EntityPage kind=E::Offer/> }.into_any(),
        Page::EmailTemplates => view! { <EntityPage kind=E::EmailTemplate/> }.into_any(),
        Page::RecruitingReports => view! { <RecruitingReports/> }.into_any(),
        Page::Integrity => view! { <IntegrityPage/> }.into_any(),
        Page::ServerConsole => view! { <ServerConsole/> }.into_any(),
        Page::EmploymentHistory => view! { <EntityPage kind=E::Employment/> }.into_any(),
        Page::Holidays => view! { <people::HolidaysPage/> }.into_any(),
        Page::WorkingTime => view! { <people::WorkingTimePage/> }.into_any(),
        Page::Trainings => view! { <people::TrainingsPage/> }.into_any(),
        Page::Leavers => view! { <EntityPage kind=E::Termination/> }.into_any(),
        Page::OrgChart => view! { <people::OrgChart/> }.into_any(),
        Page::Deliveries => view! { <EntityPage kind=E::Delivery/> }.into_any(),
        Page::Receipts => view! { <EntityPage kind=E::Receipt/> }.into_any(),
        Page::StockCounts => view! { <EntityPage kind=E::StockCount/> }.into_any(),
        Page::VendorPrices => view! { <EntityPage kind=E::VendorPrice/> }.into_any(),
        Page::Rfqs => view! { <EntityPage kind=E::Rfq/> }.into_any(),
        Page::VendorQuotes => view! { <EntityPage kind=E::VendorQuote/> }.into_any(),
        Page::Production => view! { <crate::pages::production::ProductionPage/> }.into_any(),
        Page::WorkCenters => view! { <EntityPage kind=E::WorkCenter/> }.into_any(),
        Page::Routings => view! { <EntityPage kind=E::Routing/> }.into_any(),
        Page::InventoryReports => view! { <crate::pages::stock::InventoryReports/> }.into_any(),
        Page::Me => view! { <crate::pages::me::MePage/> }.into_any(),
        Page::MyDay => view! { <crate::pages::my_day::MyDayPage/> }.into_any(),
        Page::WarehouseMode => view! { <crate::pages::warehouse::WarehouseMode/> }.into_any(),
    }
}

/// Small counters next to navigation entries.
fn nav_badge(d: &jerp_core::Database, page: Page, today: &str, user: Option<&jerp_core::User>) -> usize {
    use jerp_core::{ActivityStatus, Approval, InvoiceStatus, LeadStatus, Stage};
    let me = user.map(|u| u.id);
    match page {
        Page::Activities => d
            .activities
            .iter()
            .filter(|a| a.status == ActivityStatus::Open && a.owner_id == me && !a.date.is_empty() && a.date.as_str() <= today)
            .count(),
        Page::Leads => d.leads.iter().filter(|l| l.status == LeadStatus::New).count(),
        Page::Cases => d.cases.iter().filter(|c| c.is_open() && !c.due_date.is_empty() && c.due_date.as_str() < today).count(),
        // What the user may decide, as on the approvals page.
        Page::Leave => user.map_or(0, |u| {
            d.leave_requests.iter().filter(|l| l.status == Approval::Pending && d.may_reject(u, EntityKind::LeaveRequest, l.id)).count()
        }),
        Page::Expenses => user.map_or(0, |u| {
            d.expense_claims.iter().filter(|e| e.status == Approval::Pending && d.may_reject(u, EntityKind::ExpenseClaim, e.id)).count()
        }),
        Page::Transfers => d.transfers.iter().filter(|t| t.status == jerp_core::TransferStatus::InTransit).count(),
        Page::Deliveries => d.deliveries.iter().filter(|x| x.status == jerp_core::ShipStatus::Draft).count(),
        Page::Receipts => d.receipts.iter().filter(|x| x.status == jerp_core::ShipStatus::Draft).count(),
        Page::StockCounts => d.stock_counts.iter().filter(|x| x.status == jerp_core::CountStatus::Counting).count(),
        Page::Pipeline => d.candidates.iter().filter(|c| c.stage == Stage::Applied).count(),
        Page::Invoices => d
            .invoices
            .iter()
            .filter(|i| matches!(i.status, InvoiceStatus::Posted | InvoiceStatus::Partial) && i.due_date.as_str() < today)
            .count(),
        Page::Stock => d.stock_levels().iter().filter(|r| r.low()).count(),
        Page::Approvals => user.map_or(0, |u| pending(d, u).len()),
        Page::Bank => d.bank_transactions.iter().filter(|b| b.status == jerp_core::BankStatus::Unmatched).count(),
        Page::Maintenance => d
            .maintenance_orders
            .iter()
            .filter(|m| m.status == jerp_core::WoStatus::Planned && !m.planned_date.is_empty() && m.planned_date.as_str() < today)
            .count(),
        Page::Contracts => d.contract_stats(today).to_bill,
        Page::Requisitions => d.requisitions.iter().filter(|r| r.status == jerp_core::ReqStatus::Approved).count(),
        // Sent requests whose answers are due.
        Page::Rfqs => d.rfqs.iter().filter(|r| r.status == jerp_core::RfqStatus::Sent && !r.due_date.is_empty() && r.due_date.as_str() <= today).count(),
        Page::Offers => d
            .offers
            .iter()
            .filter(|o| matches!(o.status, jerp_core::OfferStatus::Approved | jerp_core::OfferStatus::Sent))
            .count(),
        _ => 0,
    }
}

#[component]
fn Sidebar() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let company = move || st.db.with(|d| d.settings.company_name.clone());
    let logo = Memo::new(move |_| has_logo(st));
    view! {
        <aside class="sidebar">
            <div class="brand">
                <CompanyMark size=34/>
                // With the company's logo its name comes first.
                <div class="brand-text">
                    {move || if logo.get() {
                        view! { <strong>{company}</strong><span>"JERP"</span> }.into_any()
                    } else {
                        view! { <strong>"JERP"</strong><span>{company}</span> }.into_any()
                    }}
                </div>
            </div>
            <nav class="nav">
                {move || {
                    let t = today.clone();
                    nav_groups()
                        .into_iter()
                        .filter_map(|(group, pages)| {
                            let visible: Vec<Page> = pages.into_iter().filter(|p| p.available() && st.allows(*p)).collect();
                            if visible.is_empty() {
                                return None;
                            }
                            let items = visible
                                .into_iter()
                                .map(|p| {
                                    let info = p.info();
                                    let t2 = t.clone();
                                    let badge = move || st.user.with(|u| st.db.with(|d| nav_badge(d, p, &t2, u.as_ref())));
                                    view! {
                                        <a
                                            href={format!("#{}", info.slug)}
                                            class=move || if st.page.get() == p { "nav-item active" } else { "nav-item" }
                                            on:click=move |ev| { ev.prevent_default(); st.go(p); }
                                        >
                                            <Icon name=info.icon/>
                                            <span class="nav-label">{info.title}</span>
                                            {move || { let n = badge(); (n > 0).then(|| view! { <span class="nav-badge">{n}</span> }) }}
                                        </a>
                                    }
                                })
                                .collect_view();
                            Some(view! {
                                <div class="nav-group">
                                    <span class="nav-title">{group}</span>
                                    {items}
                                </div>
                            })
                        })
                        .collect_view()
                }}
            </nav>
            <div class="sidebar-foot">
                {api::desktop_home().map(|_| view! {
                    <button type="button" class="link-btn" on:click=move |_| api::use_device_data()>
                        <Icon name="undo"/>" This device's data"
                    </button>
                })}
                <span class="muted small">{if api::is_tauri() { "Desktop edition" } else if api::is_server() { "Company server" } else { "Web edition" }} " · v" {env!("CARGO_PKG_VERSION")}</span>
            </div>
        </aside>
    }
}

#[component]
fn Topbar() -> impl IntoView {
    let st = use_app();
    let menu = RwSignal::new(false);
    // Esc closes the account menu.
    Effect::new(move |_| {
        st.esc.track();
        menu.set(false);
    });
    let title = move || st.page.get().info().title;
    let name = move || st.user.with(|u| u.as_ref().map(display_name).unwrap_or_default());
    let role = move || st.user.with(|u| u.as_ref().map(|u| crate::fmt::humanize(u.role.as_str())).unwrap_or_default());
    let change_pw = move |_| {
        menu.set(false);
        if let Some(u) = st.user.get_untracked() {
            st.modal.set(Some(Modal::Password { user_id: u.id, name: u.username.clone(), base: api::rev(), refresh: None }));
        }
    };
    view! {
        <header class="topbar">
            <button class="icon-btn only-sm" title="Menu" aria-label="Menu" on:click=move |_| st.nav_open.update(|o| *o = !*o)><Icon name="menu"/></button>
            <h2 class="topbar-title">{title}</h2>
            <GlobalSearch/>
            <div class="topbar-actions">
                {move || st.busy.get().then(|| view! { <div class="spinner sm" title="Working…" role="status" aria-label="Working…"></div> })}
                <button class="icon-btn" title="Toggle dark mode" aria-label="Toggle dark mode" on:click=move |_| crate::prefs::toggle_dark(st)>
                    {move || if st.dark.get() { view! { <Icon name="sun"/> }.into_any() } else { view! { <Icon name="moon"/> }.into_any() }}
                </button>
                <crate::account::Bell/>
                <div class="user-menu">
                    <button class="user-chip" aria-label="Account menu" aria-haspopup="menu" aria-expanded=move || menu.get().to_string() on:click=move |_| menu.update(|m| *m = !*m)>
                        {move || view! { <Avatar name=name()/> }}
                        <span class="user-text hide-sm"><strong>{name}</strong><small>{role}</small></span>
                        <Icon name="chevron-down" class="hide-sm"/>
                    </button>
                    {move || menu.get().then(|| view! {
                        <div class="menu-scrim" on:click=move |_| menu.set(false)></div>
                        <div class="dropdown">
                            <button on:click=change_pw><Icon name="key"/><span>"Change password"</span></button>
                            <button on:click=move |_| { menu.set(false); st.modal.set(Some(Modal::Notifications)); }><Icon name="bell"/><span>"Notifications"</span></button>
                            <button on:click=move |_| { menu.set(false); st.modal.set(Some(Modal::Preferences)); }><Icon name="settings"/><span>"Preferences"</span></button>
                            {api::is_server().then(|| view! {
                                <button on:click=move |_| { menu.set(false); st.modal.set(Some(Modal::TwoFactor)); }><Icon name="shield-check"/><span>"Two-factor sign-in"</span></button>
                            })}
                            {st.can(Module::Recruiting).then(|| view! {
                                <button on:click=move |_| { menu.set(false); st.go(Page::Careers); }><Icon name="globe"/><span>"Careers page"</span></button>
                            })}
                            <hr/>
                            <button on:click=move |_| { menu.set(false); st.leave(move || st.logout()); }><Icon name="logout"/><span>"Sign out"</span></button>
                        </div>
                    })}
                </div>
            </div>
        </header>
    }
}

/// Full name, or the username when no name is set.
fn display_name(u: &jerp_core::User) -> String {
    if u.full_name.trim().is_empty() {
        u.username.clone()
    } else {
        u.full_name.clone()
    }
}

/// A result of the global search: a page, or a record.
#[derive(Clone, PartialEq)]
struct Hit {
    page: Option<Page>,
    kind: EntityKind,
    id: Id,
    title: String,
    label: String,
    icon: &'static str,
}

/// Other words people use for what a page holds, from other ERP, CRM and
/// HR systems, so that the search finds the page by them too.
fn page_synonyms(page: Page) -> &'static str {
    match page {
        Page::Customers => "accounts business partners debtors clients kunden debitoren geschäftspartner",
        Page::Vendors => "suppliers business partners creditors lieferanten kreditoren",
        Page::Contacts => "people persons ansprechpartner kontakte",
        Page::Leads => "prospects interessenten",
        Page::Opportunities => "deals pipeline chancen verkaufschancen",
        Page::SalesOrders => "quotes quotations offers sales orders angebote aufträge auftragsbestätigung",
        Page::PurchaseOrders => "purchase orders procurement bestellungen einkauf",
        Page::Requisitions => "purchase requisitions purchase requests banf bedarfsanforderung",
        Page::Products => "materials items articles material artikel",
        Page::Stock => "inventory stock levels bestand lager",
        Page::StockMoves => "goods issue goods receipt material movements warenausgang wareneingang lagerbewegungen",
        Page::Deliveries => "delivery notes shipments outbound picking packing slips back orders lieferscheine lieferungen warenausgang rückstand",
        Page::Receipts => "goods receipts inbound receiving grn returns to vendor wareneingang rücksendung lieferant",
        Page::StockCounts => "physical inventory stock taking cycle count inventur zählung",
        Page::VendorPrices => "supplier price lists purchasing info records source list einkaufspreise lieferantenpreise",
        Page::Rfqs => "rfq request for quotation tender bids sourcing quote comparison anfrage angebotsvergleich ausschreibung",
        Page::VendorQuotes => "supplier quotes bids offers vendor scorecard lieferantenangebote lieferantenbewertung",
        Page::InventoryReports => "stock valuation movement summary stock aging lot traceability batch serial lagerbewertung chargen seriennummern",
        Page::Warehouses => "plants storage locations lagerorte werke",
        Page::Invoices => "billing customer invoices ar accounts receivable rechnungen ausgangsrechnungen",
        Page::Bills => "vendor invoices ap accounts payable eingangsrechnungen",
        Page::Journal => "general ledger gl postings journal entries buchungen hauptbuch",
        Page::Accounts => "chart of accounts gl accounts kontenplan sachkonten",
        Page::CostCenters => "cost centres profit centers kostenstellen",
        Page::Reports => "profit and loss balance sheet trial balance sales analysis bwa bilanz guv",
        Page::Payments => "incoming payments outgoing payments zahlungen",
        Page::Bank => "bank statements reconciliation kontoauszüge",
        Page::CashForecast => "cash flow forecast liquidity planning treasury 13 weeks cash planning liquiditätsplanung liquiditätsvorschau",
        Page::Assets => "fixed assets depreciation anlagen abschreibung",
        Page::Employees => "staff personnel workers personal mitarbeiter",
        Page::Payroll => "salaries wages lohn gehalt abrechnung",
        Page::Leave => "absences vacation holidays time off urlaub abwesenheit",
        Page::Expenses => "travel expenses reisekosten spesen",
        Page::Settings => "company code company settings configuration firma einstellungen",
        Page::Data => "import export migration datenübernahme",
        Page::Contracts => "subscriptions service contracts verträge abos",
        Page::Returns => "rma returns credit notes retouren gutschriften",
        Page::Cases => "tickets support service requests helpdesk",
        Page::WorkOrders => "production orders manufacturing orders fertigungsaufträge",
        Page::Boms => "bill of materials stücklisten",
        Page::Production => "capacity planning load scheduling shop floor operations wip costing kapazitätsplanung fertigungssteuerung",
        Page::WorkCenters => "machines lines workplaces capacity arbeitsplätze maschinen",
        Page::Routings => "operations process steps work plans arbeitspläne",
        Page::Me => "self-service employee self service ess my profile my payslips my time off my expenses mein bereich gehaltsabrechnung urlaubsantrag",
        Page::MyDay => "today to do todo work list worklist inbox tasks exceptions alerts management by exception mein tag aufgaben",
        Page::WarehouseMode => "scanner handheld barcode mobile picking packing put away putaway wave pick list shipping label cycle count scannen kommissionierung verpacken einlagern",
        _ => "",
    }
}

#[component]
fn GlobalSearch() -> impl IntoView {
    let st = use_app();
    let q = RwSignal::new(String::new());
    // Esc closes the result list.
    Effect::new(move |prev: Option<u32>| {
        let n = st.esc.get();
        if prev.is_some() {
            q.set(String::new());
        }
        n
    });
    let results = Memo::new(move |_| {
        let query = q.get().trim().to_lowercase();
        if query.chars().count() < 2 {
            return Vec::<Hit>::new();
        }
        let kinds = [
            EntityKind::Customer,
            EntityKind::Contact,
            EntityKind::Opportunity,
            EntityKind::Case,
            EntityKind::Campaign,
            EntityKind::Vendor,
            EntityKind::Product,
            EntityKind::Employee,
            EntityKind::Candidate,
            EntityKind::Lead,
            EntityKind::Job,
            EntityKind::Project,
            EntityKind::Invoice,
            EntityKind::Bill,
            EntityKind::SalesOrder,
            EntityKind::PurchaseOrder,
            EntityKind::Contract,
            EntityKind::Article,
            EntityKind::Equipment,
            EntityKind::Requisition,
            EntityKind::ReturnOrder,
            EntityKind::Offer,
        ];
        let mut out: Vec<Hit> = Page::ALL
            .into_iter()
            .filter(|p| p.available() && st.allows(*p))
            .filter(|p| {
                let info = p.info();
                info.title.to_lowercase().contains(&query) || page_synonyms(*p).contains(&query)
            })
            .take(4)
            .map(|p| {
                let info = p.info();
                Hit { page: Some(p), kind: EntityKind::Customer, id: 0, title: info.title.to_string(), label: "Page".into(), icon: info.icon }
            })
            .collect();
        st.db.with(|d| {
            for k in kinds {
                let allowed = d.module_on(k.module()) && st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role.sees(k)));
                if !allowed {
                    continue;
                }
                for (id, title) in d.options(k) {
                    if title.to_lowercase().contains(&query) {
                        let meta = jerp_core::meta(k);
                        out.push(Hit { page: None, kind: k, id, title, label: meta.singular.to_string(), icon: meta.icon });
                        if out.len() >= 12 {
                            return;
                        }
                    }
                }
            }
        });
        out
    });
    // Highlighted result (ArrowUp/ArrowDown move it, Enter opens it).
    let hi = RwSignal::new(0usize);
    let showing = move || q.with(|s| s.trim().chars().count() >= 2);
    let active = move || {
        let n = results.with(|r| r.len());
        (showing() && n > 0).then(|| hi.get().min(n - 1))
    };
    let on_key = move |e: web_sys::KeyboardEvent| {
        let n = results.with_untracked(|r| r.len());
        if !showing() || n == 0 {
            return;
        }
        let cur = hi.get_untracked().min(n - 1);
        let next = match e.key().as_str() {
            "ArrowDown" => (cur + 1) % n,
            "ArrowUp" => (cur + n - 1) % n,
            "Enter" => {
                e.prevent_default();
                if let Some(h) = results.with_untracked(|r| r.get(cur).cloned()) {
                    q.set(String::new());
                    match h.page {
                        Some(p) => st.go(p),
                        None => st.open(h.kind, h.id),
                    }
                }
                return;
            }
            _ => return,
        };
        e.prevent_default();
        hi.set(next);
        if let Some(el) = document().get_element_by_id(&format!("gs-item-{next}")) {
            el.scroll_into_view_with_bool(false);
        }
    };
    view! {
        <div class="global-search">
            <Icon name="search"/>
            <input
                id="global-search"
                type="search"
                role="combobox"
                aria-label="Search records"
                aria-autocomplete="list"
                aria-controls="global-search-list"
                aria-expanded=move || if showing() { "true" } else { "false" }
                aria-activedescendant=move || active().map(|i| format!("gs-item-{i}"))
                placeholder="Search customers, contacts, deals, people, pages…  (Ctrl K)"
                prop:value=move || q.get()
                on:input=move |ev| { hi.set(0); q.set(event_target_value(&ev)) }
                on:keydown=on_key
            />
            {move || {
                let r = results.get();
                showing().then(|| {
                    if r.is_empty() {
                        view! { <div class="search-results" id="global-search-list"><p class="muted pad">"No matches"</p></div> }.into_any()
                    } else {
                        let items = r
                            .into_iter()
                            .enumerate()
                            .map(|(i, Hit { page, kind: k, id, title, label, icon })| {
                                view! {
                                    <button
                                        class="search-item"
                                        class:active=move || active() == Some(i)
                                        id=format!("gs-item-{i}")
                                        role="option"
                                        aria-selected=move || if active() == Some(i) { "true" } else { "false" }
                                        tabindex="-1"
                                        on:mousemove=move |_| if hi.get_untracked() != i { hi.set(i) }
                                        on:click=move |_| {
                                            q.set(String::new());
                                            match page {
                                                Some(p) => st.go(p),
                                                None => st.open(k, id),
                                            }
                                        }
                                    >
                                        <Icon name=icon/>
                                        <span>{title}</span>
                                        <small class="muted">{label}</small>
                                    </button>
                                }
                            })
                            .collect_view();
                        view! { <div class="search-results" id="global-search-list" role="listbox" aria-label="Search results">{items}</div> }.into_any()
                    }
                })
            }}
        </div>
    }
}

#[component]
fn Toasts() -> impl IntoView {
    let st = use_app();
    view! {
        <div class="toasts" role="status" aria-live="polite">
            {move || {
                st.toasts
                    .get()
                    .into_iter()
                    .map(|t| {
                        let id = t.id;
                        view! {
                            // Errors are read out at once, not after what is being read.
                            <div class={if t.ok { "toast ok" } else { "toast err" }} role={(!t.ok).then_some("alert")} on:click=move |_| st.toasts.update(|v| v.retain(|x| x.id != id))>
                                <Icon name={if t.ok { "check" } else { "alert" }}/>
                                <span>{t.text}</span>
                            </div>
                        }
                    })
                    .collect_view()
            }}
        </div>
    }
}

