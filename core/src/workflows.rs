//! Workflow rules of your own: "when … if … then …", set up by
//! administrators without code (Company settings → Workflow rules).
//!
//! * A [`WorkflowRule`] names the kind of record it watches, its trigger (a
//!   record created or changed, a field or the status changed to a value, a
//!   date that is near or has passed), its conditions (all or any of: field,
//!   comparison, value) and its actions (notify, create a to-do, set a plain
//!   field, send an e-mail, add a comment).
//! * Rules run in the engine right after a command succeeded, inside the same
//!   command: taken back with it, saved with it. They see the records the
//!   command created or changed (each once), run as the system with an audit
//!   entry naming the rule, and never trigger other rules. A rule that fails
//!   is taken back on its own and noted in the rule log; the user's command
//!   is never refused because of a rule.
//! * Date triggers are checked by [`Command::RunDateRules`](crate::db::Command):
//!   the daily job of a company server, "Run date rules now" of an
//!   administrator, and the desktop edition when it starts on a new day. A
//!   record is acted on once per rule and date.
//! * Every change of a rule raises its version, which the rule log shows.
//!   The log keeps the newest [`LOG_KEPT`] entries.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::automation::{mail_addresses, Notice, NoticeKind, MAIL_BODY_MAX, MAIL_SUBJECT_MAX};
use crate::custom_fields::{CustomType, CHANGE_PREFIX};
use crate::db::{Ctx, Database, Outcome, AUDIT_KEPT};
use crate::model::*;
use crate::records::{with_type, Record};
use crate::schema::{meta, schema, FieldKind};
use crate::table::{Journal, View};
use crate::util::{add_days, canonical_date, days_between, parse_date};

/// Who the actions of rules are done by (in the audit log and on comments).
pub const RULE_USER: &str = "system";
/// Most rules of a company.
pub const MAX_RULES: usize = 100;
/// Most conditions and actions of one rule.
pub const MAX_CONDITIONS: usize = 20;
pub const MAX_ACTIONS: usize = 10;
/// The rule log keeps this many entries (the newest).
pub const LOG_KEPT: usize = 200;
/// Notices of rules are shown this many days, at most this many kept.
const NOTICE_DAYS: i64 = 30;
const NOTICES_KEPT: usize = 300;
/// Most records one rule acts on in one command (a large import, the daily
/// check of dates); the others are named in the log.
pub const MAX_RECORDS_PER_RULE: usize = 200;
/// A date that has passed is still acted on this many days late (the server
/// was off on the day).
const DATE_GRACE_DAYS: i64 = 7;
/// Most people one action reaches.
const MAX_RECIPIENTS: usize = 50;
const MAX_NAME: usize = 100;
const MAX_VALUE: usize = 200;
const MAX_TEXT: usize = 2000;
/// Longest date distance of a date trigger or to-do (10 years).
const MAX_DAYS: u32 = 3650;

/// Fields a rule never reads or writes: pay, bank details and secrets.
const PRIVATE_FIELDS: [&str; 14] = [
    "salary",
    "iban",
    "bank_code",
    "password_hash",
    "salt",
    "birth_date",
    "extra_allowance",
    "tax_credit",
    "opening_gross",
    "opening_taxable",
    "opening_tax",
    "opening_year",
    "mandate_iban",
    "emergency_contact",
];

/// Fields that change through their own commands (or are given by JERP),
/// never set by a rule.
const NEVER_SET: [&str; 14] = [
    "id",
    "status",
    "stage",
    "number",
    "currency",
    "exchange_rate",
    "tax_position",
    "tax_code",
    "tax_rate",
    "payment_term",
    "payment_terms_days",
    "version",
    "anonymized",
    "anonymized_on",
];

/// Kinds of record whose fields no rule sets: the books, payroll, users,
/// the stock ledger and what records hang on.
const NO_SET_KINDS: [EntityKind; 14] = [
    EntityKind::User,
    EntityKind::Account,
    EntityKind::JournalEntry,
    EntityKind::Payment,
    EntityKind::BankTransaction,
    EntityKind::Budget,
    EntityKind::Payslip,
    EntityKind::PayrollRules,
    EntityKind::PayItem,
    EntityKind::StockMove,
    EntityKind::Employment,
    EntityKind::Comment,
    EntityKind::Attachment,
    EntityKind::Asset,
];

/// Documents with lines: rules can read their total and net total.
const DOC_KINDS: [EntityKind; 4] = [EntityKind::SalesOrder, EntityKind::PurchaseOrder, EntityKind::Invoice, EntityKind::Bill];

// ───────────────────────────── definitions ─────────────────────────────

/// When a rule runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum RuleTrigger {
    /// A record is created.
    #[default]
    Created,
    /// A record is changed (not when it is created).
    Changed,
    /// A field changes (to `value`; empty: to anything).
    FieldChanged,
    /// The status (or stage) changes to `value`.
    StatusChanged,
    /// A date field is `days` days away or less (checked once a day).
    DateAhead,
    /// A date field passed `days` days ago (checked once a day).
    DatePast,
}

impl RuleTrigger {
    pub const ALL: [RuleTrigger; 6] =
        [RuleTrigger::Created, RuleTrigger::Changed, RuleTrigger::FieldChanged, RuleTrigger::StatusChanged, RuleTrigger::DateAhead, RuleTrigger::DatePast];

    pub fn as_str(self) -> &'static str {
        match self {
            RuleTrigger::Created => "Created",
            RuleTrigger::Changed => "Changed",
            RuleTrigger::FieldChanged => "FieldChanged",
            RuleTrigger::StatusChanged => "StatusChanged",
            RuleTrigger::DateAhead => "DateAhead",
            RuleTrigger::DatePast => "DatePast",
        }
    }

    pub fn parse(s: &str) -> Option<RuleTrigger> {
        RuleTrigger::ALL.into_iter().find(|t| t.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            RuleTrigger::Created => "is created",
            RuleTrigger::Changed => "is changed",
            RuleTrigger::FieldChanged => "has a field changed",
            RuleTrigger::StatusChanged => "has its status changed to",
            RuleTrigger::DateAhead => "has a date coming up (days before)",
            RuleTrigger::DatePast => "has a date passed (days after)",
        }
    }

    /// Checked once a day rather than after a command.
    pub fn is_date(self) -> bool {
        matches!(self, RuleTrigger::DateAhead | RuleTrigger::DatePast)
    }
}

/// How a condition compares a field with its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ConditionOp {
    #[default]
    Equals,
    NotEquals,
    Above,
    Below,
    Contains,
    IsEmpty,
    IsNotEmpty,
}

impl ConditionOp {
    pub const ALL: [ConditionOp; 7] =
        [ConditionOp::Equals, ConditionOp::NotEquals, ConditionOp::Above, ConditionOp::Below, ConditionOp::Contains, ConditionOp::IsEmpty, ConditionOp::IsNotEmpty];

    pub fn as_str(self) -> &'static str {
        match self {
            ConditionOp::Equals => "Equals",
            ConditionOp::NotEquals => "NotEquals",
            ConditionOp::Above => "Above",
            ConditionOp::Below => "Below",
            ConditionOp::Contains => "Contains",
            ConditionOp::IsEmpty => "IsEmpty",
            ConditionOp::IsNotEmpty => "IsNotEmpty",
        }
    }

    pub fn parse(s: &str) -> Option<ConditionOp> {
        ConditionOp::ALL.into_iter().find(|o| o.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            ConditionOp::Equals => "=",
            ConditionOp::NotEquals => "≠",
            ConditionOp::Above => ">",
            ConditionOp::Below => "<",
            ConditionOp::Contains => "contains",
            ConditionOp::IsEmpty => "is empty",
            ConditionOp::IsNotEmpty => "is not empty",
        }
    }

    /// Compares with a value (the two "empty" tests do not).
    pub fn has_value(self) -> bool {
        !matches!(self, ConditionOp::IsEmpty | ConditionOp::IsNotEmpty)
    }
}

/// One condition: `field` `op` `value`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleCondition {
    /// A field of the record (`custom.<key>` for fields of your own,
    /// `<link>.<field>` for a field of a linked record, `total`, `net` and
    /// `partner_abroad` as calculated).
    pub field: String,
    pub op: ConditionOp,
    /// As typed: amounts in the company's currency, dates as `YYYY-MM-DD`,
    /// yes / no, a choice, or the id of a linked record.
    pub value: String,
}

/// What an action does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ActionKind {
    /// A notification (the bell, and the daily e-mail of whoever chose it).
    #[default]
    Notify,
    /// A to-do (an activity), due `days` after the rule ran.
    CreateTodo,
    /// A plain field of the record gets a value.
    SetField,
    /// An e-mail (sent by a company server).
    SendEmail,
    /// A comment on the record.
    AddComment,
}

impl ActionKind {
    pub const ALL: [ActionKind; 5] = [ActionKind::Notify, ActionKind::CreateTodo, ActionKind::SetField, ActionKind::SendEmail, ActionKind::AddComment];

