//! Password hashing and role based access control.

use std::collections::{HashMap, HashSet};

use argon2::{Algorithm, Argon2, Params, Version};
use sha2::{Digest, Sha256};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{Ctx, Database, Table};
use crate::model::*;
use crate::records::{with_type, Record};
use crate::schema::humanize;
use crate::util::AccountingPeriod;

/// Shortest password people may choose.
const PASSWORD_MIN: usize = 8;

/// How much work (memory in KiB, passes) one check of a password takes.
/// Argon2id needs that memory for every guess, which makes guessing from a
/// stolen backup expensive even on graphics cards.
type Work = (u32, u32);
/// For passwords people choose.
const WORK: Work = (19 * 1024, 2);
/// For the published starting passwords (demo users, the first
/// administrator): there is nothing to protect until they are changed.
const WORK_PUBLISHED: Work = (64, 1);
/// More than this is not a password JERP stored (and would take forever).
const WORK_MOST: Work = (256 * 1024, 20);

/// Argon2id, stored as `argon2id$memory$passes$hash` so the work can be
/// raised later without touching stored passwords.
fn hash_password(password: &str, salt: &str, (memory, passes): Work) -> Result<String, String> {
    let params = Params::new(memory, passes, 1, None).map_err(|e| e.to_string())?;
    let mut hash = [0u8; Params::DEFAULT_OUTPUT_LEN];
    // Hashed first, so that a salt of any length is accepted.
    let salt = Sha256::digest(salt.as_bytes());
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), &salt, &mut hash)
        .map_err(|e| e.to_string())?;
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("argon2id${memory}${passes}${hex}"))
}

fn verify_password(password: &str, salt: &str, stored: &str) -> bool {
    let parts: Vec<&str> = stored.split('$').collect();
    let ["argon2id", memory, passes, _] = parts[..] else { return false };
    let (Ok(memory), Ok(passes)) = (memory.parse(), passes.parse()) else { return false };
    memory <= WORK_MOST.0 && passes <= WORK_MOST.1 && hash_password(password, salt, (memory, passes)).is_ok_and(|h| h == stored)
}

/// The slow half of signing in: `account` (from [`Database::user_by_name`]) if
/// it is active and the password is right. It needs no database, so a server
/// can run it without holding the data. An unknown name takes as long as a
/// wrong password, so the time does not tell which names exist.
pub fn check_password(account: Option<User>, password: &str) -> Option<User> {
    let Some(u) = account.filter(|u| u.active) else {
        let _ = hash_password(password, "nobody", WORK);
        return None;
    };
    verify_password(password, &u.salt, &u.password_hash).then_some(u)
}

impl User {
    /// This account as the user interface may see it.
    pub fn without_secrets(mut self) -> User {
        self.password_hash.clear();
        self.salt.clear();
        self
    }

    /// Identifies this account and its current password. A session remembers
    /// it and ends when it changes: a new password, or a restored backup in
    /// which the same id belongs to someone else.
    pub fn session_key(&self) -> String {
        let digest = Sha256::digest(format!("{}\u{1f}{}\u{1f}{}\u{1f}{}", self.id, self.username, self.salt, self.password_hash));
        digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
    }
}

impl Role {
    /// The roles of staff accounts (all but [`Role::Customer`], which only
    /// inviting a contact to the customer portal gives): the choices of the
    /// users form.
    pub const STAFF: &'static [&'static str] = match Role::ALL.split_last() {
        // The last two: Customer, then Supplier (supplier portal accounts
        // come from inviting a vendor's contact).
        Some((_supplier, rest)) => match rest.split_last() {
            Some((_customer, staff)) => staff,
            None => rest,
        },
        None => Role::ALL,
    };

    /// May this role approve or reject requests of `kind`?
    /// (Leave, expenses and job offers; purchase requests.)
    pub fn can_approve(&self, kind: EntityKind) -> bool {
        use Role as R;
        match kind {
            EntityKind::LeaveRequest | EntityKind::ExpenseClaim | EntityKind::Offer => {
                matches!(self, R::Admin | R::Manager | R::Hr)
            }
            EntityKind::Requisition => matches!(self, R::Admin | R::Manager | R::Purchasing | R::Accountant),
            _ => false,
        }
    }

    /// May this role maintain employee, department and review records?
    pub fn manages_people(&self) -> bool {
        matches!(self, Role::Admin | Role::Manager | Role::Hr)
    }

    /// May this role choose who manages a project?
    pub fn names_project_managers(&self) -> bool {
        matches!(self, Role::Admin | Role::Manager)
    }

    /// Which modules a role may open and change.
    pub fn can(&self, module: Module) -> bool {
        use Module as M;
        match self {
            Role::Admin => true,
            // Not payroll: salaries and bank details stay with HR and finance.
            Role::Manager => !matches!(module, M::Admin | M::Payroll),
            Role::Accountant => matches!(
                module,
                // Projects and HR: to bill projects, and for their own hours,
                // time off and expenses, like every employee.
                M::Dashboard | M::Finance | M::Assets | M::Payroll | M::Sales | M::Purchasing | M::Projects | M::Hr
            ),
            Role::Sales => matches!(module, M::Dashboard | M::Sales | M::Service | M::Inventory | M::Projects),
            Role::Purchasing => matches!(module, M::Dashboard | M::Purchasing | M::Inventory),
            Role::Warehouse => matches!(
                module,
                M::Dashboard | M::Inventory | M::Manufacturing | M::Purchasing
            ),
            Role::Hr => matches!(module, M::Dashboard | M::Hr | M::Payroll | M::Recruiting),
            Role::Recruiter => matches!(module, M::Dashboard | M::Recruiting),
            Role::Employee => matches!(module, M::Dashboard | M::Projects | M::Hr),
            Role::Support => matches!(module, M::Dashboard | M::Service | M::Sales),
            // Customer portal accounts open no module: they see their own
            // documents only, through the portal (see `portal`); supplier
            // portal accounts likewise (see `supplier_portal`).
            Role::Customer | Role::Supplier => false,
        }
    }
}

