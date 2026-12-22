//! Requests for quotation (RFQs) to several vendors, the comparison of their
//! quotes, and vendor scorecards.
//!
//! * An [`Rfq`] lists what is needed (its lines) and the vendors asked. It
//!   gets its number from a sequence of its own when it is sent
//!   ([`DocSeq::Rfq`]); a draft is "Draft RFQ #…".
//! * A [`VendorQuote`] is one vendor's answer: per line a price, the
//!   quantity offered, the lead time and the smallest quantity; freight and
//!   other costs, payment terms and how long it is valid. One per vendor
//!   and request, only from vendors on the request.
//! * [`Database::compare_quotes`] puts the quotes side by side: per line the
//!   total and the landed cost (freight and other costs shared by value),
//!   the delivery date against the date needed, the minimum quantity, and
//!   per quote the totals, payment terms, validity and the vendor's score.
//! * Awarding (`Command::AwardRfq`) gives each line to a quote: one draft
//!   purchase order per vendor at the quoted prices, which then goes the
//!   usual way (sent, received, billed). The request closes, the chosen
//!   quotes become *Selected* and the others *Rejected*; purchase requests
//!   on the awarded lines become *Ordered*.
//! * [`Database::vendor_scorecard`] rates a vendor from its history: goods
//!   on time, quantities as ordered, goods kept and inspections passed,
//!   prices against earlier purchases, and how fast it answers requests.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::{self, SumExact};
use crate::numbering::DocSeq;
use crate::records::Hooks;
use crate::util::{add_days, days_between, is_canonical_date};

/// The number format of requests for quotation.
pub const DEFAULT_RFQ_NUMBER: &str = "RFQ-{YYYY}-{seq:5}";

/// Most lines on one request (a safety limit).
const MAX_LINES: usize = 500;

/// The longest lead time a quote can give, in days (ten years).
const MAX_LEAD_DAYS: u32 = 3650;

// ───────────────────────────── records ─────────────────────────────

/// An item a request for quotation asks for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RfqLine {
    pub product_id: Option<Id>,
    pub description: String,
    pub quantity: f64,
    /// The unit of the quantity (empty: the product's stock unit).
    pub unit: String,
    /// When the goods are needed (empty: no date).
    pub needed_on: String,
    /// The purchase request the line comes from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requisition_id: Option<Id>,
    /// Once awarded: the quote the line went to, and its purchase order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor_quote_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purchase_order_id: Option<Id>,
}

/// A vendor asked for a quote.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RfqVendor {
    pub vendor_id: Option<Id>,
    /// When the request was sent to the vendor (empty: not yet).
    pub sent_on: String,
}

/// A request for quotation: the same items asked of several vendors.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rfq {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    /// Given when it is first sent.
    pub number: String,
    pub date: String,
    /// The vendors answer by this date.
    pub due_date: String,
    pub status: RfqStatus,
    pub lines: Vec<RfqLine>,
    pub vendors: Vec<RfqVendor>,
    /// Printed on the request.
    pub notes: String,
    /// When and by whom it was awarded.
    pub awarded_on: String,
    pub awarded_by: String,
}

/// A vendor's price for one line of a request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuoteLine {
    /// The line of the request it prices (1 for the first).
    pub rfq_line: u32,
    pub description: String,
    /// The quantity offered (0 when saved: the quantity asked).
    pub quantity: f64,
    /// Net price of one unit of the request's line, in the quote's currency.
    pub unit_price: f64,
    /// Days from the order to the delivery.
    pub lead_time_days: u32,
    /// The smallest quantity the vendor sells at this price (0: none).
    pub min_qty: f64,
}

/// A vendor's answer to a request for quotation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VendorQuote {
    /// Values of the company's fields of its own (see [`crate::custom_fields`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom: crate::custom_fields::CustomValues,
    pub id: Id,
    pub number: String,
    pub rfq_id: Option<Id>,
    pub vendor_id: Option<Id>,
    /// The vendor's own number of the quote.
    pub vendor_reference: String,
    pub received_on: String,
    /// The prices hold until this date (empty: not stated).
    pub valid_until: String,
    pub status: QuoteStatus,
    pub lines: Vec<QuoteLine>,
    /// The currency of its prices (ISO 4217; empty: the company's). Saved
    /// empty, the vendor's.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
    /// Freight and other costs of the whole delivery, in the quote's currency.
    pub freight: f64,
    pub other_costs: f64,
    /// Days to pay (0: not stated), and the terms in the vendor's words.
    pub payment_days: u32,
    pub payment_terms: String,
    pub notes: String,
}

impl VendorQuote {
    /// The price of line `rfq_line` (1 for the first) of the request.
    pub fn line(&self, rfq_line: u32) -> Option<&QuoteLine> {
        self.lines.iter().find(|l| l.rfq_line == rfq_line)
    }

    /// Quantity × price of every line offered.
    pub fn goods(&self) -> f64 {
        self.lines.iter().map(|l| money::line_net(l.quantity, l.unit_price, 0.0)).sum_exact()
    }

    /// Freight and other costs.
    pub fn extra_costs(&self) -> f64 {
        money::add(self.freight, self.other_costs)
    }

    /// Has the quote run out by `today`?
    pub fn expired(&self, today: &str) -> bool {
        !self.valid_until.is_empty() && self.valid_until.as_str() < today
    }
}

/// Do two lines ask for the same (what the vendors quote for; not what the award adds)?
fn same_item(a: &RfqLine, b: &RfqLine) -> bool {
    a.product_id == b.product_id
        && a.description.trim() == b.description.trim()
        && a.quantity == b.quantity
        && a.unit == b.unit
        && a.needed_on == b.needed_on
        && a.requisition_id == b.requisition_id
}

impl Hooks for Rfq {
    fn title(&self) -> String {
        if self.number.trim().is_empty() {
            format!("Draft RFQ #{}", self.id)
        } else {
            self.number.clone()
        }
    }

