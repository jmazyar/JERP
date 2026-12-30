//! What JERP does on its own or tells people about, shared by every edition:
//!
//! * **E-mail of documents**: templates with `{placeholders}` for quotes,
//!   orders, invoices, credit notes, payment reminders and purchase orders,
//!   and the note a sent e-mail leaves on its record. A company server sends
//!   them (see `docs/SERVER.md`); the desktop and browser editions do not.
//! * **Notifications**: what waits for a person (approvals, their decided
//!   requests, what is assigned to them, overdue invoices, contracts and
//!   offers that run out, their interviews), with a preference per kind.
//! * **The daily jobs** of a company server and **sign-in security**
//!   (two-factor sign-in, password rules): their company settings.
//! * **History**: the fields a save changed (old → new), kept with the
//!   audit entry, and shown per record without what the reader may not see.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::util::{add_days, is_email};

// ───────────────────────── e-mail of documents ─────────────────────────

/// A document that can be sent by e-mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum DocMail {
    #[default]
    Quote,
    Order,
    Invoice,
    CreditNote,
    Reminder,
    PurchaseOrder,
}

impl DocMail {
    pub const ALL: [DocMail; 6] = [DocMail::Quote, DocMail::Order, DocMail::Invoice, DocMail::CreditNote, DocMail::Reminder, DocMail::PurchaseOrder];

    pub fn label(self) -> &'static str {
        match self {
            DocMail::Quote => "Quote",
            DocMail::Order => "Order confirmation",
            DocMail::Invoice => "Invoice",
            DocMail::CreditNote => "Credit note",
            DocMail::Reminder => "Payment reminder",
            DocMail::PurchaseOrder => "Purchase order",
        }
    }

    /// The kind of record the document is.
    pub fn kind(self) -> EntityKind {
        match self {
            DocMail::Quote | DocMail::Order => EntityKind::SalesOrder,
            DocMail::Invoice | DocMail::CreditNote | DocMail::Reminder => EntityKind::Invoice,
            DocMail::PurchaseOrder => EntityKind::PurchaseOrder,
        }
    }

    /// Who may send it: sales its quotes and orders, finance its invoices,
    /// credit notes and reminders, purchasing its orders.
    pub fn module(self) -> Module {
        match self {
            DocMail::Quote | DocMail::Order => Module::Sales,
            DocMail::Invoice | DocMail::CreditNote | DocMail::Reminder => Module::Finance,
            DocMail::PurchaseOrder => Module::Purchasing,
        }
    }

    /// The text a company starts with.
    pub fn default_template(self) -> (&'static str, &'static str) {
        match self {
            DocMail::Quote => (
                "Quote {number} from {company}",
                "Dear {name},\n\nthank you for your interest. Please find our quote {number} of {date} attached, for a total of {total}.\n\nWe look forward to hearing from you.\n\nKind regards\n{sender}\n{company}",
            ),
            DocMail::Order => (
                "Order confirmation {number}",
                "Dear {name},\n\nthank you for your order. We confirm order {number} of {date}, total {total}. The planned delivery date is {delivery_date}.\n\nKind regards\n{sender}\n{company}",
            ),
            DocMail::Invoice => (
                "Invoice {number} from {company}",
                "Dear {name},\n\nplease find invoice {number} of {date} attached. The amount of {total} is due on {due_date}.\n\nThank you for your business.\n\nKind regards\n{sender}\n{company}",
            ),
            DocMail::CreditNote => (
                "Credit note {credit_note} for invoice {number}",
                "Dear {name},\n\nplease find credit note {credit_note} attached. It cancels invoice {number} in full ({total}).\n\nKind regards\n{sender}\n{company}",
            ),
            DocMail::Reminder => (
                "Payment reminder: invoice {number}",
                "Dear {name},\n\naccording to our records, invoice {number} of {date} over {total} was due on {due_date}. {open_amount} are still open.\n\nIf you have paid in the meantime, please disregard this message. Otherwise we kindly ask you to pay the open amount within the next days.\n\nKind regards\n{sender}\n{company}",
            ),
            DocMail::PurchaseOrder => (
                "Purchase order {number} from {company}",
                "Dear {name},\n\nplease find our purchase order {number} of {date} attached. We expect the delivery by {delivery_date}.\n\nPlease confirm the order.\n\nKind regards\n{sender}\n{company}",
            ),
        }
    }
}

/// The subject and text of e-mails with one kind of document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DocTemplate {
    pub doc: DocMail,
    pub subject: String,
    pub body: String,
    /// The language the template is for (`de`; empty: English, also used
    /// when a customer's language has no template).
    pub language: String,
}

/// Company settings for e-mail. Where e-mail is sent from (the mail server)
/// is set up on the company server itself (`JERP_SMTP_*`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailSettings {
    /// One template per kind of document; a missing one uses the default text.
    pub templates: Vec<DocTemplate>,
    /// Added below the text of every e-mail.
    pub signature: String,
    /// The sender gets a copy (BCC) of what they send.
    pub copy_to_sender: bool,
    /// Where answers go (empty: the company's e-mail address, if set).
    pub reply_address: String,
}

impl Default for MailSettings {
    fn default() -> Self {
        MailSettings {
            templates: DocMail::ALL
                .iter()
                .map(|d| {
                    let (subject, body) = d.default_template();
                    DocTemplate { doc: *d, subject: subject.into(), body: body.into(), language: String::new() }
                })
                .collect(),
            signature: String::new(),
            copy_to_sender: false,
            reply_address: String::new(),
        }
    }
}

/// An e-mail ready to be checked and changed before it is sent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailDraft {
    pub to: String,
    pub subject: String,
    pub body: String,
    /// The name of the attached document (an HTML page, like the printout).
    pub attachment_name: String,
}

/// Longest subject and text of an e-mail, and the largest attachment (bytes).
pub const MAIL_SUBJECT_MAX: usize = 300;
pub const MAIL_BODY_MAX: usize = 50_000;
pub const MAIL_ATTACHMENT_MAX: usize = 5 * 1024 * 1024;

/// The addresses of a To or Cc field (separated by commas or semicolons),
/// each checked. Refuses line breaks, which could add headers.
pub fn mail_addresses(field: &str) -> Result<Vec<String>, String> {
    if field.contains(['\r', '\n']) {
        return Err("An e-mail address cannot contain a line break".into());
    }
    let list: Vec<String> = field.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect();
    if let Some(bad) = list.iter().find(|a| !is_email(a) || a.contains(char::is_whitespace) || a.contains(['<', '>', '"'])) {
        return Err(format!("'{bad}' is not an e-mail address"));
    }
    if list.len() > 20 {
        return Err("Send to at most 20 addresses at a time".into());
    }
    Ok(list)
}

impl Database {
    /// The template of a kind of document (the company's, or the default).
    pub fn mail_template(&self, doc: DocMail) -> (String, String) {
        self.mail_template_in(doc, "en")
    }

    /// The template of a kind of document in a language: the company's in
    /// that language, else JERP's standard text in it, else the English one.
    pub fn mail_template_in(&self, doc: DocMail, lang: &str) -> (String, String) {
        let lang = crate::lang::code(lang);
        let of = |l: &str| {
            self.settings.mail.templates.iter().find(|t| t.doc == doc && crate::lang::code(&t.language) == l && !t.subject.trim().is_empty())
        };
        if let Some(t) = of(lang) {
            return (t.subject.clone(), t.body.clone());
        }
        if let Some((s, b)) = crate::lang::default_mail_template(doc, lang) {
            return (s.into(), b.into());
        }
        match of("en") {
            Some(t) => (t.subject.clone(), t.body.clone()),
            None => {
                let (s, b) = doc.default_template();
                (s.into(), b.into())
            }
        }
    }