/// What the first of two approvals answers.
pub(crate) fn first_approval(number: &str) -> String {
    format!("{number}: first approval recorded. A second person has to approve it too")
}

impl Database {
    /// May `user` create a draft invoice from a project's hours? Finance may,
    /// and the project's manager; everybody else on the project only if the
    /// company settings say so. Posting it is always up to finance.
    pub fn may_invoice_project(&self, user: &User, project: Id) -> bool {
        let s = &self.settings;
        user.role.can(Module::Projects)
            && (user.role.can(Module::Finance) || s.employees_can_invoice_projects || (s.project_managers_can_invoice && self.manages_project(user, project)))
    }

    /// Is this record the user's own request, for which somebody else should
    /// decide? Every kind that is approved is listed here.
    fn is_own_request(&self, user: &User, kind: EntityKind, id: Id) -> bool {
        use EntityKind as E;
        let me = |employee: Option<Id>| employee.is_some() && employee == user.employee_id;
        match kind {
            E::LeaveRequest => self.get::<LeaveRequest>(id).is_some_and(|r| me(r.employee_id)),
            E::ExpenseClaim => self.get::<ExpenseClaim>(id).is_some_and(|r| me(r.employee_id)),
            E::TimeEntry => self.get::<TimeEntry>(id).is_some_and(|r| me(r.employee_id)),
            E::Requisition => self.get::<Requisition>(id).is_some_and(|r| r.requested_by == Some(user.id)),
            E::Offer => self.get::<Offer>(id).is_some_and(|r| r.prepared_by == user.username),
            _ => false,
        }
    }

    /// May `user` decide about requests like this one, whoever made it?
    fn decides(&self, user: &User, kind: EntityKind, id: Id) -> bool {
        match kind {
            EntityKind::TimeEntry => self.get::<TimeEntry>(id).and_then(|t| t.project_id).is_some_and(|p| self.leads_project(user, p)),
            // Only the expenses they may see: a manager those of their team.
            EntityKind::ExpenseClaim => user.role.can_approve(kind) && self.get::<ExpenseClaim>(id).is_some_and(|c| self.may_see_expense(user, c)),
            // A manager the time off of their team, unless the company settings
            // let managers decide anyone's.
            EntityKind::LeaveRequest => {
                user.role.can_approve(kind)
                    && (user.role != Role::Manager
                        || self.settings.managers_approve_any_leave
                        || self.get::<LeaveRequest>(id).is_some_and(|l| self.leads_employee(user, l.employee_id)))
            }
            _ => user.role.can_approve(kind),
        }
    }

    /// Is `employee` the user themselves, or someone who reports to them
    /// (directly or through others)?
    fn leads_employee(&self, user: &User, employee: Option<Id>) -> bool {
        let Some(e) = employee else { return false };
        user.employee_id == Some(e) || self.team_of(user.employee_id).contains(&e)
    }

    /// May `user` approve this request? Not their own, unless the company
    /// settings allow it.
    pub fn may_approve(&self, user: &User, kind: EntityKind, id: Id) -> bool {
        self.check_approval(user, kind, id, true).is_ok()
    }

    /// The company's rule for this request, if its amount is above a limit:
    /// of several, the highest.
    fn approval_limit(&self, kind: EntityKind, id: Id) -> Option<&ApprovalLimit> {
        let amount = match kind {
            EntityKind::ExpenseClaim => self.get::<ExpenseClaim>(id)?.amount,
            EntityKind::Requisition => totals(&self.get::<Requisition>(id)?.lines).2,
            _ => return None,
        };
        let applies = |l: &&ApprovalLimit| l.kind == kind && amount > l.above;
        self.settings.approval_limits.iter().filter(applies).max_by(|a, b| a.above.total_cmp(&b.above))
    }

