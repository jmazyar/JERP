//! Sales analysis: what was sold, to whom, by whom, when, and with what
//! margin, from the posted invoice lines of a period minus the credit notes.
//!
//! * **Revenue** is net (without VAT): the lines of invoices posted in the
//!   period, less the invoices cancelled in it and the credit notes issued in
//!   it (as [`Database::sales_by_customer`] counts them).
//! * **Cost** is the cost of goods sold where JERP knows it: the cost at which
//!   the goods of the invoice's sales order left the warehouse, up to the
//!   invoice's date (a later delivery of the same order belongs to a later
//!   invoice and does not change this one). Goods that came back into stock
//!   with a return take their cost back.
//! * **Without cost** is the revenue of lines whose cost JERP does not know:
//!   services, and goods invoiced without a delivery of a sales order. An
//!   unknown cost is not a cost of zero.
//! * **Margin** is revenue less cost; **margin %** is that of the lines whose
//!   cost is known, so lines without a cost do not make it look higher.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::model::*;
use crate::money;
use crate::records::Hooks;
use crate::reports::range_bound;
use crate::util::period_of;

/// How the analysis is grouped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SalesGroup {
    #[default]
    Customer,
    Product,
    Category,
    Salesperson,
    Month,
}

impl SalesGroup {
    pub const ALL: [SalesGroup; 5] = [SalesGroup::Customer, SalesGroup::Product, SalesGroup::Category, SalesGroup::Salesperson, SalesGroup::Month];

    pub fn label(self) -> &'static str {
        match self {
            SalesGroup::Customer => "Customer",
            SalesGroup::Product => "Product",
            SalesGroup::Category => "Product category",
            SalesGroup::Salesperson => "Salesperson",
            SalesGroup::Month => "Month",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SalesGroup::Customer => "customer",
            SalesGroup::Product => "product",
            SalesGroup::Category => "category",
            SalesGroup::Salesperson => "salesperson",
            SalesGroup::Month => "month",
        }
    }

    pub fn parse(s: &str) -> Option<SalesGroup> {
        SalesGroup::ALL.into_iter().find(|g| g.as_str() == s)
    }
}

/// One group of the analysis.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SalesRow {
    /// What the group is: a customer's name, a product, `2026-12` …
    pub label: String,
    pub quantity: f64,
    /// Net revenue.
    pub revenue: f64,
    /// Cost of goods sold, where known.
    pub cost: f64,
    pub margin: f64,
    /// Revenue of the lines whose cost is not known (services, goods sold
    /// without a delivery): their margin is unknown, not 100 %.
    pub uncosted: f64,
    /// Margin in percent of the revenue whose cost is known (`None` without such revenue).
    pub margin_pct: Option<f64>,
    /// Invoices and credit notes in the group.
    pub documents: usize,
}

/// Goods of a sales order that left the warehouse.
struct Delivered<'a> {
    date: &'a str,
    product: Id,
    quantity: f64,
    unit_cost: f64,
}

/// The deliveries of each sales order.
type Deliveries<'a> = HashMap<Id, Vec<Delivered<'a>>>;

/// The average cost per unit of each product of some deliveries.
fn average_costs<'a>(moves: impl Iterator<Item = &'a Delivered<'a>>) -> HashMap<Id, f64> {
    let mut sums: HashMap<Id, (f64, f64)> = HashMap::new();
    for m in moves {
        let e = sums.entry(m.product).or_insert((0.0, 0.0));
        e.0 += m.quantity;
        e.1 += m.quantity * m.unit_cost;
    }
    sums.into_iter().filter(|(_, (q, _))| *q > 0.0).map(|(p, (q, c))| (p, c / q)).collect()
}

/// The cost per unit at which each product of a sales order left the
/// warehouse, by the deliveries up to `until` (all of them when none was by
/// then, as for an invoice written before the goods went out).
fn delivered_costs(deliveries: &Deliveries, order: Option<Id>, until: &str) -> HashMap<Id, f64> {
    let Some(moves) = order.and_then(|o| deliveries.get(&o)) else { return HashMap::new() };
    let by_then = average_costs(moves.iter().filter(|m| m.date <= until));
    if by_then.is_empty() {
        average_costs(moves.iter())
    } else {
        by_then
    }
}

/// One line sold (or credited, with negative amounts).
struct Sold<'a> {
    customer: Option<Id>,
    owner: Option<Id>,
    date: &'a str,
    line: &'a DocLine,
    /// 1 for a sale, -1 for a cancellation or credit.
    sign: f64,
    unit_cost: Option<f64>,
    /// Goods went out or came back (not for a credit note of amounts only).
    counts_qty: bool,
    document: String,
    /// The exchange rate of a document in another currency (0: the company's).
    rate: f64,
}

