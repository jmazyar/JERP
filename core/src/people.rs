//! People: time off and expense claims. Payroll is in `payroll`.

use crate::auth::first_approval;
use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money;

impl Database {
    // ───────────────────────── people ─────────────────────────

    pub(crate) fn decide_leave(&mut self, ctx: &Ctx, id: Id, approve: bool) -> Result<Outcome, String> {
        let req = self.get::<LeaveRequest>(id).cloned().ok_or("Leave request not found")?;
        if req.status != Approval::Pending {
            return Err("This request has already been decided".into());
        }
        let emp = req.employee_id.and_then(|e| self.get::<Employee>(e)).cloned().ok_or("Employee not found")?;
        if approve {
            // Each year's days come out of that year's allowance, by the
            // leave policy of the type (see `hr`); time in lieu out of the
            // overtime.
            self.check_leave_balance(&req, &ctx.today)?;
        }
        if let Some(r) = self.get_mut::<LeaveRequest>(id) {
            r.status = if approve { Approval::Approved } else { Approval::Rejected };
        }
        let verb = if approve { "approved" } else { "rejected" };
        Ok(Outcome::new(format!("Leave for {} {verb}", emp.full_name()), Some(EntityKind::LeaveRequest), Some(id)))
    }

    pub(crate) fn decide_expense(&mut self, ctx: &Ctx, id: Id, approve: bool) -> Result<Outcome, String> {
        let claim = self.get::<ExpenseClaim>(id).cloned().ok_or("Expense claim not found")?;
        if claim.status != Approval::Pending {
            return Err("This claim has already been decided".into());
        }
        if approve && self.is_first_approval(EntityKind::ExpenseClaim, id) {
            if let Some(c) = self.get_mut::<ExpenseClaim>(id) {
                c.first_approval = ctx.user.clone();
            }
            return Ok(Outcome::new(first_approval(&claim.number), Some(EntityKind::ExpenseClaim), Some(id)));
        }
        if approve {
            self.check_claim_receipt(&claim)?;
        }
        let mut je = None;
        // The VAT on the receipt as input tax, when the company reclaims it.
        let reclaim = self.settings.hr.expense_vat_reclaim && claim.kind == ExpenseKind::Receipt;
        let vat = if reclaim && claim.vat_amount > 0.0 && claim.vat_amount <= claim.amount { claim.vat_amount } else { 0.0 };
        if approve {
            let mut lines = vec![(self.acct("6300")?, money::round2(claim.amount - vat), 0.0), (self.acct("2400")?, 0.0, claim.amount)];
            if vat > 0.0 {
                lines.insert(1, (self.acct("1400")?, vat, 0.0));
            }
            lines.retain(|(_, debit, credit)| *debit != 0.0 || *credit != 0.0);
            je = self.post_je(&claim.date, &format!("Expense {} · {}", claim.number, claim.category), "HR", &claim.number, lines)?;
        }
        if let Some(c) = self.get_mut::<ExpenseClaim>(id) {
            c.status = if approve { Approval::Approved } else { Approval::Rejected };
            c.journal_id = je;
            c.decided_by = ctx.user.clone();
            c.vat_reclaimed = if approve { vat } else { 0.0 };
        }
        let verb = if approve { "approved and booked" } else { "rejected" };
        Ok(Outcome::new(format!("{} {verb}", claim.number), Some(EntityKind::ExpenseClaim), Some(id)))
    }
}
