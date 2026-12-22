//! Fields of your own: fields that administrators add to records without
//! changing code (Company settings → Fields of your own).
//!
//! * A [`CustomField`] in [`Settings::custom_fields`] describes one: the kind
//!   of record, a key made from its label (it never changes), the label, the
//!   type, the choices, whether it is required, a default, a help text, the
//!   roles that see it and whether lists show it as a column.
//! * The values are kept on each record, in `custom` (key → value), for the
//!   kinds of record that have them ([`supports`]: those whose
//!   [`Record`] implementation gives access to `custom`).
//! * Saving a record ([`check_input`], for forms and imports) keeps what the
//!   user may not see or change, and the values of archived fields, as they
//!   are stored; the others are checked and tidied, required fields asked
//!   for and defaults filled in. Central validation ([`check_stored`])
//!   checks every value that changed, whatever wrote it.
//! * The data a role gets leaves out the fields it may not see, their
//!   values and their definitions in the settings
//!   ([`Database::hide_custom`]), and so does the history of a record.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::Database;
use crate::import::ColumnMatch;
use crate::model::*;
use crate::records::{with_type, Record};
use crate::schema::meta;

/// The values of the fields of your own of one record, by key.
pub type CustomValues = BTreeMap<String, Value>;

/// The history names the change of a field of your own `custom.<key>`.
pub const CHANGE_PREFIX: &str = "custom.";

/// Most fields of your own, of all kinds of record together.
pub const MAX_FIELDS: usize = 300;
const MAX_LABEL: usize = 60;
const MAX_KEY: usize = 40;
const MAX_HELP: usize = 300;
const MAX_OPTIONS: usize = 100;
const MAX_OPTION: usize = 80;
const MAX_TEXT: usize = 500;
const MAX_LONG_TEXT: usize = 10_000;
const MAX_NUMBER: f64 = 1e12;

/// What a field of your own holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CustomType {
    #[default]
    Text,
    LongText,
    Number,
    Money,
    Date,
    YesNo,
    /// One of the field's choices.
    Choice,
    /// Any number of the field's choices.
    Choices,
    /// Another record, of the field's `link` kind.
    Link,
}

impl CustomType {
    pub const ALL: [CustomType; 9] = [
        CustomType::Text,
        CustomType::LongText,
        CustomType::Number,
        CustomType::Money,
        CustomType::Date,
        CustomType::YesNo,
        CustomType::Choice,
        CustomType::Choices,
        CustomType::Link,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CustomType::Text => "Text",
            CustomType::LongText => "LongText",
            CustomType::Number => "Number",
            CustomType::Money => "Money",
            CustomType::Date => "Date",
            CustomType::YesNo => "YesNo",
            CustomType::Choice => "Choice",
            CustomType::Choices => "Choices",
            CustomType::Link => "Link",
        }
    }

    pub fn parse(s: &str) -> Option<CustomType> {
        CustomType::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// As the settings show it.
    pub fn label(self) -> &'static str {
        match self {
            CustomType::Text => "Text",
            CustomType::LongText => "Long text",
            CustomType::Number => "Number",
            CustomType::Money => "Amount of money",
            CustomType::Date => "Date",
            CustomType::YesNo => "Yes / no",
            CustomType::Choice => "Choice (one)",
            CustomType::Choices => "Choices (several)",
            CustomType::Link => "Link to a record",
        }
    }

    /// Does the field have a list of choices?
    pub fn has_options(self) -> bool {
        matches!(self, CustomType::Choice | CustomType::Choices)
    }

    /// Can stored values stay when a field changes from `self` to `other`?
    fn keeps_values_as(self, other: CustomType) -> bool {
        use CustomType as C;
        self == other || matches!((self, other), (C::Text, C::LongText) | (C::LongText, C::Text) | (C::Number, C::Money) | (C::Money, C::Number))
    }
}