    /// Who gave the first of two approvals (empty: nobody yet).
    fn first_approval_of(&self, kind: EntityKind, id: Id) -> &str {
        match kind {
            EntityKind::ExpenseClaim => self.get::<ExpenseClaim>(id).map_or("", |r| &r.first_approval),
            EntityKind::Requisition => self.get::<Requisition>(id).map_or("", |r| &r.first_approval),
            _ => "",
        }
    }

    /// Does the company's limit for this amount let `user` approve it now?
    fn check_limit(&self, user: &User, kind: EntityKind, id: Id) -> Result<(), String> {
        let Some(limit) = self.approval_limit(kind, id) else { return Ok(()) };
        let named = |role: Role| role == limit.approver || role == Role::Admin;
        let who = humanize(limit.approver.as_str());
        let above = format!("{} {:.2}", self.settings.currency, limit.above);
        let first = self.first_approval_of(kind, id);
        if !limit.two_people {
            return match named(user.role) {
                true => Ok(()),
                false => Err(format!("Above {above}, the role {who} has to approve")),
            };
        }
        if first.is_empty() {
            return Ok(());
        }
        if first == user.username {
            return Err(format!("You have approved this already. Above {above}, a second person has to approve"));
        }
        let first_named = self.user_by_name(first).is_some_and(|u| named(u.role));
        match first_named || named(user.role) {
            true => Ok(()),
            false => Err(format!("Above {above}, one of the two approvals has to come from the role {who}")),
        }
    }

    /// Is an approval given now the first of two?
    pub(crate) fn is_first_approval(&self, kind: EntityKind, id: Id) -> bool {
        self.approval_limit(kind, id).is_some_and(|l| l.two_people) && self.first_approval_of(kind, id).is_empty()
    }

    /// What the company's limits ask for this request, to show next to it.
    pub fn approval_note(&self, kind: EntityKind, id: Id) -> Option<String> {
        let limit = self.approval_limit(kind, id)?;
        let who = humanize(limit.approver.as_str());
        let above = format!("Above {} {:.2}:", self.settings.currency, limit.above);
        let first = self.first_approval_of(kind, id);
        Some(match (limit.two_people, first.is_empty()) {
            (false, _) => format!("{above} the role {who} has to approve."),
            (true, true) => format!("{above} two people have to approve, one of them with the role {who}."),
            (true, false) => format!("{above} two people have to approve, one of them with the role {who}. First approval: {first}."),
        })
    }

    /// May `user` pay the salaries of this month?
    pub(crate) fn check_pays_salaries(&self, user: &User, period: &str) -> Result<(), String> {
        let month = AccountingPeriod::parse(period);
        let ran_it = |p: &Payslip| p.run_by == user.username && AccountingPeriod::parse(&p.period) == month;
        match self.settings.payroll_needs_second_person && month.is_some() && self.payslips.iter().any(ran_it) {
            true => Err("You ran this payroll, so someone else has to pay it. An administrator can change this in Company settings".into()),
            false => Ok(()),
        }
    }

    /// May `user` refund the credit of this return?
    pub fn may_refund(&self, user: &User, id: Id) -> bool {
        let credited_it = || self.get::<ReturnOrder>(id).is_some_and(|r| r.credited_by == user.username);
        matches!(user.role, Role::Admin | Role::Manager) && !(self.settings.refund_needs_second_person && credited_it())
    }

    /// May `user` return or reject this request? Their own too.
    pub fn may_reject(&self, user: &User, kind: EntityKind, id: Id) -> bool {
        self.decides(user, kind, id)
    }

    /// The check of an approval command, and whether it approves the user's
    /// own request (for the audit log).
    pub(crate) fn check_approval(&self, user: &User, kind: EntityKind, id: Id, approve: bool) -> Result<bool, String> {
        if !self.decides(user, kind, id) {
            return Err(match kind {
                EntityKind::TimeEntry => "Only the project's manager, managers and administrators can approve these hours",
                EntityKind::Offer => "Only managers and HR can approve offers",
                EntityKind::Requisition => "Only managers, purchasing and accounting can approve purchase requests",
                EntityKind::ExpenseClaim if user.role == Role::Manager => "Managers approve the expenses of their team only",
                EntityKind::LeaveRequest if user.role == Role::Manager => {
                    "Managers approve the time off of their team only. An administrator can change this in Company settings"
                }
                _ => "Only managers and HR can approve requests",
            }
            .into());
        }
        let own = approve && self.is_own_request(user, kind, id);
        if own && !self.settings.allow_self_approval {
            return Err("This is your own request, so someone else has to approve it. An administrator can allow approving your own requests in Company settings".into());
        }
        if approve {
            self.check_limit(user, kind, id)?;
        }
        Ok(own)
    }