    fn check(&mut self, db: &Database) -> Result<(), String> {
        if self.date.trim().is_empty() {
            return Err("Date is required".into());
        }
        self.lines.retain(|l| l.product_id.is_some() || !l.description.trim().is_empty());
        if self.lines.is_empty() {
            return Err("Add at least one item to ask for".into());
        }
        if self.lines.len() > MAX_LINES {
            return Err(format!("A request can ask for at most {MAX_LINES} items"));
        }
        for l in self.lines.iter_mut() {
            if !l.quantity.is_finite() || l.quantity <= 0.0 {
                return Err("Quantities must be greater than zero".into());
            }
            l.unit = l.unit.trim().to_string();
            if let Some(pid) = l.product_id {
                let p = db.get::<Product>(pid).ok_or("A product of this request no longer exists")?;
                if l.description.trim().is_empty() {
                    l.description = p.name.clone();
                }
                if db.unit_factor(pid, &l.unit).is_none() {
                    return Err(format!("{} has no unit '{}': add it under Other units on the product", p.name, l.unit));
                }
            }
        }
        self.vendors.retain(|v| v.vendor_id.is_some());
        let mut seen = HashSet::new();
        for v in &self.vendors {
            let Some(vid) = v.vendor_id else { continue };
            let vendor = db.get::<Vendor>(vid).ok_or("A vendor of this request no longer exists")?;
            if !seen.insert(vid) {
                return Err(format!("{} is on the request twice", vendor.name));
            }
        }
        // Once sent, the vendors quote for these items: they stay as they are.
        if let Some(old) = db.get::<Rfq>(self.id).filter(|o| o.status != RfqStatus::Draft) {
            let same = old.lines.len() == self.lines.len() && old.lines.iter().zip(&self.lines).all(|(a, b)| same_item(a, b));
            if !same {
                return Err("The items of a request that was sent cannot be changed: the vendors quote for them. Cancel it and make a new one".into());
            }
            for v in old.vendors.iter().filter(|v| !v.sent_on.is_empty()) {
                if !self.vendors.iter().any(|n| n.vendor_id == v.vendor_id) {
                    let name = v.vendor_id.map(|x| db.title_of(EntityKind::Vendor, x)).unwrap_or_default();
                    return Err(format!("{name} has the request already and stays on it"));
                }
            }
        }
        Ok(())
    }

    fn locked(&self) -> bool {
        matches!(self.status, RfqStatus::Closed | RfqStatus::Cancelled)
    }

    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.status = o.status;
                self.awarded_on = o.awarded_on.clone();
                self.awarded_by = o.awarded_by.clone();
                for v in self.vendors.iter_mut() {
                    let was = o.vendors.iter().find(|x| v.vendor_id.is_some() && x.vendor_id == v.vendor_id);
                    v.sent_on = was.map(|x| x.sent_on.clone()).unwrap_or_default();
                }
                for (i, l) in self.lines.iter_mut().enumerate() {
                    let was = o.lines.get(i);
                    l.vendor_quote_id = was.and_then(|w| w.vendor_quote_id);
                    l.purchase_order_id = was.and_then(|w| w.purchase_order_id);
                }
            }
            None => {
                self.number.clear();
                self.status = RfqStatus::Draft;
                self.awarded_on.clear();
                self.awarded_by.clear();
                for v in self.vendors.iter_mut() {
                    v.sent_on.clear();
                }
                for l in self.lines.iter_mut() {
                    l.vendor_quote_id = None;
                    l.purchase_order_id = None;
                }
            }
        }
    }
}

impl Hooks for VendorQuote {
    fn title(&self) -> String {
        self.number.clone()
    }

    fn check(&mut self, db: &Database) -> Result<(), String> {
        let rfq_id = self.rfq_id.ok_or("Request for quotation is required")?;
        let rfq = db.get::<Rfq>(rfq_id).ok_or("The request for quotation no longer exists")?;
        let vendor_id = self.vendor_id.ok_or("Vendor is required")?;
        let vendor = db.get::<Vendor>(vendor_id).ok_or("The vendor no longer exists")?;
        let name = rfq.title();
        match rfq.status {
            RfqStatus::Sent => {}
            RfqStatus::Draft => return Err(format!("{name} has not been sent yet: send it to the vendors first")),
            RfqStatus::Closed => return Err(format!("{name} was awarded and takes no more quotes")),
            RfqStatus::Cancelled => return Err(format!("{name} was cancelled and takes no more quotes")),
        }
        if !rfq.vendors.iter().any(|v| v.vendor_id == Some(vendor_id)) {
            return Err(format!("{} was not asked for a quote on {name}. Add the vendor to the request and send it to them first", vendor.name));
        }
        if db.vendor_quotes.iter().any(|q| q.id != self.id && q.rfq_id == Some(rfq_id) && q.vendor_id == Some(vendor_id)) {
            return Err(format!("There is a quote from {} for {name} already: change that one", vendor.name));
        }
        if self.received_on.trim().is_empty() {
            return Err("Received on is required".into());
        }
        if self.currency.trim().is_empty() {
            self.currency = vendor.currency.clone();
        }
        db.check_doc_currency(&mut self.currency, &mut 0.0)?;
        if !self.valid_until.is_empty() && self.valid_until < self.received_on {
            return Err("Valid until is before the day the quote came".into());
        }
        for (what, x) in [("Freight", self.freight), ("Other costs", self.other_costs)] {
            if !x.is_finite() || x < 0.0 {
                return Err(format!("{what} cannot be negative"));
            }
        }
        // A line without a price is not offered.
        self.lines.retain(|l| l.unit_price > 0.0);
        if self.lines.is_empty() {
            return Err("Enter the price of at least one item".into());
        }
        let mut seen = HashSet::new();
        for l in self.lines.iter_mut() {
            let asked = (l.rfq_line as usize)
                .checked_sub(1)
                .and_then(|i| rfq.lines.get(i))
                .ok_or_else(|| format!("{name} has no line {}", l.rfq_line))?;
            if !seen.insert(l.rfq_line) {
                return Err(format!("Line {} is priced twice", l.rfq_line));
            }
            if !l.unit_price.is_finite() {
                return Err("Prices must be numbers".into());
            }
            if !l.quantity.is_finite() || l.quantity < 0.0 {
                return Err("Quantities cannot be negative".into());
            }
            if l.quantity == 0.0 {
                l.quantity = asked.quantity;
            }
            if !l.min_qty.is_finite() || l.min_qty < 0.0 {
                return Err("The minimum quantity cannot be negative".into());
            }
            if l.lead_time_days > MAX_LEAD_DAYS {
                return Err(format!("A lead time of more than {MAX_LEAD_DAYS} days is not a quote"));
            }
            if l.description.trim().is_empty() {
                l.description = asked.description.clone();
            }
        }
        self.lines.sort_by_key(|l| l.rfq_line);
        Ok(())
    }

    fn assign_number(&mut self, id: Id) {
        if self.number.trim().is_empty() {
            self.number = format!("VQ-{id:05}");
        }
    }

