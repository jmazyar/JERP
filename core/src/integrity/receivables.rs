//! Accounts receivable and payable: documents, payments and control accounts.

use std::collections::HashMap;

use rust_decimal::Decimal;

use super::{amount, je_net_debit, AreaReport, Finding, Ledger, Severity};
use crate::db::Database;
use crate::model::*;
use crate::money;
use crate::records::Record;

pub(super) const AR: &str = "Accounts receivable";
pub(super) const AP: &str = "Accounts payable";

/// What the shared check needs to know about an invoice or a bill.
struct Doc<'a, T: Record> {
    rec: &'a T,
    number: &'a str,
    status: InvoiceStatus,
    total: f64,
    paid: f64,
    /// Total and paid in the company's currency, as booked on the control
    /// account (the same as total and paid but for documents in another currency).
    total_company: f64,
    paid_company: f64,
    journal_id: Option<Id>,
}

struct Side {
    area: &'static str,
    /// Control account code and whether its natural balance is a debit.
    control: &'static str,
    debit_side: bool,
    doc: &'static str,
    docs: &'static str,
    partner: &'static str,
    direction: PaymentDirection,
}

pub(super) fn receivables(db: &Database, ledger: &Ledger) -> AreaReport {
    let side = Side {
        area: AR,
        control: "1100",
        debit_side: true,
        doc: "invoice",
        docs: "invoices",
        partner: "customer",
        direction: PaymentDirection::Incoming,
    };
    let docs: Vec<Doc<Invoice>> = db
        .invoices
        .iter()
        .map(|i| Doc {
            rec: i,
            number: &i.number,
            status: i.status,
            total: i.total(),
            paid: i.paid,
            total_company: i.total_company(),
            paid_company: if i.at_rate() { i.paid_company } else { i.paid },
            journal_id: i.journal_id,
        })
        .collect();
    let jes: HashMap<Id, &JournalEntry> = db.journal_entries.iter().map(|j| (j.id, j)).collect();
    let control = ledger.account(side.control);

    // What settled each invoice: payments and the part of credit notes set against it.
    let mut settled: HashMap<Id, Decimal> = HashMap::new();
    // A reversed payment no longer settles its invoice (its mirror image
    // takes it back in the books).
    let payments: Vec<&Payment> = db.payments.iter().filter(|p| p.invoice_id.is_some() && p.settles()).collect();
    for p in &payments {
        if let Some(i) = p.invoice_id {
            *settled.entry(i).or_default() += money::dec(p.amount);
        }
    }
    let mut r = AreaReport::new(AR);
    for ret in db.return_orders.iter().filter(|x| x.status == ReturnStatus::Credited) {
        let Some(inv) = ret.invoice_id else { continue };
        let Some(je) = ret.journal_id.and_then(|j| jes.get(&j)) else { continue };
        if !je.counts() {
            continue;
        }
        // The credit note credits receivables with what it set against the
        // invoice; booked in the company's currency for an invoice in another
        // one, whose amount the return keeps.
        let foreign = db.get::<Invoice>(inv).is_some_and(|i| i.at_rate());
        let applied = if foreign { ret.credit_applied } else { -je_net_debit(je, control) };
        if applied != 0.0 {
            *settled.entry(inv).or_default() += money::dec(applied);
        }
    }
    shared(ledger, &side, &docs, &payments, &settled, &jes, &mut r);
    customer_credits(db, ledger, &jes, &mut r);
    r
}