    fn manages_project(&self, user: &User, project: Id) -> bool {
        let manager = self.get::<Project>(project).and_then(|p| p.manager_id);
        manager.is_some() && manager == user.employee_id
    }

    /// Is `user` in charge of the project: its manager, or a manager of the
    /// company?
    pub fn leads_project(&self, user: &User, project: Id) -> bool {
        user.role.can(Module::Projects) && (user.role.names_project_managers() || self.manages_project(user, project))
    }

    /// The hours waiting on a project that `user` may approve.
    pub fn hours_to_approve(&self, user: &User, project: Id) -> Vec<&TimeEntry> {
        if !self.leads_project(user, project) {
            return Vec::new();
        }
        let own = |t: &TimeEntry| t.employee_id.is_some() && t.employee_id == user.employee_id;
        self.time_entries
            .iter()
            .filter(|t| t.project_id == Some(project) && t.status == Approval::Pending && t.invoice_id.is_none())
            .filter(|t| self.settings.allow_self_approval || !own(t))
            .collect()
    }

    /// The fields of a project (`None`: a new one) that `user` cannot change:
    /// who bills what to whom is up to finance and those in charge.
    pub(crate) fn fixed_project_fields(&self, user: &User, project: Option<Id>) -> Vec<&'static str> {
        let finance = user.role.can(Module::Finance);
        let manages = project.is_some_and(|p| self.manages_project(user, p));
        let mut fixed = Vec::new();
        if !finance && !manages {
            fixed.extend(["customer_id", "hourly_rate"]);
        }
        if !finance {
            fixed.push("budget");
        }
        if !user.role.names_project_managers() {
            fixed.push("manager_id");
        }
        fixed
    }
}

impl EntityKind {
    /// The module that owns an entity kind.
    pub fn module(&self) -> Module {
        use EntityKind as E;
        match self {
            E::Customer
            | E::Contact
            | E::Lead
            | E::Opportunity
            | E::Campaign
            | E::SalesOrder
            | E::Contract
            | E::PriceList
            | E::ReturnOrder
            | E::Quota => Module::Sales,
            E::Case | E::Article => Module::Service,
            // Everyone keeps their own calls, meetings and to-dos, may ask to
            // buy something and may comment on what they can see.
            // Documents: who may see them depends on their record (see
            // `files::may_see_attachment`).
            E::Activity | E::Requisition | E::Comment | E::Attachment => Module::Dashboard,
            E::Vendor | E::PurchaseOrder | E::VendorPrice | E::Receipt | E::Rfq | E::VendorQuote => Module::Purchasing,
            E::Product | E::Warehouse | E::StockMove | E::Transfer | E::Delivery | E::StockCount => Module::Inventory,
            E::Bom | E::WorkOrder | E::Inspection | E::Equipment | E::MaintenanceOrder | E::WorkCenter | E::Routing => Module::Manufacturing,
            E::Account
            | E::CostCenter
            | E::JournalEntry
            | E::Invoice
            | E::Bill
            | E::Payment
            | E::BankTransaction
            | E::Budget => Module::Finance,
            E::Asset => Module::Assets,
            E::Department
            | E::Employee
            | E::LeaveRequest
            | E::ExpenseClaim
            | E::Review
            | E::Employment
            | E::Holiday
            | E::Attendance
            | E::Training
            | E::Termination => Module::Hr,
            E::Payslip | E::PayrollRules | E::PayItem => Module::Payroll,
            E::Job | E::Candidate | E::Interview | E::Offer | E::EmailTemplate => Module::Recruiting,
            E::Project | E::Task | E::TimeEntry => Module::Projects,
            E::User => Module::Admin,
        }
    }
}

// ───────────────────────── sign-in and data views ─────────────────────────

impl Database {
    // ───────────────────────── admin ─────────────────────────

    pub fn set_password(&mut self, ctx: &Ctx, user_id: Id, password: &str) -> Result<(), String> {
        if password.chars().count() < PASSWORD_MIN {
            return Err(format!("Passwords need at least {PASSWORD_MIN} characters"));
        }
        // The company's rules (Company settings → Security).
        self.settings.security.check_password(password)?;
        self.store_password(ctx, user_id, password, WORK)
    }

    /// Set a starting password that everybody can look up (demo data, the
    /// first administrator).
    pub(crate) fn set_published_password(&mut self, ctx: &Ctx, user_id: Id, password: &str) -> Result<(), String> {
        self.store_password(ctx, user_id, password, WORK_PUBLISHED)
    }

