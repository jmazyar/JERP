//! Order to cash: confirming, delivering and invoicing sales orders.

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::{self, SumExact};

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
        let credit = self.check_credit(ctx, id)?;
        let so = self.get_mut::<SalesOrder>(id).ok_or("Sales order not found")?;
        so.status = OrderStatus::Confirmed;
        let number = so.number.clone();
        let won = self.win_from_quote(ctx, id);
        let msg = match won {
            Some(name) => format!("{number} confirmed — opportunity '{name}' is won"),
            None => format!("{number} confirmed"),
        };
        Ok(Outcome::new(msg + &credit, Some(EntityKind::SalesOrder), Some(id)))
    }

    /// What a customer owes or will owe, with tax: open invoices and confirmed
    /// orders not invoiced yet, less credit notes not used or refunded.
    pub fn credit_used(&self, customer: Id) -> f64 {
        let orders = self
            .sales_orders
            .iter()
            .filter(|o| o.customer_id == Some(customer) && matches!(o.status, OrderStatus::Confirmed | OrderStatus::Delivered))
            .map(|o| totals(&o.lines).2)
            .sum_exact();
        let credits = self
            .return_orders
            .iter()
            .filter(|r| r.customer_id == Some(customer) && r.status == ReturnStatus::Credited)
            .map(|r| (r.customer_credit - r.refunded).max(0.0))
            .sum_exact();
        money::sum([self.partner_balance(true, customer), orders, -credits])
    }

    /// How far confirming this quotation would take the customer over the
    /// credit limit, in words. `None`: it does not, or there is no limit.
    fn over_credit(&self, order: Id) -> Option<String> {
        let so = self.get::<SalesOrder>(order).filter(|o| o.status == OrderStatus::Quotation)?;
        let c = self.get::<Customer>(so.customer_id?).filter(|c| c.credit_limit > 0.0)?;
        let after = money::add(self.credit_used(c.id), totals(&so.lines).2);
        let cur = &self.settings.currency;
        (money::cents(after) > money::cents(c.credit_limit))
            .then(|| format!("{} would owe {cur} {after:.2}, over the credit limit of {cur} {:.2}", c.name, c.credit_limit))
    }

    /// What to know about the customer's credit before confirming a quotation.
    pub fn credit_note(&self, order: Id) -> Option<String> {
        let over = self.over_credit(order)?;
        Some(match self.settings.credit_rule {
            CreditRule::Warn => format!("{over}."),
            CreditRule::Approve => format!("{over}. Only managers and finance can confirm this order."),
            CreditRule::Block => format!("{over}. This order cannot be confirmed until the customer pays or the limit is raised."),
        })
    }

    /// Apply the company's credit rule to a quotation about to be confirmed.
    /// Returns a note for the message and the audit log.
    fn check_credit(&self, ctx: &Ctx, order: Id) -> Result<String, String> {
        let Some(over) = self.over_credit(order) else { return Ok(String::new()) };
        let finance = || self.user_by_name(&ctx.user).is_some_and(|u| u.role.can(Module::Finance));
        match self.settings.credit_rule {
            CreditRule::Block => Err(format!("{over}. The customer has to pay first, or finance has to raise the limit")),
            CreditRule::Approve if !finance() => Err(format!("{over}. A manager or finance has to confirm this order")),
            _ => Ok(format!(" · {over}")),
        }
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
