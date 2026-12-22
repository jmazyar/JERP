//! Warehouse mode for handheld scanners and phones: what a scanned code
//! stands for ([`Database::scan`]) and the commands of the flows on the
//! floor ([`WarehouseAction`], inside [`crate::db::Command::Warehouse`]):
//! receiving a purchase order line by line, putting goods away, picking
//! confirmed orders into draft deliveries, packing, shipping, transfers,
//! counting a bin and inspecting customer returns.
//!
//! Every action is checked here, and the documents it writes pass the same
//! rules as everywhere else (over-receipt tolerance, stock in the bin, no
//! moves while a warehouse is counted …).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::picking::{check_packages, Package, PickedLine};
use crate::records::Hooks;
use crate::stock::{r4, serials, EPS, QUARANTINE_BIN};
use crate::util::canonical_date;

/// What is expected next, so that a code that could be two things is read
/// as the expected one first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScanWant {
    #[default]
    Any,
    Document,
    Product,
    Lot,
    Bin,
}

/// Where a scan happens: what is expected, in which warehouse, of which
/// product (for its lots).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanContext {
    pub want: ScanWant,
    pub warehouse_id: Option<Id>,
    pub product_id: Option<Id>,
}

/// What a scanned code stands for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "hit")]
pub enum ScanHit {
    /// A product, by its barcode, SKU or the barcode of a package unit: one
    /// scan counts `per_scan` stock units.
    Product { id: Id, per_scan: f64 },
    /// A lot or serial number of a product.
    Lot { product_id: Id, lot: String, serial: bool },
    /// A bin of a warehouse (one goods were booked into, or quarantine).
    Bin { warehouse_id: Id, bin: String },
    /// A document by its number: a purchase order, goods receipt, sales
    /// order, delivery, transfer, customer return or stock count.
    Document { kind: EntityKind, id: Id },
    /// Nothing has this code.
    Unknown,
}

/// What happens to the goods of a customer return on inspection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReturnDisposition {
    /// Back into stock (into the bin scanned, if any).
    #[default]
    Restock,
    /// Into quarantine, to decide later.
    Quarantine,
    /// Not taken back into stock.
    Scrap,
}

/// The commands of warehouse mode (inside [`crate::db::Command::Warehouse`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum WarehouseAction {
    /// Start receiving a purchase order: its draft goods receipt, or a new
    /// one with nothing received yet.
    StartReceipt { purchase_order_id: Id },
    /// A scanned product on a draft goods receipt: `quantity` scans of it,
    /// with its lot (or serial numbers), expiry date and bin.
    ReceiveScan {
        receipt_id: Id,
        #[serde(default)]
        code: String,
        quantity: f64,
        #[serde(default)]
        lot: String,
        #[serde(default)]
        expiry_date: String,
        #[serde(default)]
        bin: String,
    },
    /// Move goods from one bin to another in a warehouse.
    PutAway {
        warehouse_id: Id,
        product_id: Id,
        #[serde(default)]
        lot: String,
        #[serde(default)]
        from_bin: String,
        #[serde(default)]
        to_bin: String,
        quantity: f64,
    },
    /// What was picked for confirmed sales orders: a draft delivery of
    /// exactly that for each order (replacing the lines of one being prepared).
    Pick {
        warehouse_id: Id,
        #[serde(default)]
        picks: Vec<PickedLine>,
    },
    /// The packages of a draft delivery.
    Pack {
        delivery_id: Id,
        #[serde(default)]
        packages: Vec<Package>,
    },
    /// Ship a draft delivery, with its carrier and tracking number.
    Ship {
        delivery_id: Id,
        #[serde(default)]
        carrier: String,
        #[serde(default)]
        tracking_number: String,
    },
    /// Move products to another warehouse: at once, or on their way when
    /// transfers are shipped and received (company settings).
    Transfer {
        from_warehouse_id: Id,
        to_warehouse_id: Id,
        #[serde(default)]
        lines: Vec<TransferLine>,
    },
    /// Start counting a bin (cycle count), or the whole warehouse (no bin).
    StartCount {
        warehouse_id: Id,
        #[serde(default)]
        bin: String,
    },
    /// What was counted of a scanned product (in scanned units: a box's
    /// barcode counts boxes), with its lot and bin.
    CountItem {
        count_id: Id,
        #[serde(default)]
        code: String,
        #[serde(default)]
        lot: String,
        #[serde(default)]
        bin: String,
        quantity: f64,
    },
    /// Post a count; with `missing_are_zero` what was not scanned is counted as none.
    FinishCount {
        count_id: Id,
        #[serde(default)]
        missing_are_zero: bool,
    },
    /// Receive the goods of a customer return after inspecting them.
    InspectReturn {
        return_id: Id,
        #[serde(default)]
        disposition: ReturnDisposition,
        #[serde(default)]
        bin: String,
    },
    /// Returned goods in quarantine: back into stock (to a bin) or scrapped.
    ReleaseReturn {
        return_id: Id,
        restock: bool,
        #[serde(default)]
        bin: String,
    },
}

impl WarehouseAction {
    pub fn label(&self) -> String {
        use WarehouseAction as W;
        match self {
            W::StartReceipt { .. } => "Start receiving",
            W::ReceiveScan { .. } => "Receive scanned goods",
            W::PutAway { .. } => "Put away",
            W::Pick { .. } => "Pick orders",
            W::Pack { .. } => "Pack delivery",
            W::Ship { .. } => "Ship delivery",
            W::Transfer { .. } => "Transfer goods",
            W::StartCount { .. } => "Start counting",
            W::CountItem { .. } => "Count item",
            W::FinishCount { .. } => "Post stock count",
            W::InspectReturn { .. } => "Inspect return",
            W::ReleaseReturn { .. } => "Release returned goods",
        }
        .into()
    }