    /// The e-mail for a document, with the template's placeholders filled
    /// in: `{number}`, `{date}`, `{due_date}`, `{delivery_date}`, `{total}`,
    /// `{open_amount}`, `{credit_note}`, `{reminder_level}`, `{name}` (the
    /// customer or vendor), `{contact}`, `{company}`, `{sender}` and
    /// `{currency}`. The recipient is the customer's (or its main
    /// contact's) or the vendor's address.
    pub fn document_mail(&self, doc: DocMail, id: Id, sender: &str) -> Result<MailDraft, String> {
        // The document's currency.
        let own = match doc.kind() {
            EntityKind::SalesOrder => self.get::<SalesOrder>(id).map(|o| o.currency.clone()),
            EntityKind::Invoice => self.get::<Invoice>(id).map(|i| i.currency.clone()),
            _ => self.get::<PurchaseOrder>(id).map(|o| o.currency.clone()),
        }
        .unwrap_or_default();
        let cur = self.currency_of(&own).to_string();
        // The customer's language; vendors get the company's.
        let lang = match doc.kind() {
            EntityKind::SalesOrder => self.document_language(self.get::<SalesOrder>(id).and_then(|o| o.customer_id)),
            EntityKind::Invoice => self.document_language(self.get::<Invoice>(id).and_then(|i| i.customer_id)),
            _ => crate::lang::code(&self.settings.sales.default_language),
        };
        // English keeps the plain forms (`EUR 12.00`, `2026-12-03`).
        let money = |x: f64| if lang == "en" { format!("{cur} {x:.2}") } else { crate::lang::money(lang, x, &cur) };
        let day = |d: &str| if lang == "en" { d.to_string() } else { crate::lang::date(lang, d) };
        let mut fields: Vec<(&str, String)> = Vec::new();
        let (to, name, contact) = match doc.kind() {
            EntityKind::SalesOrder => {
                let o = self.get::<SalesOrder>(id).ok_or("Order not found")?;
                fields.extend([
                    ("number", o.number.clone()),
                    ("date", day(&o.date)),
                    ("delivery_date", day(&o.delivery_date)),
                    ("valid_until", day(&o.valid_until)),
                    ("reference", o.customer_reference.clone()),
                    ("total", money(totals(&o.lines).2)),
                ]);
                self.customer_address(o.customer_id)
            }
            EntityKind::Invoice => {
                let i = self.get::<Invoice>(id).ok_or("Invoice not found")?;
                fields.extend([
                    ("number", i.number.clone()),
                    ("date", day(&i.date)),
                    ("due_date", day(&i.due_date)),
                    ("reference", i.customer_reference.clone()),
                    ("total", money(i.total())),
                    ("open_amount", money(i.open_amount())),
                    ("credit_note", i.credit_note.clone()),
                    ("reminder_level", i.reminder_level.max(1).to_string()),
                ]);
                self.customer_address(i.customer_id)
            }
            _ => {
                let o = self.get::<PurchaseOrder>(id).ok_or("Purchase order not found")?;
                fields.extend([
                    ("number", o.number.clone()),
                    ("date", day(&o.date)),
                    ("delivery_date", day(&o.expected_date)),
                    ("total", money(totals(&o.lines).2)),
                ]);
                let v = o.vendor_id.and_then(|v| self.get::<Vendor>(v));
                (
                    v.map(|v| v.email.clone()).unwrap_or_default(),
                    v.map(|v| v.name.clone()).unwrap_or_default(),
                    v.map(|v| v.contact_person.clone()).unwrap_or_default(),
                )
            }
        };
        let sender_name = self.user_by_name(sender).map(|u| u.full_name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| sender.to_string());
        let greeting = if contact.trim().is_empty() { name.clone() } else { contact.clone() };
        fields.extend([
            ("name", greeting),
            ("customer", name.clone()),
            ("vendor", name),
            ("contact", contact),
            ("company", self.settings.company_name.clone()),
            ("sender", sender_name),
            ("currency", cur.clone()),
        ]);
        let fill = |text: &str| fields.iter().fold(text.to_string(), |t, (k, v)| t.replace(&format!("{{{k}}}"), v));
        let (subject, body) = self.mail_template_in(doc, lang);
        let mut body = fill(&body);
        let signature = self.settings.mail.signature.trim();
        if !signature.is_empty() {
            body = format!("{}\n\n-- \n{signature}", body.trim_end());
        }
        let number = fields.iter().find(|(k, _)| *k == "number").map(|(_, v)| v.clone()).unwrap_or_default();
        let file = format!("{} {}", doc.label(), number).trim().replace(['/', '\\', ':'], "-");
        Ok(MailDraft { to, subject: fill(&subject).replace(['\r', '\n'], " "), body, attachment_name: format!("{file}.html") })
    }

    /// The address, name and contact person of a customer: its own address,
    /// else that of its main (or first) contact.
    fn customer_address(&self, customer: Option<Id>) -> (String, String, String) {
        let Some(c) = customer.and_then(|c| self.get::<Customer>(c)) else { return Default::default() };
        let contacts: Vec<&Contact> = self.contacts.iter().filter(|x| x.customer_id == Some(c.id) && !x.email_opt_out).collect();
        let main = contacts.iter().find(|x| x.primary).or(contacts.first()).copied();
        let to = if c.email.trim().is_empty() { main.map(|m| m.email.clone()).unwrap_or_default() } else { c.email.clone() };
        let person = if c.contact_person.trim().is_empty() { main.map(Contact::full_name).unwrap_or_default() } else { c.contact_person.clone() };
        (to, c.name.clone(), person)
    }

    /// Can this document be sent now? (A draft is not a document yet.)
    pub fn check_mailable(&self, doc: DocMail, id: Id, today: &str) -> Result<(), String> {
        match doc.kind() {
            EntityKind::SalesOrder => {
                let o = self.get::<SalesOrder>(id).ok_or("Order not found")?;
                match (doc, o.status) {
                    (_, OrderStatus::Cancelled) => Err(format!("{} is cancelled", o.number)),
                    (DocMail::Quote, OrderStatus::Quotation) => Ok(()),
                    (DocMail::Quote, _) => Err(format!("{} is no longer a quote: send the order confirmation instead", o.number)),
                    (_, OrderStatus::Quotation) => Err(format!("{} is a quote: confirm it first, or send the quote", o.number)),
                    _ => Ok(()),
                }
            }
            EntityKind::Invoice => {
                let i = self.get::<Invoice>(id).ok_or("Invoice not found")?;
                match doc {
                    DocMail::CreditNote if i.credit_note.is_empty() => Err(format!("{} has no credit note", i.number)),
                    DocMail::CreditNote => Ok(()),
                    _ if i.status == InvoiceStatus::Draft => Err(format!("{} is a draft: post it first", i.number)),
                    _ if i.status == InvoiceStatus::Cancelled => Err(format!("{} is cancelled: send its credit note instead", i.number)),
                    DocMail::Reminder if i.open_amount() <= 0.0 => Err(format!("{} has nothing left to pay", i.number)),
                    DocMail::Reminder if i.due_date.as_str() >= today => Err(format!("{} is not overdue yet (due {})", i.number, i.due_date)),
                    _ => Ok(()),
                }
            }
            _ => {
                let o = self.get::<PurchaseOrder>(id).ok_or("Purchase order not found")?;
                match o.status {
                    PoStatus::Cancelled => Err(format!("{} is cancelled", o.number)),
                    _ => Ok(()),
                }
            }
        }
    }

