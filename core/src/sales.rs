//! Order to cash: confirming, delivering and invoicing sales orders.

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::util::*;

impl Database {
    // ───────────────────────── sales ─────────────────────────

    pub(crate) fn confirm_so(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let so = self.get_mut::<SalesOrder>(id).ok_or("Sales order not found")?;
        if so.status != OrderStatus::Quotation {
            return Err("Only quotations can be confirmed".into());
        }
        if so.lines.is_empty() {
            return Err("Add at least one line before confirming".into());
        }
        let opp = so.opportunity_id;
        if let Some(o) = opp.and_then(|o| self.get::<Opportunity>(o)).filter(|o| o.stage == OppStage::ClosedLost) {
            return Err(format!("The opportunity '{}' is marked as lost. Reopen it before confirming this quote", o.name));
        }
        let so = self.get_mut::<SalesOrder>(id).ok_or("Sales order not found")?;
        so.status = OrderStatus::Confirmed;
        let number = so.number.clone();
        let won = self.win_from_quote(ctx, id);
        let msg = match won {
            Some(name) => format!("{number} confirmed — opportunity '{name}' is won"),
            None => format!("{number} confirmed"),
        };
        Ok(Outcome::new(msg, Some(EntityKind::SalesOrder), Some(id)))
    }

    /// Aggregated stockable quantities of a set of lines.
    pub(crate) fn stock_needs(&self, lines: &[DocLine]) -> Vec<(Id, f64)> {
        let mut need: Vec<(Id, f64)> = Vec::new();
        for l in lines {
            let Some(pid) = l.product_id else { continue };
            let stockable = self.get::<Product>(pid).map(|p| p.kind != ProductKind::Service).unwrap_or(false);
            if !stockable {
                continue;
            }
            match need.iter_mut().find(|(p, _)| *p == pid) {
                Some(entry) => entry.1 += l.quantity,
                None => need.push((pid, l.quantity)),
            }
        }
        need
    }

    pub(crate) fn ensure_stock(&self, need: &[(Id, f64)], wh: Id) -> Result<(), String> {
        for (pid, qty) in need {
            let on = self.on_hand(*pid, Some(wh));
            if on + 1e-6 < *qty {
                let name = self.get::<Product>(*pid).map(|p| p.name.clone()).unwrap_or_default();
                let whn = self.title_of(EntityKind::Warehouse, wh);
                return Err(format!("Not enough {name} in {whn}: need {qty}, have {on}"));
            }
        }
        Ok(())
    }

    pub(crate) fn deliver_so(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let so = self.get::<SalesOrder>(id).cloned().ok_or("Sales order not found")?;
        if so.status != OrderStatus::Confirmed {
            return Err("Confirm the order before delivering it".into());
        }
        let wh = so
            .warehouse_id
            .or_else(|| self.warehouses.first().map(|w| w.id))
            .ok_or("Create a warehouse first")?;
        let need = self.stock_needs(&so.lines);
        self.ensure_stock(&need, wh)?;
        let mut cogs = 0.0;
        for (pid, qty) in need {
            let cost = self.get::<Product>(pid).map(|p| p.cost_price).unwrap_or(0.0);
            cogs += cost * qty;
            self.add(StockMove {
                date: ctx.today.clone(),
                product_id: Some(pid),
                warehouse_id: Some(wh),
                quantity: -qty,
                unit_cost: cost,
                kind: MoveKind::Delivery,
                reference: so.number.clone(),
                ..Default::default()
            });
        }
        let lines = vec![(self.acct("5000")?, cogs, 0.0), (self.acct("1200")?, 0.0, cogs)];
        self.post_je(&ctx.today, &format!("Cost of goods sold {}", so.number), "Sales", &so.number, lines)?;
        if let Some(o) = self.get_mut::<SalesOrder>(id) {
            o.status = OrderStatus::Delivered;
        }
        Ok(Outcome::new(format!("{} delivered", so.number), Some(EntityKind::SalesOrder), Some(id)))
    }

    pub(crate) fn invoice_so(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let so = self.get::<SalesOrder>(id).cloned().ok_or("Sales order not found")?;
        match so.status {
            OrderStatus::Delivered => {}
            OrderStatus::Confirmed if self.stock_needs(&so.lines).is_empty() => {}
            OrderStatus::Confirmed => return Err("Deliver the goods before invoicing".into()),
            _ => return Err("This order cannot be invoiced".into()),
        }
        let inv = Invoice {
            customer_id: so.customer_id,
            sales_order_id: Some(id),
            date: ctx.today.clone(),
            lines: so.lines.clone(),
            notes: format!("Sales order {}", so.number),
            ..Default::default()
        };
        let inv_id = self.insert(inv)?;
        self.post_invoice(inv_id)?;
        if let Some(o) = self.get_mut::<SalesOrder>(id) {
            o.status = OrderStatus::Invoiced;
            o.invoice_id = Some(inv_id);
        }
        let number = self.get::<Invoice>(inv_id).map(|i| i.number.clone()).unwrap_or_default();
        Ok(Outcome::new(format!("Invoice {number} created and posted"), Some(EntityKind::Invoice), Some(inv_id)))
    }
}
