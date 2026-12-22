//! Currencies: the company's own and the others it invoices and pays in.
//!
//! The books are kept in the company's currency ([`crate::model::Settings::currency`]).
//! A customer or vendor can have a currency of its own; its quotations,
//! orders, invoices, bills and payments are then in that currency: their
//! lines, totals and what was paid stay in it. An exchange rate (units of
//! the company's currency for one unit of the other) is fixed when an
//! invoice or bill is posted, and everything it books (receivables or
//! payables, revenue or costs, VAT) is booked at that rate.
//!
//! A payment of such a document books what it settles of the receivable or
//! payable at the document's rate and what the bank really received or paid
//! in the company's currency; the difference is a realized exchange gain or
//! loss. At a month end, [`Database::revalue_open_items`] values what is
//! still open at the rate of that day and books the difference as unrealized
//! gains or losses, taken back the next day.
//!
//! Data from before currencies has none: an empty currency is the
//! company's, and such documents behave exactly as they always did.

use serde::{Deserialize, Serialize};

use crate::accounting::AccountRole;
use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::{self, Total};
use crate::tax::{Part, TaxRole};
use crate::util::*;

/// The source of the entries of a revaluation (and their reversals).
pub const REVALUATION_SOURCE: &str = "Revaluation";

/// The memo of a revaluation of the bank accounts in other currencies (it is not reversed).
const BANK_REVALUATION: &str = "Revaluation of bank accounts in other currencies";

/// An exchange rate of a day.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExchangeRate {
    /// `YYYY-MM-DD`: the rate holds from this day until the next rate.
    pub date: String,
    /// ISO 4217 code, such as `USD`.
    pub currency: String,
    /// Units of the company's currency for one unit of `currency`
    /// (company EUR, 1 USD = 0.92 EUR: 0.92).
    pub rate: f64,
}

/// Company settings → Currencies.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CurrencySettings {
    /// The currencies the company works with besides its own (ISO 4217).
    pub currencies: Vec<String>,
    /// Exchange rates by day; the rate of a day is the latest on or before it.
    pub rates: Vec<ExchangeRate>,
}

/// A currency code as ISO 4217 writes it: three capital letters.
pub fn is_iso_code(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())
}

/// Check (and tidy: codes in capitals, dates as `YYYY-MM-DD`, rates by
/// currency and date) the currency settings of a company whose own currency
/// is `company`, before they are saved.
pub fn check_currency_settings(s: &mut CurrencySettings, company: &str, db: &Database) -> Result<(), String> {
    let company = company.trim().to_uppercase();
    let mut codes: Vec<String> = Vec::new();
    for c in &s.currencies {
        let code = c.trim().to_uppercase();
        if code.is_empty() {
            continue;
        }
        if !is_iso_code(&code) {
            return Err(format!("'{}' is not a currency code: use the three letters of ISO 4217, such as USD", c.trim()));
        }
        if code == company {
            return Err(format!("{code} is the company's own currency: list only the others"));
        }
        if codes.contains(&code) {
            return Err(format!("The currency {code} is listed twice"));
        }
        codes.push(code);
    }
    let mut rates: Vec<ExchangeRate> = Vec::new();
    for r in &s.rates {
        let currency = r.currency.trim().to_uppercase();
        if !codes.contains(&currency) {
            return Err(format!("Exchange rate of {}: add {} to the currencies first", r.date.trim(), if currency.is_empty() { "its currency" } else { currency.as_str() }));
        }
        let date = canonical_date(&r.date).ok_or_else(|| format!("Exchange rate of {currency}: '{}' is not a date; enter it like 2026-12-31", r.date.trim()))?;
        if !r.rate.is_finite() || r.rate <= 0.0 {
            return Err(format!("Exchange rate of {currency} on {date}: the rate must be greater than zero"));
        }
        if rates.iter().any(|x| x.currency == currency && x.date == date) {
            return Err(format!("There are two rates of {currency} for {date}"));
        }
        rates.push(ExchangeRate { date, currency, rate: r.rate });
    }
    rates.sort_by(|a, b| a.currency.cmp(&b.currency).then_with(|| a.date.cmp(&b.date)));
    // A currency of open documents stays.
    let open = db
        .invoices
        .iter()
        .filter(|i| matches!(i.status, InvoiceStatus::Draft | InvoiceStatus::Posted | InvoiceStatus::Partial))
        .map(|i| i.currency.trim())
        .chain(db.bills.iter().filter(|b| matches!(b.status, InvoiceStatus::Draft | InvoiceStatus::Posted | InvoiceStatus::Partial)).map(|b| b.currency.trim()));
    for c in open {
        let c = c.to_uppercase();
        if !c.is_empty() && c != company && !codes.contains(&c) {
            return Err(format!("{c} is the currency of open invoices or bills: keep it in the list"));
        }
    }
    s.currencies = codes;
    s.rates = rates;
    Ok(())
}

