//! Bank accounts in another currency, and settling with credit in another
//! currency (vendor credit notes, customer credit).
//!
//! A bank, cash or card account can be in one of the company's other
//! currencies (Company settings → Finance). Its statement lines and the
//! payments through it are in that currency; the journal entries are in the
//! company's, at the rate of the day, and the line on the account's ledger
//! account keeps the amount in the account's currency
//! ([`JournalLine::amount_currency`]), so the balance in that currency is
//! known. Such an account pays and receives documents in its own currency
//! only (an exchange of money between currencies is the bank's business, not
//! a document's): an invoice in dollars from the dollar account, an invoice
//! in the company's currency from an account in it. The default bank account
//! stays in the company's currency: salaries, refunds and expenses are paid
//! from it. Revaluation values the balance at the rate of the day.
//!
//! Vendor credit notes in another currency are booked like a customer's
//! credit note: at the rate of the bill they credit (else at their own), and
//! what is kept stays with the vendor in the note's currency, at that value.
//! Set against another bill or refunded later, the difference to the value
//! it settles is a realized exchange gain or loss. Customer credit (money
//! kept on account) is in the currency of the account the money came into
//! and settles invoices in that currency only.

use crate::accounting::{AccountRole, BankAccount};
use crate::db::{Ctx, Database, Outcome};
use crate::model::*;
use crate::money::{self, Total};
use crate::tax::Part;
use crate::util::*;

/// The booked value (in the company's currency) of `amount` of a document
/// of `total` booked at `total_company`, of which `paid_company` is settled
/// and `open` is still open: the rest of the value when `amount` settles all
/// that is open, else its share.
pub(crate) fn booked_share(total_company: f64, paid_company: f64, total: f64, open: f64, amount: f64) -> f64 {
    if same_amount(amount, open) {
        money::add(total_company, -paid_company)
    } else {
        money::prorate(total_company, amount, total)
    }
}

/// The value (in the company's currency) that `applied` of an unapplied
/// customer payment in another currency took off customer credits: its
/// share of what the money was booked at, all of it once all is used.
pub(crate) fn credit_value_used(p: &Payment, applied: f64) -> f64 {
    if money::cents(applied) >= money::cents(p.amount) {
        p.amount_company
    } else {
        money::prorate(p.amount_company, applied, p.amount)
    }
}

/// The currency a bank statement file says it is in: the account's currency
/// of a CAMT file (`<Ccy>`, else the currency of its first balance), the
/// currency of the opening balance of an MT940 file (`:60F:`). None when the
/// file does not say.
pub fn statement_currency(format: StatementFormat, content: &str) -> Option<String> {
    let code = |s: &str| -> Option<String> {
        let c: String = s.chars().take(3).collect();
        crate::currency::is_iso_code(&c).then_some(c)
    };
    match format {
        StatementFormat::Camt053 => {
            // `<Ccy>EUR</Ccy>` of the account (with or without a prefix).
            for open in ["<Ccy>", ":Ccy>"] {
                if let Some(i) = content.find(open) {
                    return code(content[i + open.len()..].trim_start());
                }
            }
            // `<Bal>…<Amt Ccy="EUR">`
            let bal = content.find("<Bal>").or_else(|| content.find(":Bal>"))?;
            let rest = &content[bal..];
            let at = rest.find("Ccy=\"")?;
            code(&rest[at + 5..])
        }
        StatementFormat::Mt940 => {
            let line = content.lines().map(str::trim).find(|l| l.starts_with(":60F:") || l.starts_with(":60M:"))?;
            // `:60F:C261130EUR1000,00`: side, date, currency.
            code(line.get(12..)?)
        }
        StatementFormat::Csv => None,
    }
}

