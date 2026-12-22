//! Deliveries and goods receipts, in parts: delivery notes with their back
//! orders, invoicing what was delivered (or ordered), goods receipts with
//! lots, bins and quarantine, vendor bills matched against the order and
//! the receipts (three-way match), returns to vendors and landed costs.
//!
//! Goods receipts book their value against GR/IR clearing (2050) at the
//! order price; the bills of the order clear it exactly. A billed price
//! that differs goes to purchase price variances (5200), other charges on
//! the bill to their own accounts.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money;
use crate::records::Hooks;
use crate::stock::{r4, serials, EPS, PRICE_VARIANCE, QUARANTINE_BIN};
use crate::util::*;

fn doc_number(prefix: &str, id: Id, current: &mut String) {
    if current.trim().is_empty() {
        *current = format!("{prefix}-{id:05}");
    }
}

/// Link the lines of a delivery or receipt to the order's lines and give
/// them the order line's product, unit and text.
fn link_lines(db: &Database, lines: &mut Vec<ShipLine>, order: &[DocLine], services: bool) -> Result<(), String> {
    lines.retain(|l| l.product_id.is_some() || l.order_line.is_some());
    for l in lines.iter_mut() {
        if !l.quantity.is_finite() || l.quantity < 0.0 {
            return Err("Quantities cannot be negative".into());
        }
        let named = l.order_line.map(|i| i as usize).filter(|i| order.get(*i).is_some_and(|o| l.product_id.is_none() || o.product_id == l.product_id));
        let i = named.or_else(|| order.iter().position(|o| o.product_id.is_some() && o.product_id == l.product_id)).ok_or_else(|| {
            let name = l.product_id.map(|p| db.title_of(EntityKind::Product, p)).unwrap_or_default();
            format!("{name} is not on the order")
        })?;
        let o = &order[i];
        if !services && !db.is_stocked(o.product_id) {
            return Err(format!("{} is not kept in stock: nothing to ship", o.description));
        }
        l.order_line = Some(i as u32);
        l.product_id = o.product_id;
        l.unit = o.unit.clone();
        l.unit_factor = o.unit_factor;
        if l.description.trim().is_empty() {
            l.description = o.description.clone();
        }
        l.lot = l.lot.trim().to_string();
        l.bin = l.bin.trim().to_string();
    }
    Ok(())
}

impl Hooks for Delivery {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        let so = self.sales_order_id.and_then(|o| db.get::<SalesOrder>(o)).ok_or("Choose the sales order")?;
        if self.date.trim().is_empty() {
            return Err("Date is required".into());
        }
        self.customer_id = so.customer_id;
        if self.warehouse_id.is_none() {
            self.warehouse_id = so.warehouse_id.or_else(|| db.warehouses.first().map(|w| w.id));
        }
        link_lines(db, &mut self.lines, &so.lines, false)?;
        crate::picking::check_packages(&self.lines, &self.packages)
    }
    fn assign_number(&mut self, id: Id) {
        doc_number("DN", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != ShipStatus::Draft
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.status = o.status;
                self.sales_order_id = o.sales_order_id;
            }
            None => self.status = ShipStatus::Draft,
        }
    }
}

impl Hooks for Receipt {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        let po = self.purchase_order_id.and_then(|o| db.get::<PurchaseOrder>(o)).ok_or("Choose the purchase order")?;
        if self.date.trim().is_empty() {
            return Err("Date is required".into());
        }
        self.vendor_id = po.vendor_id;
        if let Some(r) = self.receipt_id {
            let orig = db.get::<Receipt>(r).ok_or("The goods receipt to return goods from no longer exists")?;
            if orig.is_return() || orig.status != ShipStatus::Done || orig.purchase_order_id != self.purchase_order_id {
                return Err(format!("Goods can only be returned from a done goods receipt of the same order, not from {}", orig.number));
            }
            self.warehouse_id = orig.warehouse_id;
        }
        if self.warehouse_id.is_none() {
            self.warehouse_id = po.warehouse_id.or_else(|| db.warehouses.first().map(|w| w.id));
        }
        link_lines(db, &mut self.lines, &po.lines, true)?;
        // Costs are set when the receipt is done.
        for l in self.lines.iter_mut() {
            l.unit_cost = 0.0;
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        doc_number(if self.is_return() { "RV" } else { "GR" }, id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != ShipStatus::Draft
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.status = o.status;
                self.purchase_order_id = o.purchase_order_id;
                self.receipt_id = o.receipt_id;
                self.bill_id = o.bill_id;
                self.journal_id = o.journal_id;
                self.quarantine = o.quarantine;
            }
            None => {
                self.status = ShipStatus::Draft;
                self.bill_id = None;
                self.journal_id = None;
                self.quarantine = false;
            }
        }
    }
}

/// `(lot, bin, stock quantity)` to take or put.
type Pick = (String, String, f64);

impl Database {
    /// Where a line of a bill is booked: its account, the bill's, the
    /// product's, the vendor's, else other expenses.
    fn charge_account(&self, bill: &Bill, l: &DocLine) -> Result<Id, String> {
        let valid = |a: Option<Id>| a.filter(|a| self.get::<Account>(*a).is_some());
        let product = l.product_id.and_then(|p| self.get::<Product>(p));
        let vendor = bill.vendor_id.and_then(|v| self.get::<Vendor>(v));
        match valid(l.account_id)
            .or_else(|| valid(bill.expense_account_id))
            .or_else(|| valid(product.and_then(|p| p.expense_account_id)))
            .or_else(|| valid(vendor.and_then(|v| v.expense_account_id)))
        {
            Some(a) => Ok(a),
            None => self.acct("6900"),
        }
    }

    /// The expense account of a service received on a purchase order.
    fn service_account(&self, product: Option<Id>) -> Result<Id, String> {
        match product.and_then(|p| self.get::<Product>(p)).and_then(|p| p.expense_account_id).filter(|a| self.get::<Account>(*a).is_some()) {
            Some(a) => Ok(a),
            None => self.acct("6900"),
        }
    }

    fn is_import_vat(&self, l: &DocLine) -> bool {
        self.line_tax(l).kind == crate::tax::TaxKind::ImportVat
    }

    /// The customer's address, for a delivery note.
    fn ship_address_of(&self, so: &SalesOrder) -> String {
        if !so.ship_address.trim().is_empty() {
            return so.ship_address.clone();
        }
        let ship = self.address_text(so.customer_id, AddressKind::Shipping);
        if !ship.is_empty() {
            return ship;
        }
        self.address_text(so.customer_id, AddressKind::Billing)
    }

    /// Bins (and lots) to take `qty` stock units of a product from, when the
    /// line names no bin: goods without a bin first, then by bin; never from
    /// quarantine.
    fn pick_bins(&self, product: Id, warehouse: Id, lot: Option<&str>, qty: f64) -> Vec<Pick> {
        let mut rows: Vec<_> = self.lots(Some(product), Some(warehouse)).into_iter().filter(|r| r.bin != QUARANTINE_BIN && lot.is_none_or(|l| r.lot == l)).collect();
        rows.sort_by(|a, b| (!a.bin.is_empty(), &a.bin, &a.lot).cmp(&(!b.bin.is_empty(), &b.bin, &b.lot)));
        let mut left = qty;
        let mut out = Vec::new();
        for r in rows {
            if left <= EPS {
                break;
            }
            let take = r.quantity.min(left);
            left -= take;
            out.push((r.lot, r.bin, r4(take)));
        }
        if left > EPS {
            out.push((lot.unwrap_or("").to_string(), String::new(), r4(left)));
        }
        out
    }

    // ───────────────────────── deliveries ─────────────────────────