    /// Does `username` still sign in with a published starting password
    /// (demo users, the first administrator)?
    pub(crate) fn has_published_password(&self, username: &str) -> bool {
        let (memory, passes) = WORK_PUBLISHED;
        let published = format!("argon2id${memory}${passes}$");
        self.user_by_name(username).is_some_and(|u| u.password_hash.starts_with(&published))
    }

    fn store_password(&mut self, ctx: &Ctx, user_id: Id, password: &str, work: Work) -> Result<(), String> {
        let u = self.get_mut::<User>(user_id).ok_or("User not found")?;
        u.salt = format!("{}:{}:{}", u.username, user_id, ctx.now);
        u.password_hash = hash_password(password, &u.salt, work)?;
        u.password_set_on = ctx.today.clone();
        Ok(())
    }

    /// Check credentials; returns the user when valid and active.
    pub fn authenticate(&self, username: &str, password: &str) -> Option<User> {
        check_password(self.user_by_name(username).cloned(), password)
    }

    /// The data `user` may see, and all the backends ever send to the user
    /// interface: everything for administrators; others do not get the
    /// records their role [`hides`], what is private about their colleagues
    /// (see [`Sight`]), salaries and bank details without payroll access, or
    /// the audit log. Nobody gets password hashes. Signed out: what the
    /// careers page shows.
    pub fn view_for(&self, user: Option<&User>) -> Database {
        match user {
            Some(u) => self.view_of(self.clone(), u),
            None => self.careers_view(),
        }
    }

    /// `d` (a copy of this data, or the records of it that changed) as `u`
    /// may see it. Who reports to whom and who interviews whom come from all
    /// of this data, so that a part is filtered like the whole.
    pub(crate) fn view_of(&self, mut d: Database, u: &User) -> Database {
        // Customer portal accounts: only their customer's documents, built
        // from nothing rather than filtered (see `portal`).
        if u.role == Role::Customer {
            return self.portal_view(&d, u);
        }
        // Supplier portal accounts likewise: only their vendor's (see `supplier_portal`).
        if u.role == Role::Supplier {
            return self.supplier_view(&d, u);
        }
        let role = u.role;
        for x in &mut d.users {
            x.password_hash.clear();
            x.salt.clear();
            // Colleagues' preferences are their own business.
            if role != Role::Admin && x.id != u.id {
                x.prefs = Default::default();
            }
        }
        if role != Role::Admin {
            d.audit_log.clear();
        }
        // Interviewers outside recruiting get their own interviews, and the
        // name and job of those candidates.
        let interviewing = hides(role, EntityKind::Interview).then(|| self.interviewer_part(&d, u));
        // The copy shares its lists with `self`: a list that goes is replaced,
        // since clearing or filtering it in place would first copy it whole.
        for kind in HIDEABLE {
            if hides(role, kind) {
                // Self-service: everybody gets their own payslips (only those).
                if kind == EntityKind::Payslip && self.self_service_sees(u, kind) {
                    keep_only(&mut d.payslips, |p| p.employee_id.is_some() && p.employee_id == u.employee_id);
                    continue;
                }
                with_type!(kind, T => *T::coll_mut(&mut d) = Default::default());
            }
        }
        if let Some((interviews, candidates)) = interviewing {
            d.interviews = interviews;
            d.candidates = candidates;
        }
        // Switched-off add-ons: nobody gets their records (see `addons`).
        crate::addons::strip(&mut d, &self.settings);
        // Projects show which invoice billed their time, and no others.
        if !role.can(Module::Finance) && !role.can(Module::Sales) {
            keep_only(&mut d.invoices, |i| i.project_id.is_some());
        }
        let sight = self.sight(u);
        if !sight.pay || !sight.everyone {
            for e in d.employees.iter_mut().filter(|e| !sight.pay || !sight.private(Some(e.id))) {
                if !sight.pay {
                    e.salary = 0.0;
                    e.payroll_rules_id = None;
                    for amount in [&mut e.extra_allowance, &mut e.tax_credit, &mut e.opening_gross, &mut e.opening_taxable, &mut e.opening_tax] {
                        *amount = 0.0;
                    }
                    for private in [&mut e.iban, &mut e.bank_code, &mut e.opening_year] {
                        private.clear();
                    }
                }
                if !sight.private(Some(e.id)) {
                    for private in [&mut e.birth_date, &mut e.address, &mut e.emergency_contact, &mut e.notes] {
                        private.clear();
                    }
                }
            }
        }
        if !sight.everyone {
            let masked = |l: &LeaveRequest| !sight.private(l.employee_id) || (l.kind != LeaveKind::Vacation && !sight.leave_kind(l.employee_id));
            if d.leave_requests.iter().any(masked) {
                for l in d.leave_requests.iter_mut().filter(|l| masked(l)) {
                    if !sight.private(l.employee_id) {
                        l.reason.clear();
                    }
                    // Colleagues see that someone is away, not why.
                    if l.kind != LeaveKind::Vacation && !sight.leave_kind(l.employee_id) {
                        l.kind = LeaveKind::Absent;
                    }
                }
            }
        }
        if !sight.all_expenses {
            keep_only(&mut d.expense_claims, |c| sight.expense(c.employee_id));
        }
        // Employment history, leavers, working time and certificates.
        self.people_view(&mut d, &sight);
        keep_only(&mut d.comments, |c| {
            self.module_on(c.record_kind.module()) && (role.sees(c.record_kind) || self.self_service_record(u, c.record_kind, c.record_id))
        });
        keep_only(&mut d.attachments, |a| self.sees_document(u, &sight, a));
        // Fields of your own that only some roles see.
        self.hide_custom(&mut d, role);
        // Workflow rules and their log: administrators; everybody their own notices.
        crate::workflows::view(&mut d, u);
        d
    }