/// A field of your own (see the module documentation).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomField {
    /// The kind of record that has it.
    pub kind: EntityKind,
    /// Its name in the data, made from the label when it is added. It never
    /// changes, so the label can.
    pub key: String,
    pub label: String,
    pub field_type: CustomType,
    /// The choices of [`CustomType::Choice`] and [`CustomType::Choices`].
    pub options: Vec<String>,
    /// The kind of record a [`CustomType::Link`] links to.
    pub link: Option<EntityKind>,
    /// New records need a value, and a value once given cannot be emptied.
    pub required: bool,
    /// What new records start with, as it is typed (`yes`, `2026-12-31`, a
    /// choice; several choices separated by commas).
    pub default: String,
    /// Shown below the field in forms.
    pub help: String,
    /// Only these roles see and change it (administrators always do);
    /// empty: everybody who sees the record.
    pub roles: Vec<Role>,
    /// Lists show it as a column (and can be filtered by it).
    pub list: bool,
    /// Hidden from forms and lists, its values kept.
    pub archived: bool,
}

impl CustomField {
    /// Does `role` see and change this field?
    pub fn visible_to(&self, role: Role) -> bool {
        role == Role::Admin || self.roles.is_empty() || self.roles.contains(&role)
    }

    /// The choice `s` names, ignoring case and spaces around it.
    pub fn option(&self, s: &str) -> Option<&str> {
        let want = s.trim().to_lowercase();
        self.options.iter().find(|o| o.trim().to_lowercase() == want).map(String::as_str)
    }

    /// The field's name in the history of a record.
    pub fn change_name(&self) -> String {
        format!("{CHANGE_PREFIX}{}", self.key)
    }

    /// A stored value as text, for lists, files and searching: several
    /// choices joined by commas, yes or no, a linked record by its title.
    pub fn text(&self, v: &Value, d: &Database) -> String {
        match v {
            Value::Null => String::new(),
            Value::String(s) => s.clone(),
            Value::Bool(b) => (if *b { "Yes" } else { "No" }).to_string(),
            Value::Number(n) if self.field_type == CustomType::Link => match (self.link, n.as_u64()) {
                (Some(kind), Some(id)) => {
                    let title = d.title_of(kind, id);
                    if title.trim().is_empty() { format!("#{id}") } else { title }
                }
                _ => n.to_string(),
            },
            Value::Number(n) => n.to_string(),
            Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            Value::Object(_) => v.to_string(),
        }
    }
}

impl Settings {
    /// The fields of your own of `kind`, in their order (archived ones too).
    pub fn custom_fields_of(&self, kind: EntityKind) -> impl Iterator<Item = &CustomField> {
        self.custom_fields.iter().filter(move |f| f.kind == kind)
    }
}

/// Can records of `kind` have fields of your own?
pub fn supports(kind: EntityKind) -> bool {
    with_type!(kind, T => T::default().custom().is_some())
}

/// The kinds of record that can have fields of your own.
pub fn kinds() -> Vec<EntityKind> {
    crate::store::kinds().filter(|k| supports(*k)).collect()
}

/// `1 customer`, `3 customers`.
fn records(kind: EntityKind, n: usize) -> String {
    let m = meta(kind);
    let word = if n == 1 { m.singular } else { m.plural };
    format!("{n} {}", word.to_lowercase())
}

fn plural(kind: EntityKind) -> String {
    meta(kind).plural.to_lowercase()
}

/// A value, shortened for a message.
fn short(v: &Value) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        _ => v.to_string(),
    };
    if s.chars().count() > 40 {
        format!("{}…", s.chars().take(40).collect::<String>())
    } else {
        s
    }
}

fn blank(s: &str) -> bool {
    s.trim().is_empty()
}

/// Are two stored values the same (numbers by their value)?
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

// ───────────────────────────── keys ─────────────────────────────

/// A key made from a label: `Key account manager` → `key_account_manager`.
/// Names that other rules read as a date or a link to a record (`…_date`,
/// `…_id`) get `_value` added, so the value is only checked as this field.
pub fn key_from_label(label: &str) -> String {
    let mut key = String::new();
    for c in label.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            key.push(c);
        } else if c.is_alphanumeric() {
            // ä → a, ß → ss; letters without a plain form are left out.
            key.extend(crate::import::norm(&c.to_string()).chars().filter(char::is_ascii_alphanumeric));
        } else if !key.is_empty() && !key.ends_with('_') {
            key.push('_');
        }
    }
    let mut key: String = key.trim_end_matches('_').chars().take(MAX_KEY - 6).collect();
    while key.ends_with('_') {
        key.pop();
    }
    if key.is_empty() {
        key = "field".into();
    }
    if key.starts_with(|c: char| c.is_ascii_digit()) {
        key = format!("f_{key}");
    }
    if crate::validation::reference(&key).is_some() || crate::validation::is_date_field(&key) {
        key.push_str("_value");
    }
    key
}