    /// The record it works on (see [`crate::db::Command::target`]).
    pub fn target(&self) -> Option<(EntityKind, Id)> {
        use WarehouseAction as W;
        match self {
            W::StartReceipt { purchase_order_id } => Some((EntityKind::PurchaseOrder, *purchase_order_id)),
            W::ReceiveScan { receipt_id, .. } => Some((EntityKind::Receipt, *receipt_id)),
            W::Pack { delivery_id, .. } | W::Ship { delivery_id, .. } => Some((EntityKind::Delivery, *delivery_id)),
            W::CountItem { count_id, .. } | W::FinishCount { count_id, .. } => Some((EntityKind::StockCount, *count_id)),
            W::InspectReturn { return_id, .. } | W::ReleaseReturn { return_id, .. } => Some((EntityKind::ReturnOrder, *return_id)),
            W::PutAway { .. } | W::Pick { .. } | W::Transfer { .. } | W::StartCount { .. } => None,
        }
    }

    /// The module whose permission is needed: receiving is purchasing,
    /// the rest inventory (returns too: the warehouse takes the goods
    /// back; their credit note stays with sales).
    pub fn module(&self) -> Module {
        match self {
            WarehouseAction::StartReceipt { .. } | WarehouseAction::ReceiveScan { .. } => Module::Purchasing,
            _ => Module::Inventory,
        }
    }

    /// Whether it moves stock or changes what will (and so needs a request
    /// id on a server: twice would count twice).
    pub fn moves_stock(&self) -> bool {
        !matches!(self, WarehouseAction::StartReceipt { .. } | WarehouseAction::StartCount { .. } | WarehouseAction::Pack { .. })
    }
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn is_quarantine(bin: &str) -> bool {
    same(bin, QUARANTINE_BIN)
}

/// A scanned quantity: above 0 (or 0 when `zero` is allowed) and sensible.
fn check_quantity(q: f64, zero: bool) -> Result<(), String> {
    if !q.is_finite() || q < 0.0 || (q == 0.0 && !zero) || q > 1e9 {
        return Err("Enter a quantity above 0".into());
    }
    Ok(())
}

/// A bin as typed or scanned: trimmed, and not too long.
fn bin_text(bin: &str) -> Result<String, String> {
    let b = bin.trim();
    if b.chars().count() > 60 {
        return Err("A bin name has 60 characters at most".into());
    }
    Ok(b.to_string())
}

impl Database {
    // ───────────────────────── what a code stands for ─────────────────────────

    /// The document with this number.
    pub fn document_by_number(&self, number: &str) -> Option<(EntityKind, Id)> {
        fn by_number<'a, I: Iterator<Item = (Id, &'a str)>>(n: &str, mut list: I) -> Option<Id> {
            list.find(|(_, x)| same(x, n)).map(|(id, _)| id)
        }
        let n = number.trim();
        if n.is_empty() {
            return None;
        }
        use EntityKind as K;
        let found = [
            (K::Receipt, by_number(n, self.receipts.iter().map(|r| (r.id, r.number.as_str())))),
            (K::PurchaseOrder, by_number(n, self.purchase_orders.iter().map(|r| (r.id, r.number.as_str())))),
            (K::Delivery, by_number(n, self.deliveries.iter().map(|r| (r.id, r.number.as_str())))),
            (K::SalesOrder, by_number(n, self.sales_orders.iter().map(|r| (r.id, r.number.as_str())))),
            (K::Transfer, by_number(n, self.transfers.iter().map(|r| (r.id, r.number.as_str())))),
            (K::ReturnOrder, by_number(n, self.return_orders.iter().map(|r| (r.id, r.number.as_str())))),
            (K::StockCount, by_number(n, self.stock_counts.iter().map(|r| (r.id, r.number.as_str())))),
        ];
        found.into_iter().find_map(|(kind, id)| id.map(|id| (kind, id)))
    }

    /// A lot or serial number (of `product`, if given), preferring one in
    /// `warehouse`: the product and the lot as booked.
    fn lot_by_code(&self, code: &str, product: Option<Id>, warehouse: Option<Id>) -> Option<(Id, String)> {
        let matches = |m: &&StockMove| !m.lot.is_empty() && same(&m.lot, code) && m.product_id.is_some() && product.is_none_or(|p| m.product_id == Some(p));
        let here = self.stock_moves.iter().rev().filter(matches).find(|m| warehouse.is_none_or(|w| m.warehouse_id == Some(w)));
        let m = here.or_else(|| self.stock_moves.iter().rev().find(matches))?;
        Some((m.product_id?, m.lot.clone()))
    }

    /// A bin by its name, in `warehouse` (else in any warehouse).
    fn bin_by_code(&self, code: &str, warehouse: Option<Id>) -> Option<(Id, String)> {
        let code = code.trim();
        if code.is_empty() {
            return None;
        }
        if is_quarantine(code) {
            let w = warehouse.or_else(|| self.warehouses.first().map(|w| w.id))?;
            return Some((w, QUARANTINE_BIN.to_string()));
        }
        let m = self.stock_moves.iter().filter(|m| m.warehouse_id.is_some() && same(&m.bin, code)).find(|m| warehouse.is_none_or(|w| m.warehouse_id == Some(w)))?;
        Some((m.warehouse_id?, m.bin.clone()))
    }