    fn locked(&self) -> bool {
        self.status != QuoteStatus::Received
    }

    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.status = o.status;
                self.rfq_id = o.rfq_id;
                self.vendor_id = o.vendor_id;
            }
            None => self.status = QuoteStatus::Received,
        }
    }
}

// ───────────────────────────── workflow ─────────────────────────────

/// A line of a request for quotation given to a quote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RfqAward {
    /// The line of the request (1 for the first).
    pub line: u32,
    pub quote_id: Id,
}

impl Database {
    /// The open request for quotation (draft or sent) a purchase request is on.
    pub fn open_rfq_of(&self, requisition: Id) -> Option<&Rfq> {
        self.rfqs
            .iter()
            .find(|q| matches!(q.status, RfqStatus::Draft | RfqStatus::Sent) && q.lines.iter().any(|l| l.requisition_id == Some(requisition)))
    }

    /// The quotes received for a request.
    pub fn quotes_of(&self, rfq: Id) -> Vec<&VendorQuote> {
        self.vendor_quotes.iter().filter(|q| q.rfq_id == Some(rfq)).collect()
    }

    /// A draft request for quotation of the items of approved purchase
    /// requests, to their vendor, the products' preferred vendors and the
    /// vendors with a price for them.
    pub(crate) fn request_quotes(&mut self, ctx: &Ctx, ids: &[Id]) -> Result<Outcome, String> {
        if ids.is_empty() {
            return Err("Choose the approved purchase requests to ask vendors about".into());
        }
        let mut lines: Vec<RfqLine> = Vec::new();
        let mut vendors: Vec<Id> = Vec::new();
        let mut products: Vec<Id> = Vec::new();
        let mut numbers: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        for &id in ids {
            if !seen.insert(id) {
                continue;
            }
            let r = self.get::<Requisition>(id).cloned().ok_or("Purchase request not found")?;
            if r.status != ReqStatus::Approved {
                return Err(format!("{} is not approved", r.number));
            }
            if let Some(q) = self.open_rfq_of(id) {
                return Err(format!("{} is on {} already", r.number, q.title()));
            }
            let needed_on = if is_canonical_date(&r.needed_by) { r.needed_by.clone() } else { String::new() };
            for l in &r.lines {
                lines.push(RfqLine {
                    product_id: l.product_id,
                    description: l.description.clone(),
                    quantity: l.quantity,
                    unit: l.unit.clone(),
                    needed_on: needed_on.clone(),
                    requisition_id: Some(id),
                    ..Default::default()
                });
                products.extend(l.product_id);
            }
            vendors.extend(r.vendor_id);
            numbers.push(r.number.clone());
        }
        for p in &products {
            vendors.extend(self.get::<Product>(*p).and_then(|x| x.vendor_id));
            vendors.extend(self.vendor_prices.iter().filter(|v| v.product_id == Some(*p)).filter_map(|v| v.vendor_id));
        }
        let mut known = HashSet::new();
        vendors.retain(|v| self.get::<Vendor>(*v).is_some() && known.insert(*v));
        let asked = vendors.len();
        let rfq = Rfq {
            date: ctx.today.clone(),
            due_date: add_days(&ctx.today, 7),
            lines,
            vendors: vendors.into_iter().map(|v| RfqVendor { vendor_id: Some(v), sent_on: String::new() }).collect(),
            notes: format!("For purchase request {}", numbers.join(", ")),
            ..Default::default()
        };
        let id = self.insert(rfq)?;
        let who = match asked {
            0 => ". Add the vendors to ask".to_string(),
            1 => " for 1 vendor".to_string(),
            n => format!(" for {n} vendors"),
        };
        Ok(Outcome::new(format!("Draft request for quotation created{who}"), Some(EntityKind::Rfq), Some(id)))
    }

    /// Send a request to its vendors (those it did not go to yet): it gets
    /// its number and the date it went to each. The document itself is
    /// printed or e-mailed from the request.
    pub(crate) fn send_rfq(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let q = self.get::<Rfq>(id).cloned().ok_or("Request for quotation not found")?;
        let title = q.title();
        match q.status {
            RfqStatus::Draft | RfqStatus::Sent => {}
            RfqStatus::Closed => return Err(format!("{title} was awarded and is closed")),
            RfqStatus::Cancelled => return Err(format!("{title} was cancelled")),
        }
        if q.lines.is_empty() {
            return Err("Add at least one item first".into());
        }
        if q.vendors.is_empty() {
            return Err("Add the vendors to ask first".into());
        }
        let new: Vec<Id> = q.vendors.iter().filter(|v| v.sent_on.is_empty()).filter_map(|v| v.vendor_id).collect();
        if new.is_empty() {
            return Err(format!("{title} went to every vendor on it already. Print it to send it once more"));
        }
        let number = if q.number.trim().is_empty() { self.next_doc_number(DocSeq::Rfq, &ctx.today) } else { q.number.clone() };
        let names = new.iter().map(|v| self.title_of(EntityKind::Vendor, *v)).collect::<Vec<_>>().join(", ");
        if let Some(x) = self.get_mut::<Rfq>(id) {
            x.number = number.clone();
            x.status = RfqStatus::Sent;
            for v in x.vendors.iter_mut().filter(|v| v.sent_on.is_empty()) {
                v.sent_on = ctx.today.clone();
            }
        }
        self.note(ctx, EntityKind::Rfq, id, format!("Sent to {names}"));
        Ok(Outcome::new(format!("{number} sent to {names}. Print it or e-mail it to each of them"), Some(EntityKind::Rfq), Some(id)))
    }

