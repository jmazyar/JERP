//! People beyond the basics: dated terms of employment, public holidays and
//! working days, leave policies and balances, working time and overtime,
//! leavers and offboarding, training and certificates, and travel expenses
//! (mileage and per diem). Leave decisions and expense approval are in
//! `people`, payroll in `payroll`.

use std::collections::{BTreeMap, HashSet};

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::Sight;
use crate::db::{Command, Ctx, Database, Table};
use crate::model::*;
use crate::money;
use crate::util::*;

// ───────────────────────────── settings ─────────────────────────────

/// Company settings for people (Company settings → People).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HrSettings {
    /// The public holidays of the company: a region code of
    /// [`crate::holidays::HOLIDAY_REGIONS`] (empty: none).
    pub holiday_region: String,
    /// Usual hours per week of a full-time contract.
    pub weekly_hours: f64,
    /// Usual working weekdays, 1 = Monday … 7 = Sunday.
    pub work_days: String,
    /// Leave types with an allowance. Types without a policy (sick leave,
    /// unpaid leave …) are counted but have no balance.
    pub leave_policies: Vec<LeavePolicy>,
    /// A sick note is needed from this many calendar days of sickness on
    /// (0: always).
    pub sick_note_after_days: u32,
    /// Whether and how working time is recorded.
    pub time_tracking: TimeTracking,
    /// Overtime is counted from this day on (empty: from each employee's
    /// first recorded day).
    pub time_tracking_since: String,
    /// Time off in lieu may be approved beyond the overtime balance.
    pub allow_negative_overtime: bool,
    /// What happens with vacation that is left when somebody leaves.
    pub unused_leave_on_exit: ExitLeave,
    /// One task per line, created when a termination is recorded.
    pub offboarding_checklist: String,
    /// Users linked to a leaver can no longer work in JERP after the last
    /// working day.
    pub deactivate_users_on_exit: bool,
    /// Certificates expiring within this many days are shown on the dashboard.
    pub certificate_warning_days: u32,
    /// Certificates each job needs: one line per job title, such as
    /// `Warehouse Specialist: Forklift licence, First aid`.
    pub required_certificates: String,
    /// Mileage: the amount per kilometre.
    pub mileage_rate: f64,
    /// Per diem rates, one line each: `Country = full day / partial day`.
    pub per_diem_rates: String,
    /// Claims with a receipt above `receipt_required_above` are approved
    /// only with the receipt attached.
    pub receipt_required: bool,
    pub receipt_required_above: f64,
    /// The VAT on expense receipts is booked as input tax (account 1400).
    pub expense_vat_reclaim: bool,
    /// Self-service: every user linked to an employee requests their own
    /// time off, files their own expense claims, records their own working
    /// time and certificates, sees their own payslips and keeps their own
    /// contact details, whatever their role. Never anything of colleagues.
    pub self_service: bool,
    /// What self-service covers besides payslips, certificates and contact
    /// details: time off, expense claims and working time.
    pub self_service_leave: bool,
    pub self_service_expenses: bool,
    pub self_service_time: bool,
}

/// The allowance of a leave type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeavePolicy {
    pub kind: LeaveKind,
    /// Days per year; 0 for vacation: the employee's contract.
    pub days_per_year: f64,
    pub accrual: Accrual,
    /// Days left at the end of a year that move into the next one.
    pub carry_over_days: f64,
    /// Carried days not taken by this day (`MM-DD`) of the next year expire;
    /// empty: they do not expire.
    pub carry_over_until: String,
    /// Requests may be approved beyond what is left.
    pub allow_negative: bool,
}

impl Default for LeavePolicy {
    fn default() -> Self {
        LeavePolicy {
            kind: LeaveKind::Vacation,
            days_per_year: 0.0,
            accrual: Accrual::Yearly,
            carry_over_days: 5.0,
            carry_over_until: "03-31".into(),
            allow_negative: false,
        }
    }
}

pub const DEFAULT_OFFBOARDING: &str = "Agree on the handover of work and documents\nReturn equipment, keys and badges\nRevoke access to systems and accounts\nFinal payroll: last salary, vacation left, open expenses\nCertificate of employment and final documents\nExit interview";

impl Default for HrSettings {
    fn default() -> Self {
        HrSettings {
            holiday_region: String::new(),
            weekly_hours: 40.0,
            work_days: "12345".into(),
            leave_policies: vec![LeavePolicy::default()],
            sick_note_after_days: 3,
            time_tracking: TimeTracking::Off,
            time_tracking_since: String::new(),
            allow_negative_overtime: false,
            unused_leave_on_exit: ExitLeave::PayOut,
            offboarding_checklist: DEFAULT_OFFBOARDING.into(),
            deactivate_users_on_exit: true,
            certificate_warning_days: 60,
            required_certificates: String::new(),
            mileage_rate: 0.30,
            per_diem_rates: "Domestic = 28 / 14".into(),
            receipt_required: false,
            receipt_required_above: 25.0,
            expense_vat_reclaim: false,
            self_service: true,
            self_service_leave: true,
            self_service_expenses: true,
            self_service_time: true,
        }
    }
}

impl HrSettings {
    /// The policy of a leave type, if it has an allowance.
    pub fn policy(&self, kind: LeaveKind) -> Option<&LeavePolicy> {
        self.leave_policies.iter().find(|p| p.kind == kind)
    }

    /// The per diem rates `(country, full day, partial day)`.
    pub fn per_diem_table(&self) -> Vec<(String, f64, f64)> {
        self.per_diem_rates.lines().filter_map(per_diem_line).collect()
    }

    /// The rates of a country (empty: the first line).
    pub fn per_diem(&self, country: &str) -> Option<(f64, f64)> {
        let table = self.per_diem_table();
        let found = match country.trim() {
            "" => table.first(),
            c => table.iter().find(|(n, ..)| n.eq_ignore_ascii_case(c)),
        };
        found.map(|(_, full, part)| (*full, *part))
    }

    /// The certificates a job title needs.
    pub fn required_for(&self, job_title: &str) -> Vec<String> {
        let title = job_title.trim();
        if title.is_empty() {
            return Vec::new();
        }
        self.required_certificates
            .lines()
            .filter_map(|l| l.split_once(':'))
            .filter(|(job, _)| job.trim().eq_ignore_ascii_case(title))
            .flat_map(|(_, certs)| certs.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect::<Vec<_>>())
            .collect()
    }
}

/// `Germany = 28 / 14` → ("Germany", 28, 14). A single amount counts for
/// partial days too.
fn per_diem_line(line: &str) -> Option<(String, f64, f64)> {
    let (name, rates) = line.split_once('=')?;
    let mut parts = rates.split('/').map(|x| x.trim().replace(',', ".").parse::<f64>());
    let full = parts.next()?.ok()?;
    let part = match parts.next() {
        Some(p) => p.ok()?,
        None => full,
    };
    let name = name.trim();
    (!name.is_empty() && full.is_finite() && part.is_finite() && full >= 0.0 && part >= 0.0).then(|| (name.to_string(), full, part))
}

