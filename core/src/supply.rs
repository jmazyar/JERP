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
                    let on = self.on_hand(p.id, None).max(0.0);
                    let new_cost = (on * p.cost_price + l.quantity * unit_cost) / (on + l.quantity);
                    if let Some(pm) = self.get_mut::<Product>(p.id) {
                        pm.cost_price = (new_cost * 10_000.0).round() / 10_000.0;
                    }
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
        let wh = wo
            .warehouse_id
            .or_else(|| self.warehouses.first().map(|w| w.id))
            .ok_or("Create a warehouse first")?;
        let factor = wo.quantity / bom.quantity.max(0.0001);
        let need: Vec<(Id, f64)> = bom
            .components
            .iter()
            .filter_map(|c| c.product_id.map(|p| (p, c.quantity * factor)))
            .collect();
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
        let on = self.on_hand(finished, None).max(0.0);
        if let Some(p) = self.get_mut::<Product>(finished) {
            let new_cost = (on * p.cost_price + wo.quantity * unit_cost) / (on + wo.quantity);
            p.cost_price = (new_cost * 10_000.0).round() / 10_000.0;
        }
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
        if let Some(w) = self.get_mut::<WorkOrder>(id) {
            w.status = WoStatus::Done;
        }
        let name = self.title_of(EntityKind::Product, finished);
        Ok(Outcome::new(format!("{} done: {} × {name} produced", wo.number, wo.quantity), Some(EntityKind::WorkOrder), Some(id)))
    }
}