    /// Give lines of a request to quotes: one draft purchase order per
    /// vendor at the quoted prices. The request closes.
    pub(crate) fn award_rfq(&mut self, ctx: &Ctx, id: Id, awards: &[RfqAward], update_prices: bool) -> Result<Outcome, String> {
        let q = self.get::<Rfq>(id).cloned().ok_or("Request for quotation not found")?;
        let title = q.title();
        match q.status {
            RfqStatus::Sent => {}
            RfqStatus::Draft => return Err(format!("{title} has not been sent yet")),
            RfqStatus::Closed => return Err(format!("{title} was awarded already")),
            RfqStatus::Cancelled => return Err(format!("{title} was cancelled")),
        }
        if awards.is_empty() {
            return Err("Choose a quote for at least one line".into());
        }
        // Line (from 0) → quote.
        let mut chosen: BTreeMap<usize, Id> = BTreeMap::new();
        for a in awards {
            let i = (a.line as usize).checked_sub(1).filter(|i| *i < q.lines.len()).ok_or_else(|| format!("{title} has no line {}", a.line))?;
            if chosen.insert(i, a.quote_id).is_some() {
                return Err(format!("Line {} is awarded twice", a.line));
            }
            let quote = self.get::<VendorQuote>(a.quote_id).ok_or("Quote not found")?;
            if quote.rfq_id != Some(id) {
                return Err(format!("{} is a quote for another request", quote.number));
            }
            let vendor = quote.vendor_id.and_then(|v| self.get::<Vendor>(v)).map(|v| v.name.clone()).ok_or("The vendor of a quote no longer exists")?;
            if quote.status != QuoteStatus::Received {
                return Err(format!("The quote of {vendor} was {} already", quote.status.as_str().to_lowercase()));
            }
            if quote.expired(&ctx.today) {
                return Err(format!("The quote of {vendor} ran out on {}: ask for a new one", quote.valid_until));
            }
            if quote.line(a.line).is_none() {
                return Err(format!("{vendor} did not quote line {}", a.line));
            }
        }
        let mut by_quote: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
        for (&i, &qid) in &chosen {
            by_quote.entry(qid).or_default().push(i);
        }
        let default_tax = self.settings.default_tax_rate;
        let mut orders: Vec<String> = Vec::new();
        let mut line_po: HashMap<usize, Id> = HashMap::new();
        for (qid, idxs) in &by_quote {
            let quote = self.get::<VendorQuote>(*qid).cloned().ok_or("Quote not found")?;
            let mut lines = Vec::new();
            let mut expected = ctx.today.clone();
            for &i in idxs {
                let (Some(asked), Some(offer)) = (q.lines.get(i), quote.line(i as u32 + 1)) else { continue };
                let tax = asked.product_id.and_then(|p| self.get::<Product>(p)).map_or(default_tax, |p| p.tax_rate);
                lines.push(DocLine {
                    product_id: asked.product_id,
                    description: asked.description.clone(),
                    quantity: offer.quantity,
                    unit_price: offer.unit_price,
                    tax_rate: tax,
                    unit: asked.unit.clone(),
                    ..Default::default()
                });
                let comes = add_days(&ctx.today, i64::from(offer.lead_time_days));
                if comes > expected {
                    expected = comes;
                }
            }
            let extra = quote.extra_costs();
            let mut notes = format!("From request for quotation {title}, quote {}", quote.number);
            if !quote.vendor_reference.trim().is_empty() {
                notes.push_str(&format!(" (the vendor's {})", quote.vendor_reference.trim()));
            }
            if extra > 0.0 {
                notes.push_str(&format!(". Freight and other costs quoted: {extra:.2}, to expect on the bill"));
            }
            if !quote.payment_terms.trim().is_empty() {
                notes.push_str(&format!(". Payment: {}", quote.payment_terms.trim()));
            }
            // In the quote's currency (a quote in the company's stays in it
            // even for a vendor who has another).
            let currency = self.inherited_currency(&quote.currency, &self.vendor_currency(quote.vendor_id));
            let po = self.insert(PurchaseOrder {
                vendor_id: quote.vendor_id,
                currency,
                date: ctx.today.clone(),
                expected_date: expected,
                lines,
                notes,
                ..Default::default()
            })?;
            orders.push(self.title_of(EntityKind::PurchaseOrder, po));
            for &i in idxs {
                line_po.insert(i, po);
            }
        }
        if let Some(x) = self.get_mut::<Rfq>(id) {
            for (i, l) in x.lines.iter_mut().enumerate() {
                if let (Some(&qid), Some(&po)) = (chosen.get(&i), line_po.get(&i)) {
                    l.vendor_quote_id = Some(qid);
                    l.purchase_order_id = Some(po);
                }
            }
            x.status = RfqStatus::Closed;
            x.awarded_on = ctx.today.clone();
            x.awarded_by = ctx.user.clone();
        }
        let used: HashSet<Id> = by_quote.keys().copied().collect();
        self.vendor_quotes.update_where(
            |x| x.rfq_id == Some(id) && x.status == QuoteStatus::Received,
            |x| x.status = if used.contains(&x.id) { QuoteStatus::Selected } else { QuoteStatus::Rejected },
        );
        // The purchase requests of the awarded lines are ordered.
        for (i, l) in q.lines.iter().enumerate() {
            let (Some(r), Some(&po)) = (l.requisition_id, line_po.get(&i)) else { continue };
            if let Some(x) = self.get_mut::<Requisition>(r).filter(|x| x.status == ReqStatus::Approved) {
                x.status = ReqStatus::Ordered;
                x.purchase_order_id = Some(po);
            }
        }
        let mut prices = 0usize;
        if update_prices {
            for (&i, &qid) in &chosen {
                let Some(asked) = q.lines.get(i) else { continue };
                let Some(quote) = self.get::<VendorQuote>(qid).cloned() else { continue };
                let (Some(product), Some(vendor)) = (asked.product_id, quote.vendor_id) else { continue };
                let Some(mut offer) = quote.line(i as u32 + 1).cloned() else { continue };
                // Vendor prices are in the company's currency.
                offer.unit_price = self.to_company(&quote.currency, 0.0, offer.unit_price, &ctx.today);
                let same = |p: &VendorPrice| {
                    p.vendor_id == Some(vendor)
                        && p.product_id == Some(product)
                        && p.unit.trim().eq_ignore_ascii_case(asked.unit.trim())
                        && money::same(p.min_qty, offer.min_qty)
                };
                let existing = self.vendor_prices.iter().find(|&p| same(p)).map(|p| p.id);
                match existing {
                    Some(pid) => {
                        if let Some(p) = self.get_mut::<VendorPrice>(pid) {
                            p.price = offer.unit_price;
                            p.lead_time_days = offer.lead_time_days;
                            p.valid_to = quote.valid_until.clone();
                        }
                    }
                    None => {
                        self.insert(VendorPrice {
                            vendor_id: Some(vendor),
                            product_id: Some(product),
                            price: offer.unit_price,
                            unit: asked.unit.clone(),
                            min_qty: offer.min_qty,
                            lead_time_days: offer.lead_time_days,
                            valid_to: quote.valid_until.clone(),
                            notes: format!("From quote {}", quote.number),
                            ..Default::default()
                        })?;
                    }
                }
                prices += 1;
            }
        }
        let what = if orders.len() == 1 { "draft purchase order" } else { "draft purchase orders" };
        let mut msg = format!("{title} awarded: {what} {} created. Send them to the vendors as usual", orders.join(", "));
        if prices > 0 {
            msg.push_str(&format!("; {prices} vendor prices updated"));
        }
        Ok(Outcome::new(msg, Some(EntityKind::Rfq), Some(id)))
    }