/// Working weekdays of a pattern such as `12345` (Monday = index 0). An
/// empty or unreadable pattern is Monday to Friday.
pub fn weekdays(pattern: &str) -> [bool; 7] {
    let mut days = [false; 7];
    for c in pattern.chars() {
        if let Some(d) = c.to_digit(10).filter(|d| (1..=7).contains(d)) {
            days[d as usize - 1] = true;
        }
    }
    if days.iter().any(|d| *d) {
        days
    } else {
        [true, true, true, true, true, false, false]
    }
}

/// Is this a pattern of working weekdays (`12345`, or empty)?
fn valid_pattern(pattern: &str) -> bool {
    pattern.chars().all(|c| c.is_whitespace() || matches!(c, '1'..='7' | ',' | '-'))
}

/// `MM-DD`, or empty.
fn valid_month_day(s: &str) -> bool {
    s.is_empty() || NaiveDate::parse_from_str(&format!("2024-{s}"), "%Y-%m-%d").is_ok()
}

/// The checks of [`HrSettings`] when the settings are saved.
pub fn check_hr_settings(s: &HrSettings) -> Result<(), String> {
    if !crate::holidays::HOLIDAY_REGIONS.contains(&s.holiday_region.as_str()) {
        return Err(format!("Unknown holiday region '{}'", s.holiday_region));
    }
    let hours_ok = s.weekly_hours > 0.0 && s.weekly_hours <= 168.0;
    if !hours_ok {
        return Err("The usual hours per week must be between 0 and 168".into());
    }
    if !valid_pattern(&s.work_days) || s.work_days.trim().is_empty() {
        return Err("Working days are weekday numbers, 1 = Monday … 7 = Sunday, such as 12345".into());
    }
    let mut seen = HashSet::new();
    for p in &s.leave_policies {
        if p.kind == LeaveKind::Absent {
            return Err("Choose the type of each leave policy".into());
        }
        if !seen.insert(p.kind) {
            return Err(format!("There are two leave policies for {}", crate::schema::humanize(p.kind.as_str()).to_lowercase()));
        }
        if !(0.0..=366.0).contains(&p.days_per_year) || !(0.0..=366.0).contains(&p.carry_over_days) {
            return Err("Leave days must be between 0 and 366".into());
        }
        if p.kind != LeaveKind::Vacation && p.days_per_year == 0.0 && !p.allow_negative {
            return Err(format!("Enter the days per year of the {} policy", crate::schema::humanize(p.kind.as_str()).to_lowercase()));
        }
        if !valid_month_day(p.carry_over_until.trim()) {
            return Err("Carried-over days expire on a day written as month-day, such as 03-31".into());
        }
    }
    if !s.time_tracking_since.is_empty() && !is_canonical_date(&s.time_tracking_since) {
        return Err("Working time is counted from a date such as 2026-01-01".into());
    }
    if !(0.0..=100.0).contains(&s.mileage_rate) {
        return Err("The mileage rate must be between 0 and 100".into());
    }
    let receipt_ok = s.receipt_required_above.is_finite() && s.receipt_required_above >= 0.0;
    if !receipt_ok {
        return Err("Receipts are needed above an amount of 0 or more".into());
    }
    for line in s.per_diem_rates.lines().filter(|l| !l.trim().is_empty()) {
        if per_diem_line(line).is_none() {
            return Err(format!("Per diem rates: '{}' should look like Germany = 28 / 14", line.trim()));
        }
    }
    for line in s.required_certificates.lines().filter(|l| !l.trim().is_empty()) {
        if !line.contains(':') {
            return Err(format!("Required certificates: '{}' should look like Forklift driver: Forklift licence, First aid", line.trim()));
        }
    }
    if s.certificate_warning_days > 3660 {
        return Err("Certificates are announced at most 3660 days ahead".into());
    }
    Ok(())
}

/// The fields of an employee that the employment history keeps (the same
/// names on [`Employee`] and [`Employment`]).
pub const TRACKED: [&str; 11] = [
    "job_title",
    "department_id",
    "manager_id",
    "employment_type",
    "contract_type",
    "contract_until",
    "probation_until",
    "salary",
    "weekly_hours",
    "work_days",
    "annual_leave_days",
];

impl Employment {
    /// The terms an employee record shows.
    pub fn of(e: &Employee) -> Employment {
        Employment {
            id: 0,
            employee_id: Some(e.id),
            valid_from: e.hire_date.clone(),
            job_title: e.job_title.clone(),
            department_id: e.department_id,
            manager_id: e.manager_id,
            employment_type: e.employment_type,
            contract_type: e.contract_type,
            contract_until: e.contract_until.clone(),
            probation_until: e.probation_until.clone(),
            salary: e.salary,
            weekly_hours: e.weekly_hours,
            work_days: e.work_days.clone(),
            annual_leave_days: e.annual_leave_days,
            reason: String::new(),
        }
    }

    /// Copy these terms onto the employee record; true when it changed.
    fn apply_to(&self, e: &mut Employee) -> bool {
        let before = e.clone();
        e.job_title = self.job_title.clone();
        e.department_id = self.department_id;
        e.manager_id = self.manager_id;
        e.employment_type = self.employment_type;
        e.contract_type = self.contract_type;
        e.contract_until = self.contract_until.clone();
        e.probation_until = self.probation_until.clone();
        e.salary = self.salary;
        e.weekly_hours = self.weekly_hours;
        e.work_days = self.work_days.clone();
        e.annual_leave_days = self.annual_leave_days;
        *e != before
    }
}

// ───────────────────────────── results ─────────────────────────────

/// What is left of a leave type in a year.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LeaveBalance {
    pub kind: LeaveKind,
    pub year: i32,
    /// The allowance of the whole year (part of it for joiners and leavers).
    pub entitlement: f64,
    /// What has become available by the day asked about (monthly accrual).
    pub accrued: f64,
    /// Days carried over from the year before (negative: overdrawn).
    pub carried: f64,
    /// Carried days that expired unused.
    pub expired: f64,
    /// Approved.
    pub taken: f64,
    /// Waiting for a decision.
    pub pending: f64,
    /// accrued + carried − expired − taken.
    pub left: f64,
}

/// Recorded working time against the contract hours.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Overtime {
    /// Counted from this day.
    pub since: String,
    pub until: String,
    /// Contract hours on working days that were not holidays or time off.
    pub expected: f64,
    pub worked: f64,
    /// worked − expected; time off in lieu lowers it.
    pub balance: f64,
}

/// A certificate that runs out soon, has run out, or is missing for the job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CertificateAlert {
    pub employee_id: Id,
    pub title: String,
    /// Empty when it is missing.
    pub valid_until: String,
    pub expired: bool,
    pub missing: bool,
    pub training_id: Option<Id>,
}