    /// What a scanned code stands for: a document number, a product's
    /// barcode or SKU (or a package unit's barcode), a lot or serial number,
    /// or a bin, in this order, except that what the context expects is
    /// tried first. Lots and bins are looked for in the context's warehouse
    /// first; lots of the context's product only.
    pub fn scan(&self, code: &str, ctx: &ScanContext) -> ScanHit {
        let code = code.trim();
        if code.is_empty() {
            return ScanHit::Unknown;
        }
        let try_one = |want: ScanWant| -> Option<ScanHit> {
            match want {
                ScanWant::Document => self.document_by_number(code).map(|(kind, id)| ScanHit::Document { kind, id }),
                ScanWant::Product => self.product_by_code(code).map(|(id, per_scan)| ScanHit::Product { id, per_scan }),
                ScanWant::Lot => self.lot_by_code(code, ctx.product_id, ctx.warehouse_id).map(|(product_id, lot)| {
                    let serial = self.get::<Product>(product_id).is_some_and(|p| p.tracking == Tracking::Serial);
                    ScanHit::Lot { product_id, lot, serial }
                }),
                ScanWant::Bin => self.bin_by_code(code, ctx.warehouse_id).map(|(warehouse_id, bin)| ScanHit::Bin { warehouse_id, bin }),
                ScanWant::Any => None,
            }
        };
        let order = [ScanWant::Document, ScanWant::Product, ScanWant::Lot, ScanWant::Bin];
        std::iter::once(ctx.want).chain(order).find_map(try_one).unwrap_or(ScanHit::Unknown)
    }

    // ───────────────────────── barcodes ─────────────────────────

    /// A product's barcodes (its own and its package units') are its own:
    /// no other product has them as a barcode or SKU, and they differ from each other.
    pub(crate) fn check_barcodes(&self, p: &mut Product) -> Result<(), String> {
        p.barcode = p.barcode.trim().to_string();
        let mine: Vec<&str> = std::iter::once(p.barcode.as_str()).chain(p.units.iter().map(|u| u.barcode.as_str())).filter(|b| !b.is_empty()).collect();
        // Codes the product already had are left alone, so data that held a
        // clash before this check existed can still be saved and fixed.
        let stored = self.products.iter().find(|o| o.id == p.id);
        let had = |b: &str| stored.is_some_and(|o| same(&o.barcode, b) || o.units.iter().any(|u| same(&u.barcode, b)));
        for (i, b) in mine.iter().enumerate() {
            if had(b) {
                continue;
            }
            if mine[..i].iter().any(|x| same(x, b)) {
                return Err(format!("The barcode {b} is there twice"));
            }
            if same(b, &p.sku) && i > 0 {
                return Err(format!("The barcode {b} of a unit is the product's SKU"));
            }
            let other = self.products.iter().filter(|o| o.id != p.id).find(|o| same(&o.barcode, b) || same(&o.sku, b) || o.units.iter().any(|u| !u.barcode.is_empty() && same(&u.barcode, b)));
            if let Some(o) = other {
                return Err(format!("The barcode {b} is already used by {} {}", o.sku, o.name));
            }
        }
        Ok(())
    }

    // ───────────────────────── the commands ─────────────────────────

    /// Carry out a command of warehouse mode.
    pub(crate) fn apply_warehouse(&mut self, ctx: &Ctx, action: WarehouseAction) -> Result<Outcome, String> {
        use WarehouseAction as W;
        match action {
            W::StartReceipt { purchase_order_id } => self.start_receipt(ctx, purchase_order_id),
            W::ReceiveScan { receipt_id, code, quantity, lot, expiry_date, bin } => self.receive_scan(receipt_id, &code, quantity, &lot, &expiry_date, &bin),
            W::PutAway { warehouse_id, product_id, lot, from_bin, to_bin, quantity } => self.put_away(ctx, warehouse_id, product_id, &lot, &from_bin, &to_bin, quantity),
            W::Pick { warehouse_id, picks } => self.pick(ctx, warehouse_id, &picks),
            W::Pack { delivery_id, packages } => self.pack(delivery_id, packages),
            W::Ship { delivery_id, carrier, tracking_number } => self.ship_scanned(delivery_id, &carrier, &tracking_number),
            W::Transfer { from_warehouse_id, to_warehouse_id, lines } => self.transfer_now(ctx, from_warehouse_id, to_warehouse_id, lines),
            W::StartCount { warehouse_id, bin } => self.start_count(ctx, warehouse_id, &bin),
            W::CountItem { count_id, code, lot, bin, quantity } => self.count_item(count_id, &code, &lot, &bin, quantity),
            W::FinishCount { count_id, missing_are_zero } => self.finish_count(ctx, count_id, missing_are_zero),
            W::InspectReturn { return_id, disposition, bin } => self.inspect_return(ctx, return_id, disposition, &bin),
            W::ReleaseReturn { return_id, restock, bin } => self.release_return(ctx, return_id, restock, &bin),
        }
    }