    /// Cancel a request (its open quotes are declined), or decline a quote.
    pub(crate) fn cancel_quotation(&mut self, kind: EntityKind, id: Id) -> Result<Outcome, String> {
        if kind == EntityKind::Rfq {
            let q = self.get_mut::<Rfq>(id).ok_or("Request for quotation not found")?;
            match q.status {
                RfqStatus::Closed => return Err("This request was awarded: cancel its purchase orders instead".into()),
                RfqStatus::Cancelled => return Err("This request was cancelled already".into()),
                RfqStatus::Draft | RfqStatus::Sent => {}
            }
            q.status = RfqStatus::Cancelled;
            let title = q.title();
            self.vendor_quotes
                .update_where(|x| x.rfq_id == Some(id) && x.status == QuoteStatus::Received, |x| x.status = QuoteStatus::Rejected);
            return Ok(Outcome::new(format!("{title} cancelled"), Some(kind), Some(id)));
        }
        let x = self.get_mut::<VendorQuote>(id).ok_or("Quote not found")?;
        if x.status != QuoteStatus::Received {
            return Err("This quote was decided already".into());
        }
        x.status = QuoteStatus::Rejected;
        let n = x.number.clone();
        Ok(Outcome::new(format!("{n} declined"), Some(kind), Some(id)))
    }
}

// ───────────────────────────── comparison ─────────────────────────────

/// One vendor's offer for one line of a request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LineOffer {
    pub quote_id: Id,
    pub vendor_id: Option<Id>,
    /// The prices and costs below are in the company's currency, those of a
    /// quote in another currency converted at the rate of the day of the
    /// comparison; `currency` and `quoted_unit_price` are the quote's own
    /// (empty and the same for the company's currency).
    pub currency: String,
    pub quoted_unit_price: f64,
    pub unit_price: f64,
    pub quantity: f64,
    /// Quantity × unit price.
    pub total: f64,
    /// The quote's freight and other costs, shared by value between its lines.
    pub extra: f64,
    /// Total and that share.
    pub landed: f64,
    /// Landed cost of one unit.
    pub landed_unit: f64,
    pub lead_time_days: u32,
    /// Ordered on the day of the comparison: when the goods come.
    pub delivery_on: String,
    /// They come by the date needed (or none is needed).
    pub in_time: bool,
    pub min_qty: f64,
    /// The quantity asked reaches the vendor's minimum.
    pub min_met: bool,
    /// The quote ran out.
    pub expired: bool,
    /// Can still be awarded, or was chosen: not run out, not rejected.
    pub eligible: bool,
}

/// The offers for one line of a request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LineComparison {
    /// 1 for the first line.
    pub line: u32,
    pub product_id: Option<Id>,
    pub description: String,
    pub quantity: f64,
    pub unit: String,
    pub needed_on: String,
    pub offers: Vec<LineOffer>,
    /// The quote with the lowest landed cost per unit.
    pub best_landed: Option<Id>,
    /// The quote with the lowest unit price.
    pub best_price: Option<Id>,
    /// The quote that delivers first.
    pub fastest: Option<Id>,
}

/// One quote as a whole.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QuoteSummary {
    pub quote_id: Id,
    pub number: String,
    pub vendor_id: Option<Id>,
    pub vendor: String,
    pub status: QuoteStatus,
    pub lines_quoted: usize,
    /// Goods, costs and landed total in the company's currency (see
    /// [`LineOffer`]); `quoted_landed` is the landed total in the quote's
    /// `currency`.
    pub currency: String,
    pub quoted_landed: f64,
    pub goods: f64,
    pub extra: f64,
    pub landed: f64,
    /// The longest lead time of its lines.
    pub lead_time_days: u32,
    pub payment_days: u32,
    pub payment_terms: String,
    pub valid_until: String,
    pub expired: bool,
    pub eligible: bool,
    /// The vendor's score (see [`VendorScorecard::score`]).
    pub score: Option<f64>,
}

/// The quotes of a request side by side, with the best of each criterion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QuoteComparison {
    pub lines: Vec<LineComparison>,
    pub quotes: Vec<QuoteSummary>,
    /// Of the quotes that price every line: the lowest landed total.
    pub best_total: Option<Id>,
    /// The most days to pay.
    pub best_payment: Option<Id>,
    /// Valid the longest.
    pub best_validity: Option<Id>,
    /// The vendor with the best score.
    pub best_score: Option<Id>,
    /// The shortest lead time for everything it quotes.
    pub fastest: Option<Id>,
}

impl QuoteComparison {
    /// Each line to the quote with its lowest landed cost: what *Award
    /// best per line* proposes.
    pub fn suggested(&self) -> Vec<RfqAward> {
        self.lines.iter().filter_map(|l| l.best_landed.map(|q| RfqAward { line: l.line, quote_id: q })).collect()
    }

    /// Every line a quote prices, to that quote (awarding the whole request to it).
    pub fn all_to(&self, quote: Id) -> Vec<RfqAward> {
        self.lines
            .iter()
            .filter(|l| l.offers.iter().any(|o| o.quote_id == quote))
            .map(|l| RfqAward { line: l.line, quote_id: quote })
            .collect()
    }
}