/// Exchange rates from a table with one rate per line: `date;currency;rate`
/// (also separated by commas or tabs; with semicolons the rate may have a
/// decimal comma). A first line that is not a rate (a header) is skipped.
pub fn parse_rates(text: &str) -> Result<Vec<ExchangeRate>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (fields, comma_decimal): (Vec<&str>, bool) = if line.contains(';') {
            (line.split(';').collect(), true)
        } else if line.contains('\t') {
            (line.split('\t').collect(), true)
        } else {
            (line.split(',').collect(), false)
        };
        let fields: Vec<&str> = fields.into_iter().map(|f| f.trim().trim_matches('"').trim()).collect();
        let date = fields.first().and_then(|d| canonical_date(d));
        let Some(date) = date else {
            if n == 0 {
                continue;
            }
            return Err(format!("Line {}: '{}' is not a date; enter it like 2026-12-31", n + 1, fields.first().copied().unwrap_or("")));
        };
        if fields.len() < 3 {
            return Err(format!("Line {}: write date, currency and rate", n + 1));
        }
        let currency = fields[1].to_uppercase();
        if !is_iso_code(&currency) {
            return Err(format!("Line {}: '{}' is not a currency code", n + 1, fields[1]));
        }
        let text = if comma_decimal { fields[2].replace(',', ".") } else { fields[2].to_string() };
        let rate: f64 = text.parse().map_err(|_| format!("Line {}: '{}' is not a rate", n + 1, fields[2]))?;
        if !rate.is_finite() || rate <= 0.0 {
            return Err(format!("Line {}: the rate must be greater than zero", n + 1));
        }
        out.push(ExchangeRate { date, currency, rate });
    }
    Ok(out)
}

/// Turn the parts of a posting in a document's currency into the company's
/// currency at `rate`. Every part not on `control` (the receivable or
/// payable) is converted on its own, so a line's VAT is rounded once. The
/// parts on `control` become `control_value` together (the first one takes
/// it); without a value given they take what balances the rest. With one
/// given, the cents of rounding go to the largest part that is neither VAT
/// nor on `control`. Returns what is on `control`.
pub(crate) fn convert_parts(parts: &mut [Part], rate: f64, control: Id, control_value: Option<f64>) -> f64 {
    for p in parts.iter_mut().filter(|p| p.account != control) {
        p.amount = money::convert(p.amount, rate);
    }
    let others = money::sum(parts.iter().filter(|p| p.account != control).map(|p| p.amount));
    let value = control_value.unwrap_or(-others);
    let mut first = true;
    for p in parts.iter_mut().filter(|p| p.account == control) {
        p.amount = if first { value } else { 0.0 };
        first = false;
    }
    let diff = money::add(-others, -value);
    if money::cents(diff) != 0 {
        let is_vat = |p: &Part| p.tax.as_ref().is_some_and(|t| matches!(t.role, TaxRole::SaleTax | TaxRole::Input | TaxRole::PurchaseDue));
        let largest = |vat_too: bool| {
            parts
                .iter()
                .enumerate()
                .filter(|&(_, p)| p.account != control && (vat_too || !is_vat(p)))
                .max_by(|a, b| a.1.amount.abs().total_cmp(&b.1.amount.abs()))
                .map(|(i, _)| i)
        };
        if let Some(i) = largest(false).or_else(|| largest(true)) {
            parts[i].amount = money::add(parts[i].amount, diff);
        }
    }
    value
}