    fn start_receipt(&mut self, ctx: &Ctx, po_id: Id) -> Result<Outcome, String> {
        let po = self.get::<PurchaseOrder>(po_id).cloned().ok_or("Purchase order not found")?;
        if let Some(r) = self.receipts.iter().find(|r| r.purchase_order_id == Some(po_id) && r.status == ShipStatus::Draft && !r.is_return()) {
            return Ok(Outcome::new(format!("{}: continue receiving {}", r.number, po.number), Some(EntityKind::Receipt), Some(r.id)));
        }
        let id = self.create_receipt(ctx, po_id)?;
        // Scanning counts the goods that arrive: none have yet. (Services
        // are not scanned: they stay as ordered.)
        let stocked: Vec<bool> = self.get::<Receipt>(id).map(|r| r.lines.iter().map(|l| self.is_stocked(l.product_id)).collect()).unwrap_or_default();
        let r = self.get_mut::<Receipt>(id).ok_or("Goods receipt not found")?;
        for (l, goods) in r.lines.iter_mut().zip(stocked) {
            if goods {
                l.quantity = 0.0;
            }
        }
        let n = r.number.clone();
        Ok(Outcome::new(format!("{n}: receiving {}, scan the goods", po.number), Some(EntityKind::Receipt), Some(id)))
    }

    /// Add scanned goods to a draft goods receipt, on the first line of the
    /// order that can still take them (within the over-receipt tolerance).
    fn receive_scan(&mut self, id: Id, code: &str, quantity: f64, lot: &str, expiry: &str, bin: &str) -> Result<Outcome, String> {
        check_quantity(quantity, false)?;
        let r = self.get::<Receipt>(id).cloned().ok_or("Goods receipt not found")?;
        if r.status != ShipStatus::Draft || r.is_return() {
            return Err(format!("{} is not a goods receipt being prepared", r.number));
        }
        let po = r.purchase_order_id.and_then(|o| self.get::<PurchaseOrder>(o)).cloned().ok_or("The purchase order of this receipt no longer exists")?;
        let (pid, per_scan) = self.product_by_code(code).ok_or_else(|| format!("No product has the barcode or SKU '{}'", code.trim()))?;
        let product = self.get::<Product>(pid).cloned().ok_or("Product not found")?;
        let units = r4(quantity * per_scan);
        let (lot, bin) = (lot.trim().to_string(), bin_text(bin)?);
        if is_quarantine(&bin) {
            return Err("Goods go into quarantine by the company settings, not by a bin".into());
        }
        let expiry = match expiry.trim() {
            "" => String::new(),
            e => canonical_date(e).ok_or_else(|| format!("'{e}' is not a valid expiry date"))?,
        };
        let pieces = serials(&lot);
        match product.tracking {
            Tracking::None if !lot.is_empty() => return Err(format!("{} is not tracked by lot or serial number", product.name)),
            Tracking::Lot if lot.is_empty() => return Err(format!("{}: scan or enter the lot (batch) number", product.name)),
            Tracking::Serial => {
                if (pieces.len() as f64 - units).abs() > EPS {
                    return Err(format!("{}: one serial number per piece ({} pieces, {} serial numbers)", product.name, units, pieces.len()));
                }
                for s in &pieces {
                    if self.qty_at(pid, None, Some(s), None) > EPS {
                        return Err(format!("Serial number {s} of {} is already in stock", product.name));
                    }
                    let on_receipt = r.lines.iter().filter(|l| l.product_id == Some(pid)).any(|l| serials(&l.lot).iter().any(|x| same(x, s)));
                    if on_receipt {
                        return Err(format!("Serial number {s} of {} was scanned already", product.name));
                    }
                }
            }
            _ => {}
        }
        // The order line that can still take them.
        let progress = self.po_progress(&po);
        let tol = self.settings.stock.over_receipt_pct.max(0.0);
        let mut over = None;
        let mut chosen = None;
        for (i, ol) in po.lines.iter().enumerate().filter(|(_, l)| l.product_id == Some(pid)) {
            let f = ol.factor();
            let add = units / f;
            let on_receipt: f64 = r.lines.iter().filter(|l| l.order_line == Some(i as u32)).map(|l| l.quantity).sum();
            let p = progress.get(i).copied().unwrap_or_default();
            let total = p.done + on_receipt + add;
            if total <= p.ordered * (1.0 + tol / 100.0) + EPS {
                chosen = Some((i, r4(add), r4(total), p.ordered));
                break;
            }
            if over.is_none() {
                over = Some((i, r4(total), p.ordered));
            }
        }
        let Some((i, add, total, ordered)) = chosen else {
            return Err(match over {
                Some((i, total, ordered)) => {
                    let allowed = if tol > 0.0 { format!(" (and {tol}% more allowed)") } else { String::new() };
                    format!("{}: {total} would be received on line {}, but {ordered} were ordered{allowed}", product.name, i + 1)
                }
                None => format!("{} is not on {}", product.name, po.number),
            });
        };
        let ol = &po.lines[i];
        let mut lines = r.lines.clone();
        let fits = |l: &ShipLine| l.order_line == Some(i as u32) && l.bin == bin && (product.tracking != Tracking::Lot || l.lot == lot);
        let at = lines.iter().position(fits).or_else(|| lines.iter().position(|l| l.order_line == Some(i as u32) && l.quantity <= EPS));
        match at {
            Some(k) => {
                let l = &mut lines[k];
                l.quantity = r4(l.quantity + add);
                l.bin = bin.clone();
                match product.tracking {
                    Tracking::Lot => l.lot = lot.clone(),
                    Tracking::Serial if l.lot.trim().is_empty() => l.lot = pieces.join(", "),
                    Tracking::Serial => l.lot = format!("{}, {}", l.lot.trim(), pieces.join(", ")),
                    Tracking::None => l.lot.clear(),
                }
                if !expiry.is_empty() {
                    l.expiry_date = expiry.clone();
                }
            }
            None => lines.push(ShipLine {
                order_line: Some(i as u32),
                product_id: Some(pid),
                description: ol.description.clone(),
                quantity: add,
                unit: ol.unit.clone(),
                unit_factor: ol.unit_factor,
                lot: if product.tracking == Tracking::Serial { pieces.join(", ") } else { lot.clone() },
                expiry_date: expiry.clone(),
                bin: bin.clone(),
                ..Default::default()
            }),
        }
        let mut updated = Receipt { lines, ..r };
        updated.check(self)?;
        let number = updated.number.clone();
        if let Some(x) = self.get_mut::<Receipt>(id) {
            *x = updated;
        }
        let unit = if ol.unit.is_empty() { product.unit.clone() } else { ol.unit.clone() };
        Ok(Outcome::new(format!("{}: {total} of {ordered} {unit} received on {number}", product.name), Some(EntityKind::Receipt), Some(id)))
    }