/// A key that is not `taken`: `size`, `size_2`, `size_3` …
fn unique_key(label: &str, taken: &[String]) -> String {
    let base = key_from_label(label);
    let mut key = base.clone();
    let mut n = 2;
    while taken.contains(&key) {
        key = format!("{base}_{n}");
        n += 1;
    }
    key
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY
        && key.starts_with(|c: char| c.is_ascii_lowercase())
        && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && crate::validation::reference(key).is_none()
        && !crate::validation::is_date_field(key)
}

// ───────────────────────────── the settings ─────────────────────────────

/// How many records of `kind` have a value for `key`.
fn count_values(db: &Database, kind: EntityKind, key: &str) -> usize {
    with_type!(kind, T => T::coll(db).iter().filter(|r| r.custom().is_some_and(|c| c.contains_key(key))).count())
}

/// Check and tidy the fields of your own of new company settings, against
/// the data as it is (`db`): new fields get their key; a field whose
/// records have values cannot be removed (archive it instead) or change its
/// type.
pub(crate) fn settle(fields: &mut [CustomField], db: &Database) -> Result<(), String> {
    if fields.len() > MAX_FIELDS {
        return Err(format!("There can be at most {MAX_FIELDS} fields of your own"));
    }
    for f in fields.iter_mut() {
        f.label = f.label.split_whitespace().collect::<Vec<_>>().join(" ");
        let what = meta(f.kind).plural;
        if f.label.is_empty() {
            return Err(format!("A field of your own of {} has no label", what.to_lowercase()));
        }
        if f.label.chars().count() > MAX_LABEL {
            return Err(format!("'{}': a label can have at most {MAX_LABEL} characters", f.label));
        }
        if !supports(f.kind) {
            return Err(format!("{what} cannot have fields of your own"));
        }
        if crate::schema::schema(f.kind).iter().any(|b| b.label.eq_ignore_ascii_case(&f.label)) {
            return Err(format!("{what} already have a field '{}': choose another label", f.label));
        }
        f.key = f.key.trim().to_string();
        f.help = f.help.trim().to_string();
        if f.help.chars().count() > MAX_HELP {
            return Err(format!("'{}': the help text can have at most {MAX_HELP} characters", f.label));
        }
        f.default = f.default.trim().to_string();
        let mut options: Vec<String> = Vec::new();
        for o in f.options.iter().map(|o| o.trim()).filter(|o| !o.is_empty()) {
            if !options.iter().any(|x| x.to_lowercase() == o.to_lowercase()) {
                options.push(o.to_string());
            }
        }
        f.options = options;
        if f.field_type.has_options() {
            if f.options.is_empty() {
                return Err(format!("'{}': enter its choices, one per line", f.label));
            }
            if f.options.len() > MAX_OPTIONS || f.options.iter().any(|o| o.chars().count() > MAX_OPTION) {
                return Err(format!("'{}': at most {MAX_OPTIONS} choices of up to {MAX_OPTION} characters each", f.label));
            }
        } else {
            f.options.clear();
        }
        if f.field_type == CustomType::Link {
            match f.link {
                Some(EntityKind::Comment | EntityKind::Attachment) | None => {
                    return Err(format!("'{}': choose the kind of record it links to", f.label));
                }
                Some(_) => {}
            }
        } else {
            f.link = None;
        }
        // A yes/no field always has an answer: no is one.
        if f.field_type == CustomType::YesNo {
            f.required = false;
        }
        f.roles.sort();
        f.roles.dedup();
    }
    let old = &db.settings.custom_fields;
    // Keys in use, also those of fields removed now (their key is not given again).
    let mut taken: Vec<(EntityKind, String)> =
        fields.iter().chain(old.iter()).filter(|f| !f.key.is_empty()).map(|f| (f.kind, f.key.clone())).collect();
    for f in fields.iter_mut() {
        if f.key.is_empty() {
            let of_kind: Vec<String> = taken.iter().filter(|(k, _)| *k == f.kind).map(|(_, key)| key.clone()).collect();
            f.key = unique_key(&f.label, &of_kind);
            taken.push((f.kind, f.key.clone()));
        } else if !valid_key(&f.key) && !old.iter().any(|o| o.kind == f.kind && o.key == f.key) {
            return Err(format!("'{}': '{}' cannot be the key of a field (lower case letters, digits and _)", f.label, f.key));
        }
    }
    for (i, f) in fields.iter().enumerate() {
        for g in fields[..i].iter().filter(|g| g.kind == f.kind) {
            if g.key == f.key {
                return Err(format!("Two fields of your own of {} have the key '{}'", plural(f.kind), f.key));
            }
            if g.label.to_lowercase() == f.label.to_lowercase() {
                return Err(format!("{} have two fields of your own named '{}'", meta(f.kind).plural, f.label));
            }
        }
        if !f.default.is_empty() {
            parse_text(f, &f.default, false, db).map_err(|e| format!("The default of {e}"))?;
        }
    }
    for o in old {
        let now = fields.iter().find(|f| f.kind == o.kind && f.key == o.key);
        let retyped = now.is_some_and(|n| !o.field_type.keeps_values_as(n.field_type) || (o.field_type == CustomType::Link && n.link != o.link));
        if now.is_some() && !retyped {
            continue;
        }
        let n = count_values(db, o.kind, &o.key);
        if n == 0 {
            continue;
        }
        return Err(match now {
            None => format!("'{}' has values on {}: archive it instead of removing it, so that they are kept", o.label, records(o.kind, n)),
            Some(_) => format!(
                "The type of '{}' cannot change: {} have values. Archive it and add a new field instead",
                o.label,
                records(o.kind, n)
            ),
        });
    }
    Ok(())
}