/// The longest span counted day by day (time off, overtime).
const MAX_SPAN_DAYS: i64 = 3700;
/// How many years back carried-over leave is followed.
const CARRY_YEARS: u32 = 3;

fn date(s: &str) -> Option<NaiveDate> {
    parse_date(s)
}

/// Up to the next half day, so that rounding never takes a day away.
fn half_up(x: f64) -> f64 {
    ((x * 2.0) - 1e-9).ceil().max(0.0) / 2.0
}

impl Database {
    // ───────────────────────── terms of employment ─────────────────────────

    /// The employment history of an employee, oldest first.
    pub fn employment_of(&self, employee: Id) -> Vec<&Employment> {
        let mut v: Vec<&Employment> = self.employments.iter().filter(|x| x.employee_id == Some(employee)).collect();
        v.sort_by(|a, b| a.valid_from.cmp(&b.valid_from).then(a.id.cmp(&b.id)));
        v
    }

    /// The terms valid on a day: the newest entry that started by then (the
    /// first one before it), or the employee record without a history.
    pub fn terms_at(&self, e: &Employee, day: &str) -> Employment {
        let history = self.employment_of(e.id);
        match history.iter().rev().find(|x| x.valid_from.as_str() <= day).or(history.first()) {
            Some(x) => (*x).clone(),
            None => Employment::of(e),
        }
    }

    /// Bring the employee record up to the terms valid `today`.
    pub(crate) fn sync_terms(&mut self, employee: Id, today: &str) {
        let Some(e) = self.get::<Employee>(employee).cloned() else { return };
        if self.employment_of(employee).is_empty() {
            return;
        }
        let terms = self.terms_at(&e, today);
        let mut updated = e.clone();
        if terms.apply_to(&mut updated) {
            if let Some(slot) = self.get_mut::<Employee>(employee) {
                *slot = updated;
            }
        }
    }

    /// The terms of an employee as they are kept: the current ones of the
    /// record, or, once there is a history, the dated entries.
    fn record_change(&mut self, ctx: &Ctx, id: Id, before: Option<Employee>) {
        let Some(now) = self.get::<Employee>(id).cloned() else { return };
        let history = !self.employment_of(id).is_empty();
        let month = month_start(&ctx.today);
        let effective = if now.hire_date.as_str() > month.as_str() { now.hire_date.clone() } else { month };
        let base = match (&before, history) {
            (_, true) => self.terms_at(&now, &effective),
            (Some(b), false) => Employment::of(b),
            (None, false) => return,
        };
        let now_v = serde_json::to_value(&now).unwrap_or(Value::Null);
        let old_v = before.as_ref().and_then(|b| serde_json::to_value(b).ok());
        let mut entry_v = serde_json::to_value(&base).unwrap_or(Value::Null);
        let mut changed = false;
        for f in TRACKED {
            let new = now_v.get(f).cloned().unwrap_or(Value::Null);
            let old = match &old_v {
                Some(o) => o.get(f).cloned(),
                None => entry_v.get(f).cloned(),
            };
            if old.as_ref() != Some(&new) {
                entry_v[f] = new;
                changed = true;
            }
        }
        if changed {
            if let (false, Some(b)) = (history, &before) {
                if !b.hire_date.is_empty() && b.hire_date < effective {
                    self.add(Employment { reason: "Terms before the first recorded change".into(), ..Employment::of(b) });
                }
            }
            if let Ok(mut entry) = serde_json::from_value::<Employment>(entry_v) {
                entry.employee_id = Some(id);
                entry.valid_from = effective.clone();
                entry.reason = "Changed on the employee record".into();
                let same_day = self.employments.iter().find(|x| x.employee_id == Some(id) && x.valid_from == effective).map(|x| x.id);
                match same_day {
                    Some(existing) => {
                        if let Some(slot) = self.get_mut::<Employment>(existing) {
                            entry.id = existing;
                            if !slot.reason.is_empty() {
                                entry.reason = slot.reason.clone();
                            }
                            *slot = entry;
                        }
                    }
                    None => {
                        entry.id = 0;
                        self.add(entry);
                    }
                }
            }
        }
        if history || changed {
            self.sync_terms(id, &ctx.today);
        }
    }

    // ───────────────────────── holidays and working days ─────────────────────────

    /// The holiday region of an employee (theirs, or the company's).
    pub fn region_of(&self, e: &Employee) -> String {
        if e.region.trim().is_empty() {
            self.settings.hr.holiday_region.clone()
        } else {
            e.region.trim().to_string()
        }
    }

    /// Days off of a region between two days: `date → (name, half day)`.
    /// Template holidays, plus the company's own days, minus those it works.
    pub fn holidays_between(&self, region: &str, from: NaiveDate, to: NaiveDate) -> BTreeMap<NaiveDate, (String, bool)> {
        let mut out = BTreeMap::new();
        if to < from || (to - from).num_days() > MAX_SPAN_DAYS {
            return out;
        }
        for year in from.year()..=to.year() {
            for (d, name) in crate::holidays::public_holidays(region, year) {
                if d >= from && d <= to {
                    out.insert(d, (name, false));
                }
            }
        }
        for h in self.holidays.iter().filter(|h| h.region.is_empty() || h.region == region) {
            let Some(d) = date(&h.date).filter(|d| *d >= from && *d <= to) else { continue };
            if h.working_day {
                out.remove(&d);
            } else {
                let name = if h.name.trim().is_empty() { "Holiday".to_string() } else { h.name.clone() };
                out.insert(d, (name, h.half_day));
            }
        }
        out
    }

    /// The days off of a region in a year, for lists and calendars:
    /// `(YYYY-MM-DD, name, half day)`.
    pub fn holiday_list(&self, region: &str, year: i32) -> Vec<(String, String, bool)> {
        let (Some(from), Some(to)) = (NaiveDate::from_ymd_opt(year, 1, 1), NaiveDate::from_ymd_opt(year, 12, 31)) else { return Vec::new() };
        self.holidays_between(region, from, to).into_iter().map(|(d, (name, half))| (fmt_iso(d), name, half)).collect()
    }

    /// An employee's working weekdays.
    pub fn work_days_of(&self, e: &Employee) -> [bool; 7] {
        if e.work_days.trim().is_empty() {
            weekdays(&self.settings.hr.work_days)
        } else {
            weekdays(&e.work_days)
        }
    }

    /// Contract hours per week of an employee (theirs, or the company's).
    pub fn weekly_hours_of(&self, e: &Employee) -> f64 {
        if e.weekly_hours > 0.0 {
            e.weekly_hours
        } else {
            self.settings.hr.weekly_hours
        }
    }

    /// Contract hours of one working day.
    pub fn daily_hours_of(&self, e: &Employee) -> f64 {
        let days = self.work_days_of(e).iter().filter(|d| **d).count().max(1) as f64;
        self.weekly_hours_of(e) / days
    }

