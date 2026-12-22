//! The cash forecast: money expected in and out of the bank, week by week,
//! for the next 13 weeks (Finance → Cash forecast).
//!
//! It is read only and built from what the books already hold:
//!
//! * **Opening cash**: the balance of every bank, cash and card account today.
//! * **Customer invoices**: what is open, on the due date moved by the days
//!   the customer pays late on average (from their paid invoices, at most
//!   [`CashForecastSettings::max_delay_days`]). Overdue invoices are expected
//!   today at the earliest. Direct debits come on the due date.
//! * **Contracts** still to bill: each period's invoice (with VAT), paid
//!   after the customer's payment term.
//! * **Vendor bills**: on the due date, or on the last day of the discount
//!   when the company takes discounts (as payment runs do); bills in a
//!   payment file on that file's date; blocked bills are left out.
//! * **Salaries**: net pay not paid yet, and for each month not run yet the
//!   net pay of the last payroll (else of the salaries at the flat rates) on
//!   the pay day; taxes and contributions on the day they are paid the
//!   month after.
//! * **VAT**: what the VAT accounts hold, due a number of days after the end
//!   of its filing period.
//! * **Recurring entries** that post to a bank account, **planned items**
//!   entered in the settings (loans, investments, prepayments, one-off
//!   receipts) and approved expense claims not paid yet.
//! * Optionally, confirmed **sales orders** not invoiced yet and **purchase
//!   orders** not billed yet.
//!
//! Three scenarios: *expected* (as above), *optimistic* (customers pay on the
//! due date) and *pessimistic* (customers pay
//! [`CashForecastSettings::pessimistic_delay_days`] later still, and a share
//! of what is overdue is never collected).

use std::collections::HashMap;

use chrono::Datelike;
use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::model::*;
use crate::money::{self, Total};
use crate::util::*;

/// Weeks in the forecast unless asked otherwise.
pub const FORECAST_WEEKS: u32 = 13;

// ───────────────────────────── settings ─────────────────────────────

/// How often the company files its VAT returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum VatFilingPeriod {
    #[default]
    Monthly,
    Quarterly,
    Yearly,
}

impl VatFilingPeriod {
    pub const ALL: &'static [&'static str] = &["Monthly", "Quarterly", "Yearly"];

    pub fn as_str(self) -> &'static str {
        match self {
            VatFilingPeriod::Monthly => "Monthly",
            VatFilingPeriod::Quarterly => "Quarterly",
            VatFilingPeriod::Yearly => "Yearly",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "Monthly" => Some(VatFilingPeriod::Monthly),
            "Quarterly" => Some(VatFilingPeriod::Quarterly),
            "Yearly" => Some(VatFilingPeriod::Yearly),
            _ => None,
        }
    }

    /// Months in one filing period.
    pub fn months(self) -> u32 {
        match self {
            VatFilingPeriod::Monthly => 1,
            VatFilingPeriod::Quarterly => 3,
            VatFilingPeriod::Yearly => 12,
        }
    }
}

/// How often a planned item comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum PlannedRepeat {
    #[default]
    Once,
    Monthly,
    Quarterly,
}

impl PlannedRepeat {
    pub const ALL: &'static [&'static str] = &["Once", "Monthly", "Quarterly"];

    pub fn as_str(self) -> &'static str {
        match self {
            PlannedRepeat::Once => "Once",
            PlannedRepeat::Monthly => "Monthly",
            PlannedRepeat::Quarterly => "Quarterly",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "Once" => Some(PlannedRepeat::Once),
            "Monthly" => Some(PlannedRepeat::Monthly),
            "Quarterly" => Some(PlannedRepeat::Quarterly),
            _ => None,
        }
    }

    /// Months between two dates (0: once).
    pub fn months(self) -> i32 {
        match self {
            PlannedRepeat::Once => 0,
            PlannedRepeat::Monthly => 1,
            PlannedRepeat::Quarterly => 3,
        }
    }
}

/// Money the company plans in or out that no document holds yet: a loan
/// repayment, an investment, a tax prepayment, an expected one-off receipt.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlannedCash {
    /// The (first) date, `YYYY-MM-DD`.
    pub date: String,
    pub description: String,
    /// Positive: money in. Negative: money out.
    pub amount: f64,
    pub repeat: PlannedRepeat,
    /// No more after this date (empty: no end).
    pub until: String,
}

/// Company settings → Finance → Cash forecast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CashForecastSettings {
    /// Weeks that close below this amount are flagged.
    pub minimum_cash: f64,
    /// A customer's average delay is counted up to this many days.
    pub max_delay_days: u32,
    /// Pessimistic: customers pay this many days later than expected.
    pub pessimistic_delay_days: u32,
    /// Pessimistic: this share (%) of overdue invoices is never collected.
    pub pessimistic_uncollected_pct: f64,
    /// Bills with an early-payment discount are paid on its last day (as
    /// payment runs propose), less the discount.
    pub take_discounts: bool,
    /// Count confirmed sales orders not invoiced yet and purchase orders not
    /// billed yet (the page can switch this for itself).
    pub include_orders: bool,
    /// The day of the month salaries are paid (0: the last day).
    pub payroll_day: u32,
    /// The day of the next month payroll taxes and contributions are paid (0: the last day).
    pub payroll_tax_day: u32,
    /// How often VAT returns are filed, and the days after the end of a
    /// period the VAT is paid.
    pub vat_period: VatFilingPeriod,
    pub vat_due_days: u32,
    /// Planned items entered by hand.
    pub planned: Vec<PlannedCash>,
}

impl Default for CashForecastSettings {
    fn default() -> Self {
        CashForecastSettings {
            minimum_cash: 0.0,
            max_delay_days: 60,
            pessimistic_delay_days: 14,
            pessimistic_uncollected_pct: 25.0,
            take_discounts: true,
            include_orders: false,
            payroll_day: 0,
            payroll_tax_day: 10,
            vat_period: VatFilingPeriod::Monthly,
            vat_due_days: 10,
            planned: Vec::new(),
        }
    }
}

