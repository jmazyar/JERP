//! Inventory: stock never negative (per warehouse, and of goods in
//! transit between warehouses), stock ledger value equal to the inventory
//! account.

use std::collections::HashMap;

use rust_decimal::Decimal;

use super::{amount, quantity, AreaReport, Finding, Ledger, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;

pub(super) const AREA: &str = "Inventory valuation";

const EPS: f64 = 1e-4;

pub(super) fn check(db: &Database, ledger: &Ledger) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let products: HashMap<Id, &Product> = db.products.iter().map(|p| (p.id, p)).collect();
    let warehouses: HashMap<Id, &Warehouse> = db.warehouses.iter().map(|w| (w.id, w)).collect();

    // Running quantity per product and warehouse, in the order the moves were
    // written (the order in which stock was checked when they were made).
    struct Run {
        qty: f64,
        lowest: f64,
        first_negative: Option<Id>,
    }
    let mut runs: HashMap<(Id, Option<Id>), Run> = HashMap::new();
    // Value of the moves, rounded per posting the way the workflows post them.
    let mut groups: HashMap<(String, &'static str, Id), Decimal> = HashMap::new();
    for m in &db.stock_moves {
        r.checked += 1;
        let Some(pid) = m.product_id else { continue };
        let run = runs.entry((pid, m.warehouse_id)).or_insert(Run { qty: 0.0, lowest: 0.0, first_negative: None });
        run.qty += m.quantity;
        if run.qty < -EPS && run.first_negative.is_none() {
            run.first_negative = Some(m.id);
        }
        run.lowest = run.lowest.min(run.qty);
        if let Some(p) = products.get(&pid) {
            if p.kind == ProductKind::Service {
                r.add(
                    Finding::new(Severity::Warning, AREA, format!("Stock move for {} although it is a service, which is not kept in stock.", p.name))
                        .on(m)
                        .fix("Post an adjustment that takes the quantity out again, and correct the product type only if it really is a stock item."),
                );
            }
        }
        if m.unit_cost < 0.0 {
            r.add(
                Finding::new(Severity::Warning, AREA, format!("Stock move {} has a negative unit cost.", m.reference))
                    .on(m)
                    .values("0.00 or more", amount(m.unit_cost))
                    .fix("Post an inventory adjustment at the right cost and a correcting journal entry."),
            );
        }
        // Manufacturing (consumption + production) and transfers are value-neutral
        // and post nothing; every other document posts its moves together.
        let (key, class, id) = match m.kind {
            MoveKind::Adjustment => (String::new(), "adjustment", m.id),
            MoveKind::Production | MoveKind::Consumption => (m.reference.clone(), "production", 0),
            MoveKind::Transfer => (m.reference.clone(), "transfer", 0),
            k => (m.reference.clone(), k.as_str(), 0),
        };
        *groups.entry((key, class, id)).or_default() += money::dec(m.quantity * m.unit_cost);
    }

    let mut keys: Vec<_> = runs.keys().copied().collect();
    keys.sort();
    for key in keys {
        let run = &runs[&key];
        let (pid, wh) = key;
        let pname = products.get(&pid).map(|p| p.name.clone()).unwrap_or_else(|| format!("product #{pid}"));
        // Moves without a warehouse are goods of a transfer on their way.
        let wname = match wh {
            Some(w) => warehouses.get(&w).map(|w| w.name.clone()).unwrap_or_else(|| format!("warehouse #{w}")),
            None => "transit".into(),
        };
        let target = |f: Finding| match products.get(&pid) {
            Some(p) => f.on(*p),
            None => f.about(EntityKind::Product, pid, pname.clone()),
        };
        if run.qty < -EPS {
            r.add(target(
                Finding::new(Severity::Critical, AREA, format!("Stock of {pname} in {wname} is negative: {}.", quantity(run.qty)))
                    .values("0 or more", quantity(run.qty))
                    .fix("Count the stock and post an inventory adjustment (or the missing goods receipt) to bring it back to the real quantity."),
            ));
        } else if run.first_negative.is_some() {
            r.add(target(
                Finding::new(
                    Severity::Warning,
                    AREA,
                    format!("Stock of {pname} in {wname} went down to {} at one point before later moves brought it back.", quantity(run.lowest)),
                )
                .values("0 or more", quantity(run.lowest))
                .fix("Check the dates of the receipts and deliveries; goods may have been shipped before they were booked in."),
            ));
        }
    }

    // Value of the stock ledger against the inventory account.
    r.checked += 1;
    let mut value = Decimal::ZERO;
    for v in groups.values() {
        value += money::round_dp(*v, 2);
    }
    let moves_value = money::num(value);
    let Some(balance) = ledger.net_debit("1200") else {
        r.add(Finding::new(Severity::Critical, AREA, "Account 1200 (inventory) is missing from the chart of accounts.").fix("Add account 1200 to the chart of accounts."));
        return r;
    };
    // Each posting rounds to the cent; allow for that.
    let tolerance = 0.05 + 0.0001 * groups.len() as f64;
    if (moves_value - balance).abs() > tolerance {
        r.add(
            Finding::new(
                Severity::Critical,
                AREA,
                format!(
                    "The stock ledger is worth {} at the cost of each move, but the inventory account 1200 shows {} (difference {}).",
                    amount(moves_value),
                    amount(balance),
                    amount(balance - moves_value)
                ),
            )
            .labelled("Account 1200")
            .amounts(moves_value, balance)
            .fix("Look for journal entries posted by hand to account 1200 and stock moves without a posting; post a correcting journal entry (or an inventory adjustment) for the difference."),
        );
    }

    // The stock report values quantities at the current average cost.
    r.checked += 1;
    let report_value = money::num(super::dsum(db.stock_levels().iter().map(|s| s.value)));
    let allowed = (balance.abs() * 0.001).max(1.0);
    if (report_value - balance).abs() > allowed {
        r.add(
            Finding::new(
                Severity::Warning,
                AREA,
                format!(
                    "The stock report values the stock at {} (quantity × average cost), but the inventory account 1200 shows {}.",
                    amount(report_value),
                    amount(balance)
                ),
            )
            .labelled("Stock valuation")
            .amounts(report_value, balance)
            .fix("Check products whose cost price was changed by hand or adjustments booked at a different cost; post an inventory revaluation journal entry for the difference."),
        );
    }
    r
}