    /// Working days of an employee between two days (both included): their
    /// working weekdays without public holidays (half holidays count half).
    pub fn employee_days(&self, e: &Employee, start: &str, end: &str) -> f64 {
        let (Some(from), Some(to)) = (date(start), date(end)) else { return 0.0 };
        if to < from || (to - from).num_days() > MAX_SPAN_DAYS {
            return working_days(start, end);
        }
        let pattern = self.work_days_of(e);
        let off = self.holidays_between(&self.region_of(e), from, to);
        let mut n = 0.0;
        for d in from.iter_days().take_while(|d| *d <= to) {
            if !pattern[d.weekday().num_days_from_monday() as usize] {
                continue;
            }
            n += match off.get(&d) {
                Some((_, true)) => 0.5,
                Some((_, false)) => 0.0,
                None => 1.0,
            };
        }
        n
    }

    /// The days a request takes, counted from its dates: the employee's
    /// working days, half a day less for a start or end at noon.
    pub fn leave_days_for(&self, l: &LeaveRequest) -> f64 {
        let end = if l.end_date.is_empty() { &l.start_date } else { &l.end_date };
        let Some(e) = l.employee_id.and_then(|id| self.get::<Employee>(id)) else { return working_days(&l.start_date, end) };
        let mut days = self.employee_days(e, &l.start_date, end);
        let one = |d: &str| self.employee_days(e, d, d).min(0.5);
        if l.half_day_start {
            days -= one(&l.start_date);
        }
        if l.half_day_end && (end != &l.start_date || !l.half_day_start) {
            days -= one(end);
        }
        money::round2(days.max(0.0))
    }

    // ───────────────────────── leave balances ─────────────────────────

    /// Approved (`approved`) or waiting days of a leave type in a year.
    fn leave_days_in(&self, employee: Id, kind: LeaveKind, year: i32, status: Approval, by: Option<&str>) -> f64 {
        let y = year.to_string();
        let parts = self
            .leave_requests
            .iter()
            .filter(|l| l.employee_id == Some(employee) && l.status == status && l.kind == kind)
            .filter(|l| by.is_none_or(|b| l.start_date.as_str() <= b))
            .flat_map(|l| l.days_by_year())
            .filter(|(yy, _)| *yy == y)
            .map(|(_, d)| d);
        money::sum(parts)
    }

    /// The allowance of a policy for the months 1 to `months` of a year, for
    /// the days employed in them.
    fn entitlement(&self, e: &Employee, p: &LeavePolicy, year: i32, months: u32) -> f64 {
        let mut total = 0.0;
        for m in 1..=months.min(12) {
            let Some(first) = NaiveDate::from_ymd_opt(year, m, 1) else { continue };
            let last = AccountingPeriod::of(first).last_day();
            let from = date(&e.hire_date).map_or(first, |h| h.max(first));
            let to = date(&e.exit_date).map_or(last, |x| x.min(last));
            if from > to {
                continue;
            }
            let share = ((to - from).num_days() + 1) as f64 / ((last - first).num_days() + 1) as f64;
            let yearly = if p.days_per_year > 0.0 { p.days_per_year } else { self.terms_at(e, &fmt_iso(from)).annual_leave_days };
            total += yearly / 12.0 * share;
        }
        half_up(total)
    }

    /// Left at the end of a year, carried-over days included.
    fn left_at_year_end(&self, e: &Employee, p: &LeavePolicy, year: i32, depth: u32) -> f64 {
        let b = self.balance_in(e, p, year, &format!("{year}-12-31"), depth);
        b.left
    }

    fn balance_in(&self, e: &Employee, p: &LeavePolicy, year: i32, on: &str, depth: u32) -> LeaveBalance {
        let entitlement = self.entitlement(e, p, year, 12);
        let on_year = on.get(..4).and_then(|y| y.parse::<i32>().ok()).unwrap_or(year);
        let accrued = match p.accrual {
            Accrual::Yearly => entitlement,
            Accrual::Monthly if on_year > year => entitlement,
            Accrual::Monthly if on_year < year => 0.0,
            Accrual::Monthly => self.entitlement(e, p, year, on.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(12)),
        };
        let hired = e.hire_date.get(..4).and_then(|y| y.parse::<i32>().ok());
        let carried = if depth == 0 || hired.is_some_and(|h| h >= year) || (p.carry_over_days <= 0.0 && !p.allow_negative) {
            0.0
        } else {
            let prev = self.left_at_year_end(e, p, year - 1, depth - 1);
            if prev < 0.0 {
                prev
            } else {
                prev.min(p.carry_over_days)
            }
        };
        let taken = self.leave_days_in(e.id, p.kind, year, Approval::Approved, None);
        let pending = self.leave_days_in(e.id, p.kind, year, Approval::Pending, None);
        let until = p.carry_over_until.trim();
        let cutoff = format!("{year}-{until}");
        let expired = if carried > 0.0 && !until.is_empty() && on > cutoff.as_str() {
            let used = self.leave_days_in(e.id, p.kind, year, Approval::Approved, Some(cutoff.as_str()));
            (carried - used).max(0.0)
        } else {
            0.0
        };
        let left = money::round2(accrued + carried - expired - taken);
        LeaveBalance { kind: p.kind, year, entitlement, accrued, carried: money::round2(carried), expired: money::round2(expired), taken, pending, left }
    }

    /// The balance of a leave type in a year, as of `on` (`YYYY-MM-DD`).
    /// `None`: the type has no allowance (see [`HrSettings::leave_policies`]).
    pub fn leave_balance(&self, employee: Id, kind: LeaveKind, year: i32, on: &str) -> Option<LeaveBalance> {
        let p = self.settings.hr.policy(kind)?.clone();
        let e = self.get::<Employee>(employee)?;
        Some(self.balance_in(e, &p, year, on, CARRY_YEARS))
    }

    /// Every balance of an employee for the year of `today`.
    pub fn leave_balances(&self, employee: Id, today: &str) -> Vec<LeaveBalance> {
        let year = today.get(..4).and_then(|y| y.parse::<i32>().ok()).unwrap_or(2026);
        self.settings.hr.leave_policies.iter().filter_map(|p| self.leave_balance(employee, p.kind, year, today)).collect()
    }

    /// Approved sick days of an employee in a year (sick leave has no balance).
    pub fn sick_days(&self, employee: Id, year: i32) -> f64 {
        self.leave_days_in(employee, LeaveKind::Sick, year, Approval::Approved, None)
            + self.leave_days_in(employee, LeaveKind::Sick, year, Approval::Pending, None)
    }

    /// Sick leave long enough to need a sick note, without a document yet.
    pub fn sick_note_missing(&self, l: &LeaveRequest) -> bool {
        if l.kind != LeaveKind::Sick || l.status == Approval::Rejected {
            return false;
        }
        let end = if l.end_date.is_empty() { &l.start_date } else { &l.end_date };
        let calendar_days = days_between(&l.start_date, end) + 1;
        calendar_days > i64::from(self.settings.hr.sick_note_after_days)
            && !self.attachments.iter().any(|a| a.record_kind == EntityKind::LeaveRequest && a.record_id == l.id)
    }

