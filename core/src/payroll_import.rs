//! Payroll calculated by a payroll provider, in any country.
//!
//! Every country has its own payroll rules, and every provider its own files.
//! What they all report per employee is the same: gross pay, what is withheld,
//! net pay and what the employer pays on top. JERP hands the provider the
//! month's inputs ([`Database::payroll_inputs`]), reads the result from a
//! table ([`Database::read_payroll`]), checks that every line adds up, and
//! books it like its own payroll.

use std::collections::{HashMap, HashSet};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::{self, SumExact};
use crate::ops::{parse_amount, split_csv};
use crate::util::*;

/// One employee of a provider's payroll.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PayrollLine {
    pub employee_id: Id,
    pub name: String,
    pub gross: f64,
    pub income_tax: f64,
    pub social_security: f64,
    pub other_deductions: f64,
    pub net: f64,
    /// Paid by the employer on top of the gross pay.
    pub employer_contributions: f64,
}

/// A provider's payroll as read, to look at before it is booked.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PayrollFile {
    pub lines: Vec<PayrollLine>,
    /// What somebody should check: missing columns or employees.
    pub notes: Vec<String>,
    /// Employees paid this month who are not in the file.
    pub missing: Vec<String>,
}

/// What a provider needs to know about an employee for one month.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PayrollInput {
    pub employee: Employee,
    /// The month's part of the annual salary, by calendar days for joiners
    /// and leavers.
    pub gross: f64,
    /// Working days of approved time off in the month.
    pub vacation_days: f64,
    pub sick_days: f64,
    pub unpaid_days: f64,
    pub other_days: f64,
    /// Bonuses, benefits and deductions of the month, with their amounts.
    pub items: Vec<(PayItem, f64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Column {
    Employee,
    Gross,
    Tax,
    Social,
    Other,
    Net,
    Employer,
    /// The month the file is for, if it says.
    Period,
    Currency,
}

/// The names of the columns, in lower case without spaces and signs.
const COLUMNS: [(Column, &[&str]); 9] = [
    (
        Column::Period,
        &["period", "month", "payperiod", "payrollperiod", "payrollmonth", "abrechnungsmonat", "abrechnungszeitraum", "monat", "periode", "mois", "mes", "periodo", "maand", "mese"],
    ),
    (Column::Currency, &["currency", "currencycode", "ccy", "wahrung", "währung", "devise", "moneda", "valuta", "moeda", "divisa"]),
    (
        Column::Employee,
        &[
            "employeeno", "employeenumber", "employeeid", "employeecode", "staffno", "staffnumber", "staffid", "personnelno", "personnelnumber",
            "payrollno", "payrollnumber", "personalnummer", "personalnr", "persnr", "matricule", "numeroempleado", "numerodeempleado", "codigoempleado",
            "personeelsnummer", "matricola", "numerofuncionario",
        ],
    ),
    (
        Column::Gross,
        &[
            "gross", "grosspay", "grosssalary", "grosswages", "totalgross", "grossearnings", "brutto", "bruttolohn", "bruttogehalt", "gesamtbrutto",
            "brut", "salairebrut", "totalbrut", "bruto", "salariobruto", "totaldevengado", "brutoloon", "lordo", "retribuzionelorda",
        ],
    ),
    (
        Column::Tax,
        &[
            "incometax", "tax", "taxwithheld", "withholdingtax", "wagetax", "payrolltax", "paye", "lohnsteuer", "steuer", "steuern", "impot",
            "impotsurlerevenu", "prelevementalasource", "irpf", "irs", "loonheffing", "loonbelasting", "irpef",
        ],
    ),
    (
        Column::Social,
        &[
            "socialsecurity", "employeesocialsecurity", "socialcontributions", "employeecontributions", "nationalinsurance", "employeeni",
            "sozialversicherung", "svanteilan", "cotisationssalariales", "seguridadsocial", "segurancasocial", "socialepremies", "inps",
        ],
    ),
    (
        Column::Other,
        &["otherdeductions", "deductions", "sonstigeabzuge", "sonstigeabzüge", "autresretenues", "otrasdeducciones", "overigeinhoudingen", "altretrattenute"],
    ),
    (
        Column::Net,
        &["net", "netpay", "netsalary", "netwages", "takehomepay", "netto", "nettolohn", "auszahlungsbetrag", "netapayer", "neto", "liquido", "liquidoapercibir", "nettoloon"],
    ),
    (
        Column::Employer,
        &[
            "employercontributions", "employercosts", "employercost", "employersocialsecurity", "employertaxes", "employerni", "arbeitgeberanteil",
            "svanteilag", "cotisationspatronales", "seguridadsocialempresa", "werkgeverslasten", "contributidatore",
        ],
    ),
];

/// A file as it was booked: the same file is not booked for two months.
fn file_fingerprint(csv: &str) -> String {
    use sha2::{Digest, Sha256};
    let text: String = csv.trim_start_matches('\u{feff}').lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n");
    Sha256::digest(text.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The month of `2026-12`, `12/2026`, `12.2026`, `2026/12`, `Dec 2026` or a date.
fn month_of(s: &str) -> Option<AccountingPeriod> {
    if let Some(m) = AccountingPeriod::parse(s) {
        return Some(m);
    }
    let lower = s.to_lowercase();
    let numbers: Vec<&str> = lower.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).collect();
    const NAMES: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let named = NAMES.iter().position(|n| lower.contains(n)).map(|i| i as u32 + 1);
    let (year, month): (i32, u32) = match (numbers.as_slice(), named) {
        ([y], Some(m)) if y.len() == 4 => (y.parse().ok()?, m),
        ([a, b], None) if a.len() == 4 && b.len() <= 2 => (a.parse().ok()?, b.parse().ok()?),
        ([a, b], None) if b.len() == 4 && a.len() <= 2 => (b.parse().ok()?, a.parse().ok()?),
        _ => return None,
    };
    AccountingPeriod::parse(&format!("{year:04}-{month:02}"))
}

/// `Gross pay (EUR)` → `grosspay`.
fn plain(header: &str) -> String {
    let header = header.split(['(', '[']).next().unwrap_or("");
    header
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| match c {
            'é' | 'è' | 'ê' => 'e',
            'ô' | 'ó' => 'o',
            'á' | 'à' | 'â' | 'ã' => 'a',
            'í' | 'ì' => 'i',
            'ú' | 'ù' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// An employee number as compared: spreadsheets drop zeros in front.
fn number_key(s: &str) -> String {
    let s = s.trim().trim_start_matches('\'').to_lowercase();
    match s.trim_start_matches('0') {
        "" => s,
        t => t.to_string(),
    }
}

impl Database {
    /// Everyone employed for at least one day of the month and having a
    /// salary or a pay item, with the month's gross pay: pro rata by calendar days for
    /// joiners and leavers. Leavers count up to their exit date, so earlier
    /// months can still be run after they left.
    pub(crate) fn payroll_staff(&self, month: AccountingPeriod) -> Vec<(Employee, f64)> {
        let (start, end) = (fmt_iso(month.first_day()), fmt_iso(month.last_day()));
        let days_in_month = (days_between(&start, &end) + 1) as f64;
        self.employees
            .iter()
            .filter(|e| e.hire_date.is_empty() || e.hire_date <= end)
            .filter(|e| match e.status {
                EmployeeStatus::Terminated => !e.exit_date.is_empty() && e.exit_date >= start,
                _ => e.exit_date.is_empty() || e.exit_date >= start,
            })
            .filter_map(|e| {
                let from = if e.hire_date > start { &e.hire_date } else { &start };
                let to = if !e.exit_date.is_empty() && e.exit_date < end { &e.exit_date } else { &end };
                // Exact decimal arithmetic: salary × worked days / (12 × days
                // in month), by the salary valid on each day (see `hr`).
                let (gross, salary) = self.month_pay(e, from, to, days_in_month);
                if salary <= 0.0 && gross <= 0.0 && self.pay_items_of(e.id, month).next().is_none() {
                    return None;
                }
                // The month's salary counts for unpaid leave and percentages.
                Some((Employee { salary, ..e.clone() }, gross))
            })
            .collect()
    }

    /// The inputs of a month for the payroll provider.
    pub fn payroll_inputs(&self, period: &str) -> Result<Vec<PayrollInput>, String> {
        let month = AccountingPeriod::parse(period).ok_or("Period must look like 2026-12")?;
        let (start, end) = (fmt_iso(month.first_day()), fmt_iso(month.last_day()));
        let mut inputs: Vec<PayrollInput> =
            self.payroll_staff(month).into_iter().map(|(employee, gross)| PayrollInput { employee, gross, ..Default::default() }).collect();
        let at: HashMap<Id, usize> = inputs.iter().enumerate().map(|(i, p)| (p.employee.id, i)).collect();
        for l in self.leave_requests.iter().filter(|l| l.status == Approval::Approved) {
            let Some(i) = l.employee_id.and_then(|e| at.get(&e)) else { continue };
            let last = if l.end_date.is_empty() { &l.start_date } else { &l.end_date };
            let (from, to) = ((&l.start_date).max(&start), last.min(&end));
            if from > to {
                continue;
            }
            let all = working_days(&l.start_date, last);
            // A request may count fewer days than its working days (half a
            // day, a public holiday): this month gets its share.
            let days = if all > 0.0 { money::round2(l.days * working_days(from, to) / all) } else { l.days };
            let p = &mut inputs[*i];
            let sum = match l.kind {
                LeaveKind::Vacation => &mut p.vacation_days,
                LeaveKind::Sick => &mut p.sick_days,
                LeaveKind::Unpaid => &mut p.unpaid_days,
                // Absent is only what colleagues see, never stored.
                LeaveKind::Parental | LeaveKind::Other | LeaveKind::TimeInLieu | LeaveKind::Absent => &mut p.other_days,
            };
            *sum = money::add(*sum, days);
        }
        for p in &mut inputs {
            p.items = self.pay_items_of(p.employee.id, month).map(|i| (i.clone(), i.amount_on(p.gross))).collect();
        }
        inputs.sort_by_cached_key(|p| p.employee.full_name().to_lowercase());
        Ok(inputs)
    }

    /// Read a provider's payroll: a table with a header line and one line per
    /// employee. Refused as a whole if anything is unclear.
    pub fn read_payroll(&self, period: &str, csv: &str) -> Result<PayrollFile, String> {
        let month = AccountingPeriod::parse(period).ok_or("Period must look like 2026-12")?;
        let mut rows = csv.trim_start_matches('\u{feff}').lines().enumerate().filter(|(_, l)| !l.trim().is_empty());
        let (_, head) = rows.next().ok_or("Choose the provider's file or paste its table first")?;
        let sep = [';', '\t', ','].into_iter().max_by_key(|s| split_csv(head, *s).len()).unwrap_or(',');
        let mut at: HashMap<Column, usize> = HashMap::new();
        let mut unused = Vec::new();
        for (i, name) in split_csv(head, sep).iter().enumerate() {
            let key = plain(name);
            match COLUMNS.iter().find(|(_, names)| names.contains(&key.as_str())) {
                Some((column, _)) => {
                    if at.insert(*column, i).is_some() {
                        return Err(format!("Two columns could be the same amount ('{name}'). Rename the one that does not count"));
                    }
                }
                None if key.is_empty() || key.contains("name") => {}
                None => unused.push(name.clone()),
            }
        }
        let missing: Vec<&str> = [(Column::Employee, "Employee no."), (Column::Gross, "Gross"), (Column::Net, "Net")]
            .iter()
            .filter(|(c, _)| !at.contains_key(c))
            .map(|(_, n)| *n)
            .collect();
        if !missing.is_empty() {
            return Err(format!("The first line must name the columns. Missing: {}", missing.join(", ")));
        }
        let mut notes = Vec::new();
        if !unused.is_empty() {
            notes.push(format!("Columns not used: {}", unused.join(", ")));
        }
        for (column, name) in [(Column::Tax, "income tax"), (Column::Social, "social security"), (Column::Employer, "employer contributions")] {
            if !at.contains_key(&column) {
                notes.push(format!("There is no column for {name}"));
            }
        }

        let mut by_number: HashMap<String, Vec<&Employee>> = HashMap::new();
        for e in self.employees.iter().filter(|e| !e.employee_no.trim().is_empty()) {
            by_number.entry(number_key(&e.employee_no)).or_default().push(e);
        }
        let mut lines: Vec<PayrollLine> = Vec::new();
        let mut seen = HashSet::new();
        for (n, row) in rows {
            let cells = split_csv(row, sep);
            let cell = |c: Column| at.get(&c).and_then(|i| cells.get(*i)).map_or("", |s| s.trim());
            let number = cell(Column::Employee);
            let e = match by_number.get(&number_key(number)).map(Vec::as_slice) {
                Some([e]) => *e,
                Some(_) => return Err(format!("Line {}: more than one employee has the number {number}", n + 1)),
                // The totals below the table.
                None if cells.iter().any(|c| ["total", "sum", "gesamt"].iter().any(|t| c.to_lowercase().starts_with(t))) => continue,
                None if number.is_empty() => return Err(format!("Line {}: there is no employee number", n + 1)),
                None => return Err(format!("Line {}: no employee has the number {number}", n + 1)),
            };
            if let Some(p) = Some(cell(Column::Period)).filter(|p| !p.is_empty()) {
                match month_of(p) {
                    Some(m) if m == month => {}
                    Some(m) => return Err(format!("Line {}: this file is for {m}, not for {month}. Choose that month, or the right file", n + 1)),
                    None => return Err(format!("Line {}: '{p}' is not a month. Write it as {month}", n + 1)),
                }
            }
            let currency = cell(Column::Currency);
            if !currency.is_empty() && !currency.eq_ignore_ascii_case(self.settings.currency.trim()) {
                return Err(format!(
                    "Line {}: the amounts are in {currency}, the company's books in {}. Ask the provider for the amounts in {}",
                    n + 1,
                    self.settings.currency,
                    self.settings.currency
                ));
            }
            if !seen.insert(e.id) {
                return Err(format!("Line {}: {} is listed twice. Put each employee on one line", n + 1, e.full_name()));
            }
            let amount = |c: Column| match cell(c) {
                "" | "-" => Ok(0.0),
                // `350.00-`, as some payroll programs write negative amounts.
                t => match t.strip_suffix('-') {
                    Some(t) => parse_amount(t).map(|x| -x),
                    None => parse_amount(t),
                }
                .ok_or_else(|| format!("Line {}: '{t}' is not an amount", n + 1)),
            };
            lines.push(PayrollLine {
                employee_id: e.id,
                name: e.full_name(),
                gross: amount(Column::Gross)?,
                income_tax: amount(Column::Tax)?,
                social_security: amount(Column::Social)?,
                other_deductions: amount(Column::Other)?,
                net: amount(Column::Net)?,
                employer_contributions: amount(Column::Employer)?,
            });
        }
        if lines.is_empty() {
            return Err("There are no employees below the header line".into());
        }
        // Some programs list deductions as negative amounts.
        let deductions = |l: &PayrollLine| [l.income_tax, l.social_security, l.other_deductions];
        let all: Vec<f64> = lines.iter().flat_map(deductions).filter(|x| *x != 0.0).collect();
        if !all.is_empty() && all.iter().all(|x| *x < 0.0) {
            for l in &mut lines {
                (l.income_tax, l.social_security, l.other_deductions) = (-l.income_tax, -l.social_security, -l.other_deductions);
            }
        }
        let mut rest = 0;
        for l in &mut lines {
            if l.gross < 0.0 || l.net < 0.0 || l.employer_contributions < 0.0 || l.other_deductions < 0.0 {
                return Err(format!("{}: gross, net, other deductions and employer contributions cannot be negative. Settle it with the provider and enter it as a journal entry", l.name));
            }
            let left = money::sum([l.gross, -l.income_tax, -l.social_security, -l.other_deductions, -l.net]);
            if money::same(left, 0.0) {
                continue;
            }
            if !at.contains_key(&Column::Other) && left > 0.0 && l.income_tax >= 0.0 && l.social_security >= 0.0 {
                l.other_deductions = left;
                rest += 1;
                continue;
            }
            return Err(format!(
                "{}: gross {:.2} minus deductions {:.2} is not the net pay of {:.2}. Add tax-free payments to the gross pay, and everything withheld to a deduction",
                l.name,
                l.gross,
                deductions(l).into_iter().sum_exact(),
                l.net
            ));
        }
        if rest > 0 {
            notes.push(format!("For {rest} employee(s), what is missing between gross and net pay is booked as other deductions"));
        }
        let missing: Vec<String> = self.payroll_staff(month).iter().filter(|(e, _)| !seen.contains(&e.id)).map(|(e, _)| e.full_name()).collect();
        if !missing.is_empty() {
            notes.push(format!("Not in the file: {}", missing.join(", ")));
        }
        Ok(PayrollFile { lines, notes, missing })
    }

    /// Book a provider's payroll.
    /// `partial`: the employees missing in the file are not paid this month.
    pub(crate) fn import_payroll(&mut self, ctx: &Ctx, period: &str, csv: &str, partial: bool) -> Result<Outcome, String> {
        if !self.settings.payroll_by_provider {
            return Err("Payroll is calculated by JERP. To import it, choose a payroll provider in Company settings".into());
        }
        let month = Self::run_month(ctx, period)?;
        let file = self.read_payroll(period, csv)?;
        if !partial && !file.missing.is_empty() {
            return Err(format!(
                "Not in the file: {}. Import the complete file, or confirm that they are not paid this month",
                file.missing.join(", ")
            ));
        }
        let fingerprint = file_fingerprint(csv);
        if let Some(p) = self.payslips.iter().find(|p| p.import_fingerprint == fingerprint) {
            return Err(format!("This file has been booked already, for {}. Choose the file of {month}", p.period));
        }
        let slips = file
            .lines
            .into_iter()
            .map(|l| Payslip {
                employee_id: Some(l.employee_id),
                gross: l.gross,
                income_tax: l.income_tax,
                social_security: l.social_security,
                other_deductions: l.other_deductions,
                net: l.net,
                employer_contributions: l.employer_contributions,
                by_provider: true,
                import_fingerprint: fingerprint.clone(),
                ..Default::default()
            })
            .collect();
        self.book_payroll(ctx, month, slips)
    }

    /// Store the payslips of a month and post them as one journal entry.
    pub(crate) fn book_payroll(&mut self, ctx: &Ctx, month: AccountingPeriod, slips: Vec<Payslip>) -> Result<Outcome, String> {
        let period = month.to_string();
        self.check_not_run(month)?;
        let end = fmt_iso(month.last_day());
        let total = |f: fn(&Payslip) -> f64| slips.iter().map(f).sum_exact();
        let (gross, net) = (total(|p| p.gross), total(|p| p.net));
        let (tax, social, other) = (total(|p| p.income_tax), total(|p| p.social_security), total(|p| p.other_deductions));
        let employer = total(|p| p.employer_contributions);
        let social = money::add(social, employer);
        // More can be paid back than withheld at the end of a tax year.
        let owed = |account: Id, x: f64| if x < 0.0 { (account, -x, 0.0) } else { (account, 0.0, x) };
        let mut lines = vec![(self.acct("6000")?, gross, 0.0)];
        if employer > 0.0 {
            lines.push((self.standard_acct("6050")?, employer, 0.0));
        }
        lines.extend([owed(self.acct("2200")?, tax), owed(self.acct("2210")?, social)]);
        if other > 0.0 {
            lines.push((self.standard_acct("2220")?, 0.0, other));
        }
        lines.push((self.acct("2300")?, 0.0, net));
        let journal_id = self.post_je(&end, &format!("Payroll {period}"), "Payroll", &format!("PAYROLL-{period}"), lines)?;
        let count = slips.len();
        for p in slips {
            // Paid to the account the employee has now, whatever is changed later.
            let e = p.employee_id.and_then(|e| self.get::<Employee>(e)).cloned().unwrap_or_default();
            let (payee, account, bank_code) = (e.full_name(), e.iban.trim().to_string(), e.bank_code.trim().to_string());
            self.add(Payslip { period: period.clone(), date: end.clone(), run_by: ctx.user.clone(), journal_id, payee, account, bank_code, ..p });
        }
        Ok(Outcome::new(format!("Payroll {period}: {count} payslips, gross {gross:.2}, net {net:.2}"), Some(EntityKind::Payslip), None))
    }
}