// ───────────────────────────── values ─────────────────────────────

/// A cell of an imported file, or a default as typed, as a value for `f`
/// (not checked yet: see [`normalize`]).
fn cell_value(f: &CustomField, text: &str, decimal_comma: bool) -> Result<Value, String> {
    let t = text.trim();
    let bad = |what: &str| format!("{}: '{t}' is not {what}", f.label);
    Ok(match f.field_type {
        CustomType::Number | CustomType::Money => {
            let x = crate::import::number(t, decimal_comma).ok_or_else(|| bad("a number"))?;
            json!(x)
        }
        CustomType::Date => {
            let d = crate::import::date_cell(t).ok_or_else(|| bad("a date; write it like 2026-12-31 or 31.12.2026"))?;
            Value::String(d)
        }
        CustomType::YesNo => {
            let b = crate::import::boolean(t).ok_or_else(|| bad("yes or no"))?;
            Value::Bool(b)
        }
        // Several choices, links and texts are read by `normalize`.
        CustomType::Text | CustomType::LongText | CustomType::Choice | CustomType::Choices | CustomType::Link => Value::String(t.to_string()),
    })
}

/// A value as text (an imported cell, a default) as it is stored.
pub(crate) fn parse_text(f: &CustomField, text: &str, decimal_comma: bool, db: &Database) -> Result<Option<Value>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    normalize(f, &cell_value(f, text, decimal_comma)?, db)
}

fn not_a_choice(f: &CustomField, s: &str) -> String {
    format!("{}: '{}' is not one of {}", f.label, s.trim(), f.options.join(", "))
}

/// The record a link names: its number (`17`, `#17`) or its title.
fn linked(db: &Database, kind: EntityKind, s: &str) -> Option<Id> {
    let t = s.trim();
    if let Ok(id) = t.trim_start_matches('#').parse::<Id>() {
        if with_type!(kind, T => db.get::<T>(id).is_some()) {
            return Some(id);
        }
    }
    let want = t.to_lowercase();
    db.options(kind).into_iter().find(|(_, title)| title.trim().to_lowercase() == want).map(|(id, _)| id)
}