    /// Can this request be approved: is enough left of its type?
    pub(crate) fn check_leave_balance(&self, req: &LeaveRequest, today: &str) -> Result<(), String> {
        let emp = req.employee_id.and_then(|e| self.get::<Employee>(e)).ok_or("Employee not found")?;
        if req.kind == LeaveKind::TimeInLieu {
            if self.settings.hr.allow_negative_overtime {
                return Ok(());
            }
            let needed = money::round2(req.days * self.daily_hours_of(emp));
            let balance = self.overtime(emp.id, today).map_or(0.0, |o| o.balance);
            // Approved time in lieu still ahead has not lowered the balance yet.
            let ahead = money::sum(
                self.leave_requests
                    .iter()
                    .filter(|l| l.employee_id == Some(emp.id) && l.kind == LeaveKind::TimeInLieu && l.status == Approval::Approved && l.start_date.as_str() > today)
                    .map(|l| l.days * self.daily_hours_of(emp)),
            );
            let left = money::round2(balance - ahead);
            if needed > left + 0.001 {
                return Err(format!("{} has {left} hours of overtime left; this time off in lieu needs {needed}", emp.full_name()));
            }
            return Ok(());
        }
        let Some(p) = self.settings.hr.policy(req.kind) else { return Ok(()) };
        if p.allow_negative {
            return Ok(());
        }
        let what = crate::schema::humanize(req.kind.as_str()).to_lowercase();
        for (year, days) in req.days_by_year() {
            let Ok(y) = year.parse::<i32>() else { continue };
            let end = if req.end_date.is_empty() { &req.start_date } else { &req.end_date };
            let on = std::cmp::min(end.clone(), format!("{y}-12-31"));
            let left = self.balance_in(emp, p, y, &on, CARRY_YEARS).left;
            if days > left + 0.001 {
                return Err(format!("{} only has {left} {what} days left in {year} (this request needs {days} there)", emp.full_name()));
            }
        }
        Ok(())
    }

    // ───────────────────────── working time ─────────────────────────

    /// Overtime of an employee up to `until` (`None`: no time recorded).
    pub fn overtime(&self, employee: Id, until: &str) -> Option<Overtime> {
        let e = self.get::<Employee>(employee)?;
        let mine: Vec<&Attendance> = self.attendance.iter().filter(|a| a.employee_id == Some(employee)).collect();
        let first = mine.iter().map(|a| a.date.as_str()).min()?;
        let mut since = if self.settings.hr.time_tracking_since.is_empty() { first.to_string() } else { self.settings.hr.time_tracking_since.clone() };
        if e.hire_date > since {
            since = e.hire_date.clone();
        }
        let (Some(from), Some(mut to)) = (date(&since), date(until)) else { return None };
        if let Some(x) = date(&e.exit_date) {
            to = to.min(x);
        }
        if to < from {
            return Some(Overtime { since, until: until.to_string(), ..Default::default() });
        }
        let from = if (to - from).num_days() > MAX_SPAN_DAYS { to - chrono::Duration::days(MAX_SPAN_DAYS) } else { from };
        let off = self.holidays_between(&self.region_of(e), from, to);
        // Approved time off other than time in lieu: no hours expected.
        let mut away: BTreeMap<NaiveDate, f64> = BTreeMap::new();
        for l in self.leave_requests.iter().filter(|l| l.employee_id == Some(employee) && l.status == Approval::Approved && l.kind != LeaveKind::TimeInLieu) {
            let end = if l.end_date.is_empty() { &l.start_date } else { &l.end_date };
            let (Some(a), Some(b)) = (date(&l.start_date), date(end)) else { continue };
            if (b - a).num_days() > MAX_SPAN_DAYS {
                continue;
            }
            for d in a.iter_days().take_while(|d| *d <= b) {
                let half = (d == a && l.half_day_start) || (d == b && l.half_day_end);
                let share = if half { 0.5 } else { 1.0 };
                let x = away.entry(d).or_insert(0.0);
                *x = (*x + share).min(1.0);
            }
        }
        let history = self.employment_of(employee);
        let mut expected = 0.0;
        for d in from.iter_days().take_while(|d| *d <= to) {
            let day = fmt_iso(d);
            let terms = match history.iter().rev().find(|x| x.valid_from <= day).or(history.first()) {
                Some(t) => Employee { weekly_hours: t.weekly_hours, work_days: t.work_days.clone(), ..Default::default() },
                None => Employee { weekly_hours: e.weekly_hours, work_days: e.work_days.clone(), ..Default::default() },
            };
            if !self.work_days_of(&terms)[d.weekday().num_days_from_monday() as usize] {
                continue;
            }
            let mut share = match off.get(&d) {
                Some((_, true)) => 0.5,
                Some((_, false)) => 0.0,
                None => 1.0,
            };
            share = (share - away.get(&d).copied().unwrap_or(0.0)).max(0.0);
            expected += share * self.daily_hours_of(&terms);
        }
        let (from_s, to_s) = (fmt_iso(from), fmt_iso(to));
        let worked = money::sum(mine.iter().filter(|a| a.date >= from_s && a.date <= to_s).map(|a| a.hours));
        let expected = money::round2(expected);
        Some(Overtime { since: from_s, until: to_s, expected, worked, balance: money::round2(worked - expected) })
    }

    // ───────────────────────── certificates ─────────────────────────

    /// Certificates that run out within the warning period, have run out,
    /// or that the job needs and nobody holds, for employees still employed.
    pub fn certificate_alerts(&self, today: &str) -> Vec<CertificateAlert> {
        let warn = add_days(today, i64::from(self.settings.hr.certificate_warning_days));
        let employed = |e: &Employee| e.status != EmployeeStatus::Terminated && (e.exit_date.is_empty() || e.exit_date.as_str() >= today);
        let mut out = Vec::new();
        // The newest of each title per employee counts (a renewal replaces it).
        let mut newest: BTreeMap<(Id, String), &Training> = BTreeMap::new();
        for t in self.trainings.iter() {
            let Some(e) = t.employee_id else { continue };
            let key = (e, t.title.trim().to_lowercase());
            let replace = newest.get(&key).is_none_or(|o| (t.valid_until.is_empty() && !o.valid_until.is_empty()) || (!o.valid_until.is_empty() && t.valid_until > o.valid_until));
            if replace {
                newest.insert(key, t);
            }
        }
        for ((e, _), t) in &newest {
            if t.valid_until.is_empty() || t.valid_until > warn || !self.get::<Employee>(*e).is_some_and(employed) {
                continue;
            }
            out.push(CertificateAlert {
                employee_id: *e,
                title: t.title.clone(),
                valid_until: t.valid_until.clone(),
                expired: t.valid_until.as_str() < today,
                missing: false,
                training_id: Some(t.id),
            });
        }
        if !self.settings.hr.required_certificates.trim().is_empty() {
            for e in self.employees.iter().filter(|e| employed(e)) {
                for cert in self.settings.hr.required_for(&e.job_title) {
                    if !newest.contains_key(&(e.id, cert.to_lowercase())) {
                        out.push(CertificateAlert { employee_id: e.id, title: cert, valid_until: String::new(), expired: false, missing: true, training_id: None });
                    }
                }
            }
        }
        out.sort_by(|a, b| (!a.expired, !a.missing, &a.valid_until).cmp(&(!b.expired, !b.missing, &b.valid_until)));
        out
    }

