//! The flow of goods beyond single documents: what is left to deliver,
//! receive, invoice and bill of each order line, units of measure, lots and
//! serial numbers, bins, quarantine, stock reservation, stock counts,
//! vendor prices and the inventory reports.
//!
//! Stock is valued at the **moving average cost** only: goods coming in
//! blend their cost into the average, goods going out leave at it (a return
//! to a vendor leaves at its received cost, see [`crate::logistics`]).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::{self, SumExact};
use crate::records::Hooks;
use crate::util::*;

/// The bin of goods in quarantine: received, waiting for their inspection.
/// They are on hand but not available.
pub const QUARANTINE_BIN: &str = "QUARANTINE";

/// Purchase price variances: billed prices that differ from the order.
pub const PRICE_VARIANCE: &str = "5200";

pub(crate) const EPS: f64 = 1e-6;

/// A quantity to 4 decimals.
pub(crate) fn r4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

/// The serial numbers in a lot field: separated by commas, semicolons or spaces.
pub fn serials(text: &str) -> Vec<String> {
    text.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// How far an order line got, in the line's unit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct LineProgress {
    pub ordered: f64,
    /// Delivered (sales) or received less returned (purchases).
    pub done: f64,
    /// Invoiced (sales) or billed less credited (purchases).
    pub invoiced: f64,
}

impl LineProgress {
    /// What is still to deliver or receive (the back order).
    pub fn open(&self) -> f64 {
        r4((self.ordered - self.done).max(0.0))
    }
}

/// A quantity of a product in one place: warehouse, lot and bin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LotRow {
    pub product_id: Id,
    pub warehouse_id: Option<Id>,
    pub lot: String,
    pub bin: String,
    pub expiry_date: String,
    pub quantity: f64,
}

/// One stock move of a lot, for its traceability.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceRow {
    pub date: String,
    pub product_id: Option<Id>,
    pub warehouse_id: Option<Id>,
    pub kind: MoveKind,
    pub quantity: f64,
    pub lot: String,
    pub reference: String,
    pub document: String,
    /// The customer or vendor of the document.
    pub partner: String,
}

/// Stock of a product on a date, at the cost of its moves.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ValuationRow {
    pub product_id: Id,
    pub sku: String,
    pub name: String,
    pub unit: String,
    pub quantity: f64,
    pub value: f64,
}

/// What moved of a product in a period.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MovementRow {
    pub product_id: Id,
    pub sku: String,
    pub name: String,
    pub unit: String,
    pub opening: f64,
    /// Receipts, production and customer returns.
    pub received: f64,
    /// Deliveries, consumption and returns to vendors (as a negative number).
    pub issued: f64,
    /// Adjustments and counts.
    pub adjusted: f64,
    /// Transfers: zero over all warehouses unless goods are in transit.
    pub transferred: f64,
    pub closing: f64,
}

/// How old the stock of a product is (first in, first out by the dates of
/// the goods that came in).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StockAgeRow {
    pub product_id: Id,
    pub sku: String,
    pub name: String,
    pub unit: String,
    pub quantity: f64,
    pub value: f64,
    /// Quantity received 0–30, 31–90, 91–180 and more than 180 days ago.
    pub buckets: [f64; 4],
}

/// The age buckets of [`StockAgeRow::buckets`].
pub const STOCK_AGE_BUCKETS: [&str; 4] = ["0–30 days", "31–90 days", "91–180 days", "Over 180 days"];