    /// What a new delivery of an order ships: what is left of each stock
    /// line, from the lots that expire first (serial numbers one by one).
    fn plan_delivery(&self, so: &SalesOrder, wh: Id) -> Result<Vec<ShipLine>, String> {
        if so.status != OrderStatus::Confirmed {
            return Err(match so.status {
                OrderStatus::Quotation => "Confirm the order before delivering it".to_string(),
                OrderStatus::Cancelled => "This order is cancelled".to_string(),
                OrderStatus::Expired | OrderStatus::Superseded => format!("Quotation {} is no longer valid: revise it first", so.number),
                _ => format!("Everything on {} has been delivered", so.number),
            });
        }
        if so.back_order_closed {
            return Err(format!("The back order of {} was closed", so.number));
        }
        let progress = self.so_progress(so);
        let mut lines = Vec::new();
        for (i, (l, p)) in so.lines.iter().zip(&progress).enumerate() {
            let Some(pid) = l.product_id.filter(|_| self.is_stocked(l.product_id)) else { continue };
            let open = p.open();
            if open <= EPS {
                continue;
            }
            let tracking = self.get::<Product>(pid).map(|p| p.tracking).unwrap_or_default();
            let f = l.factor();
            let base = ShipLine {
                order_line: Some(i as u32),
                product_id: Some(pid),
                description: l.description.clone(),
                quantity: open,
                unit: l.unit.clone(),
                unit_factor: l.unit_factor,
                ..Default::default()
            };
            let mut left = open * f;
            match tracking {
                Tracking::None => {
                    let bins: BTreeSet<String> = self.lots(Some(pid), Some(wh)).into_iter().filter(|r| r.bin != QUARANTINE_BIN).map(|r| r.bin).collect();
                    let bin = if bins.len() == 1 { bins.into_iter().next().unwrap_or_default() } else { String::new() };
                    lines.push(ShipLine { bin, ..base });
                    continue;
                }
                Tracking::Serial => {
                    let mut by_bin: BTreeMap<String, Vec<String>> = BTreeMap::new();
                    for r in self.fefo(pid, wh, left.ceil()).into_iter().filter(|r| !r.lot.is_empty()) {
                        if (by_bin.values().map(Vec::len).sum::<usize>() as f64) + EPS >= left {
                            break;
                        }
                        by_bin.entry(r.bin).or_default().push(r.lot);
                    }
                    for (bin, list) in by_bin {
                        left -= list.len() as f64;
                        lines.push(ShipLine { quantity: r4(list.len() as f64 / f), lot: list.join(", "), bin, ..base.clone() });
                    }
                }
                Tracking::Lot => {
                    for r in self.fefo(pid, wh, left).into_iter().filter(|r| !r.lot.is_empty()) {
                        left -= r.quantity;
                        lines.push(ShipLine { quantity: r4(r.quantity / f), lot: r.lot, expiry_date: r.expiry_date, bin: r.bin, ..base.clone() });
                    }
                }
            }
            // Not enough in lots: a line without one, to fill in or lower.
            if left > EPS {
                lines.push(ShipLine { quantity: r4(left / f), ..base });
            }
        }
        if lines.is_empty() {
            return Err(format!("Nothing is left to deliver on {}", so.number));
        }
        Ok(lines)
    }

    /// Prepare a delivery of what is left of a confirmed order. Returns its id.
    pub(crate) fn create_delivery(&mut self, ctx: &Ctx, so_id: Id) -> Result<Id, String> {
        let so = self.get::<SalesOrder>(so_id).cloned().ok_or("Sales order not found")?;
        if let Some(d) = self.deliveries.iter().find(|d| d.sales_order_id == Some(so_id) && d.status == ShipStatus::Draft) {
            return Err(format!("Delivery {} is already being prepared for this order: open it from the order", d.number));
        }
        let wh = self.warehouse_or_first(so.warehouse_id)?;
        let lines = self.plan_delivery(&so, wh)?;
        self.insert(Delivery {
            sales_order_id: Some(so_id),
            customer_id: so.customer_id,
            date: ctx.today.clone(),
            warehouse_id: Some(wh),
            ship_address: self.ship_address_of(&so),
            lines,
            ..Default::default()
        })
    }

    /// Everything a delivery has to pass before goods leave: within the
    /// order (and the company's tolerance), in stock where it says, with
    /// lots and serial numbers as the product is tracked.
    fn check_delivery(&self, so: &SalesOrder, wh: Id, lines: &[ShipLine]) -> Result<(), String> {
        if so.status != OrderStatus::Confirmed {
            return Err(format!("Only confirmed orders are delivered; {} is {}", so.number, crate::schema::humanize(so.status.as_str()).to_lowercase()));
        }
        if let Some(c) = self.count_in_progress(Some(wh)) {
            return Err(format!("{} is being counted ({}): deliver after the count is posted", self.title_of(EntityKind::Warehouse, wh), c.number));
        }
        if lines.is_empty() {
            return Err("Enter the quantities to ship".into());
        }
        let progress = self.so_progress(so);
        let tol = self.settings.stock.over_delivery_pct.max(0.0);
        let mut adding = vec![0.0; so.lines.len()];
        for l in lines {
            let i = l.order_line.map(|i| i as usize).filter(|i| *i < so.lines.len()).ok_or("A line of the delivery is not on the order")?;
            adding[i] += l.quantity;
        }
        for (i, add) in adding.iter().enumerate().filter(|(_, a)| **a > EPS) {
            let p = progress[i];
            if p.done + add > p.ordered * (1.0 + tol / 100.0) + EPS {
                let allowed = if tol > 0.0 { format!(" (and {tol}% more allowed)") } else { String::new() };
                return Err(format!("Line {}: {} would be delivered, but {} were ordered{allowed}", i + 1, r4(p.done + add), p.ordered));
            }
        }
        let whn = self.title_of(EntityKind::Warehouse, wh);
        let mut need: BTreeMap<Id, f64> = BTreeMap::new();
        let mut at: BTreeMap<(Id, String, String), f64> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for l in lines {
            let pid = l.product_id.ok_or("A line of the delivery has no product")?;
            let product = self.get::<Product>(pid).ok_or("A product of this delivery no longer exists")?;
            let q = l.stock_quantity();
            *need.entry(pid).or_default() += q;
            if l.bin == QUARANTINE_BIN {
                return Err(format!("{} in quarantine cannot be shipped until its inspection passes", product.name));
            }
            match product.tracking {
                Tracking::Serial => {
                    let list = serials(&l.lot);
                    if (list.len() as f64 - q).abs() > EPS {
                        return Err(format!("{}: enter one serial number per piece ({} pieces, {} serial numbers)", product.name, r4(q), list.len()));
                    }
                    for s in list {
                        if !seen.insert((pid, s.clone())) {
                            return Err(format!("Serial number {s} of {} is on the delivery twice", product.name));
                        }
                        if self.qty_at(pid, Some(wh), Some(&s), None) < 1.0 - EPS {
                            return Err(format!("Serial number {s} of {} is not in {whn}", product.name));
                        }
                    }
                }
                Tracking::Lot if l.lot.is_empty() => return Err(format!("{}: choose the lot to ship", product.name)),
                _ => {
                    if !l.lot.is_empty() || !l.bin.is_empty() {
                        *at.entry((pid, l.lot.clone(), l.bin.clone())).or_default() += q;
                    }
                }
            }
        }
        for (pid, q) in &need {
            let on = self.usable(*pid, Some(wh));
            if on + EPS < *q {
                let name = self.get::<Product>(*pid).map(|p| p.name.clone()).unwrap_or_default();
                return Err(format!("Not enough {name} in {whn}: need {}, have {on}", r4(*q)));
            }
        }
        for ((pid, lot, bin), q) in &at {
            let have = self.qty_at(*pid, Some(wh), (!lot.is_empty()).then_some(lot.as_str()), (!bin.is_empty()).then_some(bin.as_str()));
            if have + EPS < *q {
                let name = self.get::<Product>(*pid).map(|p| p.name.clone()).unwrap_or_default();
                let lot = if lot.is_empty() { String::new() } else { format!(", lot {lot}") };
                let bin = if bin.is_empty() { String::new() } else { format!(", bin {bin}") };
                return Err(format!("Not enough {name}{lot}{bin} in {whn}: need {}, have {have}", r4(*q)));
            }
        }
        Ok(())
    }

    /// Ship the goods of a checked delivery: stock out at the average cost
    /// and cost of goods sold booked.
    fn do_ship(&mut self, id: Id, so: &SalesOrder, wh: Id, lines: Vec<ShipLine>) -> Result<String, String> {
        let d = self.get::<Delivery>(id).cloned().ok_or("Delivery not found")?;
        let mut cogs = 0.0;
        for l in &lines {
            let Some(product) = l.product_id.and_then(|p| self.get::<Product>(p)).cloned() else { continue };
            let picks: Vec<Pick> = match product.tracking {
                Tracking::Serial => serials(&l.lot)
                    .into_iter()
                    .map(|s| {
                        let bin = if l.bin.is_empty() {
                            self.lots(Some(product.id), Some(wh)).into_iter().find(|r| r.lot == s).map(|r| r.bin).unwrap_or_default()
                        } else {
                            l.bin.clone()
                        };
                        (s, bin, 1.0)
                    })
                    .collect(),
                _ if !l.bin.is_empty() => vec![(l.lot.clone(), l.bin.clone(), l.stock_quantity())],
                Tracking::Lot => self.pick_bins(product.id, wh, Some(&l.lot), l.stock_quantity()),
                Tracking::None => self.pick_bins(product.id, wh, None, l.stock_quantity()),
            };
            for (lot, bin, q) in picks {
                cogs += q * product.cost_price;
                let expiry_date = self.lot_expiry(product.id, &lot);
                self.add(StockMove {
                    date: d.date.clone(),
                    product_id: Some(product.id),
                    warehouse_id: Some(wh),
                    quantity: -q,
                    unit_cost: product.cost_price,
                    kind: MoveKind::Delivery,
                    reference: so.number.clone(),
                    lot,
                    expiry_date,
                    bin,
                    document: d.number.clone(),
                    ..Default::default()
                });
            }
        }
        let cogs = round2(cogs);
        let je = vec![(self.acct("5000")?, cogs, 0.0), (self.acct("1200")?, 0.0, cogs)];
        self.post_je(&d.date, &format!("Cost of goods sold {} · {}", so.number, d.number), "Sales", &so.number, je)?;
        if let Some(x) = self.get_mut::<Delivery>(id) {
            x.status = ShipStatus::Done;
            x.warehouse_id = Some(wh);
            x.lines = lines;
        }
        self.refresh_so(so.id);
        let left = self.get::<SalesOrder>(so.id).map(|o| self.back_order_note(o)).unwrap_or_default();
        Ok(left)
    }