    // ───────────────────────── payroll ─────────────────────────

    /// The pay of `from`..=`to` in a month of `days_in_month` days by the
    /// terms valid on each day, and the annual salary at the end.
    pub(crate) fn month_pay(&self, e: &Employee, from: &str, to: &str, days_in_month: f64) -> (f64, f64) {
        let history = self.employment_of(e.id);
        if history.is_empty() {
            let worked = ((days_between(from, to) + 1).max(0) as f64).min(days_in_month);
            return (money::prorate(e.salary, worked, 12.0 * days_in_month), e.salary);
        }
        let mut gross = 0.0;
        let mut salary = 0.0;
        let mut day = from.to_string();
        // A month has at most 31 parts.
        for _ in 0..32 {
            if day.as_str() > to {
                break;
            }
            let terms = self.terms_at(e, &day);
            let next = history.iter().map(|x| x.valid_from.as_str()).filter(|v| *v > day.as_str() && *v <= to).min();
            let end = match next {
                Some(n) => add_days(n, -1),
                None => to.to_string(),
            };
            let days = ((days_between(&day, &end) + 1).max(0) as f64).min(days_in_month);
            gross = money::add(gross, money::prorate(terms.salary, days, 12.0 * days_in_month));
            salary = terms.salary;
            let following = add_days(&end, 1);
            if following <= day {
                break;
            }
            day = following;
        }
        (gross, salary)
    }

    /// Vacation left on the last working day, paid out with the last salary
    /// when the termination says so: `(days, amount)`.
    pub fn leave_payout(&self, e: &Employee, month: AccountingPeriod) -> Option<(f64, f64)> {
        let t = self.terminations.iter().find(|t| t.employee_id == Some(e.id) && t.unused_leave == ExitLeave::PayOut)?;
        let exit = date(&t.exit_date)?;
        if AccountingPeriod::of(exit) != month {
            return None;
        }
        let days = self.leave_balance(e.id, LeaveKind::Vacation, exit.year(), &t.exit_date)?.left;
        if days <= 0.0 {
            return None;
        }
        let terms = self.terms_at(e, &t.exit_date);
        let per_week = self.work_days_of(&Employee { work_days: terms.work_days.clone(), ..Default::default() }).iter().filter(|d| **d).count().max(1) as f64;
        let amount = money::round2(terms.salary / (52.0 * per_week) * days);
        (amount > 0.0).then_some((days, amount))
    }

    // ───────────────────────── leavers ─────────────────────────

    /// Has the work of `user` ended (their last working day is over and the
    /// company switches access off then)?
    pub fn access_ended(&self, user: &User, today: &str) -> bool {
        self.settings.hr.deactivate_users_on_exit
            && user.employee_id.is_some_and(|e| self.terminations.iter().any(|t| t.employee_id == Some(e) && !t.exit_date.is_empty() && t.exit_date.as_str() < today))
    }

    /// Leavers whose last day is over: status Terminated, and their users
    /// switched off (never the last administrator).
    pub(crate) fn close_ended_employment(&mut self, today: &str) {
        let ended: Vec<Id> = self
            .terminations
            .iter()
            .filter(|t| !t.exit_date.is_empty() && t.exit_date.as_str() < today)
            .filter_map(|t| t.employee_id)
            .collect();
        for e in &ended {
            if self.get::<Employee>(*e).is_some_and(|x| x.status != EmployeeStatus::Terminated) {
                if let Some(x) = self.get_mut::<Employee>(*e) {
                    x.status = EmployeeStatus::Terminated;
                }
            }
            if !self.settings.hr.deactivate_users_on_exit {
                continue;
            }
            let users: Vec<Id> = self.users.iter().filter(|u| u.active && u.employee_id == Some(*e)).map(|u| u.id).collect();
            for u in users {
                let admins = self.users.iter().filter(|x| x.active && x.role == Role::Admin && !x.password_hash.is_empty()).count();
                let is_admin = self.get::<User>(u).is_some_and(|x| x.role == Role::Admin);
                if is_admin && admins <= 1 {
                    continue;
                }
                if let Some(x) = self.get_mut::<User>(u) {
                    x.active = false;
                }
            }
        }
    }

    /// A recorded termination: the last working day goes onto the employee,
    /// the vacation left is worked out, and the offboarding checklist is
    /// created once.
    fn after_termination(&mut self, ctx: &Ctx, id: Id) {
        let Some(t) = self.get::<Termination>(id).cloned() else { return };
        let Some(eid) = t.employee_id else { return };
        if let Some(e) = self.get_mut::<Employee>(eid) {
            e.exit_date = t.exit_date.clone();
        }
        let year = t.exit_date.get(..4).and_then(|y| y.parse::<i32>().ok()).unwrap_or(2026);
        let left = self.leave_balance(eid, LeaveKind::Vacation, year, &t.exit_date).map_or(0.0, |b| b.left);
        if let Some(x) = self.get_mut::<Termination>(id) {
            x.leave_days_left = left;
        }
        if t.checklist_on.is_empty() {
            self.create_offboarding(ctx, id);
        }
        self.close_ended_employment(&ctx.today);
    }

    /// The offboarding checklist of a termination as tasks: one per line of
    /// the company's checklist, one per asset to return, and the vacation
    /// to plan when it is not paid out.
    fn create_offboarding(&mut self, ctx: &Ctx, termination: Id) -> usize {
        let Some(t) = self.get::<Termination>(termination).cloned() else { return 0 };
        let Some(e) = t.employee_id.and_then(|e| self.get::<Employee>(e)).cloned() else { return 0 };
        let mut items: Vec<(String, String)> = self
            .settings
            .hr
            .offboarding_checklist
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .map(|l| (l, t.exit_date.clone()))
            .collect();
        for a in self.assets.iter().filter(|a| a.assigned_to == Some(e.id) && a.status == AssetStatus::Active) {
            items.push((format!("Return {} {}", a.code, a.name), t.exit_date.clone()));
        }
        if t.unused_leave == ExitLeave::TakeBeforeLeaving && t.leave_days_left > 0.0 {
            items.push((format!("Plan the {} vacation days left before the last day", t.leave_days_left), add_days(&t.notice_date, 7)));
        }
        if items.is_empty() {
            return 0;
        }
        const NAME: &str = "Employee offboarding";
        let project = match self.projects.iter().find(|p| p.name == NAME).map(|p| p.id) {
            Some(p) => p,
            None => self.add(Project {
                name: NAME.into(),
                start_date: ctx.today.clone(),
                status: ProjectStatus::Active,
                description: "Checklists for leavers, created when a termination is recorded.".into(),
                ..Default::default()
            }),
        };
        let n = items.len();
        for (item, due) in items {
            self.add(Task {
                project_id: Some(project),
                title: format!("{item} – {}", e.full_name()),
                assignee_id: e.manager_id,
                due_date: due,
                priority: Priority::Medium,
                status: TaskStatus::Todo,
                description: format!("Offboarding of {} ({}), last working day {}", e.full_name(), e.job_title, t.exit_date),
                ..Default::default()
            });
        }
        if let Some(x) = self.get_mut::<Termination>(termination) {
            x.checklist_on = ctx.today.clone();
        }
        n
    }

