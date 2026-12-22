//! Customers, contacts and quotations: what sales and CRM need around the
//! records themselves.
//!
//! * **Settings** ([`SalesSettings`]): customer and vendor numbers, how long
//!   quotations are valid, the pipeline stages, the default language of
//!   documents and how long personal data is kept.
//! * **Numbers** for customers and vendors, from a format like `C-{seq:5}`.
//! * **Addresses**: a customer's billing and shipping addresses, copied as
//!   text onto its quotes, orders and invoices, so that an issued document
//!   keeps the address it was sent to.
//! * **Quotations**: validity, expiry and revisions (versions).
//! * **Merging duplicates** of customers, vendors, contacts and leads.
//! * **Personal data** of contacts and leads: export, anonymization and a
//!   retention period run by the daily jobs.
//! * **Meetings** as calendar files (`.ics`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::records::{with_type, Hooks, Record};
use crate::store::kinds;
use crate::util::{add_months, canonical_date};

pub const DEFAULT_CUSTOMER_NUMBER: &str = "C-{seq:5}";
pub const DEFAULT_VENDOR_NUMBER: &str = "V-{seq:5}";
/// Personal data is kept at most this long by the retention rule (months).
pub const MAX_RETENTION_MONTHS: u32 = 1200;

/// A stage of the sales pipeline as the company uses it. The stages
/// themselves are fixed (the forecast categories follow them: see
/// [`OppStage::forecast_category`]); their names, default probabilities and
/// whether the open ones are used are the company's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageSetting {
    pub stage: OppStage,
    /// The name shown on the board and in reports (empty: the standard name).
    pub label: String,
    /// The win probability a deal gets in this stage, in percent. Closed
    /// stages are always 100 (won) and 0 (lost).
    pub probability: f64,
    /// Open stages can be left out of the pipeline. Deals already in such a
    /// stage stay there and still count.
    pub used: bool,
}

impl Default for StageSetting {
    fn default() -> Self {
        StageSetting { stage: OppStage::Prospecting, label: String::new(), probability: OppStage::Prospecting.probability(), used: true }
    }
}

/// Company settings for sales and CRM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SalesSettings {
    /// Customer numbers: `{seq}` or `{seq:5}` and the year tokens of
    /// document numbers. Empty: customers are not numbered.
    pub customer_number_format: String,
    pub vendor_number_format: String,
    /// New quotations are valid this many days (0: no validity date).
    pub quote_validity_days: u32,
    /// The pipeline stages: names, probabilities, which open ones are used.
    pub stages: Vec<StageSetting>,
    /// The language of documents and e-mails for customers without one.
    pub default_language: String,
    /// Contacts and leads with no activity for this many months are
    /// anonymized by the daily job (0: never).
    pub personal_data_retention_months: u32,
    /// A credit note only (no goods back) may credit more than is still
    /// open to credit on its invoice; the excess becomes customer credit.
    /// Off: credits stay within the invoice total less earlier credits.
    pub credit_notes_above_invoice: bool,
    /// Service requests, changes of details and returns one customer portal
    /// account may send in a day (1 to [`MAX_PORTAL_REQUESTS`]).
    pub portal_requests_per_day: u32,
}

/// Requests a portal account may send in a day, unless the company chose otherwise.
pub const PORTAL_REQUESTS_PER_DAY: u32 = 10;
/// The most the company can allow.
pub const MAX_PORTAL_REQUESTS: u32 = 1000;

impl Default for SalesSettings {
    fn default() -> Self {
        SalesSettings {
            customer_number_format: DEFAULT_CUSTOMER_NUMBER.into(),
            vendor_number_format: DEFAULT_VENDOR_NUMBER.into(),
            quote_validity_days: 30,
            stages: default_stages(),
            default_language: "en".into(),
            personal_data_retention_months: 0,
            credit_notes_above_invoice: false,
            portal_requests_per_day: PORTAL_REQUESTS_PER_DAY,
        }
    }
}

/// Every stage with its standard name and probability.
pub fn default_stages() -> Vec<StageSetting> {
    OppStage::ALL
        .iter()
        .filter_map(|s| OppStage::parse(s))
        .map(|stage| StageSetting { stage, label: String::new(), probability: stage.probability(), used: true })
        .collect()
}

