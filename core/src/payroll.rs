//! Payroll calculated by JERP from the rules of a country.
//!
//! The rules are data ([`PayrollRules`]): allowances, tax brackets, tax
//! credits and contributions, each with a rate between two limits. Every year
//! gets its own version, and payroll is refused for a month without one
//! instead of using last year's rates. Templates for some countries are in
//! [`payroll_templates`].
//!
//! Without rules, the flat rates of the company settings are used.

use std::collections::HashMap;

use rust_decimal::{Decimal, RoundingStrategy};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::{self, dec, num, SumExact};
use crate::payroll_import::PayrollInput;
use crate::records::Hooks;
use crate::util::*;

/// A month's payroll as calculated, to look at before it is booked.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PayrollRun {
    pub slips: Vec<Payslip>,
    /// What somebody should check first.
    pub notes: Vec<String>,
}

/// One salary to transfer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SalaryTransfer {
    pub payslip: String,
    pub name: String,
    pub account: String,
    pub bank_code: String,
    pub amount: f64,
}

/// What an employee was paid earlier in the tax year.
#[derive(Debug, Clone, Copy, Default)]
struct YearToDate {
    base: Decimal,
    taxable: Decimal,
    tax: Decimal,
}

fn cents(x: Decimal) -> Decimal {
    x.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

impl PayrollRule {
    /// What this line comes to for an amount. `scale` stretches the limits,
    /// to use yearly ones for a part of the year and monthly ones for a year.
    fn of(&self, base: Decimal, scale: Decimal) -> Decimal {
        let from = dec(self.above) * scale;
        if base <= from {
            return Decimal::ZERO;
        }
        let top = if self.up_to > 0.0 { base.min(dec(self.up_to) * scale) } else { base };
        dec(self.amount) * scale + (top - from) * dec(self.rate) / Decimal::ONE_HUNDRED
    }

    /// Months per unit of the limits: 12 turns monthly limits into yearly.
    fn per_year(&self) -> Decimal {
        match self.per {
            RulePeriod::Year => Decimal::ONE,
            RulePeriod::Month => Decimal::from(12),
        }
    }

    /// This month's contribution. Yearly limits count what was paid earlier
    /// in the year, so that a cap is met to the cent.
    fn contribution(&self, base: Decimal, before: Decimal) -> Decimal {
        match self.per {
            RulePeriod::Year => cents(self.of(before + base, Decimal::ONE)) - cents(self.of(before, Decimal::ONE)),
            RulePeriod::Month if base.is_zero() => Decimal::ZERO,
            RulePeriod::Month => cents(self.of(base.max(dec(self.minimum)), Decimal::ONE)),
        }
    }
}

impl PayrollRules {
    fn of_kind(&self, kind: RuleKind) -> impl Iterator<Item = &PayrollRule> {
        self.lines.iter().filter(move |l| l.kind == kind)
    }

    /// The first month of the tax year that `month` is in.
    fn tax_year(&self, month: AccountingPeriod) -> AccountingPeriod {
        let first = self.year_start_month.clamp(1, 12);
        AccountingPeriod { year: if month.month >= first { month.year } else { month.year - 1 }, month: first }
    }

    /// Yearly income tax on `income`, with all yearly limits and amounts
    /// times `part` (the part of the year that has passed), and the allowance
    /// times `allowed`.
    fn income_tax(&self, e: &Employee, income: Decimal, part: Decimal, allowed: Decimal) -> Decimal {
        let mut allowance = dec(e.extra_allowance) * allowed;
        for a in self.of_kind(RuleKind::Allowance) {
            allowance += a.of(income, a.per_year() * allowed);
        }
        let taxable = (income - allowance).max(Decimal::ZERO);
        let tax: Decimal = self.of_kind(RuleKind::Tax).map(|t| t.of(taxable, t.per_year() * part)).sum();
        let credits: Decimal = self.of_kind(RuleKind::Credit).map(|c| c.of(income, c.per_year() * part)).sum::<Decimal>() + dec(e.tax_credit) * part;
        let tax = (tax - credits).max(Decimal::ZERO);
        tax + self.of_kind(RuleKind::Surcharge).map(|s| s.of(tax, s.per_year() * part)).sum::<Decimal>()
    }

    /// The income tax to withhold this month.
    fn withhold(&self, e: &Employee, month: AccountingPeriod, taxable: Decimal, before: &YearToDate) -> Decimal {
        let (one, year) = (Decimal::ONE, Decimal::from(12));
        let start = self.tax_year(month);
        match self.method {
            TaxMethod::Annualised => cents(self.income_tax(e, taxable * year, one, one) / year),
            TaxMethod::Cumulative => {
                let part = Decimal::from(month.months_since(start) + 1) / year;
                cents(self.income_tax(e, before.taxable + taxable, part, part)) - before.tax
            }
            TaxMethod::CumulativeYearly => {
                let from = AccountingPeriod::of_date(&e.hire_date).map_or(start, |h| h.max(start));
                let part = Decimal::from((month.months_since(from) + 1).max(1)) / year;
                (cents(self.income_tax(e, before.taxable + taxable, one, part)) - before.tax).max(Decimal::ZERO)
            }
        }
    }
}

/// Add an amount to the payslip line of that name.
fn add_line(lines: &mut Vec<PayslipLine>, kind: PayLineKind, name: &str, amount: Decimal) {
    match lines.iter_mut().find(|l| l.kind == kind && l.name == name) {
        Some(l) => l.amount = money::add(l.amount, num(amount)),
        None => lines.push(PayslipLine { kind, name: name.to_string(), amount: num(amount) }),
    }
}

impl PayItem {
    /// What it comes to for a month's salary.
    pub fn amount_on(&self, salary: f64) -> f64 {
        num(cents(dec(self.amount) + dec(salary) * dec(self.percent) / Decimal::ONE_HUNDRED))
    }

    /// Is it part of the payroll of this month?
    pub fn applies(&self, month: AccountingPeriod) -> bool {
        let Some(first) = AccountingPeriod::of_date(&self.start_date) else { return false };
        match self.monthly {
            false => month == first,
            true => month >= first && AccountingPeriod::of_date(&self.end_date).is_none_or(|last| month <= last),
        }
    }
}

impl Database {
    /// The pay items of an employee for a month.
    pub(crate) fn pay_items_of(&self, employee: Id, month: AccountingPeriod) -> impl Iterator<Item = &PayItem> {
        self.pay_items.iter().filter(move |p| p.employee_id == Some(employee) && p.applies(month))
    }

    /// The version of an employee's payroll rules for a month. `None`: the
    /// flat rates of the company settings apply.
    fn rules_for(&self, e: &Employee, month: AccountingPeriod) -> Result<Option<&PayrollRules>, String> {
        let chosen = match e.payroll_rules_id {
            Some(id) => self.get::<PayrollRules>(id),
            None => self.payroll_rules.iter().find(|r| r.is_default),
        };
        let Some(name) = chosen.map(|r| r.name.as_str()) else { return Ok(None) };
        let period = |s: &str| AccountingPeriod::of_date(s);
        self.payroll_rules
            .iter()
            .filter(|r| r.name == name && period(&r.valid_from).is_some_and(|from| from <= month))
            .max_by_key(|r| period(&r.valid_from))
            .filter(|r| period(&r.valid_to).is_none_or(|to| month <= to))
            .map(Some)
            .ok_or_else(|| format!("The payroll rules '{name}' have no rates for {month}. Add the rates for that time under Payroll rules first"))
    }

    /// Calculate a month's payroll without booking it.
    pub fn calculate_payroll(&self, period: &str) -> Result<PayrollRun, String> {
        let month = AccountingPeriod::parse(period).ok_or("Period must look like 2026-12")?;
        let mut run = PayrollRun::default();
        let mut inputs = self.payroll_inputs(period)?;
        inputs.sort_by_key(|p| p.employee.id);
        let mut earlier: HashMap<Id, Vec<&Payslip>> = HashMap::new();
        for p in &self.payslips {
            if let Some(e) = p.employee_id {
                earlier.entry(e).or_default().push(p);
            }
        }
        // Employees whose pay earlier in the tax year is not known.
        let mut unknown: Vec<String> = Vec::new();
        for input in inputs {
            let name = input.employee.full_name();
            let paid = earlier.get(&input.employee.id).map_or(&[][..], Vec::as_slice);
            let slip = self.calculate_payslip(month, input, paid, &mut unknown).map_err(|e| format!("{name}: {e}"))?;
            run.slips.push(slip);
        }
        if !unknown.is_empty() {
            let mut names = unknown.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
            if unknown.len() > 5 {
                names += &format!(" and {} more", unknown.len() - 5);
            }
            run.notes.push(format!(
                "There are no payslips for part of the tax year of {names}. If there was earlier pay, enter it on the employee as pay before JERP"
            ));
        }
        if run.slips.is_empty() {
            return Err("No active employees with a salary".into());
        }
        Ok(run)
    }

    fn calculate_payslip(&self, month: AccountingPeriod, input: PayrollInput, earlier: &[&Payslip], unknown: &mut Vec<String>) -> Result<Payslip, String> {
        use PayLineKind::{Deduction, Earning, Employer};
        let e = &input.employee;
        let mut lines = Vec::new();

        // Pay.
        let mut base = dec(input.gross);
        add_line(&mut lines, Earning, "Salary", base);
        if input.unpaid_days > 0.0 {
            let (from, to) = (fmt_iso(month.first_day()), fmt_iso(month.last_day()));
            // The employee's working days of the month, without public holidays.
            let days = match self.employee_days(e, &from, &to) {
                d if d > 0.0 => d,
                _ => working_days(&from, &to),
            };
            let off = dec(money::prorate(e.salary / 12.0, input.unpaid_days, days)).min(base);
            add_line(&mut lines, Earning, &format!("Unpaid leave ({} days)", input.unpaid_days), -off);
            base -= off;
        }
        let salary = base;
        // A leaver's vacation left, when the termination pays it out.
        if let Some((days, amount)) = self.leave_payout(e, month) {
            add_line(&mut lines, Earning, &format!("Vacation not taken ({days} days)"), dec(amount));
            base += dec(amount);
        }
        let (mut tax_free, mut before_tax, mut deducted, mut employer) = (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO);
        for item in self.pay_items_of(e.id, month) {
            let amount = dec(item.amount_on(num(salary)));
            let (sum, kind) = match item.kind {
                PayItemKind::Pay => (&mut base, Earning),
                PayItemKind::TaxFreePay => (&mut tax_free, Earning),
                PayItemKind::DeductionBeforeTax => (&mut before_tax, Deduction),
                PayItemKind::Deduction => (&mut deducted, Deduction),
                PayItemKind::EmployerContribution => (&mut employer, Employer),
            };
            *sum += amount;
            add_line(&mut lines, kind, &item.name, amount);
        }

        // Contributions, then income tax.
        let rules = self.rules_for(e, month)?;
        let mut social = Decimal::ZERO;
        let taxable;
        let tax;
        match rules {
            None => {
                taxable = (base - before_tax).max(Decimal::ZERO);
                tax = dec(money::percent_of(num(taxable), self.settings.income_tax_rate));
                social = dec(money::percent_of(num(base), self.settings.social_security_rate));
                add_line(&mut lines, Deduction, "Social security", social);
            }
            Some(r) => {
                let before = year_to_date(e, r, month, earlier, unknown)?;
                let mut lowers = Decimal::ZERO;
                for line in r.of_kind(RuleKind::Social) {
                    let x = line.contribution(base, before.base);
                    social += x;
                    if line.lowers_tax {
                        lowers += x;
                    }
                    add_line(&mut lines, Deduction, &line.name, x);
                }
                for line in r.of_kind(RuleKind::Employer) {
                    let x = line.contribution(base, before.base);
                    employer += x;
                    add_line(&mut lines, Employer, &line.name, x);
                }
                taxable = (base - before_tax - lowers).max(Decimal::ZERO);
                tax = r.withhold(e, month, taxable, &before);
            }
        }
        add_line(&mut lines, Deduction, "Income tax", tax);

        let (gross, other) = (base + tax_free, before_tax + deducted);
        let net = gross - tax - social - other;
        if net < Decimal::ZERO {
            return Err(format!("the deductions are {:.2} more than the pay. Lower a deduction for this month", -num(net)));
        }
        lines.retain(|l| l.amount != 0.0);
        lines.sort_by_key(|l| l.kind);
        Ok(Payslip {
            employee_id: Some(e.id),
            gross: num(gross),
            income_tax: num(tax),
            social_security: num(social),
            other_deductions: num(other),
            net: num(net),
            employer_contributions: num(employer),
            rules: rules.map(|r| r.title()).unwrap_or_default(),
            contribution_base: num(base),
            taxable: num(taxable),
            details: lines,
            ..Default::default()
        })
    }

    pub(crate) fn run_payroll(&mut self, ctx: &Ctx, period: &str) -> Result<Outcome, String> {
        if self.settings.payroll_by_provider {
            return Err("Payroll is calculated by your payroll provider: import its results. An administrator can change this in Company settings".into());
        }
        // One month however it is written: 2027-01, 2027-01-15 or 2027-01-01T00:00.
        let month = Self::run_month(ctx, period)?;
        self.check_not_run(month)?;
        let run = self.calculate_payroll(period)?;
        self.book_payroll(ctx, month, run.slips)
    }

    pub(crate) fn check_not_run(&self, month: AccountingPeriod) -> Result<(), String> {
        match self.payslips.iter().any(|p| AccountingPeriod::parse(&p.period) == Some(month)) {
            true => Err(format!("Payroll for {month} has already been run")),
            false => Ok(()),
        }
    }

    /// Have the salaries of this month been paid? A payment that was reversed
    /// does not count (as in the payroll integrity check).
    pub fn payroll_is_paid(&self, month: AccountingPeriod) -> bool {
        let reference = format!("PAYROLL-{month}-PAID");
        self.journal_entries.iter().any(|j| j.reference == reference && j.status == DocStatus::Posted && j.reversed_by.is_none())
    }

    /// Take back a payroll that has not been paid, to correct and repeat it.
    pub(crate) fn undo_payroll(&mut self, period: &str) -> Result<Outcome, String> {
        let month = AccountingPeriod::parse(period).ok_or("Period must look like 2026-12")?;
        let at = |p: &Payslip| AccountingPeriod::parse(&p.period);
        if !self.payslips.iter().any(|p| at(p) == Some(month)) {
            return Err(format!("There is no payroll for {month}"));
        }
        if self.payroll_is_paid(month) {
            return Err(format!("The salaries for {month} have been paid. Correct them with a pay item next month"));
        }
        if let Some(later) = self.payslips.iter().filter_map(at).filter(|p| *p > month).max() {
            return Err(format!("The payroll of {later} builds on this one. Undo that one first"));
        }
        let mut journals: Vec<Id> = self.payslips.iter().filter(|p| at(p) == Some(month)).filter_map(|p| p.journal_id).collect();
        journals.sort_unstable();
        journals.dedup();
        for j in journals {
            self.reverse_je(Some(j), &fmt_iso(month.last_day()), &format!("Payroll {month} undone"))?;
        }
        self.payslips.retain(|p| at(p) != Some(month));
        Ok(Outcome::new(format!("Payroll {month} undone"), Some(EntityKind::Payslip), None))
    }

    /// Pay the net salaries of a month that has been run.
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
        let mut msg = format!("Net salaries of {net:.2} paid for {period}");
        // Expense claims go out with the salaries, when the company pays them so.
        let claims = self.claims_with_salaries(month);
        if !claims.is_empty() {
            let total = self.pay_claims(&claims, &date, "Payroll")?;
            msg.push_str(&format!(", with {} expense claim(s) of {total:.2}", claims.len()));
        }
        Ok(Outcome::new(msg, Some(EntityKind::Payslip), None))
    }

    /// The approved expense claims paid with the salaries of `month`: those
    /// dated up to its end, when the company settings pay claims so.
    pub fn claims_with_salaries(&self, month: AccountingPeriod) -> Vec<ExpenseClaim> {
        if self.settings.expense_payout != ExpensePayout::WithSalaries {
            return Vec::new();
        }
        let end = fmt_iso(month.last_day());
        self.expense_claims.iter().filter(|c| c.to_pay() && c.date.as_str() <= end.as_str()).cloned().collect()
    }

    /// The net salaries of a month as a list of transfers.
    pub fn salary_transfers(&self, period: &str) -> Result<Vec<SalaryTransfer>, String> {
        let month = AccountingPeriod::parse(period).ok_or("Period must look like 2026-12")?;
        if self.payroll_is_paid(month) {
            return Err(format!("The salaries for {month} are recorded as paid. A second file could pay them twice"));
        }
        let mut list: Vec<SalaryTransfer> = self
            .payslips
            .iter()
            .filter(|p| p.net > 0.0 && AccountingPeriod::parse(&p.period) == Some(month))
            // Where the payslip says, not to a bank account changed since.
            .map(|p| SalaryTransfer {
                payslip: p.number.clone(),
                name: p.payee.clone(),
                account: p.account.clone(),
                bank_code: p.bank_code.clone(),
                amount: p.net,
            })
            .collect();
        if list.is_empty() {
            return Err(format!("Run payroll for {month} first"));
        }
        // Expense claims paid with the salaries go to the employee's account.
        for c in self.claims_with_salaries(month) {
            let e = c.employee_id.and_then(|e| self.get::<Employee>(e)).cloned().unwrap_or_default();
            list.push(SalaryTransfer { payslip: c.number.clone(), name: e.full_name(), account: e.iban.clone(), bank_code: e.bank_code.clone(), amount: c.amount });
        }
        let missing: Vec<&str> = list.iter().filter(|t| t.account.is_empty()).map(|t| t.name.as_str()).collect();
        if !missing.is_empty() {
            return Err(format!(
                "No bank account was known for {} when the payroll was booked. Enter it on the employee, then undo and repeat the payroll",
                missing.join(", ")
            ));
        }
        list.sort_by_key(|t| t.name.to_lowercase());
        Ok(list)
    }

    /// The salaries of a month as a SEPA credit transfer (ISO 20022
    /// pain.001.001.09), to upload to the company's bank. `now` is the time
    /// of making it.
    pub fn sepa_salaries(&self, period: &str, now: &str) -> Result<String, String> {
        let s = &self.settings;
        if s.currency != "EUR" {
            return Err("SEPA transfers are in euros only. Use the payment list instead".into());
        }
        let company = sepa_company(&s.company_name)?;
        let from = iban(&s.bank_iban).ok_or("Enter a valid IBAN for the company in Company settings")?;
        let transfers = self.salary_transfers(period)?;
        let month = AccountingPeriod::parse(period).map(|m| m.to_string()).unwrap_or_default();
        let now = now.get(..19).ok_or("The time is not valid")?;
        let day = &now[..10];
        let stamp: String = now.chars().filter(char::is_ascii_digit).collect();
        let total = transfers.iter().map(|t| t.amount).sum_exact();
        let head = format!("<NbOfTxs>{}</NbOfTxs><CtrlSum>{total:.2}</CtrlSum>", transfers.len());
        let agent = |tag: &str, bic: &str| match bic.split_whitespace().collect::<String>().to_uppercase() {
            b if b.is_empty() => String::new(),
            b => format!("<{tag}><FinInstnId><BICFI>{b}</BICFI></FinInstnId></{tag}>"),
        };
        let debtor_agent = match agent("DbtrAgt", checked_bic(&s.bank_bic, "the company")?) {
            a if a.is_empty() => "<DbtrAgt><FinInstnId><Othr><Id>NOTPROVIDED</Id></Othr></FinInstnId></DbtrAgt>".into(),
            a => a,
        };
        let mut payments = String::new();
        for t in &transfers {
            let to = iban(&t.account).ok_or_else(|| format!("The IBAN of {} is not valid", t.name))?;
            payments += &format!(
                "<CdtTrfTxInf><PmtId><EndToEndId>{}</EndToEndId></PmtId><Amt><InstdAmt Ccy=\"EUR\">{:.2}</InstdAmt></Amt>{}<Cdtr><Nm>{}</Nm></Cdtr><CdtrAcct><Id><IBAN>{to}</IBAN></Id></CdtrAcct><RmtInf><Ustrd>Salary {month}</Ustrd></RmtInf></CdtTrfTxInf>\n",
                sepa_text(&t.payslip),
                t.amount,
                agent("CdtrAgt", checked_bic(&t.bank_code, &t.name)?),
                sepa_text(&t.name),
            );
        }
        Ok(format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Document xmlns=\"urn:iso:std:iso:20022:tech:xsd:pain.001.001.09\"><CstmrCdtTrfInitn>\n\
<GrpHdr><MsgId>SALARY-{stamp}</MsgId><CreDtTm>{now}</CreDtTm>{head}<InitgPty><Nm>{company}</Nm></InitgPty></GrpHdr>\n\
<PmtInf><PmtInfId>SALARY-{month}-{stamp}</PmtInfId><PmtMtd>TRF</PmtMtd>{head}<PmtTpInf><SvcLvl><Cd>SEPA</Cd></SvcLvl><CtgyPurp><Cd>SALA</Cd></CtgyPurp></PmtTpInf>\
<ReqdExctnDt><Dt>{day}</Dt></ReqdExctnDt><Dbtr><Nm>{company}</Nm></Dbtr><DbtrAcct><Id><IBAN>{from}</IBAN></Id></DbtrAcct>{debtor_agent}<ChrgBr>SLEV</ChrgBr>\n{payments}</PmtInf>\n\
</CstmrCdtTrfInitn></Document>\n"
        ))
    }
}