impl Database {
    /// The delivery moves of each sales order, found in one pass over the
    /// stock moves (a delivery move names its order's number).
    fn deliveries_by_order(&self) -> Deliveries<'_> {
        let by_number: HashMap<&str, Id> = self.sales_orders.iter().filter(|o| !o.number.is_empty()).map(|o| (o.number.as_str(), o.id)).collect();
        let mut out: Deliveries = HashMap::new();
        for m in self.stock_moves.iter().filter(|m| m.kind == MoveKind::Delivery) {
            if let (Some(p), Some(o)) = (m.product_id, by_number.get(m.reference.as_str())) {
                out.entry(*o).or_default().push(Delivered { date: m.date.as_str(), product: p, quantity: -m.quantity, unit_cost: m.unit_cost });
            }
        }
        out
    }

    /// The sales analysis of a period, grouped. Rows by revenue (months in
    /// order), without groups that come to nothing.
    pub fn sales_analysis(&self, from: &str, to: &str, group: SalesGroup) -> Vec<SalesRow> {
        let (from, to) = (range_bound(from), range_bound(to));
        let within = |d: &str| d >= from.as_str() && d <= to.as_str();
        let mut sold: Vec<Sold> = Vec::new();
        let deliveries = self.deliveries_by_order();
        for i in &self.invoices {
            let reversal = || {
                i.journal_id
                    .and_then(|j| self.get::<JournalEntry>(j))
                    .and_then(|j| j.reversed_by)
                    .and_then(|r| self.get::<JournalEntry>(r))
                    .map(|r| r.date.as_str())
            };
            let (sign, date) = match i.status {
                InvoiceStatus::Draft => continue,
                // A cancelled draft never counted; a cancelled invoice counts
                // in the period it was posted and back in the one it was cancelled.
                InvoiceStatus::Cancelled => match reversal() {
                    Some(d) => match (within(&i.date), within(d)) {
                        (true, false) => (1.0, i.date.as_str()),
                        (false, true) => (-1.0, d),
                        _ => continue,
                    },
                    None => continue,
                },
                _ if within(&i.date) => (1.0, i.date.as_str()),
                _ => continue,
            };
            let costs = delivered_costs(&deliveries, i.sales_order_id, &i.date);
            let owner = i.owner_id.or_else(|| i.sales_order_id.and_then(|o| self.get::<SalesOrder>(o)).and_then(|o| o.owner_id));
            let rate = if i.at_rate() { i.exchange_rate } else { 0.0 };
            for line in &i.lines {
                let unit_cost = line.product_id.and_then(|p| costs.get(&p).copied());
                sold.push(Sold { customer: i.customer_id, owner, date, line, sign, unit_cost, counts_qty: true, document: i.title(), rate });
            }
        }
        for r in self.return_orders.iter().filter(|r| r.status == ReturnStatus::Credited) {
            let date = r.journal_id.and_then(|j| self.get::<JournalEntry>(j)).map_or(r.date.as_str(), |j| j.date.as_str());
            if !within(date) {
                continue;
            }
            let invoice = r.invoice_id.and_then(|i| self.get::<Invoice>(i));
            let costs = match invoice {
                Some(i) if r.restock && !r.credit_only => delivered_costs(&deliveries, i.sales_order_id, &i.date),
                _ => HashMap::new(),
            };
            let owner = invoice.and_then(|i| i.owner_id);
            let document = if r.credit_number.is_empty() { r.number.clone() } else { r.credit_number.clone() };
            let rate = if self.is_foreign(&r.currency) { r.exchange_rate } else { 0.0 };
            for line in &r.lines {
                let unit_cost = line.product_id.and_then(|p| costs.get(&p).copied());
                sold.push(Sold { customer: r.customer_id, owner, date, line, sign: -1.0, unit_cost, counts_qty: !r.credit_only, document: document.clone(), rate });
            }
        }

        // Per group: the row, its documents, and the revenue whose cost is known.
        let mut rows: HashMap<String, (SalesRow, Vec<String>, f64)> = HashMap::new();
        for s in &sold {
            let product = s.line.product_id.and_then(|p| self.get::<Product>(p));
            let label = match group {
                SalesGroup::Customer => s.customer.map(|c| self.title_of(EntityKind::Customer, c)).filter(|t| !t.is_empty()).unwrap_or_else(|| "No customer".into()),
                SalesGroup::Product => match product {
                    Some(p) => p.name.clone(),
                    None => "Other (lines without a product)".into(),
                },
                SalesGroup::Category => product.map(|p| p.category.trim().to_string()).filter(|c| !c.is_empty()).unwrap_or_else(|| "No category".into()),
                SalesGroup::Salesperson => s
                    .owner
                    .and_then(|u| self.get::<User>(u))
                    .map(|u| if u.full_name.trim().is_empty() { u.username.clone() } else { u.full_name.clone() })
                    .unwrap_or_else(|| "Unassigned".into()),
                SalesGroup::Month => period_of(s.date),
            };
            let (row, docs, costed) = rows.entry(label.clone()).or_insert_with(|| (SalesRow { label, ..Default::default() }, Vec::new(), 0.0));
            // A credit note of amounts only (a price reduction) brings no goods back.
            if s.counts_qty {
                row.quantity += s.sign * s.line.quantity;
            }
            // In the company's currency, at the document's rate.
            let net = s.sign * s.line.subtotal();
            let revenue = if s.rate > 0.0 { money::convert(net, s.rate) } else { net };
            row.revenue = money::add(row.revenue, revenue);
            match s.unit_cost {
                Some(c) => {
                    row.cost = money::add(row.cost, money::round2(s.sign * c * s.line.quantity));
                    *costed = money::add(*costed, revenue);
                }
                // A credit note of amounts only has no goods: its cost is not unknown.
                None if !s.counts_qty => *costed = money::add(*costed, revenue),
                None => row.uncosted = money::add(row.uncosted, revenue),
            }
            if !docs.contains(&s.document) {
                docs.push(s.document.clone());
            }
        }
        let mut out: Vec<SalesRow> = rows
            .into_values()
            .map(|(mut r, docs, costed)| {
                r.quantity = (r.quantity * 10_000.0).round() / 10_000.0;
                r.margin = money::add(r.revenue, -r.cost);
                r.margin_pct = (costed != 0.0).then(|| (money::add(costed, -r.cost) / costed * 1000.0).round() / 10.0);
                r.documents = docs.len();
                r
            })
            .filter(|r| r.revenue != 0.0 || r.cost != 0.0)
            .collect();
        match group {
            SalesGroup::Month => out.sort_by(|a, b| a.label.cmp(&b.label)),
            _ => out.sort_by(|a, b| b.revenue.partial_cmp(&a.revenue).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.label.cmp(&b.label))),
        }
        out
    }
}
