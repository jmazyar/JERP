//! The customer portal: contacts of a customer sign in on the company server
//! and see that customer's documents, and nothing else.
//!
//! * **Accounts.** A portal account is a [`User`] with the role
//!   [`Role::Customer`], linked to exactly one customer (and the contact it
//!   belongs to). Sales staff invite a contact ([`PortalAction::Invite`]):
//!   the account has no password until the contact chooses one with the link
//!   the company server sends. Staff switch accounts off and on again
//!   ([`PortalAction::SetAccess`]); a customer has at most [`MAX_ACCOUNTS`]
//!   accounts. The role opens no module, so every check
//!   of the staff side refuses it; on top of that, [`Database::authorize_portal`]
//!   lets a portal account run nothing but the portal's own commands, a
//!   change of its own password and of its own theme and date format.
//! * **What it sees.** [`Database::view_for`] builds the portal's data from
//!   nothing instead of filtering the company's: the customer itself (without
//!   credit limit, notes or bank mandate), its contacts, the quotations shown
//!   to it and its orders, deliveries, posted invoices and credit notes, the
//!   payments on them, its returns and service requests, the products named on
//!   them (name and number only) and the salespeople (name and e-mail). Of the
//!   settings only what its printed documents show. No attachments: documents
//!   attached to records are internal; the portal prints the documents
//!   themselves. Changes since a revision come whole (see `sync`), so no list
//!   of what changed names other customers' records.
//! * **What it does.** Accept a quotation (typed full name as the signature,
//!   optionally their order number) or decline it with a reason, open a
//!   service request, ask to return goods of an invoice line (a draft return
//!   for staff), and ask for a change of their contact details (a request
//!   staff carry out: nothing of the customer record changes by itself).
//!   Accepting does not confirm the order: the salesperson confirms it, with
//!   the company's credit and stock checks. Every action is in the audit log
//!   and gives the salesperson a to-do (or, for requests, a case they own),
//!   which their notifications show.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::db::{Command, Ctx, Database, Outcome};
use crate::model::*;
use crate::records::Hooks;
use crate::util::is_email;

/// Longest name, subject or reference typed in the portal.
const SHORT: usize = 200;
/// Longest description or reason.
const LONG: usize = 5000;

const REFUSED: &str = "This is not available in the customer portal";
const NOT_LINKED: &str = "This portal account is not linked to a customer any more. Ask your contact at the company";
const QUOTE_NOT_FOUND: &str = "Quotation not found";

/// The commands of the customer portal (inside [`Command::Portal`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum PortalAction {
    // ── staff (sales) ──
    /// Make a portal account for a person at a customer. It signs in with
    /// its e-mail address once the person chose a password (the company
    /// server sends the link).
    Invite {
        customer_id: Id,
        #[serde(default)]
        contact_id: Option<Id>,
        #[serde(default)]
        name: String,
        email: String,
    },
    /// Switch a portal account off (it can no longer sign in) or on again.
    SetAccess { user_id: Id, active: bool },
    /// Show a quotation to the customer in the portal, or no longer.
    ShowQuote { id: Id, shown: bool },
    // ── the customer's own ──
    /// Accept a quotation: `signed_name` is the full name typed as the
    /// signature, `po_reference` the customer's order number (optional).
    AcceptQuote {
        id: Id,
        signed_name: String,
        #[serde(default)]
        po_reference: String,
    },
    DeclineQuote {
        id: Id,
        #[serde(default)]
        reason: String,
    },
    /// A service request (a case).
    OpenCase {
        subject: String,
        #[serde(default)]
        description: String,
    },
    /// Send back goods of a line of an invoice (by its position, from 0): a
    /// draft return for staff to receive and credit.
    RequestReturn {
        invoice_id: Id,
        line: u32,
        quantity: f64,
        #[serde(default)]
        reason: String,
    },
    /// New contact details or delivery address: a request staff carry out.
    ChangeDetails {
        #[serde(default)]
        phone: String,
        #[serde(default)]
        email: String,
        #[serde(default)]
        address: String,
        #[serde(default)]
        note: String,
    },
}

impl PortalAction {
    /// Done by the customer's portal account (else by sales staff).
    pub fn by_customer(&self) -> bool {
        use PortalAction as P;
        matches!(self, P::AcceptQuote { .. } | P::DeclineQuote { .. } | P::OpenCase { .. } | P::RequestReturn { .. } | P::ChangeDetails { .. })
    }