    /// [`crate::Command::SendDocument`]: check the e-mail and note it on the
    /// record (and, for customers, as an e-mail activity). The backend that
    /// runs it sends the e-mail.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn send_document(&mut self, ctx: &Ctx, doc: DocMail, id: Id, to: &str, cc: &str, subject: &str, body: &str, attachment: &str) -> Result<Outcome, String> {
        self.check_mailable(doc, id, &ctx.today)?;
        let recipients = mail_addresses(to)?;
        if recipients.is_empty() {
            return Err("Enter the recipient's e-mail address".into());
        }
        mail_addresses(cc)?;
        let subject = subject.trim();
        if subject.is_empty() {
            return Err("Write a subject first".into());
        }
        if subject.contains(['\r', '\n']) || subject.chars().count() > MAIL_SUBJECT_MAX {
            return Err(format!("The subject must be one line of at most {MAIL_SUBJECT_MAX} characters"));
        }
        if body.len() > MAIL_BODY_MAX {
            return Err(format!("The text is too long (at most {MAIL_BODY_MAX} characters)"));
        }
        if attachment.len() > MAIL_ATTACHMENT_MAX {
            return Err("The attached document is too large".into());
        }
        let kind = doc.kind();
        let (number, customer) = match kind {
            EntityKind::SalesOrder => self.get::<SalesOrder>(id).map(|o| (o.number.clone(), o.customer_id)).unwrap_or_default(),
            EntityKind::Invoice => self.get::<Invoice>(id).map(|i| (i.number.clone(), i.customer_id)).unwrap_or_default(),
            _ => self.get::<PurchaseOrder>(id).map(|o| (o.number.clone(), None)).unwrap_or_default(),
        };
        let to = recipients.join(", ");
        let copy = if cc.trim().is_empty() { String::new() } else { format!(" (copy to {})", cc.trim()) };
        self.note(ctx, kind, id, format!("✉ {} sent to {to}{copy}: {subject}", doc.label()));
        if customer.is_some() {
            let owner = self.user_by_name(&ctx.user).map(|u| u.id);
            self.add(Activity {
                kind: ActivityKind::Email,
                subject: format!("{} {number} sent by e-mail", doc.label()),
                status: ActivityStatus::Done,
                date: ctx.today.clone(),
                time: ctx.now.get(11..16).unwrap_or("").to_string(),
                owner_id: owner,
                customer_id: customer,
                notes: format!("To {to}{copy}\nSubject: {subject}"),
                ..Default::default()
            });
        }
        Ok(Outcome::new(format!("{} {number} is being sent to {to}", doc.label()), Some(kind), Some(id)))
    }
}

// ───────────────────────── notifications ─────────────────────────

/// What a notification is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum NoticeKind {
    /// A request waits for the user's approval.
    #[default]
    Approval,
    /// A request of the user was approved or rejected.
    Decided,
    /// A task, case, lead or to-do is the user's.
    Assigned,
    /// Invoices are overdue, and payment reminders are due.
    Overdue,
    /// A contract, an offer or an employment ends soon.
    Expiring,
    /// The user holds an interview.
    Interview,
    /// An activity the user owns or attends has a reminder that is due.
    Reminder,
    /// A workflow rule of the company tells the user about a record.
    Rule,
}

impl NoticeKind {
    pub const ALL: [NoticeKind; 8] = [
        NoticeKind::Approval,
        NoticeKind::Decided,
        NoticeKind::Assigned,
        NoticeKind::Overdue,
        NoticeKind::Expiring,
        NoticeKind::Interview,
        NoticeKind::Reminder,
        NoticeKind::Rule,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NoticeKind::Approval => "Approvals waiting for you",
            NoticeKind::Decided => "Your requests decided",
            NoticeKind::Assigned => "Assigned to you",
            NoticeKind::Overdue => "Overdue invoices and reminders",
            NoticeKind::Expiring => "Contracts and offers running out",
            NoticeKind::Interview => "Your interviews",
            NoticeKind::Reminder => "Reminders of calls and meetings",
            NoticeKind::Rule => "From workflow rules",
        }
    }
}

/// How a person hears about a kind of notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum NotifyMode {
    /// In the app (the bell).
    #[default]
    App,
    /// In the app, and in a daily e-mail (a company server with e-mail).
    Digest,
    /// Not at all.
    Off,
}

impl NotifyMode {
    pub const ALL: [NotifyMode; 3] = [NotifyMode::App, NotifyMode::Digest, NotifyMode::Off];

    pub fn label(self) -> &'static str {
        match self {
            NotifyMode::App => "In the app",
            NotifyMode::Digest => "In the app and daily e-mail",
            NotifyMode::Off => "Off",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            NotifyMode::App => "App",
            NotifyMode::Digest => "Digest",
            NotifyMode::Off => "Off",
        }
    }

    pub fn parse(s: &str) -> Option<NotifyMode> {
        NotifyMode::ALL.into_iter().find(|m| m.as_str() == s)
    }
}

/// A person's choice per kind of notification.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyPrefs {
    pub approval: NotifyMode,
    pub decided: NotifyMode,
    pub assigned: NotifyMode,
    pub overdue: NotifyMode,
    pub expiring: NotifyMode,
    pub interview: NotifyMode,
    pub reminder: NotifyMode,
    pub rule: NotifyMode,
}

impl NotifyPrefs {
    pub fn mode(&self, kind: NoticeKind) -> NotifyMode {
        match kind {
            NoticeKind::Approval => self.approval,
            NoticeKind::Decided => self.decided,
            NoticeKind::Assigned => self.assigned,
            NoticeKind::Overdue => self.overdue,
            NoticeKind::Expiring => self.expiring,
            NoticeKind::Interview => self.interview,
            NoticeKind::Reminder => self.reminder,
            NoticeKind::Rule => self.rule,
        }
    }

    pub fn set(&mut self, kind: NoticeKind, mode: NotifyMode) {
        let slot = match kind {
            NoticeKind::Approval => &mut self.approval,
            NoticeKind::Decided => &mut self.decided,
            NoticeKind::Assigned => &mut self.assigned,
            NoticeKind::Overdue => &mut self.overdue,
            NoticeKind::Expiring => &mut self.expiring,
            NoticeKind::Interview => &mut self.interview,
            NoticeKind::Reminder => &mut self.reminder,
            NoticeKind::Rule => &mut self.rule,
        };
        *slot = mode;
    }

    /// Does the person want a daily e-mail about anything?
    pub fn wants_digest(&self) -> bool {
        NoticeKind::ALL.iter().any(|k| self.mode(*k) == NotifyMode::Digest)
    }
}

/// Something that waits for a person.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notice {
    pub kind: NoticeKind,
    pub title: String,
    pub detail: String,
    /// The date it is about (`YYYY-MM-DD`).
    pub date: String,
    /// The record to open (none: a list, e.g. all overdue invoices).
    pub record_kind: Option<EntityKind>,
    pub record_id: Id,
    /// Stays the same while the notice is about the same thing: a screen
    /// remembers which ones were read.
    pub key: String,
}

/// Most notices of one kind (the oldest are left out).
const NOTICES_PER_KIND: usize = 50;
/// Decided requests are reported this many days back.
const DECIDED_DAYS: i64 = 14;
/// Contracts and employments that end within this many days.
const ENDING_DAYS: i64 = 30;
/// A payment reminder is due again this many days after the last one.
pub const REMINDER_DAYS: i64 = 14;

impl Database {
    /// The invoices for which a payment reminder is due: overdue, open,
    /// not yet at the final notice, and without a reminder in the last
    /// [`REMINDER_DAYS`] days.
    pub fn reminders_due(&self, today: &str) -> Vec<&Invoice> {
        let last = add_days(today, -REMINDER_DAYS);
        self.invoices
            .iter()
            .filter(|i| i.open_amount() > 0.0 && !i.due_date.is_empty() && i.due_date.as_str() < today)
            .filter(|i| i.reminder_level < 3 && (i.last_reminder.is_empty() || i.last_reminder.as_str() <= last.as_str()))
            .collect()
    }

