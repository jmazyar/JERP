//! HR & leave: no overlapping approved leave, leave within entitlement,
//! consistent employment data.

use std::collections::HashMap;

use super::{amount, quantity, AreaReport, Finding, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;

pub(super) const AREA: &str = "HR & leave";

pub(super) fn check(db: &Database) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let employees: HashMap<Id, &Employee> = db.employees.iter().map(|e| (e.id, e)).collect();
    let name = |id: Option<Id>| id.and_then(|e| employees.get(&e)).map(|e| e.full_name()).unwrap_or_else(|| "an unknown employee".into());

    for e in &db.employees {
        r.checked += 1;
        let n = e.full_name();
        if !e.exit_date.is_empty() && !e.hire_date.is_empty() && e.exit_date < e.hire_date {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("{n} leaves ({}) before being hired ({}).", e.exit_date, e.hire_date))
                    .on(e)
                    .values(format!("on or after {}", e.hire_date), e.exit_date.clone())
                    .fix("Correct the hire date or the last working day on the employee record; check the payslips of the affected months."),
            );
        }
        if e.salary < 0.0 {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("{n} has a negative salary."))
                    .on(e)
                    .values("0.00 or more", amount(e.salary))
                    .fix("Correct the salary on the employee record before the next payroll run."),
            );
        }
        if e.annual_leave_days < 0.0 {
            r.add(Finding::new(Severity::Warning, AREA, format!("{n} has a negative vacation allowance.")).on(e).fix("Correct the annual leave days on the employee record."));
        }
        if e.status == EmployeeStatus::Terminated && e.exit_date.is_empty() {
            r.add(
                Finding::new(Severity::Warning, AREA, format!("{n} is terminated but has no last working day."))
                    .on(e)
                    .fix("Enter the last working day so payroll knows until when to pay."),
            );
        }
    }

    let mut approved: HashMap<Id, Vec<&LeaveRequest>> = HashMap::new();
    let mut taken: HashMap<(Id, String), f64> = HashMap::new();
    for l in &db.leave_requests {
        r.checked += 1;
        let end = if l.end_date.is_empty() { l.start_date.as_str() } else { l.end_date.as_str() };
        if end < l.start_date.as_str() {
            r.add(
                Finding::new(Severity::Critical, AREA, format!("Leave of {} ends ({end}) before it starts ({}).", name(l.employee_id), l.start_date))
                    .on(l)
                    .fix("Reject the request and enter a new one with the right dates."),
            );
        }
        if l.status != Approval::Approved {
            continue;
        }
        if let Some(e) = l.employee_id {
            approved.entry(e).or_default().push(l);
            if l.kind == LeaveKind::Vacation {
                for (year, days) in l.days_by_year() {
                    let t = taken.entry((e, year)).or_default();
                    *t = money::add(*t, days);
                }
            }
        }
    }

    let mut emps: Vec<_> = approved.into_iter().collect();
    emps.sort_by_key(|(e, _)| *e);
    for (e, mut list) in emps {
        list.sort_by(|a, b| (a.start_date.as_str(), a.id).cmp(&(b.start_date.as_str(), b.id)));
        let mut latest: Option<&LeaveRequest> = None;
        for l in list {
            let end = |x: &LeaveRequest| if x.end_date.is_empty() { x.start_date.clone() } else { x.end_date.clone() };
            if let Some(p) = latest {
                if l.start_date <= end(p) {
                    r.add(
                        Finding::new(
                            Severity::Critical,
                            AREA,
                            format!(
                                "{} has overlapping approved leave: {} to {} and {} to {}. The days are counted twice.",
                                name(Some(e)),
                                p.start_date,
                                end(p),
                                l.start_date,
                                end(l)
                            ),
                        )
                        .on(l)
                        .values(format!("starting after {}", end(p)), format!("starting {}", l.start_date))
                        .fix("Enter a corrected request for the extra days only, and ask HR to withdraw the overlapping one."),
                    );
                }
            }
            if latest.is_none_or(|p| end(l) > end(p)) {
                latest = Some(l);
            }
        }
    }

    let mut years: Vec<_> = taken.into_iter().collect();
    years.sort_by(|a, b| a.0.cmp(&b.0));
    for ((e, year), days) in years {
        r.checked += 1;
        let Some(emp) = employees.get(&e) else { continue };
        if emp.annual_leave_days > 0.0 && days > emp.annual_leave_days + 0.001 {
            r.add(
                Finding::new(
                    Severity::Warning,
                    AREA,
                    format!("{} took {} vacation days in {year}, more than the allowance of {}.", emp.full_name(), quantity(days), quantity(emp.annual_leave_days)),
                )
                .on(*emp)
                .values(format!("at most {}", quantity(emp.annual_leave_days)), quantity(days))
                .fix("Record the extra days as unpaid leave, or raise the allowance if extra days were agreed."),
            );
        }
    }

    for c in db.expense_claims.iter().filter(|c| c.status == Approval::Approved) {
        r.checked += 1;
        if c.journal_id.is_none() {
            r.add(
                Finding::new(Severity::Warning, AREA, format!("Approved expense claim {} of {} was never booked.", c.number, name(c.employee_id)))
                    .on(c)
                    .amounts(c.amount, 0.0)
                    .fix("Post a journal entry for it (travel and expenses against employee reimbursements)."),
            );
        }
    }
    // Employee reimbursements (2400): what approved claims still owe the employees.
    if let Some(balance) = super::Ledger::new(db).net_credit("2400") {
        r.checked += 1;
        let owed = money::sum(db.expense_claims.iter().filter(|c| c.to_pay()).map(|c| c.amount));
        if !money::same(owed, balance) {
            r.add(
                Finding::new(
                    Severity::Warning,
                    AREA,
                    format!("Approved expense claims not paid yet add up to {}, but account 2400 shows {}.", amount(owed), amount(balance)),
                )
                .labelled("Account 2400")
                .amounts(owed, balance)
                .fix("Pay claims with Pay out on the claim (or with the salaries), not with a journal entry by hand; correct an entry by hand with a correcting journal entry."),
            );
        }
    }
    for c in db.expense_claims.iter().filter(|c| !c.paid_on.is_empty() && c.status != Approval::Approved) {
        r.add(
            Finding::new(Severity::Warning, AREA, format!("Expense claim {} is marked paid on {} but is {}.", c.number, c.paid_on, c.status))
                .on(c)
                .fix("Report it; only approved claims are paid out."),
        );
    }
    r
}