    pub fn as_str(self) -> &'static str {
        match self {
            ActionKind::Notify => "Notify",
            ActionKind::CreateTodo => "CreateTodo",
            ActionKind::SetField => "SetField",
            ActionKind::SendEmail => "SendEmail",
            ActionKind::AddComment => "AddComment",
        }
    }

    pub fn parse(s: &str) -> Option<ActionKind> {
        ActionKind::ALL.into_iter().find(|a| a.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            ActionKind::Notify => "Notify",
            ActionKind::CreateTodo => "Create a to-do",
            ActionKind::SetField => "Set a field",
            ActionKind::SendEmail => "Send an e-mail",
            ActionKind::AddComment => "Add a comment",
        }
    }

    /// Goes to someone.
    pub fn has_recipient(self) -> bool {
        matches!(self, ActionKind::Notify | ActionKind::CreateTodo | ActionKind::SendEmail)
    }
}

/// Who an action goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Recipient {
    /// The record's owner: its salesperson or owner, whoever asked for it,
    /// the employee it is about, or the owner of its customer.
    #[default]
    Owner,
    /// One user (`user`).
    User,
    /// Every active user with a role (`role`).
    Role,
    /// The record's contact person, customer, vendor or candidate (e-mail only).
    Contact,
}

impl Recipient {
    pub const ALL: [Recipient; 4] = [Recipient::Owner, Recipient::User, Recipient::Role, Recipient::Contact];

    pub fn as_str(self) -> &'static str {
        match self {
            Recipient::Owner => "Owner",
            Recipient::User => "User",
            Recipient::Role => "Role",
            Recipient::Contact => "Contact",
        }
    }

    pub fn parse(s: &str) -> Option<Recipient> {
        Recipient::ALL.into_iter().find(|r| r.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Recipient::Owner => "The record's owner",
            Recipient::User => "A user",
            Recipient::Role => "Everyone with a role",
            Recipient::Contact => "The record's contact (e-mail)",
        }
    }

    /// Can `action` go to it?
    pub fn fits(self, action: ActionKind) -> bool {
        match action {
            ActionKind::SendEmail => true,
            ActionKind::Notify | ActionKind::CreateTodo => self != Recipient::Contact,
            ActionKind::SetField | ActionKind::AddComment => true,
        }
    }
}

/// One action of a rule. Which fields count depends on `action`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleAction {
    pub action: ActionKind,
    /// Notify, to-do, e-mail: who.
    pub recipient: Recipient,
    /// [`Recipient::User`]: the user's id.
    pub user: Id,
    /// [`Recipient::Role`]: the role.
    pub role: Role,
    /// Set a field: which, and the value as typed (`today` or `today+7` for dates).
    pub field: String,
    pub value: String,
    /// The title of a notice or to-do, the subject of an e-mail (empty:
    /// the rule's name). `{field}` puts in a field of the record, `{record}`
    /// its name.
    pub subject: String,
    /// The text of a notice, e-mail or comment, with the same placeholders.
    pub text: String,
    /// To-do: due this many days after the rule ran.
    pub days: u32,
}

/// A workflow rule of the company (see the module documentation).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkflowRule {
    /// Given when it is first saved; never changes.
    pub id: u32,
    /// Raised by every saved change (shown in the rule log).
    pub version: u32,
    pub name: String,
    pub active: bool,
    /// The kind of record it watches.
    pub kind: EntityKind,
    pub trigger: RuleTrigger,
    /// The field of a field or date trigger.
    pub field: String,
    /// The value a field or the status changes to.
    pub value: String,
    /// Date triggers: how many days before or after the date.
    pub days: u32,
    /// The conditions: any of them instead of all.
    pub any: bool,
    pub conditions: Vec<RuleCondition>,
    pub actions: Vec<RuleAction>,
}

/// What a rule did (or why it could not), newest last.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleLogEntry {
    pub seq: u64,
    /// `YYYY-MM-DDTHH:MM:SS`.
    pub when: String,
    pub rule: u32,
    pub rule_name: String,
    pub version: u32,
    pub record_kind: Option<EntityKind>,
    pub record: Id,
    /// The record's name.
    pub title: String,
    pub ok: bool,
    pub message: String,
}

/// A notification of a rule for some users.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleNotice {
    pub seq: u64,
    pub users: Vec<Id>,
    pub title: String,
    pub detail: String,
    /// `YYYY-MM-DD`.
    pub day: String,
    pub record_kind: Option<EntityKind>,
    pub record: Id,
    pub rule: u32,
}

/// A record a date rule acted on, for the date it had: not again until the
/// date changes. Kept while the rule could still act on it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DateMark {
    pub rule: u32,
    pub record: Id,
    pub day: String,
    pub keep_till: String,
}

/// The workflow rules of the company (in the settings, edited by
/// administrators). What the rules did is kept apart: [`WorkflowState`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkflowSettings {
    pub rules: Vec<WorkflowRule>,
    /// The last number given to a rule.
    pub last_rule: u32,
}

/// What the workflow rules did, kept by the engine on its own
/// ([`Database::workflow_state`], stored apart from the settings): running a
/// rule does not save the settings again, and an administrator's save of the
/// settings never meets the rules' own writes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkflowState {
    pub log: Vec<RuleLogEntry>,
    pub notices: Vec<RuleNotice>,
    pub fired: Vec<DateMark>,
    /// The last day the date rules were checked (`YYYY-MM-DD`).
    pub dates_checked: String,
    /// The last number given to a log entry or notice.
    pub seq: u64,
}

/// The parts of [`WorkflowState`] that older data kept in the settings.
const STATE_KEYS: [&str; 5] = ["log", "notices", "fired", "dates_checked", "seq"];

/// Older data (a data file, a backup, a stored settings row) kept what the
/// rules did in the settings (`settings.workflows`): moved over to
/// `workflow_state` when it is read, unless that is there already.
pub(crate) fn lift_state(v: &mut Value) {
    let Some(obj) = v.as_object_mut() else { return };
    let Some(old) = obj.get_mut("settings").and_then(|s| s.get_mut("workflows")).and_then(Value::as_object_mut) else { return };
    let moved: serde_json::Map<String, Value> = STATE_KEYS.iter().filter_map(|k| old.remove(*k).map(|x| (k.to_string(), x))).collect();
    if moved.is_empty() || obj.get("workflow_state").is_some_and(|s| !s.is_null()) {
        return;
    }
    obj.insert("workflow_state".into(), Value::Object(moved));
}

/// An e-mail a rule wrote, for a company server to send.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RuleMail {
    pub to: String,
    pub subject: String,
    pub body: String,
    /// What it is about, e.g. `Sales order SO-00012` (for the console).
    pub record: String,
}

/// What a test of a rule on one record found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RuleTest {
    /// The conditions hold (and a date trigger is due), so the actions would run.
    pub would_run: bool,
    pub lines: Vec<String>,
}

/// A field a rule can read (and perhaps set).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RuleField {
    pub key: String,
    pub label: String,
    /// The values it can have, when it is a choice.
    pub choices: Vec<String>,
    /// Its value is the id of a record of this kind.
    pub link: Option<EntityKind>,
    pub date: bool,
    pub money: bool,
    /// A rule may set it.
    pub settable: bool,
    /// Read through a linked record, or calculated: not for field triggers.
    pub derived: bool,
}

// ───────────────────────────── fields ─────────────────────────────

/// A role of the company's own people (not a portal account of a customer
/// or vendor, which opens no module).
fn staff(role: Role) -> bool {
    role.can(Module::Dashboard)
}

/// The kinds of record rules can watch.
pub fn rule_kinds() -> Vec<EntityKind> {
    crate::store::kinds().filter(|k| !matches!(k, EntityKind::User | EntityKind::Attachment)).collect()
}

/// The status field of `kind` (`status` or `stage`), if it has one.
pub fn status_field(kind: EntityKind) -> Option<&'static str> {
    let fields = schema(kind);
    ["status", "stage"].into_iter().find(|k| fields.iter().any(|f| f.key == *k))
}

/// The statuses (or stages) a record of `kind` can have, as stored: what a
/// status trigger can wait for. Empty: it has no status.
pub fn statuses_of(kind: EntityKind) -> Vec<&'static str> {
    use EntityKind as E;
    let all: &'static [&'static str] = match kind {
        E::SalesOrder => OrderStatus::ALL,
        E::PurchaseOrder => PoStatus::ALL,
        E::Transfer => TransferStatus::ALL,
        E::Delivery | E::Receipt => ShipStatus::ALL,
        E::StockCount => CountStatus::ALL,
        E::WorkOrder | E::MaintenanceOrder => WoStatus::ALL,
        E::JournalEntry => DocStatus::ALL,
        E::Invoice | E::Bill => InvoiceStatus::ALL,
        E::LeaveRequest | E::ExpenseClaim | E::TimeEntry => Approval::ALL,
        E::Offer => OfferStatus::ALL,
        E::BankTransaction => BankStatus::ALL,
        E::ReturnOrder => ReturnStatus::ALL,
        E::Contract => ContractStatus::ALL,
        E::Requisition => ReqStatus::ALL,
        E::Rfq => RfqStatus::ALL,
        E::VendorQuote => QuoteStatus::ALL,
        E::Inspection => InspectionStatus::ALL,
        // Its form offers fewer (a lead is converted by its own button).
        E::Lead => LeadStatus::ALL,
        _ => {
            let Some(key) = status_field(kind) else { return Vec::new() };
            return schema(kind)
                .into_iter()
                .find(|f| f.key == key)
                .map(|f| match f.kind {
                    FieldKind::Select(options) => options.to_vec(),
                    _ => Vec::new(),
                })
                .unwrap_or_default();
        }
    };
    all.to_vec()
}