    /// What waits for `user` on `today`, newest first, without the kinds
    /// they switched off. Works on the data a screen holds (what the user
    /// may see) as well as on all of it (a server's daily e-mail): every
    /// notice checks the user's rights itself.
    pub fn notifications_for(&self, user: &User, today: &str) -> Vec<Notice> {
        // Customer portal accounts get no staff notices (nor their e-mail),
        // even when a record names them by mistake.
        if user.role.is_portal() {
            return Vec::new();
        }
        let mut out: Vec<Notice> = Vec::new();
        let on = |k: NoticeKind| user.notify.mode(k) != NotifyMode::Off;
        let employee = |id: Option<Id>| id.and_then(|e| self.get::<Employee>(e)).map(Employee::full_name).unwrap_or_default();
        let mine = |e: Option<Id>| e.is_some() && e == user.employee_id;
        let push = |out: &mut Vec<Notice>, kind: NoticeKind, title: String, detail: String, date: &str, record: Option<(EntityKind, Id)>| {
            let (record_kind, record_id) = record.map_or((None, 0), |(k, id)| (Some(k), id));
            let key = format!("{kind:?}:{}:{record_id}:{date}:{title}", record_kind.map(|k| k.as_str()).unwrap_or(""));
            out.push(Notice { kind, title, detail, date: date.to_string(), record_kind, record_id, key });
        };
        let cur = &self.settings.currency;

        if on(NoticeKind::Approval) {
            let mut list = Vec::new();
            for l in self.leave_requests.iter().filter(|l| l.status == Approval::Pending && !mine(l.employee_id)) {
                if self.may_approve(user, EntityKind::LeaveRequest, l.id) {
                    let detail = format!("{} – {}, {} days", l.start_date, l.end_date, l.days);
                    push(&mut list, NoticeKind::Approval, format!("Time off of {} to approve", employee(l.employee_id)), detail, &l.start_date, Some((EntityKind::LeaveRequest, l.id)));
                }
            }
            for c in self.expense_claims.iter().filter(|c| c.status == Approval::Pending && !mine(c.employee_id)) {
                if self.may_approve(user, EntityKind::ExpenseClaim, c.id) {
                    let detail = format!("{} {cur} {:.2}: {}", c.number, c.amount, c.description);
                    push(&mut list, NoticeKind::Approval, format!("Expense of {} to approve", employee(c.employee_id)), detail, &c.date, Some((EntityKind::ExpenseClaim, c.id)));
                }
            }
            for r in self.requisitions.iter().filter(|r| r.status == ReqStatus::Submitted && r.requested_by != Some(user.id)) {
                if self.may_approve(user, EntityKind::Requisition, r.id) {
                    let detail = format!("{cur} {:.2}: {}", totals(&r.lines).2, r.reason);
                    push(&mut list, NoticeKind::Approval, format!("Purchase request {} to approve", r.number), detail, &r.date, Some((EntityKind::Requisition, r.id)));
                }
            }
            for o in self.offers.iter().filter(|o| o.status == OfferStatus::PendingApproval && o.prepared_by != user.username) {
                if self.may_approve(user, EntityKind::Offer, o.id) {
                    let who = o.candidate_id.and_then(|c| self.get::<Candidate>(c)).map(Candidate::full_name).unwrap_or_default();
                    push(&mut list, NoticeKind::Approval, format!("Offer {} to approve", o.number), who, &o.start_date, Some((EntityKind::Offer, o.id)));
                }
            }
            for p in self.projects.iter() {
                let hours = self.hours_to_approve(user, p.id);
                if !hours.is_empty() {
                    let total: f64 = crate::money::sum(hours.iter().map(|t| t.hours));
                    let first = hours.iter().map(|t| t.date.as_str()).min().unwrap_or(today).to_string();
                    push(&mut list, NoticeKind::Approval, format!("{total} hours on {} to approve", p.name), format!("{} entries", hours.len()), &first, Some((EntityKind::Project, p.id)));
                }
            }
            out.extend(newest(list));
        }

        if on(NoticeKind::Decided) {
            let since = add_days(today, -DECIDED_DAYS);
            let mut list = Vec::new();
            let word = |a: Approval| if a == Approval::Approved { "approved" } else { "rejected" };
            for l in self.leave_requests.iter().filter(|l| mine(l.employee_id) && l.status != Approval::Pending) {
                // Until it is over: the decision matters until then.
                let end = if l.end_date.is_empty() { &l.start_date } else { &l.end_date };
                if end.as_str() >= today {
                    let detail = format!("{} – {}", l.start_date, l.end_date);
                    push(&mut list, NoticeKind::Decided, format!("Your time off was {}", word(l.status)), detail, &l.start_date, Some((EntityKind::LeaveRequest, l.id)));
                }
            }
            for c in self.expense_claims.iter().filter(|c| mine(c.employee_id) && c.status != Approval::Pending && c.date.as_str() >= since.as_str()) {
                let detail = format!("{} {cur} {:.2}", c.number, c.amount);
                push(&mut list, NoticeKind::Decided, format!("Your expense was {}", word(c.status)), detail, &c.date, Some((EntityKind::ExpenseClaim, c.id)));
            }
            for r in self.requisitions.iter().filter(|r| r.requested_by == Some(user.id) && r.date.as_str() >= since.as_str()) {
                let what = match r.status {
                    ReqStatus::Approved => "approved",
                    ReqStatus::Rejected => "rejected",
                    ReqStatus::Ordered => "ordered",
                    _ => continue,
                };
                push(&mut list, NoticeKind::Decided, format!("Your purchase request {} was {what}", r.number), r.reason.clone(), &r.date, Some((EntityKind::Requisition, r.id)));
            }
            out.extend(newest(list));
        }

        if on(NoticeKind::Assigned) {
            let mut list = Vec::new();
            if user.role.sees(EntityKind::Task) {
                for t in self.tasks.iter().filter(|t| mine(t.assignee_id) && t.status != TaskStatus::Done) {
                    let project = t.project_id.and_then(|p| self.get::<Project>(p)).map(|p| p.name.clone()).unwrap_or_default();
                    let due = if t.due_date.is_empty() { String::new() } else { format!(", due {}", t.due_date) };
                    push(&mut list, NoticeKind::Assigned, format!("Task: {}", t.title), format!("{project}{due}"), &t.due_date, Some((EntityKind::Task, t.id)));
                }
            }
            if user.role.sees(EntityKind::Case) {
                for c in self.cases.iter().filter(|c| c.owner_id == Some(user.id) && c.is_open()) {
                    push(&mut list, NoticeKind::Assigned, format!("Case {}: {}", c.number, c.subject), format!("Due {}", c.due_date), &c.opened_on, Some((EntityKind::Case, c.id)));
                }
            }
            if user.role.sees(EntityKind::Lead) {
                for l in self.leads.iter().filter(|l| l.owner_id == Some(user.id) && l.status == LeadStatus::New) {
                    push(&mut list, NoticeKind::Assigned, format!("New lead: {}", l.full_name()), l.company.clone(), today, Some((EntityKind::Lead, l.id)));
                }
            }
            for a in self.activities.iter().filter(|a| a.owner_id == Some(user.id) && a.status == ActivityStatus::Open && !a.date.is_empty() && a.date.as_str() <= today) {
                push(&mut list, NoticeKind::Assigned, format!("To do: {}", a.subject), format!("{} {}", a.date, a.time).trim().to_string(), &a.date, Some((EntityKind::Activity, a.id)));
            }
            out.extend(newest(list));
        }

        if on(NoticeKind::Overdue) && user.role.can(Module::Finance) {
            let overdue: Vec<&Invoice> = self.invoices.iter().filter(|i| i.open_amount() > 0.0 && !i.due_date.is_empty() && i.due_date.as_str() < today).collect();
            if !overdue.is_empty() {
                let open = crate::money::sum(overdue.iter().map(|i| i.open_company()));
                let due = self.reminders_due(today).len();
                let detail = match due {
                    0 => format!("{cur} {open:.2} open"),
                    n => format!("{cur} {open:.2} open; {n} payment reminder(s) due"),
                };
                push(&mut out, NoticeKind::Overdue, format!("{} invoice(s) overdue", overdue.len()), detail, today, None);
            }
        }

        if on(NoticeKind::Expiring) {
            let until = add_days(today, ENDING_DAYS);
            let mut list = Vec::new();
            if user.role.can(Module::Sales) {
                for c in self.contracts.iter().filter(|c| c.status == ContractStatus::Active && !c.auto_renew && !c.end_date.is_empty()) {
                    if c.end_date.as_str() >= today && c.end_date.as_str() <= until.as_str() {
                        push(&mut list, NoticeKind::Expiring, format!("Contract {} ends on {}", c.number, c.end_date), c.name.clone(), &c.end_date, Some((EntityKind::Contract, c.id)));
                    }
                }
            }
            if user.role.can(Module::Recruiting) {
                let soon = add_days(today, 3);
                for o in self.offers.iter().filter(|o| o.status == OfferStatus::Sent && !o.expires_on.is_empty()) {
                    if o.expires_on.as_str() >= today && o.expires_on.as_str() <= soon.as_str() {
                        let who = o.candidate_id.and_then(|c| self.get::<Candidate>(c)).map(Candidate::full_name).unwrap_or_default();
                        push(&mut list, NoticeKind::Expiring, format!("Offer {} runs out on {}", o.number, o.expires_on), who, &o.expires_on, Some((EntityKind::Offer, o.id)));
                    }
                }
            }
            if user.role.manages_people() {
                for e in self.employees.iter().filter(|e| e.status != EmployeeStatus::Terminated && !e.exit_date.is_empty()) {
                    if e.exit_date.as_str() >= today && e.exit_date.as_str() <= until.as_str() {
                        push(&mut list, NoticeKind::Expiring, format!("Last working day of {}: {}", e.full_name(), e.exit_date), e.job_title.clone(), &e.exit_date, Some((EntityKind::Employee, e.id)));
                    }
                }
            }
            out.extend(newest(list));
        }

        if on(NoticeKind::Interview) && user.employee_id.is_some() {
            let mut list = Vec::new();
            for i in self.interviews.iter().filter(|i| mine(i.interviewer_id) && i.status == InterviewStatus::Scheduled && i.date.as_str() >= today) {
                let who = i.candidate_id.and_then(|c| self.get::<Candidate>(c)).map(Candidate::full_name).unwrap_or_default();
                let detail = format!("{} {} · {}", i.date, i.time, crate::schema::humanize(i.kind.as_str()));
                push(&mut list, NoticeKind::Interview, format!("Interview with {who}"), detail, &i.date, Some((EntityKind::Interview, i.id)));
            }
            out.extend(newest(list));
        }

        if on(NoticeKind::Reminder) {
            let mut list = Vec::new();
            for a in self.activities.iter().filter(|a| a.status == ActivityStatus::Open && a.remind_at.get(..10).is_some_and(|d| d <= today)) {
                let owner = a.owner_id == Some(user.id);
                // The owner of a to-do that is due already sees it as assigned.
                let listed = owner && !a.date.is_empty() && a.date.as_str() <= today;
                if (owner || a.attendee_user_ids.contains(&user.id)) && !listed {
                    let when = format!("{} {}", a.date, a.time).trim().to_string();
                    let detail = if a.location.trim().is_empty() { when } else { format!("{when} · {}", a.location.trim()) };
                    push(&mut list, NoticeKind::Reminder, format!("Reminder: {}", a.subject), detail, &a.date, Some((EntityKind::Activity, a.id)));
                }
            }
            if user.role.can(Module::Sales) {
                let soon = add_days(today, 3);
                let quotes = self.sales_orders.iter().filter(|q| q.status == OrderStatus::Quotation && q.owner_id == Some(user.id) && !q.valid_until.is_empty());
                for q in quotes.filter(|q| q.valid_until.as_str() >= today && q.valid_until.as_str() <= soon.as_str()) {
                    let customer = q.customer_id.and_then(|c| self.get::<Customer>(c)).map(|c| c.name.clone()).unwrap_or_default();
                    push(&mut list, NoticeKind::Reminder, format!("Quotation {} runs out on {}", q.number, q.valid_until), customer, &q.valid_until, Some((EntityKind::SalesOrder, q.id)));
                }
            }
            out.extend(newest(list));
        }

        if on(NoticeKind::Rule) {
            out.extend(crate::workflows::notices_for(self, user, today));
        }
        // Nothing about records of a switched-off add-on (see `addons`).
        out.retain(|n| n.record_kind.is_none_or(|k| self.module_on(k.module())));
        out
    }

