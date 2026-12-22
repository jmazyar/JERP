//! VAT: tax on documents against the VAT accounts.

use std::collections::BTreeMap;

use rust_decimal::Decimal;

use super::{amount, AreaReport, Finding, Ledger, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;
use crate::tax::{TaxCode, TaxKind};

pub(super) const AREA: &str = "Tax (VAT)";

pub(super) fn check(db: &Database, ledger: &Ledger) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let counts = |s: InvoiceStatus| !matches!(s, InvoiceStatus::Draft | InvoiceStatus::Cancelled);
    // What the documents put on each VAT account (by account code): VAT owed
    // (credits) and input VAT (debits), by the tax codes of their lines.
    let mut owed: BTreeMap<String, Decimal> = BTreeMap::new();
    let mut input: BTreeMap<String, Decimal> = BTreeMap::new();
    for standard in ["2100", "1400"] {
        let map = if standard == "2100" { &mut owed } else { &mut input };
        map.entry(standard.to_string()).or_default();
    }
    let account = |c: &TaxCode, output: bool| {
        let (a, standard) = if output { (&c.output_account, "2100") } else { (&c.input_account, "1400") };
        if a.trim().is_empty() { standard.to_string() } else { a.trim().to_string() }
    };
    let add = |map: &mut BTreeMap<String, Decimal>, acc: String, x: f64| *map.entry(acc).or_default() += money::dec(x);
    // Output VAT: posted invoices minus credit notes.
    // In another currency: each line's VAT at the document's rate, as posted.
    for i in db.invoices.iter().filter(|i| counts(i.status)) {
        for l in &i.lines {
            add(&mut owed, account(&db.line_tax(l), true), i.in_company(l.tax()));
        }
    }
    for x in db.return_orders.iter().filter(|x| x.status == ReturnStatus::Credited) {
        // What was booked, which can differ by cents from the lines: the
        // difference is on the account of the largest VAT.
        let foreign = x.exchange_rate > 0.0 && db.is_foreign(&x.currency);
        let at_rate = |t: f64| if foreign { money::convert(t, x.exchange_rate) } else { t };
        let mut largest: Option<(String, f64)> = None;
        let mut lines_tax = 0.0;
        for l in &x.lines {
            let acc = account(&db.line_tax(l), true);
            let tax = at_rate(l.tax());
            add(&mut owed, acc.clone(), -tax);
            lines_tax = money::add(lines_tax, tax);
            if largest.as_ref().is_none_or(|(_, t)| tax.abs() > t.abs()) {
                largest = Some((acc, tax));
            }
        }
        // In another currency the VAT lines of its entry, in the company's.
        let booked = if foreign {
            x.journal_id.and_then(|j| db.get::<JournalEntry>(j)).map_or(lines_tax, |je| {
                money::sum(je.lines.iter().filter(|l| l.tax.as_ref().is_some_and(|t| t.role == crate::tax::TaxRole::SaleTax)).map(|l| money::add(l.debit, -l.credit)))
            })
        } else {
            db.credited_amounts(x).1
        };
        let acc = largest.map_or_else(|| "2100".to_string(), |(a, _)| a);
        add(&mut owed, acc, -money::add(booked, -lines_tax));
    }
    r.checked += db.invoices.len() + db.return_orders.len();
    // Input VAT: posted bills minus vendor credit notes, and the VAT owed on
    // intra-EU acquisitions and reverse charge.
    let deductible = db.settings.tax.input_tax_deductible;
    for b in db.bills.iter().filter(|b| counts(b.status)) {
        let sign = if b.credit_note { -1.0 } else { 1.0 };
        for l in &b.lines {
            let c = db.line_tax(l);
            let mut reclaim = b.in_company(l.tax());
            if c.kind == TaxKind::ImportVat {
                reclaim = money::add(reclaim, b.in_company(l.subtotal()));
            }
            if c.kind.self_assessed() {
                let due = b.in_company(money::percent_of(l.subtotal(), c.rate));
                add(&mut owed, account(&c, true), sign * due);
                reclaim = money::add(reclaim, due);
            }
            if deductible {
                add(&mut input, account(&c, false), sign * reclaim);
            }
        }
    }
    // VAT on expense receipts booked as input tax (Company settings → People).
    for c in db.expense_claims.iter().filter(|c| c.journal_id.is_some()) {
        add(&mut input, "1400".to_string(), c.vat_reclaimed);
    }
    r.checked += db.bills.len();

    // An account that holds both is checked once, for what is owed.
    let both: Vec<String> = owed.keys().filter(|k| input.contains_key(*k)).cloned().collect();
    for k in &both {
        let i = input.remove(k).unwrap_or_default();
        if let Some(o) = owed.get_mut(k) {
            *o -= i;
        }
    }
    let rows = owed
        .into_iter()
        .map(|(code, x)| (code, "Output VAT", "posted invoices minus credit notes, and VAT owed on purchases", money::num(x), true))
        .chain(input.into_iter().map(|(code, x)| (code, "Input VAT", "posted vendor bills and expense receipts minus vendor credit notes", money::num(x), false)));
    for (code, name, docs, expected, owed_side) in rows {
        let balance = if owed_side { ledger.net_credit(&code) } else { ledger.net_debit(&code) };
        let Some(balance) = balance else { continue };
        if (balance - expected).abs() > 0.01 {
            r.add(
                Finding::new(
                    Severity::Warning,
                    AREA,
                    format!(
                        "{name} on {docs} adds up to {}, but account {code} shows {} (difference {}). Manual journal entries such as VAT settlements can explain this.",
                        amount(expected),
                        amount(balance),
                        amount(balance - expected)
                    ),
                )
                .labelled(format!("Account {code}"))
                .amounts(expected, balance)
                .fix(format!("Check the journal entries posted by hand to account {code}; if one is wrong, post a correcting journal entry.")),
            );
        }
    }

    // Tax rates on posted documents must be sensible.
    let bad = |lines: &[DocLine]| lines.iter().any(|l| l.tax_rate < 0.0 || l.tax_rate > 100.0);
    for i in db.invoices.iter().filter(|i| counts(i.status) && bad(&i.lines)) {
        r.add(
            Finding::new(Severity::Warning, AREA, format!("Invoice {} has a tax rate below 0 % or above 100 %.", i.number))
                .on(i)
                .fix("Cancel the invoice (credit note) and issue a new one with the right tax rate."),
        );
    }
    for b in db.bills.iter().filter(|b| counts(b.status) && bad(&b.lines)) {
        r.add(
            Finding::new(Severity::Warning, AREA, format!("Bill {} has a tax rate below 0 % or above 100 %.", b.number))
                .on(b)
                .fix("Cancel the bill and enter it again with the right tax rate."),
        );
    }
    r
}
