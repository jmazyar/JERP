//! **My day** and **management exceptions**: what waits for a person today.
//!
//! * [`Database::my_day`] is everybody's own work list: approvals waiting for
//!   them, their overdue activities and tasks, their deals without a next
//!   step, their quotations that run out, their customers with overdue
//!   invoices, their cases, late orders, interviews, their own requests and
//!   certificates. Warehouse and purchasing also get low stock and late
//!   receipts; HR the certificates of the staff.
//! * [`Database::exceptions`] is for administrators, managers and finance:
//!   customers above their credit limit, late orders and receipts, low
//!   stock, projects over budget, contracts and certificates that run out,
//!   old bank lines, long overdue invoices, bills due this week, a payroll
//!   not run after pay day and the VAT return due (until it is marked filed).
//!
//! Both only read. They work on all of the data (a server) as well as on
//! what a screen holds: the data is first narrowed to what the user may see
//! (see [`Database::view_for`]), and every item checks the user's rights to
//! its records. Only items with something in them are returned.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::db::Database;
use crate::hr::CertificateAlert;
use crate::model::*;
use crate::money;
use crate::util::{add_days, fmt_iso, period_of, round2, AccountingPeriod};

/// Quotations that run out within this many days.
pub const QUOTE_DAYS: i64 = 7;
/// Contracts that end within this many days.
pub const CONTRACT_DAYS: i64 = 30;
/// Certificates that run out within this many days.
pub const CERTIFICATE_DAYS: i64 = 30;
/// Bank lines still unmatched after this many days.
pub const BANK_DAYS: i64 = 14;
/// Invoices overdue by more than this many days.
pub const OVERDUE_DAYS: i64 = 60;
/// Vendor bills due within this many days.
pub const BILL_DAYS: i64 = 7;
/// The day of the month salaries are paid: from then on, a month without
/// payroll is an exception.
pub const PAY_DAY: u32 = 25;

/// The part of the work an item belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkArea {
    Approvals,
    Agenda,
    Sales,
    Service,
    Purchasing,
    Warehouse,
    Finance,
    People,
    Projects,
}

impl WorkArea {
    pub const ALL: [WorkArea; 9] = [
        WorkArea::Approvals,
        WorkArea::Agenda,
        WorkArea::Sales,
        WorkArea::Service,
        WorkArea::Purchasing,
        WorkArea::Warehouse,
        WorkArea::Finance,
        WorkArea::People,
        WorkArea::Projects,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WorkArea::Approvals => "Approvals",
            WorkArea::Agenda => "Your agenda",
            WorkArea::Sales => "Sales",
            WorkArea::Service => "Service",
            WorkArea::Purchasing => "Purchasing",
            WorkArea::Warehouse => "Warehouse",
            WorkArea::Finance => "Finance",
            WorkArea::People => "People",
            WorkArea::Projects => "Projects",
        }
    }
}

/// How pressing an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Urgency {
    Info,
    Warning,
    Critical,
}

impl Urgency {
    pub fn label(self) -> &'static str {
        match self {
            Urgency::Info => "Info",
            Urgency::Warning => "Warning",
            Urgency::Critical => "Critical",
        }
    }
}

/// One record of an item, to show and open.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkRecord {
    pub kind: EntityKind,
    pub id: Id,
    pub title: String,
    pub detail: String,
}

/// Something that waits: a kind of record with what needs doing about it.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkItem {
    /// The same for the same kind of item (`quotes-expiring`).
    pub key: &'static str,
    pub area: WorkArea,
    pub label: String,
    /// How many (records, or 1 for a date that is due).
    pub count: usize,
    pub urgency: Urgency,
    /// The address of the page that lists them (`sales-orders`).
    pub page: &'static str,
    /// The records, to open one by one (empty: open the page).
    pub records: Vec<WorkRecord>,
}

impl Role {
    /// Does this role get the management exceptions? Administrators,
    /// managers and accountants.
    pub fn sees_exceptions(&self) -> bool {
        matches!(self, Role::Admin | Role::Manager | Role::Accountant)
    }
}

impl Database {
    /// The work list of `user` on `today`: what waits for them, by area,
    /// the most pressing first within an area.
    pub fn my_day(&self, user: &User, today: &str) -> Vec<WorkItem> {
        let seen = self.as_seen_by(user);
        let mut day = Day { d: &seen, user, today, items: Vec::new() };
        day.approvals();
        day.agenda();
        day.my_sales();
        day.my_cases();
        day.own_requests();
        if matches!(user.role, Role::Warehouse | Role::Purchasing) {
            day.low_stock();
            day.late_receipts();
        }
        if user.role == Role::Hr {
            day.certificates();
        }
        day.finish()
    }