/// What was paid since the tax year began, and before JERP was used.
fn year_to_date(e: &Employee, r: &PayrollRules, month: AccountingPeriod, earlier: &[&Payslip], unknown: &mut Vec<String>) -> Result<YearToDate, String> {
    let start = r.tax_year(month);
    let mut sum = YearToDate::default();
    let mut paid = 0;
    for p in earlier {
        let Some(at) = AccountingPeriod::parse(&p.period) else { continue };
        if at > month {
            return Err(format!("{at} has already been paid, and this month would change it. Run the months in order"));
        }
        if at >= start && at < month {
            // Payslips without rules do not say what was taxable.
            let of = |x: f64| dec(if p.rules.is_empty() { p.gross } else { x });
            sum.base += of(p.contribution_base);
            sum.taxable += of(p.taxable);
            sum.tax += dec(p.income_tax);
            paid += 1;
        }
    }
    if e.opening_year.trim() == start.year.to_string() {
        sum.base += dec(e.opening_gross);
        sum.taxable += dec(e.opening_taxable);
        sum.tax += dec(e.opening_tax);
        return Ok(sum);
    }
    let yearly = |l: &PayrollRule| l.per == RulePeriod::Year && matches!(l.kind, RuleKind::Social | RuleKind::Employer);
    let hired = AccountingPeriod::of_date(&e.hire_date).map_or(start, |h| h.max(start));
    let known_from = match r.method {
        // An earlier employer in the same year counts too.
        TaxMethod::Cumulative => start,
        TaxMethod::CumulativeYearly => hired,
        TaxMethod::Annualised if r.lines.iter().any(yearly) => hired,
        TaxMethod::Annualised => month,
    };
    if paid < month.months_since(known_from) {
        unknown.push(e.full_name());
    }
    Ok(sum)
}