    /// " · back order: 3 pcs of X" for an order with goods still to deliver.
    fn back_order_note(&self, so: &SalesOrder) -> String {
        if so.back_order_closed || so.status != OrderStatus::Confirmed {
            return String::new();
        }
        let progress = self.so_progress(so);
        let open: Vec<String> = so
            .lines
            .iter()
            .zip(&progress)
            .filter(|(l, p)| self.is_stocked(l.product_id) && p.open() > EPS)
            .map(|(l, p)| format!("{} {} {}", p.open(), if l.unit.is_empty() { "×" } else { l.unit.as_str() }, l.description))
            .collect();
        if open.is_empty() {
            String::new()
        } else {
            format!(" · back order: {}", open.join(", "))
        }
    }

    /// Ship a prepared delivery.
    pub(crate) fn ship_delivery(&mut self, id: Id) -> Result<Outcome, String> {
        let d = self.get::<Delivery>(id).cloned().ok_or("Delivery not found")?;
        if d.status != ShipStatus::Draft {
            return Err(format!("{} has been shipped already", d.number));
        }
        let so = d.sales_order_id.and_then(|o| self.get::<SalesOrder>(o)).cloned().ok_or("The sales order of this delivery no longer exists")?;
        let wh = self.warehouse_or_first(d.warehouse_id)?;
        let lines: Vec<ShipLine> = d.lines.iter().filter(|l| l.quantity > EPS).cloned().collect();
        self.check_delivery(&so, wh, &lines)?;
        let left = self.do_ship(id, &so, wh, lines)?;
        Ok(Outcome::new(format!("{} shipped for {}{left}", d.number, so.number), Some(EntityKind::Delivery), Some(id)))
    }

    /// Deliver everything that is left of an order at once (a delivery note
    /// is made and shipped).
    pub(crate) fn deliver_so(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let so = self.get::<SalesOrder>(id).cloned().ok_or("Sales order not found")?;
        if let Some(d) = self.deliveries.iter().find(|d| d.sales_order_id == Some(id) && d.status == ShipStatus::Draft) {
            return Err(format!("Delivery {} is being prepared for this order: ship it from there", d.number));
        }
        let wh = self.warehouse_or_first(so.warehouse_id)?;
        let lines = self.plan_delivery(&so, wh)?;
        self.check_delivery(&so, wh, &lines)?;
        let did = self.insert(Delivery {
            sales_order_id: Some(id),
            customer_id: so.customer_id,
            date: ctx.today.clone(),
            warehouse_id: Some(wh),
            ship_address: self.ship_address_of(&so),
            lines: lines.clone(),
            ..Default::default()
        })?;
        self.do_ship(did, &so, wh, lines)?;
        let number = self.title_of(EntityKind::Delivery, did);
        Ok(Outcome::new(format!("{} delivered (delivery note {number})", so.number), Some(EntityKind::SalesOrder), Some(id)))
    }

    /// Invoice what is due on an order: what was delivered and not invoiced
    /// yet (or, when the company invoices on order, what was ordered), and
    /// its services.
    pub(crate) fn invoice_so(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let so = self.get::<SalesOrder>(id).cloned().ok_or("Sales order not found")?;
        if !matches!(so.status, OrderStatus::Confirmed | OrderStatus::Delivered | OrderStatus::Invoiced) {
            return Err("This order cannot be invoiced".into());
        }
        let progress = self.so_progress(&so);
        let on_order = self.settings.stock.invoice_policy == InvoicePolicy::Ordered;
        let stocked: Vec<bool> = so.lines.iter().map(|l| self.is_stocked(l.product_id)).collect();
        let has_goods = stocked.iter().any(|s| *s);
        let delivered_any = progress.iter().zip(&stocked).any(|(p, s)| *s && p.done > EPS);
        if !on_order && has_goods && !delivered_any {
            return Err("Deliver the goods before invoicing".into());
        }
        let mut lines = Vec::new();
        for (i, ((l, p), s)) in so.lines.iter().zip(&progress).zip(&stocked).enumerate() {
            let target = match (*s, on_order) {
                (false, _) => p.ordered,
                (true, true) if so.back_order_closed => p.done,
                (true, true) => p.ordered.max(p.done),
                (true, false) => p.done,
            };
            let q = r4(target - p.invoiced);
            if q > EPS {
                lines.push(DocLine { quantity: q, source_line: Some(i as u32), ..l.clone() });
            }
        }
        if lines.is_empty() {
            return Err(format!("Everything due on {} has been invoiced", so.number));
        }
        let inv_id = self.insert(Invoice {
            customer_id: so.customer_id,
            currency: self.inherited_currency(&so.currency, &self.customer_currency(so.customer_id)),
            sales_order_id: Some(id),
            date: ctx.today.clone(),
            lines,
            notes: format!("Sales order {}", so.number),
            customer_reference: so.customer_reference.clone(),
            contact_id: so.contact_id,
            owner_id: so.owner_id,
            billing_address: so.billing_address.clone(),
            ship_address: so.ship_address.clone(),
            ..Default::default()
        })?;
        self.post_invoice(inv_id)?;
        self.refresh_so(id);
        let number = self.get::<Invoice>(inv_id).map(|i| i.number.clone()).unwrap_or_default();
        Ok(Outcome::new(format!("Invoice {number} created and posted"), Some(EntityKind::Invoice), Some(inv_id)))
    }

    /// A cancelled invoice of a sales order: what it billed can be invoiced again.
    pub(crate) fn release_order_invoice(&mut self, inv: &Invoice) {
        let orders: Vec<Id> = self.sales_orders.iter().filter(|o| o.invoice_id == Some(inv.id) || inv.sales_order_id == Some(o.id)).map(|o| o.id).collect();
        let legacy = !inv.lines.iter().any(|l| l.source_line.is_some());
        for so in orders {
            // Invoiced as a whole before invoices named their order lines.
            if legacy {
                let goods = self.get::<SalesOrder>(so).is_some_and(|o| !self.stock_needs(&o.lines).is_empty());
                if let Some(o) = self.get_mut::<SalesOrder>(so).filter(|o| o.status == OrderStatus::Invoiced) {
                    o.status = if goods { OrderStatus::Delivered } else { OrderStatus::Confirmed };
                }
            }
            self.refresh_so(so);
        }
    }

    // ───────────────────────── goods receipts ─────────────────────────

    /// What a new goods receipt of an order receives: what is left of each line.
    fn plan_receipt(&self, po: &PurchaseOrder) -> Result<Vec<ShipLine>, String> {
        match po.status {
            PoStatus::Ordered => {}
            PoStatus::Draft => return Err("Send the order to the vendor before receiving goods".into()),
            PoStatus::Cancelled => return Err("This order is cancelled".into()),
            _ => return Err(format!("Everything on {} has been received", po.number)),
        }
        if po.back_order_closed {
            return Err(format!("The back order of {} was closed", po.number));
        }
        let progress = self.po_progress(po);
        let lines: Vec<ShipLine> = po
            .lines
            .iter()
            .zip(&progress)
            .enumerate()
            .filter(|(_, (_, p))| p.open() > EPS)
            .map(|(i, (l, p))| ShipLine {
                order_line: Some(i as u32),
                product_id: l.product_id,
                description: l.description.clone(),
                quantity: p.open(),
                unit: l.unit.clone(),
                unit_factor: l.unit_factor,
                ..Default::default()
            })
            .collect();
        if lines.is_empty() {
            return Err(format!("Nothing is left to receive on {}", po.number));
        }
        Ok(lines)
    }

