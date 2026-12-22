//! Purchasing (ordering; receipts and bills are in [`crate::logistics`]), manufacturing (work orders) and
//! stock transfers between warehouses.

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::SumExact;
use crate::records::Hooks;
use crate::stock::{serials, QUARANTINE_BIN};

impl Database {
    // ───────────────────────── purchasing ─────────────────────────

    pub(crate) fn order_po(&mut self, id: Id) -> Result<Outcome, String> {
        // In another currency its goods are received at the rate fixed now.
        let (currency, entered, date) = self.get::<PurchaseOrder>(id).map(|p| (p.currency.clone(), p.exchange_rate, p.date.clone())).ok_or("Purchase order not found")?;
        let rate = if self.is_foreign(&currency) { self.posting_rate(&currency, entered, &date, "purchase order")? } else { 0.0 };
        let po = self.get_mut::<PurchaseOrder>(id).ok_or("Purchase order not found")?;
        if po.status != PoStatus::Draft {
            return Err("Only drafts can be ordered".into());
        }
        if po.lines.is_empty() {
            return Err("Add at least one line first".into());
        }
        po.exchange_rate = rate;
        po.status = PoStatus::Ordered;
        Ok(Outcome::new(format!("{} sent to vendor", po.number), Some(EntityKind::PurchaseOrder), Some(id)))
    }

    /// Moving average: `quantity` of a product has just come into stock (its
    /// move is already written) at `unit_cost`; blend that into the cost of
    /// what was there before.
    pub(crate) fn average_in(&mut self, product: Id, quantity: f64, unit_cost: f64) {
        let before = (self.on_hand(product, None) - quantity).max(0.0);
        if let Some(p) = self.get_mut::<Product>(product) {
            let cost = (before * p.cost_price + quantity * unit_cost) / (before + quantity);
            // Fine enough that quantity × cost stays within a cent of account
            // 1200, also for many pieces at a fraction of a cent.
            p.cost_price = (cost * 1e8).round() / 1e8;
        }
    }

    // Receiving and billing purchase orders: see `crate::logistics`.

    // ───────────────────────── manufacturing ─────────────────────────

    pub(crate) fn start_wo(&mut self, id: Id) -> Result<Outcome, String> {
        let w = self.get_mut::<WorkOrder>(id).ok_or("Work order not found")?;
        if w.status != WoStatus::Planned {
            return Err("Only planned work orders can be started".into());
        }
        w.status = WoStatus::InProgress;
        Ok(Outcome::new(format!("{} started", w.number), Some(EntityKind::WorkOrder), Some(id)))
    }

    pub(crate) fn complete_wo(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let wo = self.get::<WorkOrder>(id).cloned().ok_or("Work order not found")?;
        if !matches!(wo.status, WoStatus::Planned | WoStatus::InProgress) {
            return Err("This work order is closed".into());
        }
        let bom = wo.bom_id.and_then(|b| self.get::<Bom>(b)).cloned().ok_or("Bill of materials not found")?;
        let finished = bom.product_id.ok_or("The BOM has no finished product")?;
        // The value of the components would leave the stock and go nowhere.
        if self.get::<Product>(finished).is_some_and(|p| p.kind == ProductKind::Service) {
            return Err(format!("{} is a service and cannot be produced into stock", self.title_of(EntityKind::Product, finished)));
        }
        let wh = self.warehouse_or_first(wo.warehouse_id)?;
        let factor = wo.quantity / bom.quantity.max(0.0001);
        // Added up per product: a component may be on several lines. Services
        // (labour, for example) are not kept in stock, so there is nothing to
        // consume. Their cost is left out of the product's cost as well:
        // production only moves value within account 1200, and adding to it
        // would need a posting against wherever the service was booked.
        let parts: Vec<DocLine> = bom
            .components
            .iter()
            .map(|c| DocLine { product_id: c.product_id, quantity: c.quantity * factor, ..Default::default() })
            .collect();
        let need = self.stock_needs(&parts);
        self.ensure_stock(&need, wh)?;
        let mut total_cost = 0.0;
        for (pid, qty) in need {
            let cost = self.get::<Product>(pid).map(|p| p.cost_price).unwrap_or(0.0);
            total_cost += cost * qty;
            self.add(StockMove {
                date: ctx.today.clone(),
                product_id: Some(pid),
                warehouse_id: Some(wh),
                quantity: -qty,
                unit_cost: cost,
                kind: MoveKind::Consumption,
                reference: wo.number.clone(),
                ..Default::default()
            });
        }
        let unit_cost = total_cost / wo.quantity;
        self.add(StockMove {
            date: ctx.today.clone(),
            product_id: Some(finished),
            warehouse_id: Some(wh),
            quantity: wo.quantity,
            unit_cost,
            kind: MoveKind::Production,
            reference: wo.number.clone(),
            ..Default::default()
        });
        self.average_in(finished, wo.quantity, unit_cost);
        if let Some(w) = self.get_mut::<WorkOrder>(id) {
            w.status = WoStatus::Done;
        }
        let name = self.title_of(EntityKind::Product, finished);
        Ok(Outcome::new(format!("{} done: {} × {name} produced", wo.number, wo.quantity), Some(EntityKind::WorkOrder), Some(id)))
    }
}

