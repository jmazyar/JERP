//! Purchasing: receipts within what was ordered, orders billed once.

use std::collections::HashMap;

use super::sales::item_name;
use super::{amount, quantity, AreaReport, Finding, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;
use crate::validation::{LineKey as Item, QTY_EPS};

pub(super) const AREA: &str = "Purchasing";

pub(super) fn check(db: &Database) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let products: HashMap<Id, &Product> = db.products.iter().map(|p| (p.id, p)).collect();
    let bills: HashMap<Id, &Bill> = db.bills.iter().map(|b| (b.id, b)).collect();
    let mut received: HashMap<(&str, Id), f64> = HashMap::new();
    // Received less sent back to the vendor.
    for m in db.stock_moves.iter().filter(|m| matches!(m.kind, MoveKind::Receipt | MoveKind::VendorReturn)) {
        if let Some(p) = m.product_id {
            *received.entry((m.reference.as_str(), p)).or_default() += m.quantity;
        }
    }
    let tolerance = 1.0 + db.settings.stock.over_receipt_pct.max(0.0) / 100.0;
    let mut bills_of_po: HashMap<Id, Vec<&Bill>> = HashMap::new();
    for b in db.bills.iter().filter(|b| b.status != InvoiceStatus::Cancelled && !b.credit_note) {
        if let Some(po) = b.purchase_order_id {
            bills_of_po.entry(po).or_default().push(b);
        }
    }
    for po in &db.purchase_orders {
        r.checked += 1;
        // In stock units: a line in boxes of 12 receives 12 a box.
        let stockable = |p: Id| products.get(&p).is_some_and(|p| p.kind != ProductKind::Service);
        let mut ordered: std::collections::BTreeMap<Id, f64> = std::collections::BTreeMap::new();
        for l in &po.lines {
            if let Some(p) = l.product_id.filter(|p| stockable(*p)) {
                *ordered.entry(p).or_default() += l.stock_quantity();
            }
        }
        let items: Vec<(Id, f64)> = ordered.into_iter().collect();
        let mut any = false;
        if !po.number.is_empty() {
            for (p, q) in &items {
                let got = received.get(&(po.number.as_str(), *p)).copied().unwrap_or(0.0);
                any |= got.abs() > QTY_EPS;
                if got > q * tolerance + QTY_EPS {
                    r.add(
                        Finding::new(
                            Severity::Critical,
                            AREA,
                            format!("{} of {} were received on purchase order {}, but only {} were ordered.", quantity(got), item_name(&products, &Item::Product(*p)), po.number, quantity(*q)),
                        )
                        .on(po)
                        .values(format!("at most {}", quantity(*q)), quantity(got))
                        .fix("Count the goods; post an inventory adjustment for what is not really there, or ask the vendor to bill the extra quantity."),
                    );
                }
            }
        }
        match po.status {
            // Ordered: received in part, the rest still to come.
            PoStatus::Draft | PoStatus::Cancelled if any => r.add(
                Finding::new(Severity::Critical, AREA, format!("Goods were received on purchase order {} although it is still {}.", po.number, po.status))
                    .on(po)
                    .fix("Check the receipt; post an inventory adjustment to take out goods that never arrived."),
            ),
            PoStatus::Received | PoStatus::Billed if !any && !items.is_empty() => r.add(
                Finding::new(Severity::Warning, AREA, format!("Purchase order {} is marked {} but no goods receipt is in the stock ledger.", po.number, po.status))
                    .on(po)
                    .fix("Book the received goods with an inventory adjustment if they are in stock."),
            ),
            _ => {}
        }
        let list = bills_of_po.get(&po.id).cloned().unwrap_or_default();
        // Bills that name the order's lines may bill it in parts, but never
        // more of a line than was received (and the company's tolerance).
        let in_parts = !list.is_empty() && list.iter().all(|b| b.lines.iter().any(|l| l.source_line.is_some()));
        if in_parts {
            let most = 1.0 + db.settings.stock.bill_quantity_tolerance_pct.max(0.0) / 100.0;
            let over: Vec<String> = po
                .lines
                .iter()
                .zip(db.po_progress(po))
                .enumerate()
                .filter(|(_, (_, p))| p.invoiced > p.done * most + QTY_EPS)
                .map(|(i, (l, p))| format!("line {} ({}): {} billed, {} received", i + 1, l.description, quantity(p.invoiced), quantity(p.done)))
                .collect();
            if !over.is_empty() {
                let numbers: Vec<&str> = list.iter().map(|b| b.number.as_str()).collect();
                let what = if list.len() > 1 {
                    format!("Purchase order {} was billed {} times ({}) for more than was received: {}.", po.number, list.len(), numbers.join(", "), over.join("; "))
                } else {
                    format!("Purchase order {} was billed for more than was received: {}.", po.number, over.join("; "))
                };
                r.add(
                    Finding::new(Severity::Critical, AREA, what)
                        .on(po)
                        .fix("Cancel a bill entered twice, or ask the vendor for a credit note for what was billed but never received (or receive the goods if they did arrive)."),
                );
            }
        }
        if list.len() > 1 && !in_parts {
            let numbers: Vec<&str> = list.iter().map(|b| b.number.as_str()).collect();
            r.add(
                Finding::new(Severity::Critical, AREA, format!("Purchase order {} was billed {} times: {}.", po.number, list.len(), numbers.join(", ")))
                    .on(po)
                    .values("1 bill", format!("{} bills", list.len()))
                    .fix(format!("Cancel the duplicate bill {} (ask the vendor for a credit note if it was paid).", numbers[numbers.len() - 1])),
            );
        }
        match po.bill_id.map(|b| (b, bills.get(&b))) {
            Some((_, Some(b))) => {
                if b.purchase_order_id != Some(po.id) {
                    r.add(
                        Finding::new(Severity::Warning, AREA, format!("Purchase order {} points to bill {}, which belongs to another order.", po.number, b.number))
                            .on(po)
                            .fix("Report it; the bill and the order should point to each other."),
                    );
                }
                let (pt, bt) = (totals(&po.lines).2, b.total());
                if b.status != InvoiceStatus::Cancelled && !in_parts && !money::same(pt, bt) {
                    r.add(
                        Finding::new(Severity::Warning, AREA, format!("Bill {} totals {}, but purchase order {} totals {}.", b.number, amount(bt), po.number, amount(pt)))
                            .on(po)
                            .amounts(pt, bt)
                            .fix("Check the prices with the vendor; ask for a credit note or a corrected bill for the difference."),
                    );
                }
            }
            None if po.status == PoStatus::Billed => r.add(
                Finding::new(Severity::Warning, AREA, format!("Purchase order {} is marked Billed but has no bill.", po.number))
                    .on(po)
                    .fix("Enter and post the vendor's bill for this order."),
            ),
            _ => {}
        }
    }
    r
}