/// The value to store for `f`, from what a form, an import or another
/// program sent: `None` when it is empty.
pub(crate) fn normalize(f: &CustomField, v: &Value, db: &Database) -> Result<Option<Value>, String> {
    use CustomType as C;
    let label = f.label.as_str();
    let out = match (f.field_type, v) {
        (_, Value::Null) => None,
        (C::Text | C::LongText, Value::String(s)) => {
            let s = match f.field_type {
                C::Text => s.split_whitespace().collect::<Vec<_>>().join(" "),
                _ => s.trim().replace("\r\n", "\n"),
            };
            let most = if f.field_type == C::Text { MAX_TEXT } else { MAX_LONG_TEXT };
            if s.chars().count() > most {
                return Err(format!("{label} can have at most {most} characters"));
            }
            if s.is_empty() { None } else { Some(Value::String(s)) }
        }
        (C::Text | C::LongText, Value::Number(n)) => Some(Value::String(n.to_string())),
        (C::Number | C::Money, Value::Number(n)) => {
            let x = n.as_f64().unwrap_or(f64::NAN);
            if !x.is_finite() || x.abs() > MAX_NUMBER {
                return Err(format!("{label} is out of range"));
            }
            let x = if f.field_type == C::Money { crate::money::round2(x) } else { x };
            Some(json!(x))
        }
        (C::Number | C::Money, Value::String(s)) if blank(s) => None,
        (C::Number | C::Money, Value::String(s)) => {
            let x = crate::import::number(s, false).ok_or_else(|| format!("{label}: '{}' is not a number", s.trim()))?;
            return normalize(f, &json!(x), db);
        }
        (C::Date, Value::String(s)) if blank(s) => None,
        (C::Date, Value::String(s)) => {
            let d = crate::import::date_cell(s).ok_or_else(|| format!("{label}: '{}' is not a valid date", s.trim()))?;
            Some(Value::String(d))
        }
        (C::YesNo, Value::Bool(b)) => Some(Value::Bool(*b)),
        (C::YesNo, Value::String(s)) if blank(s) => None,
        (C::YesNo, Value::String(s)) => {
            let b = crate::import::boolean(s).ok_or_else(|| format!("{label}: '{}' is not yes or no", s.trim()))?;
            Some(Value::Bool(b))
        }
        (C::Choice, Value::String(s)) if blank(s) => None,
        (C::Choice, Value::String(s)) => {
            let o = f.option(s).ok_or_else(|| not_a_choice(f, s))?;
            Some(Value::String(o.to_string()))
        }
        (C::Choices, Value::Array(items)) => {
            let mut chosen: Vec<&str> = Vec::new();
            for item in items {
                let s = item.as_str().ok_or_else(|| format!("{label}: choose from its choices"))?;
                if blank(s) {
                    continue;
                }
                chosen.push(f.option(s).ok_or_else(|| not_a_choice(f, s))?);
            }
            // In the order of the choices, each once.
            let list: Vec<Value> = f.options.iter().filter(|o| chosen.contains(&o.as_str())).map(|o| Value::String(o.clone())).collect();
            if list.is_empty() { None } else { Some(Value::Array(list)) }
        }
        (C::Choices, Value::String(s)) => {
            let items: Vec<Value> = s.split([',', ';', '|']).map(|x| Value::String(x.trim().to_string())).collect();
            return normalize(f, &Value::Array(items), db);
        }
        (C::Link, Value::Number(n)) => {
            let kind = f.link.ok_or_else(|| format!("{label}: choose the kind of record it links to"))?;
            let id = n.as_u64().filter(|id| *id > 0).ok_or_else(|| format!("{label}: choose a record"))?;
            if !with_type!(kind, T => db.get::<T>(id).is_some()) {
                return Err(format!("{label} refers to a {} that does not exist", meta(kind).singular.to_lowercase()));
            }
            Some(json!(id))
        }
        (C::Link, Value::String(s)) if blank(s) => None,
        (C::Link, Value::String(s)) => {
            let kind = f.link.ok_or_else(|| format!("{label}: choose the kind of record it links to"))?;
            let id = linked(db, kind, s).ok_or_else(|| format!("{label}: there is no {} '{}'", meta(kind).singular.to_lowercase(), s.trim()))?;
            Some(json!(id))
        }
        _ => return Err(format!("{label}: '{}' is not a valid value", short(v))),
    };
    Ok(out)
}