fn same_text(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

impl Database {
    // ───────────────────────── products and units ─────────────────────────

    /// Is the product kept in stock (not a service)?
    pub fn is_stocked(&self, product: Option<Id>) -> bool {
        product.and_then(|p| self.get::<Product>(p)).is_some_and(|p| p.kind != ProductKind::Service)
    }

    /// Stock units in one `unit` of a product: 1 for its stock unit (or
    /// none), the factor of one of its other units, else `None`.
    pub fn unit_factor(&self, product: Id, unit: &str) -> Option<f64> {
        let p = self.get::<Product>(product)?;
        if unit.trim().is_empty() || same_text(unit, &p.unit) {
            return Some(1.0);
        }
        p.units.iter().find(|u| same_text(&u.unit, unit)).map(|u| u.factor).filter(|f| *f > 0.0)
    }

    /// Give the lines of an order their unit's factor. An unknown unit is refused.
    pub(crate) fn apply_units(&self, lines: &mut [DocLine]) -> Result<(), String> {
        for l in lines.iter_mut() {
            l.unit = l.unit.trim().to_string();
            let Some(p) = l.product_id else {
                l.unit_factor = 0.0;
                continue;
            };
            let factor = self.unit_factor(p, &l.unit).ok_or_else(|| {
                let name = self.get::<Product>(p).map(|p| p.name.clone()).unwrap_or_default();
                format!("{name} has no unit '{}': add it under Other units on the product, with how many stock units it holds", l.unit)
            })?;
            l.unit_factor = if factor == 1.0 { 0.0 } else { factor };
        }
        Ok(())
    }

    /// The product a scanned code stands for (barcode, SKU, or the barcode
    /// of a package unit) and the stock units one scan counts.
    pub fn product_by_code(&self, code: &str) -> Option<(Id, f64)> {
        let code = code.trim();
        if code.is_empty() {
            return None;
        }
        let found = self.products.iter().find(|p| same_text(&p.barcode, code) || same_text(&p.sku, code));
        if let Some(p) = found {
            return Some((p.id, 1.0));
        }
        self.products.iter().find_map(|p| p.units.iter().find(|u| !u.barcode.trim().is_empty() && same_text(&u.barcode, code)).map(|u| (p.id, u.factor.max(0.0))))
    }

    // ───────────────────────── where the stock is ─────────────────────────

    /// Stock of a product matching a filter over its moves, to 4 decimals.
    fn qty_where(&self, product: Id, keep: impl Fn(&StockMove) -> bool) -> f64 {
        r4(self.stock_moves.iter().filter(|m| m.product_id == Some(product) && keep(m)).map(|m| m.quantity).sum_exact())
    }

    /// Stock of a product in a warehouse (`None`: all of them), of a lot and
    /// in a bin (`None`: any).
    pub fn qty_at(&self, product: Id, warehouse: Option<Id>, lot: Option<&str>, bin: Option<&str>) -> f64 {
        self.qty_where(product, |m| {
            (warehouse.is_none() || m.warehouse_id == warehouse) && lot.is_none_or(|l| m.lot == l) && bin.is_none_or(|b| m.bin == b)
        })
    }

    /// Stock that may be used: on hand, less what waits in quarantine.
    pub fn usable(&self, product: Id, warehouse: Option<Id>) -> f64 {
        self.qty_where(product, |m| (warehouse.is_none() || m.warehouse_id == warehouse) && m.warehouse_id.is_some() && m.bin != QUARANTINE_BIN)
    }

    /// Stock waiting in quarantine.
    pub fn quarantined(&self, product: Id, warehouse: Option<Id>) -> f64 {
        self.qty_at(product, warehouse, None, Some(QUARANTINE_BIN))
    }

    /// Positive balances by product, warehouse, lot and bin, with the expiry
    /// of the lot. `product`/`warehouse` `None`: all.
    pub fn lots(&self, product: Option<Id>, warehouse: Option<Id>) -> Vec<LotRow> {
        let mut q: BTreeMap<(Id, Option<Id>, String, String), money::Total> = BTreeMap::new();
        let mut expiry: HashMap<(Id, &str), &str> = HashMap::new();
        for m in &self.stock_moves {
            let Some(p) = m.product_id else { continue };
            if product.is_some_and(|x| x != p) || warehouse.is_some_and(|w| m.warehouse_id != Some(w)) || m.warehouse_id.is_none() {
                continue;
            }
            q.entry((p, m.warehouse_id, m.lot.clone(), m.bin.clone())).or_default().push(m.quantity);
            if !m.expiry_date.is_empty() && !m.lot.is_empty() {
                expiry.insert((p, m.lot.as_str()), m.expiry_date.as_str());
            }
        }
        q.into_iter()
            .map(|((p, w, lot, bin), t)| LotRow {
                expiry_date: expiry.get(&(p, lot.as_str())).map(|e| e.to_string()).unwrap_or_default(),
                product_id: p,
                warehouse_id: w,
                lot,
                bin,
                quantity: r4(t.value()),
            })
            .filter(|r| r.quantity > EPS)
            .collect()
    }

    /// The expiry date of a lot, from the moves that brought it in.
    pub fn lot_expiry(&self, product: Id, lot: &str) -> String {
        if lot.is_empty() {
            return String::new();
        }
        self.stock_moves.iter().rev().find(|m| m.product_id == Some(product) && m.lot == lot && !m.expiry_date.is_empty()).map(|m| m.expiry_date.clone()).unwrap_or_default()
    }

    /// Lots in stock that expire within the company's warning period (or
    /// have expired), soonest first.
    pub fn expiring_lots(&self, today: &str) -> Vec<LotRow> {
        let limit = add_days(today, i64::from(self.settings.stock.expiry_warning_days));
        let mut v: Vec<LotRow> = self.lots(None, None).into_iter().filter(|r| !r.expiry_date.is_empty() && r.expiry_date <= limit).collect();
        v.sort_by(|a, b| a.expiry_date.cmp(&b.expiry_date).then(a.lot.cmp(&b.lot)));
        v
    }

    /// Where a lot or serial number came from and went to.
    pub fn lot_trace(&self, lot: &str) -> Vec<TraceRow> {
        let lot = lot.trim();
        if lot.is_empty() {
            return Vec::new();
        }
        let partner = |m: &StockMove| -> String {
            if let Some(d) = self.deliveries.iter().find(|d| !m.document.is_empty() && d.number == m.document) {
                return d.customer_id.map(|c| self.title_of(EntityKind::Customer, c)).unwrap_or_default();
            }
            if let Some(r) = self.receipts.iter().find(|r| !m.document.is_empty() && r.number == m.document) {
                return r.vendor_id.map(|v| self.title_of(EntityKind::Vendor, v)).unwrap_or_default();
            }
            String::new()
        };
        self.stock_moves
            .iter()
            .filter(|m| same_text(&m.lot, lot))
            .map(|m| TraceRow {
                date: m.date.clone(),
                product_id: m.product_id,
                warehouse_id: m.warehouse_id,
                kind: m.kind,
                quantity: m.quantity,
                lot: m.lot.clone(),
                reference: m.reference.clone(),
                document: m.document.clone(),
                partner: partner(m),
            })
            .collect()
    }

    /// Stock of a product by warehouse and bin (bins without a name: "").
    pub fn stock_by_bin(&self, product: Id) -> Vec<(Option<Id>, String, f64)> {
        let mut q: BTreeMap<(Option<Id>, String), money::Total> = BTreeMap::new();
        for m in self.stock_moves.iter().filter(|m| m.product_id == Some(product) && m.warehouse_id.is_some()) {
            q.entry((m.warehouse_id, m.bin.clone())).or_default().push(m.quantity);
        }
        q.into_iter().map(|((w, b), t)| (w, b, r4(t.value()))).filter(|x| x.2.abs() > EPS).collect()
    }

    /// Lots to take `qty` stock units of a product from, first expiring
    /// first (lots without a date last), out of quarantine. Serial numbers
    /// one by one. What cannot be covered is left out.
    pub fn fefo(&self, product: Id, warehouse: Id, qty: f64) -> Vec<LotRow> {
        let mut lots: Vec<LotRow> = self.lots(Some(product), Some(warehouse)).into_iter().filter(|l| l.bin != QUARANTINE_BIN).collect();
        lots.sort_by(|a, b| (a.expiry_date.is_empty(), &a.expiry_date, &a.lot).cmp(&(b.expiry_date.is_empty(), &b.expiry_date, &b.lot)));
        let mut left = qty;
        let mut out = Vec::new();
        for l in lots {
            if left <= EPS {
                break;
            }
            let take = l.quantity.min(left);
            left -= take;
            out.push(LotRow { quantity: r4(take), ..l });
        }
        out
    }

    // ───────────────────────── order progress ─────────────────────────

    /// How far each line of a sales order got: delivered and invoiced. Orders
    /// delivered or invoiced before deliveries were documents count as done.
    pub fn so_progress(&self, so: &SalesOrder) -> Vec<LineProgress> {
        let deliveries: Vec<&Delivery> = self.deliveries.iter().filter(|d| d.sales_order_id == Some(so.id) && d.status == ShipStatus::Done).collect();
        // Cancelled invoices too: they show the order is invoiced by line.
        let invoices: Vec<&Invoice> = self.invoices.iter().filter(|i| i.sales_order_id == Some(so.id)).collect();
        self.so_progress_of(so, &deliveries, &invoices)
    }

    fn so_progress_of(&self, so: &SalesOrder, deliveries: &[&Delivery], invoices: &[&Invoice]) -> Vec<LineProgress> {
        let n = so.lines.len();
        let mut out: Vec<LineProgress> = so.lines.iter().map(|l| LineProgress { ordered: l.quantity, ..Default::default() }).collect();
        let open = !matches!(so.status, OrderStatus::Quotation | OrderStatus::Cancelled);
        let legacy_done = deliveries.is_empty() && matches!(so.status, OrderStatus::Delivered | OrderStatus::Invoiced);
        for d in deliveries {
            for l in &d.lines {
                if let Some(i) = l.order_line.map(|i| i as usize).filter(|i| *i < n) {
                    out[i].done += l.quantity;
                }
            }
        }
        for (i, l) in so.lines.iter().enumerate() {
            // Services are not shipped: they count as delivered once ordered.
            if legacy_done || (open && !self.is_stocked(l.product_id)) {
                out[i].done = out[i].done.max(l.quantity);
            }
        }
        // Orders invoiced by line (even if those invoices were cancelled
        // since) count what their invoices bill; older ones go by status.
        let tracked = invoices.iter().any(|inv| inv.lines.iter().any(|l| l.source_line.is_some()));
        if tracked {
            for inv in invoices.iter().filter(|i| i.status != InvoiceStatus::Cancelled) {
                for l in &inv.lines {
                    if let Some(i) = l.source_line.map(|i| i as usize).filter(|i| *i < n) {
                        out[i].invoiced += l.quantity;
                    }
                }
            }
        } else if so.status == OrderStatus::Invoiced {
            for p in out.iter_mut() {
                p.invoiced = p.ordered.max(p.done);
            }
        }
        for p in out.iter_mut() {
            p.done = r4(p.done);
            p.invoiced = r4(p.invoiced);
        }
        out
    }

    /// How far each line of a purchase order got: received (less returned)
    /// and billed (less credited). Orders received or billed before receipts
    /// were documents count as done.
    pub fn po_progress(&self, po: &PurchaseOrder) -> Vec<LineProgress> {
        let n = po.lines.len();
        let mut out: Vec<LineProgress> = po.lines.iter().map(|l| LineProgress { ordered: l.quantity, ..Default::default() }).collect();
        let receipts: Vec<&Receipt> = self.receipts.iter().filter(|r| r.purchase_order_id == Some(po.id) && r.status == ShipStatus::Done).collect();
        for r in &receipts {
            let sign = if r.is_return() { -1.0 } else { 1.0 };
            for l in &r.lines {
                if let Some(i) = l.order_line.map(|i| i as usize).filter(|i| *i < n) {
                    out[i].done += sign * l.quantity;
                }
            }
        }
        if receipts.is_empty() && matches!(po.status, PoStatus::Received | PoStatus::Billed) {
            for p in out.iter_mut() {
                p.done = p.ordered;
            }
        }
        // Goods that went back with a credit note of the vendor (they were
        // billed) do not come again: they leave the back order.
        for r in receipts.iter().filter(|r| r.is_return()) {
            let Some(c) = r.bill_id.and_then(|b| self.get::<Bill>(b)).filter(|c| c.credit_note && c.status != InvoiceStatus::Cancelled) else { continue };
            for l in &c.lines {
                if let Some(i) = l.source_line.map(|i| i as usize).filter(|i| *i < n) {
                    out[i].ordered = r4((out[i].ordered - l.quantity).max(0.0));
                }
            }
        }
        let posted = |b: &Bill| !matches!(b.status, InvoiceStatus::Draft | InvoiceStatus::Cancelled);
        let of_order = |b: &&Bill| !b.credit_note && b.purchase_order_id == Some(po.id);
        let bills: Vec<&Bill> = self.bills.iter().filter(|b| of_order(b) && posted(b)).collect();
        // Orders billed by line (even if those bills were cancelled since)
        // count what their bills bill; older ones go by status.
        let tracked = self.bills.iter().filter(|b| of_order(b) && b.status != InvoiceStatus::Draft).any(|b| b.lines.iter().any(|l| l.source_line.is_some()));
        if tracked {
            for b in &bills {
                for l in &b.lines {
                    if let Some(i) = l.source_line.map(|i| i as usize).filter(|i| *i < n) {
                        out[i].invoiced += l.quantity;
                    }
                }
            }
            let ids: HashSet<Id> = bills.iter().map(|b| b.id).collect();
            for c in self.bills.iter().filter(|c| c.credit_note && posted(c) && c.credits_bill_id.is_some_and(|b| ids.contains(&b))) {
                for l in &c.lines {
                    if let Some(i) = l.source_line.map(|i| i as usize).filter(|i| *i < n) {
                        out[i].invoiced -= l.quantity;
                    }
                }
            }
        } else if po.status == PoStatus::Billed {
            for p in out.iter_mut() {
                p.invoiced = p.done;
            }
        }
        for p in out.iter_mut() {
            p.done = r4(p.done);
            p.invoiced = r4(p.invoiced);
        }
        out
    }

    /// Set a sales order's status from what was delivered and invoiced:
    /// *Confirmed* while goods are still to go (the back order), *Delivered*
    /// when all went (or the back order was closed), *Invoiced* when that
    /// is invoiced too. Its invoice is the latest one.
    pub(crate) fn refresh_so(&mut self, id: Id) {
        let Some(so) = self.get::<SalesOrder>(id).cloned() else { return };
        if !matches!(so.status, OrderStatus::Confirmed | OrderStatus::Delivered | OrderStatus::Invoiced) {
            return;
        }
        let progress = self.so_progress(&so);
        let stock: Vec<bool> = so.lines.iter().map(|l| self.is_stocked(l.product_id)).collect();
        let closed = so.back_order_closed;
        let has_goods = stock.iter().any(|s| *s);
        let delivered = has_goods && progress.iter().zip(&stock).filter(|(_, s)| **s).all(|(p, _)| closed || p.done + EPS >= p.ordered);
        let invoiced = progress.iter().zip(&stock).all(|(p, s)| {
            let need = if *s && closed { p.done } else { p.ordered.max(p.done) };
            p.invoiced + EPS >= need
        }) && progress.iter().any(|p| p.invoiced > EPS);
        let status = match (has_goods, delivered, invoiced) {
            (true, true, true) | (false, _, true) => OrderStatus::Invoiced,
            (true, true, false) => OrderStatus::Delivered,
            _ => OrderStatus::Confirmed,
        };
        let latest = self.invoices.iter().filter(|i| i.sales_order_id == Some(id) && i.status != InvoiceStatus::Cancelled).map(|i| i.id).max();
        if let Some(o) = self.get_mut::<SalesOrder>(id) {
            o.status = status;
            o.invoice_id = latest;
        }
    }

    /// Set a purchase order's status from what was received and billed:
    /// *Ordered* while goods are still to come, *Received* when all came (or
    /// the back order was closed), *Billed* when that is billed too.
    pub(crate) fn refresh_po(&mut self, id: Id) {
        let Some(po) = self.get::<PurchaseOrder>(id).cloned() else { return };
        if !matches!(po.status, PoStatus::Ordered | PoStatus::Received | PoStatus::Billed) {
            return;
        }
        let progress = self.po_progress(&po);
        let closed = po.back_order_closed;
        let received = progress.iter().all(|p| closed || p.done + EPS >= p.ordered) && progress.iter().any(|p| p.done > EPS);
        let billed = received && progress.iter().all(|p| p.invoiced + EPS >= p.done) && progress.iter().any(|p| p.invoiced > EPS);
        let status = match (received, billed) {
            (true, true) => PoStatus::Billed,
            (true, false) => PoStatus::Received,
            _ => PoStatus::Ordered,
        };
        let latest = self.bills.iter().filter(|b| !b.credit_note && b.purchase_order_id == Some(id) && b.status != InvoiceStatus::Cancelled).map(|b| b.id).max();
        if let Some(o) = self.get_mut::<PurchaseOrder>(id) {
            o.status = status;
            o.bill_id = latest;
        }
    }

    /// Close the back order of a partly delivered sales order or partly
    /// received purchase order: the rest will not come. (Cancel on an order
    /// that has moved goods.)
    pub(crate) fn close_back_order(&mut self, kind: EntityKind, id: Id) -> Result<Outcome, String> {
        match kind {
            EntityKind::SalesOrder => {
                if self.deliveries.iter().any(|d| d.sales_order_id == Some(id) && d.status == ShipStatus::Draft) {
                    return Err("Cancel or ship the draft delivery of this order first".into());
                }
                let o = self.get_mut::<SalesOrder>(id).ok_or("Order not found")?;
                o.back_order_closed = true;
                let n = o.number.clone();
                self.refresh_so(id);
                Ok(Outcome::new(format!("{n}: back order closed, the rest will not be delivered"), Some(kind), Some(id)))
            }
            _ => {
                if self.receipts.iter().any(|r| r.purchase_order_id == Some(id) && r.status == ShipStatus::Draft && !r.is_return()) {
                    return Err("Cancel or validate the draft goods receipt of this order first".into());
                }
                let o = self.get_mut::<PurchaseOrder>(id).ok_or("Order not found")?;
                o.back_order_closed = true;
                let n = o.number.clone();
                self.refresh_po(id);
                Ok(Outcome::new(format!("{n}: back order closed, the rest will not come"), Some(kind), Some(id)))
            }
        }
    }

    /// Has a sales order delivered or invoiced anything (so that cancelling
    /// it closes its back order instead)?
    pub(crate) fn so_started(&self, id: Id) -> bool {
        self.deliveries.iter().any(|d| d.sales_order_id == Some(id) && d.status == ShipStatus::Done)
            || self.invoices.iter().any(|i| i.sales_order_id == Some(id) && i.status != InvoiceStatus::Cancelled)
    }

    /// Has a purchase order received anything?
    pub(crate) fn po_started(&self, id: Id) -> bool {
        self.receipts.iter().any(|r| r.purchase_order_id == Some(id) && r.status == ShipStatus::Done)
    }

    // ───────────────────────── reservation ─────────────────────────

    /// Stock units reserved by confirmed sales orders not yet delivered, by
    /// product and warehouse.
    pub fn reservations(&self) -> HashMap<(Id, Id), f64> {
        let mut deliveries: HashMap<Id, Vec<&Delivery>> = HashMap::new();
        for d in self.deliveries.iter().filter(|d| d.status == ShipStatus::Done) {
            if let Some(o) = d.sales_order_id {
                deliveries.entry(o).or_default().push(d);
            }
        }
        let first = self.warehouses.first().map(|w| w.id);
        let mut out: HashMap<(Id, Id), f64> = HashMap::new();
        for so in self.sales_orders.iter().filter(|o| o.status == OrderStatus::Confirmed && !o.back_order_closed) {
            let Some(wh) = so.warehouse_id.or(first) else { continue };
            let list = deliveries.get(&so.id).map(Vec::as_slice).unwrap_or(&[]);
            let progress = self.so_progress_of(so, list, &[]);
            for (l, p) in so.lines.iter().zip(progress) {
                let Some(pid) = l.product_id.filter(|_| self.is_stocked(l.product_id)) else { continue };
                let open = p.open() * l.factor();
                if open > EPS {
                    *out.entry((pid, wh)).or_default() += open;
                }
            }
        }
        out
    }

    /// Reserved stock of a product in a warehouse (`None`: all).
    pub fn reserved(&self, product: Id, warehouse: Option<Id>) -> f64 {
        r4(self.reservations().into_iter().filter(|((p, w), _)| *p == product && warehouse.is_none_or(|x| x == *w)).map(|(_, q)| q).sum_exact())
    }

    /// Stock that can still be promised: usable stock less what confirmed
    /// orders reserve.
    pub fn available(&self, product: Id, warehouse: Option<Id>) -> f64 {
        r4(self.usable(product, warehouse) - self.reserved(product, warehouse))
    }

    /// Before a quotation is confirmed: its goods against the available
    /// stock of its warehouse, as the company settings say. Returns a note
    /// for the message.
    pub(crate) fn check_availability(&self, order: Id) -> Result<String, String> {
        let rule = self.settings.stock.availability;
        if rule == AvailabilityRule::Ignore {
            return Ok(String::new());
        }
        let Some(so) = self.get::<SalesOrder>(order) else { return Ok(String::new()) };
        let Some(wh) = so.warehouse_id.or_else(|| self.warehouses.first().map(|w| w.id)) else { return Ok(String::new()) };
        let reserved = self.reservations();
        let mut short = Vec::new();
        for (pid, need) in self.stock_needs(&so.lines) {
            let have = r4(self.usable(pid, Some(wh)) - reserved.get(&(pid, wh)).copied().unwrap_or(0.0));
            if need > have + EPS {
                let p = self.get::<Product>(pid);
                let (name, unit) = p.map(|p| (p.name.clone(), p.unit.clone())).unwrap_or_default();
                short.push(format!("{name}: {} {unit} available, {} ordered", have.max(0.0), r4(need)));
            }
        }
        if short.is_empty() {
            return Ok(String::new());
        }
        let wname = self.title_of(EntityKind::Warehouse, wh);
        let list = short.join("; ");
        match rule {
            AvailabilityRule::Refuse => Err(format!(
                "Not enough stock available in {wname} ({list}). Other confirmed orders reserve part of it. Order or produce more first, or an administrator can allow confirming in Company settings"
            )),
            _ => Ok(format!(" · Short in {wname}: {list}; the rest becomes a back order")),
        }
    }

    // ───────────────────────── vendor prices ─────────────────────────

    /// The best price for buying `qty` stock units of a product (from
    /// `vendor`, or any vendor), valid on `date`: the lowest per stock unit
    /// whose minimum quantity is reached.
    pub fn best_vendor_price(&self, product: Id, vendor: Option<Id>, qty: f64, date: &str) -> Option<&VendorPrice> {
        let per_unit = |v: &VendorPrice| self.unit_factor(product, &v.unit).map(|f| v.price / f);
        self.vendor_prices
            .iter()
            .filter(|v| v.product_id == Some(product) && vendor.is_none_or(|x| v.vendor_id == Some(x)))
            .filter(|v| v.valid_to.is_empty() || date.is_empty() || v.valid_to.as_str() >= date)
            .filter(|v| {
                let f = self.unit_factor(product, &v.unit).unwrap_or(1.0);
                qty + EPS >= v.min_qty * f
            })
            .filter(|v| per_unit(v).is_some())
            .min_by(|a, b| per_unit(a).unwrap_or(f64::MAX).total_cmp(&per_unit(b).unwrap_or(f64::MAX)))
    }

    /// The price of a purchase line from the vendor's prices: per unit of
    /// the line. `None`: the vendor has no price for it.
    pub fn vendor_line_price(&self, vendor: Option<Id>, line: &DocLine, date: &str) -> Option<f64> {
        let product = line.product_id?;
        let qty = line.stock_quantity().max(EPS);
        let vp = self.best_vendor_price(product, vendor, qty, date)?;
        let f = self.unit_factor(product, &vp.unit)?;
        Some((vp.price / f * line.factor() * 1_000_000.0).round() / 1_000_000.0)
    }

    /// Purchase lines without a price get the vendor's price (per unit of
    /// the line), when the vendor has one.
    pub(crate) fn apply_vendor_prices(&self, vendor: Option<Id>, date: &str, lines: &mut [DocLine]) {
        for l in lines.iter_mut().filter(|l| l.unit_price == 0.0 && l.product_id.is_some()) {
            if let Some(p) = self.vendor_line_price(vendor, l, date) {
                l.unit_price = p;
            }
        }
    }

    // ───────────────────────── stock counts ─────────────────────────

    /// What a count of a warehouse expects: every lot and bin in stock, of
    /// one category and bin if given.
    pub fn count_snapshot(&self, warehouse: Id, category: &str, bin: &str) -> Vec<CountLine> {
        self.lots(None, Some(warehouse))
            .into_iter()
            .filter(|r| bin.trim().is_empty() || same_text(&r.bin, bin))
            .filter(|r| {
                self.get::<Product>(r.product_id).is_some_and(|p| p.kind != ProductKind::Service && (category.trim().is_empty() || same_text(&p.category, category)))
            })
            .map(|r| CountLine { product_id: Some(r.product_id), lot: r.lot, bin: r.bin, expected: r.quantity, counted: None })
            .collect()
    }

    /// A warehouse being counted, when the company freezes movements during counts.
    pub fn count_in_progress(&self, warehouse: Option<Id>) -> Option<&StockCount> {
        if !self.settings.stock.freeze_during_count {
            return None;
        }
        let w = warehouse?;
        self.stock_counts.iter().find(|c| c.status == CountStatus::Counting && c.warehouse_id == Some(w))
    }

    /// New stock moves into or out of a warehouse that is being counted
    /// (other than the count's own, and revaluations that move no goods).
    /// Counts for which `started_now` holds began in the same change: the
    /// moves they find were there before them (their snapshot), as when all
    /// data is checked at once.
    pub(crate) fn frozen_moves(&self, ids: impl Iterator<Item = Id>, started_now: impl Fn(Id) -> bool) -> Vec<String> {
        if !self.settings.stock.freeze_during_count || !self.stock_counts.iter().any(|c| c.status == CountStatus::Counting) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for m in ids.filter_map(|id| self.get::<StockMove>(id)) {
            if m.kind == MoveKind::Revaluation {
                continue;
            }
            if let Some(c) = self.count_in_progress(m.warehouse_id).filter(|c| c.number != m.reference && !started_now(c.id)) {
                let w = m.warehouse_id.map(|w| self.title_of(EntityKind::Warehouse, w)).unwrap_or_default();
                let msg = format!("{w} is being counted ({}): no goods move there until the count is posted or cancelled", c.number);
                if !out.contains(&msg) {
                    out.push(msg);
                }
            }
        }
        out
    }

    /// Post the differences of a count: one stock move per difference at the
    /// average cost, and one entry against inventory adjustments.
    pub(crate) fn post_count(&mut self, _ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let c = self.get::<StockCount>(id).cloned().ok_or("Stock count not found")?;
        if c.status != CountStatus::Counting {
            return Err("This count is closed".into());
        }
        let wh = c.warehouse_id.ok_or("The count has no warehouse")?;
        if c.lines.iter().all(|l| l.counted.is_none()) {
            return Err("Nothing has been counted yet: enter the counted quantities first".into());
        }
        let mut value = 0.0;
        let mut moved = 0;
        // Counted lines of the same place are added up.
        let mut counted: BTreeMap<(Id, String, String), f64> = BTreeMap::new();
        for l in &c.lines {
            let (Some(p), Some(n)) = (l.product_id, l.counted) else { continue };
            if !n.is_finite() || n < 0.0 {
                return Err("Counted quantities cannot be negative".into());
            }
            *counted.entry((p, l.lot.trim().to_string(), l.bin.trim().to_string())).or_default() += n;
        }
        for ((p, lot, bin), n) in counted {
            let product = self.get::<Product>(p).cloned().ok_or("A product of this count no longer exists")?;
            if product.kind == ProductKind::Service {
                continue;
            }
            if product.tracking == Tracking::Serial && n > 1.0 + EPS {
                return Err(format!("Serial number {lot} of {} can be there once at most", product.name));
            }
            let have = self.qty_at(p, Some(wh), Some(&lot), Some(&bin));
            let diff = r4(n - have);
            if diff.abs() <= EPS {
                continue;
            }
            let cost = product.cost_price;
            value += diff * cost;
            moved += 1;
            self.add(StockMove {
                date: c.date.clone(),
                product_id: Some(p),
                warehouse_id: Some(wh),
                quantity: diff,
                unit_cost: cost,
                kind: MoveKind::Count,
                reference: c.number.clone(),
                expiry_date: if diff > 0.0 { self.lot_expiry(p, &lot) } else { String::new() },
                lot,
                bin,
                document: c.number.clone(),
                ..Default::default()
            });
        }
        let value = round2(value);
        let (inv, adj) = (self.acct("1200")?, self.acct("5100")?);
        let lines = if value >= 0.0 { vec![(inv, value, 0.0), (adj, 0.0, value)] } else { vec![(adj, -value, 0.0), (inv, 0.0, -value)] };
        let je = self.post_je(&c.date, &format!("Stock count {}", c.number), "Inventory", &c.number, lines)?;
        if let Some(x) = self.get_mut::<StockCount>(id) {
            x.status = CountStatus::Posted;
            x.journal_id = je;
        }
        let cur = self.settings.currency.clone();
        Ok(Outcome::new(format!("{} posted: {moved} differences, {cur} {value:.2}", c.number), Some(EntityKind::StockCount), Some(id)))
    }

    // ───────────────────────── scanning ─────────────────────────

    /// A scanned barcode or SKU on a count, delivery or goods receipt being
    /// prepared: counts `quantity` scans of it.
    pub(crate) fn scan_item(&mut self, kind: EntityKind, id: Id, code: &str, quantity: f64) -> Result<Outcome, String> {
        if !quantity.is_finite() || quantity <= 0.0 || quantity > 1e9 {
            return Err("Scan a positive quantity".into());
        }
        let (pid, per_scan) = self.product_by_code(code).ok_or_else(|| format!("No product has the barcode or SKU '{}'", code.trim()))?;
        let name = self.title_of(EntityKind::Product, pid);
        let units = quantity * per_scan;
        match kind {
            EntityKind::StockCount => {
                let c = self.get::<StockCount>(id).cloned().ok_or("Stock count not found")?;
                if c.status != CountStatus::Counting {
                    return Err("This count is closed".into());
                }
                let wh = c.warehouse_id;
                let expected = self.qty_at(pid, wh, Some(""), Some(c.bin.trim()));
                let x = self.get_mut::<StockCount>(id).ok_or("Stock count not found")?;
                let total = match x.lines.iter_mut().find(|l| l.product_id == Some(pid)) {
                    Some(l) => {
                        let n = r4(l.counted.unwrap_or(0.0) + units);
                        l.counted = Some(n);
                        n
                    }
                    None => {
                        x.lines.push(CountLine { product_id: Some(pid), lot: String::new(), bin: c.bin.trim().to_string(), expected, counted: Some(r4(units)) });
                        r4(units)
                    }
                };
                Ok(Outcome::new(format!("{name}: {total} counted"), Some(kind), Some(id)))
            }
            EntityKind::Delivery => {
                let d = self.get_mut::<Delivery>(id).ok_or("Delivery not found")?;
                if d.status != ShipStatus::Draft {
                    return Err("This delivery is closed".into());
                }
                let l = d.lines.iter_mut().find(|l| l.product_id == Some(pid)).ok_or_else(|| format!("{name} is not on this delivery"))?;
                l.quantity = r4(l.quantity + units / if l.unit_factor > 0.0 { l.unit_factor } else { 1.0 });
                let q = l.quantity;
                Ok(Outcome::new(format!("{name}: {q} to ship"), Some(kind), Some(id)))
            }
            EntityKind::Receipt => {
                let r = self.get_mut::<Receipt>(id).ok_or("Goods receipt not found")?;
                if r.status != ShipStatus::Draft {
                    return Err("This goods receipt is closed".into());
                }
                let l = r.lines.iter_mut().find(|l| l.product_id == Some(pid)).ok_or_else(|| format!("{name} is not on this goods receipt"))?;
                l.quantity = r4(l.quantity + units / if l.unit_factor > 0.0 { l.unit_factor } else { 1.0 });
                let q = l.quantity;
                Ok(Outcome::new(format!("{name}: {q} received"), Some(kind), Some(id)))
            }
            _ => Err("Scanning is for stock counts, deliveries and goods receipts".into()),
        }
    }

    // ───────────────────────── reports ─────────────────────────

    fn stocked_products(&self) -> Vec<&Product> {
        let mut v: Vec<&Product> = self.products.iter().filter(|p| p.kind != ProductKind::Service).collect();
        v.sort_by(|a, b| a.sku.cmp(&b.sku));
        v
    }

    /// Stock and its value on a date (end of the day), from the stock
    /// ledger at the cost of each move.
    pub fn valuation_at(&self, date: &str) -> Vec<ValuationRow> {
        let mut q: HashMap<Id, (money::Total, money::Total)> = HashMap::new();
        for m in self.stock_moves.iter().filter(|m| date.is_empty() || m.date.as_str() <= date) {
            if let Some(p) = m.product_id {
                let e = q.entry(p).or_default();
                e.0.push(m.quantity);
                e.1.push(m.quantity * m.unit_cost);
            }
        }
        self.stocked_products()
            .into_iter()
            .filter_map(|p| {
                let (qty, value) = q.remove(&p.id)?;
                let (qty, value) = (r4(qty.value()), round2(value.value()));
                (qty.abs() > EPS || value != 0.0).then(|| ValuationRow { product_id: p.id, sku: p.sku.clone(), name: p.name.clone(), unit: p.unit.clone(), quantity: qty, value })
            })
            .collect()
    }

    /// What came in and went out of each product between two dates (both included).
    pub fn movement_summary(&self, from: &str, to: &str) -> Vec<MovementRow> {
        let mut rows: HashMap<Id, MovementRow> = HashMap::new();
        for m in &self.stock_moves {
            let Some(p) = m.product_id else { continue };
            let r = rows.entry(p).or_default();
            if !from.is_empty() && m.date.as_str() < from {
                r.opening += m.quantity;
                continue;
            }
            if !to.is_empty() && m.date.as_str() > to {
                continue;
            }
            match m.kind {
                MoveKind::Receipt | MoveKind::Production | MoveKind::Return => r.received += m.quantity,
                MoveKind::Delivery | MoveKind::Consumption | MoveKind::VendorReturn => r.issued += m.quantity,
                MoveKind::Adjustment | MoveKind::Count => r.adjusted += m.quantity,
                MoveKind::Transfer | MoveKind::Revaluation => r.transferred += m.quantity,
            }
        }
        self.stocked_products()
            .into_iter()
            .filter_map(|p| {
                let r = rows.remove(&p.id)?;
                let closing = r4(r.opening + r.received + r.issued + r.adjusted + r.transferred);
                let moved = [r.received, r.issued, r.adjusted, r.transferred].iter().any(|x| x.abs() > EPS);
                (moved || closing.abs() > EPS).then(|| MovementRow {
                    product_id: p.id,
                    sku: p.sku.clone(),
                    name: p.name.clone(),
                    unit: p.unit.clone(),
                    opening: r4(r.opening),
                    received: r4(r.received),
                    issued: r4(r.issued),
                    adjusted: r4(r.adjusted),
                    transferred: r4(r.transferred),
                    closing,
                })
            })
            .collect()
    }

    /// How long the stock has been there: what is on hand is taken from the
    /// latest goods that came in (receipts, production, returns, counts and
    /// adjustments that added stock), first in first out.
    pub fn stock_aging(&self, today: &str) -> Vec<StockAgeRow> {
        let on_hand = self.on_hand_all();
        let mut incoming: HashMap<Id, Vec<&StockMove>> = HashMap::new();
        for m in self.stock_moves.iter().filter(|m| m.quantity > 0.0 && !matches!(m.kind, MoveKind::Transfer | MoveKind::Revaluation)) {
            if let Some(p) = m.product_id {
                incoming.entry(p).or_default().push(m);
            }
        }
        self.stocked_products()
            .into_iter()
            .filter_map(|p| {
                let qty = on_hand.get(&p.id).copied().unwrap_or(0.0);
                if qty <= EPS {
                    return None;
                }
                let mut left = qty;
                let mut buckets = [0.0; 4];
                let mut moves = incoming.remove(&p.id).unwrap_or_default();
                moves.sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));
                for m in moves {
                    if left <= EPS {
                        break;
                    }
                    let take = m.quantity.min(left);
                    left -= take;
                    let age = days_between(&m.date, today);
                    let i = match age {
                        ..=30 => 0,
                        31..=90 => 1,
                        91..=180 => 2,
                        _ => 3,
                    };
                    buckets[i] += take;
                }
                // Stock without a known arrival counts as the oldest.
                buckets[3] += left.max(0.0);
                Some(StockAgeRow {
                    product_id: p.id,
                    sku: p.sku.clone(),
                    name: p.name.clone(),
                    unit: p.unit.clone(),
                    quantity: qty,
                    value: round2(qty * p.cost_price),
                    buckets: buckets.map(r4),
                })
            })
            .collect()
    }
}