    /// The daily e-mail of `user`: the notices of the kinds they get by
    /// e-mail (`None`: nothing to tell).
    pub fn digest_for(&self, user: &User, today: &str) -> Option<(String, String)> {
        let notices: Vec<Notice> = self.notifications_for(user, today).into_iter().filter(|n| user.notify.mode(n.kind) == NotifyMode::Digest).collect();
        if notices.is_empty() {
            return None;
        }
        let mut body = format!("Good morning {},\n\nthis is what waits for you in JERP today ({today}):\n", if user.full_name.trim().is_empty() { &user.username } else { &user.full_name });
        for kind in NoticeKind::ALL {
            let of_kind: Vec<&Notice> = notices.iter().filter(|n| n.kind == kind).collect();
            if of_kind.is_empty() {
                continue;
            }
            body.push_str(&format!("\n{}\n", kind.label()));
            for n in of_kind {
                let detail = if n.detail.trim().is_empty() { String::new() } else { format!(" ({})", n.detail.trim()) };
                body.push_str(&format!("  - {}{detail}\n", n.title));
            }
        }
        body.push_str(&format!(
            "\nYou get this e-mail because you chose it in JERP (your account menu → Notifications).\n{}\n",
            self.settings.company_name
        ));
        Some((format!("JERP: {} item(s) waiting for you", notices.len()), body))
    }
}

/// The newest [`NOTICES_PER_KIND`] notices of a list, newest first.
fn newest(mut list: Vec<Notice>) -> Vec<Notice> {
    list.sort_by_key(|n| std::cmp::Reverse(n.date.clone()));
    list.truncate(NOTICES_PER_KIND);
    list
}

// ───────────────────────── the daily jobs ─────────────────────────

/// What a company server does by itself once a day, each switched on in
/// the company settings. Backups have their own schedule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobSettings {
    /// When the jobs run each day (`HH:MM`, in the server's time zone).
    pub run_time: String,
    /// Invoice the contracts that are due.
    pub bill_contracts: bool,
    /// On the first day of a month: depreciation up to the month before.
    pub depreciation: bool,
    /// List the invoices due for a payment reminder, for finance (as a
    /// notification); nothing is sent by itself.
    pub dunning_proposals: bool,
    /// Anonymize rejected candidates after the retention period of the
    /// company settings.
    pub purge_candidates: bool,
    /// Suggest purchases and production for what is short (MRP).
    pub mrp: bool,
    /// Plan the preventive maintenance of the next two weeks.
    pub maintenance: bool,
    /// Send the daily e-mail of notifications to whoever chose it.
    pub digests: bool,
    /// Mark quotations whose validity ended as expired.
    pub expire_quotes: bool,
    /// Anonymize contacts and leads untouched for the retention period of
    /// the sales settings (off as long as no period is set).
    pub purge_personal_data: bool,
    /// Post the recurring journal entries that are due and release deferred
    /// revenue (Company settings → Finance).
    pub recurring_entries: bool,
}

impl Default for JobSettings {
    fn default() -> Self {
        JobSettings {
            run_time: "06:00".into(),
            bill_contracts: false,
            depreciation: false,
            dunning_proposals: false,
            purge_candidates: false,
            mrp: false,
            maintenance: false,
            digests: false,
            expire_quotes: false,
            purge_personal_data: false,
            recurring_entries: false,
        }
    }
}

/// One of the daily jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DailyJob {
    BillContracts,
    Depreciation,
    DunningProposals,
    PurgeCandidates,
    Mrp,
    Maintenance,
    Digests,
    ExpireQuotes,
    PurgePersonalData,
    RecurringEntries,
}