    // ───────────────────────── expenses ─────────────────────────

    /// Is the receipt there that this claim needs to be approved?
    pub(crate) fn check_claim_receipt(&self, claim: &ExpenseClaim) -> Result<(), String> {
        let s = &self.settings.hr;
        if !s.receipt_required || claim.kind != ExpenseKind::Receipt || claim.amount <= s.receipt_required_above {
            return Ok(());
        }
        if self.attachments.iter().any(|a| a.record_kind == EntityKind::ExpenseClaim && a.record_id == claim.id) {
            return Ok(());
        }
        Err(format!(
            "{} needs its receipt: claims above {:.2} are approved only with the receipt attached under Documents",
            claim.number, s.receipt_required_above
        ))
    }

    // ───────────────────────── commands ─────────────────────────

    /// The employee record before a save, to record what changed.
    pub(crate) fn before_save_people(&self, kind: EntityKind, record: &Value) -> Option<Employee> {
        if kind != EntityKind::Employee {
            return None;
        }
        let id = record.get("id").and_then(Value::as_u64).filter(|id| *id != 0)?;
        self.get::<Employee>(id).cloned()
    }

    /// After a record of people was saved.
    pub(crate) fn after_save_people(&mut self, ctx: &Ctx, kind: EntityKind, id: Id, is_new: bool, before: Option<Employee>) {
        match kind {
            EntityKind::Employee if !is_new => {
                self.record_change(ctx, id, before);
                self.close_ended_employment(&ctx.today);
            }
            EntityKind::Employment => {
                let Some(entry) = self.get::<Employment>(id).cloned() else { return };
                let Some(eid) = entry.employee_id else { return };
                if is_new && self.employment_of(eid).len() == 1 {
                    if let Some(e) = self.get::<Employee>(eid).cloned() {
                        if !e.hire_date.is_empty() && e.hire_date < entry.valid_from {
                            self.add(Employment { reason: "Terms before the first recorded change".into(), ..Employment::of(&e) });
                        }
                    }
                }
                self.sync_terms(eid, &ctx.today);
            }
            EntityKind::Termination => self.after_termination(ctx, id),
            _ => {}
        }
    }