/// The id of the item with the lowest `key` of those that are `ok` (the first of equals).
fn lowest<T>(items: &[T], ok: impl Fn(&T) -> bool, key: impl Fn(&T) -> f64, id: impl Fn(&T) -> Id) -> Option<Id> {
    items.iter().filter(|&x| ok(x)).min_by(|a, b| key(a).total_cmp(&key(b))).map(id)
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

impl Database {
    /// The quotes of a request compared, as on `today` (the day the
    /// orders would go out). `None`: no such request.
    pub fn compare_quotes(&self, rfq_id: Id, today: &str) -> Option<QuoteComparison> {
        let rfq = self.get::<Rfq>(rfq_id)?;
        let mut per_line: Vec<Vec<LineOffer>> = vec![Vec::new(); rfq.lines.len()];
        let mut quotes: Vec<QuoteSummary> = Vec::new();
        let mut scores: HashMap<Id, Option<f64>> = HashMap::new();
        for q in self.vendor_quotes.iter().filter(|q| q.rfq_id == Some(rfq_id)) {
            // Everything in the company's currency, at the rate of the day.
            let foreign = self.is_foreign(&q.currency);
            let currency = if foreign { q.currency.trim().to_uppercase() } else { String::new() };
            let rate = if foreign { self.rate_or_latest(&q.currency, today) } else { 1.0 };
            let at_rate = |x: f64| if foreign { money::convert(x, rate) } else { x };
            let quoted_landed = money::add(q.goods(), q.extra_costs());
            let goods = q.lines.iter().map(|l| at_rate(money::line_net(l.quantity, l.unit_price, 0.0))).sum_exact();
            let extra = at_rate(q.extra_costs());
            let expired = q.expired(today);
            let eligible = !expired && q.status != QuoteStatus::Rejected;
            let mut lead = 0u32;
            let mut quoted = 0usize;
            for l in &q.lines {
                let Some(i) = (l.rfq_line as usize).checked_sub(1).filter(|i| *i < rfq.lines.len()) else { continue };
                let Some(asked) = rfq.lines.get(i) else { continue };
                quoted += 1;
                lead = lead.max(l.lead_time_days);
                let total = at_rate(money::line_net(l.quantity, l.unit_price, 0.0));
                let unit_price = if foreign { l.unit_price * rate } else { l.unit_price };
                let share = money::prorate(extra, total, goods);
                let landed = money::add(total, share);
                let delivery_on = add_days(today, i64::from(l.lead_time_days));
                let in_time = asked.needed_on.is_empty() || delivery_on.as_str() <= asked.needed_on.as_str();
                per_line[i].push(LineOffer {
                    quote_id: q.id,
                    vendor_id: q.vendor_id,
                    currency: currency.clone(),
                    quoted_unit_price: l.unit_price,
                    unit_price,
                    quantity: l.quantity,
                    total,
                    extra: share,
                    landed,
                    landed_unit: if l.quantity > 0.0 { landed / l.quantity } else { landed },
                    lead_time_days: l.lead_time_days,
                    delivery_on,
                    in_time,
                    min_qty: l.min_qty,
                    min_met: asked.quantity + 1e-9 >= l.min_qty,
                    expired,
                    eligible,
                });
            }
            let score = match q.vendor_id {
                Some(v) => *scores.entry(v).or_insert_with(|| self.vendor_scorecard(v).score),
                None => None,
            };
            quotes.push(QuoteSummary {
                quote_id: q.id,
                number: q.number.clone(),
                vendor_id: q.vendor_id,
                vendor: q.vendor_id.map(|v| self.title_of(EntityKind::Vendor, v)).unwrap_or_default(),
                status: q.status,
                lines_quoted: quoted,
                currency,
                quoted_landed,
                goods,
                extra,
                landed: money::add(goods, extra),
                lead_time_days: lead,
                payment_days: q.payment_days,
                payment_terms: q.payment_terms.clone(),
                valid_until: q.valid_until.clone(),
                expired,
                eligible,
                score,
            });
        }
        let lines = rfq
            .lines
            .iter()
            .zip(per_line)
            .enumerate()
            .map(|(i, (l, offers))| LineComparison {
                line: i as u32 + 1,
                product_id: l.product_id,
                description: l.description.clone(),
                quantity: l.quantity,
                unit: l.unit.clone(),
                needed_on: l.needed_on.clone(),
                best_landed: lowest(&offers, |o| o.eligible, |o| o.landed_unit, |o| o.quote_id),
                best_price: lowest(&offers, |o| o.eligible, |o| o.unit_price, |o| o.quote_id),
                fastest: lowest(&offers, |o| o.eligible, |o| f64::from(o.lead_time_days), |o| o.quote_id),
                offers,
            })
            .collect();
        let every = rfq.lines.len();
        Some(QuoteComparison {
            lines,
            best_total: lowest(&quotes, |q| q.eligible && q.lines_quoted == every, |q| q.landed, |q| q.quote_id),
            best_payment: lowest(&quotes, |q| q.eligible && q.payment_days > 0, |q| -f64::from(q.payment_days), |q| q.quote_id),
            best_validity: lowest(&quotes, |q| q.eligible && !q.valid_until.is_empty(), |q| -(days_between(today, &q.valid_until) as f64), |q| q.quote_id),
            best_score: lowest(&quotes, |q| q.eligible && q.score.is_some(), |q| -q.score.unwrap_or(0.0), |q| q.quote_id),
            fastest: lowest(&quotes, |q| q.eligible, |q| f64::from(q.lead_time_days), |q| q.quote_id),
            quotes,
        })
    }
}

// ───────────────────────────── scorecard ─────────────────────────────

/// How a vendor has done, from the history of its orders, receipts,
/// returns, inspections and quotes. Percentages run from 0 to 100; `None`
/// where there is nothing to go by yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VendorScorecard {
    pub vendor_id: Id,
    /// Purchase orders sent (not drafts or cancelled), and their net value.
    pub orders: usize,
    pub spend: f64,
    /// Goods receipts of orders with an expected date, and those that came by it.
    pub receipts: usize,
    pub on_time: usize,
    pub on_time_rate: Option<f64>,
    /// How close what came is to what was ordered, on orders that are complete.
    pub quantity_accuracy: Option<f64>,
    /// Received and sent back, in stock units.
    pub received_qty: f64,
    pub returned_qty: f64,
    /// Inspections of its goods with a result, and those that failed.
    pub inspections: usize,
    pub failed_inspections: usize,
    /// Goods kept (not sent back) and inspections passed.
    pub quality: Option<f64>,
    /// The last price paid for each product against the average before it,
    /// in % (above 0: dearer), averaged over the products.
    pub price_trend_pct: Option<f64>,
    /// Requests for quotation sent to the vendor, and how many it answered.
    pub rfqs: usize,
    pub quotes: usize,
    /// Average days from a request going out to the quote coming in.
    pub response_days: Option<f64>,
    /// Overall: on time 40 %, quality 30 %, quantities 20 %, answering
    /// requests 10 % (of what there is to go by).
    pub score: Option<f64>,
}