    /// Prepare a goods receipt of what is left of an order. Returns its id.
    pub(crate) fn create_receipt(&mut self, ctx: &Ctx, po_id: Id) -> Result<Id, String> {
        let po = self.get::<PurchaseOrder>(po_id).cloned().ok_or("Purchase order not found")?;
        if let Some(r) = self.receipts.iter().find(|r| r.purchase_order_id == Some(po_id) && r.status == ShipStatus::Draft && !r.is_return()) {
            return Err(format!("Goods receipt {} is already being prepared for this order: open it from the order", r.number));
        }
        let wh = self.warehouse_or_first(po.warehouse_id)?;
        let lines = self.plan_receipt(&po)?;
        self.insert(Receipt { purchase_order_id: Some(po_id), vendor_id: po.vendor_id, date: ctx.today.clone(), warehouse_id: Some(wh), lines, ..Default::default() })
    }

    /// Everything a goods receipt has to pass: within the order (and the
    /// company's tolerance), with lots and new serial numbers as the
    /// product is tracked.
    fn check_receipt(&self, po: &PurchaseOrder, wh: Id, lines: &[ShipLine]) -> Result<(), String> {
        if po.status != PoStatus::Ordered {
            return Err(format!("{} is not open for receipts (it is {})", po.number, crate::schema::humanize(po.status.as_str()).to_lowercase()));
        }
        if let Some(c) = self.count_in_progress(Some(wh)) {
            return Err(format!("{} is being counted ({}): receive the goods after the count is posted", self.title_of(EntityKind::Warehouse, wh), c.number));
        }
        if lines.is_empty() {
            return Err("Enter the quantities received".into());
        }
        let progress = self.po_progress(po);
        let tol = self.settings.stock.over_receipt_pct.max(0.0);
        let mut adding = vec![0.0; po.lines.len()];
        for l in lines {
            let i = l.order_line.map(|i| i as usize).filter(|i| *i < po.lines.len()).ok_or("A line of the receipt is not on the order")?;
            adding[i] += l.quantity;
        }
        for (i, add) in adding.iter().enumerate().filter(|(_, a)| **a > EPS) {
            let p = progress[i];
            if p.done + add > p.ordered * (1.0 + tol / 100.0) + EPS {
                let allowed = if tol > 0.0 { format!(" (and {tol}% more allowed)") } else { String::new() };
                return Err(format!("Line {}: {} would be received, but {} were ordered{allowed}", i + 1, r4(p.done + add), p.ordered));
            }
        }
        let mut seen = BTreeSet::new();
        for l in lines {
            let Some(product) = l.product_id.and_then(|p| self.get::<Product>(p)).filter(|p| p.kind != ProductKind::Service) else { continue };
            let q = l.stock_quantity();
            match product.tracking {
                Tracking::None => {}
                Tracking::Lot if l.lot.is_empty() => return Err(format!("{}: enter the lot (batch) number", product.name)),
                Tracking::Lot => {}
                Tracking::Serial => {
                    let list = serials(&l.lot);
                    if (list.len() as f64 - q).abs() > EPS {
                        return Err(format!("{}: enter one serial number per piece ({} pieces, {} serial numbers)", product.name, r4(q), list.len()));
                    }
                    for s in list {
                        if !seen.insert((product.id, s.to_lowercase())) {
                            return Err(format!("Serial number {s} of {} is on the receipt twice", product.name));
                        }
                        if self.qty_at(product.id, None, Some(&s), None) > EPS {
                            return Err(format!("Serial number {s} of {} is already in stock", product.name));
                        }
                    }
                }
            }
            if !l.expiry_date.is_empty() && parse_date(&l.expiry_date).is_none() {
                return Err(format!("{}: '{}' is not a valid expiry date", product.name, l.expiry_date));
            }
        }
        Ok(())
    }

    /// Book a checked receipt: goods into stock (or quarantine) at the order
    /// price, services to their expense account, all against GR/IR clearing.
    fn do_receive(&mut self, id: Id, po: &PurchaseOrder, wh: Id, lines: Vec<ShipLine>) -> Result<String, String> {
        let r = self.get::<Receipt>(id).cloned().ok_or("Goods receipt not found")?;
        let quarantine = self.settings.stock.quarantine_receipts;
        let mut running: Vec<f64> = self.po_progress(po).iter().map(|p| p.done).collect();
        let (mut stock_value, mut other, mut done) = (0.0, Vec::new(), Vec::new());
        let mut held = Vec::new();
        for mut l in lines {
            let Some(i) = l.order_line.map(|i| i as usize).filter(|i| *i < po.lines.len()) else { continue };
            let ol = &po.lines[i];
            let (sub, ordered) = (ol.subtotal(), ol.quantity);
            let value = round2(money::prorate(sub, running[i] + l.quantity, ordered) - money::prorate(sub, running[i], ordered));
            // Goods are valued in the company's currency, at the order's rate.
            let value = if po.exchange_rate > 0.0 { money::convert(value, po.exchange_rate) } else { value };
            running[i] += l.quantity;
            match l.product_id.and_then(|p| self.get::<Product>(p)).cloned().filter(|p| p.kind != ProductKind::Service) {
                Some(p) => {
                    let sq = l.stock_quantity();
                    let unit_cost = if sq > 0.0 { value / sq } else { 0.0 };
                    let bin = if quarantine { QUARANTINE_BIN.to_string() } else { l.bin.clone() };
                    let pieces: Vec<(String, f64)> = match p.tracking {
                        Tracking::Serial => serials(&l.lot).into_iter().map(|s| (s, 1.0)).collect(),
                        _ => vec![(l.lot.clone(), sq)],
                    };
                    for (lot, q) in pieces {
                        self.add(StockMove {
                            date: r.date.clone(),
                            product_id: Some(p.id),
                            warehouse_id: Some(wh),
                            quantity: q,
                            unit_cost,
                            kind: MoveKind::Receipt,
                            reference: po.number.clone(),
                            expiry_date: if lot.is_empty() { String::new() } else { l.expiry_date.clone() },
                            lot,
                            bin: bin.clone(),
                            document: r.number.clone(),
                            ..Default::default()
                        });
                    }
                    if sq > 0.0 {
                        self.average_in(p.id, sq, unit_cost);
                    }
                    stock_value += value;
                    l.unit_cost = unit_cost;
                    if quarantine {
                        held.push((p.id, sq));
                    }
                }
                None => other.push((self.service_account(ol.product_id)?, value)),
            }
            done.push(l);
        }
        let stock_value = round2(stock_value);
        let mut je = vec![(self.acct("1200")?, stock_value, 0.0)];
        let mut total = stock_value;
        for (a, v) in other {
            total = money::add(total, v);
            je.push((a, v, 0.0));
        }
        je.push((self.acct("2050")?, 0.0, total));
        let journal = self.post_je(&r.date, &format!("Goods receipt {} · {}", r.number, po.number), "Purchasing", &po.number, je)?;
        let mut inspections = Vec::new();
        for (pid, sq) in &held {
            let qi = self.insert(Inspection {
                date: r.date.clone(),
                kind: InspectionKind::Incoming,
                product_id: Some(*pid),
                purchase_order_id: Some(po.id),
                receipt_id: Some(id),
                sample_size: *sq,
                notes: format!("Goods receipt {}: in quarantine until this inspection passes", r.number),
                ..Default::default()
            })?;
            inspections.push(self.title_of(EntityKind::Inspection, qi));
        }
        if let Some(x) = self.get_mut::<Receipt>(id) {
            x.status = ShipStatus::Done;
            x.warehouse_id = Some(wh);
            x.lines = done;
            x.journal_id = journal;
            x.quarantine = !held.is_empty();
        }
        self.refresh_po(po.id);
        let mut note = String::new();
        if !inspections.is_empty() {
            note = format!(" · in quarantine until inspected ({})", inspections.join(", "));
        }
        if let Some(o) = self.get::<PurchaseOrder>(po.id).filter(|o| o.status == PoStatus::Ordered && !o.back_order_closed) {
            let left: Vec<String> = o.lines.iter().zip(self.po_progress(o)).filter(|(_, p)| p.open() > EPS).map(|(l, p)| format!("{} × {}", p.open(), l.description)).collect();
            if !left.is_empty() {
                note.push_str(&format!(" · still to come: {}", left.join(", ")));
            }
        }
        Ok(note)
    }

    /// Book a prepared goods receipt, or a prepared return to the vendor.
    pub(crate) fn validate_receipt(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let r = self.get::<Receipt>(id).cloned().ok_or("Goods receipt not found")?;
        if r.status != ShipStatus::Draft {
            return Err(format!("{} is done already", r.number));
        }
        if r.is_return() {
            return self.do_return(ctx, id);
        }
        let po = r.purchase_order_id.and_then(|o| self.get::<PurchaseOrder>(o)).cloned().ok_or("The purchase order of this receipt no longer exists")?;
        let wh = self.warehouse_or_first(r.warehouse_id)?;
        let lines: Vec<ShipLine> = r.lines.iter().filter(|l| l.quantity > EPS).cloned().collect();
        self.check_receipt(&po, wh, &lines)?;
        let note = self.do_receive(id, &po, wh, lines)?;
        Ok(Outcome::new(format!("{} received for {}{note}", r.number, po.number), Some(EntityKind::Receipt), Some(id)))
    }