impl DailyJob {
    pub const ALL: [DailyJob; 10] = [
        DailyJob::BillContracts,
        DailyJob::Depreciation,
        DailyJob::DunningProposals,
        DailyJob::PurgeCandidates,
        DailyJob::Mrp,
        DailyJob::Maintenance,
        DailyJob::Digests,
        DailyJob::ExpireQuotes,
        DailyJob::PurgePersonalData,
        DailyJob::RecurringEntries,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            DailyJob::BillContracts => "bill_contracts",
            DailyJob::Depreciation => "depreciation",
            DailyJob::DunningProposals => "dunning_proposals",
            DailyJob::PurgeCandidates => "purge_candidates",
            DailyJob::Mrp => "mrp",
            DailyJob::Maintenance => "maintenance",
            DailyJob::Digests => "digests",
            DailyJob::ExpireQuotes => "expire_quotes",
            DailyJob::PurgePersonalData => "purge_personal_data",
            DailyJob::RecurringEntries => "recurring_entries",
        }
    }

    pub fn parse(s: &str) -> Option<DailyJob> {
        DailyJob::ALL.into_iter().find(|j| j.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            DailyJob::BillContracts => "Bill contracts",
            DailyJob::Depreciation => "Depreciation (first day of the month)",
            DailyJob::DunningProposals => "Payment reminder proposals",
            DailyJob::PurgeCandidates => "Anonymize old candidates",
            DailyJob::Mrp => "Material planning (MRP)",
            DailyJob::Maintenance => "Plan preventive maintenance",
            DailyJob::Digests => "Daily notification e-mails",
            DailyJob::ExpireQuotes => "Expire old quotations",
            DailyJob::PurgePersonalData => "Anonymize inactive contacts and leads",
            DailyJob::RecurringEntries => "Recurring journal entries and deferred revenue",
        }
    }

    /// The add-on the job belongs to (`None`: part of every company).
    pub fn addon(self) -> Option<crate::Module> {
        use crate::Module;
        match self {
            DailyJob::Depreciation => Some(Module::Assets),
            DailyJob::PurgeCandidates => Some(Module::Recruiting),
            DailyJob::Mrp | DailyJob::Maintenance => Some(Module::Manufacturing),
            _ => None,
        }
    }

    pub fn enabled(self, s: &JobSettings) -> bool {
        match self {
            DailyJob::BillContracts => s.bill_contracts,
            DailyJob::Depreciation => s.depreciation,
            DailyJob::DunningProposals => s.dunning_proposals,
            DailyJob::PurgeCandidates => s.purge_candidates,
            DailyJob::Mrp => s.mrp,
            DailyJob::Maintenance => s.maintenance,
            DailyJob::Digests => s.digests,
            DailyJob::ExpireQuotes => s.expire_quotes,
            DailyJob::PurgePersonalData => s.purge_personal_data,
            DailyJob::RecurringEntries => s.recurring_entries,
        }
    }

    pub fn set(self, s: &mut JobSettings, on: bool) {
        let slot = match self {
            DailyJob::BillContracts => &mut s.bill_contracts,
            DailyJob::Depreciation => &mut s.depreciation,
            DailyJob::DunningProposals => &mut s.dunning_proposals,
            DailyJob::PurgeCandidates => &mut s.purge_candidates,
            DailyJob::Mrp => &mut s.mrp,
            DailyJob::Maintenance => &mut s.maintenance,
            DailyJob::Digests => &mut s.digests,
            DailyJob::ExpireQuotes => &mut s.expire_quotes,
            DailyJob::PurgePersonalData => &mut s.purge_personal_data,
            DailyJob::RecurringEntries => &mut s.recurring_entries,
        };
        *slot = on;
    }

    /// The command this job runs on `today` (`None`: nothing to run today,
    /// or the job is not a command: reminder proposals and e-mails; or its
    /// add-on is switched off).
    pub fn command(self, db: &Database, today: &str) -> Option<crate::db::Command> {
        self.command_any(db, today).filter(|cmd| cmd.module().is_none_or(|m| db.module_on(m)))
    }

    fn command_any(self, db: &Database, today: &str) -> Option<crate::db::Command> {
        use crate::db::Command;
        match self {
            DailyJob::BillContracts => Some(Command::BillContracts { date: today.to_string() }),
            DailyJob::Depreciation => {
                // On the first day of a month, for the month that just ended.
                if today.get(8..10) != Some("01") {
                    return None;
                }
                Some(Command::RunDepreciation { period: crate::util::period_of(&add_days(today, -1)) })
            }
            DailyJob::PurgeCandidates => {
                let months = db.settings.candidate_retention_months;
                (months > 0).then_some(Command::PurgeCandidates { months })
            }
            DailyJob::Mrp => Some(Command::RunMrp),
            DailyJob::Maintenance => Some(Command::PlanMaintenance { days: 14 }),
            DailyJob::ExpireQuotes => Some(Command::ExpireQuotes { date: today.to_string() }),
            DailyJob::PurgePersonalData => {
                let months = db.settings.sales.personal_data_retention_months;
                (months > 0).then_some(Command::PurgePersonalData { months })
            }
            DailyJob::RecurringEntries => {
                let f = &db.settings.finance;
                let due = f.recurring.iter().any(|r| r.active && !r.next_date.is_empty() && r.next_date.as_str() <= today)
                    || db.invoices.iter().any(|i| i.deferrals.iter().any(|d| d.journal_id.is_none() && format!("{}-01", d.period).as_str() <= today));
                due.then(|| Command::Finance { action: crate::accounting::FinanceAction::RunRecurring { date: today.to_string() } })
            }
            DailyJob::DunningProposals | DailyJob::Digests => None,
        }
    }
}

/// `HH:MM` (24 hours) as hours and minutes.
pub fn parse_clock(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60 && s.trim().len() <= 5).then_some((h, m))
}

// ───────────────────────── sign-in security ─────────────────────────

/// Who has to sign in with a second factor (a code from an authenticator app).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TwoFactorRule {
    /// Everybody may switch it on for their account.
    #[default]
    Optional,
    /// Administrators must use it.
    Admins,
    /// Administrators, managers, finance and HR (whoever sees money or
    /// personal data of others) must use it.
    FinanceAndHr,
    /// Everybody must use it.
    Everyone,
}

impl TwoFactorRule {
    pub const ALL: [TwoFactorRule; 4] = [TwoFactorRule::Optional, TwoFactorRule::Admins, TwoFactorRule::FinanceAndHr, TwoFactorRule::Everyone];

    pub fn as_str(self) -> &'static str {
        match self {
            TwoFactorRule::Optional => "Optional",
            TwoFactorRule::Admins => "Admins",
            TwoFactorRule::FinanceAndHr => "FinanceAndHr",
            TwoFactorRule::Everyone => "Everyone",
        }
    }

    pub fn parse(s: &str) -> Option<TwoFactorRule> {
        TwoFactorRule::ALL.into_iter().find(|r| r.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            TwoFactorRule::Optional => "Optional for everybody",
            TwoFactorRule::Admins => "Required for administrators",
            TwoFactorRule::FinanceAndHr => "Required for administrators, managers, finance and HR",
            TwoFactorRule::Everyone => "Required for everybody",
        }
    }

    /// Must people with this role use two-factor sign-in?
    pub fn applies(self, role: Role) -> bool {
        match self {
            TwoFactorRule::Optional => false,
            TwoFactorRule::Admins => role == Role::Admin,
            TwoFactorRule::FinanceAndHr => matches!(role, Role::Admin | Role::Manager | Role::Accountant | Role::Hr),
            TwoFactorRule::Everyone => true,
        }
    }
}

/// Passwords and sign-in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecuritySettings {
    /// Two-factor sign-in on a company server.
    pub two_factor: TwoFactorRule,
    /// Shortest password (at least 8).
    pub password_min_length: u32,
    /// Passwords need letters and digits, in upper and lower case.
    pub password_mixed: bool,
    /// A password has to be changed after this many days (0: never).
    pub password_max_age_days: u32,
    /// People can ask for a link to choose a new password by e-mail (a
    /// company server with e-mail and `JERP_PUBLIC_URL`).
    pub password_reset_by_email: bool,
    /// How long such a link works.
    pub reset_link_minutes: u32,
}