fn settable_schema(kind: EntityKind, key: &str, fk: &FieldKind) -> bool {
    !NO_SET_KINDS.contains(&kind)
        && !NEVER_SET.contains(&key)
        && !PRIVATE_FIELDS.contains(&key)
        && matches!(
            fk,
            FieldKind::Text
                | FieldKind::TextArea
                | FieldKind::Email
                | FieldKind::Phone
                | FieldKind::Url
                | FieldKind::Integer
                | FieldKind::Number
                | FieldKind::Percent
                | FieldKind::Date
                | FieldKind::Bool
                | FieldKind::Select(_)
                | FieldKind::Ref(EntityKind::User)
        )
}

/// The fields of `kind` itself and its fields of your own.
fn own_fields(settings: &Settings, kind: EntityKind) -> Vec<RuleField> {
    let mut out: Vec<RuleField> = schema(kind)
        .into_iter()
        .filter(|f| !matches!(f.kind, FieldKind::Lines(_) | FieldKind::Computed) && !PRIVATE_FIELDS.contains(&f.key))
        .map(|f| RuleField {
            key: f.key.to_string(),
            label: f.label.to_string(),
            choices: match &f.kind {
                FieldKind::Select(options) => options.iter().map(|o| o.to_string()).collect(),
                FieldKind::Bool => vec!["yes".into(), "no".into()],
                _ => Vec::new(),
            },
            link: match f.kind {
                FieldKind::Ref(k) => Some(k),
                _ => None,
            },
            date: f.kind == FieldKind::Date,
            money: f.kind == FieldKind::Money,
            settable: settable_schema(kind, f.key, &f.kind),
            derived: false,
        })
        .collect();
    out.extend(settings.custom_fields_of(kind).filter(|f| !f.archived).map(|f| RuleField {
        key: f.change_name(),
        label: f.label.clone(),
        choices: match f.field_type {
            CustomType::YesNo => vec!["yes".into(), "no".into()],
            _ => f.options.clone(),
        },
        link: if f.field_type == CustomType::Link { f.link } else { None },
        date: f.field_type == CustomType::Date,
        money: f.field_type == CustomType::Money,
        settable: !NO_SET_KINDS.contains(&kind)
            && matches!(f.field_type, CustomType::Text | CustomType::LongText | CustomType::Number | CustomType::Date | CustomType::YesNo | CustomType::Choice),
        derived: false,
    }));
    out
}

/// Every field a rule can read of a record of `kind`: its own, its fields of
/// your own, the total and net total of documents (in the company's
/// currency), whether its customer or vendor is abroad, and the fields of
/// the records it links to (one step: `customer_id.country`).
pub fn rule_fields(settings: &Settings, kind: EntityKind) -> Vec<RuleField> {
    let own = own_fields(settings, kind);
    let mut out = own.clone();
    let derived = |key: &str, label: &str, money: bool, choices: Vec<String>| RuleField {
        key: key.into(),
        label: label.into(),
        choices,
        money,
        derived: true,
        ..Default::default()
    };
    if DOC_KINDS.contains(&kind) {
        out.push(derived("total", "Total (company currency)", true, Vec::new()));
        out.push(derived("net", "Net total (company currency)", true, Vec::new()));
    }
    if own.iter().any(|f| f.key == "customer_id" || f.key == "vendor_id") {
        out.push(derived("partner_abroad", "Customer or vendor abroad", false, vec!["yes".into(), "no".into()]));
    }
    for link in own.iter().filter(|f| !f.key.starts_with(CHANGE_PREFIX)) {
        let Some(target) = link.link else { continue };
        let subs = own_fields(settings, target);
        let users_say = ["username", "full_name", "email", "role"];
        for sub in subs.into_iter().filter(|s| target != EntityKind::User || users_say.contains(&s.key.as_str())) {
            out.push(RuleField {
                key: format!("{}.{}", link.key, sub.key),
                label: format!("{} → {}", link.label, sub.label),
                settable: false,
                derived: true,
                ..sub
            });
        }
    }
    out
}

/// The label of a field of `kind` as rules show it.
pub fn field_label(settings: &Settings, kind: EntityKind, key: &str) -> String {
    rule_fields(settings, kind).into_iter().find(|f| f.key == key).map(|f| f.label).unwrap_or_else(|| key.to_string())
}

/// The kind of record a schema field of `kind` links to.
fn link_kind(kind: EntityKind, field: &str) -> Option<EntityKind> {
    schema(kind).into_iter().find(|f| f.key == field).and_then(|f| match f.kind {
        FieldKind::Ref(k) => Some(k),
        _ => None,
    })
}

fn is_money(kind: EntityKind, field: &str) -> bool {
    schema(kind).iter().any(|f| f.key == field && f.kind == FieldKind::Money)
}

/// An amount of a record (as JSON) in the company's currency: at the
/// record's own rate when it has one, else at the rate of its date.
fn in_company(db: &Database, v: &Value, amount: f64) -> f64 {
    let currency = v.get("currency").and_then(Value::as_str).unwrap_or("");
    if !db.is_foreign(currency) {
        return amount;
    }
    let rate = v.get("exchange_rate").and_then(Value::as_f64).unwrap_or(0.0);
    let date = v.get("date").and_then(Value::as_str).unwrap_or("");
    db.to_company(currency, rate, amount, date)
}

/// Total (or net total) of a document with lines, in the company's currency.
fn doc_total(db: &Database, v: &Value, net: bool) -> Option<f64> {
    let lines: Vec<DocLine> = serde_json::from_value(v.get("lines")?.clone()).ok()?;
    let (sub, _, total) = totals(&lines);
    Some(in_company(db, v, if net { sub } else { total }))
}

/// Do two countries as entered mean the same one?
fn same_country(a: &str, b: &str) -> bool {
    match (crate::tax::country_iso(a), crate::tax::country_iso(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a.trim().to_lowercase() == b.trim().to_lowercase(),
    }
}

/// Is the record's customer or vendor in another country than the company?
/// `None`: a country is not known.
fn partner_abroad(db: &Database, v: &Value) -> Option<bool> {
    let id = |k: &str| v.get(k).and_then(Value::as_u64);
    let country = match (id("customer_id"), id("vendor_id")) {
        (Some(c), _) => db.get::<Customer>(c)?.country.clone(),
        (None, Some(p)) => db.get::<Vendor>(p)?.country.clone(),
        (None, None) => return None,
    };
    let home = db.settings.country.trim();
    if country.trim().is_empty() || home.is_empty() {
        return None;
    }
    Some(!same_country(&country, home))
}

/// The value of `field` of a record of `kind` (as JSON): see [`rule_fields`].
/// Amounts of documents in another currency are given in the company's.
pub fn read_field(db: &Database, kind: EntityKind, v: &Value, field: &str) -> Value {
    if let Some(key) = field.strip_prefix(CHANGE_PREFIX) {
        return v.get("custom").and_then(|c| c.get(key)).cloned().unwrap_or(Value::Null);
    }
    match field {
        "total" | "net" if DOC_KINDS.contains(&kind) => return doc_total(db, v, field == "net").map_or(Value::Null, |x| json!(x)),
        "partner_abroad" => return partner_abroad(db, v).map_or(Value::Null, Value::Bool),
        _ => {}
    }
    if let Some((link, sub)) = field.split_once('.') {
        // One step only (a field of your own of the linked record is fine).
        if sub.contains('.') && !sub.starts_with(CHANGE_PREFIX) {
            return Value::Null;
        }
        let Some(target) = link_kind(kind, link) else { return Value::Null };
        let Some(linked) = v.get(link).and_then(Value::as_u64).and_then(|id| db.get_value(target, id)) else { return Value::Null };
        if PRIVATE_FIELDS.contains(&sub) {
            return Value::Null;
        }
        return read_field(db, target, &linked, sub);
    }
    if PRIVATE_FIELDS.contains(&field) {
        return Value::Null;
    }
    let x = v.get(field).cloned().unwrap_or(Value::Null);
    match x.as_f64() {
        Some(amount) if is_money(kind, field) => json!(in_company(db, v, amount)),
        _ => x,
    }
}

// ───────────────────────────── comparing ─────────────────────────────

/// A value as text: yes or no, several values joined by commas.
pub fn value_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => (if *b { "yes" } else { "no" }).to_string(),
        Value::Number(n) => match n.as_f64() {
            Some(x) if x.fract() != 0.0 => format!("{x:.2}"),
            _ => n.to_string(),
        },
        Value::Array(items) => items.iter().map(value_text).collect::<Vec<_>>().join(", "),
        Value::Object(_) => v.to_string(),
    }
}

fn yes_no(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "yes" | "true" | "1" | "on" | "y" => Some(true),
        "no" | "false" | "0" | "off" | "n" => Some(false),
        _ => None,
    }
}

fn number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|x| x.is_finite())
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