    /// Receive everything that is left of an order at once.
    pub(crate) fn receive_po(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let po = self.get::<PurchaseOrder>(id).cloned().ok_or("Purchase order not found")?;
        if let Some(r) = self.receipts.iter().find(|r| r.purchase_order_id == Some(id) && r.status == ShipStatus::Draft && !r.is_return()) {
            return Err(format!("Goods receipt {} is being prepared for this order: validate it from there", r.number));
        }
        let wh = self.warehouse_or_first(po.warehouse_id)?;
        let lines = self.plan_receipt(&po)?;
        if let Some(p) = lines.iter().filter_map(|l| l.product_id.and_then(|p| self.get::<Product>(p))).find(|p| p.tracking != Tracking::None) {
            return Err(format!("{} is tracked by {}: use Receive in parts to enter them", p.name, if p.tracking == Tracking::Serial { "serial number" } else { "lot" }));
        }
        self.check_receipt(&po, wh, &lines)?;
        let rid = self.insert(Receipt { purchase_order_id: Some(id), vendor_id: po.vendor_id, date: ctx.today.clone(), warehouse_id: Some(wh), lines: lines.clone(), ..Default::default() })?;
        let note = self.do_receive(rid, &po, wh, lines)?;
        Ok(Outcome::new(format!("Goods for {} received into stock{note}", po.number), Some(EntityKind::PurchaseOrder), Some(id)))
    }

    /// Goods in quarantine whose inspection passed go to their bin.
    pub(crate) fn release_quarantine(&mut self, inspection: Id) -> Result<String, String> {
        let Some(qi) = self.get::<Inspection>(inspection).cloned() else { return Ok(String::new()) };
        let (Some(rid), Some(pid)) = (qi.receipt_id, qi.product_id) else { return Ok(String::new()) };
        let Some(r) = self.get::<Receipt>(rid).cloned().filter(|r| r.quarantine && r.status == ShipStatus::Done) else { return Ok(String::new()) };
        let Some(wh) = r.warehouse_id else { return Ok(String::new()) };
        let Some(product) = self.get::<Product>(pid).cloned() else { return Ok(String::new()) };
        let mut released = 0.0;
        for l in r.lines.iter().filter(|l| l.product_id == Some(pid)) {
            let pieces: Vec<(String, f64)> = match product.tracking {
                Tracking::Serial => serials(&l.lot).into_iter().map(|s| (s, 1.0)).collect(),
                _ => vec![(l.lot.clone(), l.stock_quantity())],
            };
            for (lot, want) in pieces {
                let q = want.min(self.qty_at(pid, Some(wh), Some(&lot), Some(QUARANTINE_BIN)));
                if q <= EPS {
                    continue;
                }
                released += q;
                let expiry_date = self.lot_expiry(pid, &lot);
                for (bin, quantity) in [(QUARANTINE_BIN.to_string(), -q), (l.bin.clone(), q)] {
                    self.add(StockMove {
                        date: qi.date.clone(),
                        product_id: Some(pid),
                        warehouse_id: Some(wh),
                        quantity,
                        unit_cost: product.cost_price,
                        kind: MoveKind::Transfer,
                        reference: qi.number.clone(),
                        lot: lot.clone(),
                        expiry_date: expiry_date.clone(),
                        bin,
                        document: r.number.clone(),
                        ..Default::default()
                    });
                }
            }
        }
        Ok(if released > EPS { format!(" · {} {} released from quarantine", r4(released), product.unit) } else { String::new() })
    }

    // ───────────────────────── returns to vendors ─────────────────────────

    /// What can still go back of a goods receipt, by order line and lot (or
    /// serial number), in stock units for goods and line units for services.
    fn returnable(&self, orig: &Receipt, except: Option<Id>) -> BTreeMap<(u32, String), f64> {
        let mut left: BTreeMap<(u32, String), f64> = BTreeMap::new();
        let pieces = |l: &ShipLine| -> Vec<(String, f64)> {
            let tracking = l.product_id.and_then(|p| self.get::<Product>(p)).map(|p| p.tracking).unwrap_or_default();
            match tracking {
                Tracking::Serial => serials(&l.lot).into_iter().map(|s| (s.to_lowercase(), 1.0)).collect(),
                _ => vec![(l.lot.to_lowercase(), l.stock_quantity())],
            }
        };
        for l in &orig.lines {
            for (lot, q) in pieces(l) {
                *left.entry((l.order_line.unwrap_or(u32::MAX), lot)).or_default() += q;
            }
        }
        for r in self.receipts.iter().filter(|r| r.receipt_id == Some(orig.id) && r.status != ShipStatus::Cancelled && Some(r.id) != except) {
            for l in &r.lines {
                for (lot, q) in pieces(l) {
                    *left.entry((l.order_line.unwrap_or(u32::MAX), lot)).or_default() -= q;
                }
            }
        }
        left
    }

    /// Prepare a return to the vendor of what is left of a goods receipt. Returns its id.
    pub(crate) fn create_vendor_return(&mut self, ctx: &Ctx, receipt: Id) -> Result<Id, String> {
        let orig = self.get::<Receipt>(receipt).cloned().ok_or("Goods receipt not found")?;
        if orig.is_return() || orig.status != ShipStatus::Done {
            return Err("Goods go back to the vendor from a done goods receipt".into());
        }
        if let Some(r) = self.receipts.iter().find(|r| r.receipt_id == Some(receipt) && r.status == ShipStatus::Draft) {
            return Err(format!("Return {} is already being prepared for this receipt: open it", r.number));
        }
        let wh = orig.warehouse_id;
        let left = self.returnable(&orig, None);
        let mut lines = Vec::new();
        for l in &orig.lines {
            let product = l.product_id.and_then(|p| self.get::<Product>(p)).cloned();
            let tracking = product.as_ref().map(|p| p.tracking).unwrap_or_default();
            let line = l.order_line.unwrap_or(u32::MAX);
            let f = if l.unit_factor > 0.0 { l.unit_factor } else { 1.0 };
            let (lot, q) = match tracking {
                Tracking::Serial => {
                    let rest: Vec<String> = serials(&l.lot).into_iter().filter(|s| left.get(&(line, s.to_lowercase())).copied().unwrap_or(0.0) > EPS).collect();
                    (rest.join(", "), rest.len() as f64)
                }
                _ => (l.lot.clone(), left.get(&(line, l.lot.to_lowercase())).copied().unwrap_or(0.0).min(l.stock_quantity())),
            };
            if q <= EPS {
                continue;
            }
            let in_quarantine = orig.quarantine && product.as_ref().is_some_and(|p| self.quarantined(p.id, wh) > EPS);
            let bin = if in_quarantine { QUARANTINE_BIN.to_string() } else { l.bin.clone() };
            lines.push(ShipLine { quantity: r4(q / f), lot, bin, unit_cost: 0.0, ..l.clone() });
        }
        if lines.is_empty() {
            return Err(format!("Everything of {} has gone back already", orig.number));
        }
        self.insert(Receipt {
            purchase_order_id: orig.purchase_order_id,
            vendor_id: orig.vendor_id,
            receipt_id: Some(receipt),
            date: ctx.today.clone(),
            warehouse_id: wh,
            lines,
            notes: format!("Return of goods receipt {}", orig.number),
            ..Default::default()
        })
    }