/// A record as `user` saves it (a form or an import; `None`: the company
/// itself): the values of the fields of your own they may not see or
/// change, of archived fields and those not sent stay as they are stored;
/// the others are checked and tidied. A new record gets the defaults of the
/// fields it comes without. A required field needs a value in a new record,
/// and once it has one it cannot be emptied.
pub(crate) fn check_input(db: &Database, user: Option<&User>, kind: EntityKind, record: &mut Value) -> Result<(), String> {
    let Some(obj) = record.as_object_mut() else { return Ok(()) };
    if !supports(kind) {
        obj.remove("custom");
        return Ok(());
    }
    let id = obj.get("id").and_then(Value::as_u64).filter(|id| *id != 0);
    let stored: CustomValues = match id {
        Some(id) => with_type!(kind, T => db.get::<T>(id).and_then(|r| r.custom().cloned())).unwrap_or_default(),
        None => CustomValues::new(),
    };
    let sent = match obj.remove("custom") {
        None => None,
        Some(Value::Null) => Some(serde_json::Map::new()),
        Some(Value::Object(m)) => Some(m),
        Some(_) => return Err("The values of the fields of your own are not readable".into()),
    };
    let fields: Vec<&CustomField> = db.settings.custom_fields_of(kind).collect();
    if let Some(k) = sent.as_ref().and_then(|m| m.keys().find(|k| !fields.iter().any(|f| f.key == **k))) {
        return Err(format!("'{k}' is not a field of your own of {}", plural(kind)));
    }
    let role = user.map_or(Role::Admin, |u| u.role);
    let is_new = id.is_none();
    let mut out = stored.clone();
    for f in fields.iter().filter(|f| !f.archived) {
        let may = f.visible_to(role);
        let was = stored.get(&f.key);
        let given = if may { sent.as_ref().and_then(|m| m.get(&f.key)) } else { None };
        match given {
            Some(v) if !was.is_some_and(|w| same_value(w, v)) => {
                // A link is looked up by its title: only to records the person
                // may see, so it cannot tell them whether others exist.
                if let (Some(u), CustomType::Link, Some(target)) = (user, f.field_type, f.link) {
                    if u.role != Role::Admin && !db.user_sees(u, target) {
                        return Err(format!("{}: you cannot link to {}", f.label, plural(target)));
                    }
                }
                match normalize(f, v, db)? {
                    Some(x) => {
                        out.insert(f.key.clone(), x);
                    }
                    None => {
                        out.remove(&f.key);
                    }
                }
            }
            Some(_) => {}
            None if is_new && !f.default.is_empty() => {
                if let Some(x) = parse_text(f, &f.default, false, db)? {
                    out.insert(f.key.clone(), x);
                }
            }
            None => {}
        }
        if may && f.required && !out.contains_key(&f.key) && (is_new || was.is_some()) {
            return Err(format!("{} is required", f.label));
        }
    }
    if !out.is_empty() {
        let values = serde_json::to_value(&out).map_err(|e| e.to_string())?;
        obj.insert("custom".into(), values);
    }
    Ok(())
}

/// Central validation of a record that was added or changed (`old`: as it
/// was): each value that changed belongs to a field of its kind and is
/// stored as that field keeps it.
pub(crate) fn check_stored(db: &Database, kind: EntityKind, new: Option<&CustomValues>, old: Option<&CustomValues>, out: &mut Vec<String>) {
    let Some(new) = new else { return };
    for (key, v) in new {
        if old.and_then(|o| o.get(key)).is_some_and(|o| same_value(o, v)) {
            continue;
        }
        let Some(f) = db.settings.custom_fields_of(kind).find(|f| f.key == *key) else {
            out.push(format!("'{key}' is not a field of your own of {}", plural(kind)));
            continue;
        };
        // A link may point to a record deleted since (deleting does not look
        // at fields of your own): it shows as `#id`, and a restored backup
        // or a copied record keeps it. Forms check that new links exist.
        if f.field_type == CustomType::Link && v.as_u64().is_some_and(|id| id > 0) {
            continue;
        }
        match normalize(f, v, db) {
            Ok(Some(x)) if same_value(&x, v) => {}
            Ok(_) => out.push(format!("{}: '{}' is not stored as this field keeps it", f.label, short(v))),
            Err(e) => out.push(e),
        }
    }
}

// ───────────────────────────── imports ─────────────────────────────