// ───────────────────────── stock transfers ─────────────────────────

impl Hooks for Transfer {
    fn title(&self) -> String {
        self.number.clone()
    }
    fn check(&mut self, db: &Database) -> Result<(), String> {
        if self.date.trim().is_empty() {
            return Err("Date is required".into());
        }
        let from = self.from_warehouse_id.ok_or("From warehouse is required")?;
        let to = self.to_warehouse_id.ok_or("To warehouse is required")?;
        if from == to {
            return Err("The goods have to go to another warehouse".into());
        }
        self.lines.retain(|l| l.product_id.is_some());
        if self.lines.is_empty() {
            return Err("Add at least one product".into());
        }
        for l in self.lines.iter_mut() {
            for text in [&mut l.lot, &mut l.from_bin, &mut l.to_bin] {
                *text = text.trim().to_string();
            }
        }
        for l in &self.lines {
            if l.quantity <= 0.0 {
                return Err("Quantities must be greater than zero".into());
            }
            let product = l.product_id.and_then(|p| db.get::<Product>(p)).ok_or("Unknown product")?;
            if product.kind == ProductKind::Service {
                return Err(format!("{} is a service and is not kept in stock", product.name));
            }
            if [&l.from_bin, &l.to_bin].iter().any(|b| b.eq_ignore_ascii_case(QUARANTINE_BIN)) {
                return Err("Goods in quarantine are not transferred: they leave it when their inspection passes".into());
            }
            if l.from_bin.chars().count() > 60 || l.to_bin.chars().count() > 60 {
                return Err("A bin name has 60 characters at most".into());
            }
            match product.tracking {
                Tracking::None if !l.lot.is_empty() => return Err(format!("{} is not tracked by lot or serial number", product.name)),
                Tracking::Serial if !l.lot.is_empty() && (serials(&l.lot).len() as f64 - l.quantity).abs() > 1e-9 => {
                    return Err(format!("{}: one serial number per piece", product.name));
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn assign_number(&mut self, id: Id) {
        if self.number.trim().is_empty() {
            self.number = format!("TR-{id:05}");
        }
    }
    fn locked(&self) -> bool {
        self.status != TransferStatus::Draft
    }
    fn guard(&mut self, old: Option<&Self>) {
        match old {
            Some(o) => {
                self.number = o.number.clone();
                self.status = o.status;
                self.shipped_on = o.shipped_on.clone();
                self.received_on = o.received_on.clone();
                self.reverses_id = o.reverses_id;
                self.reversed_by_id = o.reversed_by_id;
            }
            None => {
                self.status = TransferStatus::Draft;
                self.shipped_on.clear();
                self.received_on.clear();
                self.reverses_id = None;
                self.reversed_by_id = None;
            }
        }
    }
}

/// What a transfer moves: a product, its lot (one serial number a piece),
/// the bin in the source and the bin in the destination warehouse.
type TransferKey = (Id, String, String, String);

/// The quantity of each product, lot and pair of bins on a transfer, lines
/// of the same added up; serial numbers one by one.
fn transfer_quantities(db: &Database, t: &Transfer) -> Vec<(TransferKey, f64)> {
    let mut q: Vec<(TransferKey, f64)> = Vec::new();
    for l in &t.lines {
        let Some(p) = l.product_id else { continue };
        let serial = db.get::<Product>(p).is_some_and(|x| x.tracking == Tracking::Serial);
        let list = serials(&l.lot);
        let pieces: Vec<(String, f64)> = if serial && list.len() > 1 { list.into_iter().map(|s| (s, 1.0)).collect() } else { vec![(l.lot.trim().to_string(), l.quantity)] };
        for (lot, quantity) in pieces {
            let key = (p, lot, l.from_bin.trim().to_string(), l.to_bin.trim().to_string());
            match q.iter_mut().find(|(k, _)| *k == key) {
                Some(entry) => entry.1 += quantity,
                None => q.push((key, quantity)),
            }
        }
    }
    q
}

impl Database {
    /// Goods of a product that left one warehouse and have not arrived in
    /// the other yet (two-step transfers). Their moves have no warehouse.
    pub fn in_transit(&self, product_id: Id) -> f64 {
        let q: f64 = self
            .stock_moves
            .iter()
            .filter(|m| m.product_id == Some(product_id) && m.warehouse_id.is_none())
            .map(|m| m.quantity)
            .sum_exact();
        (q * 10_000.0).round() / 10_000.0
    }

    /// Stock of a product in a warehouse, or in transit (`None`).
    fn stock_at(&self, product_id: Id, at: Option<Id>) -> f64 {
        match at {
            Some(w) => self.on_hand(product_id, Some(w)),
            None => self.in_transit(product_id),
        }
    }

    /// The name of a warehouse, or "transit".
    fn place_name(&self, at: Option<Id>) -> String {
        match at {
            Some(w) => self.title_of(EntityKind::Warehouse, w),
            None => "transit".into(),
        }
    }

    /// Stock of a product in a warehouse or in transit (`None`), of a lot
    /// and in a bin. Lines without a lot and bin take from the whole place.
    fn transfer_stock(&self, product_id: Id, at: Option<Id>, lot: &str, bin: &str) -> f64 {
        if lot.is_empty() && bin.is_empty() {
            return self.stock_at(product_id, at);
        }
        match at {
            Some(_) => self.qty_at(product_id, at, Some(lot), Some(bin)),
            None => {
                let q: f64 = self.stock_moves.iter().filter(|m| m.product_id == Some(product_id) && m.warehouse_id.is_none() && m.lot == lot).map(|m| m.quantity).sum_exact();
                (q * 10_000.0).round() / 10_000.0
            }
        }
    }

    /// Move the goods of a transfer from `from` to `to` (`None`: in transit)
    /// at the average cost: one move out and one in per product, lot and
    /// bin, under the transfer's number. In the source warehouse the goods
    /// leave (or come back into) the line's source bin, in the destination
    /// they go into its destination bin; in transit there are no bins.
    /// Nothing is posted: the value stays in account 1200, and the average
    /// cost does not change. Refused, with nothing written, if a product is
    /// short where it leaves.
    fn move_transfer_goods(&mut self, ctx: &Ctx, t: &Transfer, from: Option<Id>, to: Option<Id>) -> Result<(), String> {
        for w in [from, to].into_iter().flatten() {
            if self.get::<Warehouse>(w).is_none() {
                return Err("A warehouse of this transfer no longer exists".into());
            }
        }
        let source = t.from_warehouse_id;
        let bin_at = |at: Option<Id>, from_bin: &str, to_bin: &str| -> String {
            match at {
                None => String::new(),
                Some(_) if at == source => from_bin.to_string(),
                Some(_) => to_bin.to_string(),
            }
        };
        let quantities = transfer_quantities(self, t);
        // What leaves each place, lines of the same place added up.
        let mut leaving: Vec<((Id, String, String), f64)> = Vec::new();
        for ((pid, lot, from_bin, to_bin), qty) in &quantities {
            let key = (*pid, lot.clone(), bin_at(from, from_bin, to_bin));
            match leaving.iter_mut().find(|(k, _)| *k == key) {
                Some(entry) => entry.1 += *qty,
                None => leaving.push((key, *qty)),
            }
        }
        for ((pid, lot, bin), qty) in &leaving {
            let product = self.get::<Product>(*pid).ok_or("A product of this transfer no longer exists")?;
            if product.kind == ProductKind::Service {
                return Err(format!("{} is a service and is not kept in stock", product.name));
            }
            let have = self.transfer_stock(*pid, from, lot, bin);
            if have + 1e-6 < *qty {
                let lot = if lot.is_empty() { String::new() } else { format!(", lot {lot}") };
                let bin = if bin.is_empty() { String::new() } else { format!(", bin {bin}") };
                return Err(format!("Not enough {}{lot} in {}{bin}: need {qty}, have {have} {}", product.name, self.place_name(from), product.unit));
            }
        }
        for ((pid, lot, from_bin, to_bin), qty) in quantities {
            let cost = self.get::<Product>(pid).map_or(0.0, |p| p.cost_price);
            let expiry_date = self.lot_expiry(pid, &lot);
            for (warehouse_id, quantity) in [(from, -qty), (to, qty)] {
                self.add(StockMove {
                    date: ctx.today.clone(),
                    product_id: Some(pid),
                    warehouse_id,
                    quantity,
                    unit_cost: cost,
                    kind: MoveKind::Transfer,
                    reference: t.number.clone(),
                    lot: lot.clone(),
                    expiry_date: expiry_date.clone(),
                    bin: bin_at(warehouse_id, &from_bin, &to_bin),
                    ..Default::default()
                });
            }
        }
        Ok(())
    }

    /// Two-step transfers: the goods leave the source warehouse and are in
    /// transit until they are received.
    pub(crate) fn ship_transfer(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let t = self.get::<Transfer>(id).cloned().ok_or("Transfer not found")?;
        if t.status != TransferStatus::Draft {
            return Err("Only draft transfers can be shipped".into());
        }
        if !self.settings.transfers_in_transit {
            return Err("Transfers are done in one step here: complete it instead. An administrator can switch to shipping and receiving in Company settings".into());
        }
        self.move_transfer_goods(ctx, &t, t.from_warehouse_id, None)?;
        if let Some(x) = self.get_mut::<Transfer>(id) {
            x.status = TransferStatus::InTransit;
            x.shipped_on = ctx.today.clone();
        }
        Ok(Outcome::new(format!("{} shipped: the goods are in transit", t.number), Some(EntityKind::Transfer), Some(id)))
    }

    /// Move the goods of a draft at once (one-step transfers), or receive
    /// those in transit.
    pub(crate) fn complete_transfer(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let t = self.get::<Transfer>(id).cloned().ok_or("Transfer not found")?;
        let shipped_on = match t.status {
            TransferStatus::Draft if self.settings.transfers_in_transit => {
                return Err("Ship the goods first, and receive them when they arrive".into());
            }
            TransferStatus::Draft => {
                self.move_transfer_goods(ctx, &t, t.from_warehouse_id, t.to_warehouse_id)?;
                ctx.today.clone()
            }
            TransferStatus::InTransit => {
                self.move_transfer_goods(ctx, &t, None, t.to_warehouse_id)?;
                t.shipped_on.clone()
            }
            TransferStatus::Done | TransferStatus::Cancelled => return Err("This transfer is closed".into()),
        };
        if let Some(x) = self.get_mut::<Transfer>(id) {
            x.status = TransferStatus::Done;
            x.shipped_on = shipped_on;
            x.received_on = ctx.today.clone();
        }
        let to = self.place_name(t.to_warehouse_id);
        Ok(Outcome::new(format!("{} done: the goods are in {to}", t.number), Some(EntityKind::Transfer), Some(id)))
    }

    /// Take a transfer back. One that is done: a counter-transfer from the
    /// destination back to the source, completed at once. One in transit:
    /// the goods go back into the source warehouse and it is cancelled.
    pub(crate) fn reverse_transfer(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let t = self.get::<Transfer>(id).cloned().ok_or("Transfer not found")?;
        match t.status {
            TransferStatus::Draft => Err("A draft has moved nothing yet: change or delete it instead".into()),
            TransferStatus::Cancelled => Err("This transfer was taken back already".into()),
            TransferStatus::InTransit => {
                self.move_transfer_goods(ctx, &t, None, t.from_warehouse_id)?;
                if let Some(x) = self.get_mut::<Transfer>(id) {
                    x.status = TransferStatus::Cancelled;
                }
                let from = self.place_name(t.from_warehouse_id);
                Ok(Outcome::new(format!("{} taken back: the goods are in {from} again", t.number), Some(EntityKind::Transfer), Some(id)))
            }
            TransferStatus::Done => {
                if let Some(by) = t.reversed_by_id {
                    let number = self.title_of(EntityKind::Transfer, by);
                    return Err(format!("{} was reversed already by {number}", t.number));
                }
                let counter = Transfer {
                    date: ctx.today.clone(),
                    from_warehouse_id: t.to_warehouse_id,
                    to_warehouse_id: t.from_warehouse_id,
                    // Back from the bins the goods went into, to those they came from.
                    lines: t.lines.iter().map(|l| TransferLine { from_bin: l.to_bin.clone(), to_bin: l.from_bin.clone(), ..l.clone() }).collect(),
                    notes: format!("Reverses {}", t.number),
                    ..Default::default()
                };
                let cid = self.insert(counter)?;
                let c = self.get::<Transfer>(cid).cloned().ok_or("Transfer not found")?;
                self.move_transfer_goods(ctx, &c, c.from_warehouse_id, c.to_warehouse_id)?;
                if let Some(x) = self.get_mut::<Transfer>(cid) {
                    x.status = TransferStatus::Done;
                    x.shipped_on = ctx.today.clone();
                    x.received_on = ctx.today.clone();
                    x.reverses_id = Some(id);
                }
                if let Some(x) = self.get_mut::<Transfer>(id) {
                    x.reversed_by_id = Some(cid);
                }
                Ok(Outcome::new(format!("{} reversed by {}: the goods are back", t.number, c.number), Some(EntityKind::Transfer), Some(cid)))
            }
        }
    }
}