/// Check the currencies of the bank accounts in new settings `s` (the
/// company's currency and other currencies already tidied), against the
/// data as it is (`db`): each is the company's currency or one of its
/// other currencies; the default account is in the company's currency; an
/// account that has payments or statement lines keeps its currency.
pub(crate) fn check_bank_currencies(s: &mut Settings, db: &Database) -> Result<(), String> {
    let company = s.currency.trim().to_uppercase();
    for b in s.finance.bank_accounts.iter_mut() {
        b.currency = b.currency.trim().to_uppercase();
    }
    let foreign = |b: &BankAccount| if b.currency.is_empty() || b.currency == company { String::new() } else { b.currency.clone() };
    for b in &s.finance.bank_accounts {
        let cur = foreign(b);
        if !cur.is_empty() && !s.currencies.currencies.contains(&cur) {
            return Err(format!("Bank account {}: {cur} is not one of the company's currencies. Add it under Currencies first", b.code.trim()));
        }
    }
    // Money on its way between two accounts is booked to a transit account
    // from each side, at its value in the company's currency. (Each account
    // has a ledger account of its own: see check_finance_settings.)
    if let Some(b) = s.finance.bank_accounts.iter().find(|b| b.kind == BankAccountKind::Transit && !foreign(b).is_empty()) {
        return Err(format!(
            "Transit account {} stays in the company's currency ({company}): money on its way between accounts in two currencies passes through it at its value in {company}",
            b.code.trim()
        ));
    }
    if let Some(d) = s.finance.bank_accounts.iter().find(|b| b.default).or_else(|| s.finance.bank_accounts.first()) {
        let cur = foreign(d);
        if !cur.is_empty() {
            return Err(format!(
                "Bank account {} is the default one: it is in the company's currency ({company}), because salaries, refunds and expenses are paid from it. Make an account in {company} the default",
                d.code.trim()
            ));
        }
    }
    for b in &s.finance.bank_accounts {
        let Some(old) = db.settings.finance.bank_accounts.iter().find(|o| o.code.trim().eq_ignore_ascii_case(b.code.trim())) else { continue };
        let was = if db.is_foreign(&old.currency) { old.currency.trim().to_uppercase() } else { String::new() };
        let now = foreign(b);
        if was == now {
            continue;
        }
        let used = db.payments.iter().any(|p| db.bank_account(&p.bank_account).code == old.code) || db.bank_transactions.iter().any(|t| db.bank_account(&t.bank_account).code == old.code);
        if used {
            let name = |c: &str| if c.is_empty() { db.company_currency().to_string() } else { c.to_string() };
            return Err(format!(
                "Bank account {} has payments or statement lines in {}: its currency stays. Add another bank account for {}",
                b.code.trim(),
                name(&was),
                name(&now)
            ));
        }
    }
    Ok(())
}

/// The bank accounts in another currency revalued on a day: the lines on
/// their ledger accounts and the gains and losses.
#[derive(Default)]
pub(crate) struct BankRevaluation {
    pub lines: Vec<JournalLine>,
    pub gains: f64,
    pub losses: f64,
    pub rows: Vec<String>,
}

impl Database {
    /// The currency of a bank account (its code; empty: the default one)
    /// when it is another than the company's, else empty.
    pub fn bank_currency(&self, code: &str) -> String {
        let b = self.bank_account(code);
        if self.is_foreign(&b.currency) {
            b.currency.trim().to_uppercase()
        } else {
            String::new()
        }
    }

    /// Whether a document in `currency` (empty: the company's) is in euros.
    pub fn is_euro(&self, currency: &str) -> bool {
        self.currency_of(currency).eq_ignore_ascii_case("EUR")
    }

    /// SEPA files are in euros: refuse a bank account in another currency.
    /// `what`: "transfers", "direct debits".
    pub(crate) fn sepa_bank(&self, bank: &str, what: &str) -> Result<(), String> {
        let b = self.bank_account(bank);
        let cur = self.currency_of(&b.currency).to_uppercase();
        if cur == "EUR" {
            Ok(())
        } else {
            Err(format!("SEPA {what} are in euros only, and bank account {} is in {cur}. Choose an account in euros", b.label()))
        }
    }