impl Default for SecuritySettings {
    fn default() -> Self {
        SecuritySettings {
            two_factor: TwoFactorRule::Optional,
            password_min_length: PASSWORD_FLOOR as u32,
            password_mixed: false,
            password_max_age_days: 0,
            password_reset_by_email: false,
            reset_link_minutes: 30,
        }
    }
}

/// No password is shorter, whatever the settings say.
pub const PASSWORD_FLOOR: usize = 8;
/// Longest password a policy may ask for.
const PASSWORD_CEILING: u32 = 128;

impl SecuritySettings {
    /// Does `password` follow the company's rules?
    pub fn check_password(&self, password: &str) -> Result<(), String> {
        let min = (self.password_min_length as usize).clamp(PASSWORD_FLOOR, PASSWORD_CEILING as usize);
        if password.chars().count() < min {
            return Err(format!("Passwords need at least {min} characters"));
        }
        if self.password_mixed {
            let upper = password.chars().any(char::is_uppercase);
            let lower = password.chars().any(char::is_lowercase);
            let digit = password.chars().any(|c| c.is_ascii_digit());
            if !(upper && lower && digit) {
                return Err("Passwords need upper and lower case letters and a digit".into());
            }
        }
        Ok(())
    }
}

impl Database {
    /// Has `user`'s password grown older than the company allows? A
    /// password without a date (set before JERP noted it) counts as new.
    pub fn password_expired(&self, user: &User, today: &str) -> bool {
        let days = self.settings.security.password_max_age_days;
        days > 0 && !user.password_set_on.is_empty() && add_days(&user.password_set_on, days as i64).as_str() <= today
    }

    /// Must `user` sign in with a second factor?
    pub fn needs_two_factor(&self, user: &User) -> bool {
        self.settings.security.two_factor.applies(user.role)
    }
}

/// Check the automation and security parts of new company settings.
pub(crate) fn check_settings(s: &Settings) -> Result<(), String> {
    if parse_clock(&s.jobs.run_time).is_none() {
        return Err("The time of the daily jobs must look like 06:00".into());
    }
    let sec = &s.security;
    if (sec.password_min_length as usize) < PASSWORD_FLOOR || sec.password_min_length > PASSWORD_CEILING {
        return Err(format!("The shortest password must have between {PASSWORD_FLOOR} and {PASSWORD_CEILING} characters"));
    }
    if !(5..=24 * 60).contains(&sec.reset_link_minutes) {
        return Err("A password link must work between 5 minutes and 24 hours".into());
    }
    if sec.password_max_age_days > 3650 {
        return Err("Passwords cannot be kept for more than 10 years".into());
    }
    if s.browser_documents_mb > 100_000 {
        return Err("Documents in the browser can take at most 100000 MB".into());
    }
    for t in &s.mail.templates {
        if t.subject.contains(['\r', '\n']) || t.subject.chars().count() > MAIL_SUBJECT_MAX {
            return Err(format!("The subject of the {} e-mail must be one line of at most {MAIL_SUBJECT_MAX} characters", t.doc.label().to_lowercase()));
        }
        if t.body.len() > MAIL_BODY_MAX {
            return Err(format!("The text of the {} e-mail is too long", t.doc.label().to_lowercase()));
        }
    }
    if !s.mail.reply_address.trim().is_empty() && mail_addresses(&s.mail.reply_address)?.len() != 1 {
        return Err("Answers can go to one address only".into());
    }
    Ok(())
}

// ───────────────────────── history of changes ─────────────────────────

/// A field that a save changed, as text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldChange {
    pub field: String,
    pub old: String,
    pub new: String,
}

/// Longest value kept in a change.
const CHANGE_TEXT: usize = 200;
/// Shown instead of a value the reader may not see.
pub const HIDDEN_VALUE: &str = "(hidden)";

/// A value of a record as short text.
fn change_text(v: &Value) -> String {
    let text = match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "yes" } else { "no" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) if a.is_empty() => String::new(),
        Value::Array(a) => {
            let json = v.to_string();
            if json.chars().count() <= CHANGE_TEXT { json } else { format!("{} line(s)", a.len()) }
        }
        Value::Object(_) => v.to_string(),
    };
    if text.chars().count() > CHANGE_TEXT {
        format!("{}…", text.chars().take(CHANGE_TEXT).collect::<String>())
    } else {
        text
    }
}

/// The fields that differ between two versions of a record (never the id
/// or anything about passwords).
pub fn field_changes(old: &Value, new: &Value) -> Vec<FieldChange> {
    let (Some(o), Some(n)) = (old.as_object(), new.as_object()) else { return Vec::new() };
    let mut keys: Vec<&String> = o.keys().chain(n.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut out: Vec<FieldChange> = keys
        .into_iter()
        .filter(|k| !matches!(k.as_str(), "id" | "password_hash" | "salt" | "custom"))
        .filter_map(|k| {
            let (a, b) = (o.get(k).unwrap_or(&Value::Null), n.get(k).unwrap_or(&Value::Null));
            let (a, b) = (change_text(a), change_text(b));
            (a != b).then(|| FieldChange { field: k.clone(), old: a, new: b })
        })
        .collect();
    // Fields of your own one by one, as `custom.<key>`.
    let none = serde_json::Map::new();
    let (oc, nc) = (o.get("custom").and_then(Value::as_object).unwrap_or(&none), n.get("custom").and_then(Value::as_object).unwrap_or(&none));
    let mut custom: Vec<&String> = oc.keys().chain(nc.keys()).collect();
    custom.sort();
    custom.dedup();
    out.extend(custom.into_iter().filter_map(|k| {
        let (a, b) = (change_text(oc.get(k).unwrap_or(&Value::Null)), change_text(nc.get(k).unwrap_or(&Value::Null)));
        (a != b).then(|| FieldChange { field: format!("{}{k}", crate::custom_fields::CHANGE_PREFIX), old: a, new: b })
    }));
    out
}

/// Shown instead of a personal value that anonymization removed.
pub const ANONYMIZED_VALUE: &str = "(anonymized)";

/// Personal data to take out of the audit log when a person is anonymized.
/// The entries stay (who did what, when, to which record); in those about
/// record `entity` #`entity_id` the old and new values of `fields` become
/// [`ANONYMIZED_VALUE`], and everywhere the person's `values` (their name,
/// e-mail, ...) are replaced where they appear in a message or a value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuditScrub {
    pub entity: String,
    pub entity_id: Id,
    pub fields: Vec<String>,
    pub values: Vec<String>,
}

impl AuditScrub {
    /// The fields of record `kind` #`id` that changed from `before` to
    /// `after` (what anonymization removed), with their old texts as values
    /// to replace elsewhere, plus `extra` values (the full name).
    pub fn of_change(kind: EntityKind, id: Id, before: &Value, after: &Value, extra: &[String]) -> AuditScrub {
        let changed = field_changes(before, after);
        let skip = |f: &str| matches!(f, "anonymized" | "anonymized_on" | "email_opt_out");
        // Names alone ("Anna") would hit other people: only the full name goes.
        let values = changed
            .iter()
            .filter(|c| !skip(c.field.as_str()) && !matches!(c.field.as_str(), "first_name" | "last_name"))
            .filter(|c| before.get(&c.field).is_some_and(Value::is_string))
            .map(|c| c.old.clone())
            .chain(extra.iter().cloned());
        let mut scrub = AuditScrub::fields(kind, id, changed.iter().map(|c| c.field.as_str()).filter(|f| !skip(f)));
        scrub.add_values(values);
        scrub
    }