    /// For an interviewer who does not work in recruiting: the interviews of
    /// `d` they hold, and the name and job of those candidates (of `d`, or
    /// of an interview in `d`).
    fn interviewer_part(&self, d: &Database, u: &User) -> (Table<Interview>, Table<Candidate>) {
        let theirs = |i: &Interview| u.employee_id.is_some() && i.interviewer_id == u.employee_id;
        let interviews: Table<Interview> = d.interviews.iter().filter(|i| theirs(i)).cloned().collect();
        let all_theirs: HashSet<Id> = self.interviews.iter().filter(|i| theirs(i)).filter_map(|i| i.candidate_id).collect();
        let wanted: HashSet<Id> = d
            .candidates
            .iter()
            .map(|c| c.id)
            .chain(interviews.iter().filter_map(|i| i.candidate_id))
            .filter(|id| all_theirs.contains(id))
            .collect();
        let candidates: Table<Candidate> = self
            .candidates
            .iter()
            .filter(|c| wanted.contains(&c.id))
            .map(|c| Candidate {
                id: c.id,
                first_name: c.first_name.clone(),
                last_name: c.last_name.clone(),
                job_id: c.job_id,
                stage: c.stage,
                anonymized: c.anonymized,
                ..Default::default()
            })
            .collect();
        (interviews, candidates)
    }

    /// What `user` may see of their colleagues' private matters.
    pub(crate) fn sight(&self, user: &User) -> Sight {
        let role = user.role;
        Sight {
            pay: role.can(Module::Payroll),
            everyone: matches!(role, Role::Admin | Role::Hr),
            all_expenses: matches!(role, Role::Admin | Role::Hr | Role::Accountant),
            manager: role == Role::Manager,
            me: user.employee_id,
            team: self.team_of(user.employee_id),
        }
    }

    /// The employees who report to `manager`, directly or through others.
    pub fn team_of(&self, manager: Option<Id>) -> HashSet<Id> {
        let mut team = HashSet::new();
        let Some(top) = manager else { return team };
        let mut reports: HashMap<Id, Vec<Id>> = HashMap::new();
        for e in self.employees.iter() {
            if let Some(m) = e.manager_id {
                reports.entry(m).or_default().push(e.id);
            }
        }
        let mut next = vec![top];
        while let Some(m) = next.pop() {
            for r in reports.get(&m).into_iter().flatten() {
                if *r != top && team.insert(*r) {
                    next.push(*r);
                }
            }
        }
        team
    }

    /// May `user` see this expense claim? Their own; HR and finance all of
    /// them; a manager those of their team.
    pub fn may_see_expense(&self, user: &User, claim: &ExpenseClaim) -> bool {
        self.sight(user).expense(claim.employee_id)
    }

    /// Is the type of this time off (sick, unpaid, …) hidden from `user`,
    /// who then sees it as `Absent`?
    pub fn leave_kind_hidden(&self, user: &User, id: Id) -> bool {
        self.get::<LeaveRequest>(id).is_some_and(|l| l.kind != LeaveKind::Vacation && !self.sight(user).leave_kind(l.employee_id))
    }