/// The values of an invoice or bill in the company's currency.
macro_rules! company_values {
    ($($doc:ty),+) => {$(
        impl $doc {
            /// Booked at an exchange rate: posted in another currency (or a
            /// draft whose rate was entered).
            pub fn at_rate(&self) -> bool {
                self.exchange_rate > 0.0
            }
            /// An amount of the document in the company's currency, at its rate.
            pub fn in_company(&self, amount: f64) -> f64 {
                if self.at_rate() {
                    money::convert(amount, self.exchange_rate)
                } else {
                    amount
                }
            }
            /// The total in the company's currency: as booked on receivables
            /// or payables once posted.
            pub fn total_company(&self) -> f64 {
                if self.at_rate() && money::cents(self.company_total) != 0 {
                    self.company_total
                } else {
                    self.in_company(self.total())
                }
            }
            /// What is open, in the company's currency, at the value it is booked at.
            pub fn open_company(&self) -> f64 {
                let open = self.open_amount();
                if !self.at_rate() || money::cents(open) == 0 {
                    return open;
                }
                money::add(self.total_company(), -self.paid_company)
            }
        }
    )+};
}

company_values!(Invoice, Bill);

impl Database {
    /// The company's currency (ISO 4217).
    pub fn company_currency(&self) -> &str {
        self.settings.currency.trim()
    }

    /// The currency of a document or partner: its own, else the company's.
    pub fn currency_of<'a>(&'a self, currency: &'a str) -> &'a str {
        match currency.trim() {
            "" => self.company_currency(),
            c => c,
        }
    }

    /// Whether `currency` is another than the company's (empty: the company's).
    pub fn is_foreign(&self, currency: &str) -> bool {
        let c = currency.trim();
        !c.is_empty() && !c.eq_ignore_ascii_case(self.company_currency())
    }

    /// The exchange rate of `currency` on `date`: the latest rate on or before
    /// it (1 for the company's own currency).
    pub fn rate_on(&self, currency: &str, date: &str) -> Result<f64, String> {
        if !self.is_foreign(currency) {
            return Ok(1.0);
        }
        let code = currency.trim().to_uppercase();
        let day = canonical_date(date).unwrap_or_else(|| date.trim().to_string());
        self.settings
            .currencies
            .rates
            .iter()
            .filter(|r| r.currency == code && r.date.as_str() <= day.as_str())
            .max_by(|a, b| a.date.cmp(&b.date))
            .map(|r| r.rate)
            .ok_or_else(|| format!("There is no exchange rate of {code} on or before {day}: add it in Company settings → Currencies"))
    }

    /// The rate of `currency` on `date` for figures that must not fail
    /// (reports, forecasts): the rate of the day, else the earliest one
    /// known, else 1.
    pub fn rate_or_latest(&self, currency: &str, date: &str) -> f64 {
        if let Ok(r) = self.rate_on(currency, date) {
            return r;
        }
        let code = currency.trim().to_uppercase();
        self.settings.currencies.rates.iter().filter(|r| r.currency == code).min_by(|a, b| a.date.cmp(&b.date)).map_or(1.0, |r| r.rate)
    }

    /// `amount` in `currency` in the company's currency: at `rate` when one
    /// is fixed (> 0), else at the rate of `date` (see [`Self::rate_or_latest`]).
    pub fn to_company(&self, currency: &str, rate: f64, amount: f64, date: &str) -> f64 {
        if !self.is_foreign(currency) {
            amount
        } else if rate > 0.0 {
            money::convert(amount, rate)
        } else {
            money::convert(amount, self.rate_or_latest(currency, date))
        }
    }