fn equals(v: &Value, want: &str) -> bool {
    let want = want.trim();
    match v {
        Value::Null => want.is_empty(),
        Value::Bool(b) => yes_no(want) == Some(*b),
        Value::Number(n) => match (n.as_f64(), number(want)) {
            (Some(a), Some(b)) => (a - b).abs() < 0.005,
            _ => false,
        },
        Value::String(s) => s.trim().to_lowercase() == want.to_lowercase(),
        Value::Array(items) => items.iter().any(|i| equals(i, want)),
        Value::Object(_) => false,
    }
}

/// Does `op` hold between a field's value and the condition's value?
pub fn holds(op: ConditionOp, v: &Value, want: &str) -> bool {
    match op {
        ConditionOp::IsEmpty => is_empty(v),
        ConditionOp::IsNotEmpty => !is_empty(v),
        ConditionOp::Equals => equals(v, want),
        ConditionOp::NotEquals => !equals(v, want),
        ConditionOp::Contains => {
            let want = want.trim().to_lowercase();
            !want.is_empty() && value_text(v).to_lowercase().contains(&want)
        }
        ConditionOp::Above | ConditionOp::Below => {
            let above = op == ConditionOp::Above;
            let number_of = |v: &Value| match v {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => number(s),
                _ => None,
            };
            if let (Some(a), Some(b)) = (number_of(v), number(want)) {
                return if above { a > b } else { a < b };
            }
            // Dates compare as text in their stored form.
            match (v.as_str().and_then(canonical_date), canonical_date(want)) {
                (Some(a), Some(b)) => {
                    if above {
                        a > b
                    } else {
                        a < b
                    }
                }
                _ => false,
            }
        }
    }
}

// ───────────────────────────── checking rules ─────────────────────────────

/// A value of a plain field as it is stored, from what a rule says.
/// Dates may be `today`, `today+7` or `today-7`.
fn plain_value(db: &Database, fk: &FieldKind, text: &str, today: &str) -> Result<Value, String> {
    let t = text.trim();
    let bad = |what: &str| format!("'{t}' is not {what}");
    match fk {
        FieldKind::Text | FieldKind::TextArea | FieldKind::Email | FieldKind::Phone | FieldKind::Url => Ok(json!(t)),
        FieldKind::Integer => t.parse::<i64>().map(|x| json!(x)).map_err(|_| bad("a whole number")),
        FieldKind::Number | FieldKind::Percent => number(t).map(|x| json!(x)).ok_or_else(|| bad("a number")),
        FieldKind::Date => date_value(t, today).map(Value::String).ok_or_else(|| bad("a date (YYYY-MM-DD, today or today+7)")),
        FieldKind::Bool => yes_no(t).map(Value::Bool).ok_or_else(|| bad("yes or no")),
        FieldKind::Select(options) => options.iter().find(|o| o.eq_ignore_ascii_case(t)).map(|o| json!(o)).ok_or_else(|| bad("one of its choices")),
        FieldKind::Ref(EntityKind::User) => t.parse::<Id>().ok().filter(|id| db.get::<User>(*id).is_some()).map(|id| json!(id)).ok_or_else(|| bad("a user")),
        _ => Err("This field cannot be set by a rule".into()),
    }
}

/// `today`, `today+N`, `today-N` or a date; empty clears it.
fn date_value(t: &str, today: &str) -> Option<String> {
    let t = t.trim();
    if t.is_empty() {
        return Some(String::new());
    }
    let lower = t.to_lowercase();
    if let Some(rest) = lower.strip_prefix("today") {
        let rest = rest.trim();
        if rest.is_empty() {
            return Some(today.to_string());
        }
        let (sign, n) = match (rest.strip_prefix('+'), rest.strip_prefix('-')) {
            (Some(n), _) => (1, n),
            (None, Some(n)) => (-1, n),
            (None, None) => return None,
        };
        let n: i64 = n.trim().parse().ok().filter(|n: &i64| (0..=MAX_DAYS as i64).contains(n))?;
        return Some(add_days(today, sign * n));
    }
    canonical_date(t)
}

/// The value a rule sets: for a field of the record itself `Some(value)`,
/// for a field of your own `Some(value)` or `None` (emptied).
/// `settings`: where the fields of your own are described.
fn set_value(db: &Database, settings: &Settings, kind: EntityKind, field: &str, text: &str, today: &str) -> Result<Option<Value>, String> {
    if let Some(key) = field.strip_prefix(CHANGE_PREFIX) {
        let f = settings.custom_fields_of(kind).find(|f| f.key == key && !f.archived).ok_or_else(|| format!("There is no field '{field}'"))?;
        let text = match f.field_type {
            CustomType::Date => date_value(text, today).ok_or_else(|| format!("'{}' is not a date", text.trim()))?,
            _ => text.trim().to_string(),
        };
        return crate::custom_fields::normalize(f, &Value::String(text), db);
    }
    let fields = schema(kind);
    let f = fields.iter().find(|f| f.key == field).ok_or_else(|| format!("There is no field '{field}'"))?;
    plain_value(db, &f.kind, text, today).map(Some)
}

fn one_line(text: &str, most: usize, what: &str) -> Result<(), String> {
    if text.contains(['\r', '\n']) || text.chars().count() > most {
        return Err(format!("{what} must be one line of at most {most} characters"));
    }
    Ok(())
}

/// Check one rule against the settings it is saved with.
fn check_rule(s: &Settings, db: &Database, r: &WorkflowRule) -> Result<(), String> {
    if r.name.trim().is_empty() {
        return Err("Give the rule a name".into());
    }
    one_line(&r.name, MAX_NAME, "The name")?;
    if !rule_kinds().contains(&r.kind) {
        return Err(format!("Rules cannot watch {}", meta(r.kind).plural.to_lowercase()));
    }
    let fields = rule_fields(s, r.kind);
    let field = |key: &str| fields.iter().find(|f| f.key == key);
    let label = |key: &str| field(key).map_or_else(|| key.to_string(), |f| f.label.clone());
    one_line(&r.value, MAX_VALUE, "The value")?;
    match r.trigger {
        RuleTrigger::Created | RuleTrigger::Changed => {}
        RuleTrigger::FieldChanged => {
            if !field(&r.field).is_some_and(|f| !f.derived) {
                return Err("Choose the field whose change starts the rule".into());
            }
        }
        RuleTrigger::StatusChanged => {
            if status_field(r.kind).is_none() {
                return Err(format!("{} have no status", meta(r.kind).plural));
            }
            if r.value.trim().is_empty() {
                return Err("Choose the status that starts the rule".into());
            }
            let statuses = statuses_of(r.kind);
            if !statuses.is_empty() && !statuses.iter().any(|x| *x == r.value.trim()) {
                return Err(format!("'{}' is not a status of {}: choose one of {}", r.value.trim(), meta(r.kind).plural.to_lowercase(), statuses.join(", ")));
            }
        }
        RuleTrigger::DateAhead | RuleTrigger::DatePast => {
            if !field(&r.field).is_some_and(|f| f.date && !f.derived) {
                return Err("Choose the date field the rule waits for".into());
            }
            if r.days > MAX_DAYS {
                return Err(format!("A date rule counts at most {MAX_DAYS} days"));
            }
        }
    }
    if r.conditions.len() > MAX_CONDITIONS {
        return Err(format!("A rule can have at most {MAX_CONDITIONS} conditions"));
    }
    for c in &r.conditions {
        if field(&c.field).is_none() {
            return Err(format!("Choose the field of each condition ('{}' is not a field of {})", c.field, meta(r.kind).plural.to_lowercase()));
        }
        one_line(&c.value, MAX_VALUE, "The value of a condition")?;
        if matches!(c.op, ConditionOp::Above | ConditionOp::Below) && number(&c.value).is_none() && canonical_date(&c.value).is_none() {
            return Err(format!("{} {} needs a number or a date", label(&c.field), c.op.label()));
        }
    }
    if r.actions.is_empty() {
        return Err("Add at least one action".into());
    }
    if r.actions.len() > MAX_ACTIONS {
        return Err(format!("A rule can have at most {MAX_ACTIONS} actions"));
    }
    for a in &r.actions {
        if !a.recipient.fits(a.action) {
            return Err(format!("{}: choose who it goes to", a.action.label()));
        }
        if a.action.has_recipient() {
            match a.recipient {
                Recipient::User if !db.users.iter().any(|u| u.id == a.user && staff(u.role)) => {
                    return Err(format!("{}: choose the user", a.action.label()));
                }
                Recipient::Role if !staff(a.role) => {
                    return Err("Portal accounts of customers and vendors get nothing from rules".into());
                }
                _ => {}
            }
        }
        if a.text.chars().count() > MAX_TEXT {
            return Err(format!("{}: the text can have at most {MAX_TEXT} characters", a.action.label()));
        }
        one_line(&a.subject, MAIL_SUBJECT_MAX, "A title or subject")?;
        match a.action {
            ActionKind::Notify => {}
            ActionKind::CreateTodo => {
                if a.days > MAX_DAYS {
                    return Err(format!("A to-do is due at most {MAX_DAYS} days later"));
                }
            }
            ActionKind::SetField => {
                let Some(f) = field(&a.field) else { return Err("Set a field: choose the field".into()) };
                if !f.settable {
                    return Err(format!(
                        "{} cannot be set by a rule: rules set plain fields only, not amounts, statuses, numbers or what JERP sets itself (use the record's own buttons for those)",
                        f.label
                    ));
                }
                set_value(db, s, r.kind, &a.field, &a.value, "2000-01-01").map_err(|e| format!("Set {}: {e}", f.label))?;
            }
            ActionKind::SendEmail => {
                if a.subject.trim().is_empty() {
                    return Err("Send an e-mail: write its subject".into());
                }
                if a.text.len() > MAIL_BODY_MAX {
                    return Err("Send an e-mail: the text is too long".into());
                }
            }
            ActionKind::AddComment => {
                if a.text.trim().is_empty() {
                    return Err("Add a comment: write the comment".into());
                }
            }
        }
    }
    Ok(())
}