impl Database {
    /// The scorecard of a vendor.
    pub fn vendor_scorecard(&self, vendor_id: Id) -> VendorScorecard {
        let v = Some(vendor_id);
        let pos: Vec<&PurchaseOrder> =
            self.purchase_orders.iter().filter(|p| p.vendor_id == v && !matches!(p.status, PoStatus::Draft | PoStatus::Cancelled)).collect();
        let expected: HashMap<Id, &str> = pos.iter().map(|p| (p.id, p.expected_date.as_str())).collect();
        let mut card = VendorScorecard { vendor_id, orders: pos.len(), spend: pos.iter().map(|p| totals(&p.lines).0).sum_exact(), ..Default::default() };

        let mut receipt_ids: HashSet<Id> = HashSet::new();
        for r in self.receipts.iter().filter(|r| r.status == ShipStatus::Done && r.purchase_order_id.is_some_and(|p| expected.contains_key(&p))) {
            receipt_ids.insert(r.id);
            let qty: f64 = r.lines.iter().map(|l| l.stock_quantity()).sum_exact();
            if r.is_return() {
                card.returned_qty += qty;
                continue;
            }
            card.received_qty += qty;
            let Some(due) = r.purchase_order_id.and_then(|p| expected.get(&p)).filter(|e| !e.is_empty()) else { continue };
            card.receipts += 1;
            if r.date.as_str() <= *due {
                card.on_time += 1;
            }
        }
        if card.receipts > 0 {
            card.on_time_rate = Some(round1(card.on_time as f64 / card.receipts as f64 * 100.0));
        }

        let mut accuracy: Vec<f64> = Vec::new();
        for p in pos.iter().filter(|p| matches!(p.status, PoStatus::Received | PoStatus::Billed) || p.back_order_closed) {
            for (l, pr) in p.lines.iter().zip(self.po_progress(p)) {
                if l.product_id.is_none() || pr.ordered <= 0.0 {
                    continue;
                }
                accuracy.push((1.0 - (pr.done - pr.ordered).abs() / pr.ordered).clamp(0.0, 1.0));
            }
        }
        if !accuracy.is_empty() {
            card.quantity_accuracy = Some(round1(accuracy.iter().sum::<f64>() / accuracy.len() as f64 * 100.0));
        }

        for i in self.inspections.iter().filter(|i| i.status != InspectionStatus::Planned) {
            let ours = i.purchase_order_id.is_some_and(|p| expected.contains_key(&p)) || i.receipt_id.is_some_and(|r| receipt_ids.contains(&r));
            if ours {
                card.inspections += 1;
                if i.status == InspectionStatus::Failed {
                    card.failed_inspections += 1;
                }
            }
        }
        let mut quality: Vec<f64> = Vec::new();
        if card.received_qty > 0.0 {
            quality.push((1.0 - card.returned_qty / card.received_qty).clamp(0.0, 1.0));
        }
        if card.inspections > 0 {
            quality.push(1.0 - card.failed_inspections as f64 / card.inspections as f64);
        }
        if !quality.is_empty() {
            card.quality = Some(round1(quality.iter().sum::<f64>() / quality.len() as f64 * 100.0));
        }

        // Net price of one stock unit per product, by order date.
        let mut bought: BTreeMap<Id, Vec<(String, Id, f64)>> = BTreeMap::new();
        for p in &pos {
            for l in &p.lines {
                let Some(pid) = l.product_id else { continue };
                let q = l.stock_quantity();
                if q > 0.0 {
                    bought.entry(pid).or_default().push((p.date.clone(), p.id, l.subtotal() / q));
                }
            }
        }
        let mut trends: Vec<f64> = Vec::new();
        for list in bought.values_mut() {
            list.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            let Some((last, earlier)) = list.split_last() else { continue };
            if earlier.is_empty() {
                continue;
            }
            let before = earlier.iter().map(|x| x.2).sum::<f64>() / earlier.len() as f64;
            if before > 0.0 {
                trends.push((last.2 / before - 1.0) * 100.0);
            }
        }
        if !trends.is_empty() {
            card.price_trend_pct = Some(round1(trends.iter().sum::<f64>() / trends.len() as f64));
        }

        let mut days: Vec<f64> = Vec::new();
        for q in self.rfqs.iter() {
            for asked in q.vendors.iter().filter(|x| x.vendor_id == v && !x.sent_on.is_empty()) {
                card.rfqs += 1;
                if let Some(quote) = self.vendor_quotes.iter().find(|x| x.rfq_id == Some(q.id) && x.vendor_id == v) {
                    card.quotes += 1;
                    days.push(days_between(&asked.sent_on, &quote.received_on).max(0) as f64);
                }
            }
        }
        if !days.is_empty() {
            card.response_days = Some(round1(days.iter().sum::<f64>() / days.len() as f64));
        }

        let mut parts: Vec<(f64, f64)> = Vec::new();
        if let Some(x) = card.on_time_rate {
            parts.push((0.4, x));
        }
        if let Some(x) = card.quality {
            parts.push((0.3, x));
        }
        if let Some(x) = card.quantity_accuracy {
            parts.push((0.2, x));
        }
        if card.rfqs > 0 {
            // Answered within two days: full marks; ten less for every day more.
            let speed = card.response_days.map_or(0.0, |d| (100.0 - (d - 2.0).max(0.0) * 10.0).clamp(0.0, 100.0));
            parts.push((0.1, speed * card.quotes as f64 / card.rfqs as f64));
        }
        let weight: f64 = parts.iter().map(|p| p.0).sum();
        if weight > 0.0 {
            card.score = Some(round1(parts.iter().map(|p| p.0 * p.1).sum::<f64>() / weight));
        }
        card
    }
}

// ───────────────────────────── demo data ─────────────────────────────

