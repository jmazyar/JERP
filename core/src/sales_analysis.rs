//! Sales analysis: what was sold, to whom, by whom, when, and with what
//! margin, from the posted invoice lines of a period minus the credit notes.
//!
//! * **Revenue** is net (without VAT): the lines of invoices posted in the
//!   period, less the invoices cancelled in it and the credit notes issued in
//!   it (as [`Database::sales_by_customer`] counts them).
//! * **Cost** is the cost of goods sold where JERP knows it: the cost at which
//!   the goods of the invoice's sales order left the warehouse. Services,
//!   and invoices written without an order, have no cost here. Goods that
//!   came back into stock with a return take their cost back.
//! * **Margin** is revenue less cost.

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
    /// Margin in percent of revenue (`None` without revenue).
    pub margin_pct: Option<f64>,
    /// Invoices and credit notes in the group.
    pub documents: usize,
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
}

impl Database {
    /// The cost per unit at which each product of a sales order left the
    /// warehouse (from its delivery moves).
    fn delivered_costs(&self, order: Option<Id>) -> HashMap<Id, f64> {
        let Some(so) = order.and_then(|o| self.get::<SalesOrder>(o)) else { return HashMap::new() };
        let mut sums: HashMap<Id, (f64, f64)> = HashMap::new();
        for m in self.stock_moves.iter().filter(|m| m.kind == MoveKind::Delivery && !so.number.is_empty() && m.reference.contains(so.number.as_str())) {
            if let Some(p) = m.product_id {
                let e = sums.entry(p).or_insert((0.0, 0.0));
                e.0 += -m.quantity;
                e.1 += -m.quantity * m.unit_cost;
            }
        }
        sums.into_iter().filter(|(_, (q, _))| *q > 0.0).map(|(p, (q, c))| (p, c / q)).collect()
    }

    /// The sales analysis of a period, grouped. Rows by revenue (months in
    /// order), without groups that come to nothing.
    pub fn sales_analysis(&self, from: &str, to: &str, group: SalesGroup) -> Vec<SalesRow> {
        let (from, to) = (range_bound(from), range_bound(to));
        let within = |d: &str| d >= from.as_str() && d <= to.as_str();
        let mut sold: Vec<Sold> = Vec::new();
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
            let costs = self.delivered_costs(i.sales_order_id);
            let owner = i.owner_id.or_else(|| i.sales_order_id.and_then(|o| self.get::<SalesOrder>(o)).and_then(|o| o.owner_id));
            for line in &i.lines {
                let unit_cost = line.product_id.and_then(|p| costs.get(&p).copied());
                sold.push(Sold { customer: i.customer_id, owner, date, line, sign, unit_cost, counts_qty: true, document: i.title() });
            }
        }
        for r in self.return_orders.iter().filter(|r| r.status == ReturnStatus::Credited) {
            let date = r.journal_id.and_then(|j| self.get::<JournalEntry>(j)).map_or(r.date.as_str(), |j| j.date.as_str());
            if !within(date) {
                continue;
            }
            let invoice = r.invoice_id.and_then(|i| self.get::<Invoice>(i));
            let costs = if r.restock && !r.credit_only { self.delivered_costs(invoice.and_then(|i| i.sales_order_id)) } else { HashMap::new() };
            let owner = invoice.and_then(|i| i.owner_id);
            let document = if r.credit_number.is_empty() { r.number.clone() } else { r.credit_number.clone() };
            for line in &r.lines {
                let unit_cost = line.product_id.and_then(|p| costs.get(&p).copied());
                sold.push(Sold { customer: r.customer_id, owner, date, line, sign: -1.0, unit_cost, counts_qty: !r.credit_only, document: document.clone() });
            }
        }

        let mut rows: HashMap<String, (SalesRow, Vec<String>)> = HashMap::new();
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
            let (row, docs) = rows.entry(label.clone()).or_insert_with(|| (SalesRow { label, ..Default::default() }, Vec::new()));
            // A credit note of amounts only (a price reduction) brings no goods back.
            if s.counts_qty {
                row.quantity += s.sign * s.line.quantity;
            }
            row.revenue = money::add(row.revenue, s.sign * s.line.subtotal());
            if let Some(c) = s.unit_cost {
                row.cost = money::add(row.cost, money::round2(s.sign * c * s.line.quantity));
            }
            if !docs.contains(&s.document) {
                docs.push(s.document.clone());
            }
        }
        let mut out: Vec<SalesRow> = rows
            .into_values()
            .map(|(mut r, docs)| {
                r.quantity = (r.quantity * 10_000.0).round() / 10_000.0;
                r.margin = money::add(r.revenue, -r.cost);
                r.margin_pct = (r.revenue != 0.0).then(|| (r.margin / r.revenue * 1000.0).round() / 10.0);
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