/// Check the cash forecast settings before they are saved.
pub fn check_cash_forecast_settings(s: &CashForecastSettings) -> Result<(), String> {
    if !s.minimum_cash.is_finite() {
        return Err("Cash forecast: the minimum cash must be an amount".into());
    }
    if !(0.0..=100.0).contains(&s.pessimistic_uncollected_pct) {
        return Err("Cash forecast: the share of overdue invoices never collected is between 0 and 100 %".into());
    }
    if s.max_delay_days > 365 || s.pessimistic_delay_days > 365 {
        return Err("Cash forecast: a delay can be at most 365 days".into());
    }
    if s.payroll_day > 31 || s.payroll_tax_day > 31 {
        return Err("Cash forecast: a day of the month is from 1 to 31 (0: the last day)".into());
    }
    if s.vat_due_days > 120 {
        return Err("Cash forecast: VAT is paid at most 120 days after its period".into());
    }
    for (i, p) in s.planned.iter().enumerate() {
        let name = p.description.trim();
        if name.is_empty() {
            return Err(format!("Planned cash item {}: enter a description", i + 1));
        }
        if !is_canonical_date(&p.date) {
            return Err(format!("Planned cash item {name}: enter its date like 2027-01-31"));
        }
        if !p.amount.is_finite() || money::cents(p.amount) == 0 {
            return Err(format!("Planned cash item {name}: enter the amount (negative for money going out)"));
        }
        let until = p.until.trim();
        if !until.is_empty() && (!is_canonical_date(until) || until < p.date.as_str()) {
            return Err(format!("Planned cash item {name}: the end date must be a date on or after {}", p.date));
        }
    }
    Ok(())
}

// ───────────────────────────── the forecast ─────────────────────────────

/// Which way the forecast leans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CashScenario {
    #[default]
    Expected,
    Optimistic,
    Pessimistic,
}

impl CashScenario {
    pub const ALL: [CashScenario; 3] = [CashScenario::Expected, CashScenario::Optimistic, CashScenario::Pessimistic];

    pub fn as_str(self) -> &'static str {
        match self {
            CashScenario::Expected => "Expected",
            CashScenario::Optimistic => "Optimistic",
            CashScenario::Pessimistic => "Pessimistic",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.as_str() == s)
    }

    /// What the scenario assumes, in a sentence.
    pub fn description(self) -> &'static str {
        match self {
            CashScenario::Expected => "Customers pay as late as they did on average; bills are paid when due or within their discount.",
            CashScenario::Optimistic => "Customers pay on the due date; overdue invoices come in now.",
            CashScenario::Pessimistic => "Customers pay later still, and part of what is overdue never comes in.",
        }
    }
}

/// A line of the forecast. The first four are money in, the rest money out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum CashCategory {
    #[default]
    Invoices,
    Contracts,
    SalesOrders,
    OtherReceipts,
    Bills,
    PurchaseOrders,
    Payroll,
    Taxes,
    Recurring,
    OtherPayments,
}

impl CashCategory {
    pub const ALL: [CashCategory; 10] = [
        CashCategory::Invoices,
        CashCategory::Contracts,
        CashCategory::SalesOrders,
        CashCategory::OtherReceipts,
        CashCategory::Bills,
        CashCategory::PurchaseOrders,
        CashCategory::Payroll,
        CashCategory::Taxes,
        CashCategory::Recurring,
        CashCategory::OtherPayments,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CashCategory::Invoices => "Customer invoices",
            CashCategory::Contracts => "Contracts to bill",
            CashCategory::SalesOrders => "Sales orders to invoice",
            CashCategory::OtherReceipts => "Other receipts",
            CashCategory::Bills => "Vendor bills",
            CashCategory::PurchaseOrders => "Purchase orders to bill",
            CashCategory::Payroll => "Salaries",
            CashCategory::Taxes => "Taxes and VAT",
            CashCategory::Recurring => "Recurring entries",
            CashCategory::OtherPayments => "Other payments",
        }
    }

    /// Money in (else money out).
    pub fn is_receipt(self) -> bool {
        matches!(self, CashCategory::Invoices | CashCategory::Contracts | CashCategory::SalesOrders | CashCategory::OtherReceipts)
    }

    /// Its place in [`CashCategory::ALL`].
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }
}

/// One expected receipt or payment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CashItem {
    pub category: CashCategory,
    /// When the money is expected.
    pub date: String,
    /// When it is due (the document's due date, or the planned date).
    pub due: String,
    /// The document's number, or what the item is.
    pub title: String,
    /// The customer, vendor or employee.
    pub partner: String,
    /// Always positive: the category says which way it goes.
    pub amount: f64,
    /// The record it comes from, to open it.
    pub kind: Option<EntityKind>,
    pub id: Option<Id>,
    /// How the date or amount came about.
    pub note: String,
}

/// One week of the forecast.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CashWeek {
    /// Monday and Sunday.
    pub start: String,
    pub end: String,
    pub opening: f64,
    pub receipts: f64,
    pub payments: f64,
    pub closing: f64,
    /// The amount of each category, in the order of [`CashCategory::ALL`].
    pub amounts: Vec<f64>,
    /// The closing cash is below the company's minimum.
    pub below_minimum: bool,
    /// What makes up the week, by date.
    pub items: Vec<CashItem>,
}

impl CashWeek {
    pub fn amount(&self, c: CashCategory) -> f64 {
        self.amounts.get(c.index()).copied().unwrap_or(0.0)
    }
}

/// What the forecast is asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CashForecastOptions {
    pub scenario: CashScenario,
    /// Count sales orders not invoiced and purchase orders not billed yet.
    pub include_orders: bool,
    /// Number of weeks (1 to 52).
    pub weeks: u32,
}

impl Default for CashForecastOptions {
    fn default() -> Self {
        CashForecastOptions { scenario: CashScenario::Expected, include_orders: false, weeks: FORECAST_WEEKS }
    }
}

/// The cash forecast.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CashForecast {
    pub today: String,
    pub scenario: CashScenario,
    /// The company's minimum cash.
    pub minimum: f64,
    /// Cash in the bank, cash and card accounts today.
    pub opening: f64,
    /// Cash at the end of the last week.
    pub closing: f64,
    /// The lowest closing cash of a week.
    pub lowest: f64,
    /// Weeks closing below the minimum.
    pub weeks_below: usize,
    pub weeks: Vec<CashWeek>,
    /// What the user should know about the figures (estimates, what is left out).
    pub notes: Vec<String>,
}

impl CashForecast {
    /// A category over all weeks.
    pub fn total(&self, c: CashCategory) -> f64 {
        money::sum(self.weeks.iter().map(|w| w.amount(c)))
    }

    pub fn receipts(&self) -> f64 {
        money::sum(self.weeks.iter().map(|w| w.receipts))
    }