    /// Only the values of `fields` in the entries about one record.
    pub fn fields<'a>(kind: EntityKind, id: Id, fields: impl IntoIterator<Item = &'a str>) -> AuditScrub {
        AuditScrub { entity: kind.to_string(), entity_id: id, fields: fields.into_iter().map(str::to_string).collect(), values: Vec::new() }
    }

    /// Texts to replace everywhere: at least 3 characters, not a number,
    /// longest first (a full name before a part of it).
    fn add_values(&mut self, values: impl IntoIterator<Item = String>) {
        for v in values {
            let v = v.trim().trim_end_matches('…').to_string();
            if v.chars().count() >= 3 && v.parse::<f64>().is_err() && v != ANONYMIZED_VALUE && !self.values.contains(&v) {
                self.values.push(v);
            }
        }
        self.values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.values.is_empty()
    }

    fn about(&self, e: &AuditEntry) -> bool {
        e.entity == self.entity && e.entity_id == Some(self.entity_id)
    }

    fn replaced(&self, text: &str) -> Option<String> {
        let mut out: Option<String> = None;
        for v in &self.values {
            let cur = out.as_deref().unwrap_or(text);
            if cur.contains(v.as_str()) {
                out = Some(cur.replace(v.as_str(), ANONYMIZED_VALUE));
            }
        }
        out
    }

    /// Would [`AuditScrub::apply`] change this entry?
    pub fn touches(&self, e: &AuditEntry) -> bool {
        let about = self.about(e);
        let hit = |t: &str| self.values.iter().any(|v| t.contains(v.as_str()));
        hit(&e.details)
            || e.changes.iter().any(|c| {
                let field = about && self.fields.contains(&c.field);
                [c.old.as_str(), c.new.as_str()].into_iter().any(|t| !t.is_empty() && t != ANONYMIZED_VALUE && (field || hit(t)))
            })
    }

    /// Take the personal data out of one entry; whether it changed.
    pub fn apply(&self, e: &mut AuditEntry) -> bool {
        let about = self.about(e);
        let mut changed = false;
        if let Some(d) = self.replaced(&e.details) {
            e.details = d;
            changed = true;
        }
        for c in &mut e.changes {
            let field = about && self.fields.contains(&c.field);
            for t in [&mut c.old, &mut c.new] {
                if t.is_empty() || t.as_str() == ANONYMIZED_VALUE {
                    continue;
                }
                let new = if field { Some(ANONYMIZED_VALUE.to_string()) } else { self.replaced(t.as_str()) };
                if let Some(new) = new {
                    *t = new;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Texts at least one of which a stored entry (as JSON) that this scrub
    /// changes contains: a store looks for them in the entries it no longer
    /// keeps in memory, then applies the scrub to those.
    pub fn needles(&self) -> Vec<String> {
        let json = |s: &str| {
            let quoted = serde_json::to_string(s).unwrap_or_default();
            quoted[1..quoted.len() - 1].to_string()
        };
        let mut out = Vec::new();
        if !self.fields.is_empty() {
            out.push(format!("\"entity\":\"{}\",\"entity_id\":{},", json(&self.entity), self.entity_id));
        }
        out.extend(self.values.iter().map(|v| json(v)).filter(|v| !v.is_empty()));
        out
    }
}

impl Database {
    /// Take personal data out of the audit log (see [`AuditScrub`]). The
    /// entries as they were are kept until the command is done, so a failed
    /// command puts them back; the store rewrites the changed ones.
    pub(crate) fn scrub_audit(&mut self, scrub: AuditScrub) {
        if scrub.is_empty() {
            return;
        }
        for e in self.audit_log.iter_mut().filter(|e| scrub.touches(e)) {
            let original = e.clone();
            if scrub.apply(e) && !self.audit_unscrubbed.iter().any(|o| o.id == original.id) {
                self.audit_unscrubbed.push(original);
            }
        }
        self.audit_scrubs.push(scrub);
    }

    /// Put back the entries [`Database::scrub_audit`] changed (a command
    /// that failed or was taken back).
    pub(crate) fn unscrub_audit(&mut self) {
        for original in std::mem::take(&mut self.audit_unscrubbed) {
            if let Some(e) = self.audit_log.iter_mut().find(|e| e.id == original.id) {
                *e = original;
            }
        }
        self.audit_scrubs.clear();
    }

    /// The anonymizations of the last command, for the store: the ids of the
    /// entries in memory that changed, and what to look for in older ones.
    pub fn audit_scrubs(&self) -> (Vec<Id>, &[AuditScrub]) {
        (self.audit_unscrubbed.iter().map(|e| e.id).collect(), &self.audit_scrubs)
    }
}

impl Database {
    /// The history of one record from `log` (a part of the audit log), newest
    /// first, as `user` may see it: nothing about records of a kind their
    /// role does not get (but their own through self-service), and fields
    /// they may not see shown as [`HIDDEN_VALUE`] (salaries without payroll
    /// access, private details).
    pub fn history_for(&self, user: &User, kind: EntityKind, id: Id, log: &[AuditEntry]) -> Vec<AuditEntry> {
        if !self.may_open_record(user, kind, id) {
            return Vec::new();
        }
        if kind == EntityKind::ExpenseClaim && self.get::<ExpenseClaim>(id).is_some_and(|c| !self.may_see_expense(user, c)) {
            return Vec::new();
        }
        let name = kind.as_str();
        let mut hidden = self.hidden_fields(user, kind, Some(id));
        // A colleague's time off shows as Absent: its history keeps the type back too.
        if kind == EntityKind::LeaveRequest && self.leave_kind_hidden(user, id) {
            hidden.push("kind");
        }
        let mut out: Vec<AuditEntry> = log
            .iter()
            .filter(|a| a.entity == name && a.entity_id == Some(id))
            .cloned()
            .map(|mut a| {
                // A field of your own they may not see is left out: its name says what it is.
                a.changes.retain(|c| !self.hides_custom_change(user.role, kind, &c.field));
                for c in a.changes.iter_mut().filter(|c| hidden.contains(&c.field.as_str())) {
                    c.old = HIDDEN_VALUE.into();
                    c.new = HIDDEN_VALUE.into();
                }
                a
            })
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.id));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn changes_name_the_fields_with_old_and_new_values() {
        let old = json!({"id": 1, "name": "Acme", "credit_limit": 1000.0, "notes": "", "password_hash": "x"});
        let new = json!({"id": 1, "name": "Acme GmbH", "credit_limit": 1000.0, "notes": "VIP", "password_hash": "y"});
        let c = field_changes(&old, &new);
        assert_eq!(c.len(), 2, "{c:?}");
        assert_eq!(c[0], FieldChange { field: "name".into(), old: "Acme".into(), new: "Acme GmbH".into() });
        assert_eq!(c[1].field, "notes");
        let long = json!({"lines": (0..100).map(|i| json!({"qty": i})).collect::<Vec<_>>()});
        assert_eq!(field_changes(&json!({"lines": []}), &long)[0].new, "100 line(s)");
    }

    #[test]
    fn addresses_are_checked_and_cannot_add_headers() {
        assert_eq!(mail_addresses("a@b.com; c@d.org").unwrap().len(), 2);
        assert!(mail_addresses("a@b.com\r\nBcc: x@y.com").is_err());
        assert!(mail_addresses("not an address").is_err());
        assert!(mail_addresses("").unwrap().is_empty());
    }

    #[test]
    fn password_rules() {
        let mut s = SecuritySettings::default();
        assert!(s.check_password("short").is_err());
        assert!(s.check_password("longenough").is_ok());
        s.password_mixed = true;
        assert!(s.check_password("longenough").is_err());
        assert!(s.check_password("Longenough1").is_ok());
        s.password_min_length = 12;
        assert!(s.check_password("Longenough1").is_err());
    }

    #[test]
    fn two_factor_rules_and_clock() {
        assert!(!TwoFactorRule::Optional.applies(Role::Admin));
        assert!(TwoFactorRule::Admins.applies(Role::Admin) && !TwoFactorRule::Admins.applies(Role::Hr));
        assert!(TwoFactorRule::FinanceAndHr.applies(Role::Accountant) && !TwoFactorRule::FinanceAndHr.applies(Role::Sales));
        assert_eq!(parse_clock("06:30"), Some((6, 30)));
        assert_eq!(parse_clock("24:00"), None);
        assert_eq!(parse_clock("6"), None);
    }
}