    /// Move goods from one bin to another (never into or out of quarantine:
    /// goods leave it when their inspection passes).
    #[allow(clippy::too_many_arguments)]
    fn put_away(&mut self, ctx: &Ctx, wh: Id, pid: Id, lot: &str, from: &str, to: &str, quantity: f64) -> Result<Outcome, String> {
        check_quantity(quantity, false)?;
        if self.get::<Warehouse>(wh).is_none() {
            return Err("Warehouse not found".into());
        }
        let product = self.get::<Product>(pid).cloned().ok_or("Product not found")?;
        if product.kind == ProductKind::Service {
            return Err(format!("{} is a service and is not kept in stock", product.name));
        }
        let (from, to, lot) = (bin_text(from)?, bin_text(to)?, lot.trim().to_string());
        if is_quarantine(&from) || is_quarantine(&to) {
            return Err("Goods leave quarantine when their inspection passes, and go there only when received".into());
        }
        if from == to {
            return Err(format!("{} is in {} already", product.name, if to.is_empty() { "no bin" } else { to.as_str() }));
        }
        let pieces: Vec<(String, f64)> = match product.tracking {
            Tracking::Serial => {
                let list = serials(&lot);
                if (list.len() as f64 - quantity).abs() > EPS {
                    return Err(format!("{}: scan one serial number per piece", product.name));
                }
                list.into_iter().map(|s| (s, 1.0)).collect()
            }
            _ => vec![(lot.clone(), quantity)],
        };
        let whn = self.title_of(EntityKind::Warehouse, wh);
        for (l, q) in &pieces {
            let have = self.qty_at(pid, Some(wh), Some(l), Some(&from));
            if have + EPS < *q {
                let lot = if l.is_empty() { String::new() } else { format!(", lot {l}") };
                let bin = if from.is_empty() { "without a bin".to_string() } else { format!("in bin {from}") };
                return Err(format!("Not enough {}{lot} {bin} of {whn}: {have} there, {q} to move", product.name));
            }
        }
        for (l, q) in pieces {
            let expiry_date = self.lot_expiry(pid, &l);
            for (bin, quantity) in [(from.clone(), -q), (to.clone(), q)] {
                self.add(StockMove {
                    date: ctx.today.clone(),
                    product_id: Some(pid),
                    warehouse_id: Some(wh),
                    quantity,
                    unit_cost: product.cost_price,
                    kind: MoveKind::Transfer,
                    reference: "Put away".into(),
                    lot: l.clone(),
                    expiry_date: expiry_date.clone(),
                    bin,
                    ..Default::default()
                });
            }
        }
        let place = |b: &str| if b.is_empty() { "no bin".to_string() } else { b.to_string() };
        Ok(Outcome::new(format!("{} {} {} moved from {} to {}", r4(quantity), product.unit, product.name, place(&from), place(&to)), Some(EntityKind::Product), Some(pid)))
    }