    /// An amount in the company's currency in `currency`, at the rate of
    /// `date`, rounded to cents.
    pub fn from_company(&self, currency: &str, amount: f64, date: &str) -> f64 {
        if self.is_foreign(currency) {
            money::prorate(amount, 1.0, self.rate_or_latest(currency, date))
        } else {
            amount
        }
    }

    /// The currency of a document made from another (an invoice of an
    /// order, a bill of a purchase order): that one's. One in the company's
    /// currency is written out when the partner has another, so that the
    /// partner's does not take over.
    pub(crate) fn inherited_currency(&self, source: &str, partner: &str) -> String {
        match source.trim() {
            "" if self.is_foreign(partner) => self.company_currency().to_string(),
            c => c.to_uppercase(),
        }
    }

    /// Unit price and discount of a product for a customer, in `currency`:
    /// from the customer's price list (its prices are in the list's
    /// currency), else for a document in another currency the product's
    /// price converted at the rate of `date`. For the company's currency and
    /// a list in it, the same as [`Self::price_for`].
    pub fn price_for_in(&self, customer_id: Option<Id>, product_id: Id, qty: f64, date: &str, currency: &str) -> Option<(f64, f64)> {
        let list = customer_id.and_then(|c| self.get::<Customer>(c)).and_then(|c| c.price_list_id).and_then(|p| self.get::<PriceList>(p));
        let list_price = self.get::<Product>(product_id).map_or(0.0, |p| p.sale_price);
        let Some((price, discount)) = self.price_for(customer_id, product_id, qty, date) else {
            return self.is_foreign(currency).then(|| (self.from_company(currency, list_price, date), 0.0));
        };
        // The list's own price for the line, or the product's price.
        let own = list.and_then(|l| {
            l.lines
                .iter()
                .filter(|x| x.product_id == Some(product_id) && qty + 1e-9 >= x.min_qty)
                .max_by(|a, b| a.min_qty.total_cmp(&b.min_qty))
        });
        let list_currency = list.map(|l| l.currency.as_str()).unwrap_or("");
        let price = if own.is_some_and(|x| x.unit_price > 0.0) {
            if self.currency_of(list_currency).eq_ignore_ascii_case(self.currency_of(currency)) {
                price
            } else {
                self.from_company(currency, self.to_company(list_currency, 0.0, price, date), date)
            }
        } else {
            self.from_company(currency, price, date)
        };
        Some((price, discount))
    }

    /// Fill prices from the customer's price list on lines that have none,
    /// for a document in `currency` (per stock unit: a line in another unit
    /// costs that many).
    pub fn apply_prices_in(&self, customer_id: Option<Id>, date: &str, currency: &str, lines: &mut [DocLine]) {
        for l in lines.iter_mut() {
            let Some(pid) = l.product_id else { continue };
            if l.unit_price == 0.0 && l.discount_pct == 0.0 {
                if let Some((price, disc)) = self.price_for_in(customer_id, pid, l.stock_quantity(), date, currency) {
                    l.unit_price = if l.factor() == 1.0 { price } else { (price * l.factor() * 1_000_000.0).round() / 1_000_000.0 };
                    l.discount_pct = disc;
                }
            }
        }
    }

    /// The rate a document in `currency` is posted at: the one entered on it,
    /// else the rate of its date. `what`: "invoice", "bill" …
    pub(crate) fn posting_rate(&self, currency: &str, entered: f64, date: &str, what: &str) -> Result<f64, String> {
        if entered > 0.0 {
            return Ok(entered);
        }
        self.rate_on(currency, date).map_err(|_| {
            let c = currency.trim().to_uppercase();
            format!("There is no exchange rate of {c} for the {what} of {date}: enter the rate on the {what}, or add the rates of {c} in Company settings → Currencies")
        })
    }