/// Why the sales settings cannot be saved, if they cannot.
pub(crate) fn check_sales_settings(s: &SalesSettings) -> Result<(), String> {
    crate::numbering::check_number_format("customer", &s.customer_number_format)?;
    crate::numbering::check_number_format("vendor", &s.vendor_number_format)?;
    if s.quote_validity_days > 3650 {
        return Err("Quotations can be valid for at most 3650 days".into());
    }
    if !(1..=MAX_PORTAL_REQUESTS).contains(&s.portal_requests_per_day) {
        return Err(format!("A portal account can be allowed 1 to {MAX_PORTAL_REQUESTS} requests a day"));
    }
    if s.personal_data_retention_months > MAX_RETENTION_MONTHS {
        return Err(format!("Personal data can be kept for at most {MAX_RETENTION_MONTHS} months by the retention rule"));
    }
    if !s.default_language.is_empty() && crate::lang::language_name(&s.default_language).is_none() {
        return Err(format!("'{}' is not a document language JERP knows", s.default_language));
    }
    for (i, st) in s.stages.iter().enumerate() {
        if s.stages[..i].iter().any(|o| o.stage == st.stage) {
            return Err(format!("The stage {} is listed twice", crate::schema::humanize(st.stage.as_str())));
        }
        if !(0.0..=100.0).contains(&st.probability) {
            return Err(format!("The probability of the stage {} must be between 0 and 100 %", crate::schema::humanize(st.stage.as_str())));
        }
        if st.label.chars().count() > 40 {
            return Err("A stage name can be at most 40 characters long".into());
        }
    }
    if !s.stages.is_empty() && !s.stages.iter().any(|x| !x.stage.is_closed() && x.used) {
        return Err("Keep at least one open stage in the pipeline".into());
    }
    Ok(())
}

/// The kinds of records that can be merged.
pub const MERGEABLE: [EntityKind; 4] = [EntityKind::Customer, EntityKind::Contact, EntityKind::Lead, EntityKind::Vendor];

/// Fields a merge never copies from the record that goes.
const NOT_MERGED: &[&str] = &["id", "credit_limit", "status", "converted_on", "anonymized_on", "contact_id", "opportunity_id"];

/// Point every reference to `(kind, from)` in a record (as JSON, its lines
/// included) at `to`. Returns whether anything changed.
fn repoint(v: &mut Value, kind: EntityKind, from: Id, to: Id) -> bool {
    match v {
        Value::Object(map) => {
            let mut changed = false;
            for (k, x) in map.iter_mut() {
                let is_ref = x.as_u64() == Some(from) && crate::validation::reference(k) == Some(kind);
                if is_ref {
                    *x = json!(to);
                    changed = true;
                } else if x.is_object() || x.is_array() {
                    changed |= repoint(x, kind, from, to);
                }
            }
            changed
        }
        Value::Array(items) => items.iter_mut().fold(false, |c, x| repoint(x, kind, from, to) | c),
        _ => false,
    }
}

/// Is a value empty, so that a merge may fill it?
fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Number(n) => n.as_f64() == Some(0.0),
        _ => false,
    }
}

/// `SO-00012-v3` → `SO-00012`.
fn base_number(number: &str) -> &str {
    match number.rsplit_once("-v") {
        Some((base, v)) if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => number,
    }
}

/// Text of a calendar file: `\`, `;`, `,` and line breaks escaped.
fn ics_text(s: &str) -> String {
    s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace('\n', "\\n").replace('\r', "")
}

/// A line of a calendar file, folded after 74 bytes as the format asks.
fn ics_line(out: &mut String, line: &str) {
    let mut width = 0;
    for c in line.chars() {
        if width + c.len_utf8() > 74 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += c.len_utf8();
    }
    out.push_str("\r\n");
}

impl Database {
    // ───────────────────────── pipeline stages ─────────────────────────

    fn stage_setting(&self, stage: OppStage) -> Option<&StageSetting> {
        self.settings.sales.stages.iter().find(|s| s.stage == stage)
    }

    /// The win probability of a stage: the company's, or the standard one.
    pub fn stage_probability(&self, stage: OppStage) -> f64 {
        match stage {
            OppStage::ClosedWon => 100.0,
            OppStage::ClosedLost => 0.0,
            s => self.stage_setting(s).map_or(s.probability(), |x| x.probability.clamp(0.0, 100.0)),
        }
    }

    /// The name of a stage as the company calls it.
    pub fn stage_label(&self, stage: OppStage) -> String {
        match self.stage_setting(stage).map(|s| s.label.trim()).filter(|l| !l.is_empty()) {
            Some(l) => l.to_string(),
            None => crate::schema::humanize(stage.as_str()),
        }
    }

    /// The company's name of a pipeline stage given as text (`"Proposal"`),
    /// as [`Database::stage_label`]; any other text is humanized.
    pub fn stage_name(&self, stage: &str) -> String {
        match OppStage::parse(stage) {
            Some(s) => self.stage_label(s),
            None => crate::schema::humanize(stage),
        }
    }

    /// Is the stage part of the company's pipeline? (Closed stages always are.)
    pub fn stage_used(&self, stage: OppStage) -> bool {
        stage.is_closed() || self.stage_setting(stage).is_none_or(|s| s.used)
    }

    // ───────────────────────── numbers and addresses ─────────────────────────

    /// The number the next customer (or vendor) gets: the first of the
    /// company's format not yet in use. Empty when the format is empty.
    pub(crate) fn partner_number(&self, vendor: bool, today: &str) -> String {
        let format = if vendor { &self.settings.sales.vendor_number_format } else { &self.settings.sales.customer_number_format };
        let format = format.trim();
        if format.is_empty() {
            return String::new();
        }
        let taken = |n: &str| if vendor { self.vendors.iter().any(|v| v.number == n) } else { self.customers.iter().any(|c| c.number == n) };
        let count = if vendor {
            self.vendors.iter().filter(|v| !v.number.is_empty()).count() as u64
        } else {
            self.customers.iter().filter(|c| !c.number.is_empty()).count() as u64
        };
        let mut seq = count + 1;
        loop {
            let number = crate::numbering::format_number(format, today, seq);
            // A format without {seq} gives the same number every time.
            if !taken(&number) || seq > count + 100_000 {
                return number;
            }
            seq += 1;
        }
    }

