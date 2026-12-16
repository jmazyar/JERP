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

    pub(crate) fn run_payroll(&mut self, ctx: &Ctx, period: &str) -> Result<Outcome, String> {
        // One month however it is written: 2027-01, 2027-01-15 or 2027-01-01T00:00.
        let month = Self::run_month(ctx, period)?;
        let period = &month.to_string();
        if self.payslips.iter().any(|p| AccountingPeriod::parse(&p.period) == Some(month)) {
            return Err(format!("Payroll for {period} has already been run"));
        }
        let start = fmt_iso(month.first_day());
        let end = fmt_iso(month.last_day());
        let days_in_month = (days_between(&start, &end) + 1) as f64;
        let (tax_rate, ss_rate) = (self.settings.income_tax_rate, self.settings.social_security_rate);
        // Everyone employed for at least one day of the period. Leavers count up to
        // their exit date, so earlier periods can still be run after they left.
        let staff: Vec<Employee> = self
            .employees
            .iter()
            .filter(|e| e.salary > 0.0 && (e.hire_date.is_empty() || e.hire_date <= end))
            .filter(|e| match e.status {
                EmployeeStatus::Terminated => !e.exit_date.is_empty() && e.exit_date >= start,
                _ => e.exit_date.is_empty() || e.exit_date >= start,
            })
            .cloned()
            .collect();
        if staff.is_empty() {
            return Err("No active employees with a salary".into());
        }
        let (mut g, mut t, mut s, mut n) = (0.0, 0.0, 0.0, 0.0);
        let mut ids = Vec::new();
        for e in &staff {
            // Pro rata by calendar days for joiners and leavers within the month.
            let from = if e.hire_date.as_str() > start.as_str() { e.hire_date.clone() } else { start.clone() };
            let to = if !e.exit_date.is_empty() && e.exit_date < end { e.exit_date.clone() } else { end.clone() };
            let worked = ((days_between(&from, &to) + 1).max(0) as f64).min(days_in_month);
            // Exact decimal arithmetic: salary × worked days / (12 × days in month).
            let gross = money::prorate(e.salary, worked, 12.0 * days_in_month);
            let income_tax = money::percent_of(gross, tax_rate);
            let social_security = money::percent_of(gross, ss_rate);
            let net = money::sum([gross, -income_tax, -social_security]);
            g = money::add(g, gross);
            t = money::add(t, income_tax);
            s = money::add(s, social_security);
            n = money::add(n, net);
            ids.push(self.add(Payslip {
                employee_id: Some(e.id),
                period: period.to_string(),
                date: end.clone(),
                gross,
                income_tax,
                social_security,
                net,
                run_by: ctx.user.clone(),
                ..Default::default()
            }));
        }
        let lines = vec![
            (self.acct("6000")?, g, 0.0),
            (self.acct("2200")?, 0.0, t),
            (self.acct("2210")?, 0.0, s),
            (self.acct("2300")?, 0.0, n),
        ];
        let je = self.post_je(&end, &format!("Payroll {period}"), "Payroll", &format!("PAYROLL-{period}"), lines)?;
        for id in ids {
            if let Some(p) = self.get_mut::<Payslip>(id) {
                p.journal_id = je;
            }
        }
        Ok(Outcome::new(
            format!("Payroll {period}: {} payslips, gross {:.2}, net {:.2}", staff.len(), round2(g), round2(n)),
            Some(EntityKind::Payslip),
            None,
        ))
    }

    pub(crate) fn pay_payroll(&mut self, period: &str) -> Result<Outcome, String> {
        let month = AccountingPeriod::parse(period).ok_or("Period must look like 2026-12")?;
        let period = &month.to_string();
        let reference = format!("PAYROLL-{period}-PAID");
        if self.journal_entries.iter().any(|j| j.reference == reference && j.status == DocStatus::Posted) {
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