    /// Check and tidy the currency and rate of a document or partner when it
    /// is saved: the currency is the company's or one of its currencies (in
    /// capitals); a rate belongs only to another currency and is never negative.
    pub(crate) fn check_doc_currency(&self, currency: &mut String, rate: &mut f64) -> Result<(), String> {
        let code = currency.trim().to_uppercase();
        if !code.is_empty() && !code.eq_ignore_ascii_case(self.company_currency()) && !self.settings.currencies.currencies.contains(&code) {
            return Err(format!(
                "{code} is not one of the company's currencies: add it in Company settings → Currencies, or leave the currency empty for {}",
                self.company_currency()
            ));
        }
        if !rate.is_finite() || *rate < 0.0 {
            return Err("The exchange rate cannot be negative".into());
        }
        *currency = code;
        if !self.is_foreign(currency) {
            *rate = 0.0;
        }
        Ok(())
    }

    /// The currency a new document of a customer gets (empty: the company's).
    pub fn customer_currency(&self, customer: Option<Id>) -> String {
        customer.and_then(|c| self.get::<Customer>(c)).map(|c| c.currency.trim().to_uppercase()).unwrap_or_default()
    }

    /// The currency a new document of a vendor gets (empty: the company's).
    pub fn vendor_currency(&self, vendor: Option<Id>) -> String {
        vendor.and_then(|v| self.get::<Vendor>(v)).map(|v| v.currency.trim().to_uppercase()).unwrap_or_default()
    }

    /// Mark the lines of entry `je` on `account` with the currency of the
    /// document and its amount in it (signed like debit − credit).
    pub(crate) fn tag_currency(&mut self, je: Option<Id>, account: Id, currency: &str, amount: f64) {
        if !self.is_foreign(currency) {
            return;
        }
        if let Some(j) = je.and_then(|j| self.get_mut::<JournalEntry>(j)) {
            if let Some(l) = j.lines.iter_mut().find(|l| l.account_id == Some(account)) {
                l.currency = currency.trim().to_uppercase();
                l.amount_currency = round2(amount);
            }
        }
    }

    // ───────────────────────── revaluation ─────────────────────────