/// The rules of the settings an administrator saves (`s`, its fields of your
/// own already settled; `db` holds the settings before): checked, numbered,
/// their versions raised where they changed. The changes are noted in the
/// rule log of `db`; what the rules did stays as it is.
pub(crate) fn settle(s: &mut Settings, db: &mut Database, now: &str) -> Result<(), String> {
    let mut rules = std::mem::take(&mut s.workflows.rules);
    if rules.len() > MAX_RULES {
        return Err(format!("A company can have at most {MAX_RULES} workflow rules"));
    }
    for r in &mut rules {
        r.name = r.name.trim().to_string();
        // A status as stored, however it was typed.
        if r.trigger == RuleTrigger::StatusChanged {
            if let Some(known) = statuses_of(r.kind).into_iter().find(|x| x.eq_ignore_ascii_case(r.value.trim())) {
                r.value = known.to_string();
            }
        }
        check_rule(s, db, r).map_err(|e| format!("Workflow rule '{}': {e}", r.name))?;
    }
    let was = &db.settings.workflows;
    let mut last = was.last_rule.max(was.rules.iter().map(|r| r.id).max().unwrap_or(0));
    let mut seen = HashSet::new();
    let mut notes: Vec<(u32, String, u32, String)> = Vec::new();
    for r in &mut rules {
        if r.id == 0 {
            last += 1;
            r.id = last;
        }
        last = last.max(r.id);
        if !seen.insert(r.id) {
            return Err("Two workflow rules have the same number: reload the page and try again".into());
        }
        match was.rules.iter().find(|o| o.id == r.id) {
            Some(o) => {
                r.version = o.version;
                if o != r {
                    r.version = o.version + 1;
                    notes.push((r.id, r.name.clone(), r.version, format!("Rule changed: now version {}", r.version)));
                }
            }
            None => {
                r.version = 1;
                notes.push((r.id, r.name.clone(), 1, "Rule created".into()));
            }
        }
    }
    for o in was.rules.iter().filter(|o| !seen.contains(&o.id)) {
        notes.push((o.id, o.name.clone(), o.version, "Rule removed".into()));
    }
    s.workflows = WorkflowSettings { rules, last_rule: last };
    let state = &mut db.workflow_state;
    state.fired.retain(|m| seen.contains(&m.rule));
    for (rule, rule_name, version, message) in notes {
        log(state, RuleLogEntry { when: now.to_string(), rule, rule_name, version, ok: true, message, ..Default::default() });
    }
    Ok(())
}

/// Did an administrator edit the settings? (What the rules did is no longer
/// part of them: see [`WorkflowState`].) A company server refuses to save
/// settings over a colleague's newer ones.
pub fn settings_edited(before: &Settings, after: &Settings) -> bool {
    before != after
}

fn log(w: &mut WorkflowState, mut entry: RuleLogEntry) {
    w.seq += 1;
    entry.seq = w.seq;
    w.log.push(entry);
    let len = w.log.len();
    if len > LOG_KEPT {
        w.log.drain(..len - LOG_KEPT);
    }
}

// ───────────────────────────── running rules ─────────────────────────────

/// A record a command created or changed.
struct Event {
    kind: EntityKind,
    id: Id,
    old: Option<Value>,
    new: Value,
}

/// The record a rule acts on.
struct Target<'a> {
    kind: EntityKind,
    id: Id,
    v: &'a Value,
    title: String,
}

/// What a rule did, before it is kept.
#[derive(Default)]
struct Effects {
    notices: Vec<RuleNotice>,
    mails: Vec<RuleMail>,
    done: Vec<String>,
}

impl WorkflowRule {
    /// Did this event start the rule?
    fn started_by(&self, db: &Database, e: &Event) -> bool {
        let field_change = |field: &str, value: &str| {
            let new = read_field(db, e.kind, &e.new, field);
            let old = e.old.as_ref().map_or(Value::Null, |o| read_field(db, e.kind, o, field));
            let changed = value_text(&old) != value_text(&new);
            if value.trim().is_empty() {
                e.old.is_some() && changed
            } else {
                changed && equals(&new, value)
            }
        };
        match self.trigger {
            RuleTrigger::Created => e.old.is_none(),
            RuleTrigger::Changed => e.old.is_some(),
            RuleTrigger::FieldChanged => field_change(&self.field, &self.value),
            RuleTrigger::StatusChanged => status_field(e.kind).is_some_and(|f| field_change(f, &self.value)),
            RuleTrigger::DateAhead | RuleTrigger::DatePast => false,
        }
    }

    /// Do the conditions hold for the record (as JSON)?
    fn applies(&self, db: &Database, kind: EntityKind, v: &Value) -> bool {
        let one = |c: &RuleCondition| holds(c.op, &read_field(db, kind, v, &c.field), &c.value);
        match (self.conditions.is_empty(), self.any) {
            (true, _) => true,
            (false, true) => self.conditions.iter().any(one),
            (false, false) => self.conditions.iter().all(one),
        }
    }

    /// The rule in a sentence: "When a sales order has its status changed to
    /// Confirmed, if … then …".
    pub fn describe(&self, settings: &Settings) -> String {
        let what = meta(self.kind).singular.to_lowercase();
        let label = |key: &str| field_label(settings, self.kind, key);
        let when = match self.trigger {
            RuleTrigger::Created | RuleTrigger::Changed => format!("When a {what} {}", self.trigger.label()),
            RuleTrigger::FieldChanged if self.value.trim().is_empty() => format!("When {} of a {what} changes", label(&self.field)),
            RuleTrigger::FieldChanged => format!("When {} of a {what} changes to {}", label(&self.field), self.value.trim()),
            RuleTrigger::StatusChanged => format!("When a {what} {} {}", self.trigger.label(), self.value.trim()),
            RuleTrigger::DateAhead => format!("{} days before {} of a {what}", self.days, label(&self.field)),
            RuleTrigger::DatePast => format!("{} days after {} of a {what}", self.days, label(&self.field)),
        };
        let conditions: Vec<String> = self
            .conditions
            .iter()
            .map(|c| match c.op.has_value() {
                true => format!("{} {} {}", label(&c.field), c.op.label(), c.value.trim()),
                false => format!("{} {}", label(&c.field), c.op.label()),
            })
            .collect();
        let condition = match conditions.is_empty() {
            true => String::new(),
            false => format!(", if {}", conditions.join(if self.any { " or " } else { " and " })),
        };
        let actions: Vec<String> = self.actions.iter().map(|a| a.describe(settings, self.kind)).collect();
        format!("{when}{condition}: {}", actions.join("; "))
    }
}

impl RuleAction {
    fn who(&self) -> String {
        match self.recipient {
            Recipient::Owner => "the owner".into(),
            Recipient::User => format!("user #{}", self.user),
            Recipient::Role => format!("everyone with the role {}", crate::schema::humanize(self.role.as_str())),
            Recipient::Contact => "the contact".into(),
        }
    }

    /// The action in a few words.
    pub fn describe(&self, settings: &Settings, kind: EntityKind) -> String {
        match self.action {
            ActionKind::Notify => format!("notify {}", self.who()),
            ActionKind::CreateTodo => format!("to-do for {}, due in {} days", self.who(), self.days),
            ActionKind::SetField => format!("set {} to {}", field_label(settings, kind, &self.field), self.value.trim()),
            ActionKind::SendEmail => format!("e-mail {}", self.who()),
            ActionKind::AddComment => "add a comment".into(),
        }
    }
}