    /// Before a record of people is deleted; returns the employee whose
    /// terms are to be brought up to date afterwards.
    pub(crate) fn before_delete_people(&mut self, kind: EntityKind, id: Id) -> Option<Id> {
        match kind {
            // The history goes with the employee (if they can be deleted at all).
            EntityKind::Employee => {
                if self.employments.iter().any(|x| x.employee_id == Some(id)) {
                    self.employments.retain(|x| x.employee_id != Some(id));
                }
                None
            }
            EntityKind::Employment => self.get::<Employment>(id).and_then(|x| x.employee_id),
            // A termination taken back: the employee stays.
            EntityKind::Termination => {
                let t = self.get::<Termination>(id).cloned()?;
                let eid = t.employee_id?;
                if let Some(e) = self.get_mut::<Employee>(eid) {
                    if e.exit_date == t.exit_date {
                        e.exit_date.clear();
                        if e.status == EmployeeStatus::Terminated {
                            e.status = EmployeeStatus::Active;
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    pub(crate) fn after_delete_people(&mut self, ctx: &Ctx, employee: Option<Id>) {
        if let Some(e) = employee {
            self.sync_terms(e, &ctx.today);
        }
    }

    /// Who may keep which records of people. `None`: no rule of its own.
    pub(crate) fn authorize_people(&self, user: &User, cmd: &Command) -> Option<Result<(), String>> {
        use EntityKind as E;
        let (kind, id, sent) = match cmd {
            Command::Save { kind, record } => (*kind, record.get("id").and_then(Value::as_u64).filter(|i| *i != 0), Some(record)),
            Command::Delete { kind, id } => (*kind, Some(*id), None),
            _ => return None,
        };
        let hr = matches!(user.role, Role::Admin | Role::Hr);
        match kind {
            E::Employment if !hr => Some(Err("Only HR can change the employment history: pay, hours and contracts".into())),
            E::Termination if !hr => Some(Err("Only HR can record that somebody leaves".into())),
            E::Holiday if !user.role.manages_people() => Some(Err("Only HR and managers can change the holiday calendar".into())),
            E::Attendance | E::Training => {
                let sight = self.sight(user);
                let stored = id.map(|i| match kind {
                    E::Attendance => self.get::<Attendance>(i).and_then(|a| a.employee_id),
                    _ => self.get::<Training>(i).and_then(|t| t.employee_id),
                });
                let sent = sent.map(|r| r.get("employee_id").and_then(Value::as_u64));
                let ok = |e: Option<Id>| (e.is_some() && e == user.employee_id) || (user.role.manages_people() && sight.private(e));
                if stored.into_iter().chain(sent).all(ok) {
                    Some(Ok(()))
                } else {
                    Some(Err("You can only enter and change your own records, and those of your team".into()))
                }
            }
            // A day counted by hand: only HR (the form leaves the switch out for others).
            E::LeaveRequest if !hr => {
                let stored = id.and_then(|i| self.get::<LeaveRequest>(i)).is_some_and(|l| l.manual_days);
                let manual = sent.and_then(|r| r.get("manual_days")).and_then(Value::as_bool).unwrap_or(false);
                (manual && !stored).then(|| Err("Only HR can enter the days of time off by hand".into()))
            }
            _ => None,
        }
    }

    /// What `sight` may see of the records of people (see [`Database::view_of`]).
    pub(crate) fn people_view(&self, d: &mut Database, sight: &Sight) {
        if !sight.sees_everyone() {
            keep(&mut d.employments, |x| sight.sees_pay() || sight.private(x.employee_id));
            keep(&mut d.terminations, |x| sight.private(x.employee_id));
            keep(&mut d.attendance, |x| sight.private(x.employee_id));
            keep(&mut d.trainings, |x| sight.private(x.employee_id));
            if d.terminations.iter().any(|t| t.rehire != Rehire::Unknown || !t.notes.is_empty()) {
                d.terminations = d.terminations.iter().map(|t| Termination { rehire: Rehire::Unknown, notes: String::new(), ..t.clone() }).collect();
            }
        }
        if !sight.sees_pay() && d.employments.iter().any(|x| x.salary != 0.0) {
            d.employments = d.employments.iter().map(|x| Employment { salary: 0.0, ..x.clone() }).collect();
        }
    }

    /// Fields of people records that `sight` does not get.
    pub(crate) fn hidden_people_fields(&self, sight: &Sight, kind: EntityKind) -> Vec<&'static str> {
        match kind {
            EntityKind::Employment if !sight.sees_pay() => vec!["salary"],
            EntityKind::Termination if !sight.sees_everyone() => vec!["rehire", "notes"],
            EntityKind::LeaveRequest if !sight.sees_everyone() => vec!["manual_days"],
            _ => Vec::new(),
        }
    }

    /// Defaults of a new record of people.
    pub(crate) fn people_defaults(&self, kind: EntityKind, today: &str, v: &mut Value) {
        let s = &self.settings.hr;
        match kind {
            EntityKind::Employment => v["valid_from"] = today.into(),
            EntityKind::Termination => {
                v["notice_date"] = today.into();
                v["exit_date"] = period_end(&add_months(today, 1)).into();
                v["unused_leave"] = s.unused_leave_on_exit.as_str().into();
            }
            EntityKind::Holiday => v["date"] = today.into(),
            EntityKind::Attendance => {
                v["date"] = today.into();
                if s.time_tracking == TimeTracking::ClockInOut {
                    v["clock_in"] = "08:00".into();
                    v["clock_out"] = "16:30".into();
                    v["break_minutes"] = 30.into();
                } else {
                    v["hours"] = money::round2(s.weekly_hours / weekdays(&s.work_days).iter().filter(|d| **d).count().max(1) as f64).into();
                }
            }
            EntityKind::Training => v["issued_on"] = today.into(),
            EntityKind::ExpenseClaim => v["km_rate"] = s.mileage_rate.into(),
            _ => {}
        }
    }
}

// ───────────────────────────── self-service ─────────────────────────────

/// Records that every employee keeps for themselves through self-service,
/// whatever their role (Company settings → People → Self-service).
pub const SELF_SERVICE: [EntityKind; 4] = [EntityKind::LeaveRequest, EntityKind::ExpenseClaim, EntityKind::Attendance, EntityKind::Training];

/// What employees change on their own employee record through self-service.
pub const OWN_DETAILS: [&str; 3] = ["phone", "address", "emergency_contact"];

impl HrSettings {
    /// Does self-service cover records of `kind` (the employee's own)?
    pub fn self_service_covers(&self, kind: EntityKind) -> bool {
        use EntityKind as E;
        self.self_service
            && match kind {
                E::LeaveRequest => self.self_service_leave,
                E::ExpenseClaim => self.self_service_expenses,
                E::Attendance => self.self_service_time,
                // Their employment history too, to read (HR keeps it).
                E::Training | E::Payslip | E::Employee | E::Employment => true,
                _ => false,
            }
    }
}

impl Database {
    /// Does `user` keep their own records of `kind` through self-service,
    /// where their role alone would not let them? Only their own: the
    /// checks of one's own records apply as for every employee.
    pub fn self_service(&self, user: &User, kind: EntityKind) -> bool {
        SELF_SERVICE.contains(&kind) && self.self_service_sees(user, kind)
    }

    /// Does `user` get their own records of `kind` through self-service
    /// (those they keep, their payslips, their employee record and its
    /// documents), where their role alone would not give them any?
    pub fn self_service_sees(&self, user: &User, kind: EntityKind) -> bool {
        user.employee_id.is_some() && !user.role.sees(kind) && self.settings.hr.self_service_covers(kind)
    }

    /// May `user` open records of `kind`? Their role says so, or
    /// self-service does (for their own records). Nobody does while its
    /// add-on is switched off.
    pub fn user_sees(&self, user: &User, kind: EntityKind) -> bool {
        self.module_on(kind.module()) && (user.role.sees(kind) || self.self_service_sees(user, kind))
    }

    /// May `user` see this record (its history and comments)? Their role
    /// sees records of `kind`, or self-service gives them this one: their
    /// own employee record, time off, expenses, working time, certificates,
    /// payslips or employment history.
    pub fn sees_record(&self, user: &User, kind: EntityKind, id: Id) -> bool {
        self.module_on(kind.module()) && (user.role.sees(kind) || self.self_service_record(user, kind, id))
    }

    /// May `user` open this one record (its history, say)? Seeing the kind is
    /// not enough: the record must be among those their screen gets, so an
    /// employee does not read the history of a colleague's time off. Admins
    /// also open records that were deleted.
    pub fn may_open_record(&self, user: &User, kind: EntityKind, id: Id) -> bool {
        if user.role == Role::Admin {
            return true;
        }
        self.sees_record(user, kind, id) && self.view_for(Some(user)).get_value(kind, id).is_some()
    }

    /// Is this record the user's own, which self-service gives them where
    /// their role does not?
    pub fn self_service_record(&self, user: &User, kind: EntityKind, id: Id) -> bool {
        let Some(me) = user.employee_id else { return false };
        if !self.self_service_sees(user, kind) {
            return false;
        }
        let owner = match kind {
            EntityKind::Employee => self.get::<Employee>(id).map(|e| e.id),
            _ => self.get_value(kind, id).and_then(|v| v.get("employee_id").and_then(Value::as_u64)),
        };
        owner == Some(me)
    }

    /// Is this record the user's own employee record, which they may keep
    /// their contact details on ([`OWN_DETAILS`])?
    pub fn own_details(&self, user: &User, record: &Value) -> bool {
        let id = record.get("id").and_then(Value::as_u64).filter(|i| *i != 0);
        self.settings.hr.self_service && id.is_some_and(|i| Some(i) == user.employee_id && self.get::<Employee>(i).is_some())
    }

    /// Commands on records the user keeps through self-service: their role
    /// has no access to the module, and whether the records are their own
    /// is checked as for everybody.
    pub(crate) fn self_serves(&self, user: &User, cmd: &Command) -> bool {
        match cmd {
            // Documents of their own employee record too (checked with the document).
            Command::Attach { kind: EntityKind::Employee, .. } => self.self_service_sees(user, EntityKind::Employee),
            Command::Save { kind, .. } | Command::Delete { kind, .. } | Command::Attach { kind, .. } => self.self_service(user, *kind),
            _ => false,
        }
    }
}

/// Keep the records for which `keep` is true (copying only those).
fn keep<T: Clone>(table: &mut Table<T>, wanted: impl Fn(&T) -> bool) {
    if !table.iter().all(&wanted) {
        *table = table.iter().filter(|r| wanted(r)).cloned().collect();
    }
}

/// `HH:MM` → minutes after midnight.
pub fn clock_minutes(s: &str) -> Option<i64> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m) = (h.trim().parse::<i64>().ok()?, m.trim().parse::<i64>().ok()?);
    ((0..=23).contains(&h) && (0..=59).contains(&m)).then_some(h * 60 + m)
}

