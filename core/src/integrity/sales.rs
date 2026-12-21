//! Sales & returns: deliveries and returns within what was ordered and
//! invoiced, orders invoiced once, leads converted once.

use std::collections::HashMap;

use rust_decimal::Decimal;

use super::{amount, quantity, AreaReport, Finding, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;
use crate::validation::{line_key, source_of, LineKey as Item, QTY_EPS as EPS};

pub(super) const AREA: &str = "Sales & returns";

pub(super) fn item_name(db_products: &HashMap<Id, &Product>, i: &Item) -> String {
    match i {
        Item::Product(p) => db_products.get(p).map(|p| p.name.clone()).unwrap_or_else(|| format!("product #{p}")),
        Item::Text(t) => format!("'{t}'"),
    }
}

pub(super) fn check(db: &Database) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let products: HashMap<Id, &Product> = db.products.iter().map(|p| (p.id, p)).collect();
    let invoices: HashMap<Id, &Invoice> = db.invoices.iter().map(|i| (i.id, i)).collect();

    // ── returns against their invoice ──
    // What has come back of each invoice line, by (invoice, line position).
    let mut returned: HashMap<(Id, usize), f64> = HashMap::new();
    let mut credited: HashMap<Id, Decimal> = HashMap::new();
    for ret in &db.return_orders {
        r.checked += 1;
        if !matches!(ret.status, ReturnStatus::Received | ReturnStatus::Credited) {
            continue;
        }
        let Some(inv) = ret.invoice_id.and_then(|i| invoices.get(&i)) else { continue };
        // A credit note only credits amounts: it takes no lines back.
        for l in ret.lines.iter().filter(|_| !ret.credit_only) {
            let Some(i) = source_of(inv, l) else {
                let name = item_name(&products, &line_key(l));
                r.add(
                    Finding::new(Severity::Warning, AREA, format!("Return {} takes back {} of {name}, which is not on invoice {}.", ret.number, quantity(l.quantity), inv.number))
                        .on(ret)
                        .values("0", quantity(l.quantity))
                        .fix(format!("Check the return; if the goods were not bought on {}, issue a corrective invoice or link the right invoice on a new return.", inv.number)),
                );
                continue;
            };
            let sold = &inv.lines[i];
            let max = sold.quantity;
            let total = returned.entry((inv.id, i)).or_default();
            *total += l.quantity;
            if *total > max + EPS {
                let name = item_name(&products, &line_key(sold));
                r.add(
                    Finding::new(
                        Severity::Critical,
                        AREA,
                        format!(
                            "Returns of {name} on invoice {} line {} add up to {}, but only {} were invoiced on that line (return {} is the one that goes over).",
                            inv.number,
                            i + 1,
                            quantity(*total),
                            quantity(max),
                            ret.number
                        ),
                    )
                    .on(ret)
                    .values(format!("at most {}", quantity(max)), quantity(*total))
                    .fix(format!("Invoice the {} extra units to the customer (or post an inventory adjustment if they were never received), and do not credit them again.", quantity(*total - max))),
                );
            }
            if (l.unit_price - sold.unit_price).abs() > 0.005 || (l.discount_pct - sold.discount_pct).abs() > 1e-9 || (l.tax_rate - sold.tax_rate).abs() > 1e-9 {
                r.add(
                    Finding::new(
                        Severity::Info,
                        AREA,
                        format!("Return {} credits {name} at another price, discount or tax rate than invoice {} line {}.", ret.number, inv.number, i + 1, name = item_name(&products, &line_key(l))),
                    )
                    .on(ret)
                    .values(format!("{} − {}% at {}% tax", amount(sold.unit_price), sold.discount_pct, sold.tax_rate), format!("{} − {}% at {}% tax", amount(l.unit_price), l.discount_pct, l.tax_rate))
                    .fix("Usually a return from an imported file. If the customer was credited too much or too little, settle the difference with an invoice or a manual credit."),
                );
            }
        }
        if ret.status == ReturnStatus::Credited {
            let total = db.credited_amounts(ret).2;
            let sum = credited.entry(inv.id).or_default();
            *sum += money::dec(total);
            let sum = money::num(*sum);
            // A credit note only (goodwill) may go above the invoice when the
            // company allows it: the excess was kept as customer credit.
            if money::cents(sum) > money::cents(inv.total()) && ret.credit_only {
                r.add(
                    Finding::new(
                        Severity::Info,
                        AREA,
                        format!("Credit notes on invoice {} add up to {}, more than the invoice total of {}: credit note {} credited more than the invoice, the excess kept as customer credit.", inv.number, amount(sum), amount(inv.total()), ret.number),
                    )
                    .on(ret)
                    .values(format!("at most {}", amount(inv.total())), amount(sum))
                    .fix("Nothing to do if the goodwill credit was intended (Company settings → Sales & CRM allows credit notes above the invoice)."),
                );
            } else if money::cents(sum) > money::cents(inv.total()) {
                r.add(
                    Finding::new(
                        Severity::Critical,
                        AREA,
                        format!("Credit notes on invoice {} add up to {}, more than the invoice total of {}.", inv.number, amount(sum), amount(inv.total())),
                    )
                    .on(ret)
                    .values(format!("at most {}", amount(inv.total())), amount(sum))
                    .fix(format!("Invoice the {} credited too much to the customer again with a new invoice.", amount(sum - inv.total()))),
                );
            }
            if inv.status == InvoiceStatus::Cancelled {
                r.add(
                    Finding::new(Severity::Critical, AREA, format!("Return {} was credited although invoice {} had already been cancelled: the customer was credited twice.", ret.number, inv.number))
                        .on(ret)
                        .amounts(0.0, total)
                        .fix("Invoice the credited amount to the customer again with a new invoice."),
                );
            }
        }
    }

    // ── refunds: never more than the customer paid on the invoice ──
    let mut received: HashMap<Id, Decimal> = HashMap::new();
    for p in db.payments.iter().filter(|p| p.direction == PaymentDirection::Incoming && p.received()) {
        if let Some(i) = p.invoice_id {
            *received.entry(i).or_default() += money::dec(p.amount);
        }
    }
    let mut refunded: HashMap<Id, (Decimal, &ReturnOrder)> = HashMap::new();
    for ret in db.return_orders.iter().filter(|x| x.refunded > 0.0) {
        if let Some(i) = ret.invoice_id {
            let e = refunded.entry(i).or_insert((Decimal::ZERO, ret));
            e.0 += money::dec(ret.refunded);
            e.1 = ret;
        }
    }
    let mut over: Vec<_> = refunded.into_iter().collect();
    over.sort_by_key(|x| x.0);
    for (iid, (sum, ret)) in over {
        let Some(inv) = invoices.get(&iid) else { continue };
        let paid = money::num(received.get(&iid).copied().unwrap_or_default());
        let sum = money::num(sum);
        if money::cents(sum) > money::cents(paid) {
            r.add(
                Finding::new(
                    Severity::Critical,
                    AREA,
                    format!("Refunds on invoice {} add up to {}, but the customer only paid {} on it (return {} is the latest).", inv.number, amount(sum), amount(paid), ret.number),
                )
                .on(ret)
                .values(format!("at most {}", amount(paid)), amount(sum))
                .fix(format!("Ask the customer to pay back the {} refunded too much, or invoice it again.", amount(sum - paid))),
            );
        }
    }

    // ── sales orders: invoiced once, delivered at most what was ordered ──
    let mut invoices_of_order: HashMap<Id, Vec<&Invoice>> = HashMap::new();
    for i in db.invoices.iter().filter(|i| i.status != InvoiceStatus::Cancelled) {
        if let Some(so) = i.sales_order_id {
            invoices_of_order.entry(so).or_default().push(i);
        }
    }
    let mut delivered: HashMap<(&str, Id), f64> = HashMap::new();
    for m in db.stock_moves.iter().filter(|m| m.kind == MoveKind::Delivery) {
        if let Some(p) = m.product_id {
            *delivered.entry((m.reference.as_str(), p)).or_default() -= m.quantity;
        }
    }
    let tolerance = 1.0 + db.settings.stock.over_delivery_pct.max(0.0) / 100.0;
    for so in &db.sales_orders {
        r.checked += 1;
        // Invoices that name their order lines may invoice an order in parts,
        // but never more of a line than was ordered (or delivered).
        let list = invoices_of_order.get(&so.id).map(Vec::as_slice).unwrap_or(&[]);
        let in_parts = !list.is_empty() && list.iter().all(|i| i.lines.iter().any(|l| l.source_line.is_some()));
        if in_parts {
            let over: Vec<String> = so
                .lines
                .iter()
                .zip(db.so_progress(so))
                .enumerate()
                .filter(|(_, (l, p))| p.invoiced > l.quantity.max(p.done) * tolerance + EPS)
                .map(|(i, (l, p))| format!("line {} ({}): {} invoiced, {} ordered", i + 1, l.description, quantity(p.invoiced), quantity(l.quantity)))
                .collect();
            if !over.is_empty() {
                let numbers: Vec<&str> = list.iter().map(|i| i.number.as_str()).collect();
                r.add(
                    Finding::new(
                        Severity::Critical,
                        AREA,
                        format!("Sales order {} was invoiced {} times ({}) for more than was ordered: {}.", so.number, list.len(), numbers.join(", "), over.join("; ")),
                    )
                    .on(so)
                    .fix(format!("Cancel the invoice that bills it again, {} (or issue a credit note if it has payments).", numbers[numbers.len() - 1])),
                );
            }
        }
        if let Some(list) = invoices_of_order.get(&so.id).filter(|l| l.len() > 1 && !in_parts) {
            let numbers: Vec<&str> = list.iter().map(|i| i.number.as_str()).collect();
            r.add(
                Finding::new(Severity::Critical, AREA, format!("Sales order {} was invoiced {} times: {}.", so.number, list.len(), numbers.join(", ")))
                    .on(so)
                    .values("1 invoice", format!("{} invoices", list.len()))
                    .fix(format!("Cancel the duplicate invoice {} (or issue a credit note if it has payments).", numbers[numbers.len() - 1])),
            );
        }
        if so.number.is_empty() {
            continue;
        }
        // In stock units: a line in boxes of 12 delivers 12 a box.
        let mut ordered: std::collections::BTreeMap<Id, f64> = std::collections::BTreeMap::new();
        for l in &so.lines {
            if let Some(p) = l.product_id {
                *ordered.entry(p).or_default() += l.stock_quantity();
            }
        }
        for (p, q) in ordered {
            let d = delivered.get(&(so.number.as_str(), p)).copied().unwrap_or(0.0);
            if d > q * tolerance + EPS {
                let name = item_name(&products, &Item::Product(p));
                r.add(
                    Finding::new(Severity::Critical, AREA, format!("{} of {name} were delivered on sales order {}, but only {} were ordered.", quantity(d), so.number, quantity(q)))
                        .on(so)
                        .values(format!("at most {}", quantity(q)), quantity(d))
                        .fix("Invoice the extra quantity to the customer, or book the goods back in with a customer return if they came back."),
                );
            }
        }
    }

    // ── leads: converted once ──
    let mut opp_from: HashMap<Id, &Lead> = HashMap::new();
    for l in &db.leads {
        r.checked += 1;
        let name = l.full_name();
        if l.status == LeadStatus::Converted {
            if l.customer_id.is_none() || l.opportunity_id.is_none() || l.converted_on.is_empty() {
                r.add(
                    Finding::new(Severity::Warning, AREA, format!("Lead {name} is marked converted but is not linked to the account and opportunity it became."))
                        .on(l)
                        .fix("Look up the account and opportunity created from this lead and link them; do not convert it again."),
                );
            }
        } else if l.opportunity_id.is_some() || !l.converted_on.is_empty() {
            r.add(
                Finding::new(
                    Severity::Warning,
                    AREA,
                    format!("Lead {name} was already converted (it has an opportunity) but its status is {}; converting it again would create a second account and opportunity.", l.status),
                )
                .on(l)
                .fix("Set the lead's status to Converted instead of converting it again."),
            );
        }
        if let Some(o) = l.opportunity_id {
            if let Some(first) = opp_from.get(&o) {
                r.add(
                    Finding::new(Severity::Warning, AREA, format!("Leads {} and {name} were both converted into the same opportunity.", first.full_name()))
                        .on(l)
                        .fix("Check whether the two leads are the same prospect; keep one opportunity and close the other as lost."),
                );
            } else {
                opp_from.insert(o, l);
            }
        }
    }
    r
}
