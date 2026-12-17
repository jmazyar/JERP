//! People: time off, expense claims and payroll.

use crate::auth::first_approval;
use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::util::*;
use crate::money::{self, SumExact};

impl Database {
    // ───────────────────────── people ─────────────────────────

    pub(crate) fn decide_leave(&mut self, id: Id, approve: bool) -> Result<Outcome, String> {
        let req = self.get::<LeaveRequest>(id).cloned().ok_or("Leave request not found")?;
        if req.status != Approval::Pending {
            return Err("This request has already been decided".into());
        }
        let emp = req.employee_id.and_then(|e| self.get::<Employee>(e)).cloned().ok_or("Employee not found")?;
        if approve && req.kind == LeaveKind::Vacation {
            // Each year's days come out of that year's allowance.
            for (year, days) in req.days_by_year() {
                let left = money::round2(emp.annual_leave_days - self.leave_taken(emp.id, &year));
                if days > left + 0.001 {
                    return Err(format!(
                        "{} only has {left} vacation days left in {year} (this request needs {days} there)",
                        emp.full_name()
                    ));
                }
            }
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
        let mut je = None;
        if approve {
            let lines = vec![(self.acct("6300")?, claim.amount, 0.0), (self.acct("2400")?, 0.0, claim.amount)];
            je = self.post_je(&claim.date, &format!("Expense {} · {}", claim.number, claim.category), "HR", &claim.number, lines)?;
        }
        if let Some(c) = self.get_mut::<ExpenseClaim>(id) {
            c.status = if approve { Approval::Approved } else { Approval::Rejected };
            c.journal_id = je;
            c.decided_by = ctx.user.clone();
        }
        let verb = if approve { "approved and booked" } else { "rejected" };
        Ok(Outcome::new(format!("{} {verb}", claim.number), Some(EntityKind::ExpenseClaim), Some(id)))
    }

    pub(crate) fn pay_payroll(&mut self, period: &str) -> Result<Outcome, String> {
        let month = AccountingPeriod::parse(period).ok_or("Period must look like 2026-12")?;
        let period = &month.to_string();
        let reference = format!("PAYROLL-{period}-PAID");
        if self.payroll_is_paid(month) {
            return Err(format!("Salaries for {period} have already been paid"));
        }
        let net = round2(
            self.payslips.iter().filter(|p| AccountingPeriod::parse(&p.period) == Some(month)).map(|p| p.net).sum_exact(),
        );
        if net <= 0.0 {
            return Err(format!("Run payroll for {period} first"));
        }
        // Paid at the end of the month, or on the first open day if that month is closed by now.
        let first_open = self.closed_until().map(|d| add_days(&fmt_iso(d), 1)).unwrap_or_default();
        let date = period_end(period).max(first_open);
        self.pay_out(&date, net, self.acct("2300")?, &format!("Salary payment {period}"), "Payroll", &reference)?;
        Ok(Outcome::new(format!("Net salaries of {net:.2} paid for {period}"), Some(EntityKind::Payslip), None))
    }
}