    /// Fields of a record (`None`: a new one) that `user` does not get: the
    /// forms leave them out, and a save keeps what is stored
    /// ([`keep_hidden`](Self::keep_hidden)).
    pub fn hidden_fields(&self, user: &User, kind: EntityKind, id: Option<Id>) -> Vec<&'static str> {
        let sight = self.sight(user);
        let mut hidden = Vec::new();
        match kind {
            EntityKind::Employee => {
                if !sight.pay {
                    hidden.extend(PAY_FIELDS);
                }
                if id.is_some() && !sight.private(id) {
                    hidden.extend(PRIVATE_FIELDS);
                }
            }
            EntityKind::LeaveRequest => {
                if let Some(l) = id.and_then(|id| self.get::<LeaveRequest>(id)) {
                    if !sight.private(l.employee_id) {
                        hidden.push("reason");
                    }
                }
            }
            _ => {}
        }
        hidden.extend(self.hidden_people_fields(&sight, kind));
        hidden
    }

    /// A record as `user` sends it, with what they do not see as it is
    /// stored: saving a colleague's record never erases their salary, bank
    /// details or private details, nor the type of their time off. In a new
    /// record these fields start empty.
    pub(crate) fn keep_hidden(&self, user: &User, kind: EntityKind, record: &mut Value) {
        let id = record.get("id").and_then(Value::as_u64).filter(|id| *id != 0);
        // Self-service on one's own employee record: only the contact
        // details change, everything else stays as it is stored.
        if kind == EntityKind::Employee && !user.role.manages_people() && self.own_details(user, record) {
            if let Some(mut kept) = id.and_then(|id| self.get_value(kind, id)) {
                for f in crate::hr::OWN_DETAILS {
                    if let Some(v) = record.get(f) {
                        kept[f] = v.clone();
                    }
                }
                *record = kept;
                return;
            }
        }
        let mut hidden = self.hidden_fields(user, kind, id);
        if kind == EntityKind::LeaveRequest && id.is_some_and(|id| self.leave_kind_hidden(user, id)) {
            hidden.push("kind");
        }
        if hidden.is_empty() {
            return;
        }
        let stored = id.and_then(|id| self.get_value(kind, id));
        let Some(fields) = record.as_object_mut() else { return };
        for f in hidden {
            match stored.as_ref().and_then(|s| s.get(f)) {
                Some(v) => {
                    fields.insert(f.to_string(), v.clone());
                }
                None => {
                    fields.remove(f);
                }
            }
        }
    }

    /// What everybody may see: the published jobs, without what is internal
    /// (the knockout answers, the scorecard, who is in charge), and the few
    /// settings the careers and sign-in pages show.
    fn careers_view(&self) -> Database {
        // No date here: the careers page itself leaves out jobs past their closing date.
        let recruiting = self.module_on(Module::Recruiting);
        let jobs = self.jobs.iter().filter(|j| recruiting && j.status == JobStatus::Published).map(Job::public_ad);
        let jobs: Vec<Job> = jobs.collect();
        let named = |d: &&Department| jobs.iter().any(|j| j.department_id == Some(d.id));
        let s = &self.settings;
        Database {
            schema_version: self.schema_version,
            settings: Settings {
                company_name: s.company_name.clone(),
                currency: s.currency.clone(),
                careers_intro: s.careers_intro.clone(),
                candidate_retention_months: s.candidate_retention_months,
                // The look of the careers and sign-in pages: nothing secret.
                branding: s.branding.clone(),
                // Without recruiting there is no careers page.
                addons_off: s.addons_off.clone(),
                ..Default::default()
            },
            departments: self
                .departments
                .iter()
                .filter(named)
                .map(|d| Department { id: d.id, code: d.code.clone(), name: d.name.clone(), ..Default::default() })
                .collect(),
            jobs: jobs.into(),
            ..Default::default()
        }
    }
}

impl Role {
    /// May this role open records of `kind`?
    pub fn sees(&self, kind: EntityKind) -> bool {
        self.can(kind.module()) && !hides(*self, kind)
    }
}

/// Keep the records for which `keep` is true, copying only those (a shared
/// list is not copied whole first, as `Table::retain` would).
fn keep_only<T: Clone>(table: &mut Table<T>, keep: impl Fn(&T) -> bool) {
    if !table.iter().all(&keep) {
        *table = table.iter().filter(|r| keep(r)).cloned().collect();
    }
}

/// An employee's pay and bank details: only payroll (administrators, HR and
/// accountants) gets them.
const PAY_FIELDS: [&str; 10] = [
    "salary",
    "payroll_rules_id",
    "extra_allowance",
    "tax_credit",
    "opening_year",
    "opening_gross",
    "opening_taxable",
    "opening_tax",
    "iban",
    "bank_code",
];

/// What is private about an employee: HR, the employee and their manager
/// get it.
const PRIVATE_FIELDS: [&str; 4] = ["birth_date", "address", "emergency_contact", "notes"];

/// What one user may see of their colleagues' private matters (see
/// [`Database::view_for`]).
pub(crate) struct Sight {
    /// Everybody's pay and bank details: payroll.
    pay: bool,
    /// Everybody's private details and the reasons for time off:
    /// administrators and HR.
    everyone: bool,
    /// Every expense claim: administrators, HR and accountants.
    all_expenses: bool,
    /// The manager role: the private details and expense claims of their team.
    manager: bool,
    /// The user's own employee record.
    me: Option<Id>,
    /// Who reports to the user, directly or through others.
    team: HashSet<Id>,
}