    /// `amount` in the currency of bank account `bank` on `date`, in the
    /// company's currency (at the rate of the day for an account in another one).
    pub(crate) fn bank_to_company(&self, bank: &str, amount: f64, date: &str) -> Result<f64, String> {
        let cur = self.bank_currency(bank);
        if cur.is_empty() {
            return Ok(round2(amount));
        }
        let rate = self.rate_on(&cur, date).map_err(|_| {
            format!("Bank account {} is in {cur}, and there is no exchange rate of {cur} for {date}: add it in Company settings → Currencies", self.bank_account(bank).label())
        })?;
        Ok(money::convert(amount, rate))
    }

    /// Mark the line of entry `je` on the ledger account of bank account
    /// `bank` with its amount in the account's currency (signed like
    /// debit − credit), when the account is in another currency.
    pub(crate) fn tag_bank(&mut self, je: Option<Id>, bank: &str, amount: f64) {
        let cur = self.bank_currency(bank);
        if cur.is_empty() {
            return;
        }
        if let Ok(ledger) = self.bank_ledger(bank) {
            self.tag_currency(je, ledger, &cur, amount);
        }
    }

    /// What a payment moved through its bank account, in that account's
    /// currency: its amount, or for a document in another currency paid from
    /// an account in the company's, what the bank booked.
    pub fn payment_bank_amount(&self, p: &Payment) -> f64 {
        if p.currency.is_empty() || p.currency.eq_ignore_ascii_case(&self.bank_currency(&p.bank_account)) {
            p.amount
        } else {
            p.amount_company
        }
    }

    /// The bank account in another currency whose ledger account `acc` is.
    pub(crate) fn foreign_bank_of(&self, acc: &Account) -> Option<&BankAccount> {
        self.settings.finance.bank_accounts.iter().find(|b| self.is_foreign(&b.currency) && self.ledger_code(b) == acc.code)
    }

    /// The IBAN and BIC a SEPA file names for bank account `account`: its
    /// own; an account in the company's currency without one uses the
    /// company's (Company settings). An account in another currency has an
    /// IBAN of its own: the company's is of another account.
    pub(crate) fn sepa_iban(&self, account: &BankAccount) -> Result<(String, String), String> {
        if self.is_foreign(&account.currency) && crate::payroll::iban(&account.iban).is_none() {
            return Err(format!(
                "Bank account {} is in {}, not in the company's currency: enter its own IBAN (and BIC) in Company settings → Finance. The company's IBAN is of its account in {}",
                account.label(),
                account.currency.trim().to_uppercase(),
                self.company_currency()
            ));
        }
        let from = crate::payroll::iban(&account.iban)
            .or_else(|| crate::payroll::iban(&self.settings.bank_iban))
            .ok_or_else(|| format!("Enter the IBAN of {} in Company settings → Finance", account.label()))?;
        let bic = if account.iban.trim().is_empty() { self.settings.bank_bic.clone() } else { account.bic.clone() };
        Ok((from, bic))
    }

    /// Why nothing but payments and statement lines may post to an account:
    /// it is the ledger account of a bank account in another currency, whose
    /// lines carry the amounts in that currency.
    pub(crate) fn foreign_bank_refusal(&self, acc: &Account) -> Option<String> {
        let b = self.foreign_bank_of(acc)?;
        let cur = b.currency.trim().to_uppercase();
        Some(format!(
            "{} {} is the account of {}, which is in {cur}: only its payments and bank statement lines post to it, with their amounts in {cur}.",
            acc.code,
            acc.name,
            b.label()
        ))
    }

    /// The balance of a bank account up to `date` (none: all), in its own
    /// currency and in the books (the company's currency).
    pub fn bank_balances(&self, code: &str, date: Option<&str>) -> (f64, f64) {
        let Ok(ledger) = self.bank_ledger(code) else { return (0.0, 0.0) };
        let cur = self.bank_currency(code);
        let (mut own, mut books) = (Total::default(), Total::default());
        for j in self.journal_entries.iter().filter(|j| j.counts() && date.is_none_or(|d| j.date.as_str() <= d)) {
            for l in j.lines.iter().filter(|l| l.account_id == Some(ledger)) {
                let value = money::add(l.debit, -l.credit);
                books.push(value);
                own.push(if cur.is_empty() { value } else if l.currency.eq_ignore_ascii_case(&cur) { l.amount_currency } else { 0.0 });
            }
        }
        (own.value(), books.value())
    }