/// An IBAN without spaces, if its check digits are right.
pub fn iban(s: &str) -> Option<String> {
    let s: String = s.split_whitespace().collect::<String>().to_uppercase();
    let b = s.as_bytes();
    if !(15..=34).contains(&b.len()) || !b.iter().all(u8::is_ascii_alphanumeric) || !b[..2].iter().all(u8::is_ascii_uppercase) || !b[2..4].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let rest = b[4..].iter().chain(&b[..4]).fold(0u32, |r, c| match c {
        b'0'..=b'9' => (r * 10 + u32::from(c - b'0')) % 97,
        c => (r * 100 + u32::from(c - b'A') + 10) % 97,
    });
    (rest == 1).then_some(s)
}

pub(crate) fn checked_bic<'a>(bic: &'a str, whose: &str) -> Result<&'a str, String> {
    let b: String = bic.split_whitespace().collect();
    match matches!(b.len(), 0 | 8 | 11) && b.bytes().all(|c| c.is_ascii_alphanumeric()) {
        true => Ok(bic),
        false => Err(format!("The BIC of {whose} is not valid. Leave it empty or enter 8 or 11 characters")),
    }
}

/// The company's name as a SEPA file names it: a file without one is
/// refused by the bank.
pub(crate) fn sepa_company(name: &str) -> Result<String, String> {
    match sepa_text(name) {
        n if n.trim().is_empty() => Err("Enter the company name in Company settings".into()),
        n => Ok(n),
    }
}