pub(super) fn payables(db: &Database, ledger: &Ledger) -> AreaReport {
    let side = Side {
        area: AP,
        control: "2000",
        debit_side: false,
        doc: "bill",
        docs: "bills",
        partner: "vendor",
        direction: PaymentDirection::Outgoing,
    };
    // Vendor credit notes are checked on their own account (below).
    let docs: Vec<Doc<Bill>> = db
        .bills
        .iter()
        .filter(|b| !b.credit_note)
        .map(|b| Doc {
            rec: b,
            number: &b.number,
            status: b.status,
            total: b.total(),
            paid: b.paid,
            total_company: b.total_company(),
            paid_company: if b.at_rate() { b.paid_company } else { b.paid },
            journal_id: b.journal_id,
        })
        .collect();
    let jes: HashMap<Id, &JournalEntry> = db.journal_entries.iter().map(|j| (j.id, j)).collect();
    let mut settled: HashMap<Id, Decimal> = HashMap::new();
    let payments: Vec<&Payment> = db.payments.iter().filter(|p| p.bill_id.is_some() && p.invoice_id.is_none() && p.settles()).collect();
    for p in &payments {
        if let Some(b) = p.bill_id {
            *settled.entry(b).or_default() += money::dec(p.amount);
        }
    }
    // What vendor credit notes settled of each bill.
    for b in db.bills.iter().filter(|b| !b.credit_note && b.credited != 0.0) {
        *settled.entry(b.id).or_default() += money::dec(b.credited);
    }
    let mut r = AreaReport::new(AP);
    shared(ledger, &side, &docs, &payments, &settled, &jes, &mut r);
    // Refunds, salaries and repairs are paid without a bill; a vendor pays a
    // credit back without one; money from a customer waits to be set against
    // invoices. Each through its own bank, cash or card account.
    for p in db.payments.iter().filter(|p| p.bill_id.is_none() && p.invoice_id.is_none() && p.is_bank()) {
        r.checked += 1;
        let bank = db.bank_ledger(&p.bank_account).ok();
        let je = p.journal_id.and_then(|j| jes.get(&j)).filter(|je| je.counts());
        let incoming = p.direction == PaymentDirection::Incoming;
        let booked = je.map_or(0.0, |je| if incoming { je_net_debit(je, bank) } else { -je_net_debit(je, bank) });
        // In another currency: what it was booked at in the company's.
        let expected = if p.currency.is_empty() { p.amount } else { p.amount_company };
        if !money::same(booked, expected) {
            let way = if incoming { "added to" } else { "took off" };
            r.add(
                Finding::new(Severity::Critical, AP, format!("Payment {} of {} {way} the bank account {} in the books.", p.number, amount(expected), amount(booked)))
                    .on(p)
                    .amounts(expected, booked)
                    .fix("Post a correcting journal entry for the difference (the bank account against what was paid)."),
            );
        }
    }
    vendor_credits(db, ledger, &mut r);
    r
}