    /// The language of documents for a customer: its own, or the company's.
    pub fn document_language(&self, customer: Option<Id>) -> &'static str {
        let own = customer.and_then(|c| self.get::<Customer>(c)).map(|c| c.language.as_str()).unwrap_or("");
        let code = if own.trim().is_empty() { self.settings.sales.default_language.as_str() } else { own };
        crate::lang::code(code)
    }

    /// A customer's address of a kind as printed: the default one of that
    /// kind, else the first; billing falls back to the customer's main
    /// address. Empty when there is none.
    pub fn address_text(&self, customer: Option<Id>, kind: AddressKind) -> String {
        let Some(c) = customer.and_then(|c| self.get::<Customer>(c)) else { return String::new() };
        let of_kind = || c.addresses.iter().filter(|a| a.kind == kind);
        if let Some(a) = of_kind().find(|a| a.is_default).or_else(|| of_kind().next()) {
            return a.text(&c.name);
        }
        if kind != AddressKind::Billing {
            return String::new();
        }
        let place = format!("{} {}", c.city.trim(), c.country.trim()).trim().to_string();
        [c.name.trim(), c.address.trim(), place.as_str()].iter().filter(|l| !l.is_empty()).copied().collect::<Vec<_>>().join("\n")
    }

    /// Complete the customer side of a quote, order or invoice: the contact
    /// must work for the customer; the salesperson, bill-to and ship-to
    /// addresses come from the customer when empty.
    pub(crate) fn complete_parties(
        &self,
        customer: Option<Id>,
        contact: Option<Id>,
        owner: &mut Option<Id>,
        billing: &mut String,
        shipping: &mut String,
    ) -> Result<(), String> {
        let Some(c) = customer.and_then(|c| self.get::<Customer>(c)) else { return Ok(()) };
        if let Some(p) = contact.and_then(|p| self.get::<Contact>(p)) {
            if p.customer_id.is_some_and(|x| x != c.id) {
                return Err(format!("{} works for another customer", p.full_name()));
            }
        }
        if owner.is_none() {
            *owner = c.owner_id;
        }
        if billing.trim().is_empty() {
            *billing = self.address_text(customer, AddressKind::Billing);
        }
        if shipping.trim().is_empty() {
            *shipping = self.address_text(customer, AddressKind::Shipping);
        }
        Ok(())
    }

    // ───────────────────────── quotations ─────────────────────────

    /// Replace a quotation by a new version: a copy dated today, with a new
    /// validity, numbered like the first (`SO-00012-v2`). The old version is
    /// kept as superseded, and a deal it came from follows the new one.
    pub(crate) fn revise_quote(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let old = self.get::<SalesOrder>(id).cloned().ok_or("Quotation not found")?;
        if !matches!(old.status, OrderStatus::Quotation | OrderStatus::Expired) {
            return Err(format!("{} is not an open or expired quotation: only those can be revised", old.number));
        }
        let version = old.version.max(1) + 1;
        let number = format!("{}-v{version}", base_number(&old.number));
        let new = SalesOrder {
            id: 0,
            number: number.clone(),
            date: ctx.today.clone(),
            valid_until: String::new(),
            status: OrderStatus::Quotation,
            invoice_id: None,
            version,
            supersedes_id: None,
            superseded_by_id: None,
            ..old.clone()
        };
        let new_id = self.insert(new)?;
        if let Some(n) = self.get_mut::<SalesOrder>(new_id) {
            n.supersedes_id = Some(id);
            n.version = version;
        }
        if let Some(o) = self.get_mut::<SalesOrder>(id) {
            o.status = OrderStatus::Superseded;
            o.superseded_by_id = Some(new_id);
        }
        self.opportunities.update_where(|o| o.quote_id == Some(id), |o| o.quote_id = Some(new_id));
        Ok(Outcome::new(format!("{} revised: version {version} is {number}", old.number), Some(EntityKind::SalesOrder), Some(new_id)))
    }

    /// Quotations whose validity ended before `date` (empty: today) expire.
    pub(crate) fn expire_quotes(&mut self, ctx: &Ctx, date: &str) -> Result<Outcome, String> {
        let day = match date.trim() {
            "" => ctx.today.clone(),
            d => canonical_date(d).ok_or_else(|| format!("'{d}' is not a date"))?,
        };
        let n = self.sales_orders.update_where(
            // One the customer accepted in the portal in time waits to be confirmed.
            |q| q.status == OrderStatus::Quotation && q.accepted_at.is_empty() && !q.valid_until.is_empty() && q.valid_until.as_str() < day.as_str(),
            |q| q.status = OrderStatus::Expired,
        );
        if n == 0 {
            return Err("No quotation has run out".into());
        }
        Ok(Outcome::new(format!("{n} quotation(s) expired"), Some(EntityKind::SalesOrder), None))
    }

    // ───────────────────────── merging duplicates ─────────────────────────

    /// Why two records cannot be merged, if they cannot.
    fn merge_blocker(&self, kind: EntityKind, keep: Id, other: Id) -> Option<String> {
        let posted = |s: InvoiceStatus| s != InvoiceStatus::Draft;
        match kind {
            EntityKind::Customer => {
                let (a, b) = (self.get::<Customer>(keep)?, self.get::<Customer>(other)?);
                let sold = |c: Id| self.invoices.iter().any(|i| i.customer_id == Some(c) && posted(i.status));
                (a.tax_position != b.tax_position && sold(keep) && sold(other)).then(|| {
                    format!("{} and {} are taxed differently and both have posted invoices. Correct the tax position of the wrong one first", a.name, b.name)
                })
            }
            EntityKind::Vendor => {
                let (a, b) = (self.get::<Vendor>(keep)?, self.get::<Vendor>(other)?);
                let billed = |v: Id| self.bills.iter().any(|x| x.vendor_id == Some(v) && posted(x.status));
                (a.tax_position != b.tax_position && billed(keep) && billed(other)).then(|| {
                    format!("{} and {} are taxed differently and both have posted bills. Correct the tax position of the wrong one first", a.name, b.name)
                })
            }
            EntityKind::Contact => {
                let (a, b) = (self.get::<Contact>(keep)?, self.get::<Contact>(other)?);
                match (a.customer_id, b.customer_id) {
                    (Some(x), Some(y)) if x != y => Some("The two contacts work for different customers. Merge the customers first, or move one contact".into()),
                    _ => None,
                }
            }
            EntityKind::Lead => {
                let (a, b) = (self.get::<Lead>(keep)?, self.get::<Lead>(other)?);
                if b.status == LeadStatus::Converted && a.status == LeadStatus::Converted {
                    Some("Both leads have been converted: merge their customers and contacts instead".into())
                } else if b.status == LeadStatus::Converted {
                    Some("The lead to remove has been converted: keep it and merge the other one into it".into())
                } else {
                    None
                }
            }
            _ => Some("Only customers, vendors, contacts and leads can be merged".into()),
        }
    }

    /// Merge record `other` into `keep` (both of `kind`): everything that
    /// refers to `other` (documents, contacts, activities, deals, cases,
    /// contracts, comments, attached files …) moves to `keep`, and `other`
    /// is removed. `keep` keeps its values; with `fill_empty` its empty
    /// fields take the values of `other` (never the credit limit). A
    /// customer gets the other's addresses too.
    pub(crate) fn merge_records(&mut self, ctx: &Ctx, kind: EntityKind, keep: Id, other: Id, fill_empty: bool) -> Result<Outcome, String> {
        if !MERGEABLE.contains(&kind) {
            return Err("Only customers, vendors, contacts and leads can be merged".into());
        }
        if keep == other {
            return Err("Choose two different records to merge".into());
        }
        let name = crate::schema::meta(kind).singular.to_lowercase();
        let (Some(mut survivor), Some(gone)) = (self.get_value(kind, keep), self.get_value(kind, other)) else {
            return Err(format!("The {name} to merge no longer exists"));
        };
        if let Some(why) = self.merge_blocker(kind, keep, other) {
            return Err(why);
        }
        let (keep_title, gone_title) = (self.title_of(kind, keep), self.title_of(kind, other));

        // 1. Everything that refers to the record that goes.
        let mut moved = 0usize;
        for k in kinds() {
            with_type!(k, T => {
                let hits: Vec<(usize, T)> = T::coll(self)
                    .iter()
                    .enumerate()
                    .filter_map(|(i, r)| {
                        let mut v = serde_json::to_value(r).ok()?;
                        if !repoint(&mut v, kind, other, keep) {
                            return None;
                        }
                        serde_json::from_value::<T>(v).ok().map(|n| (i, n))
                    })
                    .collect();
                moved += hits.len();
                for (i, n) in hits {
                    *T::coll_mut(self).at_mut(i) = n;
                }
            });
        }
        let on_other = |rk: EntityKind, rid: Id| rk == kind && rid == other;
        moved += self.comments.update_where(|c| on_other(c.record_kind, c.record_id), |c| c.record_id = keep);
        moved += self.attachments.update_where(|a| on_other(a.record_kind, a.record_id), |a| a.record_id = keep);
        if kind == EntityKind::Contact {
            moved += self.activities.update_where(
                |a| a.attendee_ids.contains(&other),
                |a| {
                    a.attendee_ids.retain(|x| *x != other && *x != keep);
                    if a.contact_id != Some(keep) {
                        a.attendee_ids.push(keep);
                    }
                },
            );
        }

        // 2. The record that goes.
        with_type!(kind, T => T::coll_mut(self).retain(|r| r.id() != other));

        // 3. The values of the one that stays.
        if fill_empty {
            if let (Value::Object(s), Value::Object(g)) = (&mut survivor, &gone) {
                for (k, v) in g {
                    if NOT_MERGED.contains(&k.as_str()) || v.is_boolean() || empty(v) {
                        continue;
                    }
                    if s.get(k).is_none_or(empty) {
                        s.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        if kind == EntityKind::Customer {
            let mine: Vec<Address> = serde_json::from_value(survivor["addresses"].clone()).unwrap_or_default();
            let theirs: Vec<Address> = serde_json::from_value(gone["addresses"].clone()).unwrap_or_default();
            let mut all = mine.clone();
            for a in theirs {
                let same = |x: &Address| x.kind == a.kind && x.street.trim().eq_ignore_ascii_case(a.street.trim()) && x.city.trim().eq_ignore_ascii_case(a.city.trim());
                if !all.iter().any(same) {
                    all.push(Address { is_default: a.is_default && !mine.iter().any(|m| m.kind == a.kind && m.is_default), ..a });
                }
            }
            survivor["addresses"] = json!(all);
        }
        let note_key = match kind {
            EntityKind::Lead => "description",
            _ => "notes",
        };
        let persons = matches!(kind, EntityKind::Contact | EntityKind::Lead);
        let note = if persons { format!("Merged with {name} #{other} on {}", ctx.today) } else { format!("Merged with {gone_title} on {}", ctx.today) };
        let before = survivor.get(note_key).and_then(Value::as_str).unwrap_or("").trim().to_string();
        survivor[note_key] = json!(if before.is_empty() { note } else { format!("{before}\n{note}") });
        with_type!(kind, T => {
            let mut rec: T = serde_json::from_value(survivor).map_err(|e| format!("Invalid data: {e}"))?;
            rec.check(self)?;
            if let Some(slot) = self.get_mut::<T>(keep) {
                *slot = rec;
            }
        });
        // The audit log is kept for good: it names people by number only.
        let message = if persons {
            format!("Merged {name} #{other} into #{keep}: {moved} record(s) moved")
        } else {
            format!("Merged {gone_title} into {keep_title}: {moved} record(s) moved")
        };
        Ok(Outcome::new(message, Some(kind), Some(keep)))
    }

    // ───────────────────────── personal data ─────────────────────────

    /// Everything JERP stores about a contact or lead, as JSON: the record,
    /// its activities, comments, deals, cases and documents (by name), and
    /// the documents addressed to the person.
    pub fn personal_data(&self, kind: EntityKind, id: Id) -> Result<Value, String> {
        let record = match kind {
            EntityKind::Contact | EntityKind::Lead => self.get_value(kind, id).ok_or("Not found")?,
            _ => return Err("Personal data is exported for contacts and leads".into()),
        };
        let s = Some(id);
        let mine = |a: &&Activity| match kind {
            EntityKind::Contact => a.contact_id == s || a.attendee_ids.contains(&id),
            _ => a.lead_id == s,
        };
        let activities: Vec<Value> = self.activities.iter().filter(mine).filter_map(|a| serde_json::to_value(a).ok()).collect();
        let comments: Vec<Value> = self
            .comments
            .iter()
            .filter(|c| c.record_kind == kind && c.record_id == id)
            .map(|c| json!({"at": c.at, "author": c.author, "text": c.body}))
            .collect();
        let documents: Vec<Value> = self
            .attachments
            .iter()
            .filter(|a| a.record_kind == kind && a.record_id == id)
            .map(|a| json!({"name": a.name, "uploaded_on": a.uploaded_on, "category": a.category}))
            .collect();
        let mut related = Vec::new();
        if kind == EntityKind::Contact {
            related.extend(self.opportunities.iter().filter(|o| o.contact_id == s).map(|o| json!({"opportunity": o.title(), "stage": o.stage})));
            related.extend(self.cases.iter().filter(|c| c.contact_id == s).map(|c| json!({"case": c.title(), "opened_on": c.opened_on})));
            related.extend(self.sales_orders.iter().filter(|o| o.contact_id == s).map(|o| json!({"quote_or_order": o.number, "date": o.date})));
            related.extend(self.invoices.iter().filter(|i| i.contact_id == s).map(|i| json!({"invoice": i.title(), "date": i.date})));
            if let Some(c) = self.get::<Contact>(id).and_then(|c| c.customer_id) {
                related.push(json!({"works_for": self.title_of(EntityKind::Customer, c)}));
            }
        }
        Ok(json!({
            "kind": kind,
            "record": record,
            "activities": activities,
            "comments": comments,
            "documents": documents,
            "related": related,
            "company": self.settings.company_name,
        }))
    }

    /// [`personal_data`](Self::personal_data) as a table: section, field, value.
    pub fn personal_data_csv(&self, kind: EntityKind, id: Id, semicolon: bool) -> Result<String, String> {
        let data = self.personal_data(kind, id)?;
        let sep = if semicolon { ";" } else { "," };
        let cell = |s: &str| {
            let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_string() };
            if s.contains([',', ';', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
        };
        let text = |v: &Value| match v {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            v => v.to_string(),
        };
        let mut out = format!("\u{feff}Section{sep}Field{sep}Value\n");
        let mut row = |section: &str, field: &str, value: &Value| {
            if !empty(value) || matches!(value, Value::Bool(_)) {
                out.push_str(&format!("{}{sep}{}{sep}{}\n", cell(section), cell(field), cell(&text(value))));
            }
        };
        if let Some(Value::Object(r)) = data.get("record") {
            for (k, v) in r {
                row("Record", k, v);
            }
        }
        for section in ["activities", "comments", "documents", "related"] {
            for (i, item) in data[section].as_array().into_iter().flatten().enumerate() {
                if let Value::Object(m) = item {
                    for (k, v) in m {
                        row(&format!("{section} {}", i + 1), k, v);
                    }
                }
            }
        }
        Ok(out)
    }

    /// Remove the personal data of a contact or lead; the record stays (as
    /// "Anonymized") with what is not personal, and so do the documents of
    /// the books that name the person. Their activities lose their notes,
    /// and the comments on the record are deleted.
    pub(crate) fn anonymize_person(&mut self, ctx: &Ctx, kind: EntityKind, id: Id) -> Result<Outcome, String> {
        let s = Some(id);
        let files = self.attachments.iter().filter(|a| a.record_kind == kind && a.record_id == id).count();
        let before = self.get_value(kind, id).unwrap_or_default();
        let full_name = match kind {
            EntityKind::Contact => self.get::<Contact>(id).map(|c| c.full_name()),
            EntityKind::Lead => self.get::<Lead>(id).map(|l| l.full_name()),
            _ => None,
        };
        // Activities whose notes go, and the comments deleted below: their
        // texts leave the audit log too.
        let cleared: Vec<Id> = match kind {
            EntityKind::Contact => self.activities.iter().filter(|a| a.contact_id == s).map(|a| a.id).collect(),
            EntityKind::Lead => self.activities.iter().filter(|a| a.lead_id == s && a.customer_id.is_none()).map(|a| a.id).collect(),
            _ => Vec::new(),
        };
        let comments: Vec<Id> = self.comments.iter().filter(|c| c.record_kind == kind && c.record_id == id).map(|c| c.id).collect();
        match kind {
            EntityKind::Contact => {
                let c = self.get::<Contact>(id).cloned().ok_or("Contact not found")?;
                if !c.anonymized_on.is_empty() {
                    return Err("This contact has already been anonymized".into());
                }
                let name = c.full_name();
                if let Some(x) = self.get_mut::<Contact>(id) {
                    *x = Contact {
                        id,
                        last_name: "Anonymized".into(),
                        customer_id: c.customer_id,
                        owner_id: c.owner_id,
                        email_opt_out: true,
                        anonymized_on: ctx.today.clone(),
                        ..Default::default()
                    };
                }
                if let Some(cust) = c.customer_id {
                    if !name.is_empty() {
                        self.customers.update_where(|x| x.id == cust && x.contact_person.trim() == name, |x| x.contact_person.clear());
                    }
                }
                self.activities.update_where(|a| a.contact_id == s || a.attendee_ids.contains(&id), |a| {
                    if a.contact_id == s {
                        a.subject = crate::schema::humanize(a.kind.as_str());
                        a.notes.clear();
                        a.location.clear();
                    }
                    a.attendee_ids.retain(|x| *x != id);
                });
            }
            EntityKind::Lead => {
                let l = self.get::<Lead>(id).cloned().ok_or("Lead not found")?;
                if !l.anonymized_on.is_empty() {
                    return Err("This lead has already been anonymized".into());
                }
                if let Some(x) = self.get_mut::<Lead>(id) {
                    *x = Lead {
                        id,
                        last_name: "Anonymized".into(),
                        company: l.company.clone(),
                        industry: l.industry.clone(),
                        country: l.country.clone(),
                        source: l.source,
                        status: l.status,
                        rating: l.rating,
                        estimated_value: l.estimated_value,
                        owner_id: l.owner_id,
                        campaign_id: l.campaign_id,
                        converted_on: l.converted_on.clone(),
                        customer_id: l.customer_id,
                        contact_id: l.contact_id,
                        opportunity_id: l.opportunity_id,
                        anonymized_on: ctx.today.clone(),
                        ..Default::default()
                    };
                }
                self.activities.update_where(|a| a.lead_id == s && a.customer_id.is_none(), |a| {
                    a.subject = crate::schema::humanize(a.kind.as_str());
                    a.notes.clear();
                    a.location.clear();
                });
            }
            _ => return Err("Only contacts and leads can be anonymized here".into()),
        }
        self.comments.retain(|c| !(c.record_kind == kind && c.record_id == id));
        // The audit log keeps who changed what and when, without the values.
        use crate::automation::AuditScrub;
        let after = self.get_value(kind, id).unwrap_or_default();
        self.scrub_audit(AuditScrub::of_change(kind, id, &before, &after, &full_name.into_iter().collect::<Vec<_>>()));
        for a in cleared {
            self.scrub_audit(AuditScrub::fields(EntityKind::Activity, a, ["subject", "notes", "location"]));
        }
        for c in comments {
            self.scrub_audit(AuditScrub::fields(EntityKind::Comment, c, ["body"]));
        }
        let name = crate::schema::meta(kind).singular.to_lowercase();
        let mut message = format!("Personal data of {name} #{id} removed");
        if files > 0 {
            message += &format!(" · {files} attached document(s) kept: delete them if they hold personal data");
        }
        Ok(Outcome::new(message, Some(kind), Some(id)))
    }

    /// The last day JERP knows of something done with a contact or lead:
    /// an activity, the consent, a deal, case or document of theirs, a change
    /// in the audit log. `None`: nothing tells.
    fn last_touch(&self, kind: EntityKind, id: Id) -> Option<String> {
        let s = Some(id);
        let mut dates: Vec<&str> = Vec::new();
        match kind {
            EntityKind::Contact => {
                let c = self.get::<Contact>(id)?;
                dates.push(&c.consent_on);
                dates.extend(self.activities.iter().filter(|a| a.contact_id == s || a.attendee_ids.contains(&id)).map(|a| a.date.as_str()));
                dates.extend(self.opportunities.iter().filter(|o| o.contact_id == s).map(|o| o.close_date.as_str()));
                dates.extend(self.cases.iter().filter(|c| c.contact_id == s).flat_map(|c| [c.opened_on.as_str(), c.resolved_on.as_str()]));
                dates.extend(self.sales_orders.iter().filter(|o| o.contact_id == s).map(|o| o.date.as_str()));
                dates.extend(self.invoices.iter().filter(|i| i.contact_id == s).map(|i| i.date.as_str()));
            }
            _ => {
                let l = self.get::<Lead>(id)?;
                dates.push(&l.consent_on);
                dates.push(&l.converted_on);
                dates.extend(self.activities.iter().filter(|a| a.lead_id == s).map(|a| a.date.as_str()));
            }
        }
        let name = kind.as_str();
        dates.extend(self.audit_log.iter().filter(|a| a.entity_id == s && a.entity == name).filter_map(|a| a.at.get(..10)));
        dates.into_iter().filter(|d| !d.is_empty()).max().map(str::to_string)
    }

    /// Anonymize the contacts and leads nothing was done with for `months`
    /// (see [`last_touch`](Self::last_touch)). Contacts with an open deal or
    /// case are kept.
    pub(crate) fn purge_personal_data(&mut self, ctx: &Ctx, months: u32) -> Result<Outcome, String> {
        if months == 0 {
            return Err("No retention period is set".into());
        }
        let cutoff = add_months(&ctx.today, -(months.min(MAX_RETENTION_MONTHS) as i32));
        let busy = |db: &Database, id: Id| {
            db.opportunities.iter().any(|o| o.contact_id == Some(id) && !o.stage.is_closed()) || db.cases.iter().any(|c| c.contact_id == Some(id) && c.is_open())
        };
        let old = |db: &Database, kind: EntityKind, id: Id| db.last_touch(kind, id).is_some_and(|d| d.as_str() < cutoff.as_str());
        let contacts: Vec<Id> =
            self.contacts.iter().filter(|c| c.anonymized_on.is_empty()).map(|c| c.id).filter(|id| !busy(self, *id) && old(self, EntityKind::Contact, *id)).collect();
        let leads: Vec<Id> = self.leads.iter().filter(|l| l.anonymized_on.is_empty()).map(|l| l.id).filter(|id| old(self, EntityKind::Lead, *id)).collect();
        if contacts.is_empty() && leads.is_empty() {
            return Err(format!("No contact or lead has been untouched for {months} months"));
        }
        for id in &contacts {
            self.anonymize_person(ctx, EntityKind::Contact, *id)?;
        }
        for id in &leads {
            self.anonymize_person(ctx, EntityKind::Lead, *id)?;
        }
        Ok(Outcome::new(
            format!("Personal data removed: {} contact(s) and {} lead(s) untouched since before {cutoff}", contacts.len(), leads.len()),
            None,
            None,
        ))
    }

    // ───────────────────────── meetings ─────────────────────────

    /// A calendar file (iCalendar) of an activity, for Outlook, Google
    /// Calendar and the like: `(file name, contents)`. The organizer is its
    /// owner; contacts and colleagues taking part are attendees.
    pub fn activity_ics(&self, id: Id, now: &str) -> Result<(String, String), String> {
        use chrono::{NaiveDateTime, TimeDelta};
        let a = self.get::<Activity>(id).ok_or("Activity not found")?;
        let day = crate::util::parse_date(&a.date).ok_or("The activity has no date")?;
        let stamp = |d: NaiveDateTime| d.format("%Y%m%dT%H%M%S").to_string();
        let mut out = String::new();
        for l in ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//JERP//CRM//EN", "CALSCALE:GREGORIAN", "METHOD:PUBLISH", "BEGIN:VEVENT"] {
            ics_line(&mut out, l);
        }
        ics_line(&mut out, &format!("UID:jerp-activity-{id}@{}", self.settings.company_name.replace(|c: char| !c.is_ascii_alphanumeric(), "").to_lowercase()));
        let dtstamp = NaiveDateTime::parse_from_str(now.get(..19).unwrap_or(now), "%Y-%m-%dT%H:%M:%S")
            .map(stamp)
            .unwrap_or_else(|_| format!("{}T000000", day.format("%Y%m%d")));
        ics_line(&mut out, &format!("DTSTAMP:{dtstamp}"));
        let time = a.time.trim();
        match crate::automation::parse_clock(time) {
            Some((h, m)) => {
                let start = day.and_hms_opt(h, m, 0).ok_or("The time is not valid")?;
                let minutes = if a.duration_min == 0 { 60 } else { i64::from(a.duration_min.min(24 * 60 * 14)) };
                ics_line(&mut out, &format!("DTSTART:{}", stamp(start)));
                ics_line(&mut out, &format!("DTEND:{}", stamp(start + TimeDelta::minutes(minutes))));
            }
            None => {
                ics_line(&mut out, &format!("DTSTART;VALUE=DATE:{}", day.format("%Y%m%d")));
                let next = day.succ_opt().unwrap_or(day);
                ics_line(&mut out, &format!("DTEND;VALUE=DATE:{}", next.format("%Y%m%d")));
            }
        }
        ics_line(&mut out, &format!("SUMMARY:{}", ics_text(&a.subject)));
        if !a.location.trim().is_empty() {
            ics_line(&mut out, &format!("LOCATION:{}", ics_text(a.location.trim())));
        }
        let mut about = Vec::new();
        if let Some(c) = a.customer_id {
            about.push(format!("Customer: {}", self.title_of(EntityKind::Customer, c)));
        }
        if let Some(o) = a.opportunity_id {
            about.push(format!("Opportunity: {}", self.title_of(EntityKind::Opportunity, o)));
        }
        if !a.notes.trim().is_empty() {
            about.push(a.notes.trim().to_string());
        }
        if !about.is_empty() {
            ics_line(&mut out, &format!("DESCRIPTION:{}", ics_text(&about.join("\n"))));
        }
        if let Some(u) = a.owner_id.and_then(|u| self.get::<User>(u)).filter(|u| !u.email.trim().is_empty()) {
            ics_line(&mut out, &format!("ORGANIZER;CN={}:mailto:{}", ics_text(&u.full_name), u.email.trim()));
        }
        let people = a.contact_id.into_iter().chain(a.attendee_ids.iter().copied()).filter_map(|c| self.get::<Contact>(c)).map(|c| (c.full_name(), c.email.clone()));
        let colleagues = a.attendee_user_ids.iter().filter_map(|u| self.get::<User>(*u)).map(|u| (u.full_name.clone(), u.email.clone()));
        let mut seen: Vec<String> = Vec::new();
        for (name, email) in people.chain(colleagues) {
            let email = email.trim().to_string();
            if email.is_empty() || seen.contains(&email) {
                continue;
            }
            ics_line(&mut out, &format!("ATTENDEE;CN={};ROLE=REQ-PARTICIPANT:mailto:{email}", ics_text(&name)));
            seen.push(email);
        }
        if !a.remind_at.trim().is_empty() {
            if let (Some(at), Some(start)) = (
                NaiveDateTime::parse_from_str(&a.remind_at.replace(' ', "T").chars().take(16).collect::<String>(), "%Y-%m-%dT%H:%M").ok(),
                crate::automation::parse_clock(time).and_then(|(h, m)| day.and_hms_opt(h, m, 0)),
            ) {
                let before = (start - at).num_minutes();
                if before > 0 {
                    for l in ["BEGIN:VALARM", "ACTION:DISPLAY"] {
                        ics_line(&mut out, l);
                    }
                    ics_line(&mut out, &format!("DESCRIPTION:{}", ics_text(&a.subject)));
                    ics_line(&mut out, &format!("TRIGGER:-PT{before}M"));
                    ics_line(&mut out, "END:VALARM");
                }
            }
        }
        for l in ["END:VEVENT", "END:VCALENDAR"] {
            ics_line(&mut out, l);
        }
        let name: String = a.subject.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '-' }).collect();
        let name = name.trim_matches('-').chars().take(40).collect::<String>();
        Ok((format!("{}.ics", if name.is_empty() { format!("activity-{id}") } else { name }), out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_text() {
        assert_eq!(base_number("SO-00012-v3"), "SO-00012");
        assert_eq!(base_number("SO-00012"), "SO-00012");
        assert_eq!(base_number("SO-v"), "SO-v");
        assert_eq!(ics_text("a,b;c\nd"), "a\\,b\\;c\\nd");
        let mut s = String::new();
        ics_line(&mut s, &"x".repeat(100));
        assert!(s.lines().all(|l| l.len() <= 75));
        assert!(check_sales_settings(&SalesSettings::default()).is_ok());
        let mut bad = SalesSettings::default();
        bad.stages[0].probability = 120.0;
        assert!(check_sales_settings(&bad).is_err());
    }

    #[test]
    fn references_move() {
        let mut v = json!({"customer_id": 2, "lines": [{"customer_id": 2}], "owner_id": 2});
        assert!(repoint(&mut v, EntityKind::Customer, 2, 5));
        assert_eq!(v["customer_id"], json!(5));
        assert_eq!(v["lines"][0]["customer_id"], json!(5));
        assert_eq!(v["owner_id"], json!(2), "a user with the same number stays");
    }
}
