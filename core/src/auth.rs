//! Password hashing and role based access control.

use sha2::{Digest, Sha256};

use serde::{Deserialize, Serialize};

use crate::db::{Ctx, Database};
use crate::model::*;
use crate::records::{with_type, Record};

const ROUNDS: usize = 4096;

/// Salted, iterated SHA-256. Good enough for a local-first app; swap for
/// Argon2 if you put JERP behind a multi-tenant server.
pub fn hash_password(password: &str, salt: &str) -> String {
    let mut digest = Sha256::digest(format!("{salt}::{password}").as_bytes()).to_vec();
    for _ in 0..ROUNDS {
        let mut h = Sha256::new();
        h.update(&digest);
        h.update(salt.as_bytes());
        digest = h.finalize().to_vec();
    }
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn verify_password(password: &str, salt: &str, hash: &str) -> bool {
    !hash.is_empty() && hash_password(password, salt) == hash
}

impl User {
    /// Identifies this account and its current password. A session remembers
    /// it and ends when it changes: a new password, or a restored backup in
    /// which the same id belongs to someone else.
    pub fn session_key(&self) -> String {
        let digest = Sha256::digest(format!("{}\u{1f}{}\u{1f}{}\u{1f}{}", self.id, self.username, self.salt, self.password_hash));
        digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
    }
}

impl Role {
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

    /// Which modules a role may open and change.
    pub fn can(&self, module: Module) -> bool {
        use Module as M;
        match self {
            Role::Admin => true,
            Role::Manager => module != M::Admin,
            Role::Accountant => matches!(
                module,
                M::Dashboard | M::Finance | M::Assets | M::Payroll | M::Sales | M::Purchasing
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
        }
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
            E::Activity | E::Requisition | E::Comment => Module::Dashboard,
            E::Vendor | E::PurchaseOrder => Module::Purchasing,
            E::Product | E::Warehouse | E::StockMove => Module::Inventory,
            E::Bom | E::WorkOrder | E::Inspection | E::Equipment | E::MaintenanceOrder => Module::Manufacturing,
            E::Account
            | E::CostCenter
            | E::JournalEntry
            | E::Invoice
            | E::Bill
            | E::Payment
            | E::BankTransaction
            | E::Budget => Module::Finance,
            E::Asset => Module::Assets,
            E::Department | E::Employee | E::LeaveRequest | E::ExpenseClaim | E::Review => Module::Hr,
            E::Payslip => Module::Payroll,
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
        if password.chars().count() < 4 {
            return Err("Passwords need at least 4 characters".into());
        }
        let u = self.get_mut::<User>(user_id).ok_or("User not found")?;
        u.salt = format!("{}:{}:{}", u.username, user_id, ctx.now);
        u.password_hash = hash_password(password, &u.salt);
        Ok(())
    }

    /// Check credentials; returns the user when valid and active.
    pub fn authenticate(&self, username: &str, password: &str) -> Option<User> {
        self.user_by_name(username)
            .filter(|u| u.active && crate::auth::verify_password(password, &u.salt, &u.password_hash))
            .cloned()
    }

    /// The data a signed-in user may receive (`None`: the public careers page).
    ///
    /// The desktop backend sends only this to the user interface. Password
    /// hashes never leave the backend, and areas the role has no access to
    /// (payroll, recruiting, accounting, the audit log) are left out.
    /// The data `user` may see: everything for administrators; others do
    /// not get the record kinds their role [`hides`], salaries and bank
    /// details without payroll access, or the audit log. Nobody gets password
    /// hashes. Signed out: published jobs only (careers page).
    pub fn view_for(&self, user: Option<&User>) -> Database {
        let Some(u) = user else {
            let mut jobs: Vec<Job> = self.jobs.iter().filter(|j| j.status == JobStatus::Published).cloned().collect();
            for j in &mut jobs {
                // Applicants must not see the knockout answers or the scorecard.
                j.scorecard.clear();
                for q in &mut j.questions {
                    q.must_be.clear();
                }
            }
            return Database {
                schema_version: self.schema_version,
                settings: self.settings.clone(),
                departments: self.departments.clone(),
                jobs,
                ..Default::default()
            };
        };
        let role = u.role;
        let mut d = self.clone();
        for x in &mut d.users {
            x.password_hash.clear();
            x.salt.clear();
        }
        if role != Role::Admin {
            d.audit_log.clear();
        }
        for kind in HIDEABLE {
            if hides(role, kind) {
                with_type!(kind, T => T::coll_mut(&mut d).clear());
            }
        }
        if !role.can(Module::Payroll) {
            for e in &mut d.employees {
                e.salary = 0.0;
                e.iban.clear();
            }
        }
        d.comments.retain(|c| role.can(c.record_kind.module()));
        d
    }
}

/// Record kinds that only some roles see at all.
const HIDEABLE: [EntityKind; 8] = [
    EntityKind::Payslip,
    EntityKind::Candidate,
    EntityKind::Interview,
    EntityKind::Offer,
    EntityKind::EmailTemplate,
    EntityKind::JournalEntry,
    EntityKind::BankTransaction,
    EntityKind::Budget,
];

/// True when `role` must not see any record of `kind` (see [`Database::view_for`]).
pub fn hides(role: Role, kind: EntityKind) -> bool {
    use EntityKind as K;
    match kind {
        K::Payslip => !role.can(Module::Payroll),
        K::Candidate | K::Interview | K::Offer | K::EmailTemplate => !role.can(Module::Recruiting),
        K::JournalEntry | K::BankTransaction | K::Budget => !role.can(Module::Finance),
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
        let h = hash_password("secret", "salt");
        assert!(verify_password("secret", "salt", &h));
        assert!(!verify_password("nope", "salt", &h));
    }

    #[test]
    fn roles() {
        assert!(Role::Admin.can(Module::Admin));
        assert!(!Role::Manager.can(Module::Admin));
        assert!(Role::Recruiter.can(Module::Recruiting));
        assert!(!Role::Recruiter.can(Module::Finance));
        assert!(Role::Support.can(Module::Service));
        assert!(!Role::Support.can(Module::Finance));
    }
}