    /// Value the open invoices and bills in other currencies (and the credit
    /// left in them: of vendor credit notes, kept for customers) at the rate
    /// of `date` (empty: today) and post the difference to their booked value
    /// as unrealized exchange gains and losses; the entry is reversed on the
    /// next day. Bank accounts in other currencies are valued at that rate
    /// too: the difference to their balance in the books is a valuation gain
    /// or loss on the same unrealized accounts, but it stays (it is not
    /// reversed), because money leaving such an account is booked at the
    /// rate of its day, not at the value the books carry: without the
    /// revaluation staying, an account with no money left could keep a
    /// balance in the company's currency. See [`crate::fx_bank`]. Once per
    /// date; bank accounts not before a date they were revalued on.
    pub(crate) fn revalue_open_items(&mut self, ctx: &Ctx, date: &str) -> Result<Outcome, String> {
        let date = match date.trim() {
            "" => ctx.today.clone(),
            d => canonical_date(d).ok_or_else(|| format!("'{d}' is not a valid date; enter it like 2026-12-31"))?,
        };
        let reference = format!("REVAL-{date}");
        if let Some(j) = self.journal_entries.iter().find(|j| j.source == REVALUATION_SOURCE && j.reference == reference && j.counts()) {
            return Err(format!("The open items were revalued on {date} already ({})", j.number));
        }
        self.check_open(&date)?;
        let receivables = self.acct("1100")?;
        let payables = self.acct("2000")?;
        let mut lines: Vec<JournalLine> = Vec::new();
        let mut rows: Vec<String> = Vec::new();
        let (mut gains, mut losses) = (Total::default(), Total::default());
        // (account, document, currency, open, booked, receivable)
        let mut items: Vec<(Id, String, String, f64, f64, bool)> = Vec::new();
        for i in self.invoices.iter().filter(|i| i.at_rate() && self.is_foreign(&i.currency) && money::cents(i.open_amount()) > 0 && i.date.as_str() <= date.as_str()) {
            items.push((receivables, format!("Invoice {}", i.number), i.currency.clone(), i.open_amount(), i.open_company(), true));
        }
        for b in self.bills.iter().filter(|b| b.at_rate() && self.is_foreign(&b.currency) && money::cents(b.open_amount()) > 0 && b.date.as_str() <= date.as_str()) {
            items.push((payables, format!("Bill {}", b.number), b.currency.clone(), b.open_amount(), b.open_company(), false));
        }
        // Credit in other currencies: left of vendor credit notes (owed to
        // the company) and kept for customers (owed to them).
        if let Ok(credits) = self.acct(crate::seed::VENDOR_CREDITS) {
            for c in self.bills.iter().filter(|c| c.credit_note && c.at_rate() && self.is_foreign(&c.currency) && money::cents(c.credit_left()) > 0 && c.date.as_str() <= date.as_str()) {
                items.push((credits, format!("Vendor credit note {}", c.number), c.currency.clone(), c.credit_left(), money::add(c.total_company(), -c.paid_company), true));
            }
        }
        if let Ok(credits) = self.acct(crate::seed::CUSTOMER_CREDITS) {
            for p in self.payments.iter().filter(|p| !p.currency.is_empty() && p.invoice_id.is_none() && p.date.as_str() <= date.as_str()) {
                let left = Self::unapplied_left(p);
                if money::cents(left) > 0 {
                    let booked = money::add(p.amount_company, -crate::fx_bank::credit_value_used(p, p.applied));
                    items.push((credits, format!("Customer credit {}", p.number), p.currency.clone(), left, booked, false));
                }
            }
        }
        // The bank accounts' revaluations stay: once one is booked, an earlier
        // date would count the difference twice.
        let later = self
            .journal_entries
            .iter()
            .filter(|j| j.counts() && j.source == REVALUATION_SOURCE && j.memo.starts_with(BANK_REVALUATION) && j.date.as_str() > date.as_str())
            .map(|j| j.date.clone())
            .max();
        let bank = match &later {
            Some(_) => crate::fx_bank::BankRevaluation::default(),
            None => self.bank_revaluation(&date)?,
        };
        if let Some(d) = later.as_deref().filter(|_| items.is_empty()) {
            return Err(format!("Nothing to revalue on {date}: no invoice or bill in another currency is open, and the bank accounts were revalued on {d} already"));
        }
        if items.is_empty() && bank.lines.is_empty() {
            return Err(format!("Nothing to revalue: no invoice or bill in another currency is open on {date}, and no bank account in another currency has a balance"));
        }
        let own = self.company_currency().to_string();
        for (account, what, currency, open, booked, receivable) in items {
            let rate = self.rate_on(&currency, &date)?;
            let now = money::convert(open, rate);
            let diff = money::add(now, -booked);
            if money::cents(diff) == 0 {
                continue;
            }
            // A receivable worth more, or a payable worth less, is a gain.
            let effect = if receivable { diff } else { -diff };
            if effect > 0.0 {
                gains.push(effect);
            } else {
                losses.push(-effect);
            }
            // A receivable worth more and a payable worth less are debits.
            let debit_side = if receivable { diff > 0.0 } else { diff < 0.0 };
            let (debit, credit) = if debit_side { (diff.abs(), 0.0) } else { (0.0, diff.abs()) };
            lines.push(JournalLine {
                account_id: Some(account),
                description: format!("{what}: {open:.2} {currency} at {rate}"),
                debit,
                credit,
                currency: currency.clone(),
                ..Default::default()
            });
            rows.push(format!("{what} {} {own} → {} {own}", fmt2(booked), fmt2(now)));
        }
        let (gains, losses) = (gains.value(), losses.value());
        let mut done: Vec<String> = Vec::new();
        let mut first = None;
        if !lines.is_empty() {
            if money::cents(gains) != 0 {
                let a = self.role_acct(AccountRole::FxUnrealizedGain)?;
                lines.push(JournalLine { account_id: Some(a), description: "Unrealized exchange gains".into(), credit: gains, ..Default::default() });
            }
            if money::cents(losses) != 0 {
                let a = self.role_acct(AccountRole::FxUnrealizedLoss)?;
                lines.push(JournalLine { account_id: Some(a), description: "Unrealized exchange losses".into(), debit: losses, ..Default::default() });
            }
            let next = add_days(&date, 1);
            let je = self.post_je_lines(&date, &format!("Revaluation of open items in other currencies on {date}"), REVALUATION_SOURCE, &reference, lines)?;
            let number = je.and_then(|j| self.get::<JournalEntry>(j)).map(|j| j.number.clone()).unwrap_or_default();
            self.reverse_je(je, &next, &format!("Reversal of revaluation {number} of {date}"))?;
            let net = money::add(gains, -losses);
            done.push(format!(
                "Open items revalued on {date} ({number}, reversed on {next}): {} {own} gains, {} {own} losses, net {} {own}. {}",
                fmt2(gains),
                fmt2(losses),
                fmt2(net),
                rows.join("; ")
            ));
            first = je;
        }
        if !bank.lines.is_empty() {
            let mut lines = bank.lines;
            // Valuation differences, as of the open items, but kept.
            if money::cents(bank.gains) != 0 {
                let a = self.role_acct(AccountRole::FxUnrealizedGain)?;
                lines.push(JournalLine { account_id: Some(a), description: "Unrealized exchange gains on bank accounts".into(), credit: bank.gains, ..Default::default() });
            }
            if money::cents(bank.losses) != 0 {
                let a = self.role_acct(AccountRole::FxUnrealizedLoss)?;
                lines.push(JournalLine { account_id: Some(a), description: "Unrealized exchange losses on bank accounts".into(), debit: bank.losses, ..Default::default() });
            }
            let je = self.post_je_lines(&date, &format!("{BANK_REVALUATION} on {date}"), REVALUATION_SOURCE, &reference, lines)?;
            let number = je.and_then(|j| self.get::<JournalEntry>(j)).map(|j| j.number.clone()).unwrap_or_default();
            done.push(format!(
                "Bank accounts revalued on {date} ({number}, kept: money leaving them is booked at the rate of its day): {} {own} gains, {} {own} losses. {}",
                fmt2(bank.gains),
                fmt2(bank.losses),
                bank.rows.join("; ")
            ));
            first = first.or(je);
        }
        if let Some(d) = later.as_deref().filter(|_| !done.is_empty()) {
            done.push(format!("The bank accounts were revalued on {d} already: not again on an earlier date."));
        }
        if done.is_empty() {
            return Err(format!("Nothing to revalue on {date}: the open items are booked at the rates of that day"));
        }
        Ok(Outcome::new(done.join(" "), Some(EntityKind::JournalEntry), first))
    }
}