// ───────────────────────────── hooks ─────────────────────────────

fn doc_number(prefix: &str, id: Id, current: &mut String) {
    if current.trim().is_empty() {
        *current = format!("{prefix}-{id:05}");
    }
}

impl Hooks for StockCount {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        if self.date.trim().is_empty() {
            return Err("Date is required".into());
        }
        let wh = self.warehouse_id.ok_or("Warehouse is required")?;
        if db.get::<Warehouse>(wh).is_none() {
            return Err("The warehouse no longer exists".into());
        }
        let old = db.get::<StockCount>(self.id).filter(|_| self.id != 0);
        if let Some(o) = old {
            if o.warehouse_id != self.warehouse_id {
                return Err("The warehouse of a count cannot change: cancel it and start a new one".into());
            }
        } else if let Some(other) = db.stock_counts.iter().find(|c| c.status == CountStatus::Counting && c.warehouse_id == Some(wh)) {
            return Err(format!("{} is already counting this warehouse: finish or cancel it first", other.number));
        }
        if old.is_none() && self.lines.is_empty() {
            self.lines = db.count_snapshot(wh, &self.category, &self.bin);
        }
        self.lines.retain(|l| l.product_id.is_some());
        for l in self.lines.iter_mut() {
            l.lot = l.lot.trim().to_string();
            l.bin = l.bin.trim().to_string();
            if l.counted.is_some_and(|n| !n.is_finite() || n < 0.0) {
                return Err("Counted quantities cannot be negative".into());
            }
            let p = l.product_id.unwrap_or(0);
            if !db.is_stocked(l.product_id) {
                return Err(format!("{} is not kept in stock", db.title_of(EntityKind::Product, p)));
            }
            // The expected quantity is the snapshot, not what is typed.
            l.expected = match old.and_then(|o| o.lines.iter().find(|x| x.product_id == l.product_id && x.lot == l.lot && x.bin == l.bin)) {
                Some(x) => x.expected,
                None => db.qty_at(p, Some(wh), Some(&l.lot), Some(&l.bin)),
            };
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        doc_number("SC", id, &mut self.number)
    }
    fn locked(&self) -> bool {
        self.status != CountStatus::Counting
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.status = o.status;
                self.journal_id = o.journal_id;
            }
            None => {
                self.status = CountStatus::Counting;
                self.journal_id = None;
            }
        }
    }
}

