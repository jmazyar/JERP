//! Purchasing: receipts within what was ordered, orders billed once.

use std::collections::HashMap;

use super::sales::item_name;
use super::{amount, quantity, AreaReport, Finding, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;
use crate::validation::{quantities, LineKey as Item, QTY_EPS};

pub(super) const AREA: &str = "Purchasing";

pub(super) fn check(db: &Database) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let products: HashMap<Id, &Product> = db.products.iter().map(|p| (p.id, p)).collect();
    let bills: HashMap<Id, &Bill> = db.bills.iter().map(|b| (b.id, b)).collect();
    let mut received: HashMap<(&str, Id), f64> = HashMap::new();
    for m in db.stock_moves.iter().filter(|m| m.kind == MoveKind::Receipt) {
        if let Some(p) = m.product_id {
            *received.entry((m.reference.as_str(), p)).or_default() += m.quantity;
        }
    }
    let mut bills_of_po: HashMap<Id, Vec<&Bill>> = HashMap::new();
    for b in db.bills.iter().filter(|b| b.status != InvoiceStatus::Cancelled) {
        if let Some(po) = b.purchase_order_id {
            bills_of_po.entry(po).or_default().push(b);
        }
    }
    for po in &db.purchase_orders {
        r.checked += 1;
        let ordered = quantities(&po.lines);
        let stockable = |p: Id| products.get(&p).is_some_and(|p| p.kind != ProductKind::Service);
        let mut items: Vec<(Id, f64)> =
            ordered.iter().filter_map(|(it, q)| if let Item::Product(p) = it { Some((*p, *q)) } else { None }).filter(|(p, _)| stockable(*p)).collect();
        items.sort_by_key(|x| x.0);
        let mut any = false;
        if !po.number.is_empty() {
            for (p, q) in &items {
                let got = received.get(&(po.number.as_str(), *p)).copied().unwrap_or(0.0);
                any |= got != 0.0;
                if got > q + QTY_EPS {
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
            PoStatus::Draft | PoStatus::Ordered | PoStatus::Cancelled if any => r.add(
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
        if list.len() > 1 {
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
                if b.status != InvoiceStatus::Cancelled && !money::same(pt, bt) {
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