    /// The management exceptions `user` may see on `today` (none for roles
    /// without them, see [`Role::sees_exceptions`]).
    pub fn exceptions(&self, user: &User, today: &str) -> Vec<WorkItem> {
        if !user.role.sees_exceptions() {
            return Vec::new();
        }
        let seen = self.as_seen_by(user);
        let mut day = Day { d: &seen, user, today, items: Vec::new() };
        day.credit_limits();
        day.late_orders(false);
        day.contracts_ending();
        day.late_receipts();
        day.low_stock();
        day.over_budget();
        day.certificates();
        day.finance();
        day.finish()
    }

    /// The data as `user` may see it: administrators see all of it.
    fn as_seen_by(&self, user: &User) -> Cow<'_, Database> {
        match user.role {
            Role::Admin => Cow::Borrowed(self),
            _ => Cow::Owned(self.view_of(self.clone(), user)),
        }
    }
}

/// Collects the items of one person and day.
struct Day<'a> {
    d: &'a Database,
    user: &'a User,
    today: &'a str,
    items: Vec<WorkItem>,
}

impl Day<'_> {
    fn finish(mut self) -> Vec<WorkItem> {
        self.items.sort_by_key(|i| (i.area, std::cmp::Reverse(i.urgency)));
        self.items
    }

    /// Add an item, if it has records.
    fn push(&mut self, key: &'static str, area: WorkArea, urgency: Urgency, page: &'static str, label: &str, records: Vec<WorkRecord>) {
        if records.is_empty() {
            return;
        }
        let label = label.to_string();
        self.items.push(WorkItem { key, area, label, count: records.len(), urgency, page, records });
    }

    fn record(&self, kind: EntityKind, id: Id, detail: String) -> WorkRecord {
        WorkRecord { kind, id, title: self.d.title_of(kind, id), detail }
    }

    fn employee(&self, id: Option<Id>) -> String {
        id.map(|e| self.d.title_of(EntityKind::Employee, e)).unwrap_or_default()
    }

    fn customer(&self, id: Option<Id>) -> String {
        id.map(|c| self.d.title_of(EntityKind::Customer, c)).unwrap_or_default()
    }

    /// Is this the user's own employee record?
    fn mine(&self, employee: Option<Id>) -> bool {
        employee.is_some() && employee == self.user.employee_id
    }

    /// Is the user the salesperson: the record's owner, else the customer's?
    fn owned(&self, owner: Option<Id>, customer: Option<Id>) -> bool {
        let owner = owner.or_else(|| customer.and_then(|c| self.d.get::<Customer>(c)).and_then(|c| c.owner_id));
        owner == Some(self.user.id)
    }

    fn sees(&self, kind: EntityKind) -> bool {
        self.d.user_sees(self.user, kind)
    }

    fn money(&self, amount: f64) -> String {
        format!("{} {amount:.2}", self.d.settings.currency)
    }

    /// An amount of a document in its own currency.
    fn doc_money(&self, currency: &str, amount: f64) -> String {
        format!("{} {amount:.2}", self.d.currency_of(currency))
    }

    // ───────────────────────── my day ─────────────────────────

    /// Requests that wait for the user's decision (as on the approvals page).
    fn approvals(&mut self) {
        let (d, user) = (self.d, self.user);
        let area = WorkArea::Approvals;
        let leave: Vec<WorkRecord> = d
            .leave_requests
            .iter()
            .filter(|l| l.status == Approval::Pending && d.may_approve(user, EntityKind::LeaveRequest, l.id))
            .map(|l| WorkRecord {
                kind: EntityKind::LeaveRequest,
                id: l.id,
                title: self.employee(l.employee_id),
                detail: format!("{} – {}, {} days", l.start_date, l.end_date, l.days),
            })
            .collect();
        self.push("approve-leave", area, Urgency::Warning, "approvals", "Time off to approve", leave);
        let expenses: Vec<WorkRecord> = d
            .expense_claims
            .iter()
            .filter(|c| c.status == Approval::Pending && d.may_approve(user, EntityKind::ExpenseClaim, c.id))
            .map(|c| WorkRecord {
                kind: EntityKind::ExpenseClaim,
                id: c.id,
                title: self.employee(c.employee_id),
                detail: format!("{} {}: {}", c.number, self.money(c.amount), c.description),
            })
            .collect();
        self.push("approve-expenses", area, Urgency::Warning, "approvals", "Expense claims to approve", expenses);
        let requests: Vec<WorkRecord> = d
            .requisitions
            .iter()
            .filter(|r| r.status == ReqStatus::Submitted && d.may_approve(user, EntityKind::Requisition, r.id))
            .map(|r| self.record(EntityKind::Requisition, r.id, format!("{}: {}", self.money(totals(&r.lines).2), r.reason)))
            .collect();
        self.push("approve-requests", area, Urgency::Warning, "approvals", "Purchase requests to approve", requests);
        let offers: Vec<WorkRecord> = d
            .offers
            .iter()
            .filter(|o| o.status == OfferStatus::PendingApproval && d.may_approve(user, EntityKind::Offer, o.id))
            .map(|o| {
                let who = o.candidate_id.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default();
                self.record(EntityKind::Offer, o.id, who)
            })
            .collect();
        self.push("approve-offers", area, Urgency::Warning, "approvals", "Job offers to approve", offers);
        let hours: Vec<WorkRecord> = d
            .projects
            .iter()
            .filter_map(|p| {
                let waiting = d.hours_to_approve(user, p.id);
                let total = money::sum(waiting.iter().map(|t| t.hours));
                (!waiting.is_empty()).then(|| self.record(EntityKind::Project, p.id, format!("{total} hours in {} entries", waiting.len())))
            })
            .collect();
        self.push("approve-hours", area, Urgency::Warning, "approvals", "Projects with hours to approve", hours);
    }

    /// The user's activities, project tasks and interviews: overdue and today.
    fn agenda(&mut self) {
        let (d, user, today) = (self.d, self.user, self.today);
        let area = WorkArea::Agenda;
        let open = |a: &&Activity| a.status == ActivityStatus::Open && !a.date.is_empty();
        let late: Vec<WorkRecord> = d
            .activities
            .iter()
            .filter(open)
            .filter(|a| a.owner_id == Some(user.id) && a.date.as_str() < today)
            .map(|a| self.record(EntityKind::Activity, a.id, format!("{} {}", a.date, a.time).trim().to_string()))
            .collect();
        self.push("activities-overdue", area, Urgency::Warning, "activities", "Your overdue activities", late);
        let now: Vec<WorkRecord> = d
            .activities
            .iter()
            .filter(open)
            .filter(|a| (a.owner_id == Some(user.id) || a.attendee_user_ids.contains(&user.id)) && a.date == today)
            .map(|a| self.record(EntityKind::Activity, a.id, a.time.clone()))
            .collect();
        self.push("activities-today", area, Urgency::Info, "activities", "Your activities today", now);
        if self.sees(EntityKind::Task) {
            let tasks = |due: &dyn Fn(&str) -> bool| -> Vec<WorkRecord> {
                d.tasks
                    .iter()
                    .filter(|t| self.mine(t.assignee_id) && t.status != TaskStatus::Done && !t.due_date.is_empty() && due(t.due_date.as_str()))
                    .map(|t| {
                        let project = t.project_id.map(|p| d.title_of(EntityKind::Project, p)).unwrap_or_default();
                        self.record(EntityKind::Task, t.id, format!("{project} · due {}", t.due_date))
                    })
                    .collect()
            };
            let late = tasks(&|due| due < today);
            let now = tasks(&|due| due == today);
            self.push("tasks-overdue", area, Urgency::Warning, "tasks", "Your overdue tasks", late);
            self.push("tasks-today", area, Urgency::Info, "tasks", "Your tasks due today", now);
        }
        if user.employee_id.is_some() {
            let interviews = |when: &dyn Fn(&str) -> bool| -> Vec<WorkRecord> {
                d.interviews
                    .iter()
                    .filter(|i| self.mine(i.interviewer_id) && i.status == InterviewStatus::Scheduled && when(i.date.as_str()))
                    .map(|i| {
                        let who = i.candidate_id.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default();
                        WorkRecord { kind: EntityKind::Interview, id: i.id, title: who, detail: format!("{} {}", i.date, i.time).trim().to_string() }
                    })
                    .collect()
            };
            let now = interviews(&|date| date == today);
            let feedback = interviews(&|date| !date.is_empty() && date < today);
            self.push("interviews-today", area, Urgency::Info, "interviews", "Your interviews today", now);
            self.push("interviews-feedback", area, Urgency::Warning, "interviews", "Interviews waiting for your feedback", feedback);
        }
    }

    /// The user's deals, quotations, orders and customers.
    fn my_sales(&mut self) {
        let (d, user, today) = (self.d, self.user, self.today);
        let area = WorkArea::Sales;
        if self.sees(EntityKind::Opportunity) {
            let planned: HashSet<Id> = d.activities.iter().filter(|a| a.status == ActivityStatus::Open).filter_map(|a| a.opportunity_id).collect();
            let due_today: HashSet<Id> =
                d.activities.iter().filter(|a| a.status == ActivityStatus::Open && a.date == today).filter_map(|a| a.opportunity_id).collect();
            let mine = move || d.opportunities.iter().filter(move |o| o.owner_id == Some(user.id) && !o.stage.is_closed());
            let deal = |o: &Opportunity| self.record(EntityKind::Opportunity, o.id, format!("{} · {}", self.customer(o.customer_id), d.stage_label(o.stage)));
            let idle: Vec<WorkRecord> = mine().filter(|o| !planned.contains(&o.id)).map(deal).collect();
            let now: Vec<WorkRecord> = mine().filter(|o| due_today.contains(&o.id)).map(deal).collect();
            self.push("deals-idle", area, Urgency::Warning, "opportunities", "Your deals without a next activity", idle);
            self.push("deals-today", area, Urgency::Info, "opportunities", "Your deals with an activity today", now);
        }
        if self.sees(EntityKind::SalesOrder) {
            let until = add_days(today, QUOTE_DAYS);
            let quotes: Vec<WorkRecord> = d
                .sales_orders
                .iter()
                .filter(|q| q.status == OrderStatus::Quotation && !q.valid_until.is_empty() && q.valid_until.as_str() >= today && q.valid_until <= until)
                .filter(|q| self.owned(q.owner_id, q.customer_id))
                .map(|q| self.record(EntityKind::SalesOrder, q.id, format!("{} · valid until {}", self.customer(q.customer_id), q.valid_until)))
                .collect();
            self.push("quotes-expiring", area, Urgency::Warning, "sales-orders", "Your quotations running out this week", quotes);
            self.late_orders(true);
        }
        if !crate::auth::hides(self.user.role, EntityKind::Invoice) && self.sees(EntityKind::Customer) {
            let mut overdue: BTreeMap<Id, (usize, f64)> = BTreeMap::new();
            for i in d.invoices.iter().filter(|i| i.open_amount() > 0.0 && !i.due_date.is_empty() && i.due_date.as_str() < today) {
                let Some(c) = i.customer_id.filter(|_| self.owned(i.owner_id, i.customer_id)) else { continue };
                let e = overdue.entry(c).or_insert((0, 0.0));
                e.0 += 1;
                e.1 = round2(e.1 + i.open_company());
            }
            let customers: Vec<WorkRecord> = overdue
                .into_iter()
                .map(|(c, (n, open))| self.record(EntityKind::Customer, c, format!("{n} overdue invoice(s), {} open", self.money(open))))
                .collect();
            self.push("customers-overdue", area, Urgency::Warning, "customers", "Your customers with overdue invoices", customers);
        }
    }

    /// Confirmed orders whose goods should have gone out: the user's own
    /// (`mine`), or all of them.
    fn late_orders(&mut self, mine: bool) {
        let (d, today) = (self.d, self.today);
        if !self.sees(EntityKind::SalesOrder) {
            return;
        }
        let late: Vec<WorkRecord> = d
            .sales_orders
            .iter()
            .filter(|o| o.status == OrderStatus::Confirmed && !o.back_order_closed && !o.delivery_date.is_empty() && o.delivery_date.as_str() < today)
            .filter(|o| !mine || self.owned(o.owner_id, o.customer_id))
            .filter(|o| d.so_progress(o).iter().zip(&o.lines).any(|(p, l)| d.is_stocked(l.product_id) && p.open() > 0.0))
            .map(|o| self.record(EntityKind::SalesOrder, o.id, format!("{} · delivery was due {}", self.customer(o.customer_id), o.delivery_date)))
            .collect();
        match mine {
            true => self.push("my-orders-late", WorkArea::Sales, Urgency::Warning, "sales-orders", "Your orders late for delivery", late),
            false => self.push("orders-late", WorkArea::Sales, Urgency::Warning, "sales-orders", "Sales orders late for delivery", late),
        }
    }

    /// The user's open cases that are due today or overdue.
    fn my_cases(&mut self) {
        let (d, user, today) = (self.d, self.user, self.today);
        if !self.sees(EntityKind::Case) {
            return;
        }
        let cases = |due: &dyn Fn(&str) -> bool| -> Vec<WorkRecord> {
            d.cases
                .iter()
                .filter(|c| c.owner_id == Some(user.id) && c.is_open() && !c.due_date.is_empty() && due(c.due_date.as_str()))
                .map(|c| self.record(EntityKind::Case, c.id, format!("{} · due {}", self.customer(c.customer_id), c.due_date)))
                .collect()
        };
        let late = cases(&|due| due < today);
        let now = cases(&|due| due == today);
        self.push("cases-overdue", WorkArea::Service, Urgency::Critical, "cases", "Your overdue cases", late);
        self.push("cases-today", WorkArea::Service, Urgency::Warning, "cases", "Your cases due today", now);
    }

    /// The user's own time off and expenses waiting or turned down, and
    /// their certificates that run out.
    fn own_requests(&mut self) {
        let (d, today) = (self.d, self.today);
        let area = WorkArea::People;
        if self.sees(EntityKind::LeaveRequest) {
            let ahead = |l: &&LeaveRequest| self.mine(l.employee_id) && (if l.end_date.is_empty() { &l.start_date } else { &l.end_date }).as_str() >= today;
            let leave = |status: Approval| -> Vec<WorkRecord> {
                d.leave_requests
                    .iter()
                    .filter(ahead)
                    .filter(|l| l.status == status)
                    .map(|l| self.record(EntityKind::LeaveRequest, l.id, format!("{} – {}, {} days", l.start_date, l.end_date, l.days)))
                    .collect()
            };
            let waiting = leave(Approval::Pending);
            let rejected = leave(Approval::Rejected);
            self.push("own-leave-pending", area, Urgency::Info, "leave", "Your time off waiting for a decision", waiting);
            self.push("own-leave-rejected", area, Urgency::Warning, "leave", "Your time off that was not approved", rejected);
        }
        if self.sees(EntityKind::ExpenseClaim) {
            let claims: Vec<WorkRecord> = d
                .expense_claims
                .iter()
                .filter(|c| self.mine(c.employee_id) && c.status == Approval::Pending)
                .map(|c| self.record(EntityKind::ExpenseClaim, c.id, format!("{} · {}", self.money(c.amount), c.description)))
                .collect();
            self.push("own-expenses-pending", area, Urgency::Info, "expenses", "Your expense claims waiting for a decision", claims);
        }
        if self.user.employee_id.is_some() {
            let alerts: Vec<CertificateAlert> = self.certificate_alerts().into_iter().filter(|a| self.mine(Some(a.employee_id))).collect();
            let urgency = if alerts.iter().any(|a| a.expired || a.missing) { Urgency::Critical } else { Urgency::Warning };
            let records: Vec<WorkRecord> = alerts.iter().map(|a| self.certificate(a)).collect();
            self.push("own-certificates", area, urgency, "trainings", "Your certificates to renew", records);
        }
    }

    // ───────────────────────── shared with the exceptions ─────────────────────────

    /// Products below their safety stock, and at or below their reorder level.
    fn low_stock(&mut self) {
        let d = self.d;
        if !self.sees(EntityKind::Product) {
            return;
        }
        let on_hand = d.on_hand_all();
        let (mut safety, mut reorder) = (Vec::new(), Vec::new());
        for p in d.products.iter().filter(|p| p.kind != ProductKind::Service) {
            let qty = on_hand.get(&p.id).copied().unwrap_or(0.0);
            if p.safety_stock > 0.0 && qty < p.safety_stock {
                safety.push(self.record(EntityKind::Product, p.id, format!("{qty} {} on hand, safety stock {}", p.unit, p.safety_stock)));
            } else if p.reorder_level > 0.0 && qty <= p.reorder_level {
                reorder.push(self.record(EntityKind::Product, p.id, format!("{qty} {} on hand, reorder at {}", p.unit, p.reorder_level)));
            }
        }
        self.push("below-safety-stock", WorkArea::Warehouse, Urgency::Critical, "stock", "Products below their safety stock", safety);
        self.push("below-reorder-level", WorkArea::Warehouse, Urgency::Warning, "stock", "Products at or below their reorder level", reorder);
    }

    /// Purchase orders whose goods should have arrived.
    fn late_receipts(&mut self) {
        let (d, today) = (self.d, self.today);
        if !self.sees(EntityKind::PurchaseOrder) {
            return;
        }
        let late: Vec<WorkRecord> = d
            .purchase_orders
            .iter()
            .filter(|o| o.status == PoStatus::Ordered && !o.back_order_closed && !o.expected_date.is_empty() && o.expected_date.as_str() < today)
            .map(|o| {
                let vendor = o.vendor_id.map(|v| d.title_of(EntityKind::Vendor, v)).unwrap_or_default();
                self.record(EntityKind::PurchaseOrder, o.id, format!("{vendor} · expected {}", o.expected_date))
            })
            .collect();
        self.push("receipts-late", WorkArea::Purchasing, Urgency::Warning, "purchase-orders", "Purchase orders with late receipts", late);
    }

    /// Certificates that have run out, run out within [`CERTIFICATE_DAYS`]
    /// or are missing, of the people whose private details the user sees.
    fn certificates(&mut self) {
        if !self.user.role.manages_people() || !self.user.role.sees(EntityKind::Training) {
            return;
        }
        let sight = self.d.sight(self.user);
        let alerts: Vec<CertificateAlert> = self.certificate_alerts().into_iter().filter(|a| sight.private(Some(a.employee_id))).collect();
        let urgency = if alerts.iter().any(|a| a.expired || a.missing) { Urgency::Critical } else { Urgency::Warning };
        let records: Vec<WorkRecord> = alerts.iter().map(|a| self.certificate(a)).collect();
        self.push("certificates", WorkArea::People, urgency, "trainings", "Certificates run out or missing", records);
    }

    /// The certificate alerts due within [`CERTIFICATE_DAYS`].
    fn certificate_alerts(&self) -> Vec<CertificateAlert> {
        let until = add_days(self.today, CERTIFICATE_DAYS);
        self.d.certificate_alerts(self.today).into_iter().filter(|a| a.missing || a.expired || a.valid_until <= until).collect()
    }

    fn certificate(&self, a: &CertificateAlert) -> WorkRecord {
        let what = if a.missing {
            format!("{}: missing", a.title)
        } else if a.expired {
            format!("{}: ran out on {}", a.title, a.valid_until)
        } else {
            format!("{}: runs out on {}", a.title, a.valid_until)
        };
        let (kind, id) = match a.training_id {
            Some(t) => (EntityKind::Training, t),
            None => (EntityKind::Employee, a.employee_id),
        };
        WorkRecord { kind, id, title: self.employee(Some(a.employee_id)), detail: what }
    }

    // ───────────────────────── exceptions ─────────────────────────

    /// Customers who owe more than their credit limit.
    fn credit_limits(&mut self) {
        let d = self.d;
        if !self.sees(EntityKind::Customer) || !self.sees(EntityKind::Invoice) {
            return;
        }
        let mut open: HashMap<Id, f64> = HashMap::new();
        for i in d.invoices.iter() {
            if let Some(c) = i.customer_id {
                let e = open.entry(c).or_insert(0.0);
                *e = round2(*e + i.open_company());
            }
        }
        let over: Vec<WorkRecord> = d
            .customers
            .iter()
            .filter_map(|c| {
                let owed = open.get(&c.id).copied().unwrap_or(0.0);
                (c.credit_limit > 0.0 && owed > c.credit_limit)
                    .then(|| self.record(EntityKind::Customer, c.id, format!("owes {}, limit {}", self.money(owed), self.money(c.credit_limit))))
            })
            .collect();
        self.push("credit-limit", WorkArea::Sales, Urgency::Critical, "customers", "Customers above their credit limit", over);
    }

    /// Active contracts that end within [`CONTRACT_DAYS`] and do not renew.
    fn contracts_ending(&mut self) {
        let (d, today) = (self.d, self.today);
        if !self.sees(EntityKind::Contract) {
            return;
        }
        let until = add_days(today, CONTRACT_DAYS);
        let ending: Vec<WorkRecord> = d
            .contracts
            .iter()
            .filter(|c| c.status == ContractStatus::Active && !c.auto_renew && !c.end_date.is_empty() && c.end_date.as_str() >= today && c.end_date <= until)
            .map(|c| self.record(EntityKind::Contract, c.id, format!("{} · ends {}", self.customer(c.customer_id), c.end_date)))
            .collect();
        self.push("contracts-ending", WorkArea::Sales, Urgency::Warning, "contracts", "Contracts ending within 30 days", ending);
    }

    /// Projects whose booked costs and logged hours (at the project's rate)
    /// are above their budget.
    fn over_budget(&mut self) {
        let d = self.d;
        if !self.sees(EntityKind::Project) {
            return;
        }
        let kinds: HashMap<Id, AccountKind> = d.accounts.iter().map(|a| (a.id, a.kind)).collect();
        let mut costs: HashMap<Id, f64> = HashMap::new();
        for je in d.journal_entries.iter().filter(|j| j.counts()) {
            for l in &je.lines {
                if let (Some(p), Some(AccountKind::Expense)) = (l.project_id, l.account_id.and_then(|a| kinds.get(&a))) {
                    let e = costs.entry(p).or_insert(0.0);
                    *e = round2(*e + l.debit - l.credit);
                }
            }
        }
        let mut hours: HashMap<Id, f64> = HashMap::new();
        for t in d.time_entries.iter() {
            if let Some(p) = t.project_id {
                let e = hours.entry(p).or_insert(0.0);
                *e = money::add(*e, t.hours);
            }
        }
        let over: Vec<WorkRecord> = d
            .projects
            .iter()
            .filter(|p| p.budget > 0.0 && p.status != ProjectStatus::Completed)
            .filter_map(|p| {
                let hours = hours.get(&p.id).copied().unwrap_or(0.0);
                let used = round2(costs.get(&p.id).copied().unwrap_or(0.0) + hours * p.hourly_rate);
                (used > p.budget).then(|| self.record(EntityKind::Project, p.id, format!("{} used of {}", self.money(used), self.money(p.budget))))
            })
            .collect();
        self.push("over-budget", WorkArea::Projects, Urgency::Warning, "projects", "Projects over budget", over);
    }

    /// Long overdue invoices, bills due this week, old bank lines, the
    /// payroll after pay day and the VAT return.
    fn finance(&mut self) {
        let (d, user, today) = (self.d, self.user, self.today);
        if !user.role.can(Module::Finance) {
            return;
        }
        if self.sees(EntityKind::Invoice) {
            let since = add_days(today, -OVERDUE_DAYS);
            let overdue: Vec<WorkRecord> = d
                .invoices
                .iter()
                .filter(|i| i.open_amount() > 0.0 && !i.due_date.is_empty() && i.due_date < since)
                .map(|i| self.record(EntityKind::Invoice, i.id, format!("{} · due {} · {} open", self.customer(i.customer_id), i.due_date, self.doc_money(&i.currency, i.open_amount()))))
                .collect();
            self.push("invoices-overdue-60", WorkArea::Finance, Urgency::Critical, "invoices", "Invoices overdue for more than 60 days", overdue);
        }
        if self.sees(EntityKind::Bill) {
            let until = add_days(today, BILL_DAYS);
            let due: Vec<WorkRecord> = d
                .bills
                .iter()
                .filter(|b| b.open_amount() > 0.0 && !b.due_date.is_empty() && b.due_date.as_str() >= today && b.due_date <= until)
                .map(|b| {
                    let vendor = b.vendor_id.map(|v| d.title_of(EntityKind::Vendor, v)).unwrap_or_default();
                    self.record(EntityKind::Bill, b.id, format!("{vendor} · due {} · {}", b.due_date, self.doc_money(&b.currency, b.open_amount())))
                })
                .collect();
            self.push("bills-due", WorkArea::Finance, Urgency::Info, "bills", "Vendor bills due this week", due);
        }
        if self.sees(EntityKind::BankTransaction) {
            let before = add_days(today, -BANK_DAYS);
            let lines: Vec<WorkRecord> = d
                .bank_transactions
                .iter()
                .filter(|b| b.status == BankStatus::Unmatched && !b.date.is_empty() && b.date < before)
                .map(|b| WorkRecord { kind: EntityKind::BankTransaction, id: b.id, title: b.description.clone(), detail: format!("{} · {}", b.date, self.money(b.amount)) })
                .collect();
            self.push("bank-unmatched", WorkArea::Finance, Urgency::Warning, "bank", "Bank lines unmatched for more than 14 days", lines);
        }
        let day_of_month: u32 = today.get(8..10).and_then(|s| s.parse().ok()).unwrap_or(0);
        if user.role.sees(EntityKind::Payslip) && day_of_month >= PAY_DAY {
            if let Some(month) = AccountingPeriod::of_date(today) {
                let paid: HashSet<Id> = d.payslips.iter().filter(|p| AccountingPeriod::parse(&p.period) == Some(month)).filter_map(|p| p.employee_id).collect();
                let unpaid: Vec<WorkRecord> = d
                    .employees
                    .iter()
                    .filter(|e| e.status != EmployeeStatus::Terminated && e.salary > 0.0 && !paid.contains(&e.id))
                    .filter(|e| e.hire_date.is_empty() || e.hire_date.as_str() <= today)
                    .map(|e| self.record(EntityKind::Employee, e.id, e.job_title.clone()))
                    .collect();
                let label = format!("Payroll of {month} not run yet (pay day is the {PAY_DAY}th)");
                self.push("payroll-not-run", WorkArea::Finance, Urgency::Critical, "payroll", &label, unpaid);
            }
        }
        if self.sees(EntityKind::JournalEntry) {
            self.vat_due();
        }
    }

    /// The VAT return of the filing period that ended last, from its end
    /// until it is due (the filing period and days of Finance → Cash
    /// forecast), unless it is marked filed (VAT returns filed up to).
    fn vat_due(&mut self) {
        let (d, today) = (self.d, self.today);
        let Some(now) = AccountingPeriod::of_date(today) else { return };
        let f = &d.settings.finance;
        let months = i64::from(f.cash_forecast.vat_period.months().max(1));
        // Months counted from year 0: the month before this one, and the
        // last month of the period that ended by then.
        let before = i64::from(now.year) * 12 + i64::from(now.month) - 2;
        let end = before - (before % 12 + 1) % months;
        let month = |m: i64| AccountingPeriod { year: m.div_euclid(12) as i32, month: m.rem_euclid(12) as u32 + 1 };
        let (from, to) = (fmt_iso(month(end - months + 1).first_day()), fmt_iso(month(end).last_day()));
        let due = add_days(&to, i64::from(f.cash_forecast.vat_due_days));
        if today > due.as_str() || f.vat_filed_until >= to {
            return;
        }
        let vat = d.vat_return(&from, &to);
        if vat.output_vat == 0.0 && vat.input_vat == 0.0 {
            return;
        }
        let period = if months == 1 { period_of(&to) } else { format!("{from} – {to}") };
        let what = if vat.payable < 0.0 { format!("{} to get back", self.money(-vat.payable)) } else { format!("{} to pay", self.money(vat.payable)) };
        let label = format!("VAT return of {period} due by {due}: {what}");
        self.items.push(WorkItem { key: "vat-due", area: WorkArea::Finance, label, count: 1, urgency: Urgency::Warning, page: "reports", records: Vec::new() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-13";

    fn user(role: Role) -> User {
        User { id: 1, username: "u".into(), role, active: true, ..Default::default() }
    }

    #[test]
    fn exceptions_are_for_management_and_finance() {
        let all = [Role::Employee, Role::Admin, Role::Manager, Role::Accountant, Role::Sales, Role::Purchasing, Role::Warehouse, Role::Hr, Role::Recruiter, Role::Support];
        let with: Vec<Role> = all.into_iter().filter(|r| r.sees_exceptions()).collect();
        assert_eq!(with, vec![Role::Admin, Role::Manager, Role::Accountant]);
        let db = Database::default();
        assert!(db.exceptions(&user(Role::Warehouse), TODAY).is_empty());
        assert!(db.my_day(&user(Role::Admin), TODAY).is_empty() && db.exceptions(&user(Role::Admin), TODAY).is_empty(), "nothing to do in an empty company");
    }

    #[test]
    fn late_receipts_are_listed_for_purchasing_not_for_sales() {
        let mut db = Database::default();
        let late = PurchaseOrder { id: 1, number: "PO-1".into(), status: PoStatus::Ordered, expected_date: "2026-12-01".into(), ..Default::default() };
        let coming = PurchaseOrder { id: 2, number: "PO-2".into(), status: PoStatus::Ordered, expected_date: "2026-12-20".into(), ..Default::default() };
        db.purchase_orders.push(late);
        db.purchase_orders.push(coming);
        let items = db.my_day(&user(Role::Purchasing), TODAY);
        let item = items.iter().find(|i| i.key == "receipts-late").expect("late receipts");
        assert_eq!((item.count, item.records[0].id, item.area), (1, 1, WorkArea::Purchasing));
        assert!(db.my_day(&user(Role::Sales), TODAY).iter().all(|i| i.key != "receipts-late"));
        assert!(db.exceptions(&user(Role::Manager), TODAY).iter().any(|i| i.key == "receipts-late"));
    }

    #[test]
    fn the_most_pressing_comes_first_within_an_area() {
        let mut db = Database::default();
        db.products.push(Product { id: 1, kind: ProductKind::Stockable, reorder_level: 5.0, ..Default::default() });
        db.products.push(Product { id: 2, kind: ProductKind::Stockable, safety_stock: 2.0, ..Default::default() });
        db.products.push(Product { id: 3, kind: ProductKind::Service, reorder_level: 5.0, ..Default::default() });
        let items = db.my_day(&user(Role::Warehouse), TODAY);
        let keys: Vec<&str> = items.iter().map(|i| i.key).collect();
        assert_eq!(keys, vec!["below-safety-stock", "below-reorder-level"]);
        assert_eq!(items[0].urgency, Urgency::Critical);
        assert!(items.iter().all(|i| i.count == 1), "services keep no stock");
    }
}