    /// Send the goods of a prepared return back: out of stock at their
    /// received cost against GR/IR clearing; for goods already billed a
    /// draft credit note of the vendor is made.
    fn do_return(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let r = self.get::<Receipt>(id).cloned().ok_or("Return not found")?;
        let orig = r.receipt_id.and_then(|o| self.get::<Receipt>(o)).cloned().ok_or("The goods receipt of this return no longer exists")?;
        let po = r.purchase_order_id.and_then(|o| self.get::<PurchaseOrder>(o)).cloned().ok_or("The purchase order no longer exists")?;
        let wh = orig.warehouse_id.ok_or("The goods receipt has no warehouse")?;
        if let Some(c) = self.count_in_progress(Some(wh)) {
            return Err(format!("{} is being counted ({}): return the goods after the count is posted", self.title_of(EntityKind::Warehouse, wh), c.number));
        }
        let lines: Vec<ShipLine> = r.lines.iter().filter(|l| l.quantity > EPS).cloned().collect();
        if lines.is_empty() {
            return Err("Enter the quantities that go back".into());
        }
        // Within what came in on the receipt.
        let mut left = self.returnable(&orig, Some(id));
        for l in &lines {
            let product = l.product_id.and_then(|p| self.get::<Product>(p));
            let name = product.map(|p| p.name.clone()).unwrap_or_else(|| l.description.clone());
            let pieces: Vec<(String, f64)> = match product.map(|p| p.tracking).unwrap_or_default() {
                Tracking::Serial => serials(&l.lot).into_iter().map(|s| (s.to_lowercase(), 1.0)).collect(),
                _ => vec![(l.lot.to_lowercase(), l.stock_quantity())],
            };
            for (lot, q) in pieces {
                let have = left.entry((l.order_line.unwrap_or(u32::MAX), lot.clone())).or_default();
                if q > *have + EPS {
                    let lot = if lot.is_empty() { String::new() } else { format!(" ({lot})") };
                    return Err(format!("{name}{lot}: only {} of goods receipt {} can still go back", r4(have.max(0.0)), orig.number));
                }
                *have -= q;
            }
        }
        let progress = self.po_progress(&po);
        let mut running: Vec<f64> = progress.iter().map(|p| p.done).collect();
        let mut returned = vec![0.0; po.lines.len()];
        let (mut to_grir, mut stock_out, mut other) = (0.0, 0.0, Vec::new());
        let mut done = Vec::new();
        for mut l in lines {
            let Some(i) = l.order_line.map(|i| i as usize).filter(|i| *i < po.lines.len()) else { continue };
            let ol = &po.lines[i];
            let (sub, ordered) = (ol.subtotal(), ol.quantity);
            let value = round2(money::prorate(sub, running[i], ordered) - money::prorate(sub, running[i] - l.quantity, ordered));
            let value = if po.exchange_rate > 0.0 { money::convert(value, po.exchange_rate) } else { value };
            running[i] -= l.quantity;
            returned[i] += l.quantity;
            to_grir += value;
            let Some(p) = l.product_id.and_then(|p| self.get::<Product>(p)).cloned().filter(|p| p.kind != ProductKind::Service) else {
                other.push((self.service_account(ol.product_id)?, value));
                done.push(l);
                continue;
            };
            let sq = l.stock_quantity();
            // Stock leaves at what it cost when it came in, as long as the
            // average of what stays does not go below zero.
            let received = orig.lines.iter().find(|o| o.order_line == l.order_line && o.unit_cost > 0.0).map_or(p.cost_price, |o| o.unit_cost);
            let on = self.on_hand(p.id, None);
            let rest = on - sq;
            let (out_cost, new_avg) = if rest > EPS {
                let avg = (on * p.cost_price - sq * received) / rest;
                if avg >= 0.0 {
                    (received, Some((avg * 1e8).round() / 1e8))
                } else {
                    (p.cost_price, None)
                }
            } else {
                (p.cost_price, None)
            };
            let pieces: Vec<(String, f64)> = match p.tracking {
                Tracking::Serial => serials(&l.lot).into_iter().map(|s| (s, 1.0)).collect(),
                _ => vec![(l.lot.clone(), sq)],
            };
            for (lot, q) in pieces {
                let bin_given = !l.bin.is_empty();
                let have = self.qty_at(p.id, Some(wh), (!lot.is_empty()).then_some(lot.as_str()), bin_given.then_some(l.bin.as_str()));
                if have + EPS < q {
                    let at = if bin_given { format!(" in bin {}", l.bin) } else { String::new() };
                    return Err(format!("Only {have} of {}{} are in stock{at}", p.name, if lot.is_empty() { String::new() } else { format!(" ({lot})") }));
                }
                let picks: Vec<Pick> = if bin_given { vec![(lot.clone(), l.bin.clone(), q)] } else { self.pick_bins(p.id, wh, Some(&lot), q) };
                for (lot, bin, q) in picks {
                    let expiry_date = self.lot_expiry(p.id, &lot);
                    self.add(StockMove {
                        date: r.date.clone(),
                        product_id: Some(p.id),
                        warehouse_id: Some(wh),
                        quantity: -q,
                        unit_cost: out_cost,
                        kind: MoveKind::VendorReturn,
                        reference: po.number.clone(),
                        lot,
                        expiry_date,
                        bin,
                        document: r.number.clone(),
                        ..Default::default()
                    });
                }
            }
            if let Some(avg) = new_avg {
                if let Some(x) = self.get_mut::<Product>(p.id) {
                    x.cost_price = avg;
                }
            }
            stock_out += sq * out_cost;
            l.unit_cost = out_cost;
            done.push(l);
        }
        let (to_grir, stock_out) = (round2(to_grir), round2(stock_out));
        let mut je = vec![(self.acct("2050")?, to_grir, 0.0), (self.acct("1200")?, 0.0, stock_out)];
        let mut rest = money::add(to_grir, -stock_out);
        for (a, v) in other {
            rest = money::add(rest, -v);
            je.push((a, 0.0, v));
        }
        if rest != 0.0 {
            let ppv = self.standard_acct(PRICE_VARIANCE)?;
            je.push(if rest > 0.0 { (ppv, 0.0, rest) } else { (ppv, -rest, 0.0) });
        }
        let journal = self.post_je(&r.date, &format!("Return to vendor {} · {}", r.number, po.number), "Purchasing", &po.number, je)?;
        // Goods that were billed already: the vendor owes a credit note.
        let mut credit_lines = Vec::new();
        for (i, q) in returned.iter().enumerate().filter(|(_, q)| **q > EPS) {
            let credit = q.min(progress[i].invoiced - running[i]);
            if credit > EPS {
                credit_lines.push(DocLine { quantity: r4(credit), source_line: Some(i as u32), account_id: Some(self.acct("2050")?), ..po.lines[i].clone() });
            }
        }
        let mut note = String::new();
        let mut credit_note = None;
        if !credit_lines.is_empty() {
            let credited_bill = self.bills.iter().filter(|b| !b.credit_note && b.purchase_order_id == Some(po.id) && !matches!(b.status, InvoiceStatus::Draft | InvoiceStatus::Cancelled)).map(|b| b.id).max();
            let bill = self.insert(Bill {
                vendor_id: po.vendor_id,
                currency: self.inherited_currency(&po.currency, &self.vendor_currency(po.vendor_id)),
                credit_note: true,
                credits_bill_id: credited_bill,
                date: ctx.today.clone(),
                lines: credit_lines,
                notes: format!("Return {} of goods receipt {} ({})", r.number, orig.number, po.number),
                ..Default::default()
            })?;
            credit_note = Some(bill);
            note = " · a draft vendor credit note was made for the goods already billed: post it when the vendor's credit note arrives".into();
        }
        if let Some(x) = self.get_mut::<Receipt>(id) {
            x.status = ShipStatus::Done;
            x.lines = done;
            x.journal_id = journal;
            x.bill_id = credit_note;
        }
        self.refresh_po(po.id);
        Ok(Outcome::new(format!("{} sent back to the vendor{note}", r.number), Some(EntityKind::Receipt), Some(id)))
    }

    /// Take a goods receipt back as a whole (nothing of it billed yet).
    pub(crate) fn reverse_receipt(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let orig = self.get::<Receipt>(id).cloned().ok_or("Goods receipt not found")?;
        let po = orig.purchase_order_id.and_then(|o| self.get::<PurchaseOrder>(o)).cloned().ok_or("The purchase order no longer exists")?;
        let progress = self.po_progress(&po);
        let mut taking = vec![0.0; po.lines.len()];
        for l in &orig.lines {
            if let Some(i) = l.order_line.map(|i| i as usize).filter(|i| *i < taking.len()) {
                taking[i] += l.quantity;
            }
        }
        if progress.iter().zip(&taking).any(|(p, t)| p.invoiced > p.done - t + EPS) {
            return Err("Goods of this receipt have been billed: use Return to vendor, which also drafts the vendor's credit note".into());
        }
        let rid = self.create_vendor_return(ctx, id)?;
        let out = self.do_return(ctx, rid)?;
        Ok(Outcome { message: format!("{} reversed: {}", orig.number, out.message), ..out })
    }

    // ───────────────────────── vendor bills ─────────────────────────