    pub fn label(&self) -> String {
        use PortalAction as P;
        let label = match self {
            P::Invite { .. } => "Invite to the customer portal",
            P::SetAccess { active: true, .. } => "Switch on portal access",
            P::SetAccess { .. } => "Switch off portal access",
            P::ShowQuote { shown: true, .. } => "Show quotation in the customer portal",
            P::ShowQuote { .. } => "Hide quotation from the customer portal",
            P::AcceptQuote { .. } => "Quotation accepted in the customer portal",
            P::DeclineQuote { .. } => "Quotation declined in the customer portal",
            P::OpenCase { .. } => "Service request from the customer portal",
            P::RequestReturn { .. } => "Return requested in the customer portal",
            P::ChangeDetails { .. } => "Change of details requested in the customer portal",
        };
        label.into()
    }

    /// The existing record it works on (see [`Command::target`]).
    pub fn target(&self) -> Option<(EntityKind, Id)> {
        use PortalAction as P;
        match self {
            P::ShowQuote { id, .. } | P::AcceptQuote { id, .. } | P::DeclineQuote { id, .. } => Some((EntityKind::SalesOrder, *id)),
            P::SetAccess { user_id, .. } => Some((EntityKind::User, *user_id)),
            P::Invite { .. } | P::OpenCase { .. } | P::RequestReturn { .. } | P::ChangeDetails { .. } => None,
        }
    }

    /// The module staff need (`None`: the customer's own, see
    /// [`Database::authorize_portal`]).
    pub fn module(&self) -> Option<Module> {
        (!self.by_customer()).then_some(Module::Sales)
    }
}

/// What the overview of the portal shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PortalSummary {
    /// The customer's currency, which the amounts are in.
    pub currency: String,
    /// Open amount of the posted invoices.
    pub balance: f64,
    /// Of it, past the due date.
    pub overdue: f64,
    pub overdue_invoices: usize,
    /// Quotations waiting for an answer.
    pub open_quotes: usize,
    /// Orders confirmed and not delivered and invoiced yet.
    pub orders_in_progress: usize,
    /// Service requests not resolved, and returns not credited.
    pub open_requests: usize,
}

/// Is this quotation or order shown in the portal? Orders always; a
/// quotation once staff showed it there (and stays, answered or not).
pub fn shows_order(o: &SalesOrder) -> bool {
    match o.status {
        OrderStatus::Confirmed | OrderStatus::Delivered | OrderStatus::Invoiced => true,
        OrderStatus::Quotation | OrderStatus::Expired | OrderStatus::Superseded | OrderStatus::Cancelled => !o.portal_shared_on.is_empty(),
    }
}

/// Is this invoice shown in the portal? Posted ones (paid or not) and the
/// credit notes that cancelled one; never drafts.
pub fn shows_invoice(i: &Invoice) -> bool {
    match i.status {
        InvoiceStatus::Posted | InvoiceStatus::Partial | InvoiceStatus::Paid => true,
        InvoiceStatus::Cancelled => !i.credit_note.is_empty(),
        InvoiceStatus::Draft => false,
    }
}

/// Is this quotation waiting for the customer's answer?
pub fn awaits_answer(o: &SalesOrder) -> bool {
    o.status == OrderStatus::Quotation && o.accepted_at.is_empty() && !o.portal_shared_on.is_empty()
}

/// A sales order saved by staff keeps the portal's fields as they are
/// stored (`old`; a new one starts without): only the portal's commands
/// set them. Another customer does not see it as shown to the first.
pub(crate) fn keep_answer(o: &mut SalesOrder, old: &SalesOrder) {
    o.portal_shared_on = if o.customer_id == old.customer_id { old.portal_shared_on.clone() } else { String::new() };
    o.answered_by = old.answered_by.clone();
    o.accepted_at = old.accepted_at.clone();
    o.signed_name = old.signed_name.clone();
    o.declined_at = old.declined_at.clone();
    o.decline_reason = old.decline_reason.clone();
}

/// A user saved with the users form: a portal account stays one, of the
/// same customer, and no new account becomes one (that is what inviting is
/// for).
pub(crate) fn guard_account(u: &mut User, old: Option<&User>) {
    match old {
        Some(o) => {
            u.customer_id = o.customer_id;
            u.contact_id = o.contact_id;
            // Only the portals' own commands count what an account sent.
            u.portal_day = o.portal_day.clone();
            if o.role == Role::Customer {
                u.role = Role::Customer;
            }
        }
        None => {
            u.customer_id = None;
            u.contact_id = None;
            u.portal_day = PortalDay::default();
        }
    }
}

/// Most portal accounts one customer (or one vendor, in the supplier
/// portal) has: invitations by the hundred would only fill the users list.
pub const MAX_ACCOUNTS: usize = 50;

/// What a portal account sent on one day: the count behind the portals'
/// daily limits. Kept on the account ([`User::portal_day`]) and changed only
/// by the portal command that is counted, so edits of staff (a case's
/// origin, a note on a return, a deleted comment) do not change it, and
/// taking a command back takes its count back with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortalDay {
    /// The day (`YYYY-MM-DD`).
    pub date: String,
    /// Requests and answers sent on it.
    pub sent: u32,
}