    /// Draft deliveries of what was picked, one per order.
    fn pick(&mut self, ctx: &Ctx, wh: Id, picks: &[PickedLine]) -> Result<Outcome, String> {
        if self.get::<Warehouse>(wh).is_none() {
            return Err("Warehouse not found".into());
        }
        let picks: Vec<&PickedLine> = picks.iter().filter(|p| p.quantity > 0.0).collect();
        if picks.is_empty() {
            return Err("Nothing was picked".into());
        }
        if picks.len() > 5000 {
            return Err("Too many picked lines at once".into());
        }
        let first = self.warehouses.first().map(|w| w.id);
        let tol = self.settings.stock.over_delivery_pct.max(0.0);
        // Every place is taken from once, whichever orders it was for.
        let mut from: BTreeMap<(Id, String, String), f64> = BTreeMap::new();
        let mut by_order: BTreeMap<Id, Vec<&PickedLine>> = BTreeMap::new();
        for &p in &picks {
            check_quantity(p.quantity, false)?;
            let product = self.get::<Product>(p.product_id).ok_or("A picked product no longer exists")?;
            let (lot, bin) = (p.lot.trim(), p.bin.trim());
            if is_quarantine(bin) {
                return Err(format!("{} in quarantine cannot be shipped until its inspection passes", product.name));
            }
            if product.tracking != Tracking::None && lot.is_empty() {
                return Err(format!("{}: scan the lot or serial number picked", product.name));
            }
            if product.tracking == Tracking::Serial && (p.quantity - 1.0).abs() > EPS {
                return Err(format!("{}: pick serial numbers one by one", product.name));
            }
            *from.entry((p.product_id, lot.to_string(), bin.to_string())).or_default() += p.quantity;
            by_order.entry(p.sales_order_id).or_default().push(p);
        }
        let whn = self.title_of(EntityKind::Warehouse, wh);
        for ((pid, lot, bin), q) in &from {
            let have = self.qty_at(*pid, Some(wh), Some(lot), Some(bin));
            if have + EPS < *q {
                let name = self.title_of(EntityKind::Product, *pid);
                let bin = if bin.is_empty() { "without a bin".to_string() } else { format!("in bin {bin}") };
                return Err(format!("Not enough {name} {bin} of {whn}: {have} there, {} picked", r4(*q)));
            }
        }
        let mut done = Vec::new();
        let mut first_id = None;
        for (so_id, list) in by_order {
            let so = self.get::<SalesOrder>(so_id).cloned().ok_or("Sales order not found")?;
            if so.status != OrderStatus::Confirmed || so.back_order_closed {
                return Err(format!("{} is not waiting for delivery", so.number));
            }
            if so.warehouse_id.or(first) != Some(wh) {
                return Err(format!("{} ships from another warehouse", so.number));
            }
            let progress = self.so_progress(&so);
            // Order line, bin and lot (serial numbers of a bin together) → stock units.
            let mut lines: BTreeMap<(u32, String, String), (f64, Vec<String>)> = BTreeMap::new();
            let mut per_line: BTreeMap<u32, f64> = BTreeMap::new();
            for p in list {
                let i = p.order_line as usize;
                let ol = so.lines.get(i).filter(|l| l.product_id == Some(p.product_id)).ok_or_else(|| format!("A picked line is not on {}", so.number))?;
                let serial = self.get::<Product>(p.product_id).is_some_and(|x| x.tracking == Tracking::Serial);
                let key_lot = if serial { String::new() } else { p.lot.trim().to_string() };
                let e = lines.entry((p.order_line, p.bin.trim().to_string(), key_lot)).or_default();
                e.0 += p.quantity;
                if serial {
                    e.1.push(p.lot.trim().to_string());
                }
                *per_line.entry(p.order_line).or_default() += p.quantity / ol.factor();
            }
            for (i, q) in &per_line {
                let p = progress.get(*i as usize).copied().unwrap_or_default();
                if p.done + q > p.ordered * (1.0 + tol / 100.0) + EPS {
                    return Err(format!("{} line {}: {} would be delivered, but {} were ordered", so.number, i + 1, r4(p.done + q), p.ordered));
                }
            }
            let ship: Vec<ShipLine> = lines
                .into_iter()
                .map(|((i, bin, lot), (q, list))| {
                    let ol = &so.lines[i as usize];
                    let pid = ol.product_id.unwrap_or_default();
                    let lot = if list.is_empty() { lot } else { list.join(", ") };
                    ShipLine {
                        order_line: Some(i),
                        product_id: ol.product_id,
                        description: ol.description.clone(),
                        quantity: r4(q / ol.factor()),
                        unit: ol.unit.clone(),
                        unit_factor: ol.unit_factor,
                        expiry_date: if list.is_empty() { self.lot_expiry(pid, &lot) } else { String::new() },
                        lot,
                        bin,
                        ..Default::default()
                    }
                })
                .collect();
            let draft = self.deliveries.iter().find(|d| d.sales_order_id == Some(so_id) && d.status == ShipStatus::Draft).map(|d| d.id);
            let did = match draft {
                Some(d) => d,
                None => self.create_delivery(ctx, so_id)?,
            };
            let mut d = self.get::<Delivery>(did).cloned().ok_or("Delivery not found")?;
            d.lines = ship;
            d.warehouse_id = Some(wh);
            d.packages.clear();
            d.check(self)?;
            done.push(d.number.clone());
            if first_id.is_none() {
                first_id = Some(did);
            }
            if let Some(x) = self.get_mut::<Delivery>(did) {
                *x = d;
            }
        }
        Ok(Outcome::new(format!("Picked: {} ready to pack and ship", done.join(", ")), Some(EntityKind::Delivery), first_id))
    }

    /// Store the packages of a draft delivery (lines without a quantity go).
    fn pack(&mut self, id: Id, packages: Vec<Package>) -> Result<Outcome, String> {
        let mut d = self.get::<Delivery>(id).cloned().ok_or("Delivery not found")?;
        if d.status != ShipStatus::Draft {
            return Err(format!("{} has been shipped already", d.number));
        }
        if !d.packages.is_empty() || !packages.is_empty() {
            // The packages name lines by their place: drop empty lines first.
            let keep: Vec<bool> = d.lines.iter().map(|l| l.quantity > EPS).collect();
            if keep.iter().any(|k| !k) {
                if packages.iter().flat_map(|p| &p.contents).any(|c| !keep.get(c.line as usize).copied().unwrap_or(false)) {
                    return Err("A package holds a line with nothing to ship".into());
                }
                let mut new_index = Vec::with_capacity(keep.len());
                let mut n = 0u32;
                for k in &keep {
                    new_index.push(n);
                    if *k {
                        n += 1;
                    }
                }
                d.lines.retain(|l| l.quantity > EPS);
                d.packages = packages
                    .into_iter()
                    .map(|mut p| {
                        for c in p.contents.iter_mut() {
                            c.line = new_index[c.line as usize];
                        }
                        p
                    })
                    .collect();
            } else {
                d.packages = packages;
            }
        }
        check_packages(&d.lines, &d.packages)?;
        let n = d.packages.len();
        let weight = r4(d.packages.iter().map(|p| p.weight).sum::<f64>());
        let number = d.number.clone();
        if let Some(x) = self.get_mut::<Delivery>(id) {
            *x = d;
        }
        let what = match n {
            0 => "no packages".to_string(),
            1 => format!("1 package, {weight} kg"),
            _ => format!("{n} packages, {weight} kg"),
        };
        Ok(Outcome::new(format!("{number}: {what}"), Some(EntityKind::Delivery), Some(id)))
    }