/// The columns of an imported file that fill fields of your own of `kind`
/// (by label or key), with their position; notes them in `matches`.
/// Fields `user` may not change are left out.
pub(crate) fn import_columns(db: &Database, user: &User, kind: EntityKind, headers: &[String], matches: &mut [ColumnMatch]) -> Vec<(CustomField, usize)> {
    let mut out: Vec<(CustomField, usize)> = Vec::new();
    if !supports(kind) {
        return out;
    }
    let fields: Vec<&CustomField> = db.settings.custom_fields_of(kind).filter(|f| !f.archived).collect();
    for (h, header) in headers.iter().enumerate() {
        let name = crate::import::norm(header);
        if name.is_empty() {
            continue;
        }
        let Some(f) = fields.iter().find(|f| crate::import::norm(&f.label) == name || crate::import::norm(&f.key) == name) else { continue };
        let column = header.trim();
        // The column was not taken by one of the record's own fields.
        let Some(m) = matches.iter_mut().find(|m| m.column == column && m.field.is_empty() && m.note.starts_with("not a column")) else { continue };
        if out.iter().any(|(g, _)| g.key == f.key) {
            m.note = format!("{} is read from an earlier column: left out", f.label);
        } else if !f.visible_to(user.role) {
            m.note = "left out: your role may not change this field".into();
        } else {
            m.field = f.label.clone();
            m.note.clear();
            out.push(((*f).clone(), h));
        }
    }
    out
}

/// Put the cells of the fields of your own of one imported row into the
/// record `v` (empty cells keep what is stored).
pub(crate) fn fill_from_row(cols: &[(CustomField, usize)], row: &[String], decimal_comma: bool, v: &mut Value) -> Result<(), String> {
    for (f, at) in cols {
        let Some(cell) = row.get(*at).map(|c| c.trim()) else { continue };
        // A spreadsheet's protection against formulas ('=…) is not part of the value.
        let cell = match cell.strip_prefix('\'') {
            Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest,
            _ => cell,
        };
        if cell.is_empty() {
            continue;
        }
        let x = cell_value(f, cell, decimal_comma)?;
        if !v.get("custom").is_some_and(Value::is_object) {
            v["custom"] = json!({});
        }
        if let Some(m) = v["custom"].as_object_mut() {
            m.insert(f.key.clone(), x);
        }
    }
    Ok(())
}

// ───────────────────────────── the data ─────────────────────────────

impl Database {
    /// The defaults of the fields of your own, for a new record (`v`).
    pub(crate) fn custom_defaults(&self, kind: EntityKind, v: &mut Value) {
        let mut values = CustomValues::new();
        for f in self.settings.custom_fields_of(kind).filter(|f| !f.archived && !f.default.is_empty()) {
            if let Ok(Some(x)) = parse_text(f, &f.default, false, self) {
                values.insert(f.key.clone(), x);
            }
        }
        if !values.is_empty() && v.is_object() {
            v["custom"] = json!(values);
        }
    }

    /// Leave the fields of your own that `role` may not see out of `d` (a
    /// copy of this data, or a part of it): their values, and their
    /// definitions in the settings, whose label and choices tell what is kept.
    /// Only administrators change the settings, and they keep all.
    pub(crate) fn hide_custom(&self, d: &mut Database, role: Role) {
        if role == Role::Admin {
            return;
        }
        d.settings.custom_fields.retain(|f| f.visible_to(role));
        let mut hidden: BTreeMap<EntityKind, Vec<&str>> = BTreeMap::new();
        for f in self.settings.custom_fields.iter().filter(|f| !f.visible_to(role)) {
            hidden.entry(f.kind).or_default().push(f.key.as_str());
        }
        // Only the records that have such a value are copied and changed.
        for (kind, keys) in hidden {
            with_type!(kind, T => {
                T::coll_mut(d).update_where(
                    |r: &T| r.custom().is_some_and(|c| keys.iter().any(|k| c.contains_key(*k))),
                    |r: &mut T| {
                        if let Some(c) = r.custom_mut() {
                            c.retain(|k, _| !keys.contains(&k.as_str()));
                        }
                    },
                );
            });
        }
    }

    /// Is `field` (of the history of a record of `kind`) a field of your own
    /// that `role` may not see?
    pub fn hides_custom_change(&self, role: Role, kind: EntityKind, field: &str) -> bool {
        field.strip_prefix(CHANGE_PREFIX).is_some_and(|key| self.settings.custom_fields_of(kind).any(|f| f.key == key && !f.visible_to(role)))
    }