    /// The revaluation of the bank accounts in other currencies on `date`:
    /// their balance in their currency at the rate of that day, against
    /// their balance in the books.
    pub(crate) fn bank_revaluation(&self, date: &str) -> Result<BankRevaluation, String> {
        let mut out = BankRevaluation::default();
        let (mut gains, mut losses) = (Total::default(), Total::default());
        let own = self.company_currency().to_string();
        for b in self.settings.finance.bank_accounts.iter().filter(|b| self.is_foreign(&b.currency)) {
            let (balance, books) = self.bank_balances(&b.code, Some(date));
            if money::cents(balance) == 0 && money::cents(books) == 0 {
                continue;
            }
            let cur = b.currency.trim().to_uppercase();
            let rate = self.rate_on(&cur, date)?;
            let now = money::convert(balance, rate);
            let diff = money::add(now, -books);
            if money::cents(diff) == 0 {
                continue;
            }
            if diff > 0.0 {
                gains.push(diff);
            } else {
                losses.push(-diff);
            }
            let (debit, credit) = if diff > 0.0 { (diff, 0.0) } else { (0.0, -diff) };
            out.lines.push(JournalLine {
                account_id: Some(self.bank_ledger(&b.code)?),
                description: format!("{}: {balance:.2} {cur} at {rate}", b.label()),
                debit,
                credit,
                currency: cur.clone(),
                ..Default::default()
            });
            out.rows.push(format!("{} {books:.2} {own} → {now:.2} {own}", b.label()));
        }
        (out.gains, out.losses) = (gains.value(), losses.value());
        Ok(out)
    }

    /// Of a bill in another currency, in the company's currency: the value
    /// the vendor credit set against it took off the credits, and the value
    /// it settled of the bill. Credit set against it later
    /// ([`Self::settle_foreign_vendor_credit`]) is read from its entries; the
    /// credit of a note that credits the bill when posted is booked at the
    /// bill's rate, so both values are the bill's share.
    pub(crate) fn credit_values_on_bill(&self, b: &Bill) -> (f64, f64) {
        let (Ok(credits), Ok(payables)) = (self.acct(crate::seed::VENDOR_CREDITS), self.acct("2000")) else { return (0.0, 0.0) };
        let tail = format!(" set against bill {}", b.number);
        let (mut credit_value, mut bill_value, mut amount) = (Total::default(), Total::default(), Total::default());
        for j in self.journal_entries.iter().filter(|j| j.counts() && j.source == "Purchasing" && j.memo.starts_with("Vendor credit ") && j.memo.ends_with(&tail)) {
            for l in &j.lines {
                if l.account_id == Some(credits) {
                    credit_value.push(money::add(l.credit, -l.debit));
                } else if l.account_id == Some(payables) {
                    bill_value.push(money::add(l.debit, -l.credit));
                    amount.push(l.amount_currency);
                }
            }
        }
        let rest = money::add(b.credited, -amount.value());
        let share = if money::cents(rest) > 0 { money::prorate(b.total_company(), rest, b.total()) } else { 0.0 };
        (money::add(credit_value.value(), share), money::add(bill_value.value(), share))
    }