impl Hooks for VendorPrice {
    fn title(&self) -> String {
        if self.vendor_sku.trim().is_empty() {
            format!("Vendor price #{}", self.id)
        } else {
            self.vendor_sku.clone()
        }
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        let v = self.vendor_id.ok_or("Vendor is required")?;
        let p = self.product_id.ok_or("Product is required")?;
        if db.get::<Vendor>(v).is_none() || db.get::<Product>(p).is_none() {
            return Err("The vendor or product no longer exists".into());
        }
        if !self.price.is_finite() || self.price < 0.0 {
            return Err("The price cannot be negative".into());
        }
        if !self.min_qty.is_finite() || self.min_qty < 0.0 {
            return Err("The minimum quantity cannot be negative".into());
        }
        self.unit = self.unit.trim().to_string();
        if db.unit_factor(p, &self.unit).is_none() {
            return Err(format!("The product has no unit '{}': add it under Other units on the product", self.unit));
        }
        Ok(())
    }
}

impl Database {
    /// Products: their other units must be named once, with a factor.
    pub(crate) fn check_product_units(&self, p: &mut Product) -> Result<(), String> {
        p.units.retain(|u| !u.unit.trim().is_empty());
        let mut seen: Vec<String> = vec![p.unit.trim().to_lowercase()];
        for u in p.units.iter_mut() {
            u.unit = u.unit.trim().to_string();
            u.barcode = u.barcode.trim().to_string();
            if !u.factor.is_finite() || u.factor <= 0.0 {
                return Err(format!("Unit {}: enter how many {} it holds (more than 0)", u.unit, p.unit));
            }
            let key = u.unit.to_lowercase();
            if seen.contains(&key) {
                return Err(format!("The unit {} is there twice", u.unit));
            }
            seen.push(key);
        }
        for (what, unit) in [("purchase", &p.purchase_unit), ("sales", &p.sales_unit)] {
            if !unit.trim().is_empty() && !seen.contains(&unit.trim().to_lowercase()) {
                return Err(format!("The {what} unit {} is not one of the product's units", unit.trim()));
            }
        }
        for (what, x) in [("Safety stock", p.safety_stock), ("Minimum order quantity", p.min_order_qty), ("Order multiple", p.order_multiple)] {
            if !x.is_finite() || x < 0.0 {
                return Err(format!("{what} cannot be negative"));
            }
        }
        // Lots and serial numbers start with the next receipt; stock without
        // them stays as it is.
        if let Some(old) = self.get::<Product>(p.id).filter(|_| p.id != 0) {
            if old.tracking != p.tracking && p.tracking == Tracking::Serial && self.on_hand(p.id, None).fract().abs() > EPS {
                return Err(format!("{} has part pieces in stock and cannot be tracked by serial number", p.name));
            }
        }
        Ok(())
    }
}