impl PortalDay {
    pub fn is_empty(&self) -> bool {
        self.date.is_empty() && self.sent == 0
    }

    /// Sent on `today` (another day counts nothing).
    pub fn on(&self, today: &str) -> u32 {
        if self.date == today {
            self.sent
        } else {
            0
        }
    }
}

/// A portal account has the role Customer and its customer; nobody else has
/// either, and it is no employee.
pub(crate) fn check_account(u: &User) -> Result<(), String> {
    let portal = u.role == Role::Customer;
    if portal && u.customer_id.is_none() {
        return Err("The role Customer is for customer portal accounts: invite a contact from the customer's record instead".into());
    }
    if !portal && (u.customer_id.is_some() || u.contact_id.is_some()) {
        return Err("A customer portal account keeps the role Customer".into());
    }
    if portal && u.employee_id.is_some() {
        return Err("A customer portal account cannot be linked to an employee".into());
    }
    Ok(())
}

/// The note on a return a portal account asked for.
fn return_note(username: &str) -> String {
    format!("Requested in the customer portal by {username}")
}

/// A text typed in the portal, trimmed, at most `max` characters.
fn typed(text: &str, max: usize, what: &str) -> Result<String, String> {
    let t = text.trim();
    if t.chars().count() > max {
        return Err(format!("The {what} is too long (at most {max} characters)"));
    }
    Ok(t.to_string())
}

// ───────────────────────── what a portal account sees ─────────────────────────