    /// A draft bill of what was received on an order (or one receipt of it)
    /// and is not billed yet, at the order's prices: to check against the
    /// vendor's invoice and post.
    pub(crate) fn draft_vendor_bill(&mut self, ctx: &Ctx, po_id: Id, receipt: Option<Id>) -> Result<Id, String> {
        let po = self.get::<PurchaseOrder>(po_id).cloned().ok_or("Purchase order not found")?;
        if matches!(po.status, PoStatus::Draft | PoStatus::Cancelled) {
            return Err("Receive the goods before billing".into());
        }
        if let Some(b) = self.bills.iter().find(|b| b.purchase_order_id == Some(po_id) && b.status == InvoiceStatus::Draft && !b.credit_note) {
            return Err(format!("Bill {} of this order is still a draft: open and post it", b.title()));
        }
        let progress = self.po_progress(&po);
        let mut limit: Option<Vec<f64>> = None;
        if let Some(rid) = receipt {
            let r = self.get::<Receipt>(rid).filter(|r| r.purchase_order_id == Some(po_id) && r.status == ShipStatus::Done && !r.is_return()).ok_or("Bill from a done goods receipt of this order")?;
            let mut q = vec![0.0; po.lines.len()];
            for l in &r.lines {
                if let Some(i) = l.order_line.map(|i| i as usize).filter(|i| *i < q.len()) {
                    q[i] += l.quantity;
                }
            }
            limit = Some(q);
        }
        let mut lines = Vec::new();
        for (i, (l, p)) in po.lines.iter().zip(&progress).enumerate() {
            let mut q = p.done - p.invoiced;
            if let Some(limit) = &limit {
                q = q.min(limit[i]);
            }
            if q > EPS {
                lines.push(DocLine { quantity: r4(q), source_line: Some(i as u32), ..l.clone() });
            }
        }
        if lines.is_empty() {
            return Err(if progress.iter().all(|p| p.done <= EPS) { "Receive the goods before billing".to_string() } else { format!("Everything received on {} has been billed", po.number) });
        }
        let notes = match receipt.map(|r| self.title_of(EntityKind::Receipt, r)) {
            Some(r) => format!("Purchase order {} · goods receipt {r}", po.number),
            None => format!("Purchase order {}", po.number),
        };
        let currency = self.inherited_currency(&po.currency, &self.vendor_currency(po.vendor_id));
        self.insert(Bill { vendor_id: po.vendor_id, currency, purchase_order_id: Some(po_id), receipt_id: receipt, date: ctx.today.clone(), lines, notes, ..Default::default() })
    }

    /// Bill an order at once: a bill of what was received and not billed,
    /// at the order's prices, posted.
    pub(crate) fn bill_po(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let bill = self.draft_vendor_bill(ctx, id, None)?;
        self.post_bill_checked(bill, false)?;
        let number = self.get::<Bill>(bill).map(|b| b.number.clone()).unwrap_or_default();
        Ok(Outcome::new(format!("Vendor bill {number} created and posted"), Some(EntityKind::Bill), Some(bill)))
    }

    /// Three-way match of a bill of an order: what each line bills against
    /// what was received (within the company's tolerance) and the order's
    /// price (beyond the tolerance someone has to approve). Returns the
    /// entry that books price differences and other charges out of GR/IR.
    fn match_bill(&self, bill: &Bill, po: &PurchaseOrder, ppv: Id) -> Result<Vec<(Id, f64, f64)>, String> {
        let progress = self.po_progress(po);
        let s = &self.settings.stock;
        let (tol_q, tol_p) = (s.bill_quantity_tolerance_pct.max(0.0), s.price_tolerance_pct.max(0.0));
        let mut billed: Vec<f64> = progress.iter().map(|p| p.invoiced).collect();
        let grir = self.acct("2050")?;
        let mut out = Vec::new();
        let mut over_price = Vec::new();
        // In another currency: the bill at its rate, the goods at what their
        // receipts booked (the order's rate). The difference is a price variance.
        let bill_rate = if self.is_foreign(&bill.currency) { self.posting_rate(&bill.currency, bill.exchange_rate, &bill.date, "bill")? } else { 0.0 };
        let at_bill = |x: f64| if bill_rate > 0.0 { money::convert(x, bill_rate) } else { x };
        let at_order_rate = |x: f64| if po.exchange_rate > 0.0 { money::convert(x, po.exchange_rate) } else { x };
        for (n, l) in bill.lines.iter().enumerate() {
            if self.is_import_vat(l) {
                continue;
            }
            let net = l.subtotal();
            let net_company = at_bill(net);
            let Some(i) = l.source_line.map(|i| i as usize) else {
                // Freight and other charges: to their own account.
                let a = self.charge_account(bill, l)?;
                if net_company > 0.0 {
                    out.extend([(a, net_company, 0.0), (grir, 0.0, net_company)]);
                } else if net_company < 0.0 {
                    out.extend([(grir, -net_company, 0.0), (a, 0.0, -net_company)]);
                }
                continue;
            };
            let ol = po.lines.get(i).ok_or_else(|| format!("Bill line {} refers to a line that is not on {}", n + 1, po.number))?;
            if ol.product_id != l.product_id {
                return Err(format!("Bill line {}: not the product of order line {}", n + 1, i + 1));
            }
            if (ol.factor() - l.factor()).abs() > EPS {
                return Err(format!("Bill line {}: bill it in the order's unit ({})", n + 1, if ol.unit.is_empty() { "the stock unit" } else { ol.unit.as_str() }));
            }
            let p = progress[i];
            let after = billed[i] + l.quantity;
            if after > p.done * (1.0 + tol_q / 100.0) + EPS {
                let allowed = if tol_q > 0.0 { format!(" (and {tol_q}% more allowed)") } else { String::new() };
                return Err(format!("Bill line {} ({}): {} would be billed, but {} were received{allowed}", n + 1, l.description, r4(after), p.done));
            }
            let order_unit = if ol.quantity > 0.0 { ol.subtotal() / ol.quantity } else { 0.0 };
            let bill_unit = if l.quantity > 0.0 { net / l.quantity } else { 0.0 };
            if order_unit > 0.0 && (bill_unit - order_unit).abs() / order_unit * 100.0 > tol_p + 1e-9 {
                over_price.push(format!("{}: {bill_unit:.2} instead of {order_unit:.2}", l.description));
            }
            let at_order = round2(money::prorate(ol.subtotal(), after, ol.quantity) - money::prorate(ol.subtotal(), billed[i], ol.quantity));
            billed[i] = after;
            let variance = money::add(net_company, -at_order_rate(at_order));
            if variance > 0.0 {
                out.extend([(ppv, variance, 0.0), (grir, 0.0, variance)]);
            } else if variance < 0.0 {
                out.extend([(grir, -variance, 0.0), (ppv, 0.0, -variance)]);
            }
        }
        if !over_price.is_empty() && bill.variance_approved_by.trim().is_empty() {
            return Err(format!(
                "Prices differ from the order by more than {tol_p}% ({}). Someone in finance or a manager has to approve the difference first (Approve price difference)",
                over_price.join("; ")
            ));
        }
        Ok(out)
    }

    /// Post a bill: bills of an order are matched against it first (and need
    /// the vendor's invoice number when `need_reference`); landed costs go
    /// to the goods of their receipts afterwards.
    pub(crate) fn post_bill_checked(&mut self, id: Id, need_reference: bool) -> Result<Outcome, String> {
        let bill = self.get::<Bill>(id).cloned().ok_or("Bill not found")?;
        let draft = bill.status == InvoiceStatus::Draft;
        let po = bill.purchase_order_id.and_then(|o| self.get::<PurchaseOrder>(o)).cloned().filter(|_| draft && !bill.credit_note);
        let tracked = bill.lines.iter().any(|l| l.source_line.is_some());
        let mut matching = Vec::new();
        if let Some(po) = po.as_ref().filter(|_| tracked) {
            if need_reference && bill.vendor_reference.trim().is_empty() {
                return Err("Enter the vendor's invoice number (Vendor invoice #) before posting".into());
            }
            let ppv = self.standard_acct(PRICE_VARIANCE)?;
            matching = self.match_bill(&bill, po, ppv)?;
        }
        let mut out = self.post_bill(id)?;
        let number = self.get::<Bill>(id).map(|b| b.number.clone()).unwrap_or_default();
        if !matching.is_empty() {
            let je = self.post_je(&bill.date, &format!("Bill {number}: price differences and other charges"), "Purchasing", &number, matching)?;
            if let Some(b) = self.get_mut::<Bill>(id) {
                b.match_journal_id = je;
            }
        }
        if draft && !bill.landed_receipts.is_empty() && !bill.credit_note {
            out.message.push_str(&self.allocate_landed(id)?);
        }
        if let Some(po) = po.filter(|_| tracked) {
            self.refresh_po(po.id);
        }
        // A credit note of an order's bill: less is billed on the order.
        if let Some(o) = bill.credits_bill_id.filter(|_| bill.credit_note).and_then(|b| self.get::<Bill>(b)).and_then(|b| b.purchase_order_id) {
            self.refresh_po(o);
        }
        Ok(out)
    }