    /// Ship a draft delivery with its carrier and tracking number.
    fn ship_scanned(&mut self, id: Id, carrier: &str, tracking: &str) -> Result<Outcome, String> {
        let (carrier, tracking) = (carrier.trim(), tracking.trim());
        if carrier.chars().count() > 100 || tracking.chars().count() > 100 {
            return Err("Carrier and tracking number have 100 characters at most".into());
        }
        let d = self.get_mut::<Delivery>(id).ok_or("Delivery not found")?;
        if d.status != ShipStatus::Draft {
            return Err(format!("{} has been shipped already", d.number));
        }
        if !carrier.is_empty() {
            d.carrier = carrier.to_string();
        }
        if !tracking.is_empty() {
            d.tracking_number = tracking.to_string();
        }
        self.ship_delivery(id)
    }

    /// A transfer of the scanned goods, done at once (or shipped, when
    /// transfers are shipped and received). Like putting away, each line
    /// names its lot (or serial numbers) and the bins it leaves and goes into.
    fn transfer_now(&mut self, ctx: &Ctx, from: Id, to: Id, lines: Vec<TransferLine>) -> Result<Outcome, String> {
        if from == to {
            return Err("Choose another warehouse to move the goods to".into());
        }
        let lines: Vec<TransferLine> = lines.into_iter().filter(|l| l.product_id.is_some() && l.quantity > 0.0).collect();
        if lines.is_empty() {
            return Err("Scan the goods to move first".into());
        }
        for l in &lines {
            check_quantity(l.quantity, false)?;
            bin_text(&l.from_bin)?;
            bin_text(&l.to_bin)?;
            let product = l.product_id.and_then(|p| self.get::<Product>(p)).ok_or("A scanned product no longer exists")?;
            if product.tracking != Tracking::None && l.lot.trim().is_empty() {
                return Err(format!("{}: scan the lot or serial number to move", product.name));
            }
        }
        let id = self.insert(Transfer { date: ctx.today.clone(), from_warehouse_id: Some(from), to_warehouse_id: Some(to), lines, notes: "Warehouse mode".into(), ..Default::default() })?;
        if self.settings.transfers_in_transit {
            self.ship_transfer(ctx, id)
        } else {
            self.complete_transfer(ctx, id)
        }
    }

    /// The count of a bin being counted, or a new one.
    fn start_count(&mut self, ctx: &Ctx, wh: Id, bin: &str) -> Result<Outcome, String> {
        let bin = bin_text(bin)?;
        if let Some(c) = self.stock_counts.iter().find(|c| c.status == CountStatus::Counting && c.warehouse_id == Some(wh)) {
            if same(&c.bin, &bin) {
                return Ok(Outcome::new(format!("{}: continue counting", c.number), Some(EntityKind::StockCount), Some(c.id)));
            }
        }
        let id = self.insert(StockCount { date: ctx.today.clone(), warehouse_id: Some(wh), bin, notes: "Warehouse mode".into(), ..Default::default() })?;
        let n = self.title_of(EntityKind::StockCount, id);
        Ok(Outcome::new(format!("{n}: counting started, scan the goods"), Some(EntityKind::StockCount), Some(id)))
    }

    /// Set what was counted of a scanned product (lot and bin).
    fn count_item(&mut self, id: Id, code: &str, lot: &str, bin: &str, quantity: f64) -> Result<Outcome, String> {
        check_quantity(quantity, true)?;
        let c = self.get::<StockCount>(id).cloned().ok_or("Stock count not found")?;
        if c.status != CountStatus::Counting {
            return Err("This count is closed".into());
        }
        let wh = c.warehouse_id.ok_or("The count has no warehouse")?;
        let (pid, per_scan) = self.product_by_code(code).ok_or_else(|| format!("No product has the barcode or SKU '{}'", code.trim()))?;
        let product = self.get::<Product>(pid).cloned().ok_or("Product not found")?;
        if product.kind == ProductKind::Service {
            return Err(format!("{} is a service and is not counted", product.name));
        }
        let mut bin = bin_text(bin)?;
        if !c.bin.is_empty() {
            if !bin.is_empty() && !same(&bin, &c.bin) {
                return Err(format!("{} counts bin {} only", c.number, c.bin));
            }
            bin = c.bin.clone();
        }
        let mut lot = lot.trim().to_string();
        if product.tracking != Tracking::None && lot.is_empty() {
            // The only lot expected here is the one counted.
            let mut lots = c.lines.iter().filter(|l| l.product_id == Some(pid) && same(&l.bin, &bin)).map(|l| l.lot.clone());
            match (lots.next(), lots.next()) {
                (Some(l), None) if product.tracking == Tracking::Lot => lot = l,
                _ => return Err(format!("{}: scan the lot or serial number too", product.name)),
            }
        }
        let counted = r4(quantity * per_scan);
        if product.tracking == Tracking::Serial && counted > 1.0 + EPS {
            return Err(format!("Serial number {lot} of {} can be there once at most", product.name));
        }
        let expected = self.qty_at(pid, Some(wh), Some(&lot), Some(&bin));
        let x = self.get_mut::<StockCount>(id).ok_or("Stock count not found")?;
        match x.lines.iter_mut().find(|l| l.product_id == Some(pid) && same(&l.lot, &lot) && same(&l.bin, &bin)) {
            Some(l) => l.counted = Some(counted),
            None => x.lines.push(CountLine { product_id: Some(pid), lot: lot.clone(), bin: bin.clone(), expected, counted: Some(counted) }),
        }
        let at = if bin.is_empty() { String::new() } else { format!(" in {bin}") };
        Ok(Outcome::new(format!("{}: {counted} {} counted{at}", product.name, product.unit), Some(EntityKind::StockCount), Some(id)))
    }