/// A text in the characters that every SEPA bank accepts, up to 70 of them.
pub(crate) fn sepa_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '/' | '-' | '?' | ':' | '(' | ')' | '.' | ',' | '\'' | '+' | ' ' => out.push(c),
            'ä' | 'æ' => out += "ae",
            'ö' | 'ø' | 'œ' => out += "oe",
            'ü' => out += "ue",
            'Ä' | 'Æ' => out += "Ae",
            'Ö' | 'Ø' | 'Œ' => out += "Oe",
            'Ü' => out += "Ue",
            'ß' => out += "ss",
            'á' | 'à' | 'â' | 'ã' | 'å' | 'ą' | 'ă' => out.push('a'),
            'Á' | 'À' | 'Â' | 'Ã' | 'Å' | 'Ą' => out.push('A'),
            'é' | 'è' | 'ê' | 'ë' | 'ę' | 'ě' => out.push('e'),
            'É' | 'È' | 'Ê' | 'Ë' | 'Ę' | 'Ě' => out.push('E'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'Í' | 'Ì' | 'Î' | 'Ï' | 'İ' => out.push('I'),
            'ı' => out.push('i'),
            'ó' | 'ò' | 'ô' | 'õ' | 'ő' => out.push('o'),
            'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ő' => out.push('O'),
            'ú' | 'ù' | 'û' | 'ů' | 'ű' => out.push('u'),
            'Ú' | 'Ù' | 'Û' | 'Ů' | 'Ű' => out.push('U'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'Ç' | 'Ć' | 'Č' => out.push('C'),
            'ñ' | 'ń' | 'ň' => out.push('n'),
            'Ñ' | 'Ń' | 'Ň' => out.push('N'),
            'ł' => out.push('l'),
            'Ł' => out.push('L'),
            'ś' | 'š' | 'ş' | 'ș' => out.push('s'),
            'Ś' | 'Š' | 'Ş' | 'Ș' => out.push('S'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'Ź' | 'Ż' | 'Ž' => out.push('Z'),
            'ý' | 'ÿ' => out.push('y'),
            'Ý' => out.push('Y'),
            'ř' => out.push('r'),
            'Ř' => out.push('R'),
            'ğ' => out.push('g'),
            'Ğ' => out.push('G'),
            'ď' | 'đ' => out.push('d'),
            'Ď' | 'Đ' => out.push('D'),
            'ť' | 'ț' | 'ţ' => out.push('t'),
            'Ť' | 'Ț' => out.push('T'),
            '&' => out.push('+'),
            _ => out.push(' '),
        }
    }
    out.chars().take(70).collect::<String>().trim().to_string()
}