    pub fn payments(&self) -> f64 {
        money::sum(self.weeks.iter().map(|w| w.payments))
    }
}

/// The Monday of the week of `date`.
pub fn week_start(date: &str) -> String {
    match parse_date(date) {
        Some(d) => add_days(date, -i64::from(d.weekday().num_days_from_monday())),
        None => date.to_string(),
    }
}

/// Day `day` of a month (0, or a day the month does not have: its last day).
fn day_of(p: AccountingPeriod, day: u32) -> String {
    let last = p.last_day();
    if day == 0 {
        return fmt_iso(last);
    }
    chrono::NaiveDate::from_ymd_opt(p.year, p.month, day).map(fmt_iso).unwrap_or_else(|| fmt_iso(last))
}

fn next_month(p: AccountingPeriod) -> AccountingPeriod {
    if p.month >= 12 {
        AccountingPeriod { year: p.year + 1, month: 1 }
    } else {
        AccountingPeriod { year: p.year, month: p.month + 1 }
    }
}

/// `PAYROLL-2026-11`: the entry of a month's payroll (not of its payment).
fn is_payroll_reference(r: &str) -> bool {
    r.strip_prefix("PAYROLL-").is_some_and(|p| p.len() == 7 && AccountingPeriod::parse(p).is_some())
}

/// The items gathered so far, within the forecast's weeks.
struct Plan {
    today: String,
    end: String,
    items: Vec<CashItem>,
}

impl Plan {
    /// Keep an item: what was expected earlier comes today at the earliest;
    /// what comes after the last week is left out.
    fn push(&mut self, mut item: CashItem) {
        if item.date < self.today {
            item.date = self.today.clone();
        }
        if item.date > self.end || money::cents(item.amount) <= 0 {
            return;
        }
        item.amount = round2(item.amount);
        self.items.push(item);
    }
}

/// When money due from a customer on `due` is expected in this scenario.
fn expected_receipt(due: &str, late_days: i64, scenario: CashScenario, s: &CashForecastSettings, today: &str) -> String {
    let base = match scenario {
        CashScenario::Optimistic => due.to_string(),
        _ => add_days(due, late_days),
    };
    let base = if base.as_str() < today { today.to_string() } else { base };
    match scenario {
        CashScenario::Pessimistic => add_days(&base, i64::from(s.pessimistic_delay_days)),
        _ => base,
    }
}

/// A VAT amount owed (a payment) or to be refunded (a receipt).
fn vat_item(plan: &mut Plan, amount: f64, date: String, title: String) {
    let (category, amount) = if amount < 0.0 { (CashCategory::OtherReceipts, -amount) } else { (CashCategory::Taxes, amount) };
    plan.push(CashItem { category, due: date.clone(), date, title, amount, note: "VAT booked so far".into(), ..Default::default() });
}