    /// Approve the prices of a draft bill of an order that differ from the
    /// order by more than the company's tolerance.
    pub(crate) fn approve_bill_variance(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let b = self.get_mut::<Bill>(id).ok_or("Bill not found")?;
        if b.status != InvoiceStatus::Draft || b.purchase_order_id.is_none() || b.credit_note {
            return Err("Price differences are approved on draft bills of purchase orders".into());
        }
        b.variance_approved_by = ctx.user.clone();
        let t = b.title();
        Ok(Outcome::new(format!("{t}: price differences approved; it can be posted now"), Some(EntityKind::Bill), Some(id)))
    }

    /// After a bill was cancelled: take back its matching and refuse when its
    /// landed cost went into stock already.
    pub(crate) fn before_cancel_bill(&self, bill: &Bill) -> Result<(), String> {
        if bill.landed_journal_id.is_some() {
            return Err(format!(
                "The costs of {} were added to the value of goods in stock and cannot be taken back by cancelling. Enter the vendor's credit note instead",
                bill.title()
            ));
        }
        Ok(())
    }

    // ───────────────────────── landed costs ─────────────────────────

    /// Add a bill's costs (freight, duty: of an order's bill, its lines that
    /// are not on the order) to the goods of the chosen receipts: shared by
    /// value or quantity, the part of goods still in stock raises their
    /// average cost, the part already sold goes to cost of goods sold.
    pub(crate) fn allocate_landed(&mut self, id: Id) -> Result<String, String> {
        let bill = self.get::<Bill>(id).cloned().ok_or("Bill not found")?;
        if bill.landed_journal_id.is_some() {
            return Err(format!("The costs of {} were added to stock already", bill.title()));
        }
        let split = match bill.landed_split.as_str() {
            "ByQuantity" => LandedSplit::ByQuantity,
            "ByValue" => LandedSplit::ByValue,
            _ => self.settings.stock.landed_split,
        };
        let mut credits: Vec<(Id, f64, f64)> = Vec::new();
        let mut total = 0.0;
        for l in bill.lines.iter().filter(|l| bill.purchase_order_id.is_none() || l.source_line.is_none()) {
            if self.is_import_vat(l) {
                continue;
            }
            let net = l.subtotal();
            total = money::add(total, net);
            credits.push((self.charge_account(&bill, l)?, 0.0, net));
        }
        if total <= 0.0 {
            return Err(format!("{} has no costs to add to the goods (on an order's bill, only lines that are not on the order are)", bill.title()));
        }
        let mut items: Vec<(Id, f64, f64)> = Vec::new();
        let mut names = Vec::new();
        for rid in bill.landed_receipts.iter().filter_map(|x| x.receipt_id) {
            let r = self.get::<Receipt>(rid).filter(|r| r.status == ShipStatus::Done && !r.is_return()).ok_or_else(|| format!("{} is not a done goods receipt", self.title_of(EntityKind::Receipt, rid)))?;
            names.push(r.number.clone());
            for l in r.lines.iter().filter(|l| self.is_stocked(l.product_id)) {
                let sq = l.stock_quantity();
                items.push((l.product_id.unwrap_or(0), sq, sq * l.unit_cost));
            }
        }
        if items.is_empty() {
            return Err("The chosen goods receipts hold no goods kept in stock".into());
        }
        let by_value = split == LandedSplit::ByValue && items.iter().map(|i| i.2).sum::<f64>() > 0.0;
        let weight = |i: &(Id, f64, f64)| if by_value { i.2 } else { i.1 };
        let all: f64 = items.iter().map(weight).sum();
        if all <= 0.0 {
            return Err("The goods of the chosen receipts have no quantity to share the costs by".into());
        }
        // Each item's share; the last one takes what rounding leaves.
        let mut in_stock: BTreeMap<Id, f64> = BTreeMap::new();
        // What came in of each product on the chosen receipts: the part of it
        // still on hand (once for the product, however many lines bring it).
        let mut came: BTreeMap<Id, f64> = BTreeMap::new();
        for item in &items {
            *came.entry(item.0).or_default() += item.1;
        }
        let mut given = 0.0;
        for (k, item) in items.iter().enumerate() {
            let share = if k + 1 == items.len() { money::add(total, -given) } else { money::prorate(total, weight(item), all) };
            given = money::add(given, share);
            let on = self.on_hand(item.0, None);
            let received = came.get(&item.0).copied().unwrap_or(0.0);
            let part = if received > 0.0 { on.clamp(0.0, received) / received } else { 0.0 };
            *in_stock.entry(item.0).or_default() += round2(share * part);
        }
        let mut to_stock = 0.0;
        for (pid, part) in in_stock {
            if part <= 0.0 {
                continue;
            }
            let Some(product) = self.get::<Product>(pid).cloned() else { continue };
            let mut places: BTreeMap<Option<Id>, f64> = BTreeMap::new();
            for m in self.stock_moves.iter().filter(|m| m.product_id == Some(pid)) {
                *places.entry(m.warehouse_id).or_default() += m.quantity;
            }
            let places: Vec<(Option<Id>, f64)> = places.into_iter().map(|(w, q)| (w, r4(q))).filter(|(_, q)| *q > EPS).collect();
            let held: f64 = places.iter().map(|p| p.1).sum();
            if held <= EPS {
                continue;
            }
            let old = product.cost_price;
            let new = ((old + part / held) * 1e8).round() / 1e8;
            let mut added = 0.0;
            for (w, q) in places {
                added += q * new - q * old;
                for (quantity, unit_cost) in [(-q, old), (q, new)] {
                    self.add(StockMove {
                        date: bill.date.clone(),
                        product_id: Some(pid),
                        warehouse_id: w,
                        quantity,
                        unit_cost,
                        kind: MoveKind::Revaluation,
                        reference: bill.number.clone(),
                        document: bill.number.clone(),
                        ..Default::default()
                    });
                }
            }
            if let Some(p) = self.get_mut::<Product>(pid) {
                p.cost_price = new;
            }
            to_stock = money::add(to_stock, round2(added));
        }
        let sold = money::add(total, -to_stock);
        let mut je = vec![(self.acct("1200")?, to_stock, 0.0), (self.acct("5000")?, sold.max(0.0), (-sold).max(0.0))];
        je.extend(credits);
        let journal = self.post_je(&bill.date, &format!("Landed cost of {} on {}", bill.number, names.join(", ")), "Purchasing", &bill.number, je)?;
        if let Some(b) = self.get_mut::<Bill>(id) {
            b.landed_journal_id = journal;
        }
        let cur = self.settings.currency.clone();
        Ok(format!(" · landed cost: {cur} {to_stock:.2} added to the goods in stock, {cur} {sold:.2} to cost of goods sold"))
    }

    // ───────────────────────── commands ─────────────────────────

    pub(crate) fn cmd_create_delivery(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let did = self.create_delivery(ctx, id)?;
        let n = self.title_of(EntityKind::Delivery, did);
        Ok(Outcome::new(format!("Delivery {n} prepared: check the quantities, lots and bins, then ship it"), Some(EntityKind::Delivery), Some(did)))
    }

    pub(crate) fn cmd_create_receipt(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let rid = self.create_receipt(ctx, id)?;
        let n = self.title_of(EntityKind::Receipt, rid);
        Ok(Outcome::new(format!("Goods receipt {n} prepared: enter what arrived (lots, serial numbers, bins), then validate it"), Some(EntityKind::Receipt), Some(rid)))
    }

    pub(crate) fn cmd_return_to_vendor(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let rid = self.create_vendor_return(ctx, id)?;
        let n = self.title_of(EntityKind::Receipt, rid);
        Ok(Outcome::new(format!("Return {n} prepared: lower the quantities to what goes back, then validate it"), Some(EntityKind::Receipt), Some(rid)))
    }

    pub(crate) fn cmd_draft_vendor_bill(&mut self, ctx: &Ctx, id: Id, receipt: Option<Id>) -> Result<Outcome, String> {
        let bid = self.draft_vendor_bill(ctx, id, receipt)?;
        Ok(Outcome::new(
            "Draft bill created: enter the vendor's invoice number and date, compare the lines with the invoice (add freight or other charges as lines of their own) and post it",
            Some(EntityKind::Bill),
            Some(bid),
        ))
    }

    /// Prices of goods received are known per stock unit (for the stock
    /// value of a receipt line).
    pub fn receipt_value(&self, r: &Receipt) -> f64 {
        round2(r.lines.iter().map(|l| l.stock_quantity() * l.unit_cost).sum::<f64>())
    }

    /// How much of each product a document of lines needs, by product
    /// (helper for screens): stock units.
    pub fn ship_quantities(&self, lines: &[ShipLine]) -> HashMap<Id, f64> {
        let mut m: HashMap<Id, f64> = HashMap::new();
        for l in lines.iter().filter(|l| self.is_stocked(l.product_id)) {
            *m.entry(l.product_id.unwrap_or(0)).or_default() += l.stock_quantity();
        }
        m
    }
}