fn fmt2(x: f64) -> String {
    format!("{x:.2}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-13";

    fn with_usd(rates: &[(&str, f64)]) -> Database {
        let mut db = Database::demo(TODAY);
        db.settings.currencies.currencies = vec!["USD".into()];
        db.settings.currencies.rates = rates.iter().map(|(d, r)| ExchangeRate { date: d.to_string(), currency: "USD".into(), rate: *r }).collect();
        db
    }

    #[test]
    fn the_rate_of_a_day_is_the_latest_on_or_before_it() {
        let db = with_usd(&[("2026-12-01", 0.90), ("2026-12-10", 0.92)]);
        assert_eq!(db.rate_on("USD", "2026-12-01"), Ok(0.90));
        assert_eq!(db.rate_on("usd", "2026-12-09"), Ok(0.90));
        assert_eq!(db.rate_on("USD", "2026-12-31"), Ok(0.92));
        assert!(db.rate_on("USD", "2026-11-30").is_err());
        assert_eq!(db.rate_on("", "2026-11-30"), Ok(1.0));
        assert_eq!(db.rate_on("EUR", "2026-11-30"), Ok(1.0));
        assert_eq!(db.rate_or_latest("USD", "2026-11-30"), 0.90);
        assert_eq!(db.to_company("USD", 0.0, 100.0, "2026-12-31"), 92.0);
        assert_eq!(db.to_company("USD", 0.5, 100.0, "2026-12-31"), 50.0);
        assert_eq!(db.to_company("", 0.5, 100.0, "2026-12-31"), 100.0);
    }

    #[test]
    fn settings_are_checked_and_tidied() {
        let db = Database::demo(TODAY);
        let mut s = CurrencySettings {
            currencies: vec![" usd ".into(), "gbp".into()],
            rates: vec![
                ExchangeRate { date: "2026-12-02".into(), currency: "usd".into(), rate: 0.9 },
                ExchangeRate { date: "2026-12-01".into(), currency: "USD".into(), rate: 0.91 },
            ],
        };
        assert!(check_currency_settings(&mut s, "EUR", &db).is_ok());
        assert_eq!(s.currencies, vec!["USD".to_string(), "GBP".to_string()]);
        assert_eq!(s.rates[0].date, "2026-12-01");
        for bad in [
            CurrencySettings { currencies: vec!["US".into()], ..Default::default() },
            CurrencySettings { currencies: vec!["EUR".into()], ..Default::default() },
            CurrencySettings { currencies: vec!["USD".into(), "usd".into()], ..Default::default() },
            CurrencySettings { currencies: vec!["USD".into()], rates: vec![ExchangeRate { date: "2026-12-01".into(), currency: "GBP".into(), rate: 1.1 }] },
            CurrencySettings { currencies: vec!["USD".into()], rates: vec![ExchangeRate { date: "2026-12-01".into(), currency: "USD".into(), rate: 0.0 }] },
            CurrencySettings { currencies: vec!["USD".into()], rates: vec![ExchangeRate { date: "1.12.".into(), currency: "USD".into(), rate: 0.9 }] },
        ] {
            let mut bad = bad;
            assert!(check_currency_settings(&mut bad, "EUR", &db).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn rates_are_read_from_a_table() {
        let rates = parse_rates("Date;Currency;Rate\n2026-12-01;usd;0,92\n\n2026-12-02,GBP,1.17\n").unwrap();
        assert_eq!(rates.len(), 2);
        assert_eq!((rates[0].currency.as_str(), rates[0].rate), ("USD", 0.92));
        assert_eq!((rates[1].date.as_str(), rates[1].rate), ("2026-12-02", 1.17));
        assert!(parse_rates("2026-12-01;USD;-1").is_err());
        assert!(parse_rates("2026-12-01;US;1").is_err());
        assert!(parse_rates("2026-12-01;USD;1\nyesterday;USD;1").is_err());
    }

    #[test]
    fn converted_parts_balance_and_round_once() {
        let (rev, vat, ar) = (1, 2, 3);
        let tag = |role| Some(crate::tax::TaxTag { code: "S".into(), role });
        let part = |account, amount, role: Option<TaxRole>| Part { account, amount, cost_center: None, project: None, tax: role.and_then(tag) };
        let mut parts = vec![part(rev, -33.33, Some(TaxRole::SaleBase)), part(rev, -33.33, Some(TaxRole::SaleBase)), part(vat, -12.66, Some(TaxRole::SaleTax)), part(ar, 79.32, None)];
        let booked = convert_parts(&mut parts, 0.333, ar, None);
        assert_eq!(money::cents(money::sum(parts.iter().map(|p| p.amount))), 0);
        assert_eq!(booked, 26.42); // 11.10 + 11.10 + 4.22
        let mut parts = vec![part(rev, -100.0, Some(TaxRole::SaleBase)), part(vat, -19.0, Some(TaxRole::SaleTax)), part(ar, 119.0, None)];
        assert_eq!(convert_parts(&mut parts, 0.9, ar, Some(107.2)), 107.2);
        assert_eq!(money::cents(money::sum(parts.iter().map(|p| p.amount))), 0);
        assert_eq!(parts[1].amount, -17.1, "the VAT is converted, never adjusted");
        assert_eq!(parts[0].amount, -90.1);
    }
}