impl Sight {
    /// Everybody's pay: payroll.
    pub(crate) fn sees_pay(&self) -> bool {
        self.pay
    }

    /// Everybody's private matters: administrators and HR.
    pub(crate) fn sees_everyone(&self) -> bool {
        self.everyone
    }

    fn mine(&self, employee: Option<Id>) -> bool {
        employee.is_some() && employee == self.me
    }

    fn in_team(&self, employee: Option<Id>) -> bool {
        employee.is_some_and(|e| self.team.contains(&e))
    }

    /// Birth date, address, emergency contact, notes and reasons for time off.
    pub(crate) fn private(&self, employee: Option<Id>) -> bool {
        self.everyone || self.mine(employee) || (self.manager && self.in_team(employee))
    }

    /// Why someone is away (sick, unpaid, …): payroll and HR, the employee
    /// and whoever they report to. Everybody else sees `Absent`.
    pub(crate) fn leave_kind(&self, employee: Option<Id>) -> bool {
        self.pay || self.everyone || self.mine(employee) || self.in_team(employee)
    }

    /// An expense claim: everybody their own, a manager their team's, HR
    /// and finance all.
    pub(crate) fn expense(&self, employee: Option<Id>) -> bool {
        self.all_expenses || self.mine(employee) || (self.manager && self.in_team(employee))
    }
}

/// Record kinds that only some roles see at all.
const HIDEABLE: [EntityKind; 17] = [
    EntityKind::Payslip,
    EntityKind::PayrollRules,
    EntityKind::PayItem,
    EntityKind::Candidate,
    EntityKind::Interview,
    EntityKind::Offer,
    EntityKind::EmailTemplate,
    EntityKind::JournalEntry,
    EntityKind::BankTransaction,
    EntityKind::Budget,
    EntityKind::Payment,
    EntityKind::Invoice,
    EntityKind::Bill,
    EntityKind::Asset,
    EntityKind::Review,
    EntityKind::Rfq,
    EntityKind::VendorQuote,
];

/// True when `role` must not see any record of `kind` (see
/// [`Database::view_for`]). A kind is sent to every role with a page that
/// shows it: sales pages show the customer's invoices, purchasing pages the
/// vendor's bills, and equipment refers to assets.
pub fn hides(role: Role, kind: EntityKind) -> bool {
    use EntityKind as K;
    let none_of = |modules: &[Module]| !modules.iter().any(|m| role.can(*m));
    match kind {
        K::Payslip | K::PayrollRules | K::PayItem => none_of(&[Module::Payroll]),
        K::Candidate | K::Interview | K::Offer | K::EmailTemplate => none_of(&[Module::Recruiting]),
        K::JournalEntry | K::BankTransaction | K::Budget | K::Payment => none_of(&[Module::Finance]),
        K::Invoice => none_of(&[Module::Finance, Module::Sales, Module::Projects]),
        K::Bill => none_of(&[Module::Finance, Module::Purchasing]),
        // What vendors quote, and what the company pays them.
        K::Rfq | K::VendorQuote => none_of(&[Module::Purchasing]),
        K::Asset => none_of(&[Module::Assets, Module::Manufacturing]),
        K::Review => !role.manages_people(),
        _ => false,
    }
}

/// Reply to a successful sign-in: the user and the data they may see.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginResult {
    pub user: User,
    pub db: Database,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashing_roundtrip() {
        let h = hash_password("secret", "salt", WORK_PUBLISHED).unwrap();
        assert!(h.starts_with("argon2id$64$1$"));
        assert!(verify_password("secret", "salt", &h));
        assert!(!verify_password("nope", "salt", &h));
        assert!(!verify_password("secret", "salt", ""));
        assert!(!verify_password("secret", "salt", &h.replace("$64$", "$4000000000$")), "absurd work is refused, not done");
    }

    #[test]
    fn roles() {
        assert_eq!(Role::STAFF.len() + 2, Role::ALL.len());
        assert!(!Role::STAFF.contains(&Role::Customer.as_str()), "portal accounts come from invitations only");
        assert!(!Role::STAFF.contains(&Role::Supplier.as_str()), "supplier portal accounts too");
        assert!(Role::Admin.can(Module::Admin));
        assert!(!Role::Manager.can(Module::Admin));
        assert!(!Role::Manager.can(Module::Payroll) && Role::Hr.can(Module::Payroll) && Role::Accountant.can(Module::Payroll));
        assert!(Role::Recruiter.can(Module::Recruiting));
        assert!(!Role::Recruiter.can(Module::Finance));
        assert!(Role::Support.can(Module::Service));
        assert!(!Role::Support.can(Module::Finance));
    }
}