/// A request for quotation of the demo company: sent to three vendors, two
/// of which have answered.
pub(crate) fn demo(db: &mut Database, today: &str, vendors: &[Id]) {
    let (Some(&a), Some(&b), Some(&c)) = (vendors.get(2), vendors.first(), vendors.get(1)) else { return };
    let pid = |db: &Database, sku: &str| db.products.iter().find(|p| p.sku == sku).map(|p| (p.id, p.name.clone()));
    let (Some((drv, drv_name)), Some((cable, cable_name))) = (pid(db, "DRV-24V"), pid(db, "CABLE-3M")) else { return };
    let sent = add_days(today, -5);
    let needed = add_days(today, 30);
    let number = db.next_doc_number(DocSeq::Rfq, &sent);
    let rfq = db.add(Rfq {
        number,
        date: add_days(today, -6),
        due_date: add_days(today, 3),
        status: RfqStatus::Sent,
        lines: vec![
            RfqLine { product_id: Some(drv), description: drv_name.clone(), quantity: 200.0, needed_on: needed.clone(), ..Default::default() },
            RfqLine { product_id: Some(cable), description: cable_name.clone(), quantity: 300.0, needed_on: needed, ..Default::default() },
        ],
        vendors: [a, b, c].iter().map(|v| RfqVendor { vendor_id: Some(*v), sent_on: sent.clone() }).collect(),
        notes: "Prices for the spring production run, delivered to our Berlin warehouse.".into(),
        ..Default::default()
    });
    let valid = add_days(today, 30);
    for (vendor, back, prices, freight, days, terms) in [
        (a, 3, [(8.9, 10u32, 100.0), (2.1, 10, 0.0)], 45.0, 30u32, "30 days net"),
        (b, 2, [(8.6, 21, 250.0), (2.25, 14, 0.0)], 80.0, 14, "14 days net, 2 % discount within 7 days"),
    ] {
        let lines = prices
            .iter()
            .enumerate()
            .map(|(i, (price, lead, min))| QuoteLine {
                rfq_line: i as u32 + 1,
                description: if i == 0 { drv_name.clone() } else { cable_name.clone() },
                quantity: if i == 0 { 200.0 } else { 300.0 },
                unit_price: *price,
                lead_time_days: *lead,
                min_qty: *min,
            })
            .collect();
        db.add(VendorQuote {
            rfq_id: Some(rfq),
            vendor_id: Some(vendor),
            received_on: add_days(today, -back),
            valid_until: valid.clone(),
            status: QuoteStatus::Received,
            lines,
            freight,
            payment_days: days,
            payment_terms: terms.into(),
            ..Default::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-13";

    fn quote(id: Id, vendor: Id, prices: &[(u32, f64)], freight: f64, valid_until: &str) -> VendorQuote {
        VendorQuote {
            id,
            number: format!("VQ-{id:05}"),
            rfq_id: Some(1),
            vendor_id: Some(vendor),
            received_on: "2026-12-10".into(),
            valid_until: valid_until.into(),
            lines: prices.iter().map(|(line, price)| QuoteLine { rfq_line: *line, quantity: 10.0, unit_price: *price, ..Default::default() }).collect(),
            freight,
            ..Default::default()
        }
    }

    fn two_lines() -> Database {
        let mut db = Database::default();
        db.rfqs.push(Rfq {
            id: 1,
            number: "RFQ-1".into(),
            status: RfqStatus::Sent,
            lines: vec![
                RfqLine { description: "A".into(), quantity: 10.0, ..Default::default() },
                RfqLine { description: "B".into(), quantity: 10.0, ..Default::default() },
            ],
            ..Default::default()
        });
        db
    }

    #[test]
    fn freight_is_shared_by_value_and_the_lowest_landed_cost_wins() {
        let mut db = two_lines();
        // Vendor 1: 10.00 and 30.00, freight 40 → 10 on line 1, 30 on line 2.
        db.vendor_quotes.push(quote(1, 1, &[(1, 10.0), (2, 30.0)], 40.0, ""));
        // Vendor 2: no freight, 9.50 and 32.90.
        db.vendor_quotes.push(quote(2, 2, &[(1, 9.5), (2, 32.9)], 0.0, ""));
        let c = db.compare_quotes(1, TODAY).unwrap();
        let first = &c.lines[0];
        assert!(money::same(first.offers[0].extra, 10.0) && money::same(first.offers[0].landed, 110.0));
        assert_eq!(first.best_price, Some(2));
        assert_eq!(first.best_landed, Some(2), "95 against 110");
        assert_eq!(c.lines[1].best_landed, Some(2), "329 against 300 + 30");
        assert_eq!(c.best_total, Some(2));
        assert_eq!(c.suggested(), vec![RfqAward { line: 1, quote_id: 2 }, RfqAward { line: 2, quote_id: 2 }]);
        assert_eq!(c.all_to(1).len(), 2);
    }

    #[test]
    fn a_quote_that_ran_out_is_never_the_best() {
        let mut db = two_lines();
        db.vendor_quotes.push(quote(1, 1, &[(1, 5.0)], 0.0, "2026-12-12"));
        db.vendor_quotes.push(quote(2, 2, &[(1, 9.0)], 0.0, TODAY));
        let c = db.compare_quotes(1, TODAY).unwrap();
        assert!(c.lines[0].offers[0].expired && !c.lines[0].offers[1].expired, "valid through its last day");
        assert_eq!(c.lines[0].best_landed, Some(2));
        assert_eq!(c.lines[1].best_landed, None, "nobody quoted line 2");
        assert_eq!(c.best_total, None, "no quote prices every line");
    }

    #[test]
    fn late_goods_lower_the_on_time_rate() {
        let mut db = Database::default();
        let po = |id: Id, expected: &str| PurchaseOrder {
            id,
            number: format!("PO-{id}"),
            vendor_id: Some(7),
            date: "2026-11-01".into(),
            expected_date: expected.into(),
            status: PoStatus::Received,
            lines: vec![DocLine { product_id: Some(1), quantity: 10.0, unit_price: 2.0, ..Default::default() }],
            ..Default::default()
        };
        let receipt = |id: Id, po: Id, date: &str| Receipt {
            id,
            purchase_order_id: Some(po),
            date: date.into(),
            status: ShipStatus::Done,
            lines: vec![ShipLine { order_line: Some(0), product_id: Some(1), quantity: 10.0, ..Default::default() }],
            ..Default::default()
        };
        db.purchase_orders.push(po(1, "2026-11-10"));
        db.receipts.push(receipt(1, 1, "2026-11-09"));
        let on_time = db.vendor_scorecard(7);
        assert_eq!(on_time.on_time_rate, Some(100.0));
        assert_eq!(on_time.quantity_accuracy, Some(100.0));
        db.purchase_orders.push(po(2, "2026-11-10"));
        db.receipts.push(receipt(2, 2, "2026-11-20"));
        let late = db.vendor_scorecard(7);
        assert_eq!((late.receipts, late.on_time, late.on_time_rate), (2, 1, Some(50.0)));
        assert!(late.score < on_time.score);
        assert_eq!(late.orders, 2);
        assert!(money::same(late.spend, 40.0));
        assert_eq!(late.price_trend_pct, Some(0.0));
        assert_eq!(db.vendor_scorecard(8).score, None, "nothing to go by");
    }
}
