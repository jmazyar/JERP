//! VAT: tax on documents against the VAT accounts.

use super::{amount, dsum, AreaReport, Finding, Ledger, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;

pub(super) const AREA: &str = "Tax (VAT)";

pub(super) fn check(db: &Database, ledger: &Ledger) -> AreaReport {
    let mut r = AreaReport::new(AREA);
    let counts = |s: InvoiceStatus| !matches!(s, InvoiceStatus::Draft | InvoiceStatus::Cancelled);

    // Output VAT: posted invoices minus credit notes.
    let mut output = dsum(db.invoices.iter().filter(|i| counts(i.status)).map(|i| totals(&i.lines).1));
    output -= dsum(db.return_orders.iter().filter(|x| x.status == ReturnStatus::Credited).map(|x| db.credited_amounts(x).1));
    r.checked += db.invoices.len() + db.return_orders.len();
    // Input VAT: posted bills minus vendor credit notes.
    let mut input = dsum(db.bills.iter().filter(|b| counts(b.status)).map(|b| if b.credit_note { -totals(&b.lines).1 } else { totals(&b.lines).1 }));
    // VAT on expense receipts booked as input tax (Company settings → People).
    input += dsum(db.expense_claims.iter().filter(|c| c.journal_id.is_some()).map(|c| c.vat_reclaimed));
    r.checked += db.bills.len();

    for (code, name, docs, expected, balance) in [
        ("2100", "Output VAT", "posted invoices minus credit notes", money::num(output), ledger.net_credit("2100")),
        ("1400", "Input VAT", "posted vendor bills and expense receipts minus vendor credit notes", money::num(input), ledger.net_debit("1400")),
    ] {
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