impl Database {
    /// The cash forecast from `today`, week by week (Monday to Sunday, the
    /// first week the one `today` is in).
    pub fn cash_forecast(&self, today: &str, options: &CashForecastOptions) -> CashForecast {
        let s = &self.settings.finance.cash_forecast;
        let today = canonical_date(today).unwrap_or_else(|| today.to_string());
        let count = options.weeks.clamp(1, 52);
        let first = week_start(&today);
        let end = add_days(&first, i64::from(count) * 7 - 1);
        let mut plan = Plan { today: today.clone(), end, items: Vec::new() };
        let mut notes = Vec::new();
        let late = self.days_late_by_customer(s.max_delay_days);

        self.forecast_invoices(&mut plan, s, options.scenario, &late);
        self.forecast_contracts(&mut plan, s, options.scenario, &late);
        self.forecast_bills(&mut plan, s, &mut notes);
        self.forecast_payroll(&mut plan, s, &mut notes);
        self.forecast_vat(&mut plan, s);
        self.forecast_recurring(&mut plan);
        self.forecast_expenses(&mut plan, s);
        forecast_planned(&mut plan, s);
        if options.include_orders {
            self.forecast_orders(&mut plan, s, options.scenario, &late);
        }

        let mut items = plan.items;
        items.sort_by(|a, b| {
            a.date
                .cmp(&b.date)
                .then_with(|| a.category.cmp(&b.category))
                .then_with(|| a.title.cmp(&b.title))
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut weeks: Vec<CashWeek> = (0..count)
            .map(|i| {
                let start = add_days(&first, i64::from(i) * 7);
                CashWeek { end: add_days(&start, 6), start, ..Default::default() }
            })
            .collect();
        for item in items {
            let days = days_between(&first, &item.date);
            if days < 0 {
                continue;
            }
            if let Some(w) = weeks.get_mut((days / 7) as usize) {
                w.items.push(item);
            }
        }

        let opening = round2(money::sum(self.bank_ledger_ids().into_iter().map(|a| self.account_balance(a, Some(today.as_str())))));
        let mut running = opening;
        let mut lowest: f64 = f64::INFINITY;
        for w in weeks.iter_mut() {
            let mut totals = vec![Total::default(); CashCategory::ALL.len()];
            for it in &w.items {
                totals[it.category.index()].push(it.amount);
            }
            let amounts: Vec<f64> = totals.into_iter().map(|t| round2(t.value())).collect();
            let receipts = money::sum(CashCategory::ALL.iter().filter(|c| c.is_receipt()).map(|c| amounts[c.index()]));
            let payments = money::sum(CashCategory::ALL.iter().filter(|c| !c.is_receipt()).map(|c| amounts[c.index()]));
            w.amounts = amounts;
            w.opening = running;
            w.receipts = receipts;
            w.payments = payments;
            w.closing = money::add(money::add(running, receipts), -payments);
            w.below_minimum = w.closing < s.minimum_cash;
            running = w.closing;
            lowest = lowest.min(w.closing);
        }
        let weeks_below = weeks.iter().filter(|w| w.below_minimum).count();
        CashForecast {
            today,
            scenario: options.scenario,
            minimum: s.minimum_cash,
            opening,
            closing: running,
            lowest: if lowest.is_finite() { lowest } else { opening },
            weeks_below,
            weeks,
            notes,
        }
    }

    /// How many days after the due date each customer paid on average (their
    /// paid invoices), from 0 up to `cap`.
    fn days_late_by_customer(&self, cap: u32) -> HashMap<Id, i64> {
        let mut last_paid: HashMap<Id, &str> = HashMap::new();
        for p in self.payments.iter().filter(|p| p.direction == PaymentDirection::Incoming && p.received()) {
            if let Some(inv) = p.invoice_id {
                let e = last_paid.entry(inv).or_insert(p.date.as_str());
                if p.date.as_str() > *e {
                    *e = p.date.as_str();
                }
            }
        }
        let mut sums: HashMap<Id, (i64, i64)> = HashMap::new();
        for inv in self.invoices.iter().filter(|i| i.status == InvoiceStatus::Paid) {
            let (Some(customer), Some(paid)) = (inv.customer_id, last_paid.get(&inv.id).copied()) else { continue };
            if parse_date(&inv.due_date).is_none() || parse_date(paid).is_none() {
                continue;
            }
            let e = sums.entry(customer).or_insert((0, 0));
            e.0 += days_between(&inv.due_date, paid);
            e.1 += 1;
        }
        sums.into_iter()
            .map(|(customer, (days, n))| (customer, ((days as f64 / n.max(1) as f64).round() as i64).clamp(0, i64::from(cap))))
            .collect()
    }

    /// A document's due date, or its date plus the company's payment days.
    fn due_or(&self, due: &str, date: &str) -> String {
        if parse_date(due).is_some() {
            due.to_string()
        } else {
            add_days(date, i64::from(self.settings.payment_terms_days))
        }
    }

    /// Days to pay under a partner's payment term (its code, else the
    /// company's default term), else its payment days, else the company's.
    fn term_days(&self, own: &str, days: u32) -> i64 {
        let code = if own.trim().is_empty() { self.settings.finance.default_payment_term.as_str() } else { own };
        match self.payment_term(code) {
            Some(t) => i64::from(t.net_days),
            None if days > 0 => i64::from(days),
            None => i64::from(self.settings.payment_terms_days),
        }
    }

    fn customer_term_days(&self, customer: Option<&Customer>) -> i64 {
        match customer {
            Some(c) => self.term_days(&c.payment_term, c.payment_terms_days),
            None => self.term_days("", 0),
        }
    }

    /// An amount of a document in `currency` in the company's currency at
    /// the rate of `today`, with a note saying so.
    fn cash_at_today(&self, currency: &str, amount: f64, today: &str, notes: &mut Vec<String>) -> f64 {
        if !self.is_foreign(currency) {
            return amount;
        }
        notes.push(format!("{amount:.2} {} at the rate of today", currency.trim().to_uppercase()));
        self.to_company(currency, 0.0, amount, today)
    }

    fn customer_name(&self, id: Option<Id>) -> String {
        id.and_then(|c| self.get::<Customer>(c)).map(|c| c.name.clone()).unwrap_or_default()
    }

    fn vendor_name(&self, id: Option<Id>) -> String {
        id.and_then(|v| self.get::<Vendor>(v)).map(|v| v.name.clone()).unwrap_or_default()
    }

    fn forecast_invoices(&self, plan: &mut Plan, s: &CashForecastSettings, scenario: CashScenario, late: &HashMap<Id, i64>) {
        for inv in self.invoices.iter() {
            let open = inv.open_amount();
            if money::cents(open) <= 0 {
                continue;
            }
            let due = self.due_or(&inv.due_date, &inv.date);
            let overdue = due < plan.today;
            let mut amount = open;
            let mut notes: Vec<String> = Vec::new();
            let date = if inv.direct_debit && !inv.collected_on.is_empty() {
                notes.push(format!("Collected by direct debit on {}", inv.collected_on));
                inv.collected_on.clone()
            } else if inv.direct_debit {
                notes.push("Direct debit on the due date".into());
                due.clone()
            } else {
                let days = inv.customer_id.and_then(|c| late.get(&c).copied()).unwrap_or(0);
                if days > 0 && scenario != CashScenario::Optimistic {
                    notes.push(format!("The customer pays {days} days late on average"));
                }
                if overdue {
                    notes.push(format!("Overdue since {due}"));
                    if scenario == CashScenario::Pessimistic && s.pessimistic_uncollected_pct > 0.0 {
                        amount = money::add(open, -money::percent_of(open, s.pessimistic_uncollected_pct));
                        notes.push(format!("{} % of {open:.2} not expected to come in", s.pessimistic_uncollected_pct));
                    }
                }
                expected_receipt(&due, days, scenario, s, &plan.today)
            };
            let amount = self.cash_at_today(&inv.currency, amount, &plan.today, &mut notes);
            plan.push(CashItem {
                category: CashCategory::Invoices,
                date,
                due,
                title: if inv.number.is_empty() { format!("Invoice {}", inv.id) } else { inv.number.clone() },
                partner: self.customer_name(inv.customer_id),
                amount,
                kind: Some(EntityKind::Invoice),
                id: Some(inv.id),
                note: notes.join(". "),
            });
        }
    }

    /// The periods of active contracts still to bill.
    fn forecast_contracts(&self, plan: &mut Plan, s: &CashForecastSettings, scenario: CashScenario, late: &HashMap<Id, i64>) {
        for c in self.contracts.iter().filter(|c| c.status == ContractStatus::Active && c.amount > 0.0) {
            if parse_date(&c.start_date).is_none() {
                continue;
            }
            let next = if c.billed_until.is_empty() { c.start_date.clone() } else { add_days(&c.billed_until, 1) };
            let step = c.billing.months();
            let customer = c.customer_id.and_then(|id| self.get::<Customer>(id));
            let term = self.customer_term_days(customer);
            let days = c.customer_id.and_then(|id| late.get(&id).copied()).unwrap_or(0);
            let gross = money::add(c.amount, money::percent_of(c.amount, c.tax_rate));
            let gross = self.to_company(&c.currency, 0.0, gross, &plan.today);
            let partner = customer.map(|x| x.name.clone()).unwrap_or_default();
            let title = format!("{} {}", c.number, c.name).trim().to_string();
            for k in 0..600i32 {
                let start = add_months(&c.start_date, step * k);
                if start < next {
                    continue;
                }
                if start > plan.end || (!c.auto_renew && !c.end_date.is_empty() && start > c.end_date) {
                    break;
                }
                // Periods that have begun are billed by the next billing run.
                let invoiced = if start < plan.today { plan.today.clone() } else { start.clone() };
                let due = add_days(&invoiced, term);
                plan.push(CashItem {
                    category: CashCategory::Contracts,
                    date: expected_receipt(&due, days, scenario, s, &plan.today),
                    due,
                    title: title.clone(),
                    partner: partner.clone(),
                    amount: gross,
                    kind: Some(EntityKind::Contract),
                    id: Some(c.id),
                    note: format!("Period from {start}, invoiced on {invoiced}"),
                });
            }
        }
    }

    fn forecast_bills(&self, plan: &mut Plan, s: &CashForecastSettings, notes: &mut Vec<String>) {
        let (mut blocked, mut blocked_count) = (Total::default(), 0usize);
        for b in self.bills.iter() {
            let open = b.open_amount();
            if money::cents(open) <= 0 {
                continue;
            }
            if b.payment_block {
                blocked.push(self.to_company(&b.currency, 0.0, open, &plan.today));
                blocked_count += 1;
                continue;
            }
            let due = self.due_or(&b.due_date, &b.date);
            let discount_until = [&b.early_until, &b.early2_until]
                .into_iter()
                .filter(|d| parse_date(d.as_str()).is_some() && d.as_str() >= plan.today.as_str())
                .min()
                .cloned();
            let (date, amount, note) = if !b.payment_run.is_empty() {
                (b.payment_run.clone(), open, format!("In the payment file of {}", b.payment_run))
            } else {
                match discount_until {
                    Some(until) if s.take_discounts && same_amount(b.paid, 0.0) && Self::bill_discount(b, &until) > 0.0 => {
                        let discount = Self::bill_discount(b, &until);
                        let note = format!("Paid within the discount period, less {discount:.2}");
                        (until, money::add(open, -discount), note)
                    }
                    _ if due < plan.today => (due.clone(), open, format!("Overdue since {due}")),
                    _ => (due.clone(), open, String::new()),
                }
            };
            let mut more = vec![note];
            let amount = self.cash_at_today(&b.currency, amount, &plan.today, &mut more);
            let note = more.into_iter().filter(|n| !n.is_empty()).collect::<Vec<_>>().join(". ");
            plan.push(CashItem {
                category: CashCategory::Bills,
                date,
                due,
                title: if b.number.is_empty() { format!("Bill {}", b.id) } else { b.number.clone() },
                partner: self.vendor_name(b.vendor_id),
                amount,
                kind: Some(EntityKind::Bill),
                id: Some(b.id),
                note,
            });
        }
        if blocked_count > 0 {
            notes.push(format!("{blocked_count} blocked bill(s) of {:.2} are left out until they are released for payment.", blocked.value()));
        }
    }

    /// Is the payroll of `month` booked (and not undone)?
    fn payroll_booked(&self, month: AccountingPeriod) -> bool {
        let reference = format!("PAYROLL-{month}");
        self.payslips.iter().any(|p| AccountingPeriod::parse(&p.period) == Some(month))
            || self.journal_entries.iter().any(|j| j.reference == reference && j.status == DocStatus::Posted && j.reversed_by.is_none())
    }

    /// Net pay and taxes and contributions of a month: those of the last
    /// payroll booked, else from the salaries of the staff at the flat rates.
    /// With what the estimate is based on.
    fn payroll_estimate(&self) -> (f64, f64, String) {
        let last = self
            .journal_entries
            .iter()
            .filter(|j| j.status == DocStatus::Posted && j.reversed_by.is_none() && is_payroll_reference(&j.reference))
            .max_by(|a, b| a.reference.cmp(&b.reference));
        if let Some(j) = last {
            let net_account = self.acct("2300").ok();
            let tax_accounts: Vec<Id> = ["2200", "2210", "2220"].into_iter().filter_map(|c| self.acct(c).ok()).collect();
            let (mut net, mut taxes) = (Total::default(), Total::default());
            for l in &j.lines {
                let Some(a) = l.account_id else { continue };
                if Some(a) == net_account {
                    net.push(l.credit);
                    net.push(-l.debit);
                } else if tax_accounts.contains(&a) {
                    taxes.push(l.credit);
                    taxes.push(-l.debit);
                }
            }
            let month = j.reference.trim_start_matches("PAYROLL-").to_string();
            return (round2(net.value()), round2(taxes.value()), format!("as the payroll of {month}"));
        }
        let gross = money::sum(self.employees.iter().filter(|e| e.status != EmployeeStatus::Terminated && e.salary > 0.0).map(|e| money::prorate(e.salary, 1.0, 12.0)));
        let tax = money::percent_of(gross, self.settings.income_tax_rate);
        let social = money::percent_of(gross, self.settings.social_security_rate);
        // The employees' share is withheld, the employer pays the same again.
        (money::sum([gross, -tax, -social]), money::sum([tax, social, social]), "from the salaries at the flat rates".into())
    }

    fn forecast_payroll(&self, plan: &mut Plan, s: &CashForecastSettings, notes: &mut Vec<String>) {
        let today = plan.today.clone();
        let (Some(first), Some(last)) = (AccountingPeriod::of_date(&today), AccountingPeriod::of_date(&plan.end)) else { return };
        let balance = |code: &str| self.acct(code).map(|a| self.account_balance(a, Some(today.as_str()))).unwrap_or(0.0);
        // Booked and not paid yet.
        let net_owed = balance("2300");
        if money::cents(net_owed) > 0 {
            let date = day_of(first, s.payroll_day);
            plan.push(CashItem {
                category: CashCategory::Payroll,
                due: date.clone(),
                date,
                title: "Net salaries booked, not paid yet".into(),
                amount: net_owed,
                note: "Balance of the net salaries account".into(),
                ..Default::default()
            });
        }
        let taxes_owed = money::sum([balance("2200"), balance("2210"), balance("2220")]);
        if money::cents(taxes_owed) > 0 {
            let date = day_of(first, s.payroll_tax_day);
            plan.push(CashItem {
                category: CashCategory::Taxes,
                due: date.clone(),
                date,
                title: "Payroll taxes and contributions owed".into(),
                amount: taxes_owed,
                note: "Balance of the income tax, social security and other deduction accounts".into(),
                ..Default::default()
            });
        }
        // The months ahead that have not been run.
        let (net, taxes, basis) = self.payroll_estimate();
        let mut month = first;
        let mut estimated = false;
        for _ in 0..24 {
            if month > last {
                break;
            }
            if !self.payroll_booked(month) && !self.payroll_is_paid(month) {
                let date = day_of(month, s.payroll_day);
                if money::cents(net) > 0 {
                    estimated = true;
                    plan.push(CashItem {
                        category: CashCategory::Payroll,
                        due: date.clone(),
                        date,
                        title: format!("Salaries {month} (estimate)"),
                        amount: net,
                        note: format!("Net pay {basis}"),
                        ..Default::default()
                    });
                }
                if money::cents(taxes) > 0 {
                    let date = day_of(next_month(month), s.payroll_tax_day);
                    plan.push(CashItem {
                        category: CashCategory::Taxes,
                        due: date.clone(),
                        date,
                        title: format!("Payroll taxes {month} (estimate)"),
                        amount: taxes,
                        note: format!("Taxes and contributions {basis}"),
                        ..Default::default()
                    });
                }
            }
            month = next_month(month);
        }
        if estimated {
            notes.push(format!("Salaries of the months not run yet are estimated {basis}."));
        }
    }

    /// VAT owed: that of earlier periods when it is due (today at the
    /// earliest), that of the current period after it ends.
    fn forecast_vat(&self, plan: &mut Plan, s: &CashForecastSettings) {
        let today = plan.today.clone();
        let Some(now) = AccountingPeriod::of_date(&today) else { return };
        let months = s.vat_period.months();
        let start_month = (now.month - 1) / months * months + 1;
        let period_start = fmt_iso(AccountingPeriod { year: now.year, month: start_month }.first_day());
        let period_end = fmt_iso(AccountingPeriod { year: now.year, month: (start_month + months - 1).min(12) }.last_day());
        let (output, input) = self.vat_accounts();
        let balance = |ids: &[Id]| money::sum(ids.iter().map(|a| self.account_balance(*a, Some(today.as_str()))));
        let owed = money::add(balance(output.as_slice()), -balance(input.as_slice()));
        let current = self.vat_return(&period_start, &today).payable;
        let earlier = money::add(owed, -current);
        let due_days = i64::from(s.vat_due_days);
        vat_item(plan, earlier, add_days(&add_days(&period_start, -1), due_days), "VAT of earlier periods".into());
        vat_item(plan, current, add_days(&period_end, due_days), format!("VAT {period_start} – {period_end}"));
    }

    /// Recurring journal entries that post to a bank, cash or card account.
    fn forecast_recurring(&self, plan: &mut Plan) {
        let bank = self.bank_ledger_ids();
        for r in self.settings.finance.recurring.iter().filter(|r| r.active && !r.reverse_next_period) {
            let cash = money::sum(
                r.lines.iter().filter(|l| self.code_acct(l.account.trim()).is_ok_and(|a| bank.contains(&a))).map(|l| money::add(l.debit, -l.credit)),
            );
            if money::cents(cash) == 0 || parse_date(&r.next_date).is_none() {
                continue;
            }
            let (category, amount) = if cash < 0.0 { (CashCategory::Recurring, -cash) } else { (CashCategory::OtherReceipts, cash) };
            let step = r.cycle.months();
            for k in 0..240i32 {
                let date = add_months(&r.next_date, step * k);
                if date > plan.end || (!r.end_date.is_empty() && date > r.end_date) {
                    break;
                }
                plan.push(CashItem {
                    category,
                    due: date.clone(),
                    date,
                    title: r.name.clone(),
                    amount,
                    note: format!("Recurring entry, {}", r.cycle.as_str().to_lowercase()),
                    ..Default::default()
                });
            }
        }
    }

    /// Approved expense claims not paid out yet.
    fn forecast_expenses(&self, plan: &mut Plan, s: &CashForecastSettings) {
        let with_salaries = self.settings.expense_payout == ExpensePayout::WithSalaries;
        let Some(month) = AccountingPeriod::of_date(&plan.today) else { return };
        for c in self.expense_claims.iter().filter(|c| c.to_pay()) {
            let date = if with_salaries { day_of(month, s.payroll_day) } else { plan.today.clone() };
            let employee = c.employee_id.and_then(|e| self.get::<Employee>(e)).map(|e| e.full_name()).unwrap_or_default();
            plan.push(CashItem {
                category: CashCategory::OtherPayments,
                due: date.clone(),
                date,
                title: if c.number.is_empty() { format!("Expense claim {}", c.id) } else { c.number.clone() },
                partner: employee,
                amount: c.amount,
                kind: Some(EntityKind::ExpenseClaim),
                id: Some(c.id),
                note: if with_salaries { "Paid with the salaries".into() } else { "Approved, not paid out yet".into() },
            });
        }
    }

    /// Sales orders not invoiced yet and purchase orders not billed yet,
    /// less what of them is invoiced or billed already.
    fn forecast_orders(&self, plan: &mut Plan, s: &CashForecastSettings, scenario: CashScenario, late: &HashMap<Id, i64>) {
        // What is invoiced or billed of each order, in one pass.
        let booked = |st: InvoiceStatus| !matches!(st, InvoiceStatus::Cancelled | InvoiceStatus::Draft);
        let mut done: HashMap<Id, Total> = HashMap::new();
        for (order, total) in self.invoices.iter().filter(|i| booked(i.status)).filter_map(|i| Some((i.sales_order_id?, i.total()))) {
            done.entry(order).or_default().push(total);
        }
        let mut billed: HashMap<Id, Total> = HashMap::new();
        for (order, total) in self.bills.iter().filter(|b| !b.credit_note && booked(b.status)).filter_map(|b| Some((b.purchase_order_id?, b.total()))) {
            billed.entry(order).or_default().push(total);
        }
        let of = |m: &HashMap<Id, Total>, id: Id| m.get(&id).map_or(0.0, |t| t.value());
        for o in self.sales_orders.iter().filter(|o| matches!(o.status, OrderStatus::Confirmed | OrderStatus::Delivered) && o.invoice_id.is_none()) {
            let amount = self.to_company(&o.currency, 0.0, money::add(totals(&o.lines).2, -of(&done, o.id)), &plan.today);
            if money::cents(amount) <= 0 {
                continue;
            }
            let when = if parse_date(&o.delivery_date).is_some() { o.delivery_date.clone() } else { o.date.clone() };
            let invoice_date = if when < plan.today { plan.today.clone() } else { when };
            let customer = o.customer_id.and_then(|c| self.get::<Customer>(c));
            let due = add_days(&invoice_date, self.customer_term_days(customer));
            let days = o.customer_id.and_then(|c| late.get(&c).copied()).unwrap_or(0);
            plan.push(CashItem {
                category: CashCategory::SalesOrders,
                date: expected_receipt(&due, days, scenario, s, &plan.today),
                due,
                title: o.number.clone(),
                partner: customer.map(|c| c.name.clone()).unwrap_or_default(),
                amount,
                kind: Some(EntityKind::SalesOrder),
                id: Some(o.id),
                note: format!("To be invoiced on {invoice_date}"),
            });
        }
        for o in self.purchase_orders.iter().filter(|o| matches!(o.status, PoStatus::Ordered | PoStatus::Received) && o.bill_id.is_none()) {
            let amount = self.to_company(&o.currency, 0.0, money::add(totals(&o.lines).2, -of(&billed, o.id)), &plan.today);
            if money::cents(amount) <= 0 {
                continue;
            }
            let when = if parse_date(&o.expected_date).is_some() { o.expected_date.clone() } else { o.date.clone() };
            let bill_date = if when < plan.today { plan.today.clone() } else { when };
            let vendor = o.vendor_id.and_then(|v| self.get::<Vendor>(v));
            let term = vendor.map_or_else(|| self.term_days("", 0), |v| self.term_days(&v.payment_term, v.payment_terms_days));
            let due = add_days(&bill_date, term);
            plan.push(CashItem {
                category: CashCategory::PurchaseOrders,
                date: due.clone(),
                due,
                title: o.number.clone(),
                partner: vendor.map(|v| v.name.clone()).unwrap_or_default(),
                amount,
                kind: Some(EntityKind::PurchaseOrder),
                id: Some(o.id),
                note: format!("To be billed on {bill_date}"),
            });
        }
    }
}

/// The planned items of the settings; what is past has happened.
fn forecast_planned(plan: &mut Plan, s: &CashForecastSettings) {
    for p in &s.planned {
        if parse_date(&p.date).is_none() || money::cents(p.amount) == 0 {
            continue;
        }
        let (category, amount) = if p.amount < 0.0 { (CashCategory::OtherPayments, -p.amount) } else { (CashCategory::OtherReceipts, p.amount) };
        let step = p.repeat.months();
        let until = p.until.trim();
        for k in 0..240i32 {
            if k > 0 && step == 0 {
                break;
            }
            let date = add_months(&p.date, step * k);
            if date > plan.end || (!until.is_empty() && date.as_str() > until) {
                break;
            }
            if date < plan.today {
                continue;
            }
            plan.push(CashItem {
                category,
                due: date.clone(),
                date,
                title: p.description.trim().to_string(),
                amount,
                note: match p.repeat {
                    PlannedRepeat::Once => "Planned".into(),
                    r => format!("Planned, {}", r.as_str().to_lowercase()),
                },
                ..Default::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-13";

    fn line(price: f64) -> DocLine {
        DocLine { description: "Service".into(), quantity: 1.0, unit_price: price, tax_rate: 19.0, ..Default::default() }
    }

    /// An empty company with one customer and one vendor: no cash, no history.
    fn company() -> (Database, Id, Id) {
        let mut db = Database::fresh(TODAY);
        let customer = db.add(Customer { name: "Buyer".into(), ..Default::default() });
        let vendor = db.add(Vendor { name: "Supplier".into(), ..Default::default() });
        (db, customer, vendor)
    }

    fn invoice(db: &mut Database, customer: Id, due: &str, price: f64) -> Id {
        db.add(Invoice {
            number: format!("INV-{due}"),
            customer_id: Some(customer),
            date: "2026-11-01".into(),
            due_date: due.into(),
            status: InvoiceStatus::Posted,
            lines: vec![line(price)],
            ..Default::default()
        })
    }

    fn forecast(db: &Database, scenario: CashScenario) -> CashForecast {
        db.cash_forecast(TODAY, &CashForecastOptions { scenario, ..Default::default() })
    }

    fn sound(f: &CashForecast) {
        let mut opening = f.opening;
        for w in &f.weeks {
            assert!(same_amount(w.opening, opening), "{} opens with the closing of the week before", w.start);
            assert!(same_amount(w.closing, w.opening + w.receipts - w.payments), "{}", w.start);
            let items = money::sum(w.items.iter().map(|i| if i.category.is_receipt() { i.amount } else { -i.amount }));
            assert!(same_amount(items, w.receipts - w.payments), "{}: the items make up the week", w.start);
            opening = w.closing;
        }
        assert!(same_amount(f.closing, opening));
    }

    #[test]
    fn weeks_start_on_monday_and_pay_days_fit_the_month() {
        assert_eq!(week_start("2026-12-13"), "2026-12-07");
        assert_eq!(week_start("2026-12-14"), "2026-12-14");
        let feb = AccountingPeriod::parse("2027-02").unwrap();
        assert_eq!(day_of(feb, 31), "2027-02-28");
        assert_eq!(day_of(feb, 0), "2027-02-28");
        assert_eq!(day_of(feb, 10), "2027-02-10");
        assert_eq!(next_month(AccountingPeriod::parse("2026-12").unwrap()).to_string(), "2027-01");
        assert!(is_payroll_reference("PAYROLL-2026-11") && !is_payroll_reference("PAYROLL-2026-11-PAID"));
    }

    #[test]
    fn invoices_and_bills_land_in_the_week_they_are_due() {
        let (mut db, customer, vendor) = company();
        invoice(&mut db, customer, "2026-12-16", 100.0);
        db.add(Bill {
            number: "BILL-1".into(),
            vendor_id: Some(vendor),
            date: "2026-12-01".into(),
            due_date: "2026-12-23".into(),
            status: InvoiceStatus::Posted,
            lines: vec![line(50.0)],
            ..Default::default()
        });
        let f = forecast(&db, CashScenario::Expected);
        assert_eq!(f.weeks.len(), 13);
        assert_eq!(f.weeks[0].start, "2026-12-07");
        assert_eq!(f.weeks[12].end, "2027-03-07");
        assert!(same_amount(f.opening, 0.0));
        assert!(same_amount(f.weeks[1].amount(CashCategory::Invoices), 119.0));
        assert!(same_amount(f.weeks[2].amount(CashCategory::Bills), 59.5));
        assert!(same_amount(f.weeks[1].closing, 119.0) && same_amount(f.weeks[2].closing, 59.5));
        assert_eq!(f.weeks[1].items[0].kind, Some(EntityKind::Invoice));
        // Below a minimum of 100 once the bill is paid, and before the invoice comes in.
        db.settings.finance.cash_forecast.minimum_cash = 100.0;
        let f = forecast(&db, CashScenario::Expected);
        assert!(f.weeks[0].below_minimum && !f.weeks[1].below_minimum && f.weeks[2].below_minimum);
        assert_eq!(f.weeks_below, 12);
        assert!(same_amount(f.lowest, 0.0));
        sound(&f);
    }

    #[test]
    fn overdue_invoices_and_scenarios() {
        let (mut db, customer, _) = company();
        invoice(&mut db, customer, "2026-12-01", 100.0);
        // Expected and optimistic: overdue money comes in now.
        for scenario in [CashScenario::Expected, CashScenario::Optimistic] {
            let f = forecast(&db, scenario);
            assert!(same_amount(f.weeks[0].receipts, 119.0), "{scenario:?}");
            assert!(f.weeks[0].items[0].note.contains("Overdue"));
        }
        // Pessimistic: two weeks later, and a quarter never comes.
        let f = forecast(&db, CashScenario::Pessimistic);
        assert!(same_amount(f.weeks[0].receipts, 0.0));
        assert!(same_amount(f.weeks[2].amount(CashCategory::Invoices), 89.25), "{:?}", f.weeks[2]);
        assert_eq!(f.weeks[2].items[0].date, "2026-12-27");
        sound(&f);
    }

    #[test]
    fn customers_who_paid_late_are_expected_late() {
        let (mut db, customer, _) = company();
        // Paid 10 days after its due date.
        let paid = invoice(&mut db, customer, "2026-10-01", 10.0);
        if let Some(i) = db.get_mut::<Invoice>(paid) {
            i.status = InvoiceStatus::Paid;
            i.paid = 11.9;
        }
        db.add(Payment { date: "2026-10-11".into(), direction: PaymentDirection::Incoming, invoice_id: Some(paid), amount: 11.9, ..Default::default() });
        invoice(&mut db, customer, "2026-12-16", 100.0);
        let f = forecast(&db, CashScenario::Expected);
        let item = f.weeks.iter().flat_map(|w| &w.items).find(|i| i.category == CashCategory::Invoices).unwrap();
        assert_eq!(item.date, "2026-12-26");
        assert_eq!(item.due, "2026-12-16");
        let f = forecast(&db, CashScenario::Optimistic);
        assert!(same_amount(f.weeks[1].amount(CashCategory::Invoices), 119.0), "on the due date");
        // At most the cap.
        db.settings.finance.cash_forecast.max_delay_days = 3;
        let f = forecast(&db, CashScenario::Expected);
        assert!(f.weeks[1].items.iter().any(|i| i.date == "2026-12-19"), "three days late at most");
    }

    #[test]
    fn bills_with_a_discount_are_paid_early_and_blocked_bills_wait() {
        let (mut db, _, vendor) = company();
        db.add(Bill {
            number: "B-1".into(),
            vendor_id: Some(vendor),
            date: "2026-12-08".into(),
            due_date: "2027-01-07".into(),
            status: InvoiceStatus::Posted,
            lines: vec![line(50.0)],
            early_pct: 2.0,
            early_until: "2026-12-18".into(),
            ..Default::default()
        });
        db.add(Bill {
            number: "B-2".into(),
            vendor_id: Some(vendor),
            date: "2026-12-08".into(),
            due_date: "2026-12-20".into(),
            status: InvoiceStatus::Posted,
            lines: vec![line(1000.0)],
            payment_block: true,
            ..Default::default()
        });
        let f = forecast(&db, CashScenario::Expected);
        assert!(same_amount(f.weeks[1].amount(CashCategory::Bills), 58.31), "59.50 less 2 %");
        assert_eq!(f.notes.len(), 1, "{:?}", f.notes);
        db.settings.finance.cash_forecast.take_discounts = false;
        let f = forecast(&db, CashScenario::Expected);
        assert!(same_amount(f.weeks[4].amount(CashCategory::Bills), 59.5), "on the due date");
    }

    #[test]
    fn planned_items_repeat_until_their_end() {
        let (mut db, _, _) = company();
        db.settings.finance.cash_forecast.planned = vec![
            PlannedCash { date: "2026-11-20".into(), description: "Loan".into(), amount: -100.0, repeat: PlannedRepeat::Monthly, until: "2027-02-01".into() },
            PlannedCash { date: "2027-01-05".into(), description: "Grant".into(), amount: 500.0, repeat: PlannedRepeat::Once, until: String::new() },
        ];
        assert!(check_cash_forecast_settings(&db.settings.finance.cash_forecast).is_ok());
        let f = forecast(&db, CashScenario::Expected);
        // November is past; December and January are paid, February is after the end.
        assert!(same_amount(f.weeks[1].amount(CashCategory::OtherPayments), 100.0));
        assert!(same_amount(f.weeks[6].amount(CashCategory::OtherPayments), 100.0));
        assert!(same_amount(f.total(CashCategory::OtherPayments), 200.0));
        assert!(same_amount(f.weeks[4].amount(CashCategory::OtherReceipts), 500.0));
        sound(&f);
    }

    #[test]
    fn wrong_settings_are_refused() {
        let ok = CashForecastSettings::default();
        assert!(check_cash_forecast_settings(&ok).is_ok());
        let planned = |p: PlannedCash| CashForecastSettings { planned: vec![p], ..CashForecastSettings::default() };
        let good = PlannedCash { date: "2027-01-31".into(), description: "Loan".into(), amount: -10.0, ..Default::default() };
        assert!(check_cash_forecast_settings(&planned(good.clone())).is_ok());
        assert!(check_cash_forecast_settings(&planned(PlannedCash { description: " ".into(), ..good.clone() })).is_err());
        assert!(check_cash_forecast_settings(&planned(PlannedCash { date: "31.01.2027".into(), ..good.clone() })).is_err());
        assert!(check_cash_forecast_settings(&planned(PlannedCash { amount: 0.0, ..good.clone() })).is_err());
        assert!(check_cash_forecast_settings(&planned(PlannedCash { until: "2027-01-01".into(), ..good })).is_err());
        assert!(check_cash_forecast_settings(&CashForecastSettings { pessimistic_uncollected_pct: 120.0, ..CashForecastSettings::default() }).is_err());
        assert!(check_cash_forecast_settings(&CashForecastSettings { payroll_day: 32, ..CashForecastSettings::default() }).is_err());
        assert!(check_cash_forecast_settings(&CashForecastSettings { minimum_cash: f64::NAN, ..CashForecastSettings::default() }).is_err());
    }
}