/// Vendor credits (account 1450) must equal what is left of the posted
/// vendor credit notes, and what the notes say they settled of bills must be
/// what the bills say was settled by credits.
fn vendor_credits(db: &Database, ledger: &Ledger, r: &mut AreaReport) {
    let notes: Vec<&Bill> = db.bills.iter().filter(|b| b.credit_note && !matches!(b.status, InvoiceStatus::Draft | InvoiceStatus::Cancelled)).collect();
    let code = crate::seed::VENDOR_CREDITS;
    r.checked += 1;
    // In another currency: what is left of the value it was booked at.
    let left = money::num(notes.iter().map(|b| if b.at_rate() { money::dec(b.total_company()) - money::dec(b.paid_company) } else { money::dec(b.total()) - money::dec(b.paid) }).sum::<Decimal>());
    let balance = ledger.net_debit(code).unwrap_or(0.0);
    if !money::same(left, balance) {
        r.add(
            Finding::new(
                Severity::Critical,
                AP,
                format!("Unused vendor credits add up to {}, but account {code} shows {}.", amount(left), amount(balance)),
            )
            .labelled(format!("Account {code}"))
            .amounts(left, balance)
            .fix(format!("Find journal entries posted by hand to account {code} and post a correcting journal entry.")),
        );
    }
    let used = money::num(notes.iter().map(|b| money::dec(b.paid) - money::dec(b.refunded)).sum::<Decimal>());
    let credited = money::num(db.bills.iter().filter(|b| !b.credit_note).map(|b| money::dec(b.credited)).sum::<Decimal>());
    if !money::same(used, credited) {
        r.add(
            Finding::new(
                Severity::Critical,
                AP,
                format!("Vendor credit notes were set against bills for {}, but the bills show {} settled by credits.", amount(used), amount(credited)),
            )
            .labelled("Vendor credits")
            .amounts(used, credited)
            .fix("Report it; check the vendor credit notes and the bills they were set against."),
        );
    }
    for b in notes {
        if b.paid < -0.005 || money::cents(b.paid) > money::cents(b.total()) || b.refunded > b.paid + 0.005 {
            r.add(
                Finding::new(Severity::Critical, AP, format!("Vendor credit note {} used {} of {}.", b.number, amount(b.paid), amount(b.total())))
                    .on(b)
                    .values(format!("between 0 and {}", amount(b.total())), amount(b.paid))
                    .fix("Report it; the vendor credit was used more than once."),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn shared<T: Record>(
    ledger: &Ledger,
    s: &Side,
    docs: &[Doc<T>],
    payments: &[&Payment],
    settled: &HashMap<Id, Decimal>,
    jes: &HashMap<Id, &JournalEntry>,
    r: &mut AreaReport,
) {
    let area = s.area;
    let control = ledger.account(s.control);
    // Amount of an entry on the control account, in the account's natural direction.
    let on_control = |je: &JournalEntry| {
        let d = je_net_debit(je, control);
        if s.debit_side { d } else { -d }
    };
    let mut open = Decimal::ZERO;
    for d in docs {
        r.checked += 1;
        let n = d.number;
        let paid_by_records = money::num(settled.get(&d.rec.id()).copied().unwrap_or_default());
        match d.status {
            InvoiceStatus::Draft => {
                if money::cents(d.paid) != 0 || d.journal_id.is_some() || money::cents(paid_by_records) != 0 {
                    r.add(
                        Finding::new(Severity::Critical, area, format!("Draft {} {n} already has payments or a journal entry.", s.doc))
                            .on(d.rec)
                            .amounts(0.0, d.paid.max(paid_by_records))
                            .fix(format!("Post the {} so it enters the ledger, or reverse the payments recorded against it.", s.doc)),
                    );
                }
                continue;
            }
            InvoiceStatus::Cancelled => {
                if let Some(je) = d.journal_id.and_then(|j| jes.get(&j)) {
                    if je.counts() && je.reversed_by.is_none() {
                        r.add(
                            Finding::new(
                                Severity::Critical,
                                area,
                                format!("{} {n} is cancelled but its journal entry {} was never reversed, so it is still in the ledger.", cap(s.doc), je.number),
                            )
                            .on(d.rec)
                            .fix(format!("Post a correcting journal entry that reverses {}.", je.number)),
                        );
                    }
                }
                if money::cents(d.paid) != 0 || money::cents(paid_by_records) != 0 {
                    r.add(
                        Finding::new(Severity::Critical, area, format!("Cancelled {} {n} has payments recorded against it.", s.doc))
                            .on(d.rec)
                            .amounts(0.0, d.paid.max(paid_by_records))
                            .fix(format!("Refund or reallocate the payments to the right {}, with a correcting journal entry.", s.doc)),
                    );
                }
                continue;
            }
            _ => {}
        }
        open += money::dec(d.total_company) - money::dec(d.paid_company);
        if d.paid < 0.0 {
            r.add(
                Finding::new(Severity::Critical, area, format!("{} {n} has a negative paid amount.", cap(s.doc)))
                    .on(d.rec)
                    .amounts(0.0, d.paid)
                    .fix("Post a correcting journal entry and register the payments again through Register payment."),
            );
        } else if money::cents(d.paid) > money::cents(d.total) {
            r.add(
                Finding::new(
                    Severity::Critical,
                    area,
                    format!("{} {n} is overpaid: {} paid on a total of {}.", cap(s.doc), amount(d.paid), amount(d.total)),
                )
                .on(d.rec)
                .values(format!("at most {}", amount(d.total)), amount(d.paid))
                .fix(format!("Refund the excess of {} to the {} from the bank and post a correcting journal entry.", amount(d.paid - d.total), s.partner)),
            );
        }
        let full = money::same(d.paid, d.total);
        match d.status {
            InvoiceStatus::Paid if !full => r.add(
                Finding::new(
                    Severity::Critical,
                    area,
                    format!("{} {n} is marked Paid but only {} of {} has been paid, so the open amount is hidden from aging and balances.", cap(s.doc), amount(d.paid), amount(d.total)),
                )
                .on(d.rec)
                .amounts(d.total, d.paid)
                .fix(format!("Check the payments of {n}; register the missing payment or post a correcting journal entry.")),
            ),
            InvoiceStatus::Posted | InvoiceStatus::Partial if full && money::cents(d.total) != 0 => r.add(
                Finding::new(Severity::Warning, area, format!("{} {n} is fully paid but still shown as {}.", cap(s.doc), d.status))
                    .on(d.rec)
                    .amounts(d.total, d.paid)
                    .fix("Nothing is owed; report it so the status can be corrected by support. Do not register another payment."),
            ),
            InvoiceStatus::Posted if money::cents(d.paid) > 0 => r.add(
                Finding::new(Severity::Warning, area, format!("{} {n} is partly paid but its status is still Posted.", cap(s.doc)))
                    .on(d.rec)
                    .amounts(d.total, d.paid)
                    .fix("The open amount is right; report it so the status can be corrected to Partial."),
            ),
            InvoiceStatus::Partial if money::cents(d.paid) == 0 => r.add(
                Finding::new(Severity::Warning, area, format!("{} {n} is marked Partial but nothing has been paid.", cap(s.doc)))
                    .on(d.rec)
                    .fix("Check whether a payment is missing and register it; otherwise report the status."),
            ),
            _ => {}
        }
        if !money::same(paid_by_records, d.paid) {
            r.add(
                Finding::new(
                    Severity::Critical,
                    area,
                    format!(
                        "The payments{} recorded for {} {n} add up to {}, but the {} shows {} paid.",
                        if s.debit_side { " and credit notes" } else { "" },
                        s.doc,
                        amount(paid_by_records),
                        s.doc,
                        amount(d.paid)
                    ),
                )
                .on(d.rec)
                .amounts(paid_by_records, d.paid)
                .fix(format!("Register the missing payment through Register payment, or reverse the extra one with a correcting journal entry, so {n} matches its payments.")),
            );
        }
        // Its journal entry must be posted and carry the full total on the control account.
        if money::cents(d.total) != 0 {
            match d.journal_id.map(|j| (j, jes.get(&j))) {
                None => r.add(
                    Finding::new(Severity::Critical, area, format!("Posted {} {n} has no journal entry, so it is missing from the ledger.", s.doc))
                        .on(d.rec)
                        .amounts(d.total, 0.0)
                        .fix(format!("Post a journal entry for {n} (account {} against revenue/expense and VAT).", s.control)),
                ),
                Some((j, None)) => r.add(
                    Finding::new(Severity::Critical, area, format!("The journal entry (#{j}) of {} {n} no longer exists.", s.doc))
                        .on(d.rec)
                        .fix(format!("Post a journal entry for {n} (account {} against revenue/expense and VAT).", s.control)),
                ),
                Some((_, Some(je))) if !je.counts() => r.add(
                    Finding::new(Severity::Critical, area, format!("The journal entry {} of {} {n} is not posted.", je.number, s.doc))
                        .on(d.rec)
                        .fix(format!("Post a journal entry for {n}.")),
                ),
                Some((_, Some(je))) => {
                    let booked = on_control(je);
                    if !money::same(booked, d.total_company) {
                        r.add(
                            Finding::new(
                                Severity::Critical,
                                area,
                                format!("Journal entry {} books {} on account {}, but {} {n} totals {}.", je.number, amount(booked), s.control, s.doc, amount(d.total_company)),
                            )
                            .on(d.rec)
                            .amounts(d.total_company, booked)
                            .fix(format!("Post a correcting journal entry for the difference of {}.", amount(d.total_company - booked))),
                        );
                    }
                    if je.reversed_by.is_some() {
                        r.add(
                            Finding::new(Severity::Critical, area, format!("The journal entry {} of {} {n} was reversed, but the {} is still open.", je.number, s.doc, s.doc))
                                .on(d.rec)
                                .fix(format!("Cancel {n} (issue a credit note) or post its journal entry again.")),
                        );
                    }
                }
            }
        }
    }

    for p in payments {
        r.checked += 1;
        if p.direction != s.direction {
            r.add(
                Finding::new(Severity::Warning, area, format!("Payment {} is linked to a {} but is recorded as {}.", p.number, s.doc, p.direction))
                    .on(*p)
                    .fix("Reverse the payment with a correcting journal entry and register it again in the right direction."),
            );
        }
        if p.amount <= 0.0 {
            r.add(
                Finding::new(Severity::Critical, area, format!("Payment {} has an amount of {}.", p.number, amount(p.amount)))
                    .on(*p)
                    .fix("Post a correcting journal entry and register the payment again with a positive amount."),
            );
        }
        match p.journal_id.and_then(|j| jes.get(&j)) {
            Some(je) if je.counts() => {
                let booked = -on_control(je);
                // In another currency: the value it took off the control account.
                let expected = if p.currency.is_empty() { p.amount } else { p.settled_company };
                if !money::same(booked, expected) {
                    r.add(
                        Finding::new(
                            Severity::Critical,
                            area,
                            format!("Journal entry {} of payment {} books {} on account {}, not the payment amount {}.", je.number, p.number, amount(booked), s.control, amount(expected)),
                        )
                        .on(*p)
                        .amounts(expected, booked)
                        .fix(format!("Post a correcting journal entry for the difference of {}.", amount(expected - booked))),
                    );
                }
            }
            _ => r.add(
                Finding::new(Severity::Critical, area, format!("Payment {} has no posted journal entry, so the bank and the {} balance miss it.", p.number, s.partner))
                    .on(*p)
                    .amounts(p.amount, 0.0)
                    .fix(format!("Post a journal entry for the payment (bank against account {}).", s.control)),
            ),
        }
    }

    // Subledger against the control account.
    r.checked += 1;
    let open = money::num(open);
    match if s.debit_side { ledger.net_debit(s.control) } else { ledger.net_credit(s.control) } {
        None => r.add(
            Finding::new(Severity::Critical, area, format!("Account {} is missing from the chart of accounts.", s.control))
                .fix(format!("Add account {} to the chart of accounts.", s.control)),
        ),
        Some(balance) if !money::same(balance, open) => r.add(
            Finding::new(
                Severity::Critical,
                area,
                format!(
                    "Open {} add up to {}, but the control account {} shows {} (difference {}).",
                    s.docs,
                    amount(open),
                    s.control,
                    amount(balance),
                    amount(balance - open)
                ),
            )
            .labelled(format!("Account {}", s.control))
            .amounts(open, balance)
            .fix(format!(
                "Look for journal entries posted by hand to account {} and for the {} listed above; post a correcting journal entry so the account equals the open {}.",
                s.control, s.docs, s.docs
            )),
        ),
        _ => {}
    }
}

/// Customer credits (account 2150) must equal the unused credit on credited returns.
fn customer_credits(db: &Database, ledger: &Ledger, jes: &HashMap<Id, &JournalEntry>, r: &mut AreaReport) {
    let code = crate::seed::CUSTOMER_CREDITS;
    let Some(balance) = ledger.net_credit(code) else { return };
    r.checked += 1;
    let account = ledger.account(code);
    // What credit notes put on the account, minus what refunds took off, per return.
    let mut kept = Decimal::ZERO;
    for ret in db.return_orders.iter().filter(|x| x.status == ReturnStatus::Credited) {
        if let Some(je) = ret.journal_id.and_then(|j| jes.get(&j)).filter(|j| j.counts()) {
            kept += money::dec(-je_net_debit(je, account));
        }
        kept -= money::dec(ret.refunded);
        if ret.refunded > ret.customer_credit + 0.005 {
            r.add(
                Finding::new(
                    Severity::Critical,
                    AR,
                    format!("Return {} refunded {} although only {} was kept as customer credit.", ret.number, amount(ret.refunded), amount(ret.customer_credit)),
                )
                .on(ret)
                .values(format!("at most {}", amount(ret.customer_credit)), amount(ret.refunded))
                .fix("Ask the customer to pay back the excess, or record it as a receivable with a correcting journal entry."),
            );
        }
    }
    // Money from customers not set against invoices yet: what is left of it.
    for p in db.payments.iter().filter(|p| {
        p.is_bank() && p.direction == PaymentDirection::Incoming && p.invoice_id.is_none() && p.customer_id.is_some() && p.reverses_payment.is_none() && p.settles()
    }) {
        // In another currency: what is left of the value it was booked at.
        kept += if p.currency.is_empty() {
            money::dec(p.amount) - money::dec(p.applied)
        } else {
            money::dec(p.amount_company) - money::dec(crate::fx_bank::credit_value_used(p, p.applied))
        };
    }
    let kept = money::num(kept);
    if !money::same(kept, balance) {
        r.add(
            Finding::new(
                Severity::Critical,
                AR,
                format!("Unused customer credits (credited returns, payments not yet set against invoices) add up to {}, but account {code} shows {}.", amount(kept), amount(balance)),
            )
            .labelled(format!("Account {code}"))
            .amounts(kept, balance)
            .fix(format!("Find journal entries posted by hand to account {code} and post a correcting journal entry.")),
        );
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