// ───────────────────────────── templates ─────────────────────────────

fn rule(kind: RuleKind, per: RulePeriod, name: &str, above: f64, up_to: f64, rate: f64, amount: f64) -> PayrollRule {
    PayrollRule { name: name.into(), kind, per, above, up_to, rate, amount, ..Default::default() }
}

/// Tax brackets from `(from, rate)` pairs; each ends where the next begins.
fn brackets(steps: &[(f64, f64)]) -> Vec<PayrollRule> {
    let ends = steps.iter().skip(1).map(|s| s.0).chain([0.0]);
    steps.iter().zip(ends).map(|((from, rate), to)| rule(RuleKind::Tax, RulePeriod::Year, "Income tax", *from, to, *rate, 0.0)).collect()
}

/// Payroll rules to start from. The amounts are those published by the tax
/// authorities named in `source`; somebody who knows the country's payroll
/// has to check them before use.
pub fn payroll_templates() -> Vec<PayrollRules> {
    use RuleKind::{Allowance, Employer, Social};
    use RulePeriod::{Month, Year};
    let mut all = vec![PayrollRules {
        name: "United Kingdom (not Scotland)".into(),
        country: "United Kingdom".into(),
        valid_from: "2026-04-01".into(),
        valid_to: "2027-03-31".into(),
        method: TaxMethod::Cumulative,
        year_start_month: 4,
        source: "GOV.UK, Rates and thresholds for employers 2026 to 2027: tax code 1257L, National Insurance category A. Not included: Scottish rates, student loans, Employment Allowance, statutory pay.".into(),
        lines: [
            vec![rule(Allowance, Year, "Personal allowance", 0.0, 0.0, 0.0, 12_570.0)],
            brackets(&[(0.0, 20.0), (37_700.0, 40.0), (125_140.0, 45.0)]),
            vec![
                rule(Social, Month, "National Insurance", 1_048.0, 4_189.0, 8.0, 0.0),
                rule(Social, Month, "National Insurance", 4_189.0, 0.0, 2.0, 0.0),
                rule(Employer, Month, "Employer National Insurance", 417.0, 0.0, 15.0, 0.0),
            ],
        ]
        .concat(),
        ..Default::default()
    }];

    // Where the brackets begin in the percentage method tables of Publication
    // 15-T (standard withholding), and the amount of line 1g.
    type Starts = [f64; 7];
    let single = "United States (single)";
    let joint = "United States (married filing jointly)";
    let head = "United States (head of household)";
    type Status = (&'static str, f64, Starts);
    let years: [(u32, f64, [Status; 3]); 2] = [
        (
            2026,
            184_500.0,
            [
                (single, 8_600.0, [7_500.0, 19_900.0, 57_900.0, 113_200.0, 209_275.0, 263_725.0, 648_100.0]),
                (joint, 12_900.0, [19_300.0, 44_100.0, 120_100.0, 230_700.0, 422_850.0, 531_750.0, 788_000.0]),
                (head, 8_600.0, [15_550.0, 33_250.0, 83_000.0, 121_250.0, 217_300.0, 271_750.0, 656_150.0]),
            ],
        ),
        (
            2027,
            192_300.0,
            [
                (single, 8_600.0, [8_000.0, 20_800.0, 60_025.0, 117_125.0, 216_325.0, 272_550.0, 669_375.0]),
                (joint, 12_900.0, [20_300.0, 45_900.0, 124_350.0, 238_550.0, 436_950.0, 549_400.0, 813_950.0]),
                (head, 8_600.0, [16_325.0, 34_575.0, 85_975.0, 125_425.0, 224_625.0, 280_875.0, 677_675.0]),
            ],
        ),
    ];
    const RATES: [f64; 7] = [10.0, 12.0, 22.0, 24.0, 32.0, 35.0, 37.0];
    for (year, wage_base, statuses) in years {
        for (name, allowance, starts) in statuses {
            let steps: Vec<(f64, f64)> = starts.into_iter().zip(RATES).collect();
            all.push(PayrollRules {
                name: name.into(),
                country: "United States".into(),
                valid_from: format!("{year}-01-01"),
                valid_to: format!("{year}-12-31"),
                method: TaxMethod::Annualised,
                year_start_month: 1,
                source: format!("IRS Publications 15 and 15-T ({year}), Form W-4 from 2020 or later with the box in step 2 not checked. Federal only: add the taxes and unemployment insurance of the state."),
                lines: [
                    vec![rule(Allowance, Year, "Withholding allowance", 0.0, 0.0, 0.0, allowance)],
                    brackets(&steps),
                    vec![
                        rule(Social, Year, "Social Security", 0.0, wage_base, 6.2, 0.0),
                        rule(Social, Year, "Medicare", 0.0, 0.0, 1.45, 0.0),
                        rule(Social, Year, "Additional Medicare Tax", 200_000.0, 0.0, 0.9, 0.0),
                        rule(Employer, Year, "Employer Social Security", 0.0, wage_base, 6.2, 0.0),
                        rule(Employer, Year, "Employer Medicare", 0.0, 0.0, 1.45, 0.0),
                        rule(Employer, Year, "Federal unemployment tax", 0.0, 7_000.0, 0.6, 0.0),
                    ],
                ]
                .concat(),
                ..Default::default()
            });
        }
    }

    all.push(PayrollRules {
        name: "China (residents)".into(),
        country: "China".into(),
        valid_from: "2026-01-01".into(),
        valid_to: "2026-12-31".into(),
        method: TaxMethod::CumulativeYearly,
        year_start_month: 1,
        source: "Comprehensive income of residents, as summarised by a tax firm in July 2026. Social insurance and the housing fund differ by city: add their rates with the city's lowest and highest base, and mark what employees pay as lowering the tax.".into(),
        lines: [
            vec![rule(Allowance, Year, "Standard deduction", 0.0, 0.0, 0.0, 60_000.0)],
            brackets(&[(0.0, 3.0), (36_000.0, 10.0), (144_000.0, 20.0), (300_000.0, 25.0), (420_000.0, 30.0), (660_000.0, 35.0), (960_000.0, 45.0)]),
        ]
        .concat(),
        ..Default::default()
    });
    all
}