/// Of the company settings, what the customer's printed documents show.
fn portal_settings(s: &Settings) -> Settings {
    Settings {
        company_name: s.company_name.clone(),
        address: s.address.clone(),
        city: s.city.clone(),
        country: s.country.clone(),
        email: s.email.clone(),
        phone: s.phone.clone(),
        website: s.website.clone(),
        tax_id: s.tax_id.clone(),
        currency: s.currency.clone(),
        bank_iban: s.bank_iban.clone(),
        bank_bic: s.bank_bic.clone(),
        payment_terms_days: s.payment_terms_days,
        invoice_footer: s.invoice_footer.clone(),
        // The password rules, for choosing a new password.
        security: s.security.clone(),
        // Tax codes print their legal notes (reverse charge …).
        tax: s.tax.clone(),
        legal: s.legal.clone(),
        branding: s.branding.clone(),
        sales: crate::customers::SalesSettings {
            default_language: s.sales.default_language.clone(),
            // The portal tells how many requests a day it takes.
            portal_requests_per_day: s.sales.portal_requests_per_day,
            ..Default::default()
        },
        finance: crate::accounting::FinanceSettings {
            payment_terms: s.finance.payment_terms.clone(),
            default_payment_term: s.finance.default_payment_term.clone(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Lines without the company's accounts, cost centers and projects.
fn portal_lines(lines: &[DocLine]) -> Vec<DocLine> {
    lines.iter().map(|l| DocLine { account_id: None, cost_center_id: None, project_id: None, ..l.clone() }).collect()
}

fn portal_customer_record(c: &Customer) -> Customer {
    Customer {
        id: c.id,
        name: c.name.clone(),
        number: c.number.clone(),
        contact_person: c.contact_person.clone(),
        email: c.email.clone(),
        phone: c.phone.clone(),
        address: c.address.clone(),
        city: c.city.clone(),
        country: c.country.clone(),
        tax_id: c.tax_id.clone(),
        website: c.website.clone(),
        payment_terms_days: c.payment_terms_days,
        payment_term: c.payment_term.clone(),
        addresses: c.addresses.clone(),
        language: c.language.clone(),
        buyer_reference: c.buyer_reference.clone(),
        owner_id: c.owner_id,
        currency: c.currency.clone(),
        ..Default::default()
    }
}

fn portal_contact(c: &Contact) -> Contact {
    Contact {
        id: c.id,
        first_name: c.first_name.clone(),
        last_name: c.last_name.clone(),
        job_title: c.job_title.clone(),
        customer_id: c.customer_id,
        email: c.email.clone(),
        phone: c.phone.clone(),
        mobile: c.mobile.clone(),
        department: c.department.clone(),
        primary: c.primary,
        ..Default::default()
    }
}

fn portal_order(o: &SalesOrder) -> SalesOrder {
    SalesOrder { custom: Default::default(), opportunity_id: None, warehouse_id: None, lines: portal_lines(&o.lines), ..o.clone() }
}

fn portal_invoice(i: &Invoice) -> Invoice {
    Invoice {
        custom: Default::default(),
        journal_id: None,
        contract_id: None,
        project_id: None,
        deferrals: Vec::new(),
        deferral_journal_id: None,
        lines: portal_lines(&i.lines),
        // What it is worth in the company's books is the company's business.
        company_total: 0.0,
        paid_company: 0.0,
        ..i.clone()
    }
}

fn portal_return(r: &ReturnOrder) -> ReturnOrder {
    ReturnOrder { custom: Default::default(), journal_id: None, warehouse_id: None, credited_by: String::new(), lines: portal_lines(&r.lines), ..r.clone() }
}

fn portal_delivery(x: &Delivery) -> Delivery {
    let lines = x.lines.iter().map(|l| ShipLine { bin: String::new(), unit_cost: 0.0, ..l.clone() }).collect();
    Delivery { warehouse_id: None, lines, ..x.clone() }
}

fn portal_payment(p: &Payment) -> Payment {
    Payment { journal_id: None, bank_account: String::new(), amount_company: 0.0, settled_company: 0.0, ..p.clone() }
}

impl Database {
    /// The customer of a portal account (none: not one, or its customer is gone).
    pub fn portal_customer(&self, user: &User) -> Option<Id> {
        user.customer_id.filter(|c| user.role == Role::Customer && self.get::<Customer>(*c).is_some())
    }

    /// The portal accounts of a customer.
    pub fn portal_accounts(&self, customer: Id) -> Vec<&User> {
        self.users.iter().filter(|u| u.role == Role::Customer && u.customer_id == Some(customer)).collect()
    }

    /// What portal account `u` gets of `d` (all of this data, or a part of
    /// it): built from nothing, with only what the customer may see. Which
    /// records belong to the customer is decided on all of this data.
    pub(crate) fn portal_view(&self, d: &Database, u: &User) -> Database {
        let mut v = Database { schema_version: d.schema_version, settings: portal_settings(&self.settings), ..Default::default() };
        let me = self.get::<User>(u.id).cloned().unwrap_or_else(|| u.clone()).without_secrets();
        let Some(c) = self.portal_customer(u) else {
            v.users = vec![me].into();
            return v;
        };
        let mine = Some(c);
        v.customers = d.customers.iter().filter(|x| x.id == c).map(portal_customer_record).collect();
        v.contacts = d.contacts.iter().filter(|x| x.customer_id == mine).map(portal_contact).collect();
        v.sales_orders = d.sales_orders.iter().filter(|o| o.customer_id == mine && shows_order(o)).map(portal_order).collect();
        v.invoices = d.invoices.iter().filter(|i| i.customer_id == mine && shows_invoice(i)).map(portal_invoice).collect();
        let invoices: HashSet<Id> = self.invoices.iter().filter(|i| i.customer_id == mine && shows_invoice(i)).map(|i| i.id).collect();
        // Payments on its invoices, and its payments not set against one.
        let paid = |p: &&Payment| {
            p.direction == PaymentDirection::Incoming
                && match p.invoice_id {
                    Some(i) => invoices.contains(&i),
                    None => p.customer_id == mine,
                }
        };
        v.payments = d.payments.iter().filter(paid).map(portal_payment).collect();
        // A delivery belongs to the customer of its order.
        let delivered_to = |x: &Delivery| x.sales_order_id.and_then(|o| self.get::<SalesOrder>(o)).map_or(x.customer_id, |o| o.customer_id);
        v.deliveries = d.deliveries.iter().filter(|x| x.status != ShipStatus::Cancelled && delivered_to(x) == mine).map(portal_delivery).collect();
        v.return_orders = d.return_orders.iter().filter(|r| r.customer_id == mine).map(portal_return).collect();
        v.cases = d.cases.iter().filter(|x| x.customer_id == mine).map(|x| Case { custom: Default::default(), ..x.clone() }).collect();
        // The products named on them: their number, name and unit only.
        let mut named: HashSet<Id> = HashSet::new();
        for lines in v.sales_orders.iter().map(|o| &o.lines).chain(v.invoices.iter().map(|i| &i.lines)).chain(v.return_orders.iter().map(|r| &r.lines)) {
            named.extend(lines.iter().filter_map(|l| l.product_id));
        }
        named.extend(v.deliveries.iter().flat_map(|x| x.lines.iter().filter_map(|l| l.product_id)));
        named.extend(v.cases.iter().filter_map(|x| x.product_id));
        v.products = self
            .products
            .iter()
            .filter(|p| named.contains(&p.id))
            .map(|p| Product { id: p.id, sku: p.sku.clone(), name: p.name.clone(), unit: p.unit.clone(), kind: p.kind, active: p.active, ..Default::default() })
            .collect();
        // Their salespeople and case owners: name and e-mail.
        let mut people: HashSet<Id> = HashSet::new();
        people.extend(v.customers.iter().filter_map(|x| x.owner_id));
        people.extend(v.sales_orders.iter().filter_map(|o| o.owner_id));
        people.extend(v.invoices.iter().filter_map(|i| i.owner_id));
        people.extend(v.cases.iter().filter_map(|x| x.owner_id));
        let my_id = me.id;
        let staff = self
            .users
            .iter()
            .filter(|x| x.id != my_id && x.role != Role::Customer && people.contains(&x.id))
            .map(|x| User { id: x.id, full_name: x.full_name.clone(), email: x.email.clone(), active: x.active, ..Default::default() });
        let mut users: Vec<User> = std::iter::once(me).chain(staff).collect();
        users.sort_by_key(|x| x.id);
        v.users = users.into();
        v
    }

    /// The overview of a customer's portal, on the data its account sees.
    pub fn portal_summary(&self, customer: Id, today: &str) -> PortalSummary {
        let mine = Some(customer);
        let currency = self.currency_of(&self.customer_currency(mine)).to_string();
        let mut s = PortalSummary { currency: currency.clone(), ..Default::default() };
        for i in self.invoices.iter().filter(|i| i.customer_id == mine) {
            // An invoice in another currency than the customer's: at the rate of today.
            let open = if self.currency_of(&i.currency).eq_ignore_ascii_case(&currency) {
                i.open_amount()
            } else {
                self.from_company(&currency, i.open_company(), today)
            };
            s.balance += open;
            if open > 0.0 && !i.due_date.is_empty() && i.due_date.as_str() < today {
                s.overdue += open;
                s.overdue_invoices += 1;
            }
        }
        s.balance = crate::util::round2(s.balance);
        s.overdue = crate::util::round2(s.overdue);
        let orders = self.sales_orders.iter().filter(|o| o.customer_id == mine);
        for o in orders {
            if awaits_answer(o) {
                s.open_quotes += 1;
            }
            if matches!(o.status, OrderStatus::Confirmed | OrderStatus::Delivered) {
                s.orders_in_progress += 1;
            }
        }
        s.open_requests = self.cases.iter().filter(|x| x.customer_id == mine && x.is_open()).count()
            + self.return_orders.iter().filter(|r| r.customer_id == mine && matches!(r.status, ReturnStatus::Draft | ReturnStatus::Received)).count();
        s
    }

    // ───────────────────────── who may do what ─────────────────────────

    /// The rule for portal accounts, and for the portal's commands (`None`:
    /// neither: the usual rules apply).
    pub(crate) fn authorize_portal(&self, user: &User, cmd: &Command) -> Option<Result<(), String>> {
        let action = match cmd {
            Command::Portal { action } => Some(action),
            _ => None,
        };
        if user.role != Role::Customer {
            return action.map(|a| self.check_staff_action(user, a));
        }
        // A portal account: what the portal offers, for its own customer.
        let Some(customer) = self.portal_customer(user) else {
            return Some(Err(NOT_LINKED.into()));
        };
        Some(match (cmd, action) {
            (Command::SetPassword { user_id, .. }, _) if *user_id == user.id => Ok(()),
            // Their own theme and date format (see `prefs`).
            (Command::SetPrefs { .. }, _) => Ok(()),
            (_, Some(a)) if a.by_customer() => self.check_customer_action(customer, a),
            _ => Err(REFUSED.into()),
        })
    }

    fn check_staff_action(&self, user: &User, a: &PortalAction) -> Result<(), String> {
        if a.by_customer() {
            return Err("Only the customer's own portal accounts answer in the customer portal".into());
        }
        if !user.role.can(Module::Sales) {
            return Err(format!("Your role ({}) has no access to {}", user.role, crate::schema::module_label(Module::Sales)));
        }
        match a {
            // Never a colleague's account.
            PortalAction::SetAccess { user_id, .. } if self.get::<User>(*user_id).is_none_or(|u| u.role != Role::Customer) => {
                Err("Only customer portal accounts are switched on and off here".into())
            }
            _ => Ok(()),
        }
    }

    /// The record a customer's action is about must be theirs, and shown to
    /// them (else it is "not found": nothing tells it exists).
    fn check_customer_action(&self, customer: Id, a: &PortalAction) -> Result<(), String> {
        let mine = Some(customer);
        match a {
            PortalAction::AcceptQuote { id, .. } | PortalAction::DeclineQuote { id, .. } => match self.get::<SalesOrder>(*id) {
                Some(q) if q.customer_id == mine && shows_order(q) => Ok(()),
                _ => Err(QUOTE_NOT_FOUND.into()),
            },
            PortalAction::RequestReturn { invoice_id, .. } => match self.get::<Invoice>(*invoice_id) {
                Some(i) if i.customer_id == mine && shows_invoice(i) => Ok(()),
                _ => Err("Invoice not found".into()),
            },
            _ => Ok(()),
        }
    }

    // ───────────────────────── the commands ─────────────────────────

    pub(crate) fn apply_portal(&mut self, ctx: &Ctx, action: PortalAction) -> Result<Outcome, String> {
        use PortalAction as P;
        match action {
            P::Invite { customer_id, contact_id, name, email } => self.invite_to_portal(customer_id, contact_id, &name, &email),
            P::SetAccess { user_id, active } => {
                let u = self.get_mut::<User>(user_id).filter(|u| u.role == Role::Customer).ok_or("Portal account not found")?;
                u.active = active;
                let name = u.username.clone();
                let done = if active { "can sign in again" } else { "can no longer sign in" };
                Ok(Outcome::new(format!("{name} {done}"), Some(EntityKind::User), Some(user_id)))
            }
            P::ShowQuote { id, shown } => {
                let q = self.get_mut::<SalesOrder>(id).ok_or(QUOTE_NOT_FOUND)?;
                if shown && q.status != OrderStatus::Quotation {
                    return Err(format!("{} is no open quotation: only those are shown in the customer portal", q.number));
                }
                q.portal_shared_on = if shown { ctx.today.clone() } else { String::new() };
                let number = q.number.clone();
                let msg = if shown { "is shown in the customer portal" } else { "is no longer shown in the customer portal" };
                Ok(Outcome::new(format!("{number} {msg}"), Some(EntityKind::SalesOrder), Some(id)))
            }
            P::AcceptQuote { id, signed_name, po_reference } => self.accept_quote(ctx, id, &signed_name, &po_reference),
            P::DeclineQuote { id, reason } => self.decline_quote(ctx, id, &reason),
            P::OpenCase { subject, description } => {
                let (user, _) = self.portal_account(ctx)?;
                self.check_requests_today(ctx, &user)?;
                let subject = typed(&subject, SHORT, "subject")?;
                if subject.is_empty() {
                    return Err("Write what your request is about".into());
                }
                let description = typed(&description, LONG, "description")?;
                self.portal_case(ctx, &user, subject, description)
            }
            P::RequestReturn { invoice_id, line, quantity, reason } => self.request_return(ctx, invoice_id, line, quantity, &reason),
            P::ChangeDetails { phone, email, address, note } => {
                let (user, _) = self.portal_account(ctx)?;
                self.check_requests_today(ctx, &user)?;
                let email = typed(&email, SHORT, "e-mail address")?;
                if !email.is_empty() && !is_email(&email) {
                    return Err(format!("'{email}' is not a valid e-mail address"));
                }
                let parts = [
                    ("Phone", typed(&phone, SHORT, "phone number")?),
                    ("E-mail", email),
                    ("Address", typed(&address, LONG, "address")?),
                    ("Note", typed(&note, LONG, "note")?),
                ];
                let text: Vec<String> = parts.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}: {v}")).collect();
                if text.is_empty() {
                    return Err("Enter what changed".into());
                }
                let description = format!("Please change our details:\n{}", text.join("\n"));
                self.portal_case(ctx, &user, "Change of contact details".into(), description)
            }
        }
    }

    /// The signed-in portal account and its customer.
    fn portal_account(&self, ctx: &Ctx) -> Result<(User, Id), String> {
        let user = self.user_by_name(&ctx.user).filter(|u| u.role == Role::Customer).cloned().ok_or(REFUSED)?;
        let customer = self.portal_customer(&user).ok_or(NOT_LINKED)?;
        Ok((user, customer))
    }

    /// Requests (service requests, changes of details and returns) portal
    /// account `user` sent on `today`, as its own count says (see [`PortalDay`]).
    pub fn portal_requests_on(&self, user: &User, today: &str) -> usize {
        self.get::<User>(user.id).unwrap_or(user).portal_day.on(today) as usize
    }

    /// Count one more of what portal account `user` sends today (`what`:
    /// "requests", …); refused once it sent `most` already. The count is a
    /// change of the command itself: refused or taken back, it goes too.
    pub(crate) fn count_portal_day(&mut self, ctx: &Ctx, user: Id, most: u32, what: &str) -> Result<(), String> {
        let u = self.get_mut::<User>(user).ok_or(REFUSED)?;
        let sent = u.portal_day.on(&ctx.today);
        if sent >= most {
            return Err(format!("You have sent {most} {what} today, as many as the portal takes in a day. Please try again tomorrow, or call or e-mail us"));
        }
        u.portal_day = PortalDay { date: ctx.today.clone(), sent: sent + 1 };
        Ok(())
    }

    /// A portal account sends at most the company's number of requests a
    /// day, so that nobody floods the company with cases and returns.
    fn check_requests_today(&mut self, ctx: &Ctx, user: &User) -> Result<(), String> {
        let most = self.settings.sales.portal_requests_per_day.max(1);
        self.count_portal_day(ctx, user.id, most, "requests")
    }

    /// The salesperson to tell: of the document, else of the customer.
    fn salesperson(&self, owner: Option<Id>, customer: Id) -> Option<Id> {
        let staff = |id: &Id| self.get::<User>(*id).is_some_and(|u| u.active && u.role != Role::Customer);
        owner.filter(staff).or_else(|| self.get::<Customer>(customer).and_then(|c| c.owner_id).filter(staff))
    }

    /// A to-do for the salesperson: their notifications show it today.
    fn portal_todo(&mut self, ctx: &Ctx, user: &User, owner: Option<Id>, subject: String, notes: String) {
        self.add(Activity {
            kind: ActivityKind::Todo,
            subject,
            status: ActivityStatus::Open,
            date: ctx.today.clone(),
            owner_id: owner,
            customer_id: user.customer_id,
            contact_id: user.contact_id,
            notes,
            ..Default::default()
        });
    }

    /// A case from the portal, owned by the customer's salesperson.
    fn portal_case(&mut self, ctx: &Ctx, user: &User, subject: String, description: String) -> Result<Outcome, String> {
        let customer = self.portal_customer(user).ok_or(NOT_LINKED)?;
        let case = Case {
            subject,
            description,
            customer_id: Some(customer),
            contact_id: user.contact_id,
            owner_id: self.salesperson(None, customer),
            origin: CaseOrigin::Web,
            opened_on: ctx.today.clone(),
            ..Default::default()
        };
        let id = self.insert(case)?;
        let number = self.get::<Case>(id).map(|c| c.number.clone()).unwrap_or_default();
        Ok(Outcome::new(format!("Request {number} sent. We will get back to you"), Some(EntityKind::Case), Some(id)))
    }

    /// A quotation of the customer that waits for an answer.
    fn open_quote(&self, customer: Id, id: Id) -> Result<SalesOrder, String> {
        let q = self.get::<SalesOrder>(id).filter(|q| q.customer_id == Some(customer) && shows_order(q)).cloned().ok_or(QUOTE_NOT_FOUND)?;
        match q.status {
            OrderStatus::Quotation if !q.accepted_at.is_empty() => Err(format!("You accepted quotation {} already", q.number)),
            OrderStatus::Quotation => Ok(q),
            OrderStatus::Expired => Err(format!("Quotation {} has expired. Ask us for a new one", q.number)),
            OrderStatus::Superseded => Err(format!("Quotation {} was replaced by a newer version: answer that one", q.number)),
            OrderStatus::Cancelled => Err(format!("Quotation {} was declined or withdrawn", q.number)),
            OrderStatus::Confirmed | OrderStatus::Delivered | OrderStatus::Invoiced => Err(format!("{} is an order already", q.number)),
        }
    }

    fn accept_quote(&mut self, ctx: &Ctx, id: Id, signed_name: &str, po_reference: &str) -> Result<Outcome, String> {
        let (user, customer) = self.portal_account(ctx)?;
        let q = self.open_quote(customer, id)?;
        // Expiring runs once a day: the date counts, not the status alone.
        if !q.valid_until.is_empty() && q.valid_until.as_str() < ctx.today.as_str() {
            return Err(format!("Quotation {} was valid until {}. Ask us for a new one", q.number, q.valid_until));
        }
        let signed = typed(signed_name, SHORT, "name")?;
        if signed.chars().count() < 2 {
            return Err("Type your full name to sign".into());
        }
        let po = typed(po_reference, SHORT, "order number")?;
        let o = self.get_mut::<SalesOrder>(id).ok_or(QUOTE_NOT_FOUND)?;
        o.answered_by = user.username.clone();
        o.accepted_at = ctx.now.clone();
        o.signed_name = signed.clone();
        if !po.is_empty() {
            o.customer_reference = po.clone();
        }
        let their_po = if po.is_empty() { String::new() } else { format!(" Their order number: {po}.") };
        let notes = format!("Signed \"{signed}\" by the portal account {} on {}.{their_po} Confirm the order to go ahead.", user.username, ctx.now);
        let owner = self.salesperson(q.owner_id, customer);
        self.portal_todo(ctx, &user, owner, format!("Confirm {}: accepted in the customer portal", q.number), notes);
        Ok(Outcome::new(format!("Quotation {} accepted, thank you. We confirm the order shortly", q.number), Some(EntityKind::SalesOrder), Some(id)))
    }

    fn decline_quote(&mut self, ctx: &Ctx, id: Id, reason: &str) -> Result<Outcome, String> {
        let (user, customer) = self.portal_account(ctx)?;
        let q = self.open_quote(customer, id)?;
        let reason = typed(reason, LONG, "reason")?;
        if reason.is_empty() {
            return Err("Tell us why you decline, so that we can do better".into());
        }
        let o = self.get_mut::<SalesOrder>(id).ok_or(QUOTE_NOT_FOUND)?;
        o.status = OrderStatus::Cancelled;
        o.answered_by = user.username.clone();
        o.declined_at = ctx.now.clone();
        o.decline_reason = reason.clone();
        let owner = self.salesperson(q.owner_id, customer);
        let notes = format!("Declined by the portal account {} on {}: {reason}", user.username, ctx.now);
        self.portal_todo(ctx, &user, owner, format!("{} declined in the customer portal", q.number), notes);
        Ok(Outcome::new(format!("Quotation {} declined. Thank you for letting us know", q.number), Some(EntityKind::SalesOrder), Some(id)))
    }

    fn request_return(&mut self, ctx: &Ctx, invoice_id: Id, line: u32, quantity: f64, reason: &str) -> Result<Outcome, String> {
        let (user, customer) = self.portal_account(ctx)?;
        self.check_requests_today(ctx, &user)?;
        let inv = self
            .get::<Invoice>(invoice_id)
            .filter(|i| i.customer_id == Some(customer) && shows_invoice(i))
            .cloned()
            .ok_or("Invoice not found")?;
        if inv.status == InvoiceStatus::Cancelled {
            return Err(format!("Invoice {} was cancelled", inv.number));
        }
        let sold = inv.lines.get(line as usize).ok_or("This line is not on the invoice")?;
        if sold.product_id.is_none() {
            return Err("Only goods can be sent back. For anything else, open a request".into());
        }
        if !quantity.is_finite() || quantity <= 0.0 {
            return Err("Enter how many you send back".into());
        }
        if quantity > sold.quantity + 1e-9 {
            return Err(format!("The invoice has {} of this", sold.quantity));
        }
        let reason = typed(reason, LONG, "reason")?;
        let warehouse = inv.sales_order_id.and_then(|o| self.get::<SalesOrder>(o)).and_then(|o| o.warehouse_id);
        let ret = ReturnOrder {
            customer_id: Some(customer),
            invoice_id: Some(invoice_id),
            date: ctx.today.clone(),
            warehouse_id: warehouse,
            reason: reason.clone(),
            restock: true,
            notes: return_note(&user.username),
            lines: vec![DocLine { quantity, source_line: Some(line), ..sold.clone() }],
            ..Default::default()
        };
        let id = self.insert(ret)?;
        let number = self.get::<ReturnOrder>(id).map(|r| r.number.clone()).unwrap_or_default();
        let owner = self.salesperson(inv.owner_id, customer);
        let what = format!("{} × {}", crate::util::round2(quantity), sold.description);
        self.portal_todo(ctx, &user, owner, format!("Return {number} requested in the customer portal"), format!("Invoice {}: {what}. {reason}", inv.number));
        Ok(Outcome::new(format!("Return {number} requested. We tell you where to send the goods"), Some(EntityKind::ReturnOrder), Some(id)))
    }

    /// Make a portal account for a person at a customer. The account has
    /// no password: the person chooses one with the link the company server
    /// e-mails (or staff pass on).
    fn invite_to_portal(&mut self, customer_id: Id, contact_id: Option<Id>, name: &str, email: &str) -> Result<Outcome, String> {
        let customer = self.get::<Customer>(customer_id).ok_or("Customer not found")?.name.clone();
        if self.portal_accounts(customer_id).len() >= MAX_ACCOUNTS {
            return Err(format!("{customer} has {MAX_ACCOUNTS} portal accounts already. Switch one of them on again instead"));
        }
        let contact = match contact_id {
            Some(c) => {
                let contact = self.get::<Contact>(c).ok_or("Contact not found")?;
                if contact.customer_id != Some(customer_id) {
                    return Err(format!("{} is not a contact of {customer}", contact.full_name()));
                }
                Some(contact.clone())
            }
            None => None,
        };
        let email = typed(email, SHORT, "e-mail address")?.to_lowercase();
        let email = match (email.is_empty(), &contact) {
            (true, Some(c)) => c.email.trim().to_lowercase(),
            _ => email,
        };
        if email.is_empty() {
            return Err("Enter the e-mail address of the person to invite: it is their username".into());
        }
        if self.user_by_name(&email).is_some() {
            return Err(format!("There is an account named {email} already"));
        }
        let name = typed(name, SHORT, "name")?;
        let full_name = match (name.is_empty(), &contact) {
            (false, _) => name,
            (true, Some(c)) => c.full_name(),
            (true, None) => email.clone(),
        };
        let mut user = User {
            username: email.clone(),
            full_name: full_name.clone(),
            email,
            role: Role::Customer,
            active: true,
            customer_id: Some(customer_id),
            contact_id,
            ..Default::default()
        };
        user.check(self)?;
        let id = self.add(user);
        Ok(Outcome::new(
            format!("{full_name} of {customer} is invited to the customer portal. They choose a password with the link sent to them"),
            Some(EntityKind::User),
            Some(id),
        ))
    }
}