/// `{field}` in a text replaced by the record's value, `{record}` by its
/// name, `{rule}` by the rule's name and `{today}` by the date. Unknown
/// names stay as they are.
/// Fill the placeholders of `text`. For an e-mail that leaves the company
/// (`outside`: to the record's contact, whose address staff can change),
/// fields of linked records and fields of your own kept to some roles stay
/// unfilled, so a rule never mails out what the person who changed the
/// record could not see.
fn fill(db: &Database, t: &Target, rule: &WorkflowRule, today: &str, text: &str, outside: bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = after[..end].trim();
        let known = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        let value = match name {
            "record" => Some(t.title.clone()),
            "rule" => Some(rule.name.clone()),
            "today" => Some(today.to_string()),
            _ if known && outside && kept_inside(db, t.kind, name) => None,
            _ if known => {
                let v = read_field(db, t.kind, t.v, name);
                (!v.is_null() || t.v.get(name).is_some()).then(|| value_text(&v))
            }
            _ => None,
        };
        match value {
            Some(v) => out.push_str(&v),
            None => {
                out.push('{');
                out.push_str(&after[..end]);
                out.push('}');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Is `name` a field an e-mail to the record's contact must not show?
fn kept_inside(db: &Database, kind: EntityKind, name: &str) -> bool {
    match name.strip_prefix(CHANGE_PREFIX) {
        Some(key) => db.settings.custom_fields_of(kind).any(|f| f.key == key && !f.roles.is_empty()),
        None => name.contains('.'),
    }
}

/// The user who owns a record: its owner or salesperson, whoever asked for
/// it, the employee it is about (or is assigned), or its customer's owner.
fn owner_user(db: &Database, kind: EntityKind, v: &Value) -> Option<Id> {
    let field = |k: &str| v.get(k).and_then(Value::as_u64);
    let user = |id: Option<Id>| id.filter(|id| db.get::<User>(*id).is_some_and(|u| u.active && staff(u.role)));
    let of_employee = |e: Option<Id>| e.and_then(|e| db.users.iter().find(|u| u.active && staff(u.role) && u.employee_id == Some(e)).map(|u| u.id));
    user(field("owner_id"))
        .or_else(|| user(field("requested_by")))
        .or_else(|| of_employee(field("employee_id")))
        .or_else(|| of_employee(field("assignee_id")))
        .or_else(|| if kind == EntityKind::Employee { of_employee(field("id")) } else { None })
        .or_else(|| user(field("customer_id").and_then(|c| db.get::<Customer>(c)).and_then(|c| c.owner_id)))
}

/// The e-mail address of the record's contact: its contact person, customer,
/// vendor, candidate or employee, or its own.
fn contact_email(db: &Database, kind: EntityKind, v: &Value) -> Option<String> {
    let email = |x: &Value| x.get("email").and_then(Value::as_str).map(str::trim).filter(|e| !e.is_empty()).map(str::to_string);
    let of = |k: EntityKind, field: &str| v.get(field).and_then(Value::as_u64).and_then(|id| db.get_value(k, id)).and_then(|x| email(&x));
    of(EntityKind::Contact, "contact_id")
        .or_else(|| of(EntityKind::Customer, "customer_id"))
        .or_else(|| of(EntityKind::Vendor, "vendor_id"))
        .or_else(|| of(EntityKind::Candidate, "candidate_id"))
        .or_else(|| of(EntityKind::Employee, "employee_id"))
        .or_else(|| {
            matches!(kind, EntityKind::Customer | EntityKind::Contact | EntityKind::Lead | EntityKind::Vendor | EntityKind::Candidate | EntityKind::Employee)
                .then(|| email(v))
                .flatten()
        })
}

fn user_name(db: &Database, id: Id) -> String {
    db.get::<User>(id).map(|u| if u.full_name.trim().is_empty() { u.username.clone() } else { u.full_name.clone() }).unwrap_or_else(|| format!("user #{id}"))
}

/// The users an action goes to.
fn recipients(db: &Database, a: &RuleAction, t: &Target) -> Result<Vec<Id>, String> {
    let out: Vec<Id> = match a.recipient {
        Recipient::Owner => owner_user(db, t.kind, t.v).into_iter().collect(),
        Recipient::User => db.get::<User>(a.user).filter(|u| u.active && staff(u.role)).map(|u| u.id).into_iter().collect(),
        Recipient::Role => db.users.iter().filter(|u| u.active && u.role == a.role && staff(a.role)).map(|u| u.id).take(MAX_RECIPIENTS).collect(),
        Recipient::Contact => Vec::new(),
    };
    if out.is_empty() {
        return Err(match a.recipient {
            Recipient::Owner => "the record has no owner with an active user account".into(),
            Recipient::User => format!("user #{} no longer exists or is not active", a.user),
            Recipient::Role => format!("no active user has the role {}", crate::schema::humanize(a.role.as_str())),
            Recipient::Contact => "a notice or to-do cannot go to the contact".into(),
        });
    }
    Ok(out)
}

/// Do one action.
fn perform(db: &mut Database, ctx: &Ctx, rule: &WorkflowRule, a: &RuleAction, t: &Target, fx: &mut Effects) -> Result<(), String> {
    let today = ctx.today.as_str();
    let what = format!("{} {}", meta(t.kind).singular, t.title);
    let outside = matches!(a.action, ActionKind::SendEmail) && matches!(a.recipient, Recipient::Contact);
    let subject = match a.subject.trim() {
        "" => format!("{}: {what}", rule.name),
        s => fill(db, t, rule, today, s, outside),
    };
    match a.action {
        ActionKind::Notify => {
            let users = recipients(db, a, t)?;
            let names: Vec<String> = users.iter().map(|u| user_name(db, *u)).collect();
            fx.notices.push(RuleNotice {
                users,
                title: subject,
                detail: fill(db, t, rule, today, &a.text, outside),
                day: today.to_string(),
                record_kind: Some(t.kind),
                record: t.id,
                rule: rule.id,
                ..Default::default()
            });
            fx.done.push(format!("Notified {}", names.join(", ")));
        }
        ActionKind::CreateTodo => {
            let due = add_days(today, a.days as i64);
            let link = |k: EntityKind, field: &str| if t.kind == k { Some(t.id) } else { t.v.get(field).and_then(Value::as_u64) };
            let note = format!("From the workflow rule '{}' on {what}.", rule.name);
            let notes = match fill(db, t, rule, today, &a.text, outside) {
                text if text.trim().is_empty() => note,
                text => format!("{text}\n\n{note}"),
            };
            for user in recipients(db, a, t)? {
                let todo = Activity {
                    kind: ActivityKind::Todo,
                    subject: subject.clone(),
                    status: ActivityStatus::Open,
                    date: due.clone(),
                    owner_id: Some(user),
                    customer_id: link(EntityKind::Customer, "customer_id").filter(|id| db.get::<Customer>(*id).is_some()),
                    contact_id: link(EntityKind::Contact, "contact_id").filter(|id| db.get::<Contact>(*id).is_some()),
                    lead_id: link(EntityKind::Lead, "lead_id").filter(|id| db.get::<Lead>(*id).is_some()),
                    opportunity_id: link(EntityKind::Opportunity, "opportunity_id").filter(|id| db.get::<Opportunity>(*id).is_some()),
                    case_id: link(EntityKind::Case, "case_id").filter(|id| db.get::<Case>(*id).is_some()),
                    notes: notes.clone(),
                    ..Default::default()
                };
                db.insert(todo)?;
                fx.done.push(format!("To-do for {} due {due}", user_name(db, user)));
            }
        }
        ActionKind::SetField => {
            let value = set_value(db, &db.settings, t.kind, &a.field, &a.value, today)?;
            let mut record = db.get_value(t.kind, t.id).ok_or("the record no longer exists")?;
            let shown = value.as_ref().map(value_text).unwrap_or_default();
            match (a.field.strip_prefix(CHANGE_PREFIX), value) {
                (Some(key), Some(x)) => record["custom"][key] = x,
                (Some(key), None) => {
                    if let Some(custom) = record.get_mut("custom").and_then(Value::as_object_mut) {
                        custom.remove(key);
                    }
                }
                (None, x) => record[a.field.as_str()] = x.unwrap_or(Value::Null),
            }
            let _saved: Id = with_type!(t.kind, T => db.save::<T>(record))?;
            fx.done.push(format!("Set {} to {}", field_label(&db.settings, t.kind, &a.field), if shown.is_empty() { "(empty)" } else { shown.as_str() }));
        }
        ActionKind::SendEmail => {
            let to = match a.recipient {
                Recipient::Contact => contact_email(db, t.kind, t.v).ok_or("the record has no contact with an e-mail address")?,
                _ => {
                    let addresses: Vec<String> = recipients(db, a, t)?
                        .into_iter()
                        .filter_map(|u| db.get::<User>(u).map(|u| u.email.trim().to_string()).filter(|e| !e.is_empty()))
                        .take(20)
                        .collect();
                    if addresses.is_empty() {
                        return Err("nobody it goes to has an e-mail address".into());
                    }
                    addresses.join(", ")
                }
            };
            mail_addresses(&to)?;
            let mut body = fill(db, t, rule, today, &a.text, outside);
            let signature = db.settings.mail.signature.trim();
            if !signature.is_empty() {
                body = format!("{}\n\n{signature}", body.trim_end());
            }
            fx.mails.push(RuleMail { to: to.clone(), subject: subject.clone(), body, record: what.clone() });
            fx.done.push(format!("E-mail to {to}: {subject} (sent by a company server)"));
        }
        ActionKind::AddComment => {
            let comment = Comment {
                record_kind: t.kind,
                record_id: t.id,
                author: RULE_USER.into(),
                at: ctx.now.clone(),
                body: fill(db, t, rule, today, &a.text, outside),
                ..Default::default()
            };
            db.insert(comment)?;
            fx.done.push("Comment added".into());
        }
    }
    Ok(())
}

/// Do all actions of a rule on one record, on their own: kept together
/// (they pass the same checks as every change), or none of them. Returns
/// what was done and the journal of its changes.
fn fire(db: &mut Database, ctx: &Ctx, rule: &WorkflowRule, t: &Target) -> Result<(Effects, Journal), String> {
    let journal = Journal::begin(db);
    let mut fx = Effects::default();
    let mut result = Ok(());
    for a in &rule.actions {
        if let Err(e) = perform(db, ctx, rule, a, t, &mut fx) {
            result = Err(format!("{}: {e}", a.action.label()));
            break;
        }
    }
    let journal = journal.finish(db);
    match result.and_then(|_| db.validate_since(&journal)) {
        Ok(()) => Ok((fx, journal)),
        Err(e) => {
            journal.restore(db);
            Err(e)
        }
    }
}

/// Note a rule's work on one record: in the command's journal, the rule
/// log and the audit log (whose oldest entries that no longer fit go into
/// `dropped`). Returns whether it worked.
fn run_on(db: &mut Database, ctx: &Ctx, journal: &mut Journal, rule: &WorkflowRule, t: &Target, dropped: &mut Vec<AuditEntry>) -> bool {
    let entry = |ok: bool, message: String| RuleLogEntry {
        when: ctx.now.clone(),
        rule: rule.id,
        rule_name: rule.name.clone(),
        version: rule.version,
        record_kind: Some(t.kind),
        record: t.id,
        title: t.title.clone(),
        ok,
        message,
        ..Default::default()
    };
    match fire(db, ctx, rule, t) {
        Ok((fx, changes)) => {
            journal.absorb(changes);
            let message = fx.done.join("; ");
            let w = &mut db.workflow_state;
            for mut n in fx.notices {
                w.seq += 1;
                n.seq = w.seq;
                w.notices.push(n);
            }
            let since = add_days(&ctx.today, -NOTICE_DAYS);
            w.notices.retain(|n| n.day.as_str() >= since.as_str());
            let len = w.notices.len();
            if len > NOTICES_KEPT {
                w.notices.drain(..len - NOTICES_KEPT);
            }
            log(w, entry(true, message.clone()));
            db.rule_mail.extend(fx.mails);
            let id = db.audit_log.last().map_or(0, |a| a.id) + 1;
            db.audit_log.push(AuditEntry {
                id,
                at: ctx.now.clone(),
                user: RULE_USER.into(),
                action: format!("Workflow rule: {}", rule.name),
                entity: t.kind.to_string(),
                entity_id: Some(t.id),
                details: format!("{message} (rule version {})", rule.version),
                ..Default::default()
            });
            let len = db.audit_log.len();
            if len > AUDIT_KEPT {
                dropped.extend(db.audit_log.drain(..len - AUDIT_KEPT));
            }
            true
        }
        Err(e) => {
            log(&mut db.workflow_state, entry(false, e));
            false
        }
    }
}

/// The records of the kinds `rules` watch that the command (its journal)
/// created or changed.
fn changed_records(db: &Database, journal: &Journal, rules: &[WorkflowRule]) -> Vec<Event> {
    let mut kinds: Vec<EntityKind> = rules.iter().map(|r| r.kind).collect();
    kinds.sort();
    kinds.dedup();
    let view = View::changed(journal, db);
    let mut out = Vec::new();
    for kind in kinds {
        with_type!(kind, T => {
            let now = T::coll(db);
            for (i, old) in view.diff::<T>().changed {
                let Some(r) = now.get(i) else { continue };
                if old == Some(r) {
                    continue;
                }
                let Ok(new) = serde_json::to_value(r) else { continue };
                let old = old.and_then(|o| serde_json::to_value(o).ok());
                out.push(Event { kind, id: r.id(), old, new });
            }
        });
    }
    out
}

/// Run the workflow rules after a command succeeded, as part of it: the
/// rules that the records it created or changed start and, for
/// [`Command::RunDateRules`](crate::db::Command) (`date_run`), the date
/// rules. Their changes join the command's `journal`. Returns the audit
/// entries that no longer fit in the kept log.
pub(crate) fn after_command(db: &mut Database, ctx: &Ctx, journal: &mut Journal, date_run: Option<&str>, out: &mut Outcome) -> Vec<AuditEntry> {
    let mut dropped = Vec::new();
    let rules: Vec<WorkflowRule> = db.settings.workflows.rules.iter().filter(|r| r.active && db.module_on(r.kind.module()) && !r.trigger.is_date()).cloned().collect();
    if !rules.is_empty() {
        let events = changed_records(db, journal, &rules);
        for rule in &rules {
            let (mut acted, mut left) = (0usize, 0usize);
            for e in events.iter().filter(|e| e.kind == rule.kind) {
                if !rule.started_by(db, e) || !rule.applies(db, e.kind, &e.new) {
                    continue;
                }
                if acted >= MAX_RECORDS_PER_RULE {
                    left += 1;
                    continue;
                }
                acted += 1;
                let t = Target { kind: e.kind, id: e.id, v: &e.new, title: db.title_of(e.kind, e.id) };
                run_on(db, ctx, journal, rule, &t, &mut dropped);
            }
            if left > 0 {
                let message = format!("{left} more record(s) were left out: a rule acts on at most {MAX_RECORDS_PER_RULE} records at a time");
                log(&mut db.workflow_state, RuleLogEntry { when: ctx.now.clone(), rule: rule.id, rule_name: rule.name.clone(), version: rule.version, ok: false, message, ..Default::default() });
            }
        }
    }
    if let Some(date) = date_run {
        let command_entry = db.audit_log.last().map(|a| a.id);
        out.message = run_dates(db, ctx, journal, date, &mut dropped);
        if let Some(e) = command_entry.and_then(|id| db.audit_log.iter_mut().rev().find(|a| a.id == id)) {
            e.details = out.message.clone();
        }
    }
    dropped
}

/// The date rules on `date`: each acts on the records whose date is due,
/// once per date. Returns what was done, as one sentence.
fn run_dates(db: &mut Database, ctx: &Ctx, journal: &mut Journal, date: &str, dropped: &mut Vec<AuditEntry>) -> String {
    let rules: Vec<WorkflowRule> = db.settings.workflows.rules.iter().filter(|r| r.active && db.module_on(r.kind.module()) && r.trigger.is_date()).cloned().collect();
    let ids: HashSet<u32> = db.settings.workflows.rules.iter().map(|r| r.id).collect();
    // Marks of records whose window closed, or of rules that are gone.
    db.workflow_state.fired.retain(|m| ids.contains(&m.rule) && m.keep_till.as_str() >= date);
    let (mut acted, mut failed, mut left) = (0usize, 0usize, 0usize);
    for rule in &rules {
        let n = rule.days as i64;
        let due: Vec<(Id, Value, String, String)> = with_type!(rule.kind, T => T::coll(db)
            .iter()
            .filter_map(|r| {
                let v = serde_json::to_value(r).ok()?;
                let day = read_field(db, rule.kind, &v, &rule.field).as_str().and_then(canonical_date)?;
                parse_date(&day)?;
                let ahead = days_between(date, &day);
                let (hit, keep_till) = match rule.trigger {
                    RuleTrigger::DatePast => ((n..=n + DATE_GRACE_DAYS).contains(&-ahead), add_days(&day, n + DATE_GRACE_DAYS)),
                    _ => ((0..=n).contains(&ahead), day.clone()),
                };
                hit.then(|| (r.id(), v, day, keep_till))
            })
            .collect());
        let mut count = 0usize;
        for (id, v, day, keep_till) in due {
            let w = &db.workflow_state;
            if w.fired.iter().any(|m| m.rule == rule.id && m.record == id && m.day == day) || !rule.applies(db, rule.kind, &v) {
                continue;
            }
            if count >= MAX_RECORDS_PER_RULE {
                left += 1;
                continue;
            }
            count += 1;
            let t = Target { kind: rule.kind, id, v: &v, title: db.title_of(rule.kind, id) };
            if run_on(db, ctx, journal, rule, &t, dropped) {
                acted += 1;
            } else {
                failed += 1;
            }
            // Once per date, also when it failed (the log says why).
            db.workflow_state.fired.push(DateMark { rule: rule.id, record: id, day, keep_till });
        }
    }
    if left > 0 {
        let message = format!("{left} more record(s) were left out: a rule acts on at most {MAX_RECORDS_PER_RULE} records at a time; they follow tomorrow");
        log(&mut db.workflow_state, RuleLogEntry { when: ctx.now.clone(), ok: false, message, ..Default::default() });
    }
    match (acted, failed) {
        (0, 0) => format!("Date rules checked for {date}: no record is due"),
        (a, 0) => format!("Date rules checked for {date}: {a} record(s) acted on"),
        (a, f) => format!("Date rules checked for {date}: {a} record(s) acted on, {f} failed (see the rule log)"),
    }
}

/// The day [`Command::RunDateRules`](crate::db::Command) checks: the one it
/// names, or `today` (`None`: not a date).
pub(crate) fn run_day(date: &str, today: &str) -> Option<String> {
    match date.trim() {
        "" => Some(today.to_string()),
        d => canonical_date(d).filter(|d| parse_date(d).is_some()),
    }
}

impl Database {
    /// [`Command::RunDateRules`](crate::db::Command): checks the date and
    /// notes it; the rules run after the command (see [`after_command`]).
    pub(crate) fn run_date_rules(&mut self, ctx: &Ctx, date: &str) -> Result<Outcome, String> {
        let day = run_day(date, &ctx.today).ok_or_else(|| format!("'{}' is not a date", date.trim()))?;
        if !self.settings.workflows.rules.iter().any(|r| r.active && r.trigger.is_date()) {
            return Err("No workflow rule waits for a date".into());
        }
        if self.workflow_state.dates_checked.as_str() < day.as_str() {
            self.workflow_state.dates_checked = day.clone();
        }
        Ok(Outcome::new(format!("Date rules checked for {day}"), None, None))
    }

    /// Are there active date rules that were not checked on `today` yet?
    pub fn date_rules_due(&self, today: &str) -> bool {
        self.settings.workflows.rules.iter().any(|r| r.active && r.trigger.is_date()) && self.workflow_state.dates_checked.as_str() < today
    }

    /// The e-mails the rules of the last command wrote (taken out, for a
    /// company server to queue once the command is saved).
    pub fn take_rule_mail(&mut self) -> Vec<RuleMail> {
        std::mem::take(&mut self.rule_mail)
    }

    /// What `rule` would do to one record now (`now`: `YYYY-MM-DDTHH:MM:SS`),
    /// without changing anything: its trigger, each condition with the
    /// record's value, and the actions with whom they would reach.
    pub fn test_rule(&self, rule: &WorkflowRule, id: Id, now: &str) -> RuleTest {
        let ctx = Ctx::new(RULE_USER, now);
        let Some(v) = self.get_value(rule.kind, id) else {
            return RuleTest { would_run: false, lines: vec![format!("This {} no longer exists", meta(rule.kind).singular.to_lowercase())] };
        };
        let mut lines = Vec::new();
        let label = |key: &str| field_label(&self.settings, rule.kind, key);
        let mut due = true;
        match rule.trigger {
            RuleTrigger::DateAhead | RuleTrigger::DatePast => {
                let value = read_field(self, rule.kind, &v, &rule.field);
                let day = value.as_str().and_then(canonical_date).filter(|d| parse_date(d).is_some());
                let n = rule.days as i64;
                due = match &day {
                    Some(d) => {
                        let ahead = days_between(&ctx.today, d);
                        let hit = match rule.trigger {
                            RuleTrigger::DatePast => (n..=n + DATE_GRACE_DAYS).contains(&-ahead),
                            _ => (0..=n).contains(&ahead),
                        };
                        let when = match ahead {
                            0 => "today".to_string(),
                            a if a > 0 => format!("in {a} days"),
                            a => format!("{} days ago", -a),
                        };
                        lines.push(format!("{} {}: {d}, {when}: {}", if hit { "✓" } else { "✗" }, label(&rule.field), if hit { "due today" } else { "not due today" }));
                        hit
                    }
                    None => {
                        lines.push(format!("✗ {} is empty", label(&rule.field)));
                        false
                    }
                };
            }
            _ => lines.push(format!("Starts when a {} {} (not part of the test)", meta(rule.kind).singular.to_lowercase(), rule.trigger.label())),
        }
        for c in &rule.conditions {
            let x = read_field(self, rule.kind, &v, &c.field);
            let ok = holds(c.op, &x, &c.value);
            let shown = match value_text(&x) {
                s if s.is_empty() => "empty".to_string(),
                s => s,
            };
            let want = if c.op.has_value() { format!(" {}", c.value.trim()) } else { String::new() };
            lines.push(format!("{} {} {}{want} (it is {shown})", if ok { "✓" } else { "✗" }, label(&c.field), c.op.label()));
        }
        if !rule.applies(self, rule.kind, &v) {
            lines.push("The conditions are not met: nothing would happen".into());
            return RuleTest { would_run: false, lines };
        }
        let mut copy = self.clone();
        let t = Target { kind: rule.kind, id, v: &v, title: self.title_of(rule.kind, id) };
        match fire(&mut copy, &ctx, rule, &t) {
            Ok((fx, _)) => lines.extend(fx.done.into_iter().map(|d| format!("Would do: {d}"))),
            Err(e) => lines.push(format!("Would fail (noted in the rule log, the change itself goes through): {e}")),
        }
        RuleTest { would_run: due, lines }
    }
}

/// The notices of rules for `user` from the last [`NOTICE_DAYS`] days,
/// newest first. A record their role does not see is named, not linked.
pub(crate) fn notices_for(db: &Database, user: &User, today: &str) -> Vec<Notice> {
    let since = add_days(today, -NOTICE_DAYS);
    let mut out: Vec<Notice> = db
        .workflow_state
        .notices
        .iter()
        .filter(|n| n.users.contains(&user.id) && n.day.as_str() >= since.as_str() && n.day.as_str() <= today)
        .map(|n| {
            let record_kind = n.record_kind.filter(|k| user.role.sees(*k));
            Notice {
                kind: NoticeKind::Rule,
                title: n.title.clone(),
                detail: n.detail.clone(),
                date: n.day.clone(),
                record_kind,
                record_id: if record_kind.is_some() { n.record } else { 0 },
                key: format!("Rule:{}", n.seq),
            }
        })
        .collect();
    out.reverse();
    out.truncate(50);
    out
}

/// What `user` gets of the rules: administrators everything, others only
/// their own notices (without the other people they went to).
pub(crate) fn view(d: &mut Database, user: &User) {
    // Nobody gets notices about records of a switched-off add-on (see `addons`).
    let settings = &d.settings;
    d.workflow_state.notices.retain(|n| n.record_kind.is_none_or(|k| settings.module_on(k.module())));
    if user.role == Role::Admin {
        return;
    }
    d.settings.workflows.rules.clear();
    let w = &mut d.workflow_state;
    w.log.clear();
    w.fired.clear();
    w.notices.retain(|n| n.users.contains(&user.id));
    for n in &mut w.notices {
        n.users = vec![user.id];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_to_a_contact_leaves_linked_and_kept_fields_out() {
        let mut db = Database::default();
        db.settings.custom_fields.push(crate::custom_fields::CustomField {
            kind: EntityKind::Invoice,
            key: "margin".into(),
            label: "Margin".into(),
            roles: vec![Role::Accountant],
            ..Default::default()
        });
        assert!(kept_inside(&db, EntityKind::Invoice, "customer_id.credit_limit"));
        assert!(kept_inside(&db, EntityKind::Invoice, "custom.margin"));
        assert!(!kept_inside(&db, EntityKind::Invoice, "custom.other"));
        assert!(!kept_inside(&db, EntityKind::Invoice, "number"));
    }

    #[test]
    fn comparisons_read_numbers_dates_choices_and_yes_no() {
        assert!(holds(ConditionOp::Above, &json!(71400.0), "50000"));
        assert!(!holds(ConditionOp::Below, &json!(71400.0), "50000"));
        assert!(holds(ConditionOp::Equals, &json!("Confirmed"), " confirmed "));
        assert!(holds(ConditionOp::NotEquals, &json!("Denmark"), "Germany"));
        assert!(holds(ConditionOp::Equals, &json!(true), "yes"));
        assert!(holds(ConditionOp::Above, &json!("2027-01-02"), "2026-12-31"));
        assert!(holds(ConditionOp::Contains, &json!(["Gold", "Silver"]), "gold"));
        assert!(holds(ConditionOp::IsEmpty, &Value::Null, ""));
        assert!(holds(ConditionOp::IsEmpty, &json!("  "), ""));
        assert!(holds(ConditionOp::IsNotEmpty, &json!(0), ""));
        assert!(!holds(ConditionOp::Above, &json!("abc"), "1"));
    }

    #[test]
    fn dates_can_count_from_today() {
        assert_eq!(date_value("today", "2026-12-13").as_deref(), Some("2026-12-13"));
        assert_eq!(date_value("today+7", "2026-12-13").as_deref(), Some("2026-12-20"));
        assert_eq!(date_value("Today - 13", "2026-12-13").as_deref(), Some("2026-11-30"));
        assert_eq!(date_value("2026-02-30", "2026-12-13"), None);
        assert_eq!(date_value("", "2026-12-13").as_deref(), Some(""));
    }

    #[test]
    fn statuses_money_and_numbers_are_never_set_by_rules() {
        let s = Settings::default();
        let fields = rule_fields(&s, EntityKind::SalesOrder);
        let get = |k: &str| fields.iter().find(|f| f.key == k).unwrap_or_else(|| panic!("{k} missing"));
        assert!(!get("status").settable && !get("number").settable && !get("currency").settable);
        assert!(get("notes").settable && get("delivery_date").settable && get("owner_id").settable);
        assert!(get("total").derived && get("total").money && !get("total").settable);
        assert!(get("customer_id.country").derived);
        let customers = rule_fields(&s, EntityKind::Customer);
        assert!(!customers.iter().any(|f| f.key == "credit_limit" && f.settable), "amounts are not set by rules");
        assert!(rule_fields(&s, EntityKind::Employee).iter().all(|f| f.key != "salary" && f.key != "iban"), "pay is never read");
    }
}