    fn finish_count(&mut self, ctx: &Ctx, id: Id, missing_are_zero: bool) -> Result<Outcome, String> {
        if missing_are_zero {
            let c = self.get_mut::<StockCount>(id).ok_or("Stock count not found")?;
            if c.status == CountStatus::Counting {
                for l in c.lines.iter_mut().filter(|l| l.counted.is_none()) {
                    l.counted = Some(0.0);
                }
            }
        }
        self.post_count(ctx, id)
    }

    /// Receive a customer return as inspected: into stock (a bin), into
    /// quarantine, or scrapped.
    fn inspect_return(&mut self, ctx: &Ctx, id: Id, disposition: ReturnDisposition, bin: &str) -> Result<Outcome, String> {
        let bin = bin_text(bin)?;
        if is_quarantine(&bin) {
            return Err("Choose Quarantine to put the goods there".into());
        }
        let r = self.get_mut::<ReturnOrder>(id).ok_or("Return not found")?;
        if r.status != ReturnStatus::Draft {
            return Err("This return has already been received".into());
        }
        r.restock = disposition != ReturnDisposition::Scrap;
        let number = r.number.clone();
        let last = self.stock_moves.last().map_or(0, |m| m.id);
        let mut out = self.receive_return(ctx, id)?;
        let to = match disposition {
            ReturnDisposition::Quarantine => QUARANTINE_BIN.to_string(),
            _ => bin,
        };
        if !to.is_empty() {
            let new: Vec<Id> = self.stock_moves.iter().filter(|m| m.id > last && m.kind == MoveKind::Return && m.reference == number).map(|m| m.id).collect();
            for m in &new {
                if let Some(x) = self.get_mut::<StockMove>(*m) {
                    x.bin = to.clone();
                }
            }
            if !new.is_empty() {
                out.message.push_str(&if disposition == ReturnDisposition::Quarantine { " · in quarantine".to_string() } else { format!(" · in bin {to}") });
            }
        }
        Ok(out)
    }

    /// Returned goods waiting in quarantine: into a bin, or scrapped (at
    /// their cost, against inventory adjustments).
    fn release_return(&mut self, ctx: &Ctx, id: Id, restock: bool, bin: &str) -> Result<Outcome, String> {
        let r = self.get::<ReturnOrder>(id).cloned().ok_or("Return not found")?;
        if !matches!(r.status, ReturnStatus::Received | ReturnStatus::Credited) {
            return Err(format!("{} has not been received", r.number));
        }
        let bin = bin_text(bin)?;
        if is_quarantine(&bin) {
            return Err("Choose the bin the goods go to".into());
        }
        // What this return put into quarantine and is still there.
        let mut held: BTreeMap<(Id, Id), f64> = BTreeMap::new();
        for m in self.stock_moves.iter().filter(|m| m.reference == r.number && m.bin == QUARANTINE_BIN && m.lot.is_empty()) {
            if let (Some(p), Some(w)) = (m.product_id, m.warehouse_id) {
                *held.entry((p, w)).or_default() += m.quantity;
            }
        }
        let mut value = 0.0;
        let mut moved = 0.0;
        for ((pid, wh), q) in held {
            let q = r4(q.min(self.qty_at(pid, Some(wh), Some(""), Some(QUARANTINE_BIN))));
            if q <= EPS {
                continue;
            }
            let cost = self.get::<Product>(pid).map_or(0.0, |p| p.cost_price);
            moved += q;
            let moves: Vec<(String, f64, MoveKind)> = if restock {
                vec![(QUARANTINE_BIN.to_string(), -q, MoveKind::Transfer), (bin.clone(), q, MoveKind::Transfer)]
            } else {
                value += q * cost;
                vec![(QUARANTINE_BIN.to_string(), -q, MoveKind::Adjustment)]
            };
            for (b, quantity, kind) in moves {
                self.add(StockMove { date: ctx.today.clone(), product_id: Some(pid), warehouse_id: Some(wh), quantity, unit_cost: cost, kind, reference: r.number.clone(), bin: b, ..Default::default() });
            }
        }
        if moved <= EPS {
            return Err(format!("Nothing of {} waits in quarantine", r.number));
        }
        if !restock {
            let value = crate::util::round2(value);
            let lines = vec![(self.acct("5100")?, value, 0.0), (self.acct("1200")?, 0.0, value)];
            self.post_je(&ctx.today, &format!("Returned goods scrapped {}", r.number), "Inventory", &r.number, lines)?;
        }
        let how = match (restock, bin.is_empty()) {
            (false, _) => "scrapped".to_string(),
            (true, true) => "back in stock".to_string(),
            (true, false) => format!("back in stock, bin {bin}"),
        };
        Ok(Outcome::new(format!("{}: {} released from quarantine, {how}", r.number, r4(moved)), Some(EntityKind::ReturnOrder), Some(id)))
    }
}
