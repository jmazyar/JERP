//! Purchasing (order, receive, bill) and manufacturing (work orders).

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money;

impl Database {
    // ───────────────────────── purchasing ─────────────────────────

    pub(crate) fn order_po(&mut self, id: Id) -> Result<Outcome, String> {
        let po = self.get_mut::<PurchaseOrder>(id).ok_or("Purchase order not found")?;
        if po.status != PoStatus::Draft {
            return Err("Only drafts can be ordered".into());
        }
        if po.lines.is_empty() {
            return Err("Add at least one line first".into());
        }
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

    pub(crate) fn receive_po(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let po = self.get::<PurchaseOrder>(id).cloned().ok_or("Purchase order not found")?;
        if po.status != PoStatus::Ordered {
            return Err("Send the order to the vendor before receiving goods".into());
        }
        let wh = po
            .warehouse_id
            .or_else(|| self.warehouses.first().map(|w| w.id))
            .ok_or("Create a warehouse first")?;
        let (mut stock_value, mut other) = (0.0, 0.0);
        for l in &po.lines {
            let sub = l.subtotal();
            let product = l.product_id.and_then(|p| self.get::<Product>(p)).cloned();
            match product {
                Some(p) if p.kind != ProductKind::Service && l.quantity > 0.0 => {
                    let unit_cost = sub / l.quantity;
                    self.add(StockMove {
                        date: ctx.today.clone(),
                        product_id: Some(p.id),
                        warehouse_id: Some(wh),
                        quantity: l.quantity,
                        unit_cost,
                        kind: MoveKind::Receipt,
                        reference: po.number.clone(),
                        ..Default::default()
                    });
                    self.average_in(p.id, l.quantity, unit_cost);
                    stock_value = money::add(stock_value, sub);
                }
                _ => other = money::add(other, sub),
            }
        }
        let lines = vec![
            (self.acct("1200")?, stock_value, 0.0),
            (self.acct("6900")?, other, 0.0),
            (self.acct("2050")?, 0.0, stock_value + other),
        ];
        self.post_je(&ctx.today, &format!("Goods receipt {}", po.number), "Purchasing", &po.number, lines)?;
        if let Some(p) = self.get_mut::<PurchaseOrder>(id) {
            p.status = PoStatus::Received;
        }
        Ok(Outcome::new(format!("Goods for {} received into stock", po.number), Some(EntityKind::PurchaseOrder), Some(id)))
    }

    pub(crate) fn bill_po(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let po = self.get::<PurchaseOrder>(id).cloned().ok_or("Purchase order not found")?;
        if po.status != PoStatus::Received {
            return Err("Receive the goods before billing".into());
        }
        let bill = Bill {
            vendor_id: po.vendor_id,
            purchase_order_id: Some(id),
            date: ctx.today.clone(),
            lines: po.lines.clone(),
            notes: format!("Purchase order {}", po.number),
            ..Default::default()
        };
        let bill_id = self.insert(bill)?;
        self.post_bill(bill_id)?;
        if let Some(p) = self.get_mut::<PurchaseOrder>(id) {
            p.status = PoStatus::Billed;
            p.bill_id = Some(bill_id);
        }
        let number = self.get::<Bill>(bill_id).map(|b| b.number.clone()).unwrap_or_default();
        Ok(Outcome::new(format!("Vendor bill {number} created and posted"), Some(EntityKind::Bill), Some(bill_id)))
    }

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
        let wh = wo
            .warehouse_id
            .or_else(|| self.warehouses.first().map(|w| w.id))
            .ok_or("Create a warehouse first")?;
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