    /// Use what is left of a vendor credit note in another currency: set it
    /// against the vendor's open bills in its currency, or (`refund`) record
    /// that the vendor paid it back into bank account `bank` (empty: the
    /// first account in its currency, if the company has one, else the
    /// default one), valued at the rate of today. The difference between the
    /// value the credit is booked at and the value it settles is a realized
    /// exchange gain or loss.
    pub(crate) fn settle_foreign_vendor_credit(&mut self, ctx: &Ctx, credit: Bill, refund: bool, bank: &str) -> Result<Outcome, String> {
        let id = credit.id;
        let left = credit.credit_left();
        let currency = credit.currency.trim().to_uppercase();
        let vendor = credit.vendor_id.map(|v| self.title_of(EntityKind::Vendor, v)).unwrap_or_default();
        let credits = self.standard_acct(crate::seed::VENDOR_CREDITS)?;
        if refund {
            let code = match bank.trim() {
                "" => self.settings.finance.bank_accounts.iter().find(|b| b.active && b.currency.trim().eq_ignore_ascii_case(&currency)).map(|b| b.code.trim().to_string()).unwrap_or_default(),
                chosen => chosen.to_string(),
            };
            let key = self.bank_key(&code)?;
            // Into an account in the credit's currency, or in the company's (the bank changes the money).
            let into = self.bank_currency(&key);
            if !into.is_empty() && into != currency {
                return Err(format!(
                    "Bank account {} is in {into}, and {} is in {currency}: choose an account in {currency} or in {}",
                    self.bank_account(&key).label(),
                    credit.number,
                    self.company_currency()
                ));
            }
            let value = booked_share(credit.total_company(), credit.paid_company, credit.total(), left, left);
            let rate = self.rate_on(&currency, &ctx.today).map_err(|_| format!("There is no exchange rate of {currency} for {}: add it in Company settings → Currencies", ctx.today))?;
            let received = money::convert(left, rate);
            let bank = self.bank_ledger(&key)?;
            // Positive: more came in than the credit was booked at, a gain.
            let diff = money::add(received, -value);
            let mut parts = vec![Part::plain(bank, received), Part::plain(credits, -value)];
            if money::cents(diff) != 0 {
                parts.push(Part::plain(self.role_acct(if diff > 0.0 { AccountRole::FxGain } else { AccountRole::FxLoss })?, -diff));
            }
            let pid = self.add(Payment {
                date: ctx.today.clone(),
                direction: PaymentDirection::Incoming,
                amount: left,
                method: "Bank transfer".into(),
                reference: credit.number.clone(),
                bank_account: key.clone(),
                vendor_id: credit.vendor_id,
                currency: currency.clone(),
                amount_company: received,
                settled_company: value,
                ..Default::default()
            });
            let je = self.post_parts(&ctx.today, &format!("Refund of vendor credit {} · {vendor}", credit.number), "Purchasing", &credit.number, parts)?;
            self.tag_currency(je, credits, &currency, -left);
            self.tag_bank(je, &key, left);
            if let Some(p) = self.get_mut::<Payment>(pid) {
                p.journal_id = je;
            }
            if let Some(c) = self.get_mut::<Bill>(id) {
                c.paid = round2(c.paid + left);
                c.refunded = round2(c.refunded + left);
                c.paid_company = money::add(c.paid_company, value);
                c.status = InvoiceStatus::Paid;
            }
            let fx = self.fx_note(pid);
            return Ok(Outcome::new(format!("{left:.2} {currency} received back from {vendor} for {}{fx}", credit.number), Some(EntityKind::Bill), Some(id)));
        }
        let mut open: Vec<Bill> = self
            .bills
            .iter()
            .filter(|b| b.vendor_id == credit.vendor_id && !b.credit_note && b.open_amount() > 0.0 && b.at_rate() && b.currency.trim().eq_ignore_ascii_case(&currency))
            .cloned()
            .collect();
        open.sort_by_key(|b| (b.due_date.clone(), b.id));
        if open.is_empty() {
            return Err(format!("{vendor} has no open bills in {currency} to set the credit against. When the vendor pays it back, use Refund received."));
        }
        let payables = self.acct("2000")?;
        let (mut rest, mut used, mut note_paid) = (left, Vec::new(), credit.paid_company);
        let mut net_fx = Total::default();
        for b in open {
            if rest <= 0.0 {
                break;
            }
            let amount = round2(b.open_amount().min(rest));
            let bill_value = booked_share(b.total_company(), b.paid_company, b.total(), b.open_amount(), amount);
            let note_value = booked_share(credit.total_company(), note_paid, credit.total(), rest, amount);
            // Positive: the credit was booked at more than the payable it
            // settles, a loss.
            let diff = money::add(note_value, -bill_value);
            let mut parts = vec![Part::plain(payables, bill_value), Part::plain(credits, -note_value)];
            if money::cents(diff) != 0 {
                parts.push(Part::plain(self.role_acct(if diff > 0.0 { AccountRole::FxLoss } else { AccountRole::FxGain })?, diff));
            }
            let je = self.post_parts(&ctx.today, &format!("Vendor credit {} set against bill {}", credit.number, b.number), "Purchasing", &credit.number, parts)?;
            self.tag_currency(je, payables, &currency, amount);
            self.tag_currency(je, credits, &currency, -amount);
            if let Some(x) = self.get_mut::<Bill>(b.id) {
                x.paid = round2(x.paid + amount);
                x.credited = round2(x.credited + amount);
                x.paid_company = money::add(x.paid_company, bill_value);
                x.status = if same_amount(x.paid, x.total()) { InvoiceStatus::Paid } else { InvoiceStatus::Partial };
            }
            note_paid = money::add(note_paid, note_value);
            net_fx.push(-diff);
            rest = round2(rest - amount);
            used.push(format!("{} ({amount:.2})", b.number));
        }
        let applied = round2(left - rest);
        if let Some(c) = self.get_mut::<Bill>(id) {
            c.paid = round2(c.paid + applied);
            c.paid_company = note_paid;
            c.status = if same_amount(c.paid, c.total()) { InvoiceStatus::Paid } else { InvoiceStatus::Partial };
        }
        let own = self.company_currency().to_string();
        let mut msg = format!("{applied:.2} {currency} of {} set against {}", credit.number, used.join(", "));
        match net_fx.value() {
            x if money::cents(x) > 0 => msg.push_str(&format!("; exchange gain {x:.2} {own}")),
            x if money::cents(x) < 0 => msg.push_str(&format!("; exchange loss {:.2} {own}", -x)),
            _ => {}
        }
        if rest > 0.0 {
            msg.push_str(&format!("; {rest:.2} {currency} is still left"));
        }
        Ok(Outcome::new(msg, Some(EntityKind::Bill), Some(id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statement_files_say_their_currency() {
        let camt = r#"<Document><BkToCstmrStmt><Stmt><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id><Ccy>USD</Ccy></Acct><Bal><Amt Ccy="USD">1.00</Amt></Bal></Stmt></BkToCstmrStmt></Document>"#;
        assert_eq!(statement_currency(StatementFormat::Camt053, camt).as_deref(), Some("USD"));
        let balance_only = r#"<ns:Stmt><ns:Bal><ns:Amt Ccy="GBP">1.00</ns:Amt></ns:Bal></ns:Stmt>"#;
        assert_eq!(statement_currency(StatementFormat::Camt053, balance_only).as_deref(), Some("GBP"));
        assert_eq!(statement_currency(StatementFormat::Camt053, "<Stmt><Ntry></Ntry></Stmt>"), None);
        let mt940 = ":20:X\n:25:DE89370400440532013000\n:60F:C261130EUR1000,00\n:61:2612011201C119,00NTRFNONREF\n";
        assert_eq!(statement_currency(StatementFormat::Mt940, mt940).as_deref(), Some("EUR"));
        assert_eq!(statement_currency(StatementFormat::Csv, "2026-12-01;x;1"), None);
    }

    #[test]
    fn shares_of_a_booked_value_add_up_to_it() {
        // 1,190.00 booked at 1,071.00: a third, then the rest.
        let third = booked_share(1071.0, 0.0, 1190.0, 1190.0, 396.67);
        assert_eq!(third, 357.0);
        assert_eq!(booked_share(1071.0, third, 1190.0, 793.33, 793.33), 714.0);
        let p = Payment { amount: 100.0, amount_company: 92.0, ..Default::default() };
        assert_eq!(credit_value_used(&p, 33.33), 30.66);
        assert_eq!(credit_value_used(&p, 100.0), 92.0);
    }
}