    /// The label of a field in the history of a record of `kind`: a field of
    /// your own by its label, others as they are named.
    pub fn change_label(&self, kind: EntityKind, field: &str) -> String {
        match field.strip_prefix(CHANGE_PREFIX) {
            Some(key) => self
                .settings
                .custom_fields_of(kind)
                .find(|f| f.key == key)
                .map(|f| f.label.clone())
                .unwrap_or_else(|| crate::schema::humanize(key)),
            None => crate::schema::humanize(field),
        }
    }
}

/// A record (as JSON) with the values of its fields of your own also as
/// `custom.<key>`, the way lists and reports read a field: several choices
/// as one text. `None`: the record has none, read it as it is.
pub fn flatten(d: &Database, kind: EntityKind, v: &Value) -> Option<Value> {
    let m = v.get("custom").and_then(Value::as_object).filter(|m| !m.is_empty() && v.is_object())?;
    let mut flat = v.clone();
    for f in d.settings.custom_fields_of(kind) {
        let Some(x) = m.get(&f.key) else { continue };
        let x = match (f.field_type, x) {
            (CustomType::Choices, Value::Array(_)) => Value::String(f.text(x, d)),
            _ => x.clone(),
        };
        flat[f.change_name().as_str()] = x;
    }
    Some(flat)
}

/// The values of a record's fields of your own as one text (lower case),
/// to search in.
pub fn search_text(d: &Database, kind: EntityKind, v: &Value) -> String {
    let Some(m) = v.get("custom").and_then(Value::as_object) else { return String::new() };
    d.settings
        .custom_fields_of(kind)
        .filter_map(|f| m.get(&f.key).map(|x| f.text(x, d).to_lowercase()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_from_labels_and_avoid_names_read_as_dates_or_links() {
        assert_eq!(key_from_label("Key account manager"), "key_account_manager");
        assert_eq!(key_from_label("  Größe (cm) "), "grosse_cm");
        assert_eq!(key_from_label("Start date"), "start_date_value");
        assert_eq!(key_from_label("Customer ID"), "customer_id_value");
        assert_eq!(key_from_label("2nd phone"), "f_2nd_phone");
        assert_eq!(key_from_label("!!!"), "field");
        assert_eq!(unique_key("Size", &["size".to_string(), "size_2".to_string()]), "size_3");
        assert!(valid_key("size") && !valid_key("Size") && !valid_key("due_date") && !valid_key("owner_id"));
    }

    fn choice() -> CustomField {
        CustomField {
            kind: EntityKind::Customer,
            key: "tier".into(),
            label: "Tier".into(),
            field_type: CustomType::Choice,
            options: vec!["Gold".into(), "Silver".into()],
            ..Default::default()
        }
    }

    #[test]
    fn values_are_checked_and_tidied() {
        let db = Database::default();
        let f = choice();
        assert_eq!(normalize(&f, &json!("gold "), &db).unwrap(), Some(json!("Gold")));
        assert!(normalize(&f, &json!("Bronze"), &db).unwrap_err().contains("not one of Gold, Silver"));
        assert_eq!(normalize(&f, &json!(""), &db).unwrap(), None);
        let several = CustomField { field_type: CustomType::Choices, ..choice() };
        assert_eq!(normalize(&several, &json!("silver, Gold, gold"), &db).unwrap(), Some(json!(["Gold", "Silver"])));
        let money = CustomField { field_type: CustomType::Money, options: Vec::new(), ..choice() };
        assert_eq!(normalize(&money, &json!(12.3456), &db).unwrap(), Some(json!(12.35)));
        assert!(normalize(&money, &json!("abc"), &db).is_err());
        let date = CustomField { field_type: CustomType::Date, options: Vec::new(), ..choice() };
        assert_eq!(normalize(&date, &json!("31.12.2026"), &db).unwrap(), Some(json!("2026-12-31")));
        let yes = CustomField { field_type: CustomType::YesNo, options: Vec::new(), ..choice() };
        assert_eq!(normalize(&yes, &json!("ja"), &db).unwrap(), Some(json!(true)));
        let link = CustomField { field_type: CustomType::Link, link: Some(EntityKind::Customer), options: Vec::new(), ..choice() };
        assert!(normalize(&link, &json!(4711), &db).unwrap_err().contains("does not exist"));
    }
}
