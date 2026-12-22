//! Acceptance tests: the essential business processes, end to end, through
//! the same public commands the app and the server use.
//!
//! Each test is one process a company relies on. If one fails after a change,
//! that process is broken for users. Run them with `cargo test -p jerp-core
//! --test scenarios`; see docs/TESTING.md for the whole test catalog.

use jerp_core::*;
use serde_json::{json, Value};

const TODAY: &str = "2026-12-13";

fn demo() -> Database {
    Database::demo(TODAY)
}

/// Run a command as `user` and expect it to succeed.
fn run(db: &mut Database, user: &str, cmd: Command) -> Outcome {
    let label = format!("{cmd:?}");
    db.execute(Envelope { user: user.into(), now: format!("{TODAY}T10:00:00"), cmd })
        .unwrap_or_else(|e| panic!("{user}: {label} failed: {e}"))
}

/// Run a command as `user` and expect it to be refused without changing anything.
fn refused(db: &mut Database, user: &str, cmd: Command) -> String {
    let before = without_audit(db);
    let label = format!("{cmd:?}");
    let result = db.execute(Envelope { user: user.into(), now: format!("{TODAY}T10:00:00"), cmd });
    assert_eq!(before, without_audit(db), "{user}: refused {label} but changed data");
    match result {
        Err(e) => e,
        Ok(_) => panic!("{user}: {label} should have been refused"),
    }
}

fn without_audit(db: &Database) -> Value {
    let mut v = serde_json::to_value(db).unwrap();
    v["audit_log"] = Value::Null;
    v
}

/// The books always balance and every stored record passes validation.
fn assert_sound(db: &Database) {
    let tb = db.trial_balance(None, None);
    let debit = money::sum(tb.iter().map(|r| r.debit));
    let credit = money::sum(tb.iter().map(|r| r.credit));
    assert!(util::same_amount(debit, credit), "trial balance {debit} vs {credit}");
    db.validate_changes(&Database::default()).unwrap_or_else(|e| panic!("invalid data: {e}"));
    let report = db.integrity_check(&format!("{TODAY}T10:00:00"));
    let critical: Vec<_> = report.findings().filter(|f| f.severity == Severity::Critical).map(|f| f.message.clone()).collect();
    assert!(critical.is_empty(), "critical integrity findings: {critical:?}");
}

fn stocked_product(db: &Database, at_least: f64) -> Product {
    db.products
        .iter()
        .find(|p| p.kind == ProductKind::Stockable && db.on_hand(p.id, None) >= at_least)
        .expect("a product in stock")
        .clone()
}

fn save(db: &mut Database, user: &str, kind: EntityKind, record: Value) -> Id {
    run(db, user, Command::Save { kind, record }).id.expect("saved record id")
}

fn pay(direction: PaymentDirection, doc_id: Id, amount: f64) -> Command {
    Command::RegisterPayment { direction, doc_id, amount, method: "Bank".into(), date: TODAY.into(), reference: String::new() }
}

// ── The demo company ────────────────────────────────────────────────────────

#[test]
fn the_demo_company_is_sound() {
    let db = demo();
    assert!(!db.customers.is_empty() && !db.invoices.is_empty() && !db.employees.is_empty());
    assert!(db.authenticate("admin", "admin").is_some());
    assert!(db.authenticate("admin", "wrong").is_none());
    assert_sound(&db);
}

// ── Sales: order to cash ────────────────────────────────────────────────────

#[test]
fn order_to_cash() {
    let mut db = demo();
    let product = stocked_product(&db, 3.0);
    let stock_before = db.on_hand(product.id, None);
    let mut so = db.new_record(EntityKind::SalesOrder, TODAY);
    so["customer_id"] = json!(db.customers[0].id);
    so["lines"] = json!([{"product_id": product.id, "quantity": 3.0, "unit_price": 100.0, "tax_rate": 19.0}]);
    let order = save(&mut db, "lukas", EntityKind::SalesOrder, so);

    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: order });
    run(&mut db, "lukas", Command::DeliverSalesOrder { id: order });
    assert!(util::same_amount(db.on_hand(product.id, None), stock_before - 3.0), "delivery takes stock out");

    let invoice = run(&mut db, "lukas", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    let total = db.get::<Invoice>(invoice).unwrap().total();
    assert!(util::same_amount(total, 357.0), "3 × 100 + 19 % VAT, got {total}");

    // An overpayment is refused; the exact amount settles the invoice.
    refused(&mut db, "emma", pay(PaymentDirection::Incoming, invoice, total + 1.0));
    run(&mut db, "emma", pay(PaymentDirection::Incoming, invoice, total));
    assert_eq!(db.get::<Invoice>(invoice).unwrap().status, InvoiceStatus::Paid);
    assert_sound(&db);
}

// ── Purchasing: procure to pay ──────────────────────────────────────────────

#[test]
fn procure_to_pay() {
    let mut db = demo();
    let product = stocked_product(&db, 0.0);
    let stock_before = db.on_hand(product.id, None);
    let mut po = db.new_record(EntityKind::PurchaseOrder, TODAY);
    po["vendor_id"] = json!(db.vendors[0].id);
    po["lines"] = json!([{"product_id": product.id, "quantity": 10.0, "unit_price": 5.0, "tax_rate": 19.0}]);
    let order = save(&mut db, "admin", EntityKind::PurchaseOrder, po);

    run(&mut db, "admin", Command::OrderPurchase { id: order });
    run(&mut db, "lea", Command::ReceivePurchase { id: order });
    assert!(util::same_amount(db.on_hand(product.id, None), stock_before + 10.0), "receipt puts stock in");

    let bill = run(&mut db, "emma", Command::BillPurchase { id: order }).id.unwrap();
    let b = db.get::<Bill>(bill).unwrap().clone();
    if b.status == InvoiceStatus::Draft {
        run(&mut db, "emma", Command::PostBill { id: bill });
    }
    let total = db.get::<Bill>(bill).unwrap().total();
    assert!(util::same_amount(total, 59.5), "10 × 5 + 19 % VAT, got {total}");
    run(&mut db, "emma", pay(PaymentDirection::Outgoing, bill, total));
    assert_eq!(db.get::<Bill>(bill).unwrap().status, InvoiceStatus::Paid);
    assert_sound(&db);
}

// ── Returns: credit note and refund ─────────────────────────────────────────

/// A posted, fully paid invoice with a product line, and that line.
fn paid_invoice_with_product(db: &mut Database) -> (Id, DocLine) {
    let inv = db
        .invoices
        .iter()
        .find(|i| i.status == InvoiceStatus::Paid && i.lines.iter().any(|l| l.product_id.is_some() && l.quantity >= 2.0))
        .expect("a paid invoice with products")
        .clone();
    let line = inv.lines.iter().find(|l| l.product_id.is_some() && l.quantity >= 2.0).unwrap().clone();
    (inv.id, line)
}

fn return_record(db: &Database, invoice: Id, line: &DocLine, qty: f64) -> Value {
    let inv = db.get::<Invoice>(invoice).unwrap();
    json!({"customer_id": inv.customer_id, "invoice_id": invoice, "date": TODAY, "restock": true, "reason": "Damaged",
        "lines": [{"product_id": line.product_id, "description": "", "quantity": qty, "unit_price": 0.01, "discount_pct": 0.0, "tax_rate": 0.0}]})
}

#[test]
fn return_credit_and_refund() {
    let mut db = demo();
    let (invoice, line) = paid_invoice_with_product(&mut db);

    // More than was sold cannot come back.
    let too_many = return_record(&db, invoice, &line, line.quantity + 1.0);
    refused(&mut db, "lukas", Command::Save { kind: EntityKind::ReturnOrder, record: too_many });

    let record = return_record(&db, invoice, &line, 1.0);
    let ret = save(&mut db, "lukas", EntityKind::ReturnOrder, record);
    let r = db.get::<ReturnOrder>(ret).unwrap();
    assert!(util::same_amount(r.lines[0].unit_price, line.unit_price), "the price comes from the invoice, not the user");

    let stock_before = db.on_hand(line.product_id.unwrap(), None);
    run(&mut db, "lukas", Command::ReceiveReturn { id: ret });
    assert!(util::same_amount(db.on_hand(line.product_id.unwrap(), None), stock_before + 1.0), "restocked");

    run(&mut db, "emma", Command::CreditReturn { id: ret });
    let r = db.get::<ReturnOrder>(ret).unwrap().clone();
    assert!(r.customer_credit > 0.0, "a paid invoice leaves the whole credit as customer credit");
    // Crediting twice is refused.
    refused(&mut db, "emma", Command::CreditReturn { id: ret });

    // Paying money back needs a manager, and happens once.
    refused(&mut db, "lukas", Command::RefundReturn { id: ret });
    run(&mut db, "hannah", Command::RefundReturn { id: ret });
    assert!(util::same_amount(db.get::<ReturnOrder>(ret).unwrap().refunded, r.customer_credit));
    refused(&mut db, "hannah", Command::RefundReturn { id: ret });
    assert_sound(&db);
}

/// A posted, unpaid invoice of 119.00 (one unit at 100 + 19 % VAT) and a
/// return of that unit.
fn unpaid_invoice_with_return(db: &mut Database) -> (Id, Id) {
    let p = stocked_product(db, 1.0);
    let customer = db.customers[0].id;
    let line = json!({"product_id": p.id, "description": p.name, "quantity": 1.0, "unit_price": 100.0, "discount_pct": 0.0, "tax_rate": 19.0});
    let invoice = save(db, "emma", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": [line.clone()]}));
    run(db, "emma", Command::PostInvoice { id: invoice });
    assert!(util::same_amount(db.get::<Invoice>(invoice).unwrap().total(), 119.0));
    let ret = json!({"customer_id": customer, "invoice_id": invoice, "date": TODAY, "restock": true, "reason": "Damaged", "lines": [line]});
    (invoice, save(db, "lukas", EntityKind::ReturnOrder, ret))
}

/// Reported defect: return received, unpaid invoice cancelled, credit issued
/// and 119.00 refunded from the bank although the customer never paid.
#[test]
fn no_refund_for_a_cancelled_unpaid_invoice() {
    let mut db = demo();
    let bank = db.balance_of_code("1000", None);
    let (invoice, ret) = unpaid_invoice_with_return(&mut db);
    run(&mut db, "lukas", Command::ReceiveReturn { id: ret });

    // The invoice cannot be cancelled while it has a return.
    let e = refused(&mut db, "admin", Command::Cancel { kind: EntityKind::Invoice, id: invoice });
    assert!(e.contains("has returns") && e.contains("credit note"), "{e}");

    // The credit settles the unpaid invoice; nothing is left to pay back.
    run(&mut db, "emma", Command::CreditReturn { id: ret });
    let r = db.get::<ReturnOrder>(ret).unwrap();
    assert!(util::same_amount(r.credit_applied, 119.0) && r.customer_credit == 0.0, "{r:?}");
    assert_eq!(db.get::<Invoice>(invoice).unwrap().status, InvoiceStatus::Paid);
    refused(&mut db, "hannah", Command::RefundReturn { id: ret });
    refused(&mut db, "admin", Command::Cancel { kind: EntityKind::Invoice, id: invoice });
    assert!(util::same_amount(db.balance_of_code("1000", None), bank), "no money left the bank");
    assert_sound(&db);
}

/// A draft return blocks cancelling its invoice until the return is cancelled.
#[test]
fn cancelling_an_invoice_with_a_draft_return() {
    let mut db = demo();
    let (invoice, ret) = unpaid_invoice_with_return(&mut db);
    let e = refused(&mut db, "admin", Command::Cancel { kind: EntityKind::Invoice, id: invoice });
    assert!(e.contains("Cancel the draft returns first"), "{e}");
    run(&mut db, "lukas", Command::Cancel { kind: EntityKind::ReturnOrder, id: ret });
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::Invoice, id: invoice });
    refused(&mut db, "lukas", Command::ReceiveReturn { id: ret });
    assert_sound(&db);
}

/// Data from older versions may hold a return against an invoice that was
/// cancelled later: it can no longer be received, credited or refunded, and
/// a refund never exceeds what the customer paid on the invoice.
#[test]
fn returns_of_a_cancelled_or_unpaid_invoice_book_no_money() {
    let mut db = demo();
    let (invoice, ret) = unpaid_invoice_with_return(&mut db);
    db.get_mut::<Invoice>(invoice).unwrap().status = InvoiceStatus::Cancelled;
    let e = refused(&mut db, "lukas", Command::ReceiveReturn { id: ret });
    assert!(e.contains("was cancelled"), "{e}");

    db.get_mut::<ReturnOrder>(ret).unwrap().status = ReturnStatus::Received;
    let e = refused(&mut db, "emma", Command::CreditReturn { id: ret });
    assert!(e.contains("was cancelled"), "{e}");

    // Credited with the whole amount kept as customer credit, as older versions did.
    let r = db.get_mut::<ReturnOrder>(ret).unwrap();
    (r.status, r.customer_credit) = (ReturnStatus::Credited, 119.0);
    let e = refused(&mut db, "hannah", Command::RefundReturn { id: ret });
    assert!(e.contains("nothing to refund"), "{e}");

    // The same on an invoice that is posted but was never paid.
    db.get_mut::<Invoice>(invoice).unwrap().status = InvoiceStatus::Posted;
    let e = refused(&mut db, "hannah", Command::RefundReturn { id: ret });
    assert!(e.contains("has not paid"), "{e}");

    // Paid in part: only what was paid goes back.
    run(&mut db, "emma", pay(PaymentDirection::Incoming, invoice, 40.0));
    let out = run(&mut db, "hannah", Command::RefundReturn { id: ret });
    assert!(util::same_amount(db.get::<ReturnOrder>(ret).unwrap().refunded, 40.0), "{}", out.message);
    let e = refused(&mut db, "hannah", Command::RefundReturn { id: ret });
    assert!(e.contains("already been refunded"), "{e}");
}

/// The same product on two invoice lines at different prices: each returned
/// unit comes off one line and is credited at that line's price.
#[test]
fn returns_of_a_product_on_two_invoice_lines() {
    let mut db = demo();
    let p = stocked_product(&db, 10.0);
    let customer = db.customers[0].id;
    let line = |qty: f64, price: f64| json!({"product_id": p.id, "description": p.name, "quantity": qty, "unit_price": price, "discount_pct": 0.0, "tax_rate": 19.0});
    let invoice = save(
        &mut db,
        "emma",
        EntityKind::Invoice,
        json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": [line(5.0, 100.0), line(5.0, 60.0)]}),
    );
    run(&mut db, "emma", Command::PostInvoice { id: invoice });
    let ret = |lines: Value| json!({"customer_id": customer, "invoice_id": invoice, "date": TODAY, "restock": true, "reason": "Damaged", "lines": lines});

    // 7 units: all 5 of the first line, then 2 of the second, each at its own price.
    let first = save(&mut db, "lukas", EntityKind::ReturnOrder, ret(json!([line(7.0, 1.0)])));
    let r = db.get::<ReturnOrder>(first).unwrap().clone();
    let parts: Vec<(f64, f64, Option<u32>)> = r.lines.iter().map(|l| (l.quantity, l.unit_price, l.source_line)).collect();
    assert_eq!(parts, vec![(5.0, 100.0, Some(0)), (2.0, 60.0, Some(1))]);

    // 3 are left, all on the second line.
    let e = refused(&mut db, "lukas", Command::Save { kind: EntityKind::ReturnOrder, record: ret(json!([line(4.0, 1.0)])) });
    assert!(e.contains("only 3") && e.contains("line 2"), "{e}");
    // A line can name the invoice line it takes back; one that is used up is refused.
    let mut named = line(1.0, 1.0);
    named["source_line"] = json!(0);
    refused(&mut db, "lukas", Command::Save { kind: EntityKind::ReturnOrder, record: ret(json!([named])) });
    let mut named = line(3.0, 1.0);
    named["source_line"] = json!(1);
    let second = save(&mut db, "lukas", EntityKind::ReturnOrder, ret(json!([named])));
    assert!(util::same_amount(db.get::<ReturnOrder>(second).unwrap().lines[0].unit_price, 60.0));

    run(&mut db, "lukas", Command::ReceiveReturn { id: first });
    run(&mut db, "emma", Command::CreditReturn { id: first });
    let r = db.get::<ReturnOrder>(first).unwrap();
    assert!(util::same_amount(r.credit_applied + r.customer_credit, (500.0 + 120.0) * 1.19), "credited at each line's price");
    assert_sound(&db);

}

// ── Contracts: renewal stops on bad data instead of hanging ─────────────────

#[test]
fn contract_billing_is_bounded() {
    let mut db = demo();
    // Bill everything a year ahead: finishes, balances, and running it again adds nothing.
    let date = util::add_days(TODAY, 365);
    let bill = |date: &str| Envelope { user: "emma".into(), now: format!("{TODAY}T10:00:00"), cmd: Command::BillContracts { date: date.into() } };
    let _ = db.execute(bill(&date)); // "Nothing to bill" is a fine answer too
    let invoices = db.invoices.len();
    let _ = db.execute(bill(&date));
    assert_eq!(invoices, db.invoices.len(), "billing the same period twice");
    assert_sound(&db);

    // An impossible end date is refused.
    let mut c = serde_json::to_value(&db.contracts[0]).unwrap();
    c["end_date"] = json!("2027-02-30");
    refused(&mut db, "admin", Command::Save { kind: EntityKind::Contract, record: c });
}

// ── Accounting: closed periods stay closed ──────────────────────────────────

#[test]
fn closed_periods_refuse_backdated_postings() {
    let mut db = demo();
    let open = db.invoices.iter().find(|i| i.open_amount() > 1.0).expect("an open invoice").clone();
    let until = util::add_days(TODAY, -10);
    run(&mut db, "emma", Command::CloseBooks { until: until.clone() });
    let backdated = Command::RegisterPayment {
        direction: PaymentDirection::Incoming,
        doc_id: open.id,
        amount: 1.0,
        method: "Bank".into(),
        date: util::add_days(&until, -1),
        reference: String::new(),
    };
    refused(&mut db, "emma", backdated);
    // The last closed day stays closed however the date is written: with a
    // time of day, a space or surrounding blanks.
    for date in [until.clone(), format!("{until}T12:00"), format!("{until}T23:59:59Z"), format!("{until} 08:00"), format!(" {until} ")] {
        let cmd = Command::RegisterPayment {
            direction: PaymentDirection::Incoming,
            doc_id: open.id,
            amount: 1.0,
            method: "Bank".into(),
            date: date.clone(),
            reference: String::new(),
        };
        let err = refused(&mut db, "emma", cmd);
        assert!(err.contains("closed"), "{date}: {err}");
    }
    // A journal entry typed with a timestamp in the closed period cannot be posted.
    let accounts: Vec<Id> = db.accounts.iter().take(2).map(|a| a.id).collect();
    let mut je = db.new_record(EntityKind::JournalEntry, TODAY);
    je["date"] = json!(format!("{until}T12:00"));
    je["memo"] = json!("Backdated");
    je["lines"] = json!([
        {"account_id": accounts[0], "debit": 10.0, "credit": 0.0},
        {"account_id": accounts[1], "debit": 0.0, "credit": 10.0}
    ]);
    let je = save(&mut db, "emma", EntityKind::JournalEntry, je);
    assert_eq!(db.get::<JournalEntry>(je).unwrap().date, until, "dates are stored as plain dates");
    refused(&mut db, "emma", Command::PostJournal { id: je });
    // Today is still open, also with a time of day; the payment keeps the plain date.
    run(&mut db, "emma", pay(PaymentDirection::Incoming, open.id, 1.0));
    let mut now = pay(PaymentDirection::Incoming, open.id, 1.0);
    if let Command::RegisterPayment { date, .. } = &mut now {
        *date = format!("{TODAY}T09:30");
    }
    run(&mut db, "emma", now);
    assert_eq!(db.payments.last().unwrap().date, TODAY);
    assert_sound(&db);
}

#[test]
fn payroll_runs_once_per_month_however_the_month_is_written() {
    let mut db = demo();
    let out = run(&mut db, "felix", Command::RunPayroll { period: "2026-12".into() });
    let slips = db.payslips.len();
    assert!(out.message.contains("2026-12"), "{}", out.message);
    for same in ["2026-12-01T00:00:00", "2026-12-15T09:00", "2026-12-31", " 2026-12 "] {
        refused(&mut db, "felix", Command::RunPayroll { period: same.into() });
    }
    assert_eq!(db.payslips.len(), slips, "payroll ran twice for December 2026");
    for bad in ["2026-13", "January", "2026-12-32", "2026-12-15Tlater"] {
        let err = refused(&mut db, "felix", Command::RunPayroll { period: bad.into() });
        assert!(err.contains("2026-12"), "{bad}: {err}");
    }
    // Salaries are paid once, whichever way the month is written.
    run(&mut db, "emma", Command::PayPayroll { period: "2026-12-31T12:00".into() });
    refused(&mut db, "emma", Command::PayPayroll { period: "2026-12".into() });
    refused(&mut db, "emma", Command::PayPayroll { period: "2026-12-01".into() });
    assert!(db.payslips.iter().all(|p| p.period.len() == 7), "periods are stored as YYYY-MM");
    assert_sound(&db);
}

#[test]
fn unbalanced_journal_entries_cannot_be_posted() {
    let mut db = demo();
    let accounts: Vec<Id> = db.accounts.iter().take(2).map(|a| a.id).collect();
    let mut je = db.new_record(EntityKind::JournalEntry, TODAY);
    je["memo"] = json!("Test");
    je["lines"] = json!([
        {"account_id": accounts[0], "debit": 100.0, "credit": 0.0},
        {"account_id": accounts[1], "debit": 0.0, "credit": 90.0}
    ]);
    // A draft may be unbalanced while being typed; posting it may not.
    if let Ok(out) = db.execute(Envelope { user: "emma".into(), now: format!("{TODAY}T10:00:00"), cmd: Command::Save { kind: EntityKind::JournalEntry, record: je } }) {
        refused(&mut db, "emma", Command::PostJournal { id: out.id.unwrap() });
    }
    assert_sound(&db);
}

// ── CRM: lead to quote ──────────────────────────────────────────────────────

#[test]
fn lead_to_quote() {
    let mut db = demo();
    let lead = db.leads.iter().find(|l| l.status != LeadStatus::Converted && l.opportunity_id.is_none()).expect("an open lead").id;
    let opportunities = db.opportunities.len();
    run(&mut db, "lukas", Command::ConvertLead { id: lead });
    assert_eq!(db.opportunities.len(), opportunities + 1, "converting a lead opens an opportunity");
    let opp = db.opportunities.last().unwrap().id;
    let quotes = db.sales_orders.len();
    run(&mut db, "lukas", Command::QuoteOpportunity { id: opp });
    assert_eq!(db.sales_orders.len(), quotes + 1, "quoting creates a quote");
    assert_eq!(db.sales_orders.last().unwrap().status, OrderStatus::Quotation);
    // Converting the same lead twice is refused.
    refused(&mut db, "lukas", Command::ConvertLead { id: lead });
    assert_sound(&db);
}

// ── Recruiting and project billing: who may decide what ─────────────────────

/// The recruiter makes an offer, HR approves it and the candidate accepts.
fn accept_offer(db: &mut Database, candidate: Id) -> Id {
    let id = save(db, "amira", EntityKind::Offer, json!({"candidate_id": candidate, "salary": 50_000.0}));
    run(db, "amira", Command::SubmitOffer { id });
    run(db, "felix", Command::DecideOffer { id, approve: true });
    run(db, "amira", Command::SendOffer { id });
    run(db, "amira", Command::RespondOffer { id, accept: true });
    id
}

/// A candidate without an offer.
fn candidate(db: &Database) -> Id {
    let free = |c: &&Candidate| c.employee_id.is_none() && !c.anonymized && c.stage == Stage::Interview;
    db.candidates.iter().find(free).expect("a candidate to hire").id
}

fn change_settings(db: &mut Database, change: impl Fn(&mut Settings)) {
    let mut settings = db.settings.clone();
    change(&mut settings);
    run(db, "admin", Command::UpdateSettings { settings });
}

#[test]
fn nobody_is_hired_without_an_approved_and_accepted_offer() {
    let mut db = demo();
    let c = candidate(&db);
    let hire = || Command::HireCandidate { id: c };
    let onto_hired = || Command::SetStage { kind: EntityKind::Candidate, id: c, stage: "Hired".into() };
    for user in ["amira", "felix", "admin"] {
        refused(&mut db, user, hire());
        refused(&mut db, user, onto_hired());
    }
    let id = save(&mut db, "amira", EntityKind::Offer, json!({"candidate_id": c, "salary": 61_000.0, "approved_by": "felix", "status": "Accepted"}));
    refused(&mut db, "amira", hire());
    refused(&mut db, "amira", Command::SendOffer { id });
    run(&mut db, "amira", Command::SubmitOffer { id });
    refused(&mut db, "amira", Command::DecideOffer { id, approve: true });
    run(&mut db, "felix", Command::DecideOffer { id, approve: true });
    run(&mut db, "amira", Command::SendOffer { id });
    let e = refused(&mut db, "amira", hire());
    assert!(e.contains("accepted"), "{e}");
    run(&mut db, "amira", Command::RespondOffer { id, accept: true });
    let employee = run(&mut db, "amira", hire()).id.unwrap();
    assert_eq!(db.get::<Employee>(employee).unwrap().salary, 61_000.0);
    assert_sound(&db);
}

#[test]
fn nobody_approves_their_own_offer() {
    let mut db = demo();
    let c = candidate(&db);
    // HR writes the offer: another person has to approve it, even for the administrator.
    for author in ["felix", "admin"] {
        let id = save(&mut db, author, EntityKind::Offer, json!({"candidate_id": c, "salary": 50_000.0}));
        run(&mut db, "amira", Command::SubmitOffer { id });
        let e = refused(&mut db, author, Command::DecideOffer { id, approve: true });
        assert!(e.contains("someone else"), "{e}");
        run(&mut db, "hannah", Command::DecideOffer { id, approve: true });
        run(&mut db, author, Command::Cancel { kind: EntityKind::Offer, id });
    }
    // Changing the terms of a colleague's offer makes it one's own.
    let id = save(&mut db, "amira", EntityKind::Offer, json!({"candidate_id": c, "salary": 50_000.0}));
    let cmd = edited(&db, EntityKind::Offer, id, "salary", json!(70_000.0));
    run(&mut db, "felix", cmd);
    run(&mut db, "amira", Command::SubmitOffer { id });
    refused(&mut db, "felix", Command::DecideOffer { id, approve: true });
    // Sending it back is always possible.
    run(&mut db, "felix", Command::DecideOffer { id, approve: false });
    run(&mut db, "amira", Command::SubmitOffer { id });
    change_settings(&mut db, |s| s.allow_self_approval = true);
    run(&mut db, "felix", Command::DecideOffer { id, approve: true });
}

#[test]
fn a_changed_offer_is_approved_again() {
    let mut db = demo();
    let c = candidate(&db);
    for again in [true, false] {
        change_settings(&mut db, |s| s.require_reapproval_on_change = again);
        let id = save(&mut db, "amira", EntityKind::Offer, json!({"candidate_id": c, "salary": 50_000.0}));
        refused(&mut db, "amira", Command::ReviseOffer { id });
        run(&mut db, "amira", Command::SubmitOffer { id });
        run(&mut db, "felix", Command::DecideOffer { id, approve: true });
        run(&mut db, "amira", Command::SendOffer { id });
        let raise = edited(&db, EntityKind::Offer, id, "salary", json!(90_000.0));
        refused(&mut db, "amira", raise.clone());
        run(&mut db, "amira", Command::ReviseOffer { id });
        run(&mut db, "amira", raise);
        refused(&mut db, "amira", Command::SendOffer { id });
        run(&mut db, "amira", Command::SubmitOffer { id });
        let o = db.get::<Offer>(id).unwrap();
        assert_eq!(o.salary, 90_000.0);
        assert_eq!(o.status, if again { OfferStatus::PendingApproval } else { OfferStatus::Approved });
        assert_eq!(o.approved_by.is_empty(), again);
        run(&mut db, "amira", Command::Cancel { kind: EntityKind::Offer, id });
    }
}

#[test]
fn a_company_can_relax_the_hiring_rules() {
    let hire = |approval: bool, acceptance: bool, steps: &[&str]| {
        let mut db = demo();
        change_settings(&mut db, |s| {
            s.require_offer_approval = approval;
            s.require_candidate_acceptance = acceptance;
        });
        let c = candidate(&db);
        if !steps.is_empty() {
            refused(&mut db, "amira", Command::HireCandidate { id: c });
            let id = save(&mut db, "amira", EntityKind::Offer, json!({"candidate_id": c, "salary": 50_000.0}));
            for step in steps {
                refused(&mut db, "amira", Command::HireCandidate { id: c });
                let (user, cmd) = match *step {
                    "submit" => ("amira", Command::SubmitOffer { id }),
                    "approve" => ("felix", Command::DecideOffer { id, approve: true }),
                    "send" => ("amira", Command::SendOffer { id }),
                    _ => ("amira", Command::RespondOffer { id, accept: true }),
                };
                run(&mut db, user, cmd);
            }
        }
        run(&mut db, "amira", Command::HireCandidate { id: c });
        assert_sound(&db);
    };
    hire(true, true, &["submit", "approve", "send", "accept"]);
    hire(true, false, &["submit", "approve"]);
    hire(false, true, &["send", "accept"]);
    hire(false, false, &[]);
}

#[test]
fn only_finance_and_the_project_manager_bill_a_project() {
    let mut db = demo();
    let project = db.projects.iter().find(|p| p.customer_id.is_some() && db.unbilled_hours(p.id) > 0.0).expect("a project with hours").id;
    let paul = db.user_by_name("paul").unwrap().employee_id;
    let names = |db: &Database, manager: Option<Id>| edited(db, EntityKind::Project, project, "manager_id", json!(manager));
    let somebody = db.employees.iter().map(|e| e.id).find(|e| Some(*e) != paul).unwrap();
    let cmd = names(&db, Some(somebody));
    run(&mut db, "hannah", cmd);
    let bill = || Command::InvoiceProject { id: project };

    refused(&mut db, "paul", bill());
    // He cannot make himself the project manager either.
    let cmd = names(&db, paul);
    refused(&mut db, "paul", cmd.clone());
    refused(&mut db, "paul", Command::Save { kind: EntityKind::Project, record: json!({"name": "Mine", "manager_id": paul}) });
    save(&mut db, "paul", EntityKind::Project, json!({"name": "Without a manager"}));

    for (user, change) in [("emma", None), ("paul", Some(true)), ("paul", Some(false))] {
        let mut db = db.clone();
        match change {
            Some(true) => drop(run(&mut db, "hannah", cmd.clone())),
            Some(false) => change_settings(&mut db, |s| s.employees_can_invoice_projects = true),
            None => {}
        }
        let invoice = run(&mut db, user, bill()).id.unwrap();
        assert_eq!(db.get::<Invoice>(invoice).unwrap().status, InvoiceStatus::Draft);
        // Posting and payments stay with finance.
        if user == "paul" {
            refused(&mut db, "paul", Command::PostInvoice { id: invoice });
            refused(&mut db, "paul", pay(PaymentDirection::Incoming, invoice, 1.0));
        }
        run(&mut db, "emma", Command::PostInvoice { id: invoice });
        assert_sound(&db);
    }
    run(&mut db, "hannah", cmd);
    change_settings(&mut db, |s| s.project_managers_can_invoice = false);
    refused(&mut db, "paul", bill());
}

#[test]
fn accountants_enter_only_their_own_hours_off_and_expenses() {
    let mut db = demo();
    let emma = db.user_by_name("emma").unwrap().employee_id;
    let other = db.user_by_name("paul").unwrap().employee_id;
    let claim = |e: Option<Id>| json!({"employee_id": e, "date": TODAY, "amount": 12.0, "category": "Travel", "description": "Taxi"});
    let id = save(&mut db, "emma", EntityKind::ExpenseClaim, claim(emma));
    refused(&mut db, "emma", Command::Save { kind: EntityKind::ExpenseClaim, record: claim(other) });
    refused(&mut db, "emma", Command::DecideExpense { id, approve: true });
    // Their own record: only their contact details change, not their job or pay.
    let mut employee = db.get_value(EntityKind::Employee, emma.unwrap()).unwrap();
    let before = db.get::<Employee>(emma.unwrap()).unwrap().clone();
    employee["job_title"] = json!("Chief financial officer");
    employee["phone"] = json!("+49 30 1234567");
    run(&mut db, "emma", Command::Save { kind: EntityKind::Employee, record: employee });
    let after = db.get::<Employee>(emma.unwrap()).unwrap();
    assert_eq!((after.job_title.as_str(), after.salary), (before.job_title.as_str(), before.salary));
    assert_eq!(after.phone, "+49 30 1234567");
    // Not a colleague's record.
    let theirs = db.get_value(EntityKind::Employee, other.unwrap()).unwrap();
    refused(&mut db, "emma", Command::Save { kind: EntityKind::Employee, record: theirs });
}

#[test]
fn nobody_approves_their_own_request() {
    let mut db = demo();
    // A manager who is an employee too, so that everything can be in their name.
    let hannah = db.user_by_name("hannah").unwrap().clone();
    let me = hannah.employee_id.expect("the manager is an employee");
    let claim = save(&mut db, "hannah", EntityKind::ExpenseClaim, json!({"employee_id": me, "date": TODAY, "amount": 80.0, "category": "Travel", "description": "Taxi"}));
    let day = util::add_days(TODAY, 40);
    let leave = save(&mut db, "hannah", EntityKind::LeaveRequest, json!({"employee_id": me, "kind": "Vacation", "start_date": day, "end_date": day}));
    let line = json!({"description": "Chair", "quantity": 1.0, "unit_price": 300.0, "tax_rate": 19.0});
    let request = save(&mut db, "hannah", EntityKind::Requisition, json!({"date": TODAY, "reason": "Broken chair", "lines": [line.clone()]}));
    run(&mut db, "hannah", Command::SubmitRequisition { id: request });
    // Nor by entering it in somebody else's name.
    let other = db.user_by_name("paul").unwrap().id;
    refused(&mut db, "hannah", Command::Save { kind: EntityKind::Requisition, record: json!({"date": TODAY, "requested_by": other, "reason": "x", "lines": [line]}) });

    let approve = [
        (Command::DecideExpense { id: claim, approve: true }, EntityKind::ExpenseClaim, claim),
        (Command::DecideLeave { id: leave, approve: true }, EntityKind::LeaveRequest, leave),
        (Command::DecideRequisition { id: request, approve: true }, EntityKind::Requisition, request),
    ];
    for (cmd, kind, id) in &approve {
        assert!(!db.may_approve(&hannah, *kind, *id));
        let e = refused(&mut db, "hannah", cmd.clone());
        assert!(e.contains("someone else"), "{e}");
    }
    // A colleague approves them, once.
    let mut by_colleague = db.clone();
    for (cmd, ..) in &approve {
        run(&mut by_colleague, "admin", cmd.clone());
        refused(&mut by_colleague, "admin", cmd.clone());
    }
    assert_sound(&by_colleague);
    // The company may allow it; the audit log then says so.
    change_settings(&mut db, |s| s.allow_self_approval = true);
    for (cmd, ..) in &approve {
        run(&mut db, "hannah", cmd.clone());
        assert!(db.audit_log.last().unwrap().details.contains("own request"));
    }
}

fn hours(employee: Option<Id>, project: Id, hours: f64) -> Value {
    json!({"employee_id": employee, "project_id": project, "date": TODAY, "hours": hours, "billable": true})
}

#[test]
fn people_enter_only_their_own_hours() {
    let mut db = demo();
    let project = db.projects[0].id;
    let employee = |db: &Database, name: &str| db.user_by_name(name).unwrap().employee_id;
    let (paul, emma) = (employee(&db, "paul"), employee(&db, "emma"));
    let kind = EntityKind::TimeEntry;
    let mine = save(&mut db, "paul", kind, hours(paul, project, 3.0));
    let theirs = save(&mut db, "emma", kind, hours(emma, project, 3.0));

    let more = edited(&db, kind, theirs, "hours", json!(3.25));
    refused(&mut db, "paul", more);
    let take = edited(&db, kind, theirs, "employee_id", json!(paul));
    refused(&mut db, "paul", take);
    let give = edited(&db, kind, mine, "employee_id", json!(emma));
    refused(&mut db, "paul", give);
    refused(&mut db, "paul", Command::Save { kind, record: hours(emma, project, 1.0) });
    refused(&mut db, "paul", Command::Delete { kind, id: theirs });
    let cmd = edited(&db, kind, mine, "hours", json!(4.0));
    run(&mut db, "paul", cmd);
    run(&mut db, "paul", Command::Delete { kind, id: mine });
}

#[test]
fn only_approved_hours_are_invoiced_and_they_are_final() {
    let mut db = demo();
    let employee = |db: &Database, name: &str| db.user_by_name(name).unwrap().employee_id;
    let (paul, emma) = (employee(&db, "paul"), employee(&db, "emma"));
    let customer = db.customers[0].id;
    // Paul manages the project; Emma works on it, and so does he.
    let project = save(&mut db, "hannah", EntityKind::Project, json!({"name": "Hours", "customer_id": customer, "manager_id": paul, "hourly_rate": 100.0}));
    let kind = EntityKind::TimeEntry;
    let sent = json!({"status": "Approved", "approved_by": "hannah"});
    let mut record = hours(emma, project, 5.0);
    record.as_object_mut().unwrap().extend(sent.as_object().unwrap().clone());
    let hers = save(&mut db, "emma", kind, record);
    let his = save(&mut db, "paul", kind, hours(paul, project, 2.0));
    let e = refused(&mut db, "paul", Command::InvoiceProject { id: project });
    assert!(e.contains("approve"), "{e}");

    // Not by the one who worked them, nor by finance.
    refused(&mut db, "emma", Command::DecideTime { id: hers, approve: true });
    refused(&mut db, "emma", Command::ApproveProjectTime { id: project, hours: 5.0 });
    refused(&mut db, "paul", Command::DecideTime { id: his, approve: true });
    // Returned hours are corrected and wait again.
    run(&mut db, "paul", Command::DecideTime { id: hers, approve: false });
    let cmd = edited(&db, kind, hers, "hours", json!(4.0));
    run(&mut db, "emma", cmd);
    assert_eq!(db.get::<TimeEntry>(hers).unwrap().status, Approval::Pending);
    // All at once: exactly the hours on the screen, without his own.
    refused(&mut db, "paul", Command::ApproveProjectTime { id: project, hours: 5.0 });
    run(&mut db, "paul", Command::ApproveProjectTime { id: project, hours: 4.0 });
    assert_eq!(db.get::<TimeEntry>(his).unwrap().status, Approval::Pending);

    for user in ["emma", "hannah", "admin"] {
        let cmd = edited(&db, kind, hers, "hours", json!(9.0));
        refused(&mut db, user, cmd);
        refused(&mut db, user, Command::Delete { kind, id: hers });
    }
    let invoice = run(&mut db, "paul", Command::InvoiceProject { id: project }).id.unwrap();
    assert_eq!(db.get::<Invoice>(invoice).unwrap().lines.iter().map(|l| l.quantity).sum::<f64>(), 4.0);
    // Invoiced hours are not taken back; the rest can still be approved.
    refused(&mut db, "hannah", Command::DecideTime { id: hers, approve: false });
    run(&mut db, "hannah", Command::DecideTime { id: his, approve: true });
    run(&mut db, "paul", Command::DecideTime { id: his, approve: false });
    // After cancelling the invoice they are, with a trace in the audit log.
    run(&mut db, "emma", Command::Cancel { kind: EntityKind::Invoice, id: invoice });
    run(&mut db, "paul", Command::DecideTime { id: hers, approve: false });
    assert!(db.audit_log.last().unwrap().details.contains("returned"));

    change_settings(&mut db, |s| s.require_time_approval = false);
    // Returned hours still have to be corrected first.
    refused(&mut db, "paul", Command::InvoiceProject { id: project });
    let cmd = edited(&db, kind, hers, "hours", json!(3.0));
    run(&mut db, "emma", cmd);
    assert_eq!(db.hours_to_invoice(project), 3.0);
    run(&mut db, "paul", Command::InvoiceProject { id: project });
    assert_sound(&db);
}

#[test]
fn what_a_project_costs_is_changed_by_those_in_charge() {
    let mut db = demo();
    let paul = db.user_by_name("paul").unwrap().employee_id;
    let project = db.projects.iter().find(|p| p.customer_id.is_some() && p.manager_id != paul).unwrap().id;
    let kind = EntityKind::Project;
    let customer = db.customers.iter().map(|c| c.id).find(|c| Some(*c) != db.get::<Project>(project).unwrap().customer_id).unwrap();
    let changes = [("hourly_rate", json!(500.0)), ("customer_id", json!(customer)), ("budget", json!(1.0)), ("manager_id", json!(paul))];
    let check = |db: &Database, user: &str, allowed: &[&str]| {
        for (field, value) in &changes {
            let mut db = db.clone();
            let cmd = edited(&db, kind, project, field, value.clone());
            if allowed.contains(field) {
                run(&mut db, user, cmd);
            } else {
                refused(&mut db, user, cmd);
            }
        }
    };
    check(&db, "paul", &[]);
    check(&db, "lukas", &[]);
    check(&db, "emma", &["hourly_rate", "customer_id", "budget"]);
    check(&db, "hannah", &["hourly_rate", "customer_id", "budget", "manager_id"]);
    // Everything else stays open to the team.
    let cmd = edited(&db, kind, project, "description", json!("Phase 2"));
    run(&mut db, "paul", cmd);
    let cmd = edited(&db, kind, project, "manager_id", json!(paul));
    run(&mut db, "hannah", cmd);
    changes_of_the_manager(&db, project, customer);
    // A new project starts without them; the form's suggested rate is fine.
    let mut new = db.new_record(kind, TODAY);
    new["name"] = json!("Internal");
    save(&mut db, "paul", kind, new.clone());
    new["hourly_rate"] = json!(1.0);
    refused(&mut db, "paul", Command::Save { kind, record: new });
}

/// The project's manager decides about its customer and rate, not its budget.
fn changes_of_the_manager(db: &Database, project: Id, customer: Id) {
    let mut db = db.clone();
    for (field, value) in [("hourly_rate", json!(140.0)), ("customer_id", json!(customer))] {
        let cmd = edited(&db, EntityKind::Project, project, field, value);
        run(&mut db, "paul", cmd);
    }
    let cmd = edited(&db, EntityKind::Project, project, "budget", json!(1.0));
    refused(&mut db, "paul", cmd);
}

#[test]
fn large_amounts_need_the_approvers_the_company_chose() {
    let mut db = demo();
    let paul = db.user_by_name("paul").unwrap().employee_id;
    // A manager approves the expenses of their team: Paul reports to Hannah.
    let hannah = db.user_by_name("hannah").unwrap().employee_id;
    let cmd = edited(&db, EntityKind::Employee, paul.unwrap(), "manager_id", json!(hannah));
    run(&mut db, "admin", cmd);
    let claim = |db: &mut Database, amount: f64| {
        save(db, "paul", EntityKind::ExpenseClaim, json!({"employee_id": paul, "date": TODAY, "amount": amount, "category": "Travel", "description": "Trip"}))
    };
    let limit = |kind, above, approver, two_people| ApprovalLimit { kind, above, approver, two_people };
    let expense = EntityKind::ExpenseClaim;
    change_settings(&mut db, |s| {
        s.approval_limits = vec![
            limit(expense, 5_000.0, Role::Manager, true),
            limit(expense, 1_000.0, Role::Manager, false),
            limit(EntityKind::Requisition, 500.0, Role::Accountant, true),
        ];
    });
    let approve = |id| Command::DecideExpense { id, approve: true };

    let small = claim(&mut db, 1_000.0);
    run(&mut db, "felix", approve(small));
    let middle = claim(&mut db, 1_000.01);
    refused(&mut db, "felix", approve(middle));
    run(&mut db, "hannah", approve(middle));

    // Two people, in any order, one of them a manager (or an administrator).
    let large = claim(&mut db, 6_000.0);
    let entries = db.journal_entries.len();
    run(&mut db, "felix", approve(large));
    assert_eq!(db.get::<ExpenseClaim>(large).unwrap().status, Approval::Pending);
    assert_eq!(db.journal_entries.len(), entries, "nothing is booked yet");
    refused(&mut db, "felix", approve(large));
    // A changed claim starts again.
    let cmd = edited(&db, expense, large, "amount", json!(7_000.0));
    let mut changed = db.clone();
    run(&mut changed, "paul", cmd);
    assert_eq!(changed.get::<ExpenseClaim>(large).unwrap().first_approval, "");
    run(&mut db, "hannah", approve(large));
    let done = db.get::<ExpenseClaim>(large).unwrap();
    assert_eq!((done.status, done.first_approval.as_str(), done.decided_by.as_str()), (Approval::Approved, "felix", "hannah"));

    let request = |db: &mut Database| {
        let line = json!({"description": "Desk", "quantity": 1.0, "unit_price": 900.0, "tax_rate": 19.0});
        let id = save(db, "paul", EntityKind::Requisition, json!({"date": TODAY, "reason": "New desk", "lines": [line]}));
        run(db, "paul", Command::SubmitRequisition { id });
        id
    };
    let id = request(&mut db);
    let decide = |approve| Command::DecideRequisition { id, approve };
    run(&mut db, "hannah", decide(true));
    run(&mut db, "hannah", decide(false));
    run(&mut db, "paul", Command::SubmitRequisition { id });
    run(&mut db, "hannah", decide(true));
    assert_eq!(db.get::<Requisition>(id).unwrap().status, ReqStatus::Submitted, "the approval before the rejection is gone");
    run(&mut db, "emma", decide(true));
    assert_eq!(db.get::<Requisition>(id).unwrap().status, ReqStatus::Approved);
    assert_sound(&db);

    // Limits that could never be met, or contradict each other, are refused.
    for limits in [
        vec![limit(expense, 10.0, Role::Sales, false)],
        vec![limit(expense, -1.0, Role::Manager, false)],
        vec![limit(EntityKind::Offer, 10.0, Role::Manager, false)],
        vec![limit(expense, 10.0, Role::Manager, false), limit(expense, 10.0, Role::Hr, true)],
    ] {
        let settings = Settings { approval_limits: limits, ..db.settings.clone() };
        refused(&mut db, "admin", Command::UpdateSettings { settings });
    }
}

#[test]
fn whoever_issues_a_credit_note_does_not_refund_it() {
    let mut db = demo();
    let (invoice, line) = paid_invoice_with_product(&mut db);
    let record = return_record(&db, invoice, &line, 1.0);
    let id = save(&mut db, "hannah", EntityKind::ReturnOrder, record);
    run(&mut db, "hannah", Command::ReceiveReturn { id });
    run(&mut db, "hannah", Command::CreditReturn { id });
    let e = refused(&mut db, "hannah", Command::RefundReturn { id });
    assert!(e.contains("someone else"), "{e}");
    refused(&mut db, "emma", Command::RefundReturn { id });
    run(&mut db.clone(), "admin", Command::RefundReturn { id });
    change_settings(&mut db, |s| s.refund_needs_second_person = false);
    run(&mut db, "hannah", Command::RefundReturn { id });
    assert_sound(&db);
}

#[test]
fn whoever_runs_the_payroll_does_not_pay_it() {
    let mut db = demo();
    let period = || "2026-12".to_string();
    run(&mut db, "felix", Command::RunPayroll { period: period() });
    for same_month in ["2026-12", "2026-12-31T12:00"] {
        refused(&mut db, "felix", Command::PayPayroll { period: same_month.into() });
    }
    let mut relaxed = db.clone();
    run(&mut db, "emma", Command::PayPayroll { period: period() });
    change_settings(&mut relaxed, |s| s.payroll_needs_second_person = false);
    run(&mut relaxed, "felix", Command::PayPayroll { period: period() });
}

#[test]
fn a_permission_taken_away_counts_from_the_next_command() {
    let mut db = demo();
    let claim = db.expense_claims.iter().find(|e| e.status == Approval::Pending).expect("a pending claim").id;
    let mut hannah = json_of(db.user_by_name("hannah").unwrap());
    hannah["role"] = json!("Employee");
    run(&mut db, "admin", Command::Save { kind: EntityKind::User, record: hannah });
    refused(&mut db, "hannah", Command::DecideExpense { id: claim, approve: true });
}

// ── HR: hire to payroll ─────────────────────────────────────────────────────

#[test]
fn hire_to_payroll() {
    let mut db = demo();
    let candidate = db
        .candidates
        .iter()
        .find(|c| c.employee_id.is_none() && !c.anonymized && c.stage != Stage::Rejected)
        .expect("a candidate to hire")
        .id;
    let employees = db.employees.len();
    accept_offer(&mut db, candidate);
    run(&mut db, "felix", Command::HireCandidate { id: candidate });
    assert_eq!(db.employees.len(), employees + 1);

    let period = util::period_of(TODAY);
    if !db.payslips.iter().any(|p| p.period == period) {
        run(&mut db, "felix", Command::RunPayroll { period: period.clone() });
    }
    let slips = db.payslips.iter().filter(|p| p.period == period).count();
    assert!(slips > 0, "payroll produced payslips");
    // Running the same period again never duplicates payslips.
    let _ = db.execute(Envelope { user: "felix".into(), now: format!("{TODAY}T10:00:00"), cmd: Command::RunPayroll { period: period.clone() } });
    assert_eq!(slips, db.payslips.iter().filter(|p| p.period == period).count(), "payroll ran twice");
    assert_sound(&db);
}

// ── Security: each role reaches only its own modules ────────────────────────

#[test]
fn roles_only_reach_their_modules() {
    let base = demo();
    let mut commands: Vec<Command> = EntityKind::ALL
        .iter()
        .filter_map(|k| EntityKind::parse(k))
        .map(|kind| Command::Save { kind, record: base.new_record(kind, TODAY) })
        .collect();
    commands.extend([
        Command::RunPayroll { period: "2026-12".into() },
        Command::CloseBooks { until: util::add_days(TODAY, -30) },
        Command::RunDepreciation { period: "2026-12".into() },
        Command::RunMrp,
        Command::AutoReconcile,
        Command::PurgeCandidates { months: 24 },
        Command::ClearAll { confirm: String::new() },
    ]);
    for user in base.users.iter().filter(|u| u.active) {
        for cmd in &commands {
            let Some(module) = cmd.module() else { continue };
            if user.role.can(module) {
                continue;
            }
            let mut db = base.clone();
            refused(&mut db, &user.username, cmd.clone());
        }
    }
    // Signed-out visitors cannot change anything but apply for a job.
    let mut db = base.clone();
    refused(&mut db, "", Command::ClearAll { confirm: String::new() });
}

#[test]
fn what_each_role_sees_is_limited() {
    let db = demo();
    for user in &db.users {
        let view = db.view_for(Some(user));
        assert!(view.users.iter().all(|u| u.password_hash.is_empty() && u.salt.is_empty()), "{} sees password hashes", user.username);
        if user.role != Role::Admin {
            assert!(view.audit_log.is_empty(), "{} sees the audit log", user.username);
        }
    }
    let public = db.view_for(None);
    assert!(public.users.is_empty() && public.employees.is_empty() && public.payslips.is_empty() && public.invoices.is_empty());
}

// ── Safety nets: undo, rollback, backup ─────────────────────────────────────

#[test]
fn undo_restores_exactly() {
    let mut db = demo();
    let before = without_audit(&db);
    let audit = db.audit_log.len();
    let (_, undo) = db
        .execute_undoable(Envelope { user: "emma".into(), now: format!("{TODAY}T10:00:00"), cmd: Command::BillContracts { date: util::add_days(TODAY, 90) } })
        .unwrap();
    db.undo(undo);
    assert_eq!(before, without_audit(&db));
    assert_eq!(audit, db.audit_log.len());

    // With the audit log full, the command's entry pushes the oldest one out:
    // taking it back restores exactly the log from before.
    let start = db.audit_log.last().map_or(0, |a| a.id);
    let filler = db.audit_log.last().cloned().unwrap_or_default();
    db.audit_log.extend((1..=AUDIT_KEPT as Id).map(|n| AuditEntry { id: start + n, ..filler.clone() }));
    let excess = db.audit_log.len() - AUDIT_KEPT;
    db.audit_log.drain(..excess);
    let log = db.audit_log.clone();
    let customer = serde_json::to_value(&db.customers[0]).unwrap();
    let (_, undo) = db
        .execute_undoable(Envelope { user: "admin".into(), now: format!("{TODAY}T10:00:00"), cmd: Command::Save { kind: EntityKind::Customer, record: customer } })
        .unwrap();
    assert_eq!(db.audit_log.len(), AUDIT_KEPT);
    db.undo(undo);
    assert_eq!(log, db.audit_log, "the taken-back entry is gone and the oldest one is back");
}

#[test]
fn a_backup_restores_to_the_same_data() {
    let db = demo();
    let backup = serde_json::to_value(&db).unwrap();
    let restored = Database::from_value(backup.clone()).unwrap();
    assert_eq!(backup, serde_json::to_value(&restored).unwrap(), "export → import changes data");

    let mut other = Database::demo(TODAY);
    run(&mut other, "admin", Command::ClearAll { confirm: String::new() });
    run(&mut other, "admin", Command::Import { data: Box::new(restored), confirm: String::new() });
    assert_eq!(without_audit(&db)["invoices"], without_audit(&other)["invoices"]);
    assert_eq!(db.customers.len(), other.customers.len());
    assert_sound(&other);
}

#[test]
fn a_broken_backup_is_refused_and_nothing_changes() {
    let mut db = demo();
    let mut broken = db.clone();
    broken.invoices[0].customer_id = Some(9_999_999);
    broken.audit_log.clear();
    let log = db.audit_log.clone();
    refused(&mut db, "admin", Command::Import { data: Box::new(broken), confirm: String::new() });
    assert_eq!(log, db.audit_log, "a refused import keeps the company's audit log");
    assert!(Database::from_value(json!({"invoices": "not a list"})).is_err());
}

// ── stock, manufacturing and master data ──

fn new_product(db: &mut Database, sku: &str, kind: &str, cost: f64) -> Id {
    save(db, "admin", EntityKind::Product, json!({"sku": sku, "name": sku, "kind": kind, "cost_price": cost, "active": true}))
}

fn adjust_stock(db: &mut Database, product: Id, quantity: f64, unit_cost: f64) {
    let record = json!({"date": TODAY, "product_id": product, "warehouse_id": db.warehouses[0].id, "quantity": quantity, "unit_cost": unit_cost});
    save(db, "admin", EntityKind::StockMove, record);
}

fn new_bom(db: &mut Database, product: Id, components: &[(Id, f64)]) -> Id {
    let lines: Vec<Value> = components.iter().map(|(p, q)| json!({"product_id": p, "quantity": q})).collect();
    save(db, "admin", EntityKind::Bom, json!({"product_id": product, "quantity": 1.0, "components": lines}))
}

fn edited(db: &Database, kind: EntityKind, id: Id, field: &str, value: Value) -> Command {
    let mut record = db.get_value(kind, id).unwrap();
    record[field] = value;
    Command::Save { kind, record }
}

/// The inventory account is worth exactly what the stock report shows.
fn assert_stock_value(db: &Database, expected: f64) {
    assert_eq!((db.balance_of_code("1200", None), db.kpis(TODAY).inventory_value), (expected, expected));
    assert_sound(db);
}

#[test]
fn the_cost_price_of_goods_in_stock_is_not_edited() {
    let mut db = Database::fresh(TODAY);
    let p = new_product(&mut db, "G", "Stockable", 10.0);
    let cmd = edited(&db, EntityKind::Product, p, "cost_price", json!(12.0));
    run(&mut db, "admin", cmd); // nothing in stock yet
    adjust_stock(&mut db, p, 10.0, 10.0);
    let cmd = edited(&db, EntityKind::Product, p, "cost_price", json!(50.0));
    let why = refused(&mut db, "admin", cmd);
    assert!(why.contains("adjustment"), "says what to do instead: {why}");
    let cmd = edited(&db, EntityKind::Product, p, "kind", json!("Service"));
    refused(&mut db, "admin", cmd);
    let cmd = edited(&db, EntityKind::Product, p, "sale_price", json!(60.0));
    run(&mut db, "admin", cmd);
    assert_stock_value(&db, 100.0);

    // What the message suggests: out, and in again at the new cost.
    adjust_stock(&mut db, p, -10.0, 0.0);
    adjust_stock(&mut db, p, 10.0, 50.0);
    assert_stock_value(&db, 500.0);

    let customer = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Buyer"}));
    let order = json!({"date": TODAY, "customer_id": customer, "lines": [{"product_id": p, "quantity": 10.0, "unit_price": 60.0}]});
    let order = save(&mut db, "admin", EntityKind::SalesOrder, order);
    run(&mut db, "admin", Command::ConfirmSalesOrder { id: order });
    run(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    assert_stock_value(&db, 0.0);
}

#[test]
fn stock_adjustments_keep_the_inventory_account_at_quantity_times_cost() {
    let mut db = Database::fresh(TODAY);
    let p = new_product(&mut db, "G", "Stockable", 10.0);
    adjust_stock(&mut db, p, 10.0, 10.0);
    adjust_stock(&mut db, p, 10.0, 30.0);
    assert_eq!(db.get::<Product>(p).unwrap().cost_price, 20.0, "moving average");
    assert_stock_value(&db, 400.0);
    // Goods leave at the average cost, whatever the form says.
    adjust_stock(&mut db, p, -5.0, 99.0);
    assert_stock_value(&db, 300.0);
    let record = json!({"date": TODAY, "product_id": p, "warehouse_id": db.warehouses[0].id, "quantity": 1.0, "unit_cost": -5.0});
    refused(&mut db, "admin", Command::Save { kind: EntityKind::StockMove, record });
}

#[test]
fn many_cheap_pieces_keep_their_value() {
    let mut db = Database::fresh(TODAY);
    let p = new_product(&mut db, "SCREW", "Stockable", 0.0);
    let vendor = save(&mut db, "admin", EntityKind::Vendor, json!({"name": "Screws"}));
    // Two lines of one product: 60,000 pieces for 201.02 in all.
    let lines = json!([{"product_id": p, "quantity": 30_000.0, "unit_price": 0.003367}, {"product_id": p, "quantity": 30_000.0, "unit_price": 0.0033336}]);
    let po = save(&mut db, "admin", EntityKind::PurchaseOrder, json!({"date": TODAY, "vendor_id": vendor, "lines": lines}));
    run(&mut db, "admin", Command::OrderPurchase { id: po });
    run(&mut db, "admin", Command::ReceivePurchase { id: po });
    assert_stock_value(&db, 201.02);
    adjust_stock(&mut db, p, -60_000.0, 0.0);
    assert_stock_value(&db, 0.0);
}

/// Bills of materials cannot go round in a circle, however long it is.
#[test]
fn bills_of_materials_cannot_contain_their_own_product() {
    let mut db = Database::fresh(TODAY);
    let (a, b, c) = (new_product(&mut db, "A", "Stockable", 1.0), new_product(&mut db, "B", "Stockable", 1.0), new_product(&mut db, "C", "Stockable", 1.0));
    new_bom(&mut db, a, &[(b, 1.0)]);
    let b_bom = new_bom(&mut db, b, &[(c, 1.0)]);
    for (product, part) in [(c, a), (c, b), (b, a)] {
        let record = json!({"product_id": product, "quantity": 1.0, "components": [{"product_id": part, "quantity": 1.0}]});
        let err = refused(&mut db, "admin", Command::Save { kind: EntityKind::Bom, record });
        assert!(err.contains("circle"), "{err}");
    }
    // Changing a bill of materials is checked the same way.
    let mut record = db.get_value(EntityKind::Bom, b_bom).unwrap();
    record["components"] = json!([{"product_id": a, "quantity": 1.0}]);
    refused(&mut db, "admin", Command::Save { kind: EntityKind::Bom, record });
    // A product used in two places is no circle.
    let d = new_product(&mut db, "D", "Stockable", 1.0);
    new_bom(&mut db, c, &[(d, 1.0)]);
}

#[test]
fn a_component_on_two_lines_is_checked_as_a_whole() {
    let mut db = Database::fresh(TODAY);
    let (part, made) = (new_product(&mut db, "PART", "Stockable", 1.0), new_product(&mut db, "MADE", "Stockable", 0.0));
    adjust_stock(&mut db, part, 10.0, 1.0);
    let bom = new_bom(&mut db, made, &[(part, 6.0), (part, 6.0)]);
    let order = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 1.0}));
    let why = refused(&mut db, "admin", Command::CompleteWorkOrder { id: order, at_standard: false });
    assert!(why.contains("need 12"), "{why}");
    adjust_stock(&mut db, part, 2.0, 1.0);
    run(&mut db, "admin", Command::CompleteWorkOrder { id: order, at_standard: false });
    assert_eq!((db.on_hand(part, None), db.on_hand(made, None)), (0.0, 1.0));
    assert_stock_value(&db, 12.0);
}

#[test]
fn a_bill_of_materials_may_list_services() {
    let mut db = Database::fresh(TODAY);
    let (part, labour) = (new_product(&mut db, "PART", "Stockable", 4.0), new_product(&mut db, "LABOUR", "Service", 5.0));
    let made = new_product(&mut db, "MADE", "Stockable", 0.0);
    adjust_stock(&mut db, part, 2.0, 4.0);
    let bom = new_bom(&mut db, made, &[(part, 1.0), (labour, 1.0)]);
    let order = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 2.0}));
    run(&mut db, "admin", Command::CompleteWorkOrder { id: order, at_standard: false });
    assert!(db.stock_moves.iter().all(|m| m.product_id != Some(labour)), "services are not kept in stock");
    assert_eq!((db.on_hand(made, None), db.get::<Product>(made).unwrap().cost_price), (2.0, 4.0));
    assert_stock_value(&db, 8.0);

    // The other way round, the parts would vanish into a service.
    let bom = new_bom(&mut db, labour, &[(part, 1.0)]);
    let order = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 1.0}));
    refused(&mut db, "admin", Command::CompleteWorkOrder { id: order, at_standard: false });
}

#[test]
fn accounts_the_engine_posts_to_keep_their_code_and_type() {
    let mut db = Database::fresh(TODAY);
    let receivables = db.acct("1100").unwrap();
    for (field, value) in [("code", "1101"), ("kind", "Expense")] {
        let cmd = edited(&db, EntityKind::Account, receivables, field, json!(value));
        refused(&mut db, "admin", cmd);
    }
    let cmd = edited(&db, EntityKind::Account, receivables, "name", json!("Trade debtors"));
    run(&mut db, "admin", cmd);
    // Other accounts stay free.
    let rent = db.acct("6100").unwrap();
    let cmd = edited(&db, EntityKind::Account, rent, "code", json!("6110"));
    run(&mut db, "admin", cmd);

    let customer = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Buyer"}));
    let invoice = json!({"date": TODAY, "customer_id": customer, "lines": [{"description": "x", "quantity": 5.0, "unit_price": 20.0}]});
    let invoice = save(&mut db, "admin", EntityKind::Invoice, invoice);
    run(&mut db, "admin", Command::PostInvoice { id: invoice });
    assert_sound(&db);
}

#[test]
fn planning_covers_sub_assemblies_created_before_their_parent() {
    let mut db = Database::fresh(TODAY);
    let customer = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Buyer"}));
    let [sub, raw, top, mid] = ["SUB", "RAW", "TOP", "MID"].map(|sku| new_product(&mut db, sku, "Stockable", 1.0));
    new_bom(&mut db, sub, &[(raw, 2.0)]);
    new_bom(&mut db, top, &[(sub, 1.0), (mid, 1.0)]);
    let mid_bom = new_bom(&mut db, mid, &[(sub, 3.0)]);
    let order = json!({"date": TODAY, "customer_id": customer, "lines": [{"product_id": top, "quantity": 5.0, "unit_price": 60.0}]});
    let order = save(&mut db, "admin", EntityKind::SalesOrder, order);
    run(&mut db, "admin", Command::ConfirmSalesOrder { id: order });
    let plan = |db: &Database| db.mrp(TODAY).into_iter().map(|r| (r.sku, r.suggested)).collect::<Vec<_>>();
    let expected = [("MID", 5.0), ("RAW", 40.0), ("SUB", 20.0), ("TOP", 5.0)].map(|(s, q)| (s.to_string(), q));
    assert_eq!(plan(&db), expected);

    // Bills of materials that would go round in a circle are refused, and the plan stays.
    let cmd = edited(&db, EntityKind::Bom, mid_bom, "components", json!([{"product_id": top, "quantity": 1.0}]));
    let err = refused(&mut db, "admin", cmd);
    assert!(err.contains("circle"), "{err}");
    assert_eq!(plan(&db), expected);
}

// ── bank, payments, payroll and depreciation ──

/// Money that leaves the bank without a bill is a payment like any other: it
/// is on the payments list, and its statement line can be matched once.
#[track_caller]
fn assert_matchable(db: &mut Database, reference: &str, amount: f64) {
    let p = db.payments.iter().find(|p| p.reference == reference).unwrap_or_else(|| panic!("no payment for {reference}")).clone();
    assert_eq!((p.direction, p.amount, p.invoice_id, p.bill_id), (PaymentDirection::Outgoing, amount, None, None));
    let line = save(db, "emma", EntityKind::BankTransaction, json!({"date": p.date, "description": "Transfer", "amount": -amount}));
    let bank = db.balance_of_code("1000", None);
    assert!(db.bank_candidates(line).iter().any(|c| c.0 == p.id && c.2), "{reference} is not offered for its statement line");
    run(db, "emma", Command::MatchBank { id: line, payment_id: p.id });
    assert_eq!(db.balance_of_code("1000", None), bank, "matching books nothing");
    let again = save(db, "emma", EntityKind::BankTransaction, json!({"date": p.date, "description": "Transfer", "amount": -amount}));
    refused(db, "emma", Command::MatchBank { id: again, payment_id: p.id });
    // Undone, the same line can be matched again.
    run(db, "emma", Command::UnmatchBank { id: line });
    run(db, "emma", Command::MatchBank { id: line, payment_id: p.id });
    assert_sound(db);
}

#[test]
fn refunds_salaries_and_repairs_match_their_statement_lines() {
    let mut db = demo();
    let (invoice, line) = paid_invoice_with_product(&mut db);
    let record = return_record(&db, invoice, &line, 1.0);
    let ret = save(&mut db, "admin", EntityKind::ReturnOrder, record);
    run(&mut db, "admin", Command::ReceiveReturn { id: ret });
    run(&mut db, "admin", Command::CreditReturn { id: ret });
    let bank = db.balance_of_code("1000", None);
    run(&mut db, "hannah", Command::RefundReturn { id: ret });
    let r = db.get::<ReturnOrder>(ret).unwrap().clone();
    assert_eq!(db.balance_of_code("1000", None), util::round2(bank - r.refunded), "refunded once");
    assert_matchable(&mut db, &r.number, r.refunded);

    run(&mut db, "felix", Command::RunPayroll { period: "2026-12".into() });
    run(&mut db, "emma", Command::PayPayroll { period: "2026-12".into() });
    let net = money::sum(db.payslips.iter().filter(|p| p.period == "2026-12").map(|p| p.net));
    assert_matchable(&mut db, "PAYROLL-2026-12-PAID", net);

    let equipment = db.equipment[0].id;
    let order = save(&mut db, "admin", EntityKind::MaintenanceOrder, json!({"equipment_id": equipment, "planned_date": TODAY, "cost": 120.504, "description": "New belt"}));
    run(&mut db, "admin", Command::SetStage { kind: EntityKind::MaintenanceOrder, id: order, stage: "Done".into() });
    let number = db.get::<MaintenanceOrder>(order).unwrap().number.clone();
    assert_matchable(&mut db, &number, 120.5);
}

#[test]
fn bank_import_keeps_equal_lines_and_reads_thousands() {
    let mut db = Database::fresh(TODAY);
    let amounts = |db: &Database| db.bank_transactions.iter().map(|t| t.amount).collect::<Vec<_>>();
    let coffee = "2026-12-10;Card coffee;-3,50\n";
    let csv = format!("{coffee}{coffee}2026-12-11;Rent;-1,500\n2026-12-11;Deposit;2.000");
    run(&mut db, "admin", Command::ImportBank { csv: csv.clone() });
    assert_eq!(amounts(&db), [-3.5, -3.5, -1500.0, 2000.0]);
    // The same file again adds nothing; a third coffee that day is new.
    refused(&mut db, "admin", Command::ImportBank { csv });
    run(&mut db, "admin", Command::ImportBank { csv: coffee.repeat(3) });
    assert_eq!(amounts(&db), [-3.5, -3.5, -1500.0, 2000.0, -3.5]);
}

#[test]
fn salaries_of_a_closed_month_can_be_paid() {
    let mut db = Database::fresh(TODAY);
    // There is no second person in this company.
    change_settings(&mut db, |s| s.payroll_needs_second_person = false);
    save(&mut db, "admin", EntityKind::Employee, json!({"first_name": "A", "last_name": "B", "salary": 12000.0, "hire_date": "2026-01-01"}));
    for period in ["2026-10", "2026-11"] {
        run(&mut db, "admin", Command::RunPayroll { period: period.into() });
    }
    run(&mut db, "admin", Command::PayPayroll { period: "2026-10".into() });
    run(&mut db, "admin", Command::CloseBooks { until: "2026-11-30".into() });
    run(&mut db, "admin", Command::PayPayroll { period: "2026-11".into() });
    assert_eq!(db.payments.iter().map(|p| p.date.as_str()).collect::<Vec<_>>(), ["2026-10-31", "2026-12-01"]);
    assert_eq!(db.balance_of_code("2300", None), 0.0);
    assert_sound(&db);
}

#[test]
fn payroll_and_depreciation_refuse_months_that_have_not_started() {
    let mut db = demo();
    for period in ["2027-01", "2029-12"] {
        for cmd in [Command::RunPayroll { period: period.into() }, Command::RunDepreciation { period: period.into() }] {
            let err = refused(&mut db, "admin", cmd);
            assert!(err.contains("2026-12"), "{err}");
        }
    }
    run(&mut db, "admin", Command::RunPayroll { period: "2026-12".into() });
    run(&mut db, "admin", Command::RunDepreciation { period: "2026-12".into() });
}

#[test]
fn depreciation_catches_up_skipped_months() {
    let mut db = Database::fresh(TODAY);
    let machine = |extra: Value| {
        let mut r = json!({"name": "Machine", "purchase_date": "2026-08-01", "cost": 3600.0, "useful_life_months": 36});
        r.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        r
    };
    save(&mut db, "admin", EntityKind::Asset, machine(json!({})));
    // Taken over with its depreciation so far (800: December to July): the
    // months after those are charged, however long ago they were.
    save(&mut db, "admin", EntityKind::Asset, machine(json!({"purchase_date": "2025-12-01", "accumulated_depreciation": 800.0})));
    let charged = |db: &Database| db.assets.iter().map(|a| a.accumulated_depreciation).collect::<Vec<_>>();
    run(&mut db, "admin", Command::RunDepreciation { period: "2026-09".into() });
    assert_eq!(charged(&db), [200.0, 1000.0], "August and September for both");
    run(&mut db, "admin", Command::RunDepreciation { period: "2026-12".into() });
    assert_eq!(charged(&db), [500.0, 1300.0], "October to December");
    assert_eq!(db.balance_of_code("6400", None), 1000.0);
    refused(&mut db, "admin", Command::RunDepreciation { period: "2026-11".into() });
}

/// A taken-over asset first depreciated long after it was entered gets every
/// month since, but never more than is left to depreciate.
#[test]
fn taken_over_assets_catch_up_to_their_book_value() {
    let mut db = Database::fresh(TODAY);
    save(&mut db, "admin", EntityKind::Asset, json!({"name": "Van", "purchase_date": "2024-01-01", "cost": 1200.0, "useful_life_months": 12, "accumulated_depreciation": 100.0}));
    run(&mut db, "admin", Command::RunDepreciation { period: "2024-06".into() });
    assert_eq!(db.assets[0].accumulated_depreciation, 600.0, "February to June");
    let mut db = Database::fresh(TODAY);
    save(&mut db, "admin", EntityKind::Asset, json!({"name": "Van", "purchase_date": "2024-01-01", "cost": 1200.0, "useful_life_months": 24, "accumulated_depreciation": 100.0}));
    run(&mut db, "admin", Command::RunDepreciation { period: "2026-12".into() });
    assert_eq!(db.assets[0].book_value(), 0.0, "capped at what was left");
}

/// Once depreciated, an asset's cost, life and date are in the books.
#[test]
fn depreciated_assets_keep_their_figures() {
    let mut db = Database::fresh(TODAY);
    let id = save(&mut db, "admin", EntityKind::Asset, json!({"name": "Press", "purchase_date": "2026-01-01", "cost": 1200.0, "useful_life_months": 12}));
    let mut v = db.get_value(EntityKind::Asset, id).unwrap();
    v["cost"] = json!(1000.0);
    // Not yet depreciated: still free to correct.
    save(&mut db, "admin", EntityKind::Asset, v.clone());
    run(&mut db, "admin", Command::RunDepreciation { period: "2026-03".into() });
    v["cost"] = json!(1500.0);
    let err = refused(&mut db, "admin", Command::Save { kind: EntityKind::Asset, record: v.clone() });
    assert!(err.contains("depreciated"), "{err}");
    v["cost"] = json!(1000.0);
    v["location"] = json!("Hall 2");
    save(&mut db, "admin", EntityKind::Asset, v);
    let err = refused(&mut db, "admin", Command::Delete { kind: EntityKind::Asset, id });
    assert!(err.contains("Disposed"), "{err}");
}

#[test]
fn depreciation_ends_exactly_at_the_salvage_value() {
    let mut db = Database::fresh(TODAY);
    // Rounded down, rounded up, and caught up in one run after the end of life.
    for cost in [100.0, 200.0] {
        save(&mut db, "admin", EntityKind::Asset, json!({"name": "M", "purchase_date": "2026-01-01", "cost": cost, "useful_life_months": 3}));
    }
    save(&mut db, "admin", EntityKind::Asset, json!({"name": "M", "purchase_date": "2026-03-31", "cost": 110.0, "salvage_value": 10.0, "useful_life_months": 3}));
    for month in 1..=3 {
        run(&mut db, "admin", Command::RunDepreciation { period: format!("2026-{month:02}") });
    }
    run(&mut db, "admin", Command::RunDepreciation { period: "2026-12".into() });
    assert_eq!(db.assets.iter().map(|a| a.book_value()).collect::<Vec<_>>(), [0.0, 0.0, 10.0]);
    assert_eq!(db.balance_of_code("6400", None), 400.0);
    refused(&mut db, "admin", Command::RunDepreciation { period: "2026-12".into() });
}

#[test]
fn manual_journal_lines_are_whole_cents() {
    let mut db = Database::fresh(TODAY);
    let (rent, bank) = (db.acct("6100").unwrap(), db.acct("1000").unwrap());
    for _ in 0..3 {
        let je = save(&mut db, "admin", EntityKind::JournalEntry, json!({"date": TODAY, "lines": [{"account_id": rent, "debit": 10.004}, {"account_id": bank, "credit": 10.0}]}));
        run(&mut db, "admin", Command::PostJournal { id: je });
    }
    assert_eq!(db.balance_of_code("6100", None), 30.0);
    assert_sound(&db);
}

/// Receivables, payables, inventory and goods received not invoiced are kept
/// by their documents; journal entries and bank bookings by hand stay off them.
#[test]
fn control_accounts_take_no_postings_by_hand() {
    let mut db = Database::fresh(TODAY);
    let bank = db.acct("1000").unwrap();
    for code in ["1100", "1200", "2000", "2050"] {
        let acc = db.acct(code).unwrap();
        let je = save(&mut db, "admin", EntityKind::JournalEntry, json!({"date": TODAY, "lines": [{"account_id": acc, "debit": 10.0}, {"account_id": bank, "credit": 10.0}]}));
        let err = refused(&mut db, "admin", Command::PostJournal { id: je });
        assert!(err.contains("control account"), "{code}: {err}");
        let line = save(&mut db, "admin", EntityKind::BankTransaction, json!({"date": TODAY, "description": "Transfer", "amount": -10.0}));
        let err = refused(&mut db, "admin", Command::BookBank { id: line, account_id: acc });
        assert!(err.contains("control account"), "{code}: {err}");
    }
    let rent = db.acct("6100").unwrap();
    let line = save(&mut db, "admin", EntityKind::BankTransaction, json!({"date": TODAY, "description": "Rent", "amount": -10.0}));
    run(&mut db, "admin", Command::BookBank { id: line, account_id: rent });
    assert_sound(&db);
}

#[test]
fn refused_journal_cancellations_say_what_to_do() {
    let mut db = demo();
    let line = db.bank_transactions.iter().find(|t| t.status == BankStatus::Booked).unwrap().journal_id.unwrap();
    let invoice = db.invoices.iter().find(|i| i.status == InvoiceStatus::Posted).unwrap().clone();
    let of = |db: &Database, source: &str| db.journal_entries.iter().find(|j| j.source == source).unwrap().id;
    for (id, text) in [
        (line, "Undo".to_string()),
        (invoice.journal_id.unwrap(), format!("Cancel invoice {}", invoice.number)),
        (of(&db, "Payments"), "debit and credit swapped".into()),
        (of(&db, "Payroll"), "debit and credit swapped".into()),
        (of(&db, "Assets"), "debit and credit swapped".into()),
    ] {
        let err = refused(&mut db, "admin", Command::Cancel { kind: EntityKind::JournalEntry, id });
        assert!(err.contains(&text), "{err}");
    }
}

// ── sales, contracts and returns ──

/// A company without history, its first customer and first vendor.
fn new_company() -> (Database, Id, Id) {
    let mut db = Database::fresh(TODAY);
    let customer = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Customer"}));
    let vendor = save(&mut db, "admin", EntityKind::Vendor, json!({"name": "Vendor"}));
    (db, customer, vendor)
}

/// An active contract at 100.00 per month, changed by `fields`.
fn active_contract(db: &mut Database, customer: Id, fields: Value) -> Id {
    let mut c = db.new_record(EntityKind::Contract, TODAY);
    c["name"] = json!("Service");
    c["customer_id"] = json!(customer);
    c["amount"] = json!(100.0);
    c["auto_renew"] = json!(false);
    for (k, v) in fields.as_object().unwrap() {
        c[k] = v.clone();
    }
    let id = save(db, "admin", EntityKind::Contract, c);
    run(db, "admin", Command::SetStage { kind: EntityKind::Contract, id, stage: "Active".into() });
    id
}

fn bill_contracts(db: &mut Database) -> Outcome {
    run(db, "admin", Command::BillContracts { date: TODAY.into() })
}

/// The text of each valid invoice of a contract: `Service · from – to`.
fn billed(db: &Database, contract: Id) -> Vec<String> {
    db.invoices.iter().filter(|i| i.contract_id == Some(contract) && i.status != InvoiceStatus::Cancelled).map(|i| i.lines[0].description.clone()).collect()
}

/// A confirmed order of one line, delivered when it holds goods, and its invoice.
fn invoiced_order(db: &mut Database, customer: Id, product: Id, qty: f64, price: f64) -> (Id, Id) {
    let line = json!({"product_id": product, "quantity": qty, "unit_price": price, "tax_rate": 19.0});
    let order = save(db, "admin", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY, "lines": [line]}));
    run(db, "admin", Command::ConfirmSalesOrder { id: order });
    if db.get::<Product>(product).unwrap().kind != ProductKind::Service {
        let warehouse = db.warehouses[0].id;
        save(db, "admin", EntityKind::StockMove, json!({"date": TODAY, "product_id": product, "warehouse_id": warehouse, "quantity": qty}));
        run(db, "admin", Command::DeliverSalesOrder { id: order });
    }
    let invoice = run(db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    (order, invoice)
}

fn cancel_invoice(db: &mut Database, id: Id) -> Outcome {
    run(db, "admin", Command::Cancel { kind: EntityKind::Invoice, id })
}

#[test]
fn a_contract_from_the_end_of_a_month_has_twelve_periods_a_year() {
    for (day, february) in [("29", "2025-02-28"), ("30", "2025-02-28"), ("31", "2025-02-28")] {
        let (mut db, customer, _) = new_company();
        let c = active_contract(&mut db, customer, json!({"start_date": format!("2025-01-{day}")}));
        bill_contracts(&mut db);
        let periods = billed(&db, c);
        assert_eq!(periods.len(), 12, "{periods:?}");
        assert!(periods[1].contains(february), "{periods:?}");
        assert!(periods[2].contains(&format!("2025-03-{day}")), "back on its own day: {periods:?}");
        assert_sound(&db);
    }
    let (mut db, customer, _) = new_company();
    let c = active_contract(&mut db, customer, json!({"start_date": "2025-11-30", "billing": "Quarterly"}));
    bill_contracts(&mut db);
    let periods = billed(&db, c);
    assert_eq!(periods.len(), 4, "{periods:?}");
    assert!(periods[1].ends_with("2026-02-28 – 2026-05-29"), "{periods:?}");
}

#[test]
fn contract_periods_that_began_in_a_closed_month_are_still_billed() {
    let (mut db, customer, _) = new_company();
    let late = active_contract(&mut db, customer, json!({"start_date": "2026-11-15", "term_months": 1}));
    let other = active_contract(&mut db, customer, json!({"start_date": "2026-12-01"}));
    run(&mut db, "admin", Command::CloseBooks { until: "2026-11-30".into() });
    bill_contracts(&mut db);
    assert_eq!(billed(&db, late), vec!["Service · 2026-11-15 – 2026-12-14"]);
    assert_eq!(db.invoices.iter().find(|i| i.contract_id == Some(late)).unwrap().date, "2026-12-01", "the first open day");
    assert_eq!(billed(&db, other).len(), 1);
    assert_sound(&db);
}

#[test]
fn a_contract_without_vat_stays_without_vat() {
    let (mut db, customer, _) = new_company();
    active_contract(&mut db, customer, json!({"start_date": "2026-12-01", "tax_rate": 0.0}));
    bill_contracts(&mut db);
    assert!(util::same_amount(db.invoices.last().unwrap().total(), 100.0));
}

#[test]
fn a_contract_that_renews_itself_counts_as_due_after_its_end() {
    let (mut db, customer, _) = new_company();
    active_contract(&mut db, customer, json!({"start_date": "2025-12-01", "auto_renew": true}));
    run(&mut db, "admin", Command::BillContracts { date: "2026-11-30".into() });
    assert_eq!(db.contract_stats(TODAY).to_bill, 1);
    bill_contracts(&mut db);
    assert_eq!(db.contract_stats(TODAY).to_bill, 0);
}

#[test]
fn cancelling_an_invoice_frees_its_sales_order() {
    let (mut db, customer, _) = new_company();
    for (kind, status) in [("Service", OrderStatus::Confirmed), ("Stockable", OrderStatus::Delivered)] {
        let product = new_product(&mut db, kind, kind, 4.0);
        let (order, invoice) = invoiced_order(&mut db, customer, product, 2.0, 50.0);
        cancel_invoice(&mut db, invoice);
        let o = db.get::<SalesOrder>(order).unwrap();
        assert_eq!((o.status, o.invoice_id), (status, None));
        assert_sound(&db);
        let again = run(&mut db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
        assert!(again != invoice && db.get::<SalesOrder>(order).unwrap().invoice_id == Some(again));
        refused(&mut db, "admin", Command::InvoiceSalesOrder { id: order });
        assert_sound(&db);
    }
}

#[test]
fn cancelling_a_bill_frees_its_purchase_order() {
    let (mut db, _, vendor) = new_company();
    let product = new_product(&mut db, "GOODS", "Stockable", 4.0);
    let line = json!({"product_id": product, "quantity": 10.0, "unit_price": 10.0, "tax_rate": 19.0});
    let po = save(&mut db, "admin", EntityKind::PurchaseOrder, json!({"vendor_id": vendor, "date": TODAY, "lines": [line]}));
    run(&mut db, "admin", Command::OrderPurchase { id: po });
    run(&mut db, "admin", Command::ReceivePurchase { id: po });
    let bill = run(&mut db, "admin", Command::BillPurchase { id: po }).id.unwrap();
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::Bill, id: bill });
    assert_eq!(db.get::<PurchaseOrder>(po).unwrap().status, PoStatus::Received);
    assert_sound(&db);
    run(&mut db, "admin", Command::BillPurchase { id: po });
    assert_eq!(db.balance_of_code("2050", None), 0.0, "goods received are billed");
    assert!(util::same_amount(db.balance_of_code("2000", None), 119.0), "and owed once");
    assert_sound(&db);
}

#[test]
fn cancelling_contract_invoices_makes_their_periods_due_again() {
    let (mut db, customer, _) = new_company();
    // Three periods; the run also ends the contract.
    let c = active_contract(&mut db, customer, json!({"start_date": "2026-09-01", "term_months": 3}));
    bill_contracts(&mut db);
    let periods = billed(&db, c);
    assert_eq!(periods.len(), 3);
    assert_eq!(db.get::<Contract>(c).unwrap().status, ContractStatus::Expired);
    let ids: Vec<Id> = db.invoices.iter().map(|i| i.id).collect();

    // A period in the middle stays billed, and the user is told so.
    let out = cancel_invoice(&mut db, ids[1]);
    assert!(out.message.contains("not billed again automatically"), "{}", out.message);
    assert_eq!(db.get::<Contract>(c).unwrap().billed_until, "2026-11-30");
    // With the last one cancelled too, both are due again.
    cancel_invoice(&mut db, ids[2]);
    assert_eq!(db.get::<Contract>(c).unwrap().billed_until, "2026-09-30");
    assert_sound(&db);
    bill_contracts(&mut db);
    assert_eq!(billed(&db, c), periods);
    assert_eq!(db.get::<Contract>(c).unwrap().status, ContractStatus::Expired);

    // Every invoice cancelled: the contract starts over.
    for i in db.invoices.iter().filter(|i| i.status != InvoiceStatus::Cancelled).map(|i| i.id).collect::<Vec<_>>() {
        cancel_invoice(&mut db, i);
    }
    assert_eq!(db.get::<Contract>(c).unwrap().billed_until, "");
    bill_contracts(&mut db);
    assert_eq!(billed(&db, c), periods);
    assert_sound(&db);
}

/// Units returned one by one are each rounded to cents; together they credit
/// exactly the invoice, whether the rounding runs over it or falls short.
#[test]
fn returns_one_by_one_credit_exactly_the_invoice() {
    for (qty, price) in [(3, 1.5), (3, 1.49), (4, 0.005), (7, 3.335)] {
        let (mut db, customer, _) = new_company();
        let product = new_product(&mut db, "GOODS", "Stockable", 4.0);
        let (_, invoice) = invoiced_order(&mut db, customer, product, qty as f64, price);
        let total = db.get::<Invoice>(invoice).unwrap().total();
        for n in 1..=qty {
            let ret = save(
                &mut db,
                "admin",
                EntityKind::ReturnOrder,
                json!({"customer_id": customer, "invoice_id": invoice, "date": TODAY, "restock": true, "lines": [{"product_id": product, "quantity": 1.0}]}),
            );
            run(&mut db, "admin", Command::ReceiveReturn { id: ret });
            run(&mut db, "admin", Command::CreditReturn { id: ret });
            assert!(db.balance_of_code("4000", None) >= 0.0, "return {n} of {qty} at {price}");
        }
        let credited = money::sum(db.return_orders.iter().map(|r| r.credit_applied + r.customer_credit));
        assert!(util::same_amount(credited, total), "{qty} at {price}: {credited} of {total}");
        for account in ["1100", "2100", "4000"] {
            assert_eq!(db.balance_of_code(account, None), 0.0, "{account} after {qty} at {price}");
        }
        let vat = db.integrity_check(&format!("{TODAY}T10:00:00"));
        assert!(!vat.findings().any(|f| f.message.contains("Output VAT")), "the check uses what was booked");
        assert_sound(&db);
    }
}

#[test]
fn goods_that_never_left_stock_do_not_come_back_into_it() {
    let (mut db, customer, _) = new_company();
    let product = new_product(&mut db, "GOODS", "Stockable", 4.0);
    let line = json!({"product_id": product, "quantity": 5.0, "unit_price": 20.0, "tax_rate": 19.0});
    let record = json!({"customer_id": customer, "date": TODAY, "lines": [line]});
    let invoice = save(&mut db, "admin", EntityKind::Invoice, record.clone());
    run(&mut db, "admin", Command::PostInvoice { id: invoice });
    let mut ret = record;
    ret["invoice_id"] = json!(invoice);
    ret["restock"] = json!(true);
    let ret = save(&mut db, "admin", EntityKind::ReturnOrder, ret);
    run(&mut db, "admin", Command::ReceiveReturn { id: ret });
    assert_eq!((db.on_hand(product, None), db.balance_of_code("5000", None)), (0.0, 0.0));
    run(&mut db, "admin", Command::CreditReturn { id: ret });
    assert_eq!(db.get::<Invoice>(invoice).unwrap().open_amount(), 0.0, "credited all the same");
    assert_sound(&db);
}

#[test]
fn an_order_is_invoiced_at_its_confirmed_prices() {
    let (mut db, customer, _) = new_company();
    let product = new_product(&mut db, "SERVICE", "Service", 4.0);
    let line = json!({"product_id": product, "description": "special price", "quantity": 1.0, "unit_price": 10.0, "tax_rate": 19.0});
    let order = save(&mut db, "admin", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY, "lines": [line]}));
    run(&mut db, "admin", Command::ConfirmSalesOrder { id: order });
    let list = save(&mut db, "admin", EntityKind::PriceList, json!({"name": "Partners", "active": true, "discount_pct": 5.0}));
    let mut c = db.get_value(EntityKind::Customer, customer).unwrap();
    c["price_list_id"] = json!(list);
    save(&mut db, "admin", EntityKind::Customer, c);
    let invoice = run(&mut db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    assert_eq!(db.get::<Invoice>(invoice).unwrap().total(), 11.9, "not the 5 % of the price list");
}

/// Invoices and bills come to more than zero; money owed back is a credit note.
#[test]
fn invoices_and_bills_of_zero_or_less_are_not_posted() {
    let (mut db, customer, vendor) = new_company();
    // A free draft may be kept, but not posted.
    let line = json!({"description": "Work", "quantity": 1.0, "unit_price": 0.0, "tax_rate": 19.0});
    let invoice = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "lines": [line.clone()]}));
    let err = refused(&mut db, "admin", Command::PostInvoice { id: invoice });
    assert!(err.contains("more than zero"), "{err}");
    let bill = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": vendor, "date": TODAY, "lines": [line]}));
    refused(&mut db, "admin", Command::PostBill { id: bill });
    // Below zero is not even saved: money back is a credit note or a refund.
    let line = json!({"description": "Work", "quantity": 1.0, "unit_price": -100.0, "tax_rate": 19.0});
    let invoice = json!({"customer_id": customer, "date": TODAY, "lines": [line.clone()]});
    let err = refused(&mut db, "admin", Command::Save { kind: EntityKind::Invoice, record: invoice });
    assert!(err.contains("credit note"), "{err}");
    let bill = json!({"vendor_id": vendor, "date": TODAY, "lines": [line]});
    refused(&mut db, "admin", Command::Save { kind: EntityKind::Bill, record: bill });
}

#[test]
fn impossible_discounts_and_tax_rates_are_refused() {
    let (mut db, customer, _) = new_company();
    for (discount, tax, ok) in [(150.0, 19.0, false), (-5.0, 19.0, false), (0.0, -19.0, false), (100.0, 0.0, true)] {
        let line = json!({"description": "Work", "quantity": 1.0, "unit_price": 100.0, "discount_pct": discount, "tax_rate": tax});
        let cmd = Command::Save { kind: EntityKind::Invoice, record: json!({"customer_id": customer, "date": TODAY, "lines": [line]}) };
        if ok {
            run(&mut db, "admin", cmd);
        } else {
            refused(&mut db, "admin", cmd);
        }
    }
}

#[test]
fn reversing_an_entry_clears_its_cost_center() {
    let (mut db, ..) = new_company();
    let center = save(&mut db, "admin", EntityKind::CostCenter, json!({"code": "C1", "name": "Workshop"}));
    let (rent, bank) = (db.acct("6100").unwrap(), db.acct("1000").unwrap());
    let lines = json!([{"account_id": rent, "debit": 100.0, "cost_center_id": center}, {"account_id": bank, "credit": 100.0}]);
    let entry = save(&mut db, "admin", EntityKind::JournalEntry, json!({"date": TODAY, "lines": lines}));
    run(&mut db, "admin", Command::PostJournal { id: entry });
    let budget = save(&mut db, "admin", EntityKind::Budget, json!({"year": "2026", "account_id": rent, "cost_center_id": center, "amount": 1000.0}));
    let actual = |db: &Database| db.budget_actual(db.get::<Budget>(budget).unwrap());
    assert_eq!(actual(&db), 100.0);
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::JournalEntry, id: entry });
    assert_eq!(actual(&db), 0.0);
    assert_sound(&db);
}

/// Cancelled documents count in the period they were posted in and come off in
/// the period of their reversal, and credit notes reduce sales: as in the ledger.
#[test]
fn sales_and_vat_reports_agree_with_the_ledger() {
    let (mut db, customer, vendor) = new_company();
    let line = json!({"description": "Work", "quantity": 1.0, "unit_price": 100.0, "tax_rate": 19.0});
    let (november, december) = (("2026-11-01", "2026-11-30"), ("2026-12-01", "2026-12-31"));
    let bill = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": vendor, "date": "2026-11-10", "lines": [line.clone()]}));
    let invoice = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": "2026-11-10", "lines": [line.clone()]}));
    run(&mut db, "admin", Command::PostBill { id: bill });
    run(&mut db, "admin", Command::PostInvoice { id: invoice });
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::Bill, id: bill });
    cancel_invoice(&mut db, invoice);
    // A draft that is cancelled was never in the books.
    let draft = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": vendor, "date": "2026-11-10", "lines": [line.clone()]}));
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::Bill, id: draft });
    for ((from, to), sign) in [(november, 1.0), (december, -1.0)] {
        let v = db.vat_return(from, to);
        assert_eq!((v.purchases_net, v.input_vat, v.sales_net), (100.0 * sign, 19.0 * sign, 100.0 * sign), "{from}");
        assert_eq!(db.sales_by_customer(from, to), vec![("Customer".to_string(), 100.0 * sign)], "{from}");
    }

    // An invoice and its credit note in the same month.
    let invoice = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "lines": [line.clone()]}));
    run(&mut db, "admin", Command::PostInvoice { id: invoice });
    let ret = save(&mut db, "admin", EntityKind::ReturnOrder, json!({"customer_id": customer, "invoice_id": invoice, "date": TODAY, "lines": [line]}));
    run(&mut db, "admin", Command::CreditReturn { id: ret });
    assert_eq!(db.sales_by_customer(december.0, december.1), vec![("Customer".to_string(), -100.0)]);
    assert!(db.sales_by_customer(november.0, december.1).is_empty(), "nothing is left over both months");
    assert_sound(&db);
}

/// Paying the VAT of last month, or settling input against output VAT, is no
/// sale or purchase: the next return does not shrink because of it.
#[test]
fn paying_vat_leaves_the_next_return_alone() {
    let (mut db, customer, vendor) = new_company();
    let line = json!({"description": "Work", "quantity": 1.0, "unit_price": 100.0, "tax_rate": 19.0});
    let bill = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": vendor, "date": "2026-11-10", "lines": [line.clone()]}));
    let invoice = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": "2026-11-10", "lines": [line.clone()]}));
    run(&mut db, "admin", Command::PostBill { id: bill });
    run(&mut db, "admin", Command::PostInvoice { id: invoice });
    let (output, input) = (db.acct("2100").unwrap(), db.acct("1400").unwrap());
    // December: input VAT set off against output VAT, the rest paid from the bank.
    let je = save(&mut db, "admin", EntityKind::JournalEntry, json!({"date": "2026-12-05", "lines": [{"account_id": output, "debit": 19.0}, {"account_id": input, "credit": 19.0}]}));
    run(&mut db, "admin", Command::PostJournal { id: je });
    let paid = save(&mut db, "admin", EntityKind::BankTransaction, json!({"date": "2026-12-10", "description": "Tax office", "amount": -1.0}));
    run(&mut db, "admin", Command::BookBank { id: paid, account_id: output });
    let sale = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": "2026-12-11", "lines": [line]}));
    run(&mut db, "admin", Command::PostInvoice { id: sale });
    let v = db.vat_return("2026-12-01", "2026-12-31");
    assert_eq!((v.output_vat, v.input_vat, v.payable), (19.0, 0.0, 19.0));
    let v = db.vat_return("2026-11-01", "2026-11-30");
    assert_eq!((v.output_vat, v.input_vat, v.payable), (19.0, 19.0, 0.0));
    assert_sound(&db);
}

// ── permissions, deletes and imports ────────────────────────────────────────

fn user(db: &Database, role: Role) -> &User {
    db.users.iter().find(|u| u.role == role).unwrap_or_else(|| panic!("no {role} in the demo data"))
}

fn json_of<T: serde::Serialize>(r: &T) -> Value {
    serde_json::to_value(r).unwrap()
}

/// An open opportunity with something to quote.
fn new_deal(db: &mut Database) -> Id {
    let customer = db.customers[0].id;
    let line = json!({"description": "Lamp", "quantity": 1.0, "unit_price": 100.0});
    save(db, "admin", EntityKind::Opportunity, json!({"name": "New deal", "customer_id": customer, "close_date": "2027-02-01", "lines": [line]}))
}

#[test]
fn every_delete_is_refused_or_leaves_data_that_can_be_restored() {
    let db = demo();
    let (mut deleted, mut refused) = (0, 0);
    for (kind, id, _) in db.record_rows().unwrap() {
        let mut after = db.clone();
        let cmd = Command::Delete { kind, id };
        match after.execute(Envelope { user: "admin".into(), now: format!("{TODAY}T10:00:00"), cmd }) {
            Ok(_) => {
                deleted += 1;
                after.validate_changes(&Database::default()).unwrap_or_else(|e| panic!("after deleting {kind} #{id}: {e}"));
            }
            Err(e) => {
                refused += 1;
                assert!(e.contains("deleted") || e.contains("must remain"), "{kind} #{id}: {e}");
            }
        }
    }
    assert!(deleted > 50 && refused > 50, "{deleted} deleted, {refused} refused");
}

#[test]
fn a_record_in_use_is_kept_and_the_error_names_what_uses_it() {
    let mut db = demo();
    let o = db.sales_orders.iter().find(|o| o.customer_id.is_some()).unwrap().clone();
    let e = refused(&mut db, "admin", Command::Delete { kind: EntityKind::Customer, id: o.customer_id.unwrap() });
    assert!(e.contains("cannot be deleted because it is used by") && e.contains("sales order"), "{e}");
    let center = db.cost_centers[0].id;
    let e = refused(&mut db, "admin", Command::Delete { kind: EntityKind::CostCenter, id: center });
    assert!(e.contains("is used by"), "{e}");
    let boss = db.employees.iter().find_map(|x| x.manager_id).unwrap();
    let e = refused(&mut db, "admin", Command::Delete { kind: EntityKind::Employee, id: boss });
    assert!(e.contains("Terminated"), "{e}");

    // Accounts JERP posts to stay, others may go.
    let account = |db: &Database, code: &str| db.accounts.iter().find(|a| a.code == code).unwrap().id;
    let other = save(&mut db, "admin", EntityKind::Account, json!({"code": "6999", "name": "Gifts", "kind": "Expense"}));
    run(&mut db, "admin", Command::Delete { kind: EntityKind::Account, id: other });
    let mut empty = Database::fresh(TODAY);
    let bank = account(&empty, "1000");
    let e = refused(&mut empty, "admin", Command::Delete { kind: EntityKind::Account, id: bank });
    assert!(e.contains("JERP posts to it"), "{e}");

    // A deleted quote leaves its opportunity free for a new one.
    let opp = new_deal(&mut db);
    let quote = run(&mut db, "admin", Command::QuoteOpportunity { id: opp }).id.unwrap();
    run(&mut db, "admin", Command::Delete { kind: EntityKind::SalesOrder, id: quote });
    assert_eq!(db.get::<Opportunity>(opp).unwrap().quote_id, None);
    run(&mut db, "admin", Command::Delete { kind: EntityKind::Opportunity, id: opp });
}

#[test]
fn an_administrator_who_can_sign_in_always_remains() {
    let mut db = demo();
    let admin = user(&db, Role::Admin).clone();
    for (field, value) in [("active", json!(false)), ("role", json!("Manager"))] {
        let mut u = json_of(&admin);
        u[field] = value;
        let e = refused(&mut db, "admin", Command::Save { kind: EntityKind::User, record: u });
        assert!(e.contains("administrator"), "{e}");
    }
    // A second administrator counts once they have a password.
    let second = save(&mut db, "admin", EntityKind::User, json!({"username": "second", "role": "Admin", "active": true}));
    let mut off = json_of(&admin);
    off["active"] = json!(false);
    refused(&mut db, "admin", Command::Save { kind: EntityKind::User, record: off.clone() });
    run(&mut db, "admin", Command::SetPassword { user_id: second, password: "long enough".into() });
    run(&mut db, "admin", Command::Save { kind: EntityKind::User, record: off });

    // A backup without one is refused too.
    let mut backup = demo();
    for u in backup.users.iter_mut().filter(|u| u.role == Role::Admin) {
        u.active = false;
    }
    let confirm = db.settings.company_name.clone();
    refused(&mut db, "second", Command::Import { data: Box::new(backup), confirm });
}

#[test]
fn comments_are_changed_by_their_author_only_and_on_records_they_can_see() {
    let mut db = demo();
    let task = db.tasks[0].id;
    let on = |kind: &str, id: Id| json!({"record_kind": kind, "record_id": id, "body": "Done"});
    let id = save(&mut db, "paul", EntityKind::Comment, on("Task", task));
    let mut c = json_of(db.get::<Comment>(id).unwrap());
    c["body"] = json!("Never said that");
    let e = refused(&mut db, "hannah", Command::Save { kind: EntityKind::Comment, record: c.clone() });
    assert!(e.contains("your own comments"), "{e}");
    run(&mut db, "paul", Command::Save { kind: EntityKind::Comment, record: c.clone() });
    run(&mut db, "admin", Command::Save { kind: EntityKind::Comment, record: c });

    for (kind, id) in [("Candidate", db.candidates[0].id), ("Review", db.reviews[0].id), ("Invoice", db.invoices[0].id)] {
        let e = refused(&mut db, "paul", Command::Save { kind: EntityKind::Comment, record: on(kind, id) });
        assert!(e.contains("cannot see"), "{e}");
    }
    let e = refused(&mut db, "paul", Command::Save { kind: EntityKind::Comment, record: on("Task", 999_999) });
    assert!(e.contains("no longer exists"), "{e}");
}

#[test]
fn employees_enter_time_off_expenses_and_requests_for_themselves_only() {
    let mut db = demo();
    let paul = user(&db, Role::Employee).clone();
    let me = paul.employee_id.unwrap();
    // A colleague in hannah's team, so that she, their manager, may enter for them.
    let hannah = db.user_by_name("hannah").unwrap().employee_id;
    let other = db.team_of(hannah).into_iter().find(|e| *e != me).unwrap();
    let leave = |who: Id| json!({"employee_id": who, "start_date": "2027-03-01", "end_date": "2027-03-02"});
    let claim = |who: Id| json!({"employee_id": who, "date": TODAY, "amount": 20.0});
    for (kind, mine, theirs) in [(EntityKind::LeaveRequest, leave(me), leave(other)), (EntityKind::ExpenseClaim, claim(me), claim(other))] {
        let id = save(&mut db, "paul", kind, mine.clone());
        refused(&mut db, "paul", Command::Save { kind, record: theirs.clone() });
        let mut given_away = mine;
        given_away["id"] = json!(id);
        given_away["employee_id"] = json!(other);
        refused(&mut db, "paul", Command::Save { kind, record: given_away });
        let foreign = save(&mut db, "hannah", kind, theirs.clone());
        let mut taken = theirs;
        taken["id"] = json!(foreign);
        taken["employee_id"] = json!(me);
        refused(&mut db, "paul", Command::Save { kind, record: taken });
        refused(&mut db, "paul", Command::Delete { kind, id: foreign });
        run(&mut db, "paul", Command::Delete { kind, id });
    }

    let kind = EntityKind::Requisition;
    let request = json!({"date": TODAY, "lines": [{"description": "Cable", "quantity": 1.0, "unit_price": 5.0}]});
    let mine = save(&mut db, "paul", kind, request.clone());
    assert_eq!(db.get::<Requisition>(mine).unwrap().requested_by, Some(paul.id));
    let mut in_a_name = request.clone();
    in_a_name["requested_by"] = json!(user(&db, Role::Admin).id);
    refused(&mut db, "paul", Command::Save { kind, record: in_a_name });
    for cmd in [
        Command::SubmitRequisition { id: mine },
        Command::Cancel { kind, id: mine },
        Command::Delete { kind, id: mine },
        Command::Save { kind, record: json_of(db.get::<Requisition>(mine).unwrap()) },
    ] {
        refused(&mut db, "lea", cmd);
    }
    run(&mut db, "paul", Command::SubmitRequisition { id: mine });
    run(&mut db, "hannah", Command::Cancel { kind, id: mine });
}

#[test]
fn each_role_gets_only_the_finance_and_people_data_it_needs() {
    let mut db = demo();
    for e in db.employees.iter_mut() {
        e.birth_date = "1990-01-01".into();
        e.notes = "private".into();
    }
    for l in db.leave_requests.iter_mut() {
        l.reason = "private".into();
    }
    let project = db.projects[0].id;
    db.invoices[0].project_id = Some(project);
    let view = |role| db.view_for(Some(user(&db, role)));

    let paul = user(&db, Role::Employee).employee_id;
    let v = view(Role::Employee);
    assert!(v.bills.is_empty() && v.payments.is_empty() && v.assets.is_empty() && v.reviews.is_empty());
    assert!(!v.invoices.is_empty() && v.invoices.iter().all(|i| i.project_id.is_some()), "only what projects were billed");
    for e in &v.employees {
        assert_eq!(Some(e.id) == paul, !e.birth_date.is_empty() && !e.address.is_empty() && !e.notes.is_empty(), "{}", e.full_name());
    }
    assert!(v.leave_requests.iter().all(|l| (l.employee_id == paul) != l.reason.is_empty()));

    let v = view(Role::Sales);
    assert_eq!(v.invoices.len(), db.invoices.len(), "customer balances need every invoice");
    assert!(v.bills.is_empty() && v.payments.is_empty() && v.reviews.is_empty());
    let v = view(Role::Warehouse);
    assert_eq!((v.invoices.len(), v.bills.len(), v.assets.len()), (0, db.bills.len(), db.assets.len()));
    let v = view(Role::Recruiter);
    assert!(v.invoices.is_empty() && v.bills.is_empty() && v.assets.is_empty() && v.reviews.is_empty());
    let v = view(Role::Accountant);
    assert_eq!((v.invoices.len(), v.payments.len(), v.assets.len()), (db.invoices.len(), db.payments.len(), db.assets.len()));
    assert!(v.employees.iter().any(|e| e.salary > 0.0), "payroll needs salaries");
    let v = view(Role::Hr);
    assert_eq!(v.reviews, db.reviews);
    assert_eq!(v.employees, db.employees);
    assert!(v.invoices.is_empty() && v.payments.is_empty());
}

#[test]
fn the_careers_page_gets_no_internal_data() {
    let db = demo();
    let v = db.view_for(None);
    assert!(!v.jobs.is_empty());
    for j in &v.jobs {
        let full = db.get::<Job>(j.id).unwrap();
        assert_eq!((&j.title, &j.description, j.questions.len()), (&full.title, &full.description, full.questions.len()));
        assert!(j.hiring_manager_id.is_none() && j.recruiter_id.is_none() && j.scorecard.is_empty());
        assert!(j.questions.iter().all(|q| q.must_be.is_empty()));
        assert!(!v.title_of(EntityKind::Department, j.department_id.unwrap()).is_empty());
    }
    assert!(v.departments.iter().all(|d| d.manager_id.is_none() && d.cost_center_id.is_none() && d.description.is_empty()));
    let (shown, all) = (&v.settings, &db.settings);
    assert_eq!((&shown.company_name, &shown.currency, &shown.careers_intro), (&all.company_name, &all.currency, &all.careers_intro));
    let text = serde_json::to_string(&v).unwrap();
    for internal in [&all.invoice_footer, &all.tax_id, &all.address, &all.phone] {
        assert!(internal.is_empty() || !text.contains(internal.as_str()), "{internal}");
    }
}

#[test]
fn the_company_look_is_checked_and_shown_signed_out() {
    let mut db = demo();
    let png = jerp_core::files::base64_encode(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13]);
    // A picture that can carry a script is refused, and nothing changes.
    let mut s = db.settings.clone();
    s.branding.logo = format!("data:image/svg+xml;base64,{}", jerp_core::files::base64_encode(b"<svg onload='x()'/>"));
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings: s.clone() });
    assert!(e.contains("PNG, JPEG or WebP"), "{e}");
    s.branding.logo = String::new();
    s.branding.color = "red".into();
    refused(&mut db, "admin", Command::UpdateSettings { settings: s.clone() });
    // Only administrators change the look.
    s.branding.color = "#0d9488".into();
    s.branding.logo = format!("data:image/png;base64,{png}");
    s.branding.careers.about = "We make lamps.".into();
    s.branding.document.paper = jerp_core::branding::Paper::Letter;
    refused(&mut db, "emma", Command::UpdateSettings { settings: s.clone() });
    run(&mut db, "admin", Command::UpdateSettings { settings: s.clone() });
    assert_eq!(db.settings.branding, s.branding);
    // The sign-in and careers pages show it without signing in.
    let v = db.view_for(None);
    assert_eq!(v.settings.branding, s.branding);
}

#[test]
fn the_audit_log_never_names_a_candidate() {
    let mut db = demo();
    let before = db.audit_log.last().map_or(0, |a| a.id);
    let job = db.jobs.iter().find(|j| j.status == JobStatus::Published && j.questions.is_empty()).map(|j| j.id);
    let job = job.unwrap_or_else(|| save(&mut db, "admin", EntityKind::Job, json!({"title": "Tester", "status": "Published"})));
    let apply = |db: &mut Database, n: usize| {
        let cmd = Command::Apply {
            job_id: job,
            first_name: "Zebulon".into(),
            last_name: "Quimby".into(),
            email: format!("zebulon{n}@quimby.example"),
            phone: String::new(),
            linkedin: String::new(),
            notes: String::new(),
            cover_letter: String::new(),
            answers: Vec::new(),
            consent: true,
            documents: vec![cv(&format!("Zebulon_Quimby_CV_{n}.pdf"))],
            expected_salary: 0.0,
            notice_period: String::new(),
            available_from: String::new(),
        };
        run(db, "", cmd).id.unwrap()
    };
    let (a, b, c) = (apply(&mut db, 1), apply(&mut db, 2), apply(&mut db, 3));
    let kind = EntityKind::Candidate;
    run(&mut db, "admin", Command::SetStage { kind, id: a, stage: "Interview".into() });
    run(&mut db, "admin", Command::EmailCandidate { id: a, subject: "Dear Zebulon Quimby".into(), body: "Hello".into() });
    let comment = db.comments.last().unwrap().id;
    run(&mut db, "admin", Command::Delete { kind: EntityKind::Comment, id: comment });
    let offer = save(&mut db, "admin", EntityKind::Offer, json!({"candidate_id": a, "salary": 50_000.0}));
    for cmd in [Command::SubmitOffer { id: offer }, Command::DecideOffer { id: offer, approve: true }, Command::SendOffer { id: offer }] {
        run(&mut db, if matches!(cmd, Command::DecideOffer { .. }) { "hannah" } else { "admin" }, cmd);
    }
    run(&mut db, "admin", Command::RejectCandidate { id: a, reason: "Withdrew".into() });
    run(&mut db, "admin", Command::AnonymizeCandidate { id: a });
    run(&mut db, "admin", Command::Delete { kind, id: b });
    accept_offer(&mut db, c);
    run(&mut db, "admin", Command::HireCandidate { id: c });
    for entry in db.audit_log.iter().filter(|e| e.id > before) {
        let text = format!("{} {}", entry.action, entry.details);
        assert!(!text.contains("Zebulon") && !text.contains("Quimby"), "{text}");
    }
}

#[test]
fn a_hired_candidate_stays_hired_and_a_lost_deal_ends_its_quotes_from_the_form_too() {
    let mut db = demo();
    let hired = db.candidates.iter().find(|c| c.employee_id.is_some()).unwrap().clone();
    let mut c = json_of(&hired);
    c["stage"] = json!("Rejected");
    run(&mut db, "admin", Command::Save { kind: EntityKind::Candidate, record: c });
    assert_eq!(db.get::<Candidate>(hired.id).unwrap().stage, Stage::Hired);

    let opp = new_deal(&mut db);
    let quote = run(&mut db, "admin", Command::QuoteOpportunity { id: opp }).id.unwrap();
    let mut o = json_of(db.get::<Opportunity>(opp).unwrap());
    o["stage"] = json!("ClosedLost");
    o["lost_reason"] = json!("Price");
    run(&mut db, "admin", Command::Save { kind: EntityKind::Opportunity, record: o });
    assert_eq!(db.get::<SalesOrder>(quote).unwrap().status, OrderStatus::Cancelled);
}

#[test]
fn settings_and_retention_stay_within_bounds() {
    let mut db = demo();
    let good = db.settings.clone();
    let bad: [fn(&mut Settings); 7] = [
        |s| s.currency = "€".into(),
        |s| s.currency = "E1R".into(),
        |s| s.default_tax_rate = 500.0,
        |s| s.income_tax_rate = -3.0,
        |s| s.social_security_rate = f64::NAN,
        |s| s.candidate_retention_months = u32::MAX,
        |s| s.company_name = " ".into(),
    ];
    for change in bad {
        let mut settings = good.clone();
        change(&mut settings);
        refused(&mut db, "admin", Command::UpdateSettings { settings });
    }
    run(&mut db, "admin", Command::UpdateSettings { settings: Settings { currency: " usd ".into(), ..good } });
    assert_eq!(db.settings.currency, "USD");
    // A huge number of months once counted backwards and matched everybody.
    for months in [u32::MAX, 1 << 31, 1201] {
        refused(&mut db, "admin", Command::PurgeCandidates { months });
        assert!(db.candidates_to_purge(TODAY, months).is_empty());
    }
}

#[test]
fn records_that_share_an_id_are_refused_and_new_ones_get_their_own() {
    let db = demo();
    let mut data = json_of(&db);
    let twin = data["customers"][0].clone();
    data["customers"].as_array_mut().unwrap().push(twin);
    let e = Database::from_value(data).expect_err("two customers with one id");
    assert!(e.contains("more than one customer has the number"), "{e}");
    let mut twice = db.clone();
    let again = twice.customers[0].clone();
    twice.customers.push(again);
    refused(&mut demo(), "admin", Command::Import { data: Box::new(twice), confirm: String::new() });

    // Out of order and without the counters: still no id is given out twice.
    let mut data = json_of(&db);
    data["customers"].as_array_mut().unwrap().reverse();
    data["next_ids"] = json!({});
    let mut mixed = Database::from_value(data).unwrap();
    assert_eq!(mixed.customers, db.customers);
    let highest = db.customers.iter().map(|c| c.id).max().unwrap();
    assert_eq!(save(&mut mixed, "admin", EntityKind::Customer, json!({"name": "New"})), highest + 1);
}

#[test]
fn references_named_after_a_role_must_exist_too() {
    let mut db = demo();
    let mut c = json_of(&db.customers[0]);
    c["owner_id"] = json!(999_999);
    let e = refused(&mut db, "admin", Command::Save { kind: EntityKind::Customer, record: c });
    assert!(e.contains("does not exist"), "{e}");
    let mut e = json_of(&db.employees[1]);
    e["manager_id"] = json!(999_999);
    refused(&mut db, "admin", Command::Save { kind: EntityKind::Employee, record: e });
    let mut r = json_of(&db.candidates[0]);
    r["referred_by"] = json!(999_999);
    refused(&mut db, "admin", Command::Save { kind: EntityKind::Candidate, record: r });
}

/// A quotation of `net` (a service at 19 % VAT) for a customer.
fn quote(db: &mut Database, customer: Id, net: f64) -> Id {
    let lines = json!([{"description": "Work", "quantity": 1.0, "unit_price": net, "tax_rate": 19.0}]);
    save(db, "lukas", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY, "lines": lines}))
}

#[test]
fn a_won_deal_is_worth_its_confirmed_orders() {
    let mut db = demo();
    let customer = db.customers[0].id;
    let before = db.crm_stats(TODAY).won_ytd;
    let opp = save(&mut db, "lukas", EntityKind::Opportunity, json!({"name": "Big plans", "customer_id": customer, "amount": 145_000.0, "close_date": TODAY}));
    let order = run(&mut db, "lukas", Command::QuoteOpportunity { id: opp }).id.unwrap();
    // Negotiated down to 1,000.
    let lines = json!([{"description": "Work", "quantity": 1.0, "unit_price": 1000.0, "tax_rate": 19.0}]);
    let cmd = edited(&db, EntityKind::SalesOrder, order, "lines", lines);
    run(&mut db, "lukas", cmd);
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: order });

    let o = db.get::<Opportunity>(opp).unwrap().clone();
    assert_eq!((o.stage, o.amount, o.won_amount, o.value()), (OppStage::ClosedWon, 145_000.0, Some(1000.0), 1000.0));
    assert_eq!(util::round2(db.crm_stats(TODAY).won_ytd - before), 1000.0);

    // Nobody types another value in, and editing the deal keeps it.
    let cmd = edited(&db, EntityKind::Opportunity, opp, "won_amount", json!(9.0));
    run(&mut db, "lukas", cmd);
    assert_eq!(db.get::<Opportunity>(opp).unwrap().won_amount, Some(1000.0));

    // The order is cancelled: nothing is left of it.
    let out = run(&mut db, "lukas", Command::Cancel { kind: EntityKind::SalesOrder, id: order });
    assert!(out.message.contains("still marked as won"), "{}", out.message);
    assert_eq!(util::round2(db.crm_stats(TODAY).won_ytd - before), 0.0);

    // Won by hand, without an order in JERP: the estimate counts.
    for stage in ["Negotiation", "ClosedWon"] {
        run(&mut db, "lukas", Command::SetStage { kind: EntityKind::Opportunity, id: opp, stage: stage.into() });
    }
    assert_eq!(db.get::<Opportunity>(opp).unwrap().value(), 145_000.0);
    assert_sound(&db);
}

#[test]
fn orders_over_the_credit_limit_follow_the_company_rule() {
    let mut db = demo();
    let customer = save(&mut db, "emma", EntityKind::Customer, json!({"name": "Small Credit Ltd", "credit_limit": 2000.0}));
    // Warn (the default): within the limit nothing is said, above it is.
    let first = quote(&mut db, customer, 1000.0);
    assert_eq!(db.credit_note(first), None);
    let out = run(&mut db, "lukas", Command::ConfirmSalesOrder { id: first });
    assert!(!out.message.contains("credit limit"), "{}", out.message);
    assert_eq!(db.credit_used(customer), 1190.0);
    let second = quote(&mut db, customer, 1000.0);
    assert!(db.credit_note(second).unwrap().contains("2380.00"));

    change_settings(&mut db, |s| s.credit_rule = CreditRule::Block);
    let err = refused(&mut db, "admin", Command::ConfirmSalesOrder { id: second });
    assert!(err.contains("over the credit limit"), "{err}");

    change_settings(&mut db, |s| s.credit_rule = CreditRule::Approve);
    refused(&mut db, "lukas", Command::ConfirmSalesOrder { id: second });
    let out = run(&mut db, "emma", Command::ConfirmSalesOrder { id: second });
    assert!(out.message.contains("over the credit limit"), "{}", out.message);

    // Invoicing moves the amount from the order to the invoice; paying frees it.
    let invoice = run(&mut db, "emma", Command::InvoiceSalesOrder { id: first }).id.unwrap();
    assert_eq!(db.credit_used(customer), 2380.0);
    run(&mut db, "emma", pay(PaymentDirection::Incoming, invoice, 1190.0));
    assert_eq!(db.credit_used(customer), 1190.0);

    // Sales cannot raise the limit, but can edit the customer.
    let cmd = edited(&db, EntityKind::Customer, customer, "credit_limit", json!(1_000_000.0));
    refused(&mut db, "lukas", cmd);
    let cmd = edited(&db, EntityKind::Customer, customer, "phone", json!("+49 30 1"));
    run(&mut db, "lukas", cmd);
    assert_sound(&db);
}

#[test]
fn a_provider_calculates_the_payroll_of_any_country() {
    let mut db = demo();
    let period = || "2026-12".to_string();
    db.payslips.retain(|p| p.period != "2026-12");
    let import = |csv: &str| Command::ImportPayroll { period: "2026-12".into(), csv: csv.into(), partial: true };
    let staff: Vec<Employee> = db.payroll_inputs("2026-12").unwrap().into_iter().map(|p| p.employee).collect();
    let (a, b) = (staff[0].clone(), staff[1].clone());
    // German headers and amounts, employer contributions, something withheld.
    let csv = format!(
        "Personalnummer;Name;Gesamtbrutto (EUR);Lohnsteuer;SV-Anteil AN;Sonstige Abzüge;Netto;SV-Anteil AG\n{};A;5.000,00;900,50;1.000,00;99,50;3.000,00;1.050,25\n{};B;4.000,00;-50,00;800,00;0;3.250,00;840,00\nSumme;;9.000,00;850,50;1.800,00;99,50;6.250,00;1.890,25\n",
        a.employee_no, b.employee_no
    );
    refused(&mut db, "felix", import(&csv)); // JERP calculates the payroll
    change_settings(&mut db, |s| s.payroll_by_provider = true);
    refused(&mut db, "felix", Command::RunPayroll { period: period() });

    let file = db.read_payroll("2026-12", &csv).unwrap();
    assert_eq!(file.lines.len(), 2);
    // Somebody is missing: booked only when that is confirmed.
    let why = refused(&mut db, "felix", Command::ImportPayroll { period: "2026-12".into(), csv: csv.clone(), partial: false });
    assert!(why.contains(&staff[2].full_name()), "{why}");
    assert!(file.notes.iter().any(|n| n.starts_with("Not in the file") && n.contains(&staff[2].full_name())), "{:?}", file.notes);
    let before = |db: &Database, code: &str| db.balance_of_code(code, None);
    let codes = ["6000", "6050", "2200", "2210", "2220", "2300"];
    let start = codes.map(|c| before(&db, c));
    run(&mut db, "felix", import(&csv));
    let change: Vec<f64> = codes.iter().zip(start).map(|(c, s)| util::round2((before(&db, c) - s).abs())).collect();
    assert_eq!(change, [9000.0, 1890.25, 850.5, 3690.25, 99.5, 6250.0]);
    assert_sound(&db);

    refused(&mut db, "felix", import(&csv)); // once per month
    refused(&mut db, "felix", Command::PayPayroll { period: period() }); // by someone else
    run(&mut db, "emma", Command::PayPayroll { period: period() });
    assert_sound(&db);
}

#[test]
fn an_unclear_payroll_file_is_refused() {
    let db = demo();
    let no = db.payroll_inputs("2026-12").unwrap()[0].employee.employee_no.clone();
    let read = |csv: String| db.read_payroll("2026-12", &csv);
    for (csv, why) in [
        ("".to_string(), "Choose the provider's file"),
        (format!("Employee no,Net\n{no},100\n"), "Missing: Gross"),
        ("Employee no,Gross,Net\nNOBODY,100,100\n".into(), "no employee has the number"),
        ("Employee no,Gross,Net\n,100,100\n".into(), "no employee number"),
        (format!("Employee no,Gross,Net\n{no},100,100\n{no},100,100\n"), "listed twice"),
        (format!("Employee no,Gross,Net\n{no},abc,100\n"), "not an amount"),
        (format!("Employee no,Gross,Income tax,Net\n{no},100,10,95\n"), "is not the net pay"),
        (format!("Employee no,Gross,Other deductions,Net\n{no},100,10,80\n"), "is not the net pay"),
        (format!("Employee no,Gross,Brutto,Net\n{no},100,100,100\n"), "Two columns"),
    ] {
        let err = read(csv.clone()).unwrap_err();
        assert!(err.contains(why), "{csv:?}: {err}");
    }
    // Deductions written as negative amounts, and a rest without a column.
    let file = read(format!("Employee no\tGross\tIncome tax\tNet\n{no}\t100\t-10\t85\n")).unwrap();
    assert_eq!((file.lines[0].income_tax, file.lines[0].other_deductions), (10.0, 5.0));
    assert!(file.notes.iter().any(|n| n.contains("other deductions")));
}

// ── payroll by the rules of a country ───────────────────────────────────────

/// A company with one employee, paid by a template's rules.
fn country_payroll(template: &str, year: &str, salary: f64) -> (Database, Id) {
    let mut db = Database::fresh(TODAY);
    let rules = jerp_core::payroll_templates().into_iter().find(|r| r.name.starts_with(template) && r.valid_from.starts_with(year)).unwrap();
    let record = serde_json::to_value(PayrollRules { is_default: true, ..rules }).unwrap();
    run(&mut db, "admin", Command::Save { kind: EntityKind::PayrollRules, record });
    let record = json!({"first_name": "Ada", "last_name": "Stone", "salary": salary, "hire_date": "2025-01-01", "iban": "DE89 3704 0044 0532 0130 00"});
    let e = run(&mut db, "admin", Command::Save { kind: EntityKind::Employee, record }).id.unwrap();
    (db, e)
}

fn pay_month(db: &mut Database, period: &str) -> Payslip {
    run(db, "admin", Command::RunPayroll { period: period.into() });
    db.payslips.iter().find(|p| p.period == period).unwrap().clone()
}

fn pay_item(employee: Id, kind: PayItemKind, amount: f64, percent: f64, monthly: bool, start: &str) -> Command {
    let record = json!({"employee_id": employee, "name": format!("{kind:?}"), "kind": kind, "amount": amount, "percent": percent, "monthly": monthly, "start_date": start});
    Command::Save { kind: EntityKind::PayItem, record }
}

#[test]
fn british_payroll_withholds_on_the_year_so_far() {
    let (mut db, e) = country_payroll("United Kingdom", "2026", 60_000.0);
    let april = pay_month(&mut db, "2026-04");
    // 3,952.50 taxable: 3,141.67 at 20 % and 810.83 at 40 %.
    assert_eq!((april.gross, april.income_tax), (5_000.0, 952.67));
    assert_eq!((april.social_security, april.employer_contributions), (267.5, 687.45));
    assert!(april.rules.starts_with("United Kingdom"));
    assert_eq!(april.details.iter().filter(|l| l.name == "National Insurance").count(), 1, "one line per name: {:?}", april.details);

    // A month without pay: part of April's tax is paid back.
    let leave = json!({"employee_id": e, "kind": "Unpaid", "start_date": "2026-05-01", "end_date": "2026-05-31"});
    let leave = run(&mut db, "admin", Command::Save { kind: EntityKind::LeaveRequest, record: leave }).id.unwrap();
    change_settings(&mut db, |s| s.allow_self_approval = true);
    if db.get::<LeaveRequest>(leave).unwrap().status != Approval::Approved {
        run(&mut db, "admin", Command::DecideLeave { id: leave, approve: true });
    }
    let may = pay_month(&mut db, "2026-05");
    assert_eq!((may.gross, may.income_tax, may.net), (0.0, -371.67, 371.67));
    assert_sound(&db);

    // A tax code of 1100L takes 1,570 off the allowance.
    let cmd = edited(&db, EntityKind::Employee, e, "extra_allowance", json!(-1_570.0));
    run(&mut db, "admin", cmd);
    let june = pay_month(&mut db, "2026-06");
    // 10,000 − 2,750 = 7,250 so far at 20 % is 1,450; 581.00 was withheld.
    assert_eq!(june.income_tax, 869.0);
    assert_sound(&db);
}

#[test]
fn american_contributions_stop_at_the_wage_base() {
    let (mut db, _) = country_payroll("United States (single)", "2026", 300_000.0);
    let slips: Vec<Payslip> = (1..=12).map(|m| pay_month(&mut db, &format!("2026-{m:02}"))).collect();
    let line = |p: &Payslip, name: &str| p.details.iter().find(|l| l.name == name).map_or(0.0, |l| l.amount);
    let year = |name: &str| money::sum(slips.iter().map(|p| line(p, name)));
    assert_eq!(year("Social Security"), 11_439.0, "6.2 % of 184,500");
    assert_eq!(line(&slips[8], "Social Security"), 0.0);
    assert_eq!(year("Medicare"), 4_350.0);
    assert_eq!(year("Additional Medicare Tax"), 900.0);
    assert_eq!(year("Federal unemployment tax"), 42.0);
    // 291,400: 58,448 + 35 % of 27,675 = 68,134.25 a year.
    assert!(slips.iter().all(|p| p.income_tax == 5_677.85), "{}", slips[0].income_tax);
    assert_sound(&db);
}

#[test]
fn chinese_payroll_moves_up_the_yearly_brackets() {
    let (mut db, _) = country_payroll("China", "2026", 360_000.0);
    let slips: Vec<Payslip> = (1..=12).map(|m| pay_month(&mut db, &format!("2026-{m:02}"))).collect();
    assert_eq!((slips[0].income_tax, slips[1].income_tax), (750.0, 1_730.0));
    assert_eq!(money::sum(slips.iter().map(|p| p.income_tax)), 43_080.0);
    assert_sound(&db);
}

#[test]
fn bonuses_and_deductions_are_part_of_the_payroll() {
    let (mut db, e) = country_payroll("United States (single)", "2026", 120_000.0);
    for (kind, amount, percent, monthly) in [
        (PayItemKind::Pay, 1_000.0, 0.0, false),
        (PayItemKind::TaxFreePay, 50.0, 0.0, true),
        (PayItemKind::DeductionBeforeTax, 0.0, 5.0, true),
        (PayItemKind::Deduction, 200.0, 0.0, true),
        (PayItemKind::EmployerContribution, 0.0, 3.0, true),
    ] {
        run(&mut db, "admin", pay_item(e, kind, amount, percent, monthly, "2026-11-15"));
    }
    let sent: Vec<f64> = db.payroll_inputs("2026-11").unwrap()[0].items.iter().map(|(_, amount)| *amount).collect();
    assert_eq!(sent, [1_000.0, 50.0, 500.0, 200.0, 300.0], "a provider gets them too");
    let nov = pay_month(&mut db, "2026-11");
    assert_eq!((nov.gross, nov.contribution_base, nov.taxable, nov.other_deductions), (11_050.0, 11_000.0, 10_500.0, 700.0));
    // 126,000 − 8,600 = 117,400: 17,966 + 24 % of 4,200 = 18,974 a year.
    assert_eq!(nov.income_tax, 1_581.17);
    assert_eq!(nov.net, util::round2(11_050.0 - 1_581.17 - nov.social_security - 700.0));
    let dec = pay_month(&mut db, "2026-12");
    assert_eq!(dec.gross, 10_050.0, "the bonus was for November only");
    assert_sound(&db);

    // More deducted than earned.
    run(&mut db, "admin", Command::UndoPayroll { period: "2026-12".into() });
    run(&mut db, "admin", pay_item(e, PayItemKind::Deduction, 20_000.0, 0.0, false, "2026-12-01"));
    let why = refused(&mut db, "admin", Command::RunPayroll { period: "2026-12".into() });
    assert!(why.contains("Ada Stone"), "{why}");
}

#[test]
fn payroll_is_undone_until_it_is_paid() {
    let (mut db, _) = country_payroll("United States (single)", "2026", 120_000.0);
    let period = |m: &str| m.to_string();
    let undo = |m: &str| Command::UndoPayroll { period: m.into() };
    refused(&mut db, "admin", undo("2026-10"));
    let first = pay_month(&mut db, "2026-10");
    pay_month(&mut db, "2026-11");
    refused(&mut db, "admin", undo("2026-10")); // November builds on it
    run(&mut db, "admin", undo("2026-11"));
    run(&mut db, "admin", undo("2026-10"));
    assert!(db.payslips.is_empty());
    assert_eq!(db.balance_of_code("6000", None), 0.0);
    assert_sound(&db);
    let again = pay_month(&mut db, "2026-10");
    assert_eq!((again.net, again.income_tax), (first.net, first.income_tax));
    change_settings(&mut db, |s| s.payroll_needs_second_person = false);
    run(&mut db, "admin", Command::PayPayroll { period: period("2026-10") });
    refused(&mut db, "admin", undo("2026-10"));
    assert_sound(&db);
}

#[test]
fn old_rates_and_months_out_of_order_are_refused() {
    let (mut db, e) = country_payroll("United States (single)", "2026", 120_000.0);
    let why = db.calculate_payroll("2027-01").unwrap_err();
    assert!(why.contains("no rates for 2027-01"), "{why}");
    let next = jerp_core::payroll_templates().into_iter().find(|r| r.name.starts_with("United States (single)") && r.valid_from.starts_with("2027")).unwrap();
    run(&mut db, "admin", Command::Save { kind: EntityKind::PayrollRules, record: serde_json::to_value(next).unwrap() });
    // 120,000 − 8,600 = 111,400: 5,987 + 22 % of 51,375 = 17,289.50 a year.
    assert_eq!(db.calculate_payroll("2027-01").unwrap().slips[0].income_tax, 1_440.79);

    let early = db.calculate_payroll("2026-06").unwrap();
    assert_eq!(early.notes.len(), 1, "the months before June are unknown: {:?}", early.notes);
    let mut record = db.get_value(EntityKind::Employee, e).unwrap();
    for (key, value) in [("opening_year", json!("2026")), ("opening_gross", json!(180_000.0))] {
        record[key] = value;
    }
    run(&mut db, "admin", Command::Save { kind: EntityKind::Employee, record });
    let june = db.calculate_payroll("2026-06").unwrap();
    assert!(june.notes.is_empty());
    let security = june.slips[0].details.iter().find(|l| l.name == "Social Security").unwrap().amount;
    assert_eq!(security, 279.0, "6.2 % of the 4,500 up to the wage base");

    pay_month(&mut db, "2026-06");
    refused(&mut db, "admin", Command::RunPayroll { period: "2026-05".into() });
}

#[test]
fn salaries_are_transferred_with_a_bank_file() {
    let (mut db, e) = country_payroll("United States (single)", "2026", 120_000.0);
    let slip = pay_month(&mut db, "2026-12");
    let now = format!("{TODAY}T10:00:00");
    assert!(db.sepa_salaries("2026-12", &now).is_err(), "the company has no IBAN");
    change_settings(&mut db, |s| {
        s.company_name = "Müller & Söhne <Bau>".into();
        s.bank_iban = "GB82 WEST 1234 5698 7654 32".into();
    });
    let file = db.sepa_salaries("2026-12", &now).unwrap();
    for part in ["<Nm>Mueller + Soehne  Bau</Nm>", "<IBAN>DE89370400440532013000</IBAN>", "<IBAN>GB82WEST12345698765432</IBAN>", "<NbOfTxs>1</NbOfTxs>"] {
        assert!(file.contains(part), "{part} is missing in {file}");
    }
    assert!(file.contains(&format!("<InstdAmt Ccy=\"EUR\">{:.2}</InstdAmt>", slip.net)));
    // A mistyped IBAN is found before the file goes to the bank.
    let cmd = edited(&db, EntityKind::Employee, e, "iban", json!("DE89 3704 0044 0532 0130 01"));
    run(&mut db, "admin", cmd);
    run(&mut db, "admin", Command::UndoPayroll { period: "2026-12".into() });
    let slip = pay_month(&mut db, "2026-12");
    assert!(db.sepa_salaries("2026-12", &now).unwrap_err().contains("Ada Stone"));
    assert_eq!(db.salary_transfers("2026-12").unwrap()[0].amount, slip.net);
}

#[test]
fn only_payroll_sees_the_payroll_rules_and_pay_items() {
    let (mut db, e) = country_payroll("China", "2026", 360_000.0);
    run(&mut db, "admin", pay_item(e, PayItemKind::Deduction, 5.0, 0.0, true, "2026-12-01"));
    let cmd = edited(&db, EntityKind::Employee, e, "extra_allowance", json!(24_000.0));
    run(&mut db, "admin", cmd);
    let seen = db.view_for(Some(&User { role: Role::Sales, ..Default::default() }));
    assert!(seen.pay_items.is_empty() && seen.payroll_rules.is_empty());
    assert!(seen.employees.iter().all(|e| e.extra_allowance == 0.0 && e.payroll_rules_id.is_none()));
}

#[test]
fn a_provider_file_for_another_month_or_currency_is_refused() {
    let mut db = demo();
    db.payslips.retain(|p| p.period != "2026-12" && p.period != "2026-11");
    change_settings(&mut db, |s| s.payroll_by_provider = true);
    let staff: Vec<Employee> = db.payroll_inputs("2026-12").unwrap().into_iter().map(|p| p.employee).collect();
    let file = |head: &str, cells: &dyn Fn(&Employee) -> String| {
        let lines: Vec<String> = staff.iter().map(|e| format!("{};{}", e.employee_no, cells(e))).collect();
        format!("Employee no;{head}\n{}\n", lines.join("\n"))
    };
    let import = |period: &str, csv: &str| Command::ImportPayroll { period: period.into(), csv: csv.into(), partial: false };
    let month = |m: &str| file("Pay period;Gross;Net", &|_| format!("{m};1000;1000"));
    for (csv, why) in [
        (month("11/2026"), "for 2026-11, not for 2026-12"),
        (month("Nov 2026"), "for 2026-11"),
        (month("someday"), "is not a month"),
        (file("Currency;Gross;Net", &|_| "USD;1000;1000".into()), "in USD"),
    ] {
        let err = refused(&mut db, "felix", import("2026-12", &csv));
        assert!(err.contains(why), "{csv}: {err}");
    }
    run(&mut db, "felix", import("2026-12", &month("2026-12")));
    let same = file("Monat;Währung;Gross;Net", &|_| "12.2026;eur;1000;1000".into());
    assert!(db.read_payroll("2026-12", &same).is_ok(), "the company's currency and month in other words");
    // The same file again, for another month.
    let undated = file("Gross;Net", &|_| "1000;1000".into());
    run(&mut db, "felix", import("2026-11", &undated));
    db.payslips.retain(|p| p.period != "2026-12");
    let err = refused(&mut db, "felix", import("2026-12", &format!("{undated}\n")));
    assert!(err.contains("booked already, for 2026-11"), "{err}");
}

#[test]
fn salaries_go_to_the_account_known_when_the_payroll_was_booked() {
    let (mut db, e) = country_payroll("United States (single)", "2026", 120_000.0);
    change_settings(&mut db, |s| {
        s.bank_iban = "GB82 WEST 1234 5698 7654 32".into();
        s.payroll_needs_second_person = false;
    });
    pay_month(&mut db, "2026-12");
    let now = format!("{TODAY}T10:00:00");
    let before = db.sepa_salaries("2026-12", &now).unwrap();
    let cmd = edited(&db, EntityKind::Employee, e, "iban", json!("FR14 2004 1010 0505 0001 3M02 606"));
    run(&mut db, "admin", cmd);
    assert_eq!(db.sepa_salaries("2026-12", &now).unwrap(), before, "the new account counts from the next payroll");
    assert!(before.contains("DE89370400440532013000"));
    run(&mut db, "admin", Command::PayPayroll { period: "2026-12".into() });
    let why = db.salary_transfers("2026-12").unwrap_err();
    assert!(why.contains("recorded as paid"), "{why}");
}

// ── Documents: CVs, certificates, contracts ─────────────────────────────────

/// A file as the backend describes it once it has received `contents`.
fn received(name: &str, category: DocCategory, contents: &[u8]) -> NewFile {
    let file = NewFile { name: name.into(), category, ..Default::default() };
    let mut cmd = Command::Attach { kind: EntityKind::Customer, id: 1, file };
    files::receive_files(&mut cmd, vec![contents.to_vec()], &FileLimits::default()).expect("an accepted file");
    match cmd {
        Command::Attach { file, .. } => file,
        _ => unreachable!(),
    }
}

/// A CV in PDF.
fn cv(name: &str) -> NewFile {
    received(name, DocCategory::Resume, format!("%PDF-1.4 {name}").as_bytes())
}

fn env(user: &str, cmd: Command) -> Envelope {
    Envelope { user: user.into(), now: format!("{TODAY}T10:00:00"), cmd }
}

#[test]
fn applications_bring_their_documents_and_a_cv_when_the_job_asks_for_one() {
    let mut db = demo();
    let job = save(&mut db, "admin", EntityKind::Job, json!({"title": "Lighting designer", "status": "Published"}));
    let application = |email: &str, documents: Vec<NewFile>| Command::Apply {
        job_id: job,
        first_name: "Ada".into(),
        last_name: "Lux".into(),
        email: email.into(),
        phone: String::new(),
        linkedin: String::new(),
        notes: String::new(),
        cover_letter: String::new(),
        answers: Vec::new(),
        consent: true,
        documents,
        expected_salary: 0.0,
        notice_period: String::new(),
        available_from: String::new(),
    };
    let e = refused(&mut db, "", application("ada@lux.example", Vec::new()));
    assert!(e.contains("CV"), "{e}");
    let letter = received("Cover letter.txt", DocCategory::CoverLetter, b"Dear team,\nI would love to join.\n");
    let certificate = received("certificate.png", DocCategory::Certificate, &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2]);
    let id = run(&mut db, "", application("ada@lux.example", vec![cv("Ada Lux CV.pdf"), letter, certificate])).id.unwrap();
    let docs = db.attachments_for(EntityKind::Candidate, id);
    assert_eq!(docs.len(), 3);
    assert!(docs.iter().all(|a| a.uploaded_by.is_empty() && a.uploaded_on == TODAY));
    assert!(docs.iter().any(|a| a.category == DocCategory::Resume && a.mime == "application/pdf" && a.name == "Ada Lux CV.pdf"));
    // A file whose contents nobody sent (no fingerprint) is refused with the whole application.
    let fake = NewFile { name: "cv.pdf".into(), category: DocCategory::Resume, mime: "application/pdf".into(), size: 10, sha256: String::new() };
    refused(&mut db, "", application("bob@lux.example", vec![fake]));
    let html = NewFile { name: "cv.html".into(), mime: "text/html".into(), ..cv("cv.pdf") };
    refused(&mut db, "", application("bob@lux.example", vec![html]));
    // A job can make the CV optional.
    let mut j = json_of(db.get::<Job>(job).unwrap());
    j["resume_optional"] = json!(true);
    save(&mut db, "admin", EntityKind::Job, j);
    assert!(db.view_for(None).jobs.iter().any(|j| j.id == job && j.resume_optional), "the careers page knows it");
    run(&mut db, "", application("bob@lux.example", Vec::new()));
    // Hired, the documents go into the personnel file too.
    accept_offer(&mut db, id);
    let employee = run(&mut db, "felix", Command::HireCandidate { id }).id.unwrap();
    assert_eq!(db.attachments_for(EntityKind::Employee, employee).len(), 3);
    assert_sound(&db);
}

#[test]
fn documents_are_seen_and_removed_only_by_those_allowed() {
    let mut db = demo();
    let cand = candidate(&db);
    let pdf = cv("Interview notes.pdf");
    let a = run(&mut db, "amira", Command::Attach { kind: EntityKind::Candidate, id: cand, file: pdf.clone() }).id.unwrap();
    for (user, sees) in [("amira", true), ("felix", true), ("admin", true), ("hannah", true), ("lukas", false), ("paul", false), ("emma", false)] {
        let u = db.user_by_name(user).unwrap().clone();
        assert_eq!(db.view_for(Some(&u)).attachments.iter().any(|x| x.id == a), sees, "{user} in their data");
        assert_eq!(db.attachment_for(&u, a).is_ok(), sees, "{user} downloading");
    }
    assert!(db.view_for(None).attachments.is_empty(), "visitors see no documents");
    // Whoever cannot see the record cannot attach to it or delete its documents.
    refused(&mut db, "lukas", Command::Attach { kind: EntityKind::Candidate, id: cand, file: pdf.clone() });
    refused(&mut db, "paul", Command::Delete { kind: EntityKind::Attachment, id: a });
    // Documents are added by uploading, never changed in a form.
    let mut record = json_of(db.get::<Attachment>(a).unwrap());
    record["sha256"] = json!("ab".repeat(32));
    refused(&mut db, "admin", Command::Save { kind: EntityKind::Attachment, record });
    // An employee's documents: HR, managers and the employee, not colleagues.
    let paul = db.user_by_name("paul").unwrap().clone();
    let own = paul.employee_id.expect("paul is an employee");
    let contract = received("contract.pdf", DocCategory::Contract, b"%PDF-1.7 signed");
    let c = run(&mut db, "felix", Command::Attach { kind: EntityKind::Employee, id: own, file: contract.clone() }).id.unwrap();
    assert!(db.attachment_for(&paul, c).is_ok(), "the employee sees their own documents");
    let other = db.employees.iter().find(|e| e.id != own).unwrap().id;
    let o = run(&mut db, "felix", Command::Attach { kind: EntityKind::Employee, id: other, file: contract }).id.unwrap();
    assert!(db.attachment_for(&paul, o).is_err(), "but not a colleague's");
    assert!(!db.view_for(Some(&paul)).attachments.iter().any(|x| x.id == o));
    refused(&mut db, "paul", Command::Attach { kind: EntityKind::Employee, id: other, file: pdf.clone() });
    refused(&mut db, "paul", Command::Delete { kind: EntityKind::Attachment, id: c });
    run(&mut db, "paul", Command::Attach { kind: EntityKind::Employee, id: own, file: pdf });
    run(&mut db, "felix", Command::Delete { kind: EntityKind::Attachment, id: c });
    // The audit log names documents by number: a file name may name a person.
    assert!(db.audit_log.iter().all(|e| !e.details.contains("Interview notes") && !e.details.contains("contract.pdf")));
    assert_sound(&db);
}

#[test]
fn anonymizing_or_deleting_takes_the_documents_and_their_contents() {
    let mut db = demo();
    let cand = candidate(&db);
    let file = cv("Jane Doe CV.pdf");
    let contents = file.sha256.clone();
    run(&mut db, "amira", Command::Attach { kind: EntityKind::Candidate, id: cand, file: file.clone() });
    // The same file on a second candidate: stored once, kept while one uses it.
    let other = db.candidates.iter().find(|c| c.id != cand && c.employee_id.is_none() && !c.anonymized).unwrap().id;
    run(&mut db, "amira", Command::Attach { kind: EntityKind::Candidate, id: other, file });
    let (_, undo) = db.execute_undoable(env("amira", Command::AnonymizeCandidate { id: cand })).unwrap();
    assert!(db.attachments_for(EntityKind::Candidate, cand).is_empty());
    assert!(files::released_files(undo.before(), &db).is_empty(), "the other candidate still uses the contents");
    let (_, undo) = db.execute_undoable(env("amira", Command::AnonymizeCandidate { id: other })).unwrap();
    assert_eq!(files::released_files(undo.before(), &db), vec![contents]);
    // Deleting a record deletes its documents.
    let customer = save(&mut db, "lukas", EntityKind::Customer, json!({"name": "Documents GmbH"}));
    let scan = received("order.jpg", DocCategory::Other, &[0xFF, 0xD8, 0xFF, 0xE0, 1]);
    run(&mut db, "lukas", Command::Attach { kind: EntityKind::Customer, id: customer, file: scan.clone() });
    let (_, undo) = db.execute_undoable(env("lukas", Command::Delete { kind: EntityKind::Customer, id: customer })).unwrap();
    assert!(db.attachments.is_empty());
    assert_eq!(files::released_files(undo.before(), &db), vec![scan.sha256]);
    assert_sound(&db);
    // A document whose record is gone (in an edited backup) is reported.
    let mut broken = demo();
    let x = received("x.pdf", DocCategory::Other, b"%PDF-1.4");
    let orphan = Attachment { id: 1, record_kind: EntityKind::Customer, record_id: 999_999, name: x.name, mime: x.mime, size: x.size, sha256: x.sha256, ..Default::default() };
    broken.attachments.push(orphan);
    let report = broken.integrity_check(&format!("{TODAY}T10:00:00"));
    assert!(report.findings().any(|f| f.message.contains("#999999")), "the orphaned document is reported");
}

// ── Recruiting like the big suites: job ads, applications, filled jobs ─────

/// An application from the careers page with a CV.
fn application(job: Id, email: &str) -> Command {
    Command::Apply {
        job_id: job,
        first_name: "Robin".into(),
        last_name: "Example".into(),
        email: email.into(),
        phone: String::new(),
        linkedin: String::new(),
        notes: String::new(),
        cover_letter: String::new(),
        answers: Vec::new(),
        consent: true,
        documents: vec![cv("Robin Example CV.pdf")],
        expected_salary: 0.0,
        notice_period: String::new(),
        available_from: String::new(),
    }
}

#[test]
fn job_ads_have_structured_fields_and_close_on_their_closing_date() {
    let mut db = demo();
    let ad = json!({
        "title": "Lighting planner", "status": "Published", "openings": 1,
        "responsibilities": "Plan lighting for hotels\nVisit sites", "requirements": "Degree in lighting design",
        "nice_to_have": "Experience with daylight simulation", "benefits": "30 days of vacation",
        "contract": "FixedTerm", "contract_months": 18, "hours_per_week": 32.0,
        "contact_name": "Amira Haddad", "contact_email": "amira@example.com",
        "closes_on": TODAY, "hiring_steps": "Call\nInterview\nOffer", "salary_min": 50_000.0, "salary_max": 60_000.0
    });
    let job = save(&mut db, "amira", EntityKind::Job, ad.clone());
    let j = db.get::<Job>(job).unwrap().clone();
    assert_eq!((j.contract, j.contract_months, j.hours_per_week), (ContractTerm::FixedTerm, 18, 32.0));
    assert!(j.accepts_applications(TODAY), "applications are taken on the closing date itself");
    assert!(!j.accepts_applications(&util::add_days(TODAY, 1)));
    // The careers page shows everything public, nothing internal.
    let public = j.public_ad();
    assert_eq!((public.benefits.as_str(), public.closes_on.as_str(), public.contact_email.as_str()), ("30 days of vacation", TODAY, "amira@example.com"));
    assert!(public.scorecard.is_empty() && public.hiring_manager_id.is_none());
    run(&mut db, "", application(job, "robin@example.com"));

    // After the closing date, applications are refused.
    let yesterday = util::add_days(TODAY, -1);
    let cmd = edited(&db, EntityKind::Job, job, "closes_on", json!(yesterday));
    run(&mut db, "amira", cmd);
    let e = refused(&mut db, "", application(job, "late@example.com"));
    assert!(e.contains("closed on"), "{e}");

    // Only a fixed-term contract has a length; the contact's address must be one.
    let mut permanent = ad.clone();
    permanent["contract"] = json!("Permanent");
    let id = save(&mut db, "amira", EntityKind::Job, permanent);
    assert_eq!(db.get::<Job>(id).unwrap().contract_months, 0);
    let mut bad = ad;
    bad["contact_email"] = json!("not an address");
    refused(&mut db, "amira", Command::Save { kind: EntityKind::Job, record: bad });
    assert_sound(&db);
}

#[test]
fn applicants_state_salary_notice_period_and_start_date() {
    let mut db = demo();
    let job = save(&mut db, "amira", EntityKind::Job, json!({"title": "Service technician", "status": "Published"}));
    let with = |email: &str, salary: f64, start: &str| {
        let mut cmd = application(job, email);
        if let Command::Apply { expected_salary, notice_period, available_from, .. } = &mut cmd {
            *expected_salary = salary;
            *notice_period = " 3 months ".into();
            *available_from = start.into();
        }
        cmd
    };
    let id = run(&mut db, "", with("kim@example.com", 52_000.0, "2027-03-01")).id.unwrap();
    let c = db.get::<Candidate>(id).unwrap();
    assert_eq!((c.expected_salary, c.notice_period.as_str(), c.available_from.as_str()), (52_000.0, "3 months", "2027-03-01"));
    let e = refused(&mut db, "", with("neg@example.com", -1.0, ""));
    assert!(e.contains("salary"), "{e}");
    let e = refused(&mut db, "", with("date@example.com", 0.0, "next spring"));
    assert!(e.contains("date"), "{e}");
    assert_sound(&db);
}

#[test]
fn the_new_employee_keeps_the_offers_bonus_and_vacation_days() {
    let mut db = demo();
    let c = candidate(&db);
    let offer = save(
        &mut db,
        "amira",
        EntityKind::Offer,
        json!({"candidate_id": c, "salary": 64_000.0, "bonus": 3_000.0, "vacation_days": 28.0, "start_date": "2027-02-01"}),
    );
    run(&mut db, "amira", Command::SubmitOffer { id: offer });
    run(&mut db, "felix", Command::DecideOffer { id: offer, approve: true });
    run(&mut db, "amira", Command::SendOffer { id: offer });
    run(&mut db, "amira", Command::RespondOffer { id: offer, accept: true });
    let employee = run(&mut db, "amira", Command::HireCandidate { id: c }).id.unwrap();
    let e = db.get::<Employee>(employee).unwrap();
    assert_eq!((e.salary, e.annual_leave_days, e.hire_date.as_str()), (64_000.0, 28.0, "2027-02-01"));
    let bonus: Vec<&PayItem> = db.pay_items.iter().filter(|p| p.employee_id == Some(employee)).collect();
    assert_eq!(bonus.len(), 1, "the signing bonus becomes a pay item");
    assert_eq!((bonus[0].kind, bonus[0].amount, bonus[0].monthly, bonus[0].start_date.as_str()), (PayItemKind::Pay, 3_000.0, false, "2027-02-01"));
    // Without vacation days and bonus on the offer: the usual allowance, no pay item.
    let c2 = candidate(&db);
    accept_offer(&mut db, c2);
    let other = run(&mut db, "amira", Command::HireCandidate { id: c2 }).id.unwrap();
    assert!(db.get::<Employee>(other).unwrap().annual_leave_days > 0.0);
    assert!(db.pay_items.iter().all(|p| p.employee_id != Some(other)));
    let someone = candidate(&db);
    refused(&mut db, "amira", Command::Save { kind: EntityKind::Offer, record: json!({"candidate_id": someone, "salary": 1.0, "vacation_days": 400.0}) });
    assert_sound(&db);
}

#[test]
fn a_filled_job_turns_down_the_candidates_still_waiting() {
    let mut db = demo();
    let job = save(&mut db, "amira", EntityKind::Job, json!({"title": "Lighting engineer", "status": "Published", "openings": 2}));
    let person = |db: &mut Database, name: &str, stage: &str| {
        save(db, "amira", EntityKind::Candidate, json!({"first_name": name, "last_name": "Filled", "email": format!("{name}@filled.example"), "job_id": job, "stage": stage}))
    };
    let first = person(&mut db, "first", "Interview");
    let second = person(&mut db, "second", "Interview");
    let waiting = person(&mut db, "waiting", "Screening");
    let accepted = person(&mut db, "accepted", "Interview");
    let turned_down = person(&mut db, "turned", "Rejected");
    run(&mut db, "amira", Command::RejectCandidate { id: turned_down, reason: "Overqualified".into() });

    accept_offer(&mut db, first);
    run(&mut db, "amira", Command::HireCandidate { id: first });
    // One opening left: nobody is turned down yet.
    assert_eq!(db.get::<Job>(job).unwrap().status, JobStatus::Published);
    assert_eq!(db.get::<Candidate>(waiting).unwrap().stage, Stage::Screening);

    accept_offer(&mut db, accepted);
    accept_offer(&mut db, second);
    let out = run(&mut db, "amira", Command::HireCandidate { id: second });
    assert!(out.message.contains("Position filled"), "{}", out.message);
    assert_eq!(db.get::<Job>(job).unwrap().status, JobStatus::Closed);
    let w = db.get::<Candidate>(waiting).unwrap();
    assert_eq!((w.stage, w.reject_reason), (Stage::Rejected, RejectReason::PositionFilled));
    // Somebody who accepted an offer is not turned down by the system.
    assert_eq!(db.get::<Candidate>(accepted).unwrap().stage, Stage::Offer);
    assert_eq!(db.open_candidates(job), Vec::<Id>::new());
    // Earlier reasons stay.
    assert_eq!(db.get::<Candidate>(turned_down).unwrap().reject_reason, RejectReason::Overqualified);
    // The messages never name a candidate.
    assert!(!out.message.contains("waiting"));
    assert_sound(&db);
}

#[test]
fn the_consent_states_the_retention_rule_that_is_applied() {
    let mut db = demo();
    let months = db.settings.candidate_retention_months;
    assert!(months > 0);
    let text = consent_text(&db.settings.company_name, months);
    assert!(text.contains(&format!("{months} months after my application is turned down")), "{text}");
    assert!(!consent_text("Acme", 0).contains("anonymized"));
    // The clean-up keeps a candidate turned down today for exactly that long.
    let id = save(&mut db, "amira", EntityKind::Candidate, json!({"first_name": "Kept", "last_name": "Long", "email": "kept@example.com"}));
    run(&mut db, "amira", Command::RejectCandidate { id, reason: "NotQualified".into() });
    let later = |m: i32| util::add_days(&util::add_months(TODAY, m), 1);
    assert!(!db.candidates_to_purge(&later(months as i32 - 1), months).contains(&id));
    assert!(db.candidates_to_purge(&later(months as i32), months).contains(&id));
}

#[test]
fn interviewers_record_feedback_on_their_own_interviews() {
    let mut db = demo();
    let paul = db.user_by_name("paul").unwrap().employee_id.expect("paul is an employee");
    let c = candidate(&db);
    let ratings = serde_json::to_value(db.scorecard_template(c)).unwrap();
    let interview = save(
        &mut db,
        "amira",
        EntityKind::Interview,
        json!({"candidate_id": c, "date": TODAY, "time": "10:00", "interviewer_id": paul, "status": "Scheduled", "ratings": ratings}),
    );
    let criteria = db.get::<Interview>(interview).unwrap().ratings.clone();
    assert!(!criteria.is_empty());
    let feedback = |recommendation: Recommendation| Command::RecordFeedback {
        id: interview,
        ratings: criteria.iter().map(|r| CriterionScore { criterion: r.criterion.clone(), score: 4 }).collect(),
        recommendation,
        feedback: "Clear answers, good questions.".into(),
        score: 0,
    };
    // Paul (an employee, without access to recruiting) is the interviewer.
    assert!(!db.user_by_name("paul").unwrap().role.can(Module::Recruiting));
    let e = refused(&mut db, "paul", feedback(Recommendation::Pending));
    assert!(e.contains("recommendation"), "{e}");
    refused(&mut db, "lukas", feedback(Recommendation::Yes));
    run(&mut db, "paul", feedback(Recommendation::Yes));
    let i = db.get::<Interview>(interview).unwrap();
    assert_eq!((i.status, i.recommendation, i.score), (InterviewStatus::Completed, Recommendation::Yes, 4));
    assert_eq!((i.feedback_by.as_str(), i.feedback_on.as_str()), ("paul", TODAY));
    assert!(i.ratings.iter().all(|r| r.score == 4) && i.ratings.len() == criteria.len());
    assert!(db.scorecard(c).interviews >= 1);
    // Not on somebody else's interview, and recruiting may always.
    let other = save(&mut db, "amira", EntityKind::Interview, json!({"candidate_id": c, "date": TODAY, "status": "Scheduled"}));
    let cmd = Command::RecordFeedback { id: other, ratings: Vec::new(), recommendation: Recommendation::No, feedback: String::new(), score: 2 };
    refused(&mut db, "paul", cmd.clone());
    run(&mut db, "amira", cmd);
    assert_eq!(db.get::<Interview>(other).unwrap().score, 2);
    // Who recorded the feedback cannot be changed in the form.
    let forged = edited(&db, EntityKind::Interview, other, "feedback_by", json!("paul"));
    run(&mut db, "amira", forged);
    assert_eq!(db.get::<Interview>(other).unwrap().feedback_by, "amira");
    assert_sound(&db);
}

#[test]
fn the_demo_recruiting_data_is_plausible() {
    let db = demo();
    for c in &db.candidates {
        assert!(c.linkedin.is_empty() || c.linkedin.contains("example."), "{} has a real profile address", c.linkedin);
        assert!(c.answers.iter().all(|a| !a.answer.contains("github")), "{:?}", c.answers);
        if c.reject_reason == RejectReason::NoShow {
            assert!(db.interviews.iter().any(|i| i.candidate_id == Some(c.id)), "a no-show without an interview");
        }
    }
    let open: Vec<&Job> = db.jobs.iter().filter(|j| j.accepts_applications(TODAY)).collect();
    assert!(!open.is_empty());
    assert!(open.iter().all(|j| !j.responsibilities.is_empty() && !j.benefits.is_empty() && !j.hiring_steps.is_empty() && !j.contact_email.is_empty()));
}

// ── Privacy: pay, absences, expenses, interviews; starting fresh ────────────

#[test]
fn start_fresh_keeps_only_the_administrator_and_asks_for_the_company() {
    let mut db = demo();
    assert!(db.users.len() > 1 && db.authenticate("paul", "demo").is_some());
    run(&mut db, "admin", Command::ClearAll { confirm: String::new() });
    let names: Vec<&str> = db.users.iter().map(|u| u.username.as_str()).collect();
    assert_eq!(names, ["admin"]);
    assert!(db.users[0].employee_id.is_none() && db.employees.is_empty() && db.customers.is_empty());
    for name in ["paul", "hannah", "emma", "felix", "amira"] {
        assert!(db.authenticate(name, "demo").is_none(), "{name} can still sign in");
    }
    let s = &db.settings;
    assert!(s.setup_pending && s.company_name.is_empty() && s.bank_iban.is_empty() && s.tax_id.is_empty());
    assert!(!s.invoice_footer.contains("IBAN") && s.address.is_empty());
    // The company's details come with a password nobody else knows.
    let settings = Settings {
        company_name: "Mueller Bau GmbH".into(),
        address: "Hauptstr. 1".into(),
        city: "80331 Muenchen".into(),
        tax_id: "DE999999999".into(),
        currency: "eur".into(),
        bank_iban: "DE89 3704 0044 0532 0130 00".into(),
        bank_bic: "COBADEFFXXX".into(),
        ..db.settings.clone()
    };
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings: settings.clone() });
    assert!(e.contains("password"), "{e}");
    let admin = db.users[0].id;
    run(&mut db, "admin", Command::SetPassword { user_id: admin, password: "a long new secret".into() });
    run(&mut db, "admin", Command::UpdateSettings { settings });
    assert!(!db.settings.setup_pending && db.settings.currency == "EUR");
    assert!(db.authenticate("admin", "admin").is_none() && db.authenticate("admin", "a long new secret").is_some());
    assert_sound(&db);
}

#[test]
fn only_hr_and_payroll_see_salaries_and_bank_details() {
    let mut db = demo();
    let view = |db: &Database, name: &str| db.view_for(Some(db.user_by_name(name).unwrap()));
    for name in ["admin", "felix", "emma"] {
        let v = view(&db, name);
        assert!(v.employees.iter().any(|e| e.salary > 0.0 && !e.iban.is_empty()), "{name} pays the salaries");
    }
    for name in ["hannah", "paul", "lukas"] {
        let v = view(&db, name);
        assert!(v.employees.iter().all(|e| e.salary == 0.0 && e.iban.is_empty() && e.bank_code.is_empty()), "{name} sees salaries");
        // Self-service: their own payslips, nobody else's.
        let me = db.user_by_name(name).unwrap().employee_id;
        assert!(v.payslips.iter().all(|p| p.employee_id == me) && v.pay_items.is_empty(), "{name} sees payslips of others");
    }
    refused(&mut db, "hannah", Command::RunPayroll { period: "2026-12".into() });
    // A manager gets the private details of their team only.
    let hannah = db.user_by_name("hannah").unwrap().clone();
    let team = db.team_of(hannah.employee_id);
    assert!(!team.is_empty());
    let v = db.view_for(Some(&hannah));
    for e in v.employees.iter() {
        let sees = Some(e.id) == hannah.employee_id || team.contains(&e.id);
        let stored = &db.get::<Employee>(e.id).unwrap().birth_date;
        assert_eq!(e.birth_date.as_str(), if sees { stored.as_str() } else { "" }, "{}", e.full_name());
    }
    // Saving a colleague's record keeps what the manager does not see.
    let member = *team.iter().min().unwrap();
    let stored = db.get::<Employee>(member).unwrap().clone();
    let mut record = serde_json::to_value(v.get::<Employee>(member).unwrap()).unwrap();
    record["job_title"] = json!("Senior specialist");
    run(&mut db, "hannah", Command::Save { kind: EntityKind::Employee, record });
    let now = db.get::<Employee>(member).unwrap();
    assert_eq!((now.salary, &now.iban, &now.birth_date), (stored.salary, &stored.iban, &stored.birth_date));
    assert_eq!(now.job_title, "Senior specialist");
    let other = v.employees.iter().find(|e| !team.contains(&e.id) && Some(e.id) != hannah.employee_id).unwrap().id;
    let stored = db.get::<Employee>(other).unwrap().clone();
    let record = serde_json::to_value(v.get::<Employee>(other).unwrap()).unwrap();
    run(&mut db, "hannah", Command::Save { kind: EntityKind::Employee, record });
    assert_eq!(db.get::<Employee>(other).unwrap(), &stored, "nothing hidden was erased");
    assert!(db.hidden_fields(&hannah, EntityKind::Employee, Some(other)).contains(&"birth_date"));
    assert!(db.hidden_fields(&hannah, EntityKind::Employee, None).contains(&"salary"));
    assert_sound(&db);
}

#[test]
fn colleagues_see_that_someone_is_absent_not_why() {
    let mut db = demo();
    let sees = |db: &Database, name: &str, id: Id| db.view_for(Some(db.user_by_name(name).unwrap())).get::<LeaveRequest>(id).map(|l| l.kind);
    let sick = db.leave_requests.iter().find(|l| l.kind == LeaveKind::Sick).expect("sick leave in the demo").id;
    for (name, kind) in [("admin", LeaveKind::Sick), ("felix", LeaveKind::Sick), ("emma", LeaveKind::Sick), ("hannah", LeaveKind::Absent), ("paul", LeaveKind::Absent), ("lukas", LeaveKind::Absent)] {
        assert_eq!(sees(&db, name, sick), Some(kind), "{name}");
    }
    let vacation = db.leave_requests.iter().find(|l| l.kind == LeaveKind::Vacation).unwrap().id;
    assert_eq!(sees(&db, "lukas", vacation), Some(LeaveKind::Vacation), "vacations stay visible for planning");
    // The employee sees their own, and whoever they report to.
    let day = util::add_days(TODAY, 40);
    let paul = db.user_by_name("paul").unwrap().employee_id;
    let own = save(&mut db, "paul", EntityKind::LeaveRequest, json!({"employee_id": paul, "kind": "Sick", "start_date": day, "end_date": day, "reason": "Dentist"}));
    assert_eq!(sees(&db, "paul", own), Some(LeaveKind::Sick));
    assert_eq!(sees(&db, "lukas", own), Some(LeaveKind::Absent));
    let hannah = db.user_by_name("hannah").unwrap().clone();
    let member = *db.team_of(hannah.employee_id).iter().min().unwrap();
    let theirs = save(&mut db, "admin", EntityKind::LeaveRequest, json!({"employee_id": member, "kind": "Sick", "start_date": day, "end_date": day}));
    assert_eq!(sees(&db, "hannah", theirs), Some(LeaveKind::Sick));
    // Saved as seen, the type and the reason stay; nobody stores Absent.
    let seen = db.view_for(Some(&hannah)).get::<LeaveRequest>(own).unwrap().clone();
    assert!(seen.kind == LeaveKind::Absent && seen.reason.is_empty());
    assert!(db.fixed_fields(&hannah, EntityKind::LeaveRequest, Some(own)).contains(&"kind"));
    let stored = db.get::<LeaveRequest>(own).unwrap().clone();
    assert_eq!((&seen.start_date, &seen.end_date, seen.days), (&stored.start_date, &stored.end_date, stored.days), "calendars still show the absence");
    run(&mut db, "hannah", Command::Save { kind: EntityKind::LeaveRequest, record: json_of(&seen) });
    let now = db.get::<LeaveRequest>(own).unwrap();
    assert_eq!((now.kind, now.reason.as_str()), (LeaveKind::Sick, "Dentist"));
    let cmd = edited(&db, EntityKind::LeaveRequest, own, "kind", json!("Absent"));
    refused(&mut db, "paul", cmd);
    assert_sound(&db);
}

#[test]
fn expense_claims_are_seen_by_their_owner_the_team_manager_hr_and_finance() {
    let mut db = demo();
    let hannah = db.user_by_name("hannah").unwrap().clone();
    let member = *db.team_of(hannah.employee_id).iter().min().unwrap();
    let paul = db.user_by_name("paul").unwrap().employee_id;
    let claim = |e: Option<Id>| json!({"employee_id": e, "date": TODAY, "amount": 40.0, "category": "Travel", "description": "Taxi"});
    let theirs = save(&mut db, "admin", EntityKind::ExpenseClaim, claim(Some(member)));
    let his = save(&mut db, "paul", EntityKind::ExpenseClaim, claim(paul));
    let seen = |db: &Database, name: &str| -> Vec<Id> { db.view_for(Some(db.user_by_name(name).unwrap())).expense_claims.iter().map(|c| c.id).collect() };
    for name in ["admin", "felix", "emma"] {
        assert_eq!(seen(&db, name).len(), db.expense_claims.len(), "{name}");
    }
    let hers = seen(&db, "hannah");
    assert!(hers.contains(&theirs) && !hers.contains(&his));
    let pauls = seen(&db, "paul");
    assert!(pauls.contains(&his) && pauls.iter().all(|id| db.get::<ExpenseClaim>(*id).unwrap().employee_id == paul));
    // A manager approves and changes those of the team only.
    let e = refused(&mut db, "hannah", Command::DecideExpense { id: his, approve: true });
    assert!(e.contains("team"), "{e}");
    let cmd = edited(&db, EntityKind::ExpenseClaim, his, "amount", json!(1.0));
    refused(&mut db, "hannah", cmd);
    run(&mut db, "hannah", Command::DecideExpense { id: theirs, approve: true });
    // The receipts go with the claim.
    let receipt = received("receipt.pdf", DocCategory::Receipt, b"%PDF-1.4 taxi receipt");
    let doc = run(&mut db, "paul", Command::Attach { kind: EntityKind::ExpenseClaim, id: his, file: receipt }).id.unwrap();
    assert!(db.attachment_for(&hannah, doc).is_err());
    assert!(!db.view_for(Some(&hannah)).attachments.iter().any(|a| a.id == doc));
    let emma = db.user_by_name("emma").unwrap().clone();
    assert!(db.attachment_for(&emma, doc).is_ok());
    assert_sound(&db);
}

#[test]
fn interviewers_see_their_own_interviews_and_the_candidates_name() {
    let db = demo();
    let paul = db.user_by_name("paul").unwrap().clone();
    let v = db.view_for(Some(&paul));
    assert!(!v.interviews.is_empty(), "paul interviews in the demo");
    assert!(v.interviews.iter().all(|i| i.interviewer_id == paul.employee_id));
    assert_eq!(v.interviews.len(), db.interviews.iter().filter(|i| i.interviewer_id == paul.employee_id).count());
    for c in v.candidates.iter() {
        let full = db.get::<Candidate>(c.id).unwrap();
        assert!(v.interviews.iter().any(|i| i.candidate_id == Some(c.id)));
        assert_eq!((c.full_name(), c.job_id), (full.full_name(), full.job_id));
        assert!(c.email.is_empty() && c.phone.is_empty() && c.notes.is_empty() && c.expected_salary == 0.0, "only the name and job");
    }
    assert!(v.offers.is_empty() && v.email_templates.is_empty());
    // A colleague who interviews nobody sees no recruiting at all.
    let mia = db.user_by_name("mia").unwrap().clone();
    let v = db.view_for(Some(&mia));
    assert!(v.interviews.is_empty() && v.candidates.is_empty());
    // Changes reach the interviewer's screen like a full download.
    let mut screen = db.view_for(Some(&paul));
    let mut server = db.clone();
    let mine = server.interviews.iter().find(|i| i.interviewer_id == paul.employee_id).unwrap().id;
    let cmd = edited(&server, EntityKind::Interview, mine, "time", json!("08:30"));
    run(&mut server, "amira", cmd);
    let keys = [(EntityKind::Interview, mine)];
    screen.merge(server.delta(&keys, 0, &paul));
    assert_eq!(screen.get::<Interview>(mine).unwrap().time, "08:30");
}

// ── Bringing data over from a previous system ───────────────────────────────

/// An import of a CSV file, as the app sends it.
fn import(kind: ImportKind, csv: &str, dry_run: bool) -> Command {
    let t = read_csv(csv).expect("a readable file");
    Command::ImportRecords { kind, columns: t.columns, rows: t.rows, decimal_comma: t.decimal_comma, date: String::new(), dry_run }
}

fn report(out: &Outcome) -> &ImportReport {
    out.import.as_ref().expect("an import report")
}

/// Debit minus credit of an account, over all entries that count.
fn balance_of(db: &Database, code: &str) -> f64 {
    let id = db.acct(code).unwrap();
    let lines = db.journal_entries.iter().filter(|j| j.counts()).flat_map(|j| j.lines.iter());
    money::sum(lines.filter(|l| l.account_id == Some(id)).map(|l| l.debit - l.credit))
}

#[test]
fn an_import_dry_run_changes_nothing_and_names_the_bad_rows() {
    let mut db = demo();
    let csv = "Name;E-Mail;USt-IdNr.;Zahlungsziel;Kreditlimit;Lieblingsfarbe\n\
               Nordlicht GmbH;info@nordlicht.example;DE123456789;14;5.000,00;blau\n\
               Ohne Mail;keine-mail;;;;\n\
               ;nobody@example.com;;;;\n";
    let before = without_audit(&db);
    let audited = db.audit_log.len();
    let out = run(&mut db, "admin", import(ImportKind::Customers, csv, true));
    assert_eq!(before, without_audit(&db), "a dry run changes nothing");
    assert_eq!(db.audit_log.len(), audited, "and is not audited");
    let r = report(&out);
    assert_eq!((r.created, r.updated, r.errors), (1, 0, 2), "{r:?}");
    let bad: Vec<usize> = r.rows.iter().filter(|x| x.action == RowAction::Error).map(|x| x.row).collect();
    assert_eq!(bad, vec![3, 4], "rows are numbered as in the spreadsheet (the column names are row 1)");
    assert!(r.rows[1].message.contains("keine-mail"), "{}", r.rows[1].message);
    assert!(r.rows[2].message.contains("Name is required"), "{}", r.rows[2].message);
    assert!(r.columns.iter().any(|c| c.column == "Lieblingsfarbe" && c.field.is_empty()), "unknown columns are reported");
    assert!(r.columns.iter().any(|c| c.column == "USt-IdNr." && c.field == "Tax / VAT ID"), "{:?}", r.columns);
    assert!(!r.ready());
    // The real run takes all rows or none.
    let err = refused(&mut db, "admin", import(ImportKind::Customers, csv, false));
    assert!(err.contains("row 3") && err.contains("row 4"), "{err}");
    assert!(!db.customers.iter().any(|c| c.name == "Nordlicht GmbH"));
    // Without the bad rows it goes in, with the decimal comma read right.
    let good = csv.lines().take(2).collect::<Vec<_>>().join("\n");
    run(&mut db, "admin", import(ImportKind::Customers, &good, false));
    let c = db.customers.iter().find(|c| c.name == "Nordlicht GmbH").unwrap();
    assert_eq!((c.credit_limit, c.payment_terms_days, c.tax_id.as_str()), (5000.0, 14, "DE123456789"));
    // Too many rows are refused with a clear message.
    let rows = (0..=MAX_IMPORT_ROWS).map(|i| vec![format!("Customer {i}")]).collect();
    let cmd = Command::ImportRecords { kind: ImportKind::Customers, columns: vec!["Name".into()], rows, decimal_comma: false, date: String::new(), dry_run: true };
    let err = refused(&mut db, "admin", cmd);
    assert!(err.contains("5000"), "{err}");
}

#[test]
fn importing_again_updates_instead_of_duplicating() {
    let mut db = demo();
    let n = db.customers.len();
    let existing = db.customers[0].name.clone();
    let csv = format!("Name;City;PLZ;Payment terms (days)\n{existing};Hamburg;20095;45\nNew Customer Ltd;Leeds;LS1;30\n");
    let out = run(&mut db, "admin", import(ImportKind::Customers, &csv, false));
    assert_eq!(db.customers.len(), n + 1);
    assert_eq!((report(&out).created, report(&out).updated), (1, 1));
    assert!(out.message.starts_with("Imported 2 customers"), "{}", out.message);
    let entry = db.audit_log.last().unwrap();
    assert_eq!((entry.action.as_str(), entry.details.as_str()), ("Import customers", out.message.as_str()), "one audit entry");
    let c = db.customers.iter().find(|c| c.name == existing).unwrap();
    assert_eq!((c.city.as_str(), c.payment_terms_days), ("20095 Hamburg", 45));
    // The same file again: nothing new, nothing changed.
    let again = run(&mut db, "admin", import(ImportKind::Customers, &csv, true));
    let r = report(&again);
    assert_eq!((r.created, r.updated, r.unchanged), (0, 0, 2), "{r:?}");
    assert_eq!(db.customers.len(), n + 1);

    // Accounts by code: a new one needs a type, an existing one is renamed.
    let csv = "Konto;Bezeichnung;Kontoart\n6250;Cleaning;Aufwand\n6100;Office rent;\n7000;No type;\n";
    let out = run(&mut db, "emma", import(ImportKind::Accounts, csv, true));
    let r = report(&out);
    assert_eq!((r.created, r.updated, r.errors), (1, 1, 1), "{r:?}");
    assert_eq!(r.rows[2].row, 4);
    let csv = "Konto;Bezeichnung;Kontoart\n6250;Cleaning;Aufwand\n6100;Office rent;\n";
    run(&mut db, "emma", import(ImportKind::Accounts, csv, false));
    let cleaning = db.accounts.iter().find(|a| a.code == "6250").unwrap();
    assert_eq!((cleaning.name.as_str(), cleaning.kind), ("Cleaning", AccountKind::Expense));
    assert_eq!(db.accounts.iter().filter(|a| a.code == "6100").count(), 1);
    assert_eq!(db.accounts.iter().find(|a| a.code == "6100").unwrap().name, "Office rent");
    assert_sound(&db);
}

#[test]
fn products_come_in_with_their_opening_stock_once() {
    let mut db = demo();
    let wh = db.warehouses[0].clone();
    let opening_before = balance_of(&db, OPENING_ACCOUNT);
    let csv = format!(
        "Artikelnummer;Bezeichnung;Einkaufspreis;Bestand;Lager\nIMP-1;Imported lamp;12,50;40;{}\nIMP-2;Imported cable;0,80;;\n",
        wh.name
    );
    let out = run(&mut db, "lea", import(ImportKind::Products, &csv, false));
    assert_eq!(report(&out).created, 2);
    let lamp = db.products.iter().find(|p| p.sku == "IMP-1").unwrap().clone();
    assert_eq!((db.on_hand(lamp.id, Some(wh.id)), lamp.cost_price), (40.0, 12.5));
    assert!(util::same_amount(balance_of(&db, OPENING_ACCOUNT) - opening_before, -500.0), "stock against the opening balance account");
    // Again: the stock is there already and is not booked twice.
    let again = run(&mut db, "lea", import(ImportKind::Products, &csv, true));
    assert_eq!(report(&again).unchanged, 2, "{:?}", report(&again));
    let changed = csv.replace(";40;", ";50;");
    let err = refused(&mut db, "lea", import(ImportKind::Products, &changed, false));
    assert!(err.contains("already has 40") && err.contains("stock adjustment"), "{err}");
    assert_eq!(db.on_hand(lamp.id, None), 40.0);
    assert_sound(&db);
}

#[test]
fn opening_balances_post_one_balanced_entry_against_the_opening_account() {
    let mut db = Database::fresh(TODAY);
    let csv = "Konto;Soll;Haben;Datum\n1000;25.000,00;;30.11.2026\n3000;;20.000,00;30.11.2026\n6100;1.200,00;;\n";
    let dry = run(&mut db, "admin", import(ImportKind::OpeningBalances, csv, true));
    assert!(db.journal_entries.is_empty(), "a dry run posts nothing");
    assert!(report(&dry).notes.iter().any(|n| n.contains("6200.00")), "{:?}", report(&dry).notes);
    run(&mut db, "admin", import(ImportKind::OpeningBalances, csv, false));
    let je = db.journal_entries.iter().find(|j| j.source == "Opening balance").unwrap().clone();
    assert_eq!((je.date.as_str(), je.status), ("2026-11-30", DocStatus::Posted));
    assert!(util::same_amount(je.total_debit(), je.total_credit()) && util::same_amount(je.total_debit(), 26_200.0));
    assert_eq!(balance_of(&db, "1000"), 25_000.0);
    assert_eq!(balance_of(&db, OPENING_ACCOUNT), -6_200.0, "the difference goes to the opening balance account");
    // Receivables, payables and stock come in as documents.
    let e = refused(&mut db, "admin", import(ImportKind::OpeningBalances, "Account;Debit\n1100;500\n", false));
    assert!(e.contains("open customer invoices"), "{e}");
    let e = refused(&mut db, "admin", import(ImportKind::OpeningBalances, "Account;Credit\n2000;500\n", false));
    assert!(e.contains("open vendor bills"), "{e}");
    // Once per account; cancelling the entry allows importing it again.
    let e = refused(&mut db, "admin", import(ImportKind::OpeningBalances, "Account;Debit\n1000;1\n", false));
    assert!(e.contains("already has an opening balance"), "{e}");
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::JournalEntry, id: je.id });
    assert_eq!(balance_of(&db, OPENING_ACCOUNT), 0.0);
    run(&mut db, "admin", import(ImportKind::OpeningBalances, csv, false));
    assert_eq!(balance_of(&db, OPENING_ACCOUNT), -6_200.0);
    // Mixed dates and closed periods are refused.
    let e = refused(&mut db, "admin", import(ImportKind::OpeningBalances, "Account;Debit;Date\n6200;1;2026-11-01\n6300;1;2026-11-02\n", false));
    assert!(e.contains("same date"), "{e}");
    run(&mut db, "admin", Command::CloseBooks { until: "2026-11-30".into() });
    let e = refused(&mut db, "admin", import(ImportKind::OpeningBalances, "Account;Debit;Date\n6200;100;2026-11-15\n", false));
    assert!(e.contains("closed up to 2026-11-30"), "{e}");
    assert_sound(&db);
}

#[test]
fn open_items_become_posted_invoices_and_bills_with_their_open_amount() {
    let mut db = demo();
    let customer = db.customers[0].clone();
    let vendor = db.vendors[0].clone();
    let receivables = balance_of(&db, "1100");
    let csv = format!("Kunde;Rechnungsnummer;Rechnungsdatum;Fälligkeit;Offener Betrag\n{};ALT-1001;15.10.2026;14.11.2026;1.190,00\n", customer.name);
    run(&mut db, "emma", import(ImportKind::OpenInvoices, &csv, false));
    let inv = db.invoices.iter().find(|i| i.number == "ALT-1001").unwrap().clone();
    assert_eq!((inv.status, inv.customer_id, inv.due_date.as_str()), (InvoiceStatus::Posted, Some(customer.id), "2026-11-14"));
    assert_eq!(inv.open_amount(), 1190.0);
    assert!(util::same_amount(balance_of(&db, "1100") - receivables, 1190.0));
    // Reminders and payments work as for any invoice.
    run(&mut db, "emma", Command::RemindInvoice { id: inv.id });
    run(&mut db, "emma", pay(PaymentDirection::Incoming, inv.id, 1190.0));
    assert_eq!(db.get::<Invoice>(inv.id).unwrap().status, InvoiceStatus::Paid);
    let again = run(&mut db, "emma", import(ImportKind::OpenInvoices, &csv, true));
    assert_eq!(report(&again).unchanged, 1, "imported before");
    let other = csv.replace("1.190,00", "99,00");
    let e = refused(&mut db, "emma", import(ImportKind::OpenInvoices, &other, false));
    assert!(e.contains("already used"), "{e}");

    let payables = balance_of(&db, "2000");
    let csv = format!("Lieferant;Rechnungsnr;Belegdatum;Betrag\n{};V-77;2026-11-20;450.00\nNobody Ltd;V-78;2026-11-20;10.00\n", vendor.name);
    let dry = run(&mut db, "emma", import(ImportKind::OpenBills, &csv, true));
    assert!(report(&dry).rows[1].message.contains("Nobody Ltd"), "{:?}", report(&dry).rows);
    let csv = csv.lines().take(2).collect::<Vec<_>>().join("\n");
    run(&mut db, "emma", import(ImportKind::OpenBills, &csv, false));
    let bill = db.bills.iter().find(|b| b.vendor_reference == "V-77").unwrap().clone();
    assert_eq!((bill.status, bill.open_amount()), (InvoiceStatus::Posted, 450.0));
    assert!(util::same_amount(balance_of(&db, "2000") - payables, -450.0));
    run(&mut db, "emma", pay(PaymentDirection::Outgoing, bill.id, 450.0));
    assert_sound(&db);
}

#[test]
fn imports_need_the_same_rights_as_entering_the_records() {
    let mut db = demo();
    // Sales imports customers, but sets no credit limits.
    let out = run(&mut db, "lukas", import(ImportKind::Customers, "Name;Credit limit\nLead Lighting GmbH;99999\n", false));
    assert_eq!(db.customers.iter().find(|c| c.name == "Lead Lighting GmbH").unwrap().credit_limit, 0.0);
    assert!(report(&out).columns.iter().any(|c| c.column == "Credit limit" && c.note.contains("credit limits")));
    // Nor opening balances, open invoices or employees; dry runs neither.
    refused(&mut db, "lukas", import(ImportKind::OpeningBalances, "Account;Debit\n1000;5\n", true));
    refused(&mut db, "lukas", import(ImportKind::OpenBills, "Vendor;Number;Date;Amount\nX;1;2026-12-01;5\n", false));
    let e = refused(&mut db, "paul", import(ImportKind::Employees, "First name;Last name\nAnna;Berg\n", true));
    assert!(e.contains("managers and HR"), "{e}");
    // A manager imports people, but not their pay.
    let n = db.employees.len();
    let csv = "Vorname;Nachname;E-Mail;Abteilung;Jahresgehalt\nAnna;Berg;anna.berg@example.com;Imported team;80000\n";
    let out = run(&mut db, "hannah", import(ImportKind::Employees, csv, false));
    assert!(report(&out).columns.iter().any(|c| c.column == "Jahresgehalt" && c.field.is_empty()));
    let anna = db.employees.iter().find(|e| e.email == "anna.berg@example.com").unwrap().clone();
    assert_eq!(anna.salary, 0.0);
    assert!(anna.department_id.is_some_and(|d| db.get::<Department>(d).unwrap().name == "Imported team"));
    // HR does, matched by e-mail.
    run(&mut db, "felix", import(ImportKind::Employees, "E-mail;Annual salary\nanna.berg@example.com;80000\n", false));
    assert_eq!(db.employees.len(), n + 1);
    assert_eq!(db.get::<Employee>(anna.id).unwrap().salary, 80000.0);
    assert_sound(&db);
}

// ── Time off: managers decide for their team ────────────────────────────────

#[test]
fn managers_decide_the_time_off_of_their_team_only() {
    let mut db = demo();
    let hannah = db.user_by_name("hannah").unwrap().clone();
    let team = db.team_of(hannah.employee_id);
    let member = *team.iter().min().expect("hannah leads a team");
    let outsider = db.employees.iter().map(|e| e.id).find(|e| !team.contains(e) && Some(*e) != hannah.employee_id).unwrap();
    let day = util::add_days(TODAY, 60);
    let leave = |who: Id| json!({"employee_id": who, "kind": "Sick", "start_date": day, "end_date": day});
    let theirs = save(&mut db, "felix", EntityKind::LeaveRequest, leave(member));
    let other = save(&mut db, "felix", EntityKind::LeaveRequest, leave(outsider));
    let kind = EntityKind::LeaveRequest;
    assert!(db.may_approve(&hannah, kind, theirs) && db.may_reject(&hannah, kind, theirs));
    // Not offered, and refused, for someone outside the team.
    assert!(!db.may_approve(&hannah, kind, other) && !db.may_reject(&hannah, kind, other));
    let e = refused(&mut db, "hannah", Command::DecideLeave { id: other, approve: true });
    assert!(e.contains("their team"), "{e}");
    refused(&mut db, "hannah", Command::DecideLeave { id: other, approve: false });
    run(&mut db, "hannah", Command::DecideLeave { id: theirs, approve: true });
    assert_eq!(db.get::<LeaveRequest>(theirs).unwrap().status, Approval::Approved);
    // HR and administrators decide anyone's.
    let mut by_hr = db.clone();
    run(&mut by_hr, "felix", Command::DecideLeave { id: other, approve: false });
    let mut by_admin = db.clone();
    run(&mut by_admin, "admin", Command::DecideLeave { id: other, approve: false });
    // The company may let managers decide anyone's time off.
    change_settings(&mut db, |s| s.managers_approve_any_leave = true);
    assert!(db.may_approve(&hannah, kind, other));
    run(&mut db, "hannah", Command::DecideLeave { id: other, approve: true });
    assert_sound(&db);
}

// ── Inventory: stock transfers between warehouses ───────────────────────────

/// A draft transfer from the first warehouse to the second.
fn transfer(db: &Database, product: Id, quantity: f64) -> Value {
    let mut t = db.new_record(EntityKind::Transfer, TODAY);
    t["lines"] = json!([{"product_id": product, "quantity": quantity}]);
    t
}

/// A product with at least `at_least` in the first warehouse.
fn stocked_in_first_warehouse(db: &Database, at_least: f64) -> Product {
    let first = db.warehouses[0].id;
    db.products
        .iter()
        .find(|p| p.kind == ProductKind::Stockable && db.on_hand(p.id, Some(first)) >= at_least)
        .expect("stock in the first warehouse")
        .clone()
}

#[test]
fn a_transfer_moves_stock_between_warehouses_without_a_posting() {
    let mut db = demo();
    assert!(db.warehouses.len() >= 2, "the demo has two warehouses");
    let (from, to) = (db.warehouses[0].id, db.warehouses[1].id);
    let product = stocked_in_first_warehouse(&db, 5.0);
    let (here, there, total) = (db.on_hand(product.id, Some(from)), db.on_hand(product.id, Some(to)), db.on_hand(product.id, None));
    let cost = product.cost_price;
    let (entries, inventory) = (db.journal_entries.len(), db.balance_of_code("1200", None));

    // More than is there is refused, and nothing moves.
    let rec = transfer(&db, product.id, here + 1.0);
    let too_many = save(&mut db, "lea", EntityKind::Transfer, rec);
    let e = refused(&mut db, "lea", Command::CompleteTransfer { id: too_many });
    assert!(e.contains("Not enough"), "{e}");

    let rec = transfer(&db, product.id, 5.0);
    let id = save(&mut db, "lea", EntityKind::Transfer, rec);
    assert!(db.get::<Transfer>(id).unwrap().number.starts_with("TR-"));
    // Shipping is for transfers in two steps (company settings).
    refused(&mut db, "lea", Command::ShipTransfer { id });
    run(&mut db, "lea", Command::CompleteTransfer { id });
    let t = db.get::<Transfer>(id).unwrap().clone();
    assert_eq!((t.status, t.received_on.as_str()), (TransferStatus::Done, TODAY));
    assert!(util::same_amount(db.on_hand(product.id, Some(from)), here - 5.0));
    assert!(util::same_amount(db.on_hand(product.id, Some(to)), there + 5.0));
    assert!(util::same_amount(db.on_hand(product.id, None), total));
    // At the average cost, which stays; nothing is posted.
    let moves: Vec<&StockMove> = db.stock_moves.iter().filter(|m| m.reference == t.number).collect();
    assert_eq!(moves.len(), 2);
    assert!(moves.iter().all(|m| m.kind == MoveKind::Transfer && m.unit_cost == cost));
    assert_eq!(db.get::<Product>(product.id).unwrap().cost_price, cost);
    assert_eq!((db.journal_entries.len(), db.balance_of_code("1200", None)), (entries, inventory));

    // Done: locked, and taken back by a counter-transfer.
    let cmd = edited(&db, EntityKind::Transfer, id, "notes", json!("Changed afterwards"));
    refused(&mut db, "lea", cmd);
    refused(&mut db, "lea", Command::Delete { kind: EntityKind::Transfer, id });
    refused(&mut db, "lea", Command::CompleteTransfer { id });
    let back = run(&mut db, "lea", Command::ReverseTransfer { id }).id.unwrap();
    let counter = db.get::<Transfer>(back).unwrap().clone();
    assert_eq!(
        (counter.status, counter.from_warehouse_id, counter.to_warehouse_id, counter.reverses_id),
        (TransferStatus::Done, Some(to), Some(from), Some(id))
    );
    assert_eq!(db.get::<Transfer>(id).unwrap().reversed_by_id, Some(back));
    assert!(util::same_amount(db.on_hand(product.id, Some(from)), here));
    assert!(util::same_amount(db.on_hand(product.id, Some(to)), there));
    refused(&mut db, "lea", Command::ReverseTransfer { id });

    // Into the same warehouse it comes from: refused.
    let mut same = transfer(&db, product.id, 1.0);
    same["to_warehouse_id"] = json!(from);
    refused(&mut db, "lea", Command::Save { kind: EntityKind::Transfer, record: same });
    // Roles without inventory cannot move stock.
    refused(&mut db, "paul", Command::CompleteTransfer { id: too_many });
    assert_eq!((db.journal_entries.len(), db.balance_of_code("1200", None)), (entries, inventory));
    assert_sound(&db);
}

#[test]
fn transfers_in_two_steps_show_goods_in_transit() {
    let mut db = demo();
    change_settings(&mut db, |s| s.transfers_in_transit = true);
    let (from, to) = (db.warehouses[0].id, db.warehouses[1].id);
    let product = stocked_in_first_warehouse(&db, 4.0);
    let (here, there, total) = (db.on_hand(product.id, Some(from)), db.on_hand(product.id, Some(to)), db.on_hand(product.id, None));

    let rec = transfer(&db, product.id, 4.0);
    let id = save(&mut db, "lea", EntityKind::Transfer, rec);
    let e = refused(&mut db, "lea", Command::CompleteTransfer { id });
    assert!(e.contains("Ship"), "{e}");
    run(&mut db, "lea", Command::ShipTransfer { id });
    assert_eq!(db.get::<Transfer>(id).unwrap().status, TransferStatus::InTransit);
    assert!(util::same_amount(db.on_hand(product.id, Some(from)), here - 4.0));
    assert!(util::same_amount(db.on_hand(product.id, Some(to)), there), "not arrived yet");
    assert!(util::same_amount(db.in_transit(product.id), 4.0));
    assert!(util::same_amount(db.on_hand(product.id, None), total), "goods in transit are still the company's");
    let row = db.stock_levels().into_iter().find(|r| r.product_id == product.id).unwrap();
    assert!(util::same_amount(row.in_transit, 4.0) && util::same_amount(row.total, total));
    assert_sound(&db);

    // Received: in the other warehouse.
    let mut received = db.clone();
    run(&mut received, "lea", Command::CompleteTransfer { id });
    assert!(util::same_amount(received.on_hand(product.id, Some(to)), there + 4.0));
    assert!(util::same_amount(received.in_transit(product.id), 0.0));
    assert_sound(&received);

    // Or taken back: in the first warehouse again, and cancelled.
    run(&mut db, "lea", Command::ReverseTransfer { id });
    assert_eq!(db.get::<Transfer>(id).unwrap().status, TransferStatus::Cancelled);
    assert!(util::same_amount(db.on_hand(product.id, Some(from)), here));
    assert!(util::same_amount(db.in_transit(product.id), 0.0));
    refused(&mut db, "lea", Command::CompleteTransfer { id });

    // A transfer on its way is still received after switching back to one step.
    let rec = transfer(&db, product.id, 1.0);
    let next = save(&mut db, "lea", EntityKind::Transfer, rec);
    run(&mut db, "lea", Command::ShipTransfer { id: next });
    change_settings(&mut db, |s| s.transfers_in_transit = false);
    run(&mut db, "lea", Command::CompleteTransfer { id: next });
    assert!(util::same_amount(db.on_hand(product.id, Some(to)), there + 1.0));
    assert_sound(&db);
}

// ── Document numbers, credit notes, expense payouts, protected books ────────

fn service_line(price: f64) -> Value {
    json!({"product_id": null, "description": "Consulting", "quantity": 1.0, "unit_price": price, "discount_pct": 0.0, "tax_rate": 19.0})
}

fn draft_invoice(db: &mut Database, price: f64) -> Id {
    let customer = db.customers[0].id;
    save(db, "emma", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": [service_line(price)]}))
}

/// A posted vendor bill (or, with `credits`, a vendor credit note) of `price` plus 19 % VAT.
fn vendor_document(db: &mut Database, price: f64, credit_note: bool, credits: Option<Id>) -> Id {
    let vendor = db.vendors[0].id;
    let reference = format!("V-{}-{price}", db.bills.len());
    let id = save(db, "emma", EntityKind::Bill, json!({"vendor_id": vendor, "date": TODAY, "due_date": TODAY, "vendor_reference": reference,
        "credit_note": credit_note, "credits_bill_id": credits, "lines": [service_line(price)]}));
    run(db, "emma", Command::PostBill { id });
    id
}

#[test]
fn documents_are_numbered_when_posted_in_the_company_format() {
    let mut db = demo();
    let settings = Settings { invoice_number_format: "INV-{YYYY}".into(), ..db.settings.clone() };
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings });
    assert!(e.contains("{seq}"), "{e}");
    change_settings(&mut db, |s| s.invoice_number_format = "R{YY}-{seq:4}".into());
    let first = draft_invoice(&mut db, 100.0);
    let second = draft_invoice(&mut db, 200.0);
    assert!(db.get::<Invoice>(first).unwrap().number.is_empty(), "a draft has no number yet");
    assert_eq!(db.get::<Invoice>(first).unwrap().title(), format!("Draft #{first}"));
    // Numbered in the order they are posted, one after the other.
    let next = db.preview_doc_number(DocSeq::Invoice, TODAY);
    assert!(next.starts_with("R26-"), "{next}");
    run(&mut db, "emma", Command::PostInvoice { id: second });
    assert_eq!(db.get::<Invoice>(second).unwrap().number, next);
    let next = db.preview_doc_number(DocSeq::Invoice, TODAY);
    run(&mut db, "emma", Command::PostInvoice { id: first });
    assert_eq!(db.get::<Invoice>(first).unwrap().number, next);
    assert_ne!(db.get::<Invoice>(first).unwrap().number, db.get::<Invoice>(second).unwrap().number);
    // A draft that is deleted never used a number.
    let gone = draft_invoice(&mut db, 50.0);
    let after = db.preview_doc_number(DocSeq::Invoice, TODAY);
    run(&mut db, "emma", Command::Delete { kind: EntityKind::Invoice, id: gone });
    assert_eq!(db.preview_doc_number(DocSeq::Invoice, TODAY), after);
    // Bills and vendor credit notes have their own sequences.
    let bill = vendor_document(&mut db, 80.0, false, None);
    assert!(db.get::<Bill>(bill).unwrap().number.starts_with("BILL-2026-"));
    let credit = vendor_document(&mut db, 10.0, true, Some(bill));
    assert!(db.get::<Bill>(credit).unwrap().number.starts_with("VC-2026-"));
    assert_sound(&db);
}

#[test]
fn cancelling_a_posted_invoice_issues_a_numbered_credit_note() {
    let mut db = demo();
    let invoice = draft_invoice(&mut db, 500.0);
    // A draft is cancelled without a credit note.
    let draft = draft_invoice(&mut db, 10.0);
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::Invoice, id: draft });
    assert!(db.get::<Invoice>(draft).unwrap().credit_note.is_empty());

    run(&mut db, "emma", Command::PostInvoice { id: invoice });
    let receivables = db.balance_of_code("1100", None);
    let expected = db.preview_doc_number(DocSeq::CreditNote, TODAY);
    let out = run(&mut db, "admin", Command::Cancel { kind: EntityKind::Invoice, id: invoice });
    let inv = db.get::<Invoice>(invoice).unwrap().clone();
    assert_eq!((inv.status, inv.credit_note.as_str(), inv.credit_note_date.as_str()), (InvoiceStatus::Cancelled, expected.as_str(), TODAY));
    assert!(expected.starts_with("CN-2026-") && out.message.contains(&expected), "{}", out.message);
    assert!(util::same_amount(db.balance_of_code("1100", None) - receivables, -595.0));
    // The next credit note gets the next number, also for a return.
    assert_ne!(db.preview_doc_number(DocSeq::CreditNote, TODAY), expected);
    assert_sound(&db);
}

#[test]
fn a_credit_note_without_goods_lowers_what_the_customer_owes() {
    let mut db = demo();
    let customer = db.customers[0].id;
    let mut line = service_line(100.0);
    line["quantity"] = json!(10.0);
    let invoice = save(&mut db, "emma", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": [line]}));
    run(&mut db, "emma", Command::PostInvoice { id: invoice });
    let receivables = db.balance_of_code("1100", None);
    let moves = db.stock_moves.len();

    // Two hours were not delivered: 200 plus VAT.
    let mut credited = service_line(100.0);
    credited["quantity"] = json!(2.0);
    let rec = json!({"customer_id": customer, "invoice_id": invoice, "date": TODAY, "credit_only": true, "restock": true,
        "reason": "Service not delivered", "lines": [credited]});
    let ret = save(&mut db, "lukas", EntityKind::ReturnOrder, rec);
    let r = db.get::<ReturnOrder>(ret).unwrap();
    assert!(!r.restock && r.lines.iter().all(|l| l.source_line.is_none()), "nothing comes back into stock");
    refused(&mut db, "lukas", Command::ReceiveReturn { id: ret });
    let out = run(&mut db, "emma", Command::CreditReturn { id: ret });
    let r = db.get::<ReturnOrder>(ret).unwrap().clone();
    assert!(r.credit_number.starts_with("CN-2026-") && out.message.contains(&r.credit_number), "{}", out.message);
    assert!(util::same_amount(r.credit_applied, 238.0) && r.customer_credit == 0.0, "{r:?}");
    assert!(util::same_amount(db.get::<Invoice>(invoice).unwrap().open_amount(), 952.0));
    assert!(util::same_amount(db.balance_of_code("1100", None) - receivables, -238.0));
    assert_eq!(db.stock_moves.len(), moves);
    refused(&mut db, "emma", Command::CreditReturn { id: ret });
    assert_sound(&db);
}

#[test]
fn vendor_credit_notes_settle_bills_and_are_refunded() {
    let mut db = demo();
    let first = vendor_document(&mut db, 1_000.0, false, None);
    let second = vendor_document(&mut db, 200.0, false, None);
    let payables = db.balance_of_code("2000", None);
    let input_vat = db.balance_of_code("1400", None);

    // A credit note bigger than the bill: the bill is settled, the rest kept.
    let credit = vendor_document(&mut db, 1_100.0, true, Some(first));
    let b = db.get::<Bill>(first).unwrap().clone();
    assert_eq!(b.status, InvoiceStatus::Paid);
    assert!(util::same_amount(b.credited, 1_190.0));
    let c = db.get::<Bill>(credit).unwrap().clone();
    assert_eq!(c.status, InvoiceStatus::Partial);
    assert!(util::same_amount(c.credit_left(), 119.0) && c.open_amount() == 0.0);
    assert!(util::same_amount(db.balance_of_code("1450", None), 119.0));
    assert!(util::same_amount(db.balance_of_code("2000", None) - payables, -1_190.0), "the bill is no longer owed");
    assert!(util::same_amount(db.balance_of_code("1400", None) - input_vat, -209.0), "input VAT goes down");
    assert_sound(&db);

    // The rest is set against the other open bill.
    run(&mut db, "emma", Command::SettleVendorCredit { id: credit, refund: false, bank: String::new() });
    assert!(util::same_amount(db.get::<Bill>(second).unwrap().open_amount(), 119.0));
    assert_eq!(db.get::<Bill>(credit).unwrap().status, InvoiceStatus::Paid);
    assert!(util::same_amount(db.balance_of_code("1450", None), 0.0));
    refused(&mut db, "emma", Command::SettleVendorCredit { id: credit, refund: true, bank: String::new() });
    refused(&mut db, "emma", Command::Cancel { kind: EntityKind::Bill, id: credit });
    refused(&mut db, "emma", Command::SettleVendorCredit { id: second, refund: false, bank: String::new() });

    // A credit note on its own, paid back by the vendor.
    let bank = db.balance_of_code("1000", None);
    let alone = vendor_document(&mut db, 50.0, true, None);
    assert!(util::same_amount(db.balance_of_code("1450", None), 59.5));
    run(&mut db, "emma", Command::SettleVendorCredit { id: alone, refund: true, bank: String::new() });
    assert!(util::same_amount(db.balance_of_code("1000", None) - bank, 59.5));
    assert!(util::same_amount(db.balance_of_code("1450", None), 0.0));
    assert_eq!(db.get::<Bill>(alone).unwrap().status, InvoiceStatus::Paid);
    // A bill below zero points to the credit note.
    let vendor = db.vendors[0].id;
    let record = json!({"vendor_id": vendor, "date": TODAY, "due_date": TODAY, "lines": [service_line(-5.0)]});
    let e = refused(&mut db, "emma", Command::Save { kind: EntityKind::Bill, record });
    assert!(e.contains("vendor credit note"), "{e}");
    assert_sound(&db);
}

#[test]
fn approved_expense_claims_are_paid_out_separately_or_with_the_salaries() {
    let mut db = demo();
    let paul = db.user_by_name("paul").unwrap().employee_id;
    let claim = |db: &mut Database, amount: f64| {
        save(db, "paul", EntityKind::ExpenseClaim, json!({"employee_id": paul, "date": TODAY, "amount": amount, "category": "Travel", "description": "Trip"}))
    };
    let pay_claim = |id: Id| Command::PayExpenses { ids: vec![id], date: String::new() };
    let first = claim(&mut db, 80.0);
    refused(&mut db, "emma", pay_claim(first));
    run(&mut db, "felix", Command::DecideExpense { id: first, approve: true });
    let (owed, bank) = (db.balance_of_code("2400", None), db.balance_of_code("1000", None));
    run(&mut db, "emma", pay_claim(first));
    assert_eq!(db.get::<ExpenseClaim>(first).unwrap().paid_on, TODAY);
    assert!(util::same_amount(db.balance_of_code("2400", None) - owed, -80.0), "the employee is owed nothing more");
    assert!(util::same_amount(db.balance_of_code("1000", None) - bank, -80.0));
    refused(&mut db, "emma", pay_claim(first));
    refused(&mut db, "paul", pay_claim(first));
    assert_sound(&db);

    // Paid with the next salaries, when the company pays claims so.
    change_settings(&mut db, |s| s.expense_payout = ExpensePayout::WithSalaries);
    let second = claim(&mut db, 45.5);
    run(&mut db, "felix", Command::DecideExpense { id: second, approve: true });
    run(&mut db, "felix", Command::RunPayroll { period: "2026-12".into() });
    assert!(db.claims_with_salaries(util::AccountingPeriod::parse("2026-12").unwrap()).iter().any(|c| c.id == second));
    let out = run(&mut db, "emma", Command::PayPayroll { period: "2026-12".into() });
    assert!(out.message.contains("expense claim"), "{}", out.message);
    assert!(!db.get::<ExpenseClaim>(second).unwrap().paid_on.is_empty());
    assert!(db.expense_claims.iter().all(|c| !c.to_pay() || c.date.as_str() > "2026-12-31"));
    assert_sound(&db);
}

#[test]
fn posted_books_are_replaced_only_when_the_company_name_is_typed() {
    let mut db = demo();
    assert!(!db.replacing_needs_name(), "the untouched demo is replaced without the name");
    let cmd = edited(&db, EntityKind::Customer, db.customers[0].id, "notes", json!("Called back"));
    run(&mut db, "admin", cmd);
    assert!(db.replacing_needs_name());
    let name = db.settings.company_name.clone();
    let e = refused(&mut db, "admin", Command::ClearAll { confirm: String::new() });
    assert!(e.contains(&name), "{e}");
    refused(&mut db, "admin", Command::ClearAll { confirm: "something else".into() });
    let backup = db.clone();
    refused(&mut db, "admin", Command::Import { data: Box::new(backup.clone()), confirm: String::new() });
    let mut restored = db.clone();
    run(&mut restored, "admin", Command::Import { data: Box::new(backup), confirm: name.to_uppercase() });

    let mut relaxed = db.clone();
    change_settings(&mut relaxed, |s| s.allow_start_fresh_with_postings = true);
    run(&mut relaxed, "admin", Command::ClearAll { confirm: String::new() });
    run(&mut db, "admin", Command::ClearAll { confirm: name });
    assert!(db.customers.is_empty());
}

#[test]
fn documents_of_posted_records_stay_with_the_books() {
    let mut db = demo();
    let invoice = draft_invoice(&mut db, 70.0);
    let scan = received("signed.pdf", DocCategory::Other, b"%PDF-1.4 signed invoice");
    let on_draft = run(&mut db, "emma", Command::Attach { kind: EntityKind::Invoice, id: invoice, file: scan.clone() }).id.unwrap();
    run(&mut db, "emma", Command::Delete { kind: EntityKind::Attachment, id: on_draft });
    let doc = run(&mut db, "emma", Command::Attach { kind: EntityKind::Invoice, id: invoice, file: scan }).id.unwrap();
    run(&mut db, "emma", Command::PostInvoice { id: invoice });
    let e = refused(&mut db, "emma", Command::Delete { kind: EntityKind::Attachment, id: doc });
    assert!(e.contains("kept with the books"), "{e}");
    refused(&mut db, "admin", Command::Delete { kind: EntityKind::Attachment, id: doc });
    change_settings(&mut db, |s| s.admins_delete_posted_documents = true);
    refused(&mut db, "emma", Command::Delete { kind: EntityKind::Attachment, id: doc });
    run(&mut db, "admin", Command::Delete { kind: EntityKind::Attachment, id: doc });
    assert_sound(&db);
}

// ── E-mail, notifications, history and sign-in rules ────────────────────────

fn account(db: &Database, name: &str) -> User {
    db.user_by_name(name).expect("a demo user").clone()
}

#[test]
fn saves_keep_a_history_of_the_changed_fields_hiding_what_the_reader_may_not_see() {
    let mut db = demo();
    let emp = db.employees[0].id;
    let salary = db.get_value(EntityKind::Employee, emp).unwrap()["salary"].as_f64().unwrap_or(0.0);
    let cmd = edited(&db, EntityKind::Employee, emp, "salary", json!(salary + 250.0));
    run(&mut db, "admin", cmd);
    let last = db.audit_log.last().unwrap().clone();
    assert_eq!(last.entity_id, Some(emp));
    let change = last.changes.iter().find(|c| c.field == "salary").expect("the salary change is recorded");
    assert_ne!(change.old, change.new);
    assert!(last.changes.iter().all(|c| c.field != "id" && c.field != "first_name"), "only changed fields: {:?}", last.changes);

    let admin = account(&db, "admin");
    let full = db.history_for(&admin, EntityKind::Employee, emp, &db.audit_log);
    assert_eq!(full.first().map(|a| a.id), Some(last.id), "newest first");
    if !db.hidden_fields(&admin, EntityKind::Employee, Some(emp)).contains(&"salary") {
        assert!(full[0].changes.iter().any(|c| c.field == "salary" && c.new != HIDDEN_VALUE));
    }
    // Someone who sees the employee but not pay sees that it changed, not the amounts.
    let viewer = db.users.iter().find(|u| u.role.sees(EntityKind::Employee) && db.hidden_fields(u, EntityKind::Employee, Some(emp)).contains(&"salary")).cloned();
    if let Some(v) = viewer {
        let seen = db.history_for(&v, EntityKind::Employee, emp, &db.audit_log);
        let c = seen[0].changes.iter().find(|c| c.field == "salary").unwrap();
        assert_eq!((c.old.as_str(), c.new.as_str()), (HIDDEN_VALUE, HIDDEN_VALUE));
    }
    // A role without employees gets no history of them at all.
    if let Some(u) = db.users.iter().find(|u| !u.role.sees(EntityKind::Employee)).cloned() {
        assert!(db.history_for(&u, EntityKind::Employee, emp, &db.audit_log).is_empty());
    }
}

#[test]
fn documents_are_sent_by_e_mail_and_noted_on_the_record() {
    let mut db = demo();
    let invoice = draft_invoice(&mut db, 120.0);
    let send = |subject: &str, to: &str| Command::SendDocument {
        doc: DocMail::Invoice,
        id: invoice,
        to: to.into(),
        cc: String::new(),
        subject: subject.into(),
        body: "Please find the invoice attached.".into(),
        attachment: "<html><body>Invoice</body></html>".into(),
    };
    let e = refused(&mut db, "emma", send("Invoice", "billing@customer.example"));
    assert!(e.contains("draft"), "{e}");
    run(&mut db, "emma", Command::PostInvoice { id: invoice });

    let draft = db.document_mail(DocMail::Invoice, invoice, "Emma Hoffmann").unwrap();
    let number = db.get::<Invoice>(invoice).unwrap().number.clone();
    assert!(draft.subject.contains(&number), "{}", draft.subject);
    assert!(!draft.body.contains('{'), "every placeholder is filled in: {}", draft.body);
    assert!(draft.attachment_name.ends_with(".html"));

    refused(&mut db, "emma", send("Invoice", "not an address"));
    refused(&mut db, "emma", send("Invoice\nBcc: everybody@example.com", "billing@customer.example"));
    refused(&mut db, "emma", send("", "billing@customer.example"));
    refused(&mut db, "paul", send("Invoice", "billing@customer.example"));
    let reminder = Command::SendDocument {
        doc: DocMail::Reminder,
        id: invoice,
        to: "billing@customer.example".into(),
        cc: String::new(),
        subject: "Reminder".into(),
        body: String::new(),
        attachment: String::new(),
    };
    let e = refused(&mut db, "emma", reminder);
    assert!(e.contains("not overdue"), "{e}");

    let activities = db.activities.len();
    let out = run(&mut db, "emma", send(&draft.subject, "billing@customer.example"));
    assert!(out.message.contains("billing@customer.example"), "{}", out.message);
    assert_eq!(db.activities.len(), activities + 1, "an e-mail activity for the customer");
    assert_eq!(db.activities.last().unwrap().kind, ActivityKind::Email);
    assert!(db.audit_log.last().unwrap().action.contains("E-mail"));
    assert_sound(&db);
}

#[test]
fn notifications_follow_rights_and_each_persons_choices() {
    let mut db = demo();
    let invoice = draft_invoice(&mut db, 90.0);
    run(&mut db, "emma", Command::PostInvoice { id: invoice });
    let later = "2027-01-20";
    let emma = account(&db, "emma");
    assert!(db.notifications_for(&emma, later).iter().any(|n| n.kind == NoticeKind::Overdue), "finance hears about overdue invoices");
    assert!(db.reminders_due(later).iter().any(|i| i.id == invoice));
    let lukas = account(&db, "lukas");
    assert!(db.notifications_for(&lukas, later).iter().all(|n| n.kind != NoticeKind::Overdue), "sales does not");

    // Off: nothing of that kind. By e-mail: in the daily e-mail.
    let mut prefs = emma.notify.clone();
    prefs.set(NoticeKind::Overdue, NotifyMode::Off);
    run(&mut db, "emma", Command::SetNotifyPrefs { prefs: prefs.clone() });
    let emma = account(&db, "emma");
    assert!(db.notifications_for(&emma, later).iter().all(|n| n.kind != NoticeKind::Overdue));
    assert!(db.digest_for(&emma, later).is_none_or(|(_, body)| !body.contains("overdue")));
    prefs.set(NoticeKind::Overdue, NotifyMode::Digest);
    run(&mut db, "emma", Command::SetNotifyPrefs { prefs });
    let emma = account(&db, "emma");
    assert!(emma.notify.wants_digest());
    let (subject, body) = db.digest_for(&emma, later).expect("a daily e-mail");
    assert!(subject.contains("waiting") && body.contains("overdue"), "{subject}\n{body}");
    // Everybody keeps their own choices: paul's are untouched.
    assert_eq!(account(&db, "paul").notify, NotifyPrefs::default());
}

#[test]
fn company_rules_for_passwords_and_two_factor_sign_in() {
    let mut db = demo();
    let paul = account(&db, "paul").id;
    change_settings(&mut db, |s| {
        s.security.password_min_length = 12;
        s.security.password_mixed = true;
        s.security.password_max_age_days = 90;
        s.security.two_factor = TwoFactorRule::FinanceAndHr;
    });
    let set = |password: &str| Command::SetPassword { user_id: paul, password: password.into() };
    assert!(refused(&mut db, "admin", set("Short-12345")).contains("12"));
    assert!(refused(&mut db, "admin", set("longbutplainpassword")).contains("digit"));
    run(&mut db, "admin", set("Longer-Password-2026"));
    let p = account(&db, "paul");
    assert_eq!(p.password_set_on, TODAY);
    assert!(!db.password_expired(&p, TODAY));
    assert!(db.password_expired(&p, "2027-03-31"), "older than 90 days");

    assert!(db.needs_two_factor(&account(&db, "emma")));
    assert!(db.needs_two_factor(&account(&db, "felix")));
    assert!(!db.needs_two_factor(&account(&db, "lukas")));

    // Settings that cannot work are refused.
    let mut bad = db.settings.clone();
    bad.jobs.run_time = "25:00".into();
    refused(&mut db, "admin", Command::UpdateSettings { settings: bad });
    let mut bad = db.settings.clone();
    bad.security.password_min_length = 4;
    refused(&mut db, "admin", Command::UpdateSettings { settings: bad });
}

#[test]
fn the_server_runs_its_daily_jobs_as_the_system_user() {
    let mut db = demo();
    assert!(DailyJob::Depreciation.command(&db, TODAY).is_none(), "only on the first day of a month");
    assert!(DailyJob::Depreciation.command(&db, "2027-01-01").is_some());
    assert!(DailyJob::Digests.command(&db, TODAY).is_none(), "e-mails are sent by the server");
    let mut settings = db.settings.clone();
    settings.jobs.bill_contracts = true;
    let cmd = || Command::UpdateSettings { settings: settings.clone() };
    refused(&mut db, "paul", cmd());
    db.execute_system(Envelope { user: "system".into(), now: format!("{TODAY}T06:00:00"), cmd: cmd() }).expect("the server may");
    assert!(db.settings.jobs.bill_contracts);
    assert_eq!(db.audit_log.last().unwrap().user, "system");
    assert_sound(&db);
}

// ── People: employment history, time off, working time, leavers ────────────

fn staff_id(db: &Database, user: &str) -> Id {
    db.user_by_name(user).and_then(|u| u.employee_id).expect("the user is an employee")
}

fn time_off(db: &mut Database, user: &str, employee: Id, kind: &str, from: &str, to: &str, extra: Value) -> Id {
    let mut record = json!({"employee_id": employee, "kind": kind, "start_date": from, "end_date": to});
    if let (Some(r), Some(more)) = (record.as_object_mut(), extra.as_object()) {
        r.extend(more.clone());
    }
    save(db, user, EntityKind::LeaveRequest, record)
}

#[test]
fn a_dated_raise_is_paid_from_its_day() {
    let mut before = demo();
    let mut after = demo();
    let paul = staff_id(&before, "paul");
    let old = before.get::<Employee>(paul).unwrap().salary;
    // From 17 December: 15 of the 31 days at the new salary.
    save(&mut after, "felix", EntityKind::Employment, json!({"employee_id": paul, "valid_from": "2026-12-17", "salary": old + 12_000.0, "reason": "Raise"}));
    assert_eq!(after.get::<Employee>(paul).unwrap().salary, old, "a raise still ahead does not change today's salary");
    refused(&mut after, "hannah", Command::Save { kind: EntityKind::Employment, record: json!({"employee_id": paul, "valid_from": "2026-12-20", "salary": 1.0}) });
    for db in [&mut before, &mut after] {
        run(db, "felix", Command::RunPayroll { period: "2026-12".into() });
    }
    let gross = |db: &Database| db.payslips.iter().find(|p| p.employee_id == Some(paul) && p.period == "2026-12").expect("Paul's payslip").gross;
    let extra = gross(&after) - gross(&before);
    assert!((extra - 12_000.0 * 15.0 / 372.0).abs() < 0.05, "paid {extra} more");
    assert_sound(&after);

    // A change that has started shows on the employee at once.
    save(&mut after, "felix", EntityKind::Employment, json!({"employee_id": paul, "valid_from": "2026-12-01", "job_title": "Lead engineer"}));
    assert_eq!(after.get::<Employee>(paul).unwrap().job_title, "Lead engineer");
    // Changing the employee itself starts a new entry this month.
    let mia = staff_id(&after, "mia");
    let salary = after.get::<Employee>(mia).unwrap().salary + 1_000.0;
    let cmd = edited(&after, EntityKind::Employee, mia, "salary", json!(salary));
    run(&mut after, "felix", cmd);
    assert!(after.employment_of(mia).iter().any(|x| x.valid_from == "2026-12-01" && x.salary == salary), "{:?}", after.employment_of(mia));
    // Managers see the history of their people without the pay.
    let hannah = after.user_by_name("hannah").unwrap().clone();
    assert!(after.view_for(Some(&hannah)).employments.iter().all(|x| x.salary == 0.0));
    let felix = after.user_by_name("felix").unwrap().clone();
    assert!(after.view_for(Some(&felix)).employments.iter().any(|x| x.salary > 0.0));
}

#[test]
fn time_off_counts_working_days_without_public_holidays() {
    let mut db = demo();
    assert_eq!(db.settings.hr.holiday_region, "DE-BE");
    // Emma (finance) files her own time off: every role with the HR module may.
    let emma = staff_id(&db, "emma");
    let days = |db: &Database, id: Id| db.get::<LeaveRequest>(id).unwrap().days;
    // Good Friday and Easter Monday are not counted.
    let easter = time_off(&mut db, "emma", emma, "Vacation", "2027-03-22", "2027-04-02", json!({}));
    assert_eq!(days(&db, easter), 8.0);
    // Starting at noon takes half a day less.
    let noon = time_off(&mut db, "emma", emma, "Vacation", "2027-04-12", "2027-04-16", json!({"half_day_start": true}));
    assert_eq!(days(&db, noon), 4.5);
    // New Year's Day is a public holiday, New Year's Eve a company half day.
    let new_year = time_off(&mut db, "emma", emma, "Vacation", "2026-12-28", "2027-01-01", json!({}));
    assert_eq!(days(&db, new_year), 3.5);
    // Only days off: nothing to request.
    let e = refused(&mut db, "emma", Command::Save { kind: EntityKind::LeaveRequest, record: json!({"employee_id": emma, "kind": "Vacation", "start_date": "2027-01-09", "end_date": "2027-01-10"}) });
    assert!(e.contains("days off"), "{e}");
    // HR may count the days by hand; the employee may not.
    let by_hand = json!({"employee_id": emma, "kind": "Other", "start_date": "2027-05-03", "end_date": "2027-05-07", "manual_days": true, "days": 2.0});
    refused(&mut db, "emma", Command::Save { kind: EntityKind::LeaveRequest, record: by_hand.clone() });
    let id = save(&mut db, "felix", EntityKind::LeaveRequest, by_hand);
    assert_eq!(days(&db, id), 2.0);
    // Without public holidays Easter counts in full.
    let mut none = db.clone();
    change_settings(&mut none, |s| s.hr.holiday_region = String::new());
    let id = time_off(&mut none, "emma", emma, "Vacation", "2027-06-07", "2027-06-18", json!({}));
    assert_eq!(days(&none, id), 10.0);
    assert_eq!(none.holiday_list("", 2027).iter().filter(|h| !h.2).count(), 0, "only the company's half days are left");
    assert!(db.holiday_list("DE-BE", 2027).iter().any(|h| h.0 == "2027-03-08"), "Women's Day is a holiday in Berlin");
    assert_sound(&db);
}

#[test]
fn leave_policies_carry_over_expire_accrue_and_stop_at_zero() {
    let mut db = demo();
    let id = save(&mut db, "admin", EntityKind::Employee, json!({"first_name": "Tara", "last_name": "Test", "hire_date": "2025-07-01", "annual_leave_days": 24.0, "salary": 48_000.0}));
    let on = |db: &Database, day: &str| db.leave_balance(id, LeaveKind::Vacation, 2026, day).expect("a vacation policy");
    // Half a year in 2025: 12 days, of which at most 5 carry over to March.
    let march = on(&db, "2026-03-01");
    assert_eq!((march.entitlement, march.carried, march.left), (24.0, 5.0, 29.0));
    // Two days in February use up carried days first; the other 3 expire.
    let feb = time_off(&mut db, "admin", id, "Vacation", "2026-02-02", "2026-02-03", json!({}));
    run(&mut db, "felix", Command::DecideLeave { id: feb, approve: true });
    let april = on(&db, "2026-04-01");
    assert_eq!((april.expired, april.taken, april.left), (3.0, 2.0, 24.0));
    // A twelfth each month.
    let mut monthly = db.clone();
    change_settings(&mut monthly, |s| s.hr.leave_policies[0].accrual = Accrual::Monthly);
    assert_eq!(on(&monthly, "2026-03-15").accrued, 6.0);
    // More than is left is refused, unless the policy allows minus days.
    let long = time_off(&mut db, "admin", id, "Vacation", "2027-06-01", "2027-07-16", json!({}));
    let e = refused(&mut db, "felix", Command::DecideLeave { id: long, approve: true });
    assert!(e.contains("left"), "{e}");
    change_settings(&mut db, |s| s.hr.leave_policies[0].allow_negative = true);
    run(&mut db, "felix", Command::DecideLeave { id: long, approve: true });
    assert!(db.leave_balance(id, LeaveKind::Vacation, 2027, "2027-12-31").unwrap().left < 0.0);
    // Policies are checked when saved.
    let mut bad = db.settings.clone();
    bad.hr.leave_policies.push(bad.hr.leave_policies[0].clone());
    refused(&mut db, "admin", Command::UpdateSettings { settings: bad });
}

#[test]
fn time_off_in_lieu_needs_overtime() {
    let mut db = demo();
    let paul = staff_id(&db, "paul");
    let balance = db.overtime(paul, TODAY).expect("Paul records his hours").balance;
    assert!(balance > 0.0 && balance < 8.0, "overtime {balance}");
    let day = time_off(&mut db, "paul", paul, "TimeInLieu", "2027-01-05", "2027-01-05", json!({}));
    let e = refused(&mut db, "admin", Command::DecideLeave { id: day, approve: true });
    assert!(e.contains("overtime"), "{e}");
    let half = time_off(&mut db, "paul", paul, "TimeInLieu", "2027-01-06", "2027-01-06", json!({"half_day_end": true}));
    run(&mut db, "admin", Command::DecideLeave { id: half, approve: true });
    change_settings(&mut db, |s| s.hr.allow_negative_overtime = true);
    run(&mut db, "admin", Command::DecideLeave { id: day, approve: true });
    // Hours are entered for oneself, or by HR and managers for their people.
    let other = staff_id(&db, "mia");
    refused(&mut db, "paul", Command::Save { kind: EntityKind::Attendance, record: json!({"employee_id": other, "date": TODAY, "hours": 8.0}) });
    save(&mut db, "paul", EntityKind::Attendance, json!({"employee_id": paul, "date": "2026-12-12", "clock_in": "08:00", "clock_out": "17:30", "break_minutes": 30}));
    assert_sound(&db);
}

#[test]
fn a_leaver_gets_a_checklist_their_vacation_paid_and_loses_access() {
    let mut db = demo();
    let lea = staff_id(&db, "lea");
    let termination = json!({"employee_id": lea, "notice_date": "2026-11-01", "exit_date": "2026-12-10", "reason": "Resignation", "initiated_by": "Employee", "rehire": "Yes", "notes": "Moves abroad"});
    refused(&mut db, "hannah", Command::Save { kind: EntityKind::Termination, record: termination.clone() });
    let id = save(&mut db, "felix", EntityKind::Termination, termination);
    let t = db.get::<Termination>(id).unwrap().clone();
    assert_eq!(t.checklist_on, TODAY);
    assert!(t.leave_days_left > 0.0, "vacation left: {}", t.leave_days_left);
    let e = db.get::<Employee>(lea).unwrap();
    assert_eq!((e.exit_date.as_str(), e.status), ("2026-12-10", EmployeeStatus::Terminated));
    let name = e.full_name();
    let tasks = db.tasks.iter().filter(|x| x.title.contains(&name)).count();
    assert!(tasks >= db.settings.hr.offboarding_checklist.lines().count(), "{tasks} offboarding tasks");
    // Her sign-in has ended.
    assert!(!db.user_by_name("lea").unwrap().active);
    refused(&mut db, "lea", Command::Save { kind: EntityKind::Attendance, record: json!({"employee_id": lea, "date": "2026-12-09", "hours": 8.0}) });
    // Only HR sees why and whether she would be hired again.
    for user in ["hannah", "lea", "paul"] {
        let u = db.user_by_name(user).unwrap().clone();
        assert!(db.view_for(Some(&u)).terminations.iter().all(|t| t.notes.is_empty() && t.rehire == Rehire::Unknown), "{user}");
    }
    // The last salary pays the vacation left.
    run(&mut db, "felix", Command::RunPayroll { period: "2026-12".into() });
    let slip = db.payslips.iter().find(|p| p.employee_id == Some(lea) && p.period == "2026-12").expect("a last payslip");
    assert!(slip.details.iter().any(|l| l.name.starts_with("Vacation not taken") && l.amount > 0.0), "{:?}", slip.details);
    // Recorded once per person.
    refused(&mut db, "felix", Command::Save { kind: EntityKind::Termination, record: json!({"employee_id": lea, "exit_date": "2026-12-31"}) });
}

#[test]
fn certificates_that_run_out_or_are_missing_are_flagged() {
    let mut db = demo();
    let alerts = db.certificate_alerts(TODAY);
    assert!(alerts.iter().any(|a| a.expired), "the demo has an expired certificate: {alerts:?}");
    assert!(alerts.iter().any(|a| !a.expired && !a.missing), "and one that runs out soon: {alerts:?}");
    let lea = staff_id(&db, "lea");
    let job = db.get::<Employee>(lea).unwrap().job_title.clone();
    change_settings(&mut db, |s| s.hr.required_certificates = format!("{job}: Forklift licence, Fire safety"));
    let alerts = db.certificate_alerts(TODAY);
    assert!(alerts.iter().any(|a| a.employee_id == lea && a.missing && a.title == "Fire safety"), "{alerts:?}");
    assert!(!alerts.iter().any(|a| a.employee_id == lea && a.missing && a.title == "Forklift licence"));
    save(&mut db, "felix", EntityKind::Training, json!({"employee_id": lea, "title": "Fire safety", "kind": "Certificate", "issued_on": TODAY, "valid_until": "2029-12-31"}));
    assert!(!db.certificate_alerts(TODAY).iter().any(|a| a.employee_id == lea && a.missing));
    refused(&mut db, "paul", Command::Save { kind: EntityKind::Training, record: json!({"employee_id": lea, "title": "Fake"}) });
    assert_sound(&db);
}

#[test]
fn travel_expenses_mileage_per_diem_receipts_and_vat() {
    let mut db = demo();
    let paul = staff_id(&db, "paul");
    let claim = |extra: Value| {
        let mut c = json!({"employee_id": paul, "date": TODAY, "description": "Customer visit"});
        if let (Some(r), Some(more)) = (c.as_object_mut(), extra.as_object()) {
            r.extend(more.clone());
        }
        c
    };
    let amount = |db: &Database, id: Id| db.get::<ExpenseClaim>(id).unwrap().amount;
    let km = save(&mut db, "paul", EntityKind::ExpenseClaim, claim(json!({"kind": "Mileage", "distance_km": 120.0})));
    assert_eq!(amount(&db, km), money::round2(120.0 * db.settings.hr.mileage_rate));
    let (full, partial) = db.settings.hr.per_diem("").expect("per diem rates");
    let trip = save(&mut db, "paul", EntityKind::ExpenseClaim, claim(json!({"kind": "PerDiem", "full_days": 2, "partial_days": 2})));
    assert_eq!(amount(&db, trip), money::round2(2.0 * full + 2.0 * partial));
    refused(&mut db, "paul", Command::Save { kind: EntityKind::ExpenseClaim, record: claim(json!({"kind": "PerDiem", "per_diem_country": "Atlantis", "full_days": 1})) });
    // Above the limit only with the receipt attached.
    change_settings(&mut db, |s| {
        s.hr.receipt_required = true;
        s.hr.receipt_required_above = 25.0;
        s.hr.expense_vat_reclaim = true;
    });
    let hotel = save(&mut db, "paul", EntityKind::ExpenseClaim, claim(json!({"amount": 119.0, "vat_amount": 19.0, "category": "Travel"})));
    let e = refused(&mut db, "admin", Command::DecideExpense { id: hotel, approve: true });
    assert!(e.contains("receipt"), "{e}");
    let scan = received("hotel.pdf", DocCategory::Receipt, b"%PDF-1.4 hotel receipt");
    run(&mut db, "paul", Command::Attach { kind: EntityKind::ExpenseClaim, id: hotel, file: scan });
    run(&mut db, "admin", Command::DecideExpense { id: hotel, approve: true });
    assert_eq!(db.get::<ExpenseClaim>(hotel).unwrap().vat_reclaimed, 19.0);
    // Mileage needs no receipt.
    run(&mut db, "admin", Command::DecideExpense { id: km, approve: true });
    refused(&mut db, "paul", Command::Save { kind: EntityKind::ExpenseClaim, record: claim(json!({"amount": 10.0, "vat_amount": 12.0})) });
    assert_sound(&db);
}

// ── Taxes: codes, cross-border trade, VAT return by box, e-invoices ─────────

/// A fresh company in Germany with a VAT ID, an address and a bank account.
fn german_company(name: &str, vat_id: &str) -> Database {
    let mut db = Database::fresh(TODAY);
    change_settings(&mut db, |s| {
        s.company_name = name.into();
        s.address = "Hauptstraße 1".into();
        s.city = "10115 Berlin".into();
        s.country = "Germany".into();
        s.tax_id = vat_id.into();
        s.email = "billing@example.com".into();
        s.phone = "+49 30 123456".into();
        s.bank_iban = "DE89370400440532013000".into();
    });
    db
}

fn tax_line(product: Option<Id>, description: &str, quantity: f64, price: f64, rate: f64) -> Value {
    json!({"product_id": product, "description": description, "quantity": quantity, "unit_price": price, "discount_pct": 0.0, "tax_rate": rate})
}

fn goods(db: &mut Database, sku: &str) -> Id {
    save(db, "admin", EntityKind::Product, json!({"sku": sku, "name": sku, "kind": "Consumable", "sale_price": 100.0, "cost_price": 50.0, "tax_rate": 19.0}))
}

fn box_of<'a>(r: &'a VatBoxReport, id: &str) -> &'a VatBoxRow {
    r.boxes.iter().find(|b| b.box_id == id).unwrap_or_else(|| panic!("box {id} in {:?}", r.boxes))
}

#[test]
fn vat_ids_are_checked_by_the_format_of_their_country() {
    assert_eq!(check_vat_id("de 123 456 789").unwrap(), "DE123456789");
    assert_eq!(check_vat_id("ATU12345678").unwrap(), "ATU12345678");
    assert_eq!(check_vat_id("FR12345678901").unwrap(), "FR12345678901");
    assert_eq!(check_vat_id("NL123456789B01").unwrap(), "NL123456789B01");
    assert_eq!(check_vat_id("EL123456789").unwrap(), "EL123456789");
    assert!(check_vat_id("DE12345678").is_err(), "one digit short");
    assert!(check_vat_id("AT12345678").is_err(), "Austria starts with U");
    assert!(check_vat_id("XX123456789").is_err(), "no such country");
    assert!(check_vat_id("").is_err());
    assert_eq!(country_iso("Deutschland").as_deref(), Some("DE"));
    assert_eq!(country_iso("France").as_deref(), Some("FR"));

    // An EU business is saved only with a valid VAT ID of another member state.
    let mut db = german_company("Seller GmbH", "DE123456789");
    let eu = |tax_id: &str| json!({"name": "Client SARL", "tax_position": "EuBusiness", "tax_id": tax_id, "country": "France"});
    let e = refused(&mut db, "admin", Command::Save { kind: EntityKind::Customer, record: eu("") });
    assert!(e.contains("VAT ID"), "{e}");
    refused(&mut db, "admin", Command::Save { kind: EntityKind::Customer, record: eu("FR123") });
    let e = refused(&mut db, "admin", Command::Save { kind: EntityKind::Customer, record: eu("DE987654321") });
    assert!(e.contains("own country"), "{e}");
    let id = save(&mut db, "admin", EntityKind::Customer, eu("fr 12 345678901"));
    assert_eq!(db.get::<Customer>(id).unwrap().tax_id, "FR12345678901", "stored the standard way");
    // A domestic customer needs none.
    save(&mut db, "admin", EntityKind::Customer, json!({"name": "Local GmbH"}));
    // A public authority needs its buyer reference.
    refused(&mut db, "admin", Command::Save { kind: EntityKind::Customer, record: json!({"name": "City council", "public_sector": true}) });
    save(&mut db, "admin", EntityKind::Customer, json!({"name": "City council", "public_sector": true, "buyer_reference": "04011000-12345-67"}));
    assert_sound(&db);
}

#[test]
fn sales_to_eu_businesses_are_tax_free_and_go_to_the_eu_sales_list() {
    let mut db = german_company("Seller GmbH", "DE123456789");
    let customer = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Client SARL", "tax_position": "EuBusiness", "tax_id": "FR12345678901", "country": "France"}));
    let widget = goods(&mut db, "W1");
    let lines = json!([tax_line(Some(widget), "Widget", 2.0, 100.0, 19.0), tax_line(None, "Installation", 1.0, 300.0, 19.0)]);
    let inv = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": lines}));
    let codes: Vec<(String, f64)> = db.get::<Invoice>(inv).unwrap().lines.iter().map(|l| (l.tax_code.clone(), l.tax_rate)).collect();
    assert_eq!(codes, vec![("IGL".to_string(), 0.0), ("EUS".to_string(), 0.0)], "goods: intra-EU supply, services: reverse charge");
    let vat_before = balance_of(&db, "2100");
    run(&mut db, "admin", Command::PostInvoice { id: inv });
    assert!(util::same_amount(db.get::<Invoice>(inv).unwrap().total(), 500.0), "no VAT charged");
    assert!(util::same_amount(balance_of(&db, "2100"), vat_before), "no VAT owed");

    let r = db.vat_box_report(TODAY, TODAY);
    assert!(util::same_amount(box_of(&r, "41").net, 200.0), "intra-EU supplies of goods");
    assert!(util::same_amount(box_of(&r, "21").net, 300.0), "services to EU businesses");
    let list = db.eu_sales_list(TODAY, TODAY);
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].vat_id.as_str(), list[0].country.as_str()), ("FR12345678901", "FR"));
    assert!(util::same_amount(list[0].goods, 200.0) && util::same_amount(list[0].services, 300.0));

    // Without the company's VAT ID such an invoice is not posted.
    change_settings(&mut db, |s| s.tax_id.clear());
    let again = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": [tax_line(Some(widget), "Widget", 1.0, 100.0, 19.0)]}));
    let e = refused(&mut db, "admin", Command::PostInvoice { id: again });
    assert!(e.contains("VAT ID"), "{e}");
    assert_sound(&db);
}

#[test]
fn reverse_charge_and_intra_eu_acquisitions_post_vat_owed_and_input_vat() {
    let mut db = german_company("Buyer GmbH", "DE123456789");
    let vendor = save(&mut db, "admin", EntityKind::Vendor, json!({"name": "Lieferant GmbH", "tax_position": "EuBusiness", "tax_id": "ATU12345678", "country": "Austria"}));
    let widget = goods(&mut db, "W1");
    let lines = json!([tax_line(None, "Consulting", 1.0, 1000.0, 19.0), tax_line(Some(widget), "Widget", 10.0, 50.0, 19.0)]);
    let bill = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": vendor, "date": TODAY, "due_date": TODAY, "vendor_reference": "AT-1", "lines": lines}));
    let codes: Vec<String> = db.get::<Bill>(bill).unwrap().lines.iter().map(|l| l.tax_code.clone()).collect();
    assert_eq!(codes, vec!["RCE19".to_string(), "IGE19".to_string()]);
    let (owed, input) = (balance_of(&db, "2100"), balance_of(&db, "1400"));
    run(&mut db, "admin", Command::PostBill { id: bill });
    let b = db.get::<Bill>(bill).unwrap().clone();
    assert!(util::same_amount(b.total(), 1500.0), "the vendor charges no VAT");
    // 19 % of 1,500 is owed (a credit) and reclaimed (a debit): nothing to pay in the end.
    assert!(util::same_amount(balance_of(&db, "2100") - owed, -285.0));
    assert!(util::same_amount(balance_of(&db, "1400") - input, 285.0));
    assert!(util::same_amount(balance_of(&db, "2000"), -1500.0), "the vendor gets the net amount");

    let r = db.vat_box_report(TODAY, TODAY);
    let services = box_of(&r, "46");
    assert!(util::same_amount(services.net, 1000.0) && util::same_amount(services.tax, 190.0), "{services:?}");
    let acquisitions = box_of(&r, "89");
    assert!(util::same_amount(acquisitions.net, 500.0) && util::same_amount(acquisitions.tax, 95.0), "{acquisitions:?}");
    assert!(util::same_amount(box_of(&r, "67").tax, 190.0));
    assert!(util::same_amount(box_of(&r, "61").tax, 95.0));
    assert!(util::same_amount(r.payable, 0.0), "owed and reclaimed cancel out: {}", r.payable);
    // The old summary agrees.
    let v = db.vat_return(TODAY, TODAY);
    assert!(util::same_amount(v.output_vat, 285.0) && util::same_amount(v.input_vat, 285.0), "{v:?}");
    assert_sound(&db);
}

#[test]
fn the_vat_return_by_box_splits_rates_and_leaves_out_settlements() {
    let mut db = german_company("Seller GmbH", "DE123456789");
    let customer = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Local GmbH"}));
    let lines = json!([tax_line(None, "Service", 1.0, 1000.0, 19.0), tax_line(None, "Books", 1.0, 100.0, 7.0)]);
    let inv = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": lines}));
    // Domestic lines taxed by their rate keep no code of their own (as before tax codes).
    assert!(db.get::<Invoice>(inv).unwrap().lines.iter().all(|l| l.tax_code.is_empty()));
    run(&mut db, "admin", Command::PostInvoice { id: inv });
    let r = db.vat_box_report(TODAY, TODAY);
    let standard = box_of(&r, "81");
    assert!(util::same_amount(standard.net, 1000.0) && util::same_amount(standard.tax, 190.0), "{standard:?}");
    let reduced = box_of(&r, "86");
    assert!(util::same_amount(reduced.net, 100.0) && util::same_amount(reduced.tax, 7.0), "{reduced:?}");
    assert!(util::same_amount(r.payable, 197.0));
    assert_eq!((r.other_output, r.other_input), (0.0, 0.0), "every posting has its code");
    let printed = vat_breakdown(&db, &db.get::<Invoice>(inv).unwrap().lines);
    assert_eq!(printed.iter().map(|(c, _, t)| (c.code.clone(), *t)).collect::<Vec<_>>(), vec![("S19".to_string(), 190.0), ("R7".to_string(), 7.0)]);
    assert_sound(&db);
}

#[test]
fn lines_post_to_their_own_accounts_cost_centers_and_projects() {
    let mut db = german_company("Seller GmbH", "DE123456789");
    let customer = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Local GmbH"}));
    let vendor = save(&mut db, "admin", EntityKind::Vendor, json!({"name": "Landlord"}));
    let consulting = save(&mut db, "admin", EntityKind::Account, json!({"code": "4100", "name": "Consulting revenue", "kind": "Income"}));
    let rent = db.acct("6000").unwrap();
    let center = save(&mut db, "admin", EntityKind::CostCenter, json!({"code": "C1", "name": "Workshop"}));
    let other_center = save(&mut db, "admin", EntityKind::CostCenter, json!({"code": "C2", "name": "Office"}));
    let project = save(&mut db, "admin", EntityKind::Project, json!({"name": "Fit-out", "customer_id": customer, "cost_center_id": other_center}));
    let service = save(&mut db, "admin", EntityKind::Product, json!({"sku": "S1", "name": "Consulting", "kind": "Service", "sale_price": 100.0, "revenue_account_id": consulting}));

    let mut by_product = tax_line(Some(service), "Consulting", 5.0, 100.0, 19.0);
    by_product["cost_center_id"] = json!(center);
    let plain = tax_line(None, "Material", 1.0, 200.0, 19.0);
    let inv = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "project_id": project, "date": TODAY, "due_date": TODAY, "lines": [by_product, plain]}));
    run(&mut db, "admin", Command::PostInvoice { id: inv });
    assert!(util::same_amount(balance_of(&db, "4100"), -500.0), "the product's revenue account");
    assert!(util::same_amount(balance_of(&db, "4000"), -200.0), "the standard revenue account");

    let mut rent_line = tax_line(None, "Rent", 1.0, 1000.0, 19.0);
    rent_line["account_id"] = json!(rent);
    rent_line["project_id"] = json!(project);
    let bill = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": vendor, "date": TODAY, "due_date": TODAY, "vendor_reference": "R-1", "lines": [rent_line]}));
    run(&mut db, "admin", Command::PostBill { id: bill });
    assert!(util::same_amount(balance_of(&db, "6000"), 1000.0));

    let centers = db.dimension_report(TODAY, TODAY, false);
    let of = |rows: &[DimensionRow], id: Id| rows.iter().find(|r| r.id == id).cloned().unwrap_or_else(|| panic!("{id} in {rows:?}"));
    assert!(util::same_amount(of(&centers, center).income, 500.0), "the line's own cost center");
    let office = of(&centers, other_center);
    assert!(util::same_amount(office.income, 200.0) && util::same_amount(office.expense, 1000.0), "the project's cost center: {office:?}");
    let projects = db.dimension_report(TODAY, TODAY, true);
    let p = of(&projects, project);
    assert!(util::same_amount(p.income, 700.0) && util::same_amount(p.expense, 1000.0) && util::same_amount(p.result, -300.0), "{p:?}");

    // A vendor's default expense account is used when the line has none.
    let insurance = db.acct("6300").unwrap();
    let insurer = save(&mut db, "admin", EntityKind::Vendor, json!({"name": "Insurer", "expense_account_id": insurance}));
    let before = balance_of(&db, "6300");
    let bill = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": insurer, "date": TODAY, "due_date": TODAY, "vendor_reference": "I-1", "lines": [tax_line(None, "Insurance", 1.0, 80.0, 0.0)]}));
    run(&mut db, "admin", Command::PostBill { id: bill });
    assert!(util::same_amount(balance_of(&db, "6300") - before, 80.0));
    assert_sound(&db);
}

#[test]
fn invoices_carry_the_legal_details_and_service_dates() {
    let mut db = Database::fresh(TODAY);
    let problems = legal_problems(&db.settings);
    assert!(problems.iter().any(|p| p.contains("address")) && problems.iter().any(|p| p.contains("VAT ID")), "{problems:?}");
    let mut db2 = german_company("Seller", "DE123456789");
    change_settings(&mut db2, |s| {
        s.legal.legal_form = "GmbH".into();
        s.legal.register_court = "Amtsgericht Berlin".into();
        s.legal.register_number = "HRB 12345".into();
        s.legal.managing_directors = "Anna Example".into();
        s.legal.tax_number = "30/123/45678".into();
    });
    assert!(legal_problems(&db2.settings).is_empty(), "{:?}", legal_problems(&db2.settings));
    let footer = legal_footer(&db2.settings).join(" | ");
    for part in ["Seller GmbH", "HRB 12345", "Anna Example", "30/123/45678", "DE123456789", "DE89370400440532013000"] {
        assert!(footer.contains(part), "{part} in {footer}");
    }
    // A wrong VAT ID of the company is pointed out.
    change_settings(&mut db, |s| s.tax_id = "DE123".into());
    assert!(legal_problems(&db.settings).iter().any(|p| p.contains("VAT ID")));

    // With the setting on, invoices are posted only with a service date or period.
    change_settings(&mut db2, |s| s.tax.service_date_required = true);
    let customer = save(&mut db2, "admin", EntityKind::Customer, json!({"name": "Local GmbH"}));
    let inv = save(&mut db2, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": [tax_line(None, "Service", 1.0, 100.0, 19.0)]}));
    let e = refused(&mut db2, "admin", Command::PostInvoice { id: inv });
    assert!(e.contains("service date"), "{e}");
    let mut rec = db2.get_value(EntityKind::Invoice, inv).unwrap();
    rec["service_from"] = json!("2026-12-01");
    let e = refused(&mut db2, "admin", Command::Save { kind: EntityKind::Invoice, record: rec.clone() });
    assert!(e.contains("both dates"), "{e}");
    rec["service_to"] = json!("2026-11-30");
    refused(&mut db2, "admin", Command::Save { kind: EntityKind::Invoice, record: rec.clone() });
    rec["service_to"] = json!("2026-12-31");
    run(&mut db2, "admin", Command::Save { kind: EntityKind::Invoice, record: rec });
    run(&mut db2, "admin", Command::PostInvoice { id: inv });
    // Tax settings are checked when saved.
    let mut bad = db2.settings.clone();
    bad.tax.codes.push(bad.tax.codes[0].clone());
    let e = refused(&mut db2, "admin", Command::UpdateSettings { settings: bad });
    assert!(e.contains("two tax codes"), "{e}");
    assert_sound(&db2);
}

#[test]
fn an_e_invoice_becomes_the_same_bill_at_the_customer() {
    for format in [EInvoiceFormat::XRechnungCii, EInvoiceFormat::En16931Cii, EInvoiceFormat::PeppolUbl] {
        let mut seller = german_company("Seller GmbH", "DE123456789");
        let customer = save(&mut seller, "admin", EntityKind::Customer, json!({"name": "Buyer AG", "address": "Ring 2", "city": "80331 München",
            "country": "Germany", "email": "ap@buyer.example", "tax_id": "DE987654321"}));
        let lines = json!([tax_line(None, "Consulting", 2.0, 100.0, 19.0), tax_line(None, "Books", 1.0, 50.0, 7.0)]);
        let inv = save(&mut seller, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": "2026-12-27",
            "service_date": "2026-12-10", "lines": lines}));
        // Not before it is posted: it has no number yet.
        let missing = seller.einvoice_xml(EntityKind::Invoice, inv, Some(format)).unwrap_err();
        assert!(missing.iter().any(|m| m.contains("number")), "{missing:?}");
        run(&mut seller, "admin", Command::PostInvoice { id: inv });
        let invoice = seller.get::<Invoice>(inv).unwrap().clone();
        let (name, xml) = seller.einvoice_xml(EntityKind::Invoice, inv, Some(format)).unwrap_or_else(|e| panic!("{format:?}: {e:?}"));
        assert!(name.ends_with(".xml") && xml.contains(&invoice.number), "{name}");
        // The file is accepted as a document.
        assert_eq!(files::file_type(&name, xml.as_bytes()).unwrap(), "application/xml");

        let mut buyer = german_company("Buyer AG", "DE987654321");
        let read = buyer.bill_from_einvoice(&xml).unwrap_or_else(|e| panic!("{format:?}: {e}"));
        assert!(read.warnings.is_empty(), "{format:?}: {:?}", read.warnings);
        let vendor = read.new_vendor.clone().expect("a new vendor");
        assert_eq!((vendor.name.as_str(), vendor.tax_id.as_str(), vendor.tax_position), ("Seller GmbH", "DE123456789", TaxPosition::Domestic));
        let vendor_id = save(&mut buyer, "admin", EntityKind::Vendor, serde_json::to_value(&vendor).unwrap());
        let mut bill = read.bill.clone();
        bill.vendor_id = Some(vendor_id);
        assert_eq!((bill.vendor_reference.as_str(), bill.due_date.as_str(), bill.service_date.as_str()), (invoice.number.as_str(), "2026-12-27", "2026-12-10"));
        let id = save(&mut buyer, "admin", EntityKind::Bill, serde_json::to_value(&bill).unwrap());
        let codes: Vec<String> = buyer.get::<Bill>(id).unwrap().lines.iter().map(|l| l.tax_code.clone()).collect();
        assert_eq!(codes, vec!["S19".to_string(), "R7".to_string()], "{format:?}");
        run(&mut buyer, "admin", Command::PostBill { id });
        let posted = buyer.get::<Bill>(id).unwrap();
        assert!(util::same_amount(posted.total(), invoice.total()), "{format:?}: {} vs {}", posted.total(), invoice.total());
        assert!(util::same_amount(posted.total(), 291.5));
        // The same invoice is not entered twice.
        let e = buyer.bill_from_einvoice(&xml).unwrap_err();
        assert!(e.contains("already"), "{e}");
        assert_sound(&buyer);

        // A cancelled invoice gives a credit note, read as a vendor credit note for the bill.
        run(&mut seller, "admin", Command::Cancel { kind: EntityKind::Invoice, id: inv });
        let (_, credit) = seller.einvoice_xml(EntityKind::Invoice, inv, Some(format)).unwrap_or_else(|e| panic!("{format:?}: {e:?}"));
        let read = buyer.bill_from_einvoice(&credit).unwrap_or_else(|e| panic!("{format:?}: {e}"));
        assert!(read.bill.credit_note, "{format:?}");
        assert_eq!(read.bill.credits_bill_id, Some(id), "{format:?}");
        assert!(util::same_amount(totals(&read.bill.lines).2, 291.5), "{format:?}");
        assert_sound(&seller);
    }
    // Missing details are named, not guessed.
    let mut db = Database::fresh(TODAY);
    let customer = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Buyer"}));
    let inv = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": [tax_line(None, "Service", 1.0, 100.0, 19.0)]}));
    run(&mut db, "admin", Command::PostInvoice { id: inv });
    let problems = db.einvoice_xml(EntityKind::Invoice, inv, None).unwrap_err();
    assert!(problems.iter().any(|p| p.contains("IBAN")) && problems.iter().any(|p| p.contains("customer's country")), "{problems:?}");
    // Other XML is no e-invoice.
    assert!(db.bill_from_einvoice("<html><body>Hi</body></html>").is_err());
    assert!(db.bill_from_einvoice("<!DOCTYPE x [<!ENTITY a \"b\">]><x/>").is_err());
}

// ── Sales and CRM: customers, quotations, analysis, privacy ─────────────────

fn user_id(db: &Database, name: &str) -> Id {
    db.user_by_name(name).expect("a demo user").id
}

/// Customers are numbered; their addresses, the contact and the reference
/// go onto the order and from there onto the invoice.
#[test]
fn customer_numbers_and_addresses_reach_the_invoice() {
    let mut db = demo();
    let addresses = json!([
        {"kind": "Billing", "name": "Accounts payable", "street": "Hafenstraße 1", "postcode": "20457", "city": "Hamburg", "country": "DE", "is_default": true},
        {"kind": "Shipping", "name": "Warehouse", "street": "Lagerweg 9", "postcode": "21079", "city": "Hamburg", "country": "DE", "is_default": true},
    ]);
    let customer = save(&mut db, "lukas", EntityKind::Customer, json!({"name": "Nordlicht GmbH", "addresses": addresses}));
    let second = save(&mut db, "lukas", EntityKind::Customer, json!({"name": "Südwind AG"}));
    let number = |db: &Database, id: Id| db.get::<Customer>(id).unwrap().number.clone();
    let (first_no, second_no) = (number(&db, customer), number(&db, second));
    assert!(first_no.starts_with("C-") && second_no.starts_with("C-") && first_no != second_no, "numbered from the format of the sales settings");
    let mut taken = db.get_value(EntityKind::Customer, second).unwrap();
    taken["number"] = json!(first_no);
    let e = refused(&mut db, "lukas", Command::Save { kind: EntityKind::Customer, record: taken });
    assert!(e.contains("already in use"), "{e}");

    let contact = save(&mut db, "lukas", EntityKind::Contact, json!({"first_name": "Jana", "last_name": "Ost", "customer_id": customer}));
    let stranger = save(&mut db, "lukas", EntityKind::Contact, json!({"first_name": "Udo", "last_name": "West", "customer_id": second}));
    let product = stocked_product(&db, 2.0);
    let order = |contact: Id| {
        json!({"customer_id": customer, "contact_id": contact, "customer_reference": "PO-4711", "date": TODAY,
            "lines": [{"product_id": product.id, "quantity": 2.0, "unit_price": 50.0, "tax_rate": 19.0}]})
    };
    let e = refused(&mut db, "lukas", Command::Save { kind: EntityKind::SalesOrder, record: order(stranger) });
    assert!(e.contains("another customer"), "{e}");
    let so = save(&mut db, "lukas", EntityKind::SalesOrder, order(contact));
    let o = db.get::<SalesOrder>(so).unwrap().clone();
    assert!(o.billing_address.contains("Hafenstraße 1") && o.ship_address.contains("Lagerweg 9"), "{o:?}");
    assert_eq!(o.owner_id, Some(user_id(&db, "lukas")), "the salesperson is who entered it");
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: so });
    run(&mut db, "lukas", Command::DeliverSalesOrder { id: so });
    let inv = run(&mut db, "lukas", Command::InvoiceSalesOrder { id: so }).id.unwrap();
    let i = db.get::<Invoice>(inv).unwrap();
    assert_eq!((i.customer_reference.as_str(), i.contact_id, i.owner_id), ("PO-4711", Some(contact), o.owner_id));
    assert_eq!((i.billing_address.as_str(), i.ship_address.as_str()), (o.billing_address.as_str(), o.ship_address.as_str()));
    assert_sound(&db);
}

/// Quotations are valid for the days of the settings, expire, and are
/// revised as new versions.
#[test]
fn quotations_expire_and_are_revised() {
    let mut db = demo();
    change_settings(&mut db, |s| s.sales.quote_validity_days = 10);
    let customer = db.customers[0].id;
    let quote = save(&mut db, "lukas", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY,
        "lines": [{"description": "Consulting", "quantity": 1.0, "unit_price": 900.0, "tax_rate": 19.0}]}));
    let q = db.get::<SalesOrder>(quote).unwrap().clone();
    assert_eq!((q.valid_until.as_str(), q.version), ("2026-12-23", 1));
    // Nothing runs out before its date (older demo quotations may); afterwards
    // it expires and cannot be confirmed.
    let _ = db.execute(Envelope { user: "lukas".into(), now: format!("{TODAY}T10:00:00"), cmd: Command::ExpireQuotes { date: "2026-12-20".into() } });
    assert_eq!(db.get::<SalesOrder>(quote).unwrap().status, OrderStatus::Quotation);
    assert!(DailyJob::ExpireQuotes.command(&db, TODAY).is_some());
    run(&mut db, "lukas", Command::ExpireQuotes { date: "2026-12-24".into() });
    assert_eq!(db.get::<SalesOrder>(quote).unwrap().status, OrderStatus::Expired);
    refused(&mut db, "lukas", Command::ConfirmSalesOrder { id: quote });
    // A revision is a new version; the old one is superseded.
    let v2 = run(&mut db, "lukas", Command::ReviseQuote { id: quote }).id.unwrap();
    let new = db.get::<SalesOrder>(v2).unwrap().clone();
    assert_eq!(new.number, format!("{}-v2", q.number));
    assert_eq!((new.version, new.supersedes_id, new.status), (2, Some(quote), OrderStatus::Quotation));
    assert_eq!(new.valid_until, "2026-12-23");
    let old = db.get::<SalesOrder>(quote).unwrap();
    assert_eq!((old.status, old.superseded_by_id), (OrderStatus::Superseded, Some(v2)));
    refused(&mut db, "lukas", Command::ReviseQuote { id: quote });
    let v3 = run(&mut db, "lukas", Command::ReviseQuote { id: v2 }).id.unwrap();
    assert_eq!(db.get::<SalesOrder>(v3).unwrap().number, format!("{}-v3", q.number));
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: v3 });
    assert_sound(&db);
}

/// The sales analysis shows revenue, cost and margin of posted invoices.
#[test]
fn sales_analysis_shows_revenue_cost_and_margin() {
    let mut db = demo();
    let customer = save(&mut db, "lukas", EntityKind::Customer, json!({"name": "Analysis Test Ltd"}));
    let product = stocked_product(&db, 3.0);
    let so = save(&mut db, "lukas", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY,
        "lines": [{"product_id": product.id, "quantity": 3.0, "unit_price": 100.0, "tax_rate": 19.0}]}));
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: so });
    run(&mut db, "lukas", Command::DeliverSalesOrder { id: so });
    run(&mut db, "lukas", Command::InvoiceSalesOrder { id: so });
    let rows = db.sales_analysis("2026-12-01", "2026-12-31", SalesGroup::Customer);
    let row = rows.iter().find(|r| r.label == "Analysis Test Ltd").expect("the customer's row");
    assert!(util::same_amount(row.revenue, 300.0) && util::same_amount(row.quantity, 3.0), "{row:?}");
    assert!(row.cost >= 0.0 && util::same_amount(row.margin, row.revenue - row.cost), "{row:?}");
    assert_eq!(row.documents, 1);
    let goods_pct = row.margin_pct;
    assert!(util::same_amount(row.uncosted, 0.0), "{row:?}");
    // A service invoiced without an order has no known cost: it is not counted as all margin.
    let service = save(&mut db, "emma", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY,
        "lines": [{"description": "Installation", "quantity": 2.0, "unit_price": 100.0, "tax_rate": 19.0}]}));
    run(&mut db, "emma", Command::PostInvoice { id: service });
    let rows = db.sales_analysis("2026-12-01", "2026-12-31", SalesGroup::Customer);
    let row = rows.iter().find(|r| r.label == "Analysis Test Ltd").expect("the customer's row");
    assert!(util::same_amount(row.revenue, 500.0) && util::same_amount(row.uncosted, 200.0), "{row:?}");
    assert_eq!((row.margin_pct, row.documents), (goods_pct, 2), "{row:?}");
    let by_product = db.sales_analysis("2026-12-01", "2026-12-31", SalesGroup::Product);
    assert!(by_product.iter().any(|r| r.label == product.name && r.quantity >= 3.0), "{by_product:?}");
    let months = db.sales_analysis("2026-01-01", "2026-12-31", SalesGroup::Month);
    assert!(months.windows(2).all(|w| w[0].label < w[1].label), "months in order");
    assert!(db.sales_analysis("2030-01-01", "2030-12-31", SalesGroup::Salesperson).is_empty());
}

/// Duplicates are merged: everything moves to the record kept.
#[test]
fn duplicate_customers_are_merged() {
    let mut db = demo();
    let keep = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Merge Me GmbH"}));
    let other = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Merge Me", "phone": "+49 40 123"}));
    let contact = save(&mut db, "admin", EntityKind::Contact, json!({"first_name": "Kim", "last_name": "Lee", "customer_id": other}));
    let inv = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": other, "date": TODAY,
        "lines": [{"description": "Service", "quantity": 1.0, "unit_price": 100.0, "tax_rate": 19.0}]}));
    run(&mut db, "admin", Command::PostInvoice { id: inv });
    let dup = db.integrity_check(&format!("{TODAY}T10:00:00"));
    assert!(dup.findings().any(|f| f.record == Some((EntityKind::Customer, other)) && f.duplicate_of == Some(keep)), "the check offers the merge");
    refused(&mut db, "admin", Command::MergeRecords { kind: EntityKind::Customer, keep, other: keep, fill_empty: true });
    refused(&mut db, "admin", Command::MergeRecords { kind: EntityKind::Invoice, keep: inv, other: inv, fill_empty: true });
    run(&mut db, "admin", Command::MergeRecords { kind: EntityKind::Customer, keep, other, fill_empty: true });
    assert!(db.get::<Customer>(other).is_none());
    assert_eq!(db.get::<Invoice>(inv).unwrap().customer_id, Some(keep), "a posted invoice moves too");
    assert_eq!(db.get::<Contact>(contact).unwrap().customer_id, Some(keep));
    let kept = db.get::<Customer>(keep).unwrap();
    assert_eq!(kept.phone, "+49 40 123", "empty fields are filled");
    assert!(kept.notes.contains("Merged with Merge Me"));
    assert!(db.audit_log.last().unwrap().details.contains("Merged"));
    assert_sound(&db);
}

/// A contact's personal data is exported and removed on request; old
/// leads are removed by the retention rule.
#[test]
fn personal_data_is_exported_and_removed() {
    let mut db = demo();
    let customer = db.customers[0].id;
    let contact = save(&mut db, "lukas", EntityKind::Contact, json!({"first_name": "Greta", "last_name": "Privat", "email": "greta@privat.example",
        "customer_id": customer, "consent_on": "2026-01-05", "consent_source": "Trade fair", "consent_purpose": "Newsletter"}));
    save(&mut db, "lukas", EntityKind::Activity, json!({"kind": "Call", "date": TODAY, "contact_id": contact, "notes": "Called Greta about prices"}));
    let data = db.personal_data(EntityKind::Contact, contact).unwrap();
    assert_eq!(data["record"]["email"], json!("greta@privat.example"));
    assert_eq!(data["activities"].as_array().map(Vec::len), Some(1));
    let csv = db.personal_data_csv(EntityKind::Contact, contact, true).unwrap();
    assert!(csv.contains("Trade fair") && csv.contains("Called Greta"), "{csv}");
    assert!(db.personal_data(EntityKind::Invoice, 1).is_err());

    run(&mut db, "lukas", Command::AnonymizePerson { kind: EntityKind::Contact, id: contact });
    let c = db.get::<Contact>(contact).unwrap();
    assert_eq!((c.last_name.as_str(), c.email.as_str(), c.anonymized_on.as_str(), c.customer_id), ("Anonymized", "", TODAY, Some(customer)));
    assert!(db.activities.iter().filter(|a| a.contact_id == Some(contact)).all(|a| a.notes.is_empty()));
    assert!(!db.audit_log.last().unwrap().details.contains("Greta"), "the audit log names no one");
    refused(&mut db, "lukas", Command::AnonymizePerson { kind: EntityKind::Contact, id: contact });

    // A lead untouched for years goes with the retention rule (off by default).
    assert!(DailyJob::PurgePersonalData.command(&db, TODAY).is_none(), "no retention period is set");
    let old = db.add(Lead { first_name: "Otto".into(), last_name: "Alt".into(), email: "otto@alt.example".into(), consent_on: "2020-01-01".into(), ..Default::default() });
    change_settings(&mut db, |s| s.sales.personal_data_retention_months = 24);
    assert!(DailyJob::PurgePersonalData.command(&db, TODAY).is_some());
    run(&mut db, "admin", Command::PurgePersonalData { months: 24 });
    let l = db.get::<Lead>(old).unwrap();
    assert_eq!((l.email.as_str(), l.anonymized_on.as_str()), ("", TODAY));
    assert_sound(&db);
}

/// Contacts, leads and deals come over from a spreadsheet.
#[test]
fn contacts_leads_and_deals_are_imported() {
    let mut db = demo();
    let customer = db.customers[0].clone();
    let csv = format!("First name;Last name;Customer;E-mail;Consent date\nAnna;Berg;{};anna@berg.example;01.03.2026\n", customer.name);
    let dry = run(&mut db, "lukas", import(ImportKind::Contacts, &csv, true));
    assert_eq!((report(&dry).created, report(&dry).errors), (1, 0), "{:?}", report(&dry));
    run(&mut db, "lukas", import(ImportKind::Contacts, &csv, false));
    let anna = db.contacts.iter().find(|c| c.email == "anna@berg.example").expect("imported").clone();
    assert_eq!((anna.customer_id, anna.consent_on.as_str()), (Some(customer.id), "2026-03-01"));
    let again = run(&mut db, "lukas", import(ImportKind::Contacts, &csv, true));
    assert_eq!(report(&again).unchanged, 1, "matched by e-mail");
    let e = refused(&mut db, "lukas", import(ImportKind::Contacts, "Name;Customer\nX Y;Nobody Inc\n", false));
    assert!(e.contains("not found"), "{e}");

    run(&mut db, "lukas", import(ImportKind::Leads, "Name;Company;E-mail;Status;Source\nTom Busch;Busch AG;tom@busch.example;open;messe\n", false));
    let tom = db.leads.iter().find(|l| l.email == "tom@busch.example").expect("imported lead");
    assert_eq!((tom.first_name.as_str(), tom.last_name.as_str(), tom.status, tom.source), ("Tom", "Busch", LeadStatus::New, LeadSource::Event));

    let deals = format!("Name;Customer;Amount;Close date;Stage;Contact\nRoll-out 2027;{};5000;31.01.2027;angebot;Anna Berg\n", customer.name);
    run(&mut db, "lukas", import(ImportKind::Opportunities, &deals, false));
    let deal = db.opportunities.iter().find(|o| o.name == "Roll-out 2027").expect("imported deal");
    assert_eq!((deal.customer_id, deal.contact_id, deal.stage, deal.close_date.as_str()), (Some(customer.id), Some(anna.id), OppStage::Proposal, "2027-01-31"));
    assert!(util::same_amount(deal.amount, 5000.0));
    assert_sound(&db);
}

/// Documents and e-mails are in the customer's language.
#[test]
fn documents_speak_the_customers_language() {
    let mut db = demo();
    let customer = save(&mut db, "lukas", EntityKind::Customer, json!({"name": "Bergbau Schmidt", "language": "de"}));
    let e = refused(&mut db, "lukas", Command::Save { kind: EntityKind::Customer, record: json!({"name": "X", "language": "xx"}) });
    assert!(e.contains("xx"), "{e}");
    let quote = save(&mut db, "lukas", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY,
        "lines": [{"description": "Beratung", "quantity": 1.0, "unit_price": 1000.0, "tax_rate": 19.0}]}));
    assert_eq!(db.document_language(Some(customer)), "de");
    let mail = db.document_mail(DocMail::Quote, quote, "lukas").unwrap();
    assert!(mail.subject.starts_with("Angebot") && mail.body.contains("Guten Tag"), "{mail:?}");
    assert!(mail.body.contains("1.190,00"), "German amounts: {}", mail.body);
    let english = db.document_mail(DocMail::Quote, db.sales_orders[0].id, "lukas").unwrap();
    assert!(!english.subject.starts_with("Angebot"));
    assert_eq!(lang::tr("de", "Invoice"), "Rechnung");
    assert_eq!(lang::date("de", "2026-12-03"), "03.12.2026");
    // The company's own German text wins over the standard one.
    change_settings(&mut db, |s| {
        s.mail.templates.push(DocTemplate { doc: DocMail::Quote, subject: "Ihr Angebot {number}".into(), body: "Hallo {name}".into(), language: "de".into() })
    });
    assert_eq!(db.document_mail(DocMail::Quote, quote, "lukas").unwrap().body.lines().next(), Some("Hallo Bergbau Schmidt"));
}

/// The pipeline stages carry the company's names and probabilities.
#[test]
fn pipeline_stages_follow_the_settings() {
    let mut db = demo();
    change_settings(&mut db, |s| {
        for st in s.sales.stages.iter_mut().filter(|x| x.stage == OppStage::Proposal) {
            st.probability = 55.0;
            st.label = "Offer sent".into();
        }
        for st in s.sales.stages.iter_mut().filter(|x| x.stage == OppStage::NeedsAnalysis) {
            st.used = false;
        }
    });
    assert_eq!(db.stage_label(OppStage::Proposal), "Offer sent");
    assert!(!db.stage_used(OppStage::NeedsAnalysis) && db.stage_used(OppStage::ClosedWon));
    let customer = db.customers[0].id;
    let opp = save(&mut db, "lukas", EntityKind::Opportunity, json!({"name": "Stage test", "customer_id": customer, "close_date": "2027-02-01", "amount": 1000.0}));
    run(&mut db, "lukas", Command::SetStage { kind: EntityKind::Opportunity, id: opp, stage: "Proposal".into() });
    assert!(util::same_amount(db.get::<Opportunity>(opp).unwrap().probability, 55.0));
    let mut bad = db.settings.clone();
    bad.sales.stages[0].probability = 150.0;
    refused(&mut db, "admin", Command::UpdateSettings { settings: bad });
}

/// A meeting reminds its owner and colleagues taking part, and goes into
/// their calendars as a file.
#[test]
fn meetings_remind_and_go_into_calendars() {
    let mut db = demo();
    let mia = user_id(&db, "mia");
    let contact = db.contacts[0].id;
    let meeting = save(&mut db, "lukas", EntityKind::Activity, json!({"kind": "Meeting", "subject": "Kick-off", "date": "2026-12-20", "time": "10:00",
        "duration_min": 90, "remind_at": "2026-12-13 09:00", "location": "Room 1", "attendee_ids": [contact, contact], "attendee_user_ids": [mia]}));
    let a = db.get::<Activity>(meeting).unwrap();
    assert_eq!((a.remind_at.as_str(), a.attendee_ids.len()), ("2026-12-13T09:00", 1));
    for who in ["mia", "lukas"] {
        let user = db.user_by_name(who).unwrap().clone();
        assert!(db.notifications_for(&user, TODAY).iter().any(|n| n.kind == NoticeKind::Reminder && n.title.contains("Kick-off")), "{who} is reminded");
    }
    let emma = db.user_by_name("emma").unwrap().clone();
    assert!(!db.notifications_for(&emma, TODAY).iter().any(|n| n.title.contains("Kick-off")));
    let (name, ics) = db.activity_ics(meeting, &format!("{TODAY}T10:00:00")).unwrap();
    assert!(name.ends_with(".ics"));
    for part in ["BEGIN:VEVENT", "DTSTART:20261220T100000", "DTEND:20261220T113000", "SUMMARY:Kick-off", "LOCATION:Room 1", "BEGIN:VALARM", "END:VCALENDAR"] {
        assert!(ics.contains(part), "{part} missing in\n{ics}");
    }
}

// ── Deliveries, receipts and stock in depth ─────────────────────────────────

/// A sales order for `qty` of `product` at `price`, confirmed.
fn confirmed_order(db: &mut Database, customer: Id, product: Id, qty: f64, price: f64) -> Id {
    let line = json!({"product_id": product, "quantity": qty, "unit_price": price, "tax_rate": 19.0});
    let order = save(db, "admin", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY, "lines": [line]}));
    run(db, "admin", Command::ConfirmSalesOrder { id: order });
    order
}

/// A purchase order for `qty` of `product` at `price`, sent to the vendor.
fn sent_po(db: &mut Database, vendor: Id, product: Id, qty: f64, price: f64) -> Id {
    let line = json!({"product_id": product, "quantity": qty, "unit_price": price, "tax_rate": 19.0});
    let po = save(db, "admin", EntityKind::PurchaseOrder, json!({"vendor_id": vendor, "date": TODAY, "lines": [line]}));
    run(db, "admin", Command::OrderPurchase { id: po });
    po
}

/// Change the lines of a prepared delivery or receipt and save it.
fn edit_lines(db: &mut Database, kind: EntityKind, id: Id, change: impl Fn(&mut Vec<Value>)) {
    let mut v = db.get_value(kind, id).unwrap();
    let mut lines = v["lines"].as_array().cloned().unwrap_or_default();
    change(&mut lines);
    v["lines"] = json!(lines);
    save(db, "admin", kind, v);
}

fn grir(db: &Database) -> f64 {
    db.balance_of_code("2050", None)
}

#[test]
fn orders_are_delivered_and_invoiced_in_parts() {
    let (mut db, customer, _) = new_company();
    let p = new_product(&mut db, "PART", "Stockable", 10.0);
    adjust_stock(&mut db, p, 10.0, 10.0);
    let order = confirmed_order(&mut db, customer, p, 10.0, 20.0);
    let dn = run(&mut db, "admin", Command::CreateDelivery { id: order }).id.unwrap();
    edit_lines(&mut db, EntityKind::Delivery, dn, |l| l[0]["quantity"] = json!(4.0));
    run(&mut db, "admin", Command::ShipDelivery { id: dn });
    assert_eq!(db.on_hand(p, None), 6.0);
    let so = db.get::<SalesOrder>(order).unwrap();
    assert_eq!(so.status, OrderStatus::Confirmed, "six are on back order");
    assert_eq!(db.so_progress(so)[0].open(), 6.0);
    // What was delivered is invoiced, and only once.
    let first = run(&mut db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    assert_eq!(db.get::<Invoice>(first).unwrap().lines[0].quantity, 4.0);
    refused(&mut db, "admin", Command::InvoiceSalesOrder { id: order });
    assert_sound(&db);
    // The rest goes, and is invoiced: the order is done.
    run(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    let second = run(&mut db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    assert_eq!(db.get::<Invoice>(second).unwrap().lines[0].quantity, 6.0);
    assert_eq!(db.get::<SalesOrder>(order).unwrap().status, OrderStatus::Invoiced);
    assert_eq!(db.deliveries.iter().filter(|d| d.status == ShipStatus::Done).count(), 2);
    assert_stock_value(&db, 0.0);
}

#[test]
fn a_back_order_can_be_closed() {
    let (mut db, customer, _) = new_company();
    let p = new_product(&mut db, "PART", "Stockable", 10.0);
    adjust_stock(&mut db, p, 4.0, 10.0);
    let order = confirmed_order(&mut db, customer, p, 10.0, 20.0);
    let dn = run(&mut db, "admin", Command::CreateDelivery { id: order }).id.unwrap();
    // Only four are there: the delivery cannot ship ten.
    refused(&mut db, "admin", Command::ShipDelivery { id: dn });
    edit_lines(&mut db, EntityKind::Delivery, dn, |l| l[0]["quantity"] = json!(4.0));
    run(&mut db, "admin", Command::ShipDelivery { id: dn });
    // Cancelling a partly delivered order closes its back order.
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::SalesOrder, id: order });
    let so = db.get::<SalesOrder>(order).unwrap();
    assert!(so.back_order_closed);
    assert_eq!(so.status, OrderStatus::Delivered);
    let inv = run(&mut db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    assert_eq!(db.get::<Invoice>(inv).unwrap().lines[0].quantity, 4.0);
    assert_eq!(db.get::<SalesOrder>(order).unwrap().status, OrderStatus::Invoiced);
    assert_sound(&db);
}

#[test]
fn invoicing_on_order_and_delivery_tolerance_are_settings() {
    let (mut db, customer, _) = new_company();
    let p = new_product(&mut db, "PART", "Stockable", 10.0);
    adjust_stock(&mut db, p, 20.0, 10.0);
    // On delivery (the default): nothing to invoice before the goods go.
    let order = confirmed_order(&mut db, customer, p, 10.0, 20.0);
    refused(&mut db, "admin", Command::InvoiceSalesOrder { id: order });
    change_settings(&mut db, |s| s.stock.invoice_policy = InvoicePolicy::Ordered);
    let inv = run(&mut db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    assert_eq!(db.get::<Invoice>(inv).unwrap().lines[0].quantity, 10.0);
    // One more than ordered only within the tolerance.
    let dn = run(&mut db, "admin", Command::CreateDelivery { id: order }).id.unwrap();
    edit_lines(&mut db, EntityKind::Delivery, dn, |l| l[0]["quantity"] = json!(11.0));
    let e = refused(&mut db, "admin", Command::ShipDelivery { id: dn });
    assert!(e.contains("ordered"), "{e}");
    change_settings(&mut db, |s| s.stock.over_delivery_pct = 10.0);
    run(&mut db, "admin", Command::ShipDelivery { id: dn });
    assert_eq!(db.on_hand(p, None), 9.0);
    assert_sound(&db);
}

#[test]
fn receipts_in_parts_and_the_three_way_match() {
    let (mut db, _, vendor) = new_company();
    let p = new_product(&mut db, "BOLT", "Stockable", 0.0);
    let po = sent_po(&mut db, vendor, p, 10.0, 5.0);
    let gr = run(&mut db, "admin", Command::CreateReceipt { id: po }).id.unwrap();
    edit_lines(&mut db, EntityKind::Receipt, gr, |l| l[0]["quantity"] = json!(4.0));
    run(&mut db, "admin", Command::ValidateReceipt { id: gr });
    assert_eq!(db.on_hand(p, None), 4.0);
    assert_eq!(db.get::<PurchaseOrder>(po).unwrap().status, PoStatus::Ordered, "six still to come");

    // The vendor's bill: what was received, at the order's price, as a draft.
    let bill = run(&mut db, "admin", Command::DraftVendorBill { id: po, receipt_id: None }).id.unwrap();
    assert_eq!(db.get::<Bill>(bill).unwrap().lines[0].quantity, 4.0);
    let e = refused(&mut db, "admin", Command::PostBill { id: bill });
    assert!(e.contains("invoice number"), "{e}");
    // The vendor charges 10 % more: beyond the 5 % tolerance someone approves.
    let mut b = db.get_value(EntityKind::Bill, bill).unwrap();
    b["vendor_reference"] = json!("V-1001");
    b["vendor_invoice_date"] = json!(TODAY);
    b["lines"][0]["unit_price"] = json!(5.5);
    save(&mut db, "admin", EntityKind::Bill, b);
    let e = refused(&mut db, "admin", Command::PostBill { id: bill });
    assert!(e.contains("approve"), "{e}");
    run(&mut db, "admin", Command::ApproveBillVariance { id: bill });
    run(&mut db, "admin", Command::PostBill { id: bill });
    assert_eq!(grir(&db), 0.0, "GR/IR clears exactly");
    assert_eq!(db.balance_of_code(PRICE_VARIANCE, None).abs(), 2.0, "the difference is a price variance");
    // Nothing more is billed than was received.
    refused(&mut db, "admin", Command::DraftVendorBill { id: po, receipt_id: None });
    assert_sound(&db);

    // The rest arrives and is billed at the order's price.
    run(&mut db, "admin", Command::ReceivePurchase { id: po });
    run(&mut db, "admin", Command::BillPurchase { id: po });
    assert_eq!(db.get::<PurchaseOrder>(po).unwrap().status, PoStatus::Billed);
    assert_eq!(grir(&db), 0.0);
    assert_stock_value(&db, 50.0);
}

#[test]
fn gr_ir_clears_exactly_however_goods_arrive() {
    let (mut db, _, vendor) = new_company();
    let p = new_product(&mut db, "ODD", "Stockable", 0.0);
    // 3 × 3.333 = 10.00 in all, received one by one.
    let po = sent_po(&mut db, vendor, p, 3.0, 3.333);
    for _ in 0..3 {
        let gr = run(&mut db, "admin", Command::CreateReceipt { id: po }).id.unwrap();
        edit_lines(&mut db, EntityKind::Receipt, gr, |l| l[0]["quantity"] = json!(1.0));
        run(&mut db, "admin", Command::ValidateReceipt { id: gr });
    }
    assert_eq!(db.get::<PurchaseOrder>(po).unwrap().status, PoStatus::Received);
    run(&mut db, "admin", Command::BillPurchase { id: po });
    assert_eq!(grir(&db), 0.0);
    assert_stock_value(&db, 10.0);
}

#[test]
fn over_receipt_needs_a_tolerance() {
    let (mut db, _, vendor) = new_company();
    let p = new_product(&mut db, "BOLT", "Stockable", 0.0);
    let po = sent_po(&mut db, vendor, p, 10.0, 5.0);
    let gr = run(&mut db, "admin", Command::CreateReceipt { id: po }).id.unwrap();
    edit_lines(&mut db, EntityKind::Receipt, gr, |l| l[0]["quantity"] = json!(11.0));
    refused(&mut db, "admin", Command::ValidateReceipt { id: gr });
    change_settings(&mut db, |s| s.stock.over_receipt_pct = 10.0);
    run(&mut db, "admin", Command::ValidateReceipt { id: gr });
    assert_eq!(db.on_hand(p, None), 11.0);
    run(&mut db, "admin", Command::BillPurchase { id: po });
    assert_eq!(grir(&db), 0.0);
    assert_sound(&db);
}

#[test]
fn goods_go_back_to_the_vendor_with_a_credit_note() {
    let (mut db, _, vendor) = new_company();
    let p = new_product(&mut db, "BOLT", "Stockable", 0.0);
    let po = sent_po(&mut db, vendor, p, 10.0, 5.0);
    run(&mut db, "admin", Command::ReceivePurchase { id: po });
    run(&mut db, "admin", Command::BillPurchase { id: po });
    let gr = db.receipts.iter().find(|r| !r.is_return()).unwrap().id;
    // Billed goods are not reversed but returned.
    refused(&mut db, "admin", Command::ReverseReceipt { id: gr });
    let rv = run(&mut db, "admin", Command::ReturnToVendor { id: gr }).id.unwrap();
    edit_lines(&mut db, EntityKind::Receipt, rv, |l| l[0]["quantity"] = json!(3.0));
    run(&mut db, "admin", Command::ValidateReceipt { id: rv });
    assert_eq!(db.on_hand(p, None), 7.0);
    let credit = db.get::<Receipt>(rv).unwrap().bill_id.expect("a draft credit note");
    let c = db.get::<Bill>(credit).unwrap();
    assert!(c.credit_note && c.status == InvoiceStatus::Draft && c.lines[0].quantity == 3.0);
    run(&mut db, "admin", Command::PostBill { id: credit });
    assert_eq!(grir(&db), 0.0);
    assert_eq!(db.get::<PurchaseOrder>(po).unwrap().status, PoStatus::Billed, "seven received and billed");
    // No more can go back than came in.
    let again = run(&mut db, "admin", Command::ReturnToVendor { id: gr }).id.unwrap();
    edit_lines(&mut db, EntityKind::Receipt, again, |l| l[0]["quantity"] = json!(8.0));
    refused(&mut db, "admin", Command::ValidateReceipt { id: again });
    assert_stock_value(&db, 35.0);
}

#[test]
fn a_receipt_not_billed_can_be_reversed() {
    let (mut db, _, vendor) = new_company();
    let p = new_product(&mut db, "BOLT", "Stockable", 0.0);
    let po = sent_po(&mut db, vendor, p, 10.0, 5.0);
    run(&mut db, "admin", Command::ReceivePurchase { id: po });
    let gr = db.receipts[0].id;
    run(&mut db, "admin", Command::ReverseReceipt { id: gr });
    assert_eq!(db.on_hand(p, None), 0.0);
    assert_eq!(db.get::<PurchaseOrder>(po).unwrap().status, PoStatus::Ordered, "the goods are to come again");
    assert_eq!(grir(&db), 0.0);
    assert_stock_value(&db, 0.0);
}

#[test]
fn stock_counts_post_their_differences_at_once() {
    let mut db = Database::fresh(TODAY);
    let p = new_product(&mut db, "COUNTED", "Stockable", 5.0);
    adjust_stock(&mut db, p, 10.0, 5.0);
    let wh = db.warehouses[0].id;
    let count = save(&mut db, "admin", EntityKind::StockCount, json!({"date": TODAY, "warehouse_id": wh}));
    let c = db.get::<StockCount>(count).unwrap();
    assert_eq!((c.lines.len(), c.lines[0].expected), (1, 10.0), "a snapshot of the stock");
    // While the warehouse is counted, no goods move there.
    let record = json!({"date": TODAY, "product_id": p, "warehouse_id": wh, "quantity": 1.0, "unit_cost": 5.0});
    refused(&mut db, "admin", Command::Save { kind: EntityKind::StockMove, record });
    // Counted with the scanner: eight.
    run(&mut db, "admin", Command::ScanItem { kind: EntityKind::StockCount, id: count, code: "counted".into(), quantity: 8.0 });
    assert_eq!(db.get::<StockCount>(count).unwrap().lines[0].counted, Some(8.0));
    // The stock taken in above went through inventory adjustments too.
    let before = db.balance_of_code("5100", None);
    run(&mut db, "admin", Command::PostCount { id: count });
    assert_eq!(db.on_hand(p, None), 8.0);
    assert!(util::same_amount((db.balance_of_code("5100", None) - before).abs(), 10.0), "two missing at 5.00");
    assert_stock_value(&db, 40.0);
    // Posted: goods move again.
    adjust_stock(&mut db, p, 2.0, 5.0);
}

#[test]
fn units_of_measure_convert_to_the_stock_unit() {
    let (mut db, customer, _) = new_company();
    let p = save(&mut db, "admin", EntityKind::Product, json!({"sku": "WATER", "name": "Water", "kind": "Stockable", "cost_price": 1.0, "active": true,
        "units": [{"unit": "box", "factor": 12.0, "barcode": "BOX-WATER"}], "sales_unit": "box"}));
    adjust_stock(&mut db, p, 30.0, 1.0);
    let line = json!({"product_id": p, "quantity": 2.0, "unit": "box", "unit_price": 24.0, "tax_rate": 19.0});
    let order = save(&mut db, "admin", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY, "lines": [line]}));
    run(&mut db, "admin", Command::ConfirmSalesOrder { id: order });
    run(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    assert_eq!(db.on_hand(p, None), 6.0, "two boxes of twelve");
    let inv = run(&mut db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    assert!(util::same_amount(totals(&db.get::<Invoice>(inv).unwrap().lines).0, 48.0));
    // A unit the product does not have is refused.
    let line = json!({"product_id": p, "quantity": 1.0, "unit": "crate", "unit_price": 24.0, "tax_rate": 19.0});
    refused(&mut db, "admin", Command::Save { kind: EntityKind::SalesOrder, record: json!({"customer_id": customer, "date": TODAY, "lines": [line]}) });
    assert_eq!(db.product_by_code("BOX-WATER"), Some((p, 12.0)), "a box's barcode counts twelve");
    assert_stock_value(&db, 6.0);
}

#[test]
fn reserved_stock_is_not_promised_twice() {
    let (mut db, customer, _) = new_company();
    let p = new_product(&mut db, "SCARCE", "Stockable", 10.0);
    adjust_stock(&mut db, p, 5.0, 10.0);
    change_settings(&mut db, |s| s.stock.availability = AvailabilityRule::Refuse);
    confirmed_order(&mut db, customer, p, 4.0, 20.0);
    assert_eq!((db.reserved(p, None), db.available(p, None)), (4.0, 1.0));
    let line = json!({"product_id": p, "quantity": 2.0, "unit_price": 20.0, "tax_rate": 19.0});
    let second = save(&mut db, "admin", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY, "lines": [line]}));
    refused(&mut db, "admin", Command::ConfirmSalesOrder { id: second });
    change_settings(&mut db, |s| s.stock.availability = AvailabilityRule::Warn);
    let out = run(&mut db, "admin", Command::ConfirmSalesOrder { id: second });
    assert!(out.message.contains("SCARCE") || out.message.to_lowercase().contains("available"), "{}", out.message);
    assert_sound(&db);
}

#[test]
fn landed_costs_raise_the_cost_of_goods_still_in_stock() {
    let (mut db, customer, vendor) = new_company();
    let p = new_product(&mut db, "CRATE", "Stockable", 0.0);
    let po = sent_po(&mut db, vendor, p, 10.0, 10.0);
    run(&mut db, "admin", Command::ReceivePurchase { id: po });
    let gr = db.receipts[0].id;
    let order = confirmed_order(&mut db, customer, p, 4.0, 30.0);
    run(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    assert_stock_value(&db, 60.0);
    // Freight of 50: six of ten are still here, so 30 go to their value and 20
    // to the cost of what was sold.
    let freight = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": vendor, "date": TODAY, "vendor_reference": "FR-1",
        "lines": [{"description": "Freight", "quantity": 1.0, "unit_price": 50.0, "tax_rate": 19.0}], "landed_receipts": [{"receipt_id": gr}]}));
    run(&mut db, "admin", Command::PostBill { id: freight });
    assert_eq!(db.get::<Product>(p).unwrap().cost_price, 15.0);
    assert_stock_value(&db, 90.0);
    // Its cost is in the goods: it is not taken back by cancelling.
    refused(&mut db, "admin", Command::Cancel { kind: EntityKind::Bill, id: freight });
}

#[test]
fn goods_in_quarantine_wait_for_their_inspection() {
    let (mut db, customer, vendor) = new_company();
    change_settings(&mut db, |s| s.stock.quarantine_receipts = true);
    let p = new_product(&mut db, "CHECKED", "Stockable", 0.0);
    let po = sent_po(&mut db, vendor, p, 5.0, 10.0);
    run(&mut db, "admin", Command::ReceivePurchase { id: po });
    assert_eq!((db.on_hand(p, None), db.usable(p, None), db.quarantined(p, None)), (5.0, 0.0, 5.0));
    let order = confirmed_order(&mut db, customer, p, 5.0, 20.0);
    refused(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    let inspection = db.inspections.iter().find(|i| i.product_id == Some(p)).expect("an incoming inspection").id;
    run(&mut db, "admin", Command::SetStage { kind: EntityKind::Inspection, id: inspection, stage: "Passed".into() });
    assert_eq!(db.usable(p, None), 5.0);
    run(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    assert_stock_value(&db, 0.0);
}

#[test]
fn lots_are_required_shipped_first_expiring_first_and_traced() {
    let (mut db, customer, vendor) = new_company();
    let p = save(&mut db, "admin", EntityKind::Product, json!({"sku": "MILK", "name": "Milk", "kind": "Stockable", "active": true, "tracking": "Lot"}));
    let po = sent_po(&mut db, vendor, p, 10.0, 1.0);
    // Receiving everything at once needs the lots.
    refused(&mut db, "admin", Command::ReceivePurchase { id: po });
    let gr = run(&mut db, "admin", Command::CreateReceipt { id: po }).id.unwrap();
    refused(&mut db, "admin", Command::ValidateReceipt { id: gr });
    edit_lines(&mut db, EntityKind::Receipt, gr, |l| {
        let mut b = l[0].clone();
        l[0]["quantity"] = json!(6.0);
        l[0]["lot"] = json!("LATE");
        l[0]["expiry_date"] = json!("2027-03-31");
        b["quantity"] = json!(4.0);
        b["lot"] = json!("EARLY");
        b["expiry_date"] = json!("2027-01-15");
        l.push(b);
    });
    run(&mut db, "admin", Command::ValidateReceipt { id: gr });
    let order = confirmed_order(&mut db, customer, p, 5.0, 2.0);
    let dn = run(&mut db, "admin", Command::CreateDelivery { id: order }).id.unwrap();
    let lots: Vec<(String, f64)> = db.get::<Delivery>(dn).unwrap().lines.iter().map(|l| (l.lot.clone(), l.quantity)).collect();
    assert_eq!(lots, vec![("EARLY".to_string(), 4.0), ("LATE".to_string(), 1.0)], "first expiring, first out");
    run(&mut db, "admin", Command::ShipDelivery { id: dn });
    let trace = db.lot_trace("EARLY");
    assert!(trace.iter().any(|t| t.kind == MoveKind::Receipt) && trace.iter().any(|t| t.kind == MoveKind::Delivery && t.partner.contains("Customer")), "{trace:?}");
    assert_eq!(db.expiring_lots("2027-03-10").len(), 1, "only LATE is left, within 30 days of its date");
    assert_sound(&db);
}

#[test]
fn serial_numbers_are_unique() {
    let (mut db, _, vendor) = new_company();
    let p = save(&mut db, "admin", EntityKind::Product, json!({"sku": "PHONE", "name": "Phone", "kind": "Stockable", "active": true, "tracking": "Serial"}));
    let po = sent_po(&mut db, vendor, p, 2.0, 100.0);
    let gr = run(&mut db, "admin", Command::CreateReceipt { id: po }).id.unwrap();
    edit_lines(&mut db, EntityKind::Receipt, gr, |l| l[0]["lot"] = json!("SN-1, SN-1"));
    refused(&mut db, "admin", Command::ValidateReceipt { id: gr });
    edit_lines(&mut db, EntityKind::Receipt, gr, |l| l[0]["lot"] = json!("SN-1, SN-2"));
    run(&mut db, "admin", Command::ValidateReceipt { id: gr });
    let po2 = sent_po(&mut db, vendor, p, 1.0, 100.0);
    let gr2 = run(&mut db, "admin", Command::CreateReceipt { id: po2 }).id.unwrap();
    edit_lines(&mut db, EntityKind::Receipt, gr2, |l| l[0]["lot"] = json!("SN-2"));
    let e = refused(&mut db, "admin", Command::ValidateReceipt { id: gr2 });
    assert!(e.contains("already in stock"), "{e}");
    assert_sound(&db);
}

#[test]
fn planning_buys_from_the_best_vendor_price_in_order_multiples() {
    let (mut db, _, vendor) = new_company();
    let p = save(&mut db, "admin", EntityKind::Product, json!({"sku": "BULK", "name": "Bulk", "kind": "Stockable", "cost_price": 4.0, "active": true,
        "reorder_level": 10.0, "order_multiple": 15.0}));
    save(&mut db, "admin", EntityKind::VendorPrice, json!({"vendor_id": vendor, "product_id": p, "vendor_sku": "V-BULK", "price": 3.0, "min_qty": 20.0, "lead_time_days": 12}));
    let row = db.mrp(TODAY).into_iter().find(|r| r.product_id == p).unwrap();
    // Twice the reorder level is 20, in multiples of 15: 30.
    assert_eq!((row.suggested, row.vendor_id, row.due.as_str()), (30.0, Some(vendor), util::add_days(TODAY, 12).as_str()));
    run(&mut db, "admin", Command::RunMrp);
    let po = db.purchase_orders.iter().find(|o| o.lines.iter().any(|l| l.product_id == Some(p))).unwrap();
    assert_eq!((po.lines[0].quantity, po.lines[0].unit_price), (30.0, 3.0));
    // A new order line gets the vendor's price.
    let line = json!({"product_id": p, "quantity": 20.0, "tax_rate": 19.0});
    let po = save(&mut db, "admin", EntityKind::PurchaseOrder, json!({"vendor_id": vendor, "date": TODAY, "lines": [line]}));
    assert_eq!(db.get::<PurchaseOrder>(po).unwrap().lines[0].unit_price, 3.0);
}

#[test]
fn inventory_reports_agree_with_the_books() {
    let (mut db, customer, vendor) = new_company();
    let p = new_product(&mut db, "REPORTED", "Stockable", 0.0);
    let po = sent_po(&mut db, vendor, p, 10.0, 2.0);
    run(&mut db, "admin", Command::ReceivePurchase { id: po });
    let order = confirmed_order(&mut db, customer, p, 3.0, 5.0);
    run(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    let value: f64 = db.valuation_at(TODAY).iter().map(|r| r.value).sum();
    assert!(util::same_amount(value, db.balance_of_code("1200", None)), "valuation {value}");
    assert!(db.valuation_at("2026-01-01").iter().all(|r| r.quantity == 0.0), "nothing before");
    let m = db.movement_summary("2026-12-01", "2026-12-31").into_iter().find(|r| r.product_id == p).unwrap();
    assert_eq!((m.opening, m.received, m.issued, m.closing), (0.0, 10.0, -3.0, 7.0));
    let aging = db.stock_aging(TODAY).into_iter().find(|r| r.product_id == p).unwrap();
    assert_eq!((aging.quantity, aging.buckets[0]), (7.0, 7.0));
    assert_sound(&db);
}

// ───────────────────────── finance: banking, terms, year-end ─────────────────────────

fn fin(action: FinanceAction) -> Command {
    Command::Finance { action }
}

/// A fresh company with one customer and one vendor, in euros.
fn fin_company() -> (Database, Id, Id) {
    let (mut db, customer, vendor) = new_company();
    change_settings(&mut db, |s| s.currency = "EUR".into());
    (db, customer, vendor)
}

/// A posted invoice of `net` plus 19 % VAT; `extra` sets more fields.
fn fin_invoice(db: &mut Database, customer: Id, net: f64, extra: Value) -> Id {
    let mut record = json!({"customer_id": customer, "date": TODAY, "lines": [service_line(net)]});
    for (k, v) in extra.as_object().unwrap() {
        record[k] = v.clone();
    }
    let id = save(db, "admin", EntityKind::Invoice, record);
    run(db, "admin", Command::PostInvoice { id });
    id
}

/// A posted vendor bill of `net` plus 19 % VAT.
fn fin_bill(db: &mut Database, vendor: Id, net: f64, extra: Value) -> Id {
    let reference = format!("FIN-{}", db.bills.len() + 1);
    let mut record = json!({"vendor_id": vendor, "date": TODAY, "vendor_reference": reference, "lines": [service_line(net)]});
    for (k, v) in extra.as_object().unwrap() {
        record[k] = v.clone();
    }
    let id = save(db, "admin", EntityKind::Bill, record);
    run(db, "admin", Command::PostBill { id });
    id
}

fn bank_line(db: &mut Database, amount: f64, text: &str) -> Id {
    save(db, "admin", EntityKind::BankTransaction, json!({"date": TODAY, "description": text, "amount": amount}))
}

fn balance(db: &Database, code: &str) -> f64 {
    db.balance_of_code(code, None)
}

#[test]
fn payment_terms_set_due_dates_and_book_the_early_payment_discount() {
    let (mut db, customer, _) = fin_company();
    let inv = fin_invoice(&mut db, customer, 100.0, json!({"payment_term": "2/10N30", "date": "2026-12-01"}));
    let i = db.get::<Invoice>(inv).unwrap().clone();
    assert_eq!((i.due_date.as_str(), i.early_pct, i.early_until.as_str()), ("2026-12-31", 2.0, "2026-12-11"));
    assert!(db.payment_term_note(&i).unwrap().contains("2 % discount"), "printed on the invoice");
    // Paid within the discount period, less the discount: the rest is booked as discount.
    let paid = Command::RegisterPayment {
        direction: PaymentDirection::Incoming,
        doc_id: inv,
        amount: 116.62,
        method: "Bank".into(),
        date: "2026-12-10".into(),
        reference: String::new(),
    };
    run(&mut db, "admin", paid);
    assert_eq!(db.get::<Invoice>(inv).unwrap().status, InvoiceStatus::Paid);
    let discount = db.payments.iter().find(|p| p.invoice_id == Some(inv) && p.kind == PaymentKind::Discount).expect("a discount");
    assert!(util::same_amount(discount.amount, 2.38));
    // The net discount is an expense of sales (income account 4700 below zero), its VAT is corrected.
    assert!(util::same_amount(balance(&db, "4700"), -2.0), "{}", balance(&db, "4700"));
    assert!(util::same_amount(balance(&db, "2100"), 18.62));
    assert_sound(&db);
}

#[test]
fn bank_statements_are_imported_once_and_settle_open_items_by_themselves() {
    let (mut db, customer, _) = fin_company();
    let inv = fin_invoice(&mut db, customer, 100.0, json!({}));
    let number = db.get::<Invoice>(inv).unwrap().number.clone();
    change_settings(&mut db, |s| {
        s.finance.auto_match_open_items = true;
        s.finance.match_rules.push(MatchRule { text: "account fee".into(), account: "6800".into(), auto: true, ..Default::default() });
    });
    let csv = format!("10.12.2026;Payment {number} thanks;119,00;E2E-1\n11.12.2026;Account fee December;-4,50;\n");
    let import = || fin(FinanceAction::ImportStatement { bank_account: String::new(), format: StatementFormat::Csv, content: csv.clone(), profile: None });
    run(&mut db, "admin", import());
    assert_eq!(db.get::<Invoice>(inv).unwrap().status, InvoiceStatus::Paid, "the line names the invoice and pays it exactly");
    assert!(db.bank_transactions.iter().all(|t| t.status != BankStatus::Unmatched));
    assert!(util::same_amount(balance(&db, "6800"), 4.5), "the fee by the matching rule");
    let e = refused(&mut db, "admin", import());
    assert!(e.contains("imported before"), "{e}");
    assert_sound(&db);
}

#[test]
fn camt_statements_of_another_account_are_refused() {
    let (mut db, _, _) = fin_company();
    change_settings(&mut db, |s| s.finance.bank_accounts[0].iban = "DE02120300000000202051".into());
    let xml = r#"<Document><BkToCstmrStmt><Stmt><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct><Ntry><Amt Ccy="EUR">10.00</Amt><CdtDbtInd>CRDT</CdtDbtInd><BookgDt><Dt>2026-12-01</Dt></BookgDt><AddtlNtryInf>Interest</AddtlNtryInf></Ntry></Stmt></BkToCstmrStmt></Document>"#;
    let cmd = |content: &str| fin(FinanceAction::ImportStatement { bank_account: String::new(), format: StatementFormat::Camt053, content: content.into(), profile: None });
    let e = refused(&mut db, "admin", cmd(xml));
    assert!(e.contains("Choose the right bank account"), "{e}");
    run(&mut db, "admin", cmd(&xml.replace("DE89370400440532013000", "DE02120300000000202051")));
    assert_eq!(db.bank_transactions.len(), 1);
}

#[test]
fn one_bank_line_settles_invoices_and_a_bill_with_discount_and_fees() {
    let (mut db, customer, vendor) = fin_company();
    let a = fin_invoice(&mut db, customer, 100.0, json!({"payment_term": "2/10N30", "date": "2026-12-05"}));
    let b = fin_invoice(&mut db, customer, 50.0, json!({}));
    let bill = fin_bill(&mut db, vendor, 10.0, json!({}));
    // 116.62 (119.00 less 2 %) + 59.50 − 11.90 − 1.00 bank fees
    let line = bank_line(&mut db, 163.22, "Netting");
    let item = |invoice_id: Option<Id>, bill_id: Option<Id>, amount: f64, rest: ItemRest| SettleItem { invoice_id, bill_id, amount, rest };
    let items = vec![item(Some(a), None, 116.62, ItemRest::Discount), item(Some(b), None, 59.5, ItemRest::Open), item(None, Some(bill), 11.9, ItemRest::Open)];
    let settle = |rest: LineRest, items: Vec<SettleItem>| fin(FinanceAction::SettleBankLine { id: line, items, rest, account: String::new(), tax_code: String::new(), customer_id: None });
    let e = refused(&mut db, "admin", settle(LineRest::None, items.clone()));
    assert!(e.contains("not explained"), "{e}");
    run(&mut db, "admin", settle(LineRest::Fees, items));
    for i in [a, b] {
        assert_eq!(db.get::<Invoice>(i).unwrap().status, InvoiceStatus::Paid);
    }
    assert_eq!(db.get::<Bill>(bill).unwrap().status, InvoiceStatus::Paid);
    let t = db.get::<BankTransaction>(line).unwrap();
    assert_eq!((t.status, t.payment_ids.len()), (BankStatus::Matched, 3));
    assert!(util::same_amount(balance(&db, "6800"), 1.0));
    assert!(util::same_amount(balance(&db, "1000"), 163.22));
    assert_sound(&db);
}

#[test]
fn money_without_an_invoice_waits_as_customer_credit() {
    let (mut db, customer, _) = fin_company();
    let line = bank_line(&mut db, 200.0, "Advance payment");
    let settle = fin(FinanceAction::SettleBankLine { id: line, items: vec![], rest: LineRest::Unapplied, account: String::new(), tax_code: String::new(), customer_id: Some(customer) });
    run(&mut db, "admin", settle);
    assert!(util::same_amount(balance(&db, "2150"), 200.0));
    let payment = db.customer_credit_payments(customer)[0].id;
    let inv = fin_invoice(&mut db, customer, 100.0, json!({}));
    run(&mut db, "admin", fin(FinanceAction::ApplyCustomerCredit { payment_id: payment, invoice_id: inv, amount: 0.0 }));
    assert_eq!(db.get::<Invoice>(inv).unwrap().status, InvoiceStatus::Paid);
    assert!(util::same_amount(balance(&db, "2150"), 81.0));
    assert!(util::same_amount(Database::unapplied_left(db.get::<Payment>(payment).unwrap()), 81.0));
    let statement = db.partner_statement(true, customer, "", "");
    assert!(util::same_amount(statement.closing, -81.0), "the customer has 81.00 credit: {}", statement.closing);
    assert_sound(&db);
}

#[test]
fn a_reversed_payment_opens_its_invoice_again() {
    let (mut db, customer, _) = fin_company();
    let inv = fin_invoice(&mut db, customer, 100.0, json!({}));
    run(&mut db, "admin", pay(PaymentDirection::Incoming, inv, 119.0));
    let p = db.payments.iter().find(|p| p.invoice_id == Some(inv)).unwrap().id;
    run(&mut db, "admin", fin(FinanceAction::ReversePayment { id: p, date: String::new() }));
    let i = db.get::<Invoice>(inv).unwrap();
    assert_eq!((i.status, i.open_amount()), (InvoiceStatus::Posted, 119.0));
    assert!(util::same_amount(balance(&db, "1000"), 0.0));
    let e = refused(&mut db, "admin", fin(FinanceAction::ReversePayment { id: p, date: String::new() }));
    assert!(e.contains("already been reversed"), "{e}");
    // Paid again, properly.
    run(&mut db, "admin", pay(PaymentDirection::Incoming, inv, 119.0));
    assert_sound(&db);
}

#[test]
fn small_remainders_and_bad_debts_are_written_off_with_their_vat() {
    let (mut db, customer, _) = fin_company();
    let a = fin_invoice(&mut db, customer, 100.0, json!({}));
    run(&mut db, "admin", pay(PaymentDirection::Incoming, a, 118.0));
    run(&mut db, "admin", fin(FinanceAction::WriteOffInvoice { id: a, date: String::new(), bad_debt: false }));
    assert_eq!(db.get::<Invoice>(a).unwrap().status, InvoiceStatus::Paid);
    assert!(util::same_amount(balance(&db, "6850"), 0.84), "1.00 less its VAT: {}", balance(&db, "6850"));
    let b = fin_invoice(&mut db, customer, 1000.0, json!({}));
    let e = refused(&mut db, "admin", fin(FinanceAction::WriteOffInvoice { id: b, date: String::new(), bad_debt: false }));
    assert!(e.contains("bad debt"), "{e}");
    run(&mut db, "admin", fin(FinanceAction::WriteOffInvoice { id: b, date: String::new(), bad_debt: true }));
    assert!(util::same_amount(balance(&db, "6850"), 1000.84));
    assert!(util::same_amount(balance(&db, "2100"), 18.84), "the VAT of what was never paid is taken back");
    assert_sound(&db);
}

#[test]
fn payment_runs_pay_bills_by_sepa_credit_transfer() {
    let (mut db, _, vendor) = fin_company();
    change_settings(&mut db, |s| s.finance.bank_accounts[0].iban = "DE89370400440532013000".into());
    let mut v = serde_json::to_value(db.get::<Vendor>(vendor).unwrap()).unwrap();
    v["iban"] = json!("DE02 1203 0000 0000 2020 51");
    save(&mut db, "admin", EntityKind::Vendor, v);
    let bill = fin_bill(&mut db, vendor, 100.0, json!({"due_date": "2026-12-20"}));
    let held = fin_bill(&mut db, vendor, 50.0, json!({"due_date": "2026-12-20", "payment_block": true}));
    let rows = db.payment_proposal(TODAY, "2026-12-31");
    assert_eq!(rows.iter().map(|r| r.bill_id).collect::<Vec<_>>(), vec![bill], "a held bill is not proposed");
    assert!(rows[0].problem.is_empty() && util::same_amount(rows[0].pay, 119.0));
    let xml = db.sepa_vendor_payments(&[bill], TODAY, "", &format!("{TODAY}T10:00:00")).unwrap();
    assert!(xml.contains("pain.001.001.09") && xml.contains("<InstdAmt Ccy=\"EUR\">119.00</InstdAmt>"));
    assert!(db.sepa_vendor_payments(&[held], TODAY, "", &format!("{TODAY}T10:00:00")).is_err());
    run(&mut db, "admin", fin(FinanceAction::RecordPaymentRun { bill_ids: vec![bill], date: TODAY.into(), bank_account: String::new() }));
    let b = db.get::<Bill>(bill).unwrap();
    assert_eq!((b.status, b.payment_run.as_str()), (InvoiceStatus::Paid, TODAY));
    assert!(db.payment_proposal(TODAY, "2026-12-31").is_empty());
    assert_sound(&db);
}

#[test]
fn direct_debits_collect_invoices_under_the_customers_mandate() {
    let (mut db, customer, _) = fin_company();
    change_settings(&mut db, |s| {
        s.finance.bank_accounts[0].iban = "DE89370400440532013000".into();
        s.finance.creditor_id = "DE98ZZZ09999999999".into();
    });
    let mut c = serde_json::to_value(db.get::<Customer>(customer).unwrap()).unwrap();
    c["mandate_active"] = json!(true);
    c["mandate_iban"] = json!("DE02120300000000202051");
    let e = refused(&mut db, "admin", Command::Save { kind: EntityKind::Customer, record: c.clone() });
    assert!(e.contains("reference"), "{e}");
    c["mandate_reference"] = json!("M-1");
    c["mandate_signed_on"] = json!("2026-01-15");
    save(&mut db, "admin", EntityKind::Customer, c);
    let inv = fin_invoice(&mut db, customer, 100.0, json!({"due_date": "2026-12-20"}));
    let rows = db.direct_debit_proposal("2026-12-31");
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].sequence, rows[0].problem.as_str()), (MandateSequence::First, ""));
    let xml = db.sepa_direct_debits(&[inv], "2026-12-20", "", &format!("{TODAY}T10:00:00")).unwrap();
    assert!(xml.contains("pain.008.001.08") && xml.contains("<SeqTp>FRST</SeqTp>") && xml.contains("<MndtId>M-1</MndtId>"));
    run(&mut db, "admin", fin(FinanceAction::RecordDirectDebits { invoice_ids: vec![inv], date: "2026-12-20".into(), bank_account: String::new() }));
    assert_eq!(db.get::<Invoice>(inv).unwrap().status, InvoiceStatus::Paid);
    assert_eq!(db.get::<Customer>(customer).unwrap().mandate_sequence, MandateSequence::Recurring);
    assert!(db.direct_debit_proposal("2026-12-31").is_empty());
    assert_sound(&db);
}

#[test]
fn dunning_levels_set_the_letters_fees_and_interest() {
    let (mut db, customer, _) = fin_company();
    change_settings(&mut db, |s| {
        s.finance.dunning_fees_post = true;
        s.finance.dunning_levels = vec![
            DunningLevel { days: 7, fee: 5.0, interest_pct: 9.0, title: "Reminder".into(), text: "Please pay {number}: {total}".into() },
            DunningLevel { days: 21, fee: 10.0, interest_pct: 9.0, title: "Last reminder".into(), text: "Last call for {number}".into() },
        ];
    });
    let inv = fin_invoice(&mut db, customer, 100.0, json!({"date": "2026-11-01", "due_date": "2026-11-15"}));
    let rows = db.dunning_proposal(TODAY);
    assert_eq!(rows.len(), 1);
    // 28 days late: 119.00 × 9 % × 28 / 365
    assert_eq!((rows[0].level, rows[0].fee, rows[0].interest), (1, 5.0, 0.82));
    run(&mut db, "admin", fin(FinanceAction::RunDunning { invoice_ids: vec![inv] }));
    let i = db.get::<Invoice>(inv).unwrap().clone();
    assert_eq!(i.reminder_level, 1);
    let (title, text) = db.reminder_letter(&i, TODAY).unwrap();
    assert_eq!(title, "Reminder");
    assert!(text.contains(&i.number) && text.contains("124.82"), "{text}");
    // The charges are invoiced to the customer.
    let charges = db.invoices.iter().find(|x| x.id != inv && x.customer_id == Some(customer)).expect("an invoice of the charges");
    assert!(util::same_amount(charges.total(), 5.82));
    assert!(db.dunning_proposal(TODAY).iter().all(|r| r.invoice_id != inv), "not twice a day");
    assert_sound(&db);
}

#[test]
fn closing_a_year_moves_its_result_to_retained_earnings() {
    let (mut db, _, _) = fin_company();
    let other = save(&mut db, "admin", EntityKind::Account, json!({"code": "1810", "name": "Other receivables", "kind": "Asset"}));
    let income = db.acct("4900").unwrap();
    let je = save(&mut db, "admin", EntityKind::JournalEntry, json!({"date": "2025-06-30", "memo": "Commission", "lines": [
        {"account_id": other, "debit": 500.0}, {"account_id": income, "credit": 500.0}]}));
    run(&mut db, "admin", Command::PostJournal { id: je });
    let e = refused(&mut db, "admin", fin(FinanceAction::CloseYear { year: 2026 }));
    assert!(e.contains("from the day after"), "{e}");
    assert!(!db.closing_checklist(2025).last().unwrap().done);
    run(&mut db, "admin", fin(FinanceAction::CloseYear { year: 2025 }));
    assert!(util::same_amount(balance(&db, "3100"), 500.0));
    assert!(util::same_amount(db.profit_and_loss("2025-01-01", "2025-12-31").result, 500.0), "the year still shows its result");
    assert!(util::same_amount(db.balance_sheet("2026-12-31").result, 0.0), "balanced");
    assert_eq!(db.settings.books_closed_until, "2025-12-31");
    assert!(db.closing_checklist(2025).last().unwrap().done);
    refused(&mut db, "admin", fin(FinanceAction::CloseYear { year: 2025 }));
    // Changing the settings does not take the closing back.
    change_settings(&mut db, |s| s.finance.year_ends.clear());
    assert!(db.year_end(2025).is_some());
    run(&mut db, "admin", fin(FinanceAction::ReopenYear { year: 2025 }));
    assert!(util::same_amount(balance(&db, "3100"), 0.0));
    assert!(db.year_end(2025).is_none());
    assert!(db.settings.books_closed_until.as_str() < "2025-01-01");
    assert_sound(&db);
}

#[test]
fn recurring_entries_and_accruals_post_when_due() {
    let (mut db, _, _) = fin_company();
    save(&mut db, "admin", EntityKind::Account, json!({"code": "2900", "name": "Accrued liabilities", "kind": "Liability"}));
    let line = |account: &str, debit: f64, credit: f64| RecurringLine { account: account.into(), description: String::new(), debit, credit };
    change_settings(&mut db, |s| {
        s.finance.recurring.push(RecurringEntry {
            name: "Rent".into(),
            cycle: BillingCycle::Monthly,
            next_date: "2026-10-01".into(),
            lines: vec![line("6100", 500.0, 0.0), line("2900", 0.0, 500.0)],
            active: true,
            ..Default::default()
        })
    });
    let out = run(&mut db, "admin", fin(FinanceAction::RunRecurring { date: String::new() }));
    assert!(out.message.contains("3 recurring entries"), "{}", out.message);
    assert!(util::same_amount(balance(&db, "6100"), 1500.0));
    assert_eq!(db.settings.finance.recurring[0].next_date, "2027-01-01");
    let again = run(&mut db, "admin", fin(FinanceAction::RunRecurring { date: String::new() }));
    assert!(again.message.contains("Nothing due"), "{}", again.message);
    // An accrual entered by hand is reversed on the first day of the next month.
    let (expense, accrued) = (db.acct("6500").unwrap(), db.acct("2900").unwrap());
    let je = save(&mut db, "admin", EntityKind::JournalEntry, json!({"date": TODAY, "memo": "Audit fee", "auto_reverse": true, "lines": [
        {"account_id": expense, "debit": 100.0}, {"account_id": accrued, "credit": 100.0}]}));
    run(&mut db, "admin", Command::PostJournal { id: je });
    let reversal = db.get::<JournalEntry>(je).unwrap().reversed_by.and_then(|r| db.get::<JournalEntry>(r)).expect("reversed");
    assert_eq!(reversal.date, "2027-01-01");
    assert!(util::same_amount(db.balance_of_code("2900", Some("2026-12-31")), 1600.0));
    assert!(util::same_amount(balance(&db, "2900"), 1500.0));
    assert_sound(&db);
}

#[test]
fn service_periods_spread_revenue_over_their_months() {
    let (mut db, customer, _) = fin_company();
    change_settings(&mut db, |s| s.finance.defer_service_periods = true);
    let inv = fin_invoice(&mut db, customer, 300.0, json!({"service_from": "2026-12-01", "service_to": "2027-02-28"}));
    assert!(util::same_amount(balance(&db, "4000"), 100.0), "December's share: {}", balance(&db, "4000"));
    assert!(util::same_amount(balance(&db, "2160"), 200.0));
    assert_eq!(db.get::<Invoice>(inv).unwrap().deferrals.len(), 3);
    assert!(util::same_amount(db.vat_return("2026-12-01", "2026-12-31").sales_net, 300.0), "the VAT return has the whole sale");
    let out = run(&mut db, "admin", fin(FinanceAction::RunRecurring { date: String::new() }));
    assert!(out.message.contains("Nothing due"), "January has not started: {}", out.message);
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::Invoice, id: inv });
    assert!(util::same_amount(balance(&db, "4000"), 0.0));
    assert!(util::same_amount(balance(&db, "2160"), 0.0));
    assert_sound(&db);
}

#[test]
fn a_bill_line_becomes_an_asset_and_its_sale_books_the_loss_and_the_proceeds() {
    let (mut db, _, vendor) = fin_company();
    let bill = fin_bill(&mut db, vendor, 1200.0, json!({}));
    let capitalize = || fin(FinanceAction::CapitalizeBillLine { bill_id: bill, line: 0, asset_class: "IT".into(), name: "Laptop".into() });
    run(&mut db, "admin", capitalize());
    let asset = db.assets.iter().find(|a| a.bill_id == Some(bill)).unwrap().clone();
    assert_eq!((asset.cost, asset.useful_life_months, asset.asset_class.as_str()), (1200.0, 36, "IT"));
    assert!(util::same_amount(balance(&db, "1500"), 1200.0));
    assert!(util::same_amount(balance(&db, "6900"), 0.0), "out of the expenses");
    refused(&mut db, "admin", capitalize());
    run(&mut db, "admin", fin(FinanceAction::DisposeAsset { id: asset.id, date: TODAY.into(), proceeds: 1000.0, tax_code: String::new(), bank_account: String::new() }));
    let a = db.get::<Asset>(asset.id).unwrap();
    assert_eq!((a.status, a.disposed_on.as_str(), a.proceeds), (AssetStatus::Disposed, TODAY, 1000.0));
    assert!(util::same_amount(balance(&db, "1500"), 0.0));
    // December, the month of the sale, is depreciated first: 1200 / 36.
    assert!(util::same_amount(a.accumulated_depreciation, 33.33), "{}", a.accumulated_depreciation);
    assert!(util::same_amount(balance(&db, "6880"), 1166.67), "the book value");
    assert!(util::same_amount(balance(&db, "4800"), 1000.0), "the proceeds");
    assert!(util::same_amount(balance(&db, "1000"), 1000.0));
    assert_sound(&db);
}

#[test]
fn cash_accounts_pay_documents_and_bank_ledgers_can_be_locked() {
    let (mut db, customer, _) = fin_company();
    save(&mut db, "admin", EntityKind::Account, json!({"code": "1010", "name": "Petty cash", "kind": "Asset"}));
    change_settings(&mut db, |s| {
        s.finance.bank_accounts.push(BankAccount { code: "CASH".into(), name: "Petty cash".into(), kind: BankAccountKind::Cash, account: "1010".into(), default: false, ..Default::default() });
        s.finance.lock_bank_ledgers = true;
    });
    let inv = fin_invoice(&mut db, customer, 100.0, json!({}));
    let paid = FinanceAction::PayDocument {
        invoice_id: Some(inv),
        bill_id: None,
        amount: 119.0,
        date: String::new(),
        bank_account: "CASH".into(),
        reference: String::new(),
        rest: ItemRest::Open,
        amount_company: 0.0,
    };
    run(&mut db, "admin", fin(paid));
    assert!(util::same_amount(balance(&db, "1010"), 119.0));
    assert_eq!(db.payments.iter().find(|p| p.invoice_id == Some(inv)).unwrap().bank_account, "CASH");
    let (bank, cash, income) = (db.acct("1000").unwrap(), db.acct("1010").unwrap(), db.acct("4900").unwrap());
    let entry = |db: &mut Database, account: Id| {
        save(db, "admin", EntityKind::JournalEntry, json!({"date": TODAY, "memo": "By hand", "lines": [{"account_id": account, "debit": 10.0}, {"account_id": income, "credit": 10.0}]}))
    };
    let je = entry(&mut db, bank);
    let e = refused(&mut db, "admin", Command::PostJournal { id: je });
    assert!(e.contains("payments and bank statement lines"), "{e}");
    let je = entry(&mut db, cash);
    run(&mut db, "admin", Command::PostJournal { id: je });
    // A bank account with payments stays.
    let mut settings = db.settings.clone();
    settings.finance.bank_accounts.retain(|b| b.code != "CASH");
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings });
    assert!(e.contains("cannot be removed"), "{e}");
    assert_sound(&db);
}

#[test]
fn accounts_of_roles_are_the_companys_own() {
    let (mut db, _, _) = fin_company();
    save(&mut db, "admin", EntityKind::Account, json!({"code": "1899", "name": "Clearing", "kind": "Asset"}));
    change_settings(&mut db, |s| s.finance.account_roles.push(RoleAccount { role: AccountRole::Suspense, code: "1899".into() }));
    let line = bank_line(&mut db, 42.0, "Unknown sender");
    run(&mut db, "admin", fin(FinanceAction::SettleBankLine { id: line, items: vec![], rest: LineRest::Suspense, account: String::new(), tax_code: String::new(), customer_id: None }));
    assert!(util::same_amount(balance(&db, "1899"), -42.0), "money in that is not yet identified is credited to the suspense account");
    let mut settings = db.settings.clone();
    settings.finance.account_roles.push(RoleAccount { role: AccountRole::Revenue, code: "1899".into() });
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings });
    assert!(e.contains("each role needs its own account") || e.contains("type"), "{e}");
    assert_sound(&db);
}

#[test]
fn exports_for_the_tax_adviser_and_auditors() {
    let (mut db, customer, _) = fin_company();
    fin_invoice(&mut db, customer, 100.0, json!({}));
    let csv = db.bookings_export("2026-01-01", "2026-12-31");
    assert!(csv.lines().nth(1).unwrap().starts_with("Amount;D/C"));
    let account = db.subledger_number(true, customer);
    assert!(csv.lines().any(|l| l.starts_with("100,00;H;EUR;4000;") && l.contains(&format!(";{account};"))), "{csv}");
    let files = db.data_export("2026-01-01", "2026-12-31");
    assert_eq!(files[0].name, "index.xml");
    assert!(files[0].content.contains("<URL>journal.csv</URL>"));
    let journal = files.iter().find(|f| f.name == "journal.csv").unwrap();
    assert!(journal.content.lines().count() >= 4, "a header and the lines of the invoice");
}

#[test]
fn statements_of_account_and_ledger_reports_agree_with_the_books() {
    let (mut db, customer, _) = fin_company();
    let a = fin_invoice(&mut db, customer, 100.0, json!({}));
    fin_invoice(&mut db, customer, 50.0, json!({}));
    run(&mut db, "admin", pay(PaymentDirection::Incoming, a, 119.0));
    let statement = db.partner_statement(true, customer, "2026-01-01", "2026-12-31");
    assert!(util::same_amount(statement.closing, db.partner_balance(true, customer)));
    assert_eq!(statement.open_items.len(), 1);
    let receivables = db.acct("1100").unwrap();
    let gl = db.general_ledger(receivables, "2026-01-01", "2026-12-31");
    assert_eq!(gl.rows.len(), 3);
    assert!(util::same_amount(gl.closing, balance(&db, "1100")));
    let cf = db.cash_flow("2026-01-01", "2026-12-31");
    assert!(util::same_amount(cf.closing_cash, 119.0));
    assert!(util::same_amount(cf.change, cf.closing_cash - cf.opening_cash), "{cf:?}");
    assert!(!db.journal_list("2026-01-01", "2026-12-31").is_empty());
}

#[test]
fn receivables_and_payables_close_on_their_own_dates() {
    let (mut db, customer, vendor) = fin_company();
    let close = |ar: &str| fin(FinanceAction::CloseSubledgers { ar_until: ar.into(), ap_until: String::new() });
    refused(&mut db, "admin", close("2026-11-30"));
    change_settings(&mut db, |s| s.finance.lock_per_module = true);
    run(&mut db, "admin", close("2026-11-30"));
    let draft = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": "2026-11-15", "lines": [service_line(10.0)]}));
    let e = refused(&mut db, "admin", Command::PostInvoice { id: draft });
    assert!(e.contains("Receivables are closed"), "{e}");
    fin_bill(&mut db, vendor, 10.0, json!({"date": "2026-11-15"}));
    run(&mut db, "admin", fin(FinanceAction::MarkVatFiled { until: "2026-11-30".into() }));
    change_settings(&mut db, |s| {
        s.finance.ar_closed_until.clear();
        s.finance.vat_filed_until.clear();
    });
    assert_eq!((db.settings.finance.ar_closed_until.as_str(), db.settings.finance.vat_filed_until.as_str()), ("2026-11-30", "2026-11-30"));
}

// ── Self-service: every employee keeps their own HR, whatever their role ───

#[test]
fn a_salesperson_keeps_their_own_time_off_expenses_hours_and_payslips() {
    let mut db = demo();
    let lukas = db.user_by_name("lukas").unwrap().clone();
    assert!(!lukas.role.can(Module::Hr) && !lukas.role.can(Module::Payroll), "a role without HR and payroll");
    let me = staff_id(&db, "lukas");
    let mia = staff_id(&db, "mia");
    let day = util::add_days(TODAY, 30);
    // Time off: their own, not a colleague's; deciding stays with HR and managers.
    let leave = time_off(&mut db, "lukas", me, "Vacation", &day, &day, json!({"reason": "Family"}));
    let e = refused(&mut db, "lukas", Command::Save { kind: EntityKind::LeaveRequest, record: json!({"employee_id": mia, "kind": "Vacation", "start_date": day, "end_date": day}) });
    assert!(e.contains("your own"), "{e}");
    refused(&mut db, "lukas", Command::DecideLeave { id: leave, approve: true });
    let theirs = time_off(&mut db, "mia", mia, "Sick", &day, &day, json!({"reason": "Flu"}));
    refused(&mut db, "lukas", Command::Delete { kind: EntityKind::LeaveRequest, id: theirs });
    let cmd = edited(&db, EntityKind::LeaveRequest, theirs, "end_date", json!(util::add_days(&day, 1)));
    refused(&mut db, "lukas", cmd);
    // Expense claims with their receipt.
    let claim = |employee: Id| json!({"employee_id": employee, "date": TODAY, "amount": 42.0, "category": "Travel", "description": "Train"});
    let own_claim = save(&mut db, "lukas", EntityKind::ExpenseClaim, claim(me));
    let receipt = received("receipt.pdf", DocCategory::Receipt, b"%PDF-1.4 receipt");
    let doc = run(&mut db, "lukas", Command::Attach { kind: EntityKind::ExpenseClaim, id: own_claim, file: receipt.clone() }).id.unwrap();
    assert!(db.attachment_for(&lukas, doc).is_ok(), "their own receipt");
    refused(&mut db, "lukas", Command::Save { kind: EntityKind::ExpenseClaim, record: claim(mia) });
    let mias_claim = save(&mut db, "mia", EntityKind::ExpenseClaim, claim(mia));
    refused(&mut db, "lukas", Command::Delete { kind: EntityKind::ExpenseClaim, id: mias_claim });
    refused(&mut db, "lukas", Command::Attach { kind: EntityKind::ExpenseClaim, id: mias_claim, file: receipt });
    refused(&mut db, "lukas", Command::DecideExpense { id: own_claim, approve: true });
    // Working time and certificates.
    save(&mut db, "lukas", EntityKind::Attendance, json!({"employee_id": me, "date": "2026-12-11", "hours": 8.0}));
    refused(&mut db, "lukas", Command::Save { kind: EntityKind::Attendance, record: json!({"employee_id": mia, "date": "2026-12-11", "hours": 8.0}) });
    save(&mut db, "lukas", EntityKind::Training, json!({"employee_id": me, "title": "First aid", "issued_on": TODAY}));
    // Their own payslips, and nothing more of anybody else.
    run(&mut db, "felix", Command::RunPayroll { period: "2026-12".into() });
    assert!(db.payslips.iter().any(|p| p.employee_id == Some(mia)));
    let v = db.view_for(Some(&lukas));
    assert!(v.payslips.iter().any(|p| p.employee_id == Some(me) && p.period == "2026-12"), "their own payslip");
    assert!(v.payslips.iter().all(|p| p.employee_id == Some(me)) && v.payroll_rules.is_empty() && v.pay_items.is_empty());
    assert!(v.expense_claims.iter().all(|c| c.employee_id == Some(me)) && v.expense_claims.iter().any(|c| c.id == own_claim));
    assert!(v.attendance.iter().all(|a| a.employee_id == Some(me)) && v.trainings.iter().all(|t| t.employee_id == Some(me)));
    let seen = v.get::<LeaveRequest>(theirs).unwrap();
    // Not why, unless the colleague reports to them.
    let reports = db.team_of(lukas.employee_id).contains(&mia);
    assert!(seen.reason.is_empty() && (seen.kind == LeaveKind::Absent) != reports, "a colleague is away, not why");
    assert_eq!(v.get::<LeaveRequest>(leave).unwrap().reason, "Family");
    assert!(v.employees.iter().all(|e| e.salary == 0.0 && e.iban.is_empty()));
    assert_sound(&db);
}

#[test]
fn employees_keep_their_own_contact_details_and_self_service_can_be_switched_off() {
    let mut db = demo();
    let me = staff_id(&db, "lukas");
    let mia = staff_id(&db, "mia");
    let stored = db.get::<Employee>(me).unwrap().clone();
    // As the screen has it: without pay; a raise and a new job are ignored.
    let mut record = serde_json::to_value(db.view_for(Some(db.user_by_name("lukas").unwrap())).get::<Employee>(me).unwrap()).unwrap();
    record["phone"] = json!("+49 30 1234567");
    record["address"] = json!("Hauptstrasse 1, Berlin");
    record["salary"] = json!(999_999.0);
    record["job_title"] = json!("Chief executive");
    run(&mut db, "lukas", Command::Save { kind: EntityKind::Employee, record });
    let now = db.get::<Employee>(me).unwrap();
    assert_eq!((now.phone.as_str(), now.address.as_str()), ("+49 30 1234567", "Hauptstrasse 1, Berlin"));
    assert_eq!((now.salary, &now.job_title, &now.iban), (stored.salary, &stored.job_title, &stored.iban), "only the contact details change");
    let cmd = edited(&db, EntityKind::Employee, mia, "phone", json!("0"));
    refused(&mut db, "lukas", cmd);
    refused(&mut db, "lukas", Command::Delete { kind: EntityKind::Employee, id: me });
    // Their own documents, not a colleague's.
    let file = received("certificate.pdf", DocCategory::Certificate, b"%PDF-1.4 certificate");
    run(&mut db, "lukas", Command::Attach { kind: EntityKind::Employee, id: me, file: file.clone() });
    refused(&mut db, "lukas", Command::Attach { kind: EntityKind::Employee, id: mia, file });
    // Switched off, only roles with HR keep their records.
    change_settings(&mut db, |s| s.hr.self_service_leave = false);
    let day = util::add_days(TODAY, 30);
    let leave = json!({"employee_id": me, "kind": "Vacation", "start_date": day, "end_date": day});
    refused(&mut db, "lukas", Command::Save { kind: EntityKind::LeaveRequest, record: leave.clone() });
    save(&mut db, "lukas", EntityKind::ExpenseClaim, json!({"employee_id": me, "date": TODAY, "amount": 5.0, "category": "Travel", "description": "Bus"}));
    change_settings(&mut db, |s| s.hr.self_service = false);
    refused(&mut db, "lukas", Command::Save { kind: EntityKind::ExpenseClaim, record: json!({"employee_id": me, "date": TODAY, "amount": 5.0, "category": "Travel", "description": "Bus"}) });
    let cmd = edited(&db, EntityKind::Employee, me, "phone", json!("1"));
    refused(&mut db, "lukas", cmd);
    assert!(db.view_for(Some(db.user_by_name("lukas").unwrap())).payslips.is_empty());
    let paul = staff_id(&db, "paul");
    let later = util::add_days(TODAY, 51);
    save(&mut db, "paul", EntityKind::LeaveRequest, json!({"employee_id": paul, "kind": "Vacation", "start_date": later, "end_date": later}));
    assert_sound(&db);
}

// ── Money paths: regressions of the correctness review ─────────────────────

#[test]
fn reversed_camt_entries_keep_their_side_and_a_file_holds_one_account() {
    let entry = |amount: &str, side: &str, reversal: bool| {
        let rvsl = if reversal { "<RvslInd>true</RvslInd>" } else { "" };
        format!("<Ntry><Amt Ccy=\"EUR\">{amount}</Amt><CdtDbtInd>{side}</CdtDbtInd>{rvsl}<BookgDt><Dt>2026-12-01</Dt></BookgDt><AddtlNtryInf>Entry</AddtlNtryInf></Ntry>")
    };
    let stmt = |iban: &str, entries: &str| format!("<Stmt><Acct><Id><IBAN>{iban}</IBAN></Id></Acct>{entries}</Stmt>");
    let doc = |stmts: &str| format!("<Document><BkToCstmrStmt>{stmts}</BkToCstmrStmt></Document>");
    // A returned direct debit takes the money out again (DBIT); the reversal
    // indicator says what it reverses, not which way the money goes.
    let xml = doc(&stmt("DE89370400440532013000", &format!("{}{}", entry("50.00", "DBIT", true), entry("20.00", "CRDT", true))));
    let (_, lines) = parse_camt053(&xml).unwrap();
    assert_eq!(lines.iter().map(|l| l.amount).collect::<Vec<_>>(), vec![-50.0, 20.0]);
    // Statements of two accounts are not imported into one.
    let two = doc(&format!("{}{}", stmt("DE89370400440532013000", &entry("1.00", "CRDT", false)), stmt("DE02120300000000202051", &entry("2.00", "CRDT", false))));
    let e = parse_camt053(&two).unwrap_err();
    assert!(e.contains("each account"), "{e}");
    let mt = ":20:A\n:25:DE89370400440532013000\n:61:2612011201C10,00NTRFNONREF\n:86:One\n:20:B\n:25:DE02120300000000202051\n:61:2612011201C20,00NTRFNONREF\n:86:Two\n";
    let e = parse_mt940(mt).unwrap_err();
    assert!(e.contains("each account"), "{e}");
}

#[test]
fn payment_files_pay_each_bill_once_on_a_real_date() {
    let (mut db, _, vendor) = fin_company();
    change_settings(&mut db, |s| s.finance.bank_accounts[0].iban = "DE89370400440532013000".into());
    let mut v = serde_json::to_value(db.get::<Vendor>(vendor).unwrap()).unwrap();
    v["iban"] = json!("DE02120300000000202051");
    save(&mut db, "admin", EntityKind::Vendor, v);
    let bill = fin_bill(&mut db, vendor, 100.0, json!({"due_date": "2026-12-20"}));
    let now = format!("{TODAY}T10:00:00");
    let e = db.sepa_vendor_payments(&[bill, bill], TODAY, "", &now).unwrap_err();
    assert!(e.contains("twice"), "{e}");
    assert!(db.sepa_vendor_payments(&[bill], "", "", &now).is_err(), "a file without an execution date");
    let xml = db.sepa_vendor_payments(&[bill], TODAY, "", &now).unwrap();
    assert_eq!(xml.matches("<CdtTrfTxInf>").count(), 1);
    let e = refused(&mut db, "admin", fin(FinanceAction::RecordPaymentRun { bill_ids: vec![bill, bill], date: TODAY.into(), bank_account: String::new() }));
    assert!(e.contains("twice"), "{e}");
    run(&mut db, "admin", fin(FinanceAction::RecordPaymentRun { bill_ids: vec![bill], date: TODAY.into(), bank_account: String::new() }));
    assert_sound(&db);
}

#[test]
fn statement_lines_of_a_closed_month_are_imported_and_left_to_settle_by_hand() {
    let (mut db, customer, _) = fin_company();
    let inv = fin_invoice(&mut db, customer, 100.0, json!({"date": "2026-11-10"}));
    let number = db.get::<Invoice>(inv).unwrap().number.clone();
    change_settings(&mut db, |s| {
        s.finance.auto_match_open_items = true;
        s.finance.match_rules.push(MatchRule { text: "account fee".into(), account: "6800".into(), auto: true, ..Default::default() });
    });
    run(&mut db, "admin", Command::CloseBooks { until: "2026-11-30".into() });
    let csv = format!("25.11.2026;Payment {number} thanks;119,00;E2E-9\n26.11.2026;Account fee November;-4,50;\n");
    run(&mut db, "admin", fin(FinanceAction::ImportStatement { bank_account: String::new(), format: StatementFormat::Csv, content: csv, profile: None }));
    assert_eq!(db.bank_transactions.len(), 2);
    assert!(db.bank_transactions.iter().all(|t| t.status == BankStatus::Unmatched), "settled by hand, on a date that is open");
    assert_eq!(db.get::<Invoice>(inv).unwrap().status, InvoiceStatus::Posted);
    assert_sound(&db);
}

#[test]
fn a_closed_fiscal_year_is_only_reopened_as_a_whole() {
    let (mut db, _, _) = fin_company();
    let other = save(&mut db, "admin", EntityKind::Account, json!({"code": "1810", "name": "Other receivables", "kind": "Asset"}));
    let income = db.acct("4900").unwrap();
    let je = save(&mut db, "admin", EntityKind::JournalEntry, json!({"date": "2025-06-30", "memo": "Commission", "lines": [
        {"account_id": other, "debit": 500.0}, {"account_id": income, "credit": 500.0}]}));
    run(&mut db, "admin", Command::PostJournal { id: je });
    run(&mut db, "admin", fin(FinanceAction::CloseYear { year: 2025 }));
    // Reopening a period of the year would let postings in that stay out of
    // the result moved to retained earnings.
    for until in ["2025-06-30", ""] {
        let e = refused(&mut db, "admin", Command::CloseBooks { until: until.into() });
        assert!(e.contains("reopen the fiscal year"), "{e}");
    }
    run(&mut db, "admin", Command::CloseBooks { until: "2026-01-31".into() });
    run(&mut db, "admin", fin(FinanceAction::ReopenYear { year: 2025 }));
    run(&mut db, "admin", Command::CloseBooks { until: "2025-06-30".into() });
    assert_sound(&db);
}

#[test]
fn credit_notes_of_returns_are_exported_on_the_customers_account() {
    let (mut db, customer, _) = fin_company();
    let inv = fin_invoice(&mut db, customer, 100.0, json!({}));
    let rec = json!({"customer_id": customer, "invoice_id": inv, "date": TODAY, "credit_only": true, "reason": "Goodwill", "lines": [service_line(100.0)]});
    let ret = save(&mut db, "admin", EntityKind::ReturnOrder, rec);
    run(&mut db, "admin", Command::CreditReturn { id: ret });
    let cn = db.get::<ReturnOrder>(ret).unwrap().credit_number.clone();
    let account = db.subledger_number(true, customer);
    let csv = db.bookings_export("2026-01-01", "2026-12-31");
    let lines: Vec<&str> = csv.lines().filter(|l| l.contains(&format!(";{cn};"))).collect();
    assert!(!lines.is_empty(), "{csv}");
    assert!(lines.iter().all(|l| l.split(';').nth(4) == Some(account.as_str())), "the receivable is the customer's account, not 1100: {lines:?}");
    assert_sound(&db);
}

#[test]
fn deferred_revenue_is_spread_without_negative_months() {
    let (mut db, customer, _) = fin_company();
    change_settings(&mut db, |s| s.finance.defer_service_periods = true);
    let inv = fin_invoice(&mut db, customer, 0.07, json!({"service_from": "2026-12-01", "service_to": "2027-11-30"}));
    let amounts: Vec<f64> = db.get::<Invoice>(inv).unwrap().deferrals.iter().map(|d| d.amount).collect();
    assert!(amounts.iter().all(|a| *a > 0.0), "{amounts:?}");
    assert!(util::same_amount(money::sum(amounts.iter().copied()), 0.07), "{amounts:?}");
    assert!(util::same_amount(money::add(balance(&db, "4000"), balance(&db, "2160")), 0.07));
    assert_sound(&db);
}

#[test]
fn landed_costs_count_goods_on_two_order_lines_once() {
    let (mut db, customer, vendor) = new_company();
    let p = new_product(&mut db, "BOX", "Stockable", 0.0);
    let line = json!({"product_id": p, "quantity": 10.0, "unit_price": 10.0, "tax_rate": 19.0});
    let po = save(&mut db, "admin", EntityKind::PurchaseOrder, json!({"vendor_id": vendor, "date": TODAY, "lines": [line.clone(), line]}));
    run(&mut db, "admin", Command::OrderPurchase { id: po });
    run(&mut db, "admin", Command::ReceivePurchase { id: po });
    let gr = db.receipts.iter().find(|r| r.purchase_order_id == Some(po)).unwrap().id;
    let order = confirmed_order(&mut db, customer, p, 10.0, 30.0);
    run(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    assert_stock_value(&db, 100.0);
    // Freight of 20 for 20 pieces, 10 of them sold: 10 to the goods in
    // stock, 10 to the cost of goods sold.
    let freight = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": vendor, "date": TODAY, "vendor_reference": "FR-2",
        "lines": [{"description": "Freight", "quantity": 1.0, "unit_price": 20.0, "tax_rate": 19.0}], "landed_receipts": [{"receipt_id": gr}]}));
    run(&mut db, "admin", Command::PostBill { id: freight });
    assert_eq!(db.get::<Product>(p).unwrap().cost_price, 11.0);
    assert_stock_value(&db, 110.0);
    assert!(util::same_amount(balance(&db, "5000"), 110.0), "{}", balance(&db, "5000"));
}

#[test]
fn recurring_entries_with_negative_amounts_are_refused() {
    let (mut db, _, _) = fin_company();
    let line = |account: &str, debit: f64, credit: f64| RecurringLine { account: account.into(), description: String::new(), debit, credit };
    let mut settings = db.settings.clone();
    settings.finance.recurring.push(RecurringEntry {
        name: "Odd".into(),
        cycle: BillingCycle::Monthly,
        next_date: TODAY.into(),
        lines: vec![line("6100", 100.0, 0.0), line("6900", -50.0, 0.0), line("4900", 0.0, 50.0)],
        active: true,
        ..Default::default()
    });
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings });
    assert!(e.contains("cannot be negative"), "{e}");
}

#[test]
fn demo_reset_over_changed_books_needs_the_company_name() {
    let mut db = demo();
    run(&mut db, "admin", Command::ResetDemo { confirm: String::new() });
    let cmd = edited(&db, EntityKind::Customer, db.customers[0].id, "notes", json!("Called back"));
    run(&mut db, "admin", cmd);
    let name = db.settings.company_name.clone();
    let e = refused(&mut db, "admin", Command::ResetDemo { confirm: String::new() });
    assert!(e.contains(&name), "{e}");
    refused(&mut db, "admin", Command::ResetDemo { confirm: "something else".into() });
    let mut relaxed = db.clone();
    change_settings(&mut relaxed, |s| s.allow_start_fresh_with_postings = true);
    run(&mut relaxed, "admin", Command::ResetDemo { confirm: String::new() });
    run(&mut db, "admin", Command::ResetDemo { confirm: name.to_lowercase() });
    assert!(db.is_untouched_demo());
    // Sent without the field (as older clients do), it is a reset without a name.
    let cmd: Command = serde_json::from_value(json!({"type": "ResetDemo"})).unwrap();
    run(&mut db, "admin", cmd);
}

#[test]
fn pay_all_approved_claims_pays_exactly_the_claims_shown() {
    let mut db = demo();
    let paul = db.user_by_name("paul").unwrap().employee_id;
    let approved = |db: &mut Database, amount: f64| {
        let id = save(db, "paul", EntityKind::ExpenseClaim, json!({"employee_id": paul, "date": TODAY, "amount": amount, "category": "Travel", "description": "Trip"}));
        run(db, "felix", Command::DecideExpense { id, approve: true });
        id
    };
    let (a, b) = (approved(&mut db, 20.0), approved(&mut db, 30.0));
    let shown: Vec<Id> = db.expense_claims.iter().filter(|c| c.to_pay()).map(|c| c.id).collect();
    assert!(shown.contains(&a) && shown.contains(&b));
    let later = approved(&mut db, 40.0);
    let pay = |ids: Vec<Id>| Command::PayExpenses { ids, date: String::new() };
    refused(&mut db, "paul", pay(shown.clone()));
    let bank = db.balance_of_code("1000", None);
    let total: f64 = db.expense_claims.iter().filter(|c| shown.contains(&c.id)).map(|c| c.amount).sum();
    let out = run(&mut db, "emma", pay(shown.clone()));
    assert!(out.message.contains("expense claims"), "{}", out.message);
    assert!(util::same_amount(bank - db.balance_of_code("1000", None), total));
    assert!(db.get::<ExpenseClaim>(later).unwrap().to_pay(), "approved after the dialog opened: still waiting");
    refused(&mut db, "emma", pay(shown));
    run(&mut db, "emma", pay(Vec::new()));
    assert!(db.expense_claims.iter().all(|c| !c.to_pay()));
    refused(&mut db, "emma", pay(Vec::new()));
    assert_sound(&db);
}

#[test]
fn partial_credit_notes_stay_within_what_is_still_creditable() {
    let mut db = demo();
    let customer = db.customers[0].id;
    let mut line = service_line(100.0);
    line["quantity"] = json!(10.0);
    let invoice = save(&mut db, "emma", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": TODAY, "lines": [line]}));
    run(&mut db, "emma", Command::PostInvoice { id: invoice });
    let note = |hours: f64| {
        let mut l = service_line(100.0);
        l["quantity"] = json!(hours);
        let record = json!({"customer_id": customer, "invoice_id": invoice, "date": TODAY, "credit_only": true, "reason": "Goodwill", "lines": [l]});
        Command::Save { kind: EntityKind::ReturnOrder, record }
    };
    // 1,190.00 invoiced; 952.00 credited, so 238.00 can still be credited.
    let first = run(&mut db, "lukas", note(8.0)).id.unwrap();
    let saved_before = run(&mut db, "lukas", note(3.0)).id.unwrap();
    run(&mut db, "emma", Command::CreditReturn { id: first });
    let e = refused(&mut db, "lukas", note(3.0));
    assert!(e.contains("238.00"), "{e}");
    let e = refused(&mut db, "emma", Command::CreditReturn { id: saved_before });
    assert!(e.contains("at most 238.00"), "{e}");
    let rest = run(&mut db, "lukas", note(2.0)).id.unwrap();
    run(&mut db, "emma", Command::CreditReturn { id: rest });
    assert!(util::same_amount(db.get::<Invoice>(invoice).unwrap().open_amount(), 0.0));
    refused(&mut db, "lukas", note(1.0));
    assert_sound(&db);

    // Allowed by the company: the goodwill credit above the invoice becomes customer credit.
    change_settings(&mut db, |s| s.sales.credit_notes_above_invoice = true);
    run(&mut db, "emma", Command::CreditReturn { id: saved_before });
    let r = db.get::<ReturnOrder>(saved_before).unwrap();
    assert!(util::same_amount(r.customer_credit, 357.0) && r.credit_applied == 0.0, "{r:?}");
    let report = db.integrity_check(&format!("{TODAY}T10:00:00"));
    assert!(report.findings().any(|f| f.severity == Severity::Info && f.message.contains("customer credit")));
    assert_sound(&db);
    // Off unless the company switches it on.
    assert!(!Settings::default().sales.credit_notes_above_invoice);
}

#[test]
fn anonymizing_takes_personal_values_out_of_the_audit_log() {
    let mut db = demo();
    let customer = db.customers[0].id;
    let id = save(&mut db, "admin", EntityKind::Contact, json!({"first_name": "Hedda", "last_name": "Vorsicht", "email": "hedda@vorsicht.example", "customer_id": customer}));
    let phone = "+49 170 5550123";
    let cmd = edited(&db, EntityKind::Contact, id, "phone", json!(phone));
    run(&mut db, "admin", cmd);
    let cmd = edited(&db, EntityKind::Customer, customer, "notes", json!("Spoke to Hedda Vorsicht about the renewal"));
    run(&mut db, "admin", cmd);
    let has = |db: &Database, text: &str| {
        db.audit_log.iter().any(|a| a.details.contains(text) || a.changes.iter().any(|c| c.old.contains(text) || c.new.contains(text)))
    };
    assert!(has(&db, phone) && has(&db, "Hedda Vorsicht"));
    let about = |db: &Database| db.audit_log.iter().filter(|a| a.entity == "Contact" && a.entity_id == Some(id)).count();
    let entries = about(&db);

    // A store that has written the log so far.
    let mut snap = jerp_core::store::Snapshot::default();
    snap.commit(snap.diff(&db).unwrap().1);
    let stored = db.clone();
    let env = Envelope { user: "admin".into(), now: format!("{TODAY}T10:00:00"), cmd: Command::AnonymizePerson { kind: EntityKind::Contact, id } };
    let (_, undo) = db.execute_undoable(env).unwrap();
    for text in [phone, "Hedda Vorsicht", "hedda@vorsicht.example"] {
        assert!(!has(&db, text), "{text} is left in the audit log");
    }
    assert_eq!(about(&db), entries + 1, "the entries stay (who, when, what), with the anonymization itself");
    let phone_change = db.audit_log.iter().filter(|a| a.entity_id == Some(id)).flat_map(|a| &a.changes).find(|c| c.field == "phone").unwrap();
    assert_eq!(phone_change.new, ANONYMIZED_VALUE);
    assert!(db.audit_log.iter().any(|a| a.changes.iter().any(|c| c.new.contains("Spoke to (anonymized) about"))));

    // The store writes the changed entries again and scrubs the ones it no longer keeps in memory.
    let (ch, _) = snap.diff(&db).unwrap();
    assert!(!ch.audit_reset && !ch.audit_scrubs.is_empty());
    let rewritten: Vec<&(Id, String)> = ch.audit.iter().filter(|(i, _)| stored.audit_log.iter().any(|a| a.id == *i)).collect();
    assert!(rewritten.len() >= 2 && rewritten.iter().all(|(_, j)| !j.contains(phone) && !j.contains("Vorsicht")), "{rewritten:?}");
    let old = stored.audit_log.iter().find(|a| a.changes.iter().any(|c| c.new == phone)).unwrap();
    let json = serde_json::to_string(old).unwrap();
    assert!(ch.scrub_needles().iter().any(|n| json.contains(n.as_str())));
    assert!(!ch.scrub_stored(&json).unwrap().contains(phone));

    // The history of the record still opens, without the values.
    let admin = db.user_by_name("admin").unwrap().clone();
    let history = db.history_for(&admin, EntityKind::Contact, id, &db.audit_log);
    assert_eq!(history.len(), entries + 1);
    assert!(history.iter().flat_map(|a| &a.changes).all(|c| !c.old.contains(phone) && !c.new.contains("hedda@")));

    // Taken back (the store could not write): the entries are as they were.
    db.undo(undo);
    assert!(has(&db, phone) && has(&db, "Hedda Vorsicht"));

    // Candidates too.
    let cand = db.candidates.iter().find(|c| c.employee_id.is_none() && !c.anonymized).unwrap().clone();
    let cmd = edited(&db, EntityKind::Candidate, cand.id, "phone", json!("+44 20 7946 0958"));
    run(&mut db, "admin", cmd);
    run(&mut db, "admin", Command::AnonymizeCandidate { id: cand.id });
    assert!(!has(&db, "+44 20 7946 0958") && !has(&db, &cand.full_name()));
    assert!(db.audit_log.iter().any(|a| a.entity == "Candidate" && a.entity_id == Some(cand.id) && a.changes.iter().any(|c| c.field == "phone" && c.new == ANONYMIZED_VALUE)));
    assert_sound(&db);
}

#[test]
fn custom_stage_names_are_used_by_name_and_in_messages() {
    let mut db = demo();
    change_settings(&mut db, |s| {
        for st in s.sales.stages.iter_mut().filter(|x| x.stage == OppStage::Proposal) {
            st.label = "Offer sent".into();
        }
    });
    assert_eq!(db.stage_name("Proposal"), "Offer sent");
    assert_eq!(db.stage_name("Negotiation"), db.stage_label(OppStage::Negotiation));
    assert_eq!(db.stage_name("Pending"), humanize("Pending"), "not a stage: as it is");
    let customer = db.customers[0].id;
    let opp = save(&mut db, "lukas", EntityKind::Opportunity, json!({"name": "Label test", "customer_id": customer, "close_date": "2027-02-01", "amount": 1000.0}));
    let out = run(&mut db, "lukas", Command::SetStage { kind: EntityKind::Opportunity, id: opp, stage: "Proposal".into() });
    assert!(out.message.contains("Offer sent"), "{}", out.message);
}

#[test]
fn documents_kept_in_the_browser_have_a_size_limit_setting() {
    let mut db = demo();
    assert_eq!(db.settings.browser_documents_mb, DEFAULT_BROWSER_DOCUMENTS_MB);
    let old: Settings = serde_json::from_value(json!({"company_name": "Older data"})).unwrap();
    assert_eq!(old.browser_documents_mb, DEFAULT_BROWSER_DOCUMENTS_MB, "data from before gets the default");
    let mut too_big = db.settings.clone();
    too_big.browser_documents_mb = 200_000;
    refused(&mut db, "admin", Command::UpdateSettings { settings: too_big });
    change_settings(&mut db, |s| s.browser_documents_mb = 0);
    assert_eq!(db.settings.browser_documents_mb, 0, "0: as much as the browser allows");
}

// ── Self-service follow-ups: history, employment history, comments ─────────

#[test]
fn employees_see_the_history_of_their_own_records_and_comment_on_them() {
    let mut db = demo();
    let lukas = db.user_by_name("lukas").unwrap().clone();
    assert!(!lukas.role.sees(EntityKind::LeaveRequest), "a role without HR");
    let me = staff_id(&db, "lukas");
    let mia = staff_id(&db, "mia");
    let day = util::add_days(TODAY, 30);
    let leave = time_off(&mut db, "lukas", me, "Vacation", &day, &day, json!({}));
    let cmd = edited(&db, EntityKind::LeaveRequest, leave, "end_date", json!(util::add_days(&day, 1)));
    run(&mut db, "lukas", cmd);
    let theirs = time_off(&mut db, "mia", mia, "Sick", &day, &day, json!({"reason": "Flu"}));
    // History: their own records, not a colleague's.
    assert!(!db.history_for(&lukas, EntityKind::LeaveRequest, leave, &db.audit_log).is_empty(), "their own time off");
    assert!(db.history_for(&lukas, EntityKind::LeaveRequest, theirs, &db.audit_log).is_empty(), "a colleague's time off");
    let cmd = edited(&db, EntityKind::Employee, me, "phone", json!("+49 30 7654321"));
    run(&mut db, "lukas", cmd);
    assert!(!db.history_for(&lukas, EntityKind::Employee, me, &db.audit_log).is_empty(), "their own employee record");
    let cmd = edited(&db, EntityKind::Employee, mia, "phone", json!("+49 30 1111111"));
    run(&mut db, "admin", cmd);
    assert!(db.history_for(&lukas, EntityKind::Employee, mia, &db.audit_log).is_empty(), "a colleague's employee record");
    // Their employment history, to read: its history without the salary.
    let job = save(&mut db, "felix", EntityKind::Employment, json!({"employee_id": me, "valid_from": "2026-12-01", "job_title": "Senior sales", "salary": 70_000.0}));
    assert!(db.user_sees(&lukas, EntityKind::Employment) && !db.self_service(&lukas, EntityKind::Employment));
    let v = db.view_for(Some(&lukas));
    assert!(v.employments.iter().any(|x| x.id == job) && v.employments.iter().all(|x| x.employee_id == Some(me) && x.salary == 0.0));
    let h = db.history_for(&lukas, EntityKind::Employment, job, &db.audit_log);
    assert!(!h.is_empty(), "their own employment entry");
    assert!(h.iter().flat_map(|a| a.changes.iter()).filter(|c| c.field == "salary").all(|c| c.new == HIDDEN_VALUE));
    let record = db.get_value(EntityKind::Employment, job).unwrap();
    refused(&mut db, "lukas", Command::Save { kind: EntityKind::Employment, record });
    // Comments: on their own time off and claims, not on a colleague's.
    let on = |kind: &str, id: Id| json!({"record_kind": kind, "record_id": id, "body": "Is this all right?"});
    let note = save(&mut db, "lukas", EntityKind::Comment, on("LeaveRequest", leave));
    let claim = save(&mut db, "lukas", EntityKind::ExpenseClaim, json!({"employee_id": me, "date": TODAY, "amount": 12.0, "category": "Travel", "description": "Taxi"}));
    save(&mut db, "lukas", EntityKind::Comment, on("ExpenseClaim", claim));
    let e = refused(&mut db, "lukas", Command::Save { kind: EntityKind::Comment, record: on("LeaveRequest", theirs) });
    assert!(e.contains("cannot see"), "{e}");
    let hr_note = save(&mut db, "admin", EntityKind::Comment, on("LeaveRequest", theirs));
    let v = db.view_for(Some(&lukas));
    assert!(v.get::<Comment>(note).is_some(), "their own comment comes back to them");
    assert!(v.get::<Comment>(hr_note).is_none(), "not the comments on a colleague's time off");
    assert_sound(&db);
}

// ── Money paths: leftovers of the review ────────────────────────────────────

#[test]
fn statement_amounts_are_negative_however_the_bank_writes_them() {
    let csv = "10.12.2026;Fee;12,00-;A\n10.12.2026;Fee;(12,00);B\n10.12.2026;Fee;EUR -12,00;C\n10.12.2026;Fee;-12,00 EUR;D\n10.12.2026;In;EUR 1.234,56;E\n";
    let named = CsvProfile { name: "House bank".into(), separator: ";".into(), ..CsvProfile::default() };
    for profile in [CsvProfile::default(), named] {
        let (lines, bad) = parse_csv_statement(csv, &profile);
        assert_eq!(bad, 0, "{}", profile.name);
        let amounts: Vec<f64> = lines.iter().map(|l| l.amount).collect();
        assert_eq!(amounts, [-12.0, -12.0, -12.0, -12.0, 1234.56], "{}", profile.name);
    }
}

#[test]
fn sepa_files_need_the_company_name() {
    let (mut db, _, _) = fin_company();
    db.settings.company_name = "  ".into();
    let now = format!("{TODAY}T10:00:00");
    for result in [
        db.sepa_vendor_payments(&[], TODAY, "", &now),
        db.sepa_direct_debits(&[], TODAY, "", &now),
        db.sepa_salaries("2026-12", &now),
    ] {
        let e = result.expect_err("no file without the company's name");
        assert!(e.contains("Enter the company name in Company settings"), "{e}");
    }
}

#[test]
fn a_disposal_charges_the_depreciation_still_due_first() {
    let mut db = Database::fresh(TODAY);
    let press = save(&mut db, "admin", EntityKind::Asset, json!({"name": "Press", "purchase_date": "2026-01-01", "cost": 1200.0, "useful_life_months": 12}));
    let lathe = save(&mut db, "admin", EntityKind::Asset, json!({"name": "Lathe", "purchase_date": "2026-10-01", "cost": 1200.0, "useful_life_months": 12}));
    run(&mut db, "admin", Command::RunDepreciation { period: "2026-03".into() });
    let dispose = |id: Id, date: &str| fin(FinanceAction::DisposeAsset { id, date: date.into(), proceeds: 0.0, tax_code: String::new(), bank_account: String::new() });
    // April to June on top of the three months run.
    let out = run(&mut db, "admin", dispose(press, "2026-06-15"));
    assert!(out.message.contains("book value 600.00"), "{}", out.message);
    let a = db.get::<Asset>(press).unwrap();
    assert_eq!((a.accumulated_depreciation, a.last_depreciation_period.as_str(), a.status), (600.0, "2026-06", AssetStatus::Disposed));
    // Never run: October to December.
    run(&mut db, "admin", dispose(lathe, TODAY));
    assert_eq!(db.get::<Asset>(lathe).unwrap().accumulated_depreciation, 300.0);
    assert!(util::same_amount(db.balance_of_code("6400", None), 900.0), "all depreciation is an expense");
    assert_sound(&db);
}

#[test]
fn a_reversed_payment_opens_its_statement_line_again() {
    let (mut db, customer, _) = fin_company();
    let inv = fin_invoice(&mut db, customer, 100.0, json!({}));
    let line = bank_line(&mut db, 119.0, "Payment");
    let settle = || fin(FinanceAction::SettleBankLine {
        id: line,
        items: vec![SettleItem { invoice_id: Some(inv), bill_id: None, amount: 119.0, rest: ItemRest::Open }],
        rest: LineRest::None,
        account: String::new(),
        tax_code: String::new(),
        customer_id: None,
    });
    run(&mut db, "admin", settle());
    let payment = db.get::<BankTransaction>(line).unwrap().payment_id.expect("the line's payment");
    let out = run(&mut db, "admin", fin(FinanceAction::ReversePayment { id: payment, date: String::new() }));
    assert!(out.message.contains("open again"), "{}", out.message);
    let t = db.get::<BankTransaction>(line).unwrap();
    assert_eq!((t.status, t.payment_id, t.payment_ids.len(), t.journal_id), (BankStatus::Unmatched, None, 0, None));
    assert_eq!(db.get::<Invoice>(inv).unwrap().open_amount(), 119.0);
    // Settled anew, once.
    run(&mut db, "admin", settle());
    assert_eq!(db.get::<Invoice>(inv).unwrap().status, InvoiceStatus::Paid);
    assert!(util::same_amount(balance(&db, "1000"), 119.0));
    assert_sound(&db);
}

#[test]
fn a_recurring_entry_without_amounts_is_skipped_not_run() {
    let (mut db, _, _) = fin_company();
    let line = |account: &str| RecurringLine { account: account.into(), description: String::new(), debit: 0.0, credit: 0.0 };
    db.settings.finance.recurring.push(RecurringEntry {
        name: "Empty rent".into(),
        cycle: BillingCycle::Monthly,
        next_date: "2026-12-01".into(),
        lines: vec![line("6100"), line("6500")],
        active: true,
        ..Default::default()
    });
    let out = run(&mut db, "admin", fin(FinanceAction::RunRecurring { date: String::new() }));
    assert!(out.message.contains("Skipped, without amounts: Empty rent") && !out.message.contains("posted"), "{}", out.message);
    assert_eq!(db.settings.finance.recurring[0].next_date, "2026-12-01", "still due");
}

#[test]
fn reminders_past_the_last_level_use_its_letter_and_fee() {
    let (mut db, customer, _) = fin_company();
    let level = |days: u32, fee: f64, title: &str| DunningLevel { days, fee, interest_pct: 0.0, title: title.into(), text: "{fee}".into() };
    change_settings(&mut db, |s| s.finance.dunning_levels = vec![level(7, 5.0, "Reminder"), level(21, 15.0, "Last reminder")]);
    let id = fin_invoice(&mut db, customer, 100.0, json!({"date": "2026-10-01"}));
    let mut inv = db.get::<Invoice>(id).unwrap().clone();
    // Reminded three times while there were three levels.
    inv.reminder_level = 3;
    let (title, text) = db.reminder_letter(&inv, TODAY).expect("a letter");
    assert_eq!(title, "Last reminder");
    assert_eq!(db.reminder_cost(&inv, 3, TODAY).0, 15.0);
    assert!(text.starts_with("15.00"), "the letter names the fee it charges: {text}");
}

/// Seeing a kind of record is not enough to read one record's history: it
/// must be among the records the user's screen gets.
#[test]
fn the_history_of_a_record_is_read_only_by_those_who_see_that_record() {
    let mut db = demo();
    let paul = user(&db, Role::Employee).clone();
    let me = paul.employee_id.unwrap();
    let mine = save(&mut db, "paul", EntityKind::LeaveRequest, json!({"employee_id": me, "kind": "Vacation", "start_date": "2031-03-03", "end_date": "2031-03-03"}));
    assert!(db.may_open_record(&paul, EntityKind::LeaveRequest, mine));
    assert!(!db.history_for(&paul, EntityKind::LeaveRequest, mine, &db.audit_log).is_empty(), "their own request's history");
    let theirs = db.leave_requests.iter().find(|l| l.employee_id.is_some() && l.employee_id != Some(me)).map(|l| l.id);
    if let Some(theirs) = theirs {
        let visible = db.view_for(Some(&paul)).get_value(EntityKind::LeaveRequest, theirs).is_some();
        assert_eq!(db.may_open_record(&paul, EntityKind::LeaveRequest, theirs), visible);
        if !visible {
            assert!(db.history_for(&paul, EntityKind::LeaveRequest, theirs, &db.audit_log).is_empty(), "not a colleague's");
        }
    }
    // A colleague's sick leave, changed later: its history does not tell why they are away.
    let colleague = db.employees.iter().find(|e| e.id != me && e.exit_date.is_empty() && !db.team_of(Some(me)).contains(&e.id)).unwrap().id;
    let sick = save(&mut db, "admin", EntityKind::LeaveRequest, json!({"employee_id": colleague, "kind": "Sick", "start_date": "2031-04-07", "end_date": "2031-04-07"}));
    let mut record = db.get_value(EntityKind::LeaveRequest, sick).unwrap();
    record["kind"] = json!("Unpaid");
    run(&mut db, "admin", Command::Save { kind: EntityKind::LeaveRequest, record });
    for a in db.history_for(&paul, EntityKind::LeaveRequest, sick, &db.audit_log) {
        for c in a.changes.iter().filter(|c| c.field == "kind") {
            assert!(!c.old.contains("Sick") && !c.new.contains("Unpaid"), "{c:?}");
        }
    }
    let admin = user(&db, Role::Admin).clone();
    assert!(db.may_open_record(&admin, EntityKind::LeaveRequest, 999_999), "admins open deleted records too");
}

// ── Cash forecast ───────────────────────────────────────────────────────────

/// Every week closes with its opening plus receipts less payments and opens
/// with the closing of the week before; the categories make up the totals and
/// every item lies in its week.
fn assert_forecast_adds_up(f: &CashForecast) {
    let mut opening = f.opening;
    for w in &f.weeks {
        assert!(util::same_amount(w.opening, opening), "week of {} opens with the closing of the week before", w.start);
        assert!(util::same_amount(w.closing, money::sum([w.opening, w.receipts, -w.payments])), "week of {}", w.start);
        let receipts = money::sum(CashCategory::ALL.iter().filter(|c| c.is_receipt()).map(|c| w.amount(*c)));
        let payments = money::sum(CashCategory::ALL.iter().filter(|c| !c.is_receipt()).map(|c| w.amount(*c)));
        assert!(util::same_amount(receipts, w.receipts) && util::same_amount(payments, w.payments), "week of {}", w.start);
        assert!(w.items.iter().all(|i| i.date >= w.start && i.date <= w.end && i.amount > 0.0), "week of {}", w.start);
        assert_eq!(w.below_minimum, w.closing < f.minimum, "week of {}", w.start);
        opening = w.closing;
    }
    assert!(util::same_amount(f.closing, opening));
}

#[test]
fn the_cash_forecast_puts_invoices_bills_and_salaries_in_their_weeks() {
    let mut db = demo();
    change_settings(&mut db, |s| s.finance.cash_forecast.take_discounts = false);
    let options = CashForecastOptions::default();
    let before = db.cash_forecast(TODAY, &options);
    assert_eq!(before.weeks.len(), 13);
    assert_eq!((before.weeks[0].start.as_str(), before.weeks[12].end.as_str()), ("2026-12-07", "2027-03-07"), "Monday to Sunday");
    let cash = money::sum(db.bank_ledger_ids().into_iter().map(|a| db.account_balance(a, Some(TODAY))));
    assert!(util::same_amount(before.opening, cash), "opens with the money in the bank today");

    // A new customer (no history: pays on time) owes 119.00 due in week 2;
    // a new vendor is owed 59.50 due in week 3.
    let customer = save(&mut db, "admin", EntityKind::Customer, json!({"name": "Forecast customer"}));
    let invoice = save(&mut db, "emma", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "due_date": "2026-12-16", "lines": [service_line(100.0)]}));
    run(&mut db, "emma", Command::PostInvoice { id: invoice });
    let vendor = save(&mut db, "admin", EntityKind::Vendor, json!({"name": "Forecast vendor"}));
    let bill = save(&mut db, "emma", EntityKind::Bill, json!({"vendor_id": vendor, "date": TODAY, "due_date": "2026-12-23", "vendor_reference": "FC-1", "lines": [service_line(50.0)]}));
    run(&mut db, "emma", Command::PostBill { id: bill });
    let after = db.cash_forecast(TODAY, &options);
    let change = |week: usize, c: CashCategory| money::add(after.weeks[week].amount(c), -before.weeks[week].amount(c));
    assert!(util::same_amount(change(1, CashCategory::Invoices), 119.0));
    assert!(util::same_amount(change(2, CashCategory::Bills), 59.5));
    assert!(util::same_amount(after.weeks[2].closing - before.weeks[2].closing, 59.5), "119.00 in, 59.50 out by week 3");
    let item = after.weeks[1].items.iter().find(|i| i.id == Some(invoice)).expect("the invoice in week 2");
    assert_eq!((item.kind, item.date.as_str(), item.partner.as_str()), (Some(EntityKind::Invoice), "2026-12-16", "Forecast customer"));
    assert!(after.weeks[2].items.iter().any(|i| i.kind == Some(EntityKind::Bill) && i.id == Some(bill)));

    // December's payroll has not been run: its salaries are expected on the
    // last day (week 4) and January's on 2027-01-31 (week 8), as much as
    // November's. Finance users without payroll get the same figure.
    let november = money::sum(db.payslips.iter().filter(|p| p.period == "2026-11").map(|p| p.net));
    assert!(november > 0.0);
    for week in [3, 7] {
        assert!(util::same_amount(after.weeks[week].amount(CashCategory::Payroll), november), "week {}", week + 1);
    }
    let manager = db.view_for(Some(user(&db, Role::Manager)));
    assert!(util::same_amount(manager.cash_forecast(TODAY, &options).total(CashCategory::Payroll), after.total(CashCategory::Payroll)));

    // The weeks add up in every scenario. Customers pay earliest in the
    // optimistic one and latest in the pessimistic one; bills are the same.
    for scenario in CashScenario::ALL {
        for include_orders in [false, true] {
            assert_forecast_adds_up(&db.cash_forecast(TODAY, &CashForecastOptions { scenario, include_orders, ..options }));
        }
    }
    let of = |scenario| db.cash_forecast(TODAY, &CashForecastOptions { scenario, ..options });
    let (expected, optimistic, pessimistic) = (of(CashScenario::Expected), of(CashScenario::Optimistic), of(CashScenario::Pessimistic));
    assert!(optimistic.receipts() + 0.005 >= expected.receipts() && expected.receipts() + 0.005 >= pessimistic.receipts());
    assert!(util::same_amount(optimistic.payments(), pessimistic.payments()));
    // Orders count only when asked for.
    let orders = db.cash_forecast(TODAY, &CashForecastOptions { scenario: CashScenario::Optimistic, include_orders: true, ..options });
    assert!(orders.total(CashCategory::SalesOrders) > 0.0 && util::same_amount(optimistic.total(CashCategory::SalesOrders), 0.0));

    // A loan repaid every month from 2026-12-20: weeks 2, 7 and 11.
    let planned = PlannedCash { date: "2026-12-20".into(), description: "Loan repayment".into(), amount: -5000.0, repeat: PlannedRepeat::Monthly, until: String::new() };
    let base = db.cash_forecast(TODAY, &options);
    change_settings(&mut db, |s| s.finance.cash_forecast.planned = vec![planned.clone()]);
    let with_loan = db.cash_forecast(TODAY, &options);
    for (week, amount) in [(0, 0.0), (1, 5000.0), (6, 5000.0), (10, 5000.0), (12, 0.0)] {
        let change = money::add(with_loan.weeks[week].amount(CashCategory::OtherPayments), -base.weeks[week].amount(CashCategory::OtherPayments));
        assert!(util::same_amount(change, amount), "week {}", week + 1);
    }
    assert_forecast_adds_up(&with_loan);

    // Weeks below the company's minimum are flagged.
    change_settings(&mut db, |s| s.finance.cash_forecast.minimum_cash = 1e12);
    assert_eq!(db.cash_forecast(TODAY, &options).weeks_below, 13);

    // Planned items and scenario settings are checked when saved.
    let mut bad = db.settings.clone();
    bad.finance.cash_forecast.planned.push(PlannedCash { description: " ".into(), ..planned.clone() });
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings: bad });
    assert!(e.contains("description"), "{e}");
    let mut bad = db.settings.clone();
    bad.finance.cash_forecast.planned.push(PlannedCash { date: "2027-02-30".into(), ..planned });
    refused(&mut db, "admin", Command::UpdateSettings { settings: bad });
    let mut bad = db.settings.clone();
    bad.finance.cash_forecast.pessimistic_uncollected_pct = 150.0;
    refused(&mut db, "admin", Command::UpdateSettings { settings: bad });
    assert_sound(&db);
}

// ── My day and the management exceptions ────────────────────────────────────

/// Does the item `key` of a work list name this record?
fn work_lists(items: &[WorkItem], key: &str, kind: EntityKind, id: Id) -> bool {
    items.iter().filter(|i| i.key == key).any(|i| i.records.iter().any(|r| r.kind == kind && r.id == id))
}

/// Is the product among the low stock of a work list?
fn work_lists_low(items: &[WorkItem], product: Id) -> bool {
    ["below-reorder-level", "below-safety-stock"].iter().any(|key| work_lists(items, key, EntityKind::Product, product))
}

#[test]
fn my_day_and_the_exceptions_follow_each_persons_work_and_rights() {
    let mut db = demo();
    let lukas = db.user_by_name("lukas").unwrap().clone();
    let customer = db.customers[0].id;
    // Lukas's quotation runs out in three days.
    let line = json!({"description": "Consulting", "quantity": 1.0, "unit_price": 900.0, "tax_rate": 19.0});
    let quote = save(&mut db, "lukas", EntityKind::SalesOrder, json!({"customer_id": customer, "owner_id": lukas.id, "date": TODAY,
        "valid_until": util::add_days(TODAY, 3), "lines": [line.clone()]}));
    // An invoice of his, 75 days overdue.
    let invoice = save(&mut db, "emma", EntityKind::Invoice, json!({"customer_id": customer, "owner_id": lukas.id, "date": util::add_days(TODAY, -90),
        "due_date": util::add_days(TODAY, -75), "lines": [line]}));
    run(&mut db, "emma", Command::PostInvoice { id: invoice });
    // A product below its reorder level.
    let product = stocked_product(&db, 1.0);
    let cmd = edited(&db, EntityKind::Product, product.id, "reorder_level", json!(db.on_hand(product.id, None) + 1000.0));
    run(&mut db, "admin", cmd);
    // Time off of someone in Hannah's team, for her to decide.
    let hannah = db.user_by_name("hannah").unwrap().clone();
    let member = *db.team_of(hannah.employee_id).iter().min().expect("hannah leads a team");
    let day = util::add_days(TODAY, 60);
    let leave = save(&mut db, "felix", EntityKind::LeaveRequest, json!({"employee_id": member, "kind": "Sick", "start_date": day, "end_date": day}));

    let lists_of = |name: &str| {
        let u = db.user_by_name(name).unwrap().clone();
        (db.my_day(&u, TODAY), db.exceptions(&u, TODAY))
    };
    // The salesperson: his quotation and his customer, no exceptions.
    let (mine, exceptions) = lists_of("lukas");
    assert!(work_lists(&mine, "quotes-expiring", EntityKind::SalesOrder, quote), "{mine:?}");
    assert!(work_lists(&mine, "customers-overdue", EntityKind::Customer, customer), "{mine:?}");
    assert!(!work_lists(&mine, "approve-leave", EntityKind::LeaveRequest, leave));
    assert!(mine.iter().all(|i| i.count > 0 && i.count == i.records.len()), "only items with something in them");
    assert!(exceptions.is_empty(), "sales has no management exceptions");
    // The same on the data his screen holds.
    assert_eq!(db.view_for(Some(&lukas)).my_day(&lukas, TODAY), mine);
    // Another salesperson does not get his quotation.
    let (mine, _) = lists_of("mia");
    assert!(!work_lists(&mine, "quotes-expiring", EntityKind::SalesOrder, quote));
    // The manager decides the time off; her exceptions have the overdue invoice and the low stock.
    let (mine, exceptions) = lists_of("hannah");
    assert!(work_lists(&mine, "approve-leave", EntityKind::LeaveRequest, leave), "{mine:?}");
    assert!(work_lists(&exceptions, "invoices-overdue-60", EntityKind::Invoice, invoice), "{exceptions:?}");
    assert!(work_lists_low(&exceptions, product.id));
    // Finance gets the invoice, not the stock (no inventory), and not Lukas's quotation.
    let (mine, exceptions) = lists_of("emma");
    assert!(work_lists(&exceptions, "invoices-overdue-60", EntityKind::Invoice, invoice));
    assert!(!work_lists_low(&exceptions, product.id));
    assert!(!work_lists(&mine, "quotes-expiring", EntityKind::SalesOrder, quote));
    // The warehouse gets the low stock in its day, and nothing of finance or sales.
    let (mine, exceptions) = lists_of("lea");
    assert!(work_lists_low(&mine, product.id), "{mine:?}");
    assert!(mine.iter().all(|i| !matches!(i.area, WorkArea::Finance | WorkArea::Sales | WorkArea::Approvals)), "{mine:?}");
    assert!(exceptions.is_empty(), "no finance exceptions for the warehouse");
    // An employee decides nothing and has no exceptions; the administrator has them all.
    let (mine, exceptions) = lists_of("paul");
    assert!(!work_lists(&mine, "approve-leave", EntityKind::LeaveRequest, leave) && exceptions.is_empty());
    let (_, exceptions) = lists_of("admin");
    assert!(work_lists(&exceptions, "invoices-overdue-60", EntityKind::Invoice, invoice) && work_lists_low(&exceptions, product.id));
    assert_sound(&db);
}

// ── Fields of your own ──────────────────────────────────────────────────────

fn loyalty_tier() -> CustomField {
    CustomField {
        kind: EntityKind::Customer,
        label: "Loyalty tier".into(),
        field_type: CustomType::Choice,
        options: vec!["Gold".into(), "Silver".into()],
        required: true,
        list: true,
        ..Default::default()
    }
}

fn shirt_size() -> CustomField {
    CustomField { kind: EntityKind::Employee, label: "Shirt size".into(), roles: vec![Role::Hr], ..Default::default() }
}

#[test]
fn fields_of_your_own_are_checked_and_kept() {
    let mut db = demo();
    // Only the administrator adds them, and not with a label the record already has.
    let mut s = db.settings.clone();
    s.custom_fields.push(loyalty_tier());
    refused(&mut db, "emma", Command::UpdateSettings { settings: s.clone() });
    s.custom_fields.push(CustomField { kind: EntityKind::Customer, label: "name".into(), ..Default::default() });
    let err = refused(&mut db, "admin", Command::UpdateSettings { settings: s });
    assert!(err.contains("already have a field"), "{err}");
    let mut s = db.settings.clone();
    s.custom_fields.push(CustomField { field_type: CustomType::Choices, options: Vec::new(), ..loyalty_tier() });
    let err = refused(&mut db, "admin", Command::UpdateSettings { settings: s });
    assert!(err.contains("choices"), "{err}");
    change_settings(&mut db, |s| s.custom_fields.extend([loyalty_tier(), shirt_size()]));
    let keys: Vec<&str> = db.settings.custom_fields.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(keys, ["loyalty_tier", "shirt_size"], "keys are made from the labels");

    // A salesperson saves a customer with a value; it is tidied to the choice as written.
    let id = save(&mut db, "lukas", EntityKind::Customer, json!({"name": "Tier Test GmbH", "custom": {"loyalty_tier": "gold"}}));
    assert_eq!(db.get::<Customer>(id).unwrap().custom.get("loyalty_tier"), Some(&json!("Gold")));
    // Required: a new customer without it is refused, and so is emptying it.
    let err = refused(&mut db, "lukas", Command::Save { kind: EntityKind::Customer, record: json!({"name": "No Tier Ltd"}) });
    assert!(err.contains("Loyalty tier is required"), "{err}");
    let mut c = db.get_value(EntityKind::Customer, id).unwrap();
    c["custom"] = json!({"loyalty_tier": ""});
    refused(&mut db, "lukas", Command::Save { kind: EntityKind::Customer, record: c.clone() });
    // Not one of the choices, or not a field at all.
    c["custom"] = json!({"loyalty_tier": "Bronze"});
    let err = refused(&mut db, "lukas", Command::Save { kind: EntityKind::Customer, record: c.clone() });
    assert!(err.contains("not one of Gold, Silver"), "{err}");
    c["custom"] = json!({"loyalty_tier": "Silver", "favourite_colour": "blue"});
    let err = refused(&mut db, "lukas", Command::Save { kind: EntityKind::Customer, record: c.clone() });
    assert!(err.contains("favourite_colour"), "{err}");
    // A change is in the record's history, by its field.
    c["custom"] = json!({"loyalty_tier": "Silver"});
    run(&mut db, "lukas", Command::Save { kind: EntityKind::Customer, record: c });
    let changed = |x: &automation::FieldChange| x.field == "custom.loyalty_tier" && x.old == "Gold" && x.new == "Silver";
    assert!(db.audit_log.iter().any(|a| a.entity_id == Some(id) && a.changes.iter().any(changed)), "the change is in the history");
    // A field with values is not removed (it is archived) and keeps its type.
    let mut s = db.settings.clone();
    s.custom_fields.retain(|f| f.kind != EntityKind::Customer);
    let err = refused(&mut db, "admin", Command::UpdateSettings { settings: s });
    assert!(err.contains("archive it"), "{err}");
    let mut s = db.settings.clone();
    s.custom_fields[0].field_type = CustomType::Number;
    s.custom_fields[0].options.clear();
    refused(&mut db, "admin", Command::UpdateSettings { settings: s });
    // Archived, its value stays as it is when the record is saved again.
    change_settings(&mut db, |s| s.custom_fields[0].archived = true);
    let mut c = db.get_value(EntityKind::Customer, id).unwrap();
    c["city"] = json!("Bremen");
    c["custom"] = json!({"loyalty_tier": "Gold"});
    run(&mut db, "lukas", Command::Save { kind: EntityKind::Customer, record: c });
    assert_eq!(db.get::<Customer>(id).unwrap().custom.get("loyalty_tier"), Some(&json!("Silver")));
    assert_sound(&db);
}

#[test]
fn a_field_for_hr_only_is_seen_and_changed_only_by_hr() {
    let mut db = demo();
    change_settings(&mut db, |s| s.custom_fields.push(shirt_size()));
    let paul = db.user_by_name("paul").unwrap().clone();
    let emp = paul.employee_id.expect("Paul is an employee");
    let mut e = db.get_value(EntityKind::Employee, emp).unwrap();
    e["custom"] = json!({"shirt_size": "  L  "});
    run(&mut db, "felix", Command::Save { kind: EntityKind::Employee, record: e });
    assert_eq!(db.get::<Employee>(emp).unwrap().custom.get("shirt_size"), Some(&json!("L")));
    // HR and the administrator see it; nobody else gets it in their data or the history.
    for name in ["felix", "admin"] {
        let u = db.user_by_name(name).unwrap().clone();
        let view = db.view_for(Some(&u));
        assert_eq!(view.get::<Employee>(emp).unwrap().custom.get("shirt_size"), Some(&json!("L")), "{name}");
    }
    for name in ["paul", "hannah", "lukas", "emma"] {
        let u = db.user_by_name(name).unwrap().clone();
        let view = db.view_for(Some(&u));
        assert!(view.employees.iter().all(|x| !x.custom.contains_key("shirt_size")), "{name} sees the HR-only field");
        let history = db.history_for(&u, EntityKind::Employee, emp, &db.audit_log);
        assert!(history.iter().flat_map(|a| &a.changes).all(|c| c.field != "custom.shirt_size" || (c.old != "L" && c.new != "L")), "{name}");
    }
    // Paul saves his own record from what he sees: the value he does not see stays.
    let view = db.view_for(Some(&paul));
    let mut mine = view.get_value(EntityKind::Employee, emp).unwrap();
    mine["phone"] = json!("+49 30 7654321");
    run(&mut db, "paul", Command::Save { kind: EntityKind::Employee, record: mine.clone() });
    // And what he sends for it is not taken.
    mine["custom"] = json!({"shirt_size": "XXL"});
    run(&mut db, "paul", Command::Save { kind: EntityKind::Employee, record: mine });
    let after = db.get::<Employee>(emp).unwrap();
    assert_eq!((after.phone.as_str(), after.custom.get("shirt_size")), ("+49 30 7654321", Some(&json!("L"))));
    assert_sound(&db);
}

#[test]
fn an_import_fills_fields_of_your_own_by_their_label() {
    let mut db = demo();
    change_settings(&mut db, |s| s.custom_fields.extend([loyalty_tier(), shirt_size()]));
    let csv = "Name;City;Loyalty tier\nNordlicht GmbH;Kiel;silver\nSüdwind AG;München;Gold\n";
    let out = run(&mut db, "admin", import(ImportKind::Customers, csv, true));
    let r = report(&out);
    assert!(r.columns.iter().any(|c| c.column == "Loyalty tier" && c.field == "Loyalty tier"), "{:?}", r.columns);
    run(&mut db, "admin", import(ImportKind::Customers, csv, false));
    let tier = |db: &Database, name: &str| db.customers.iter().find(|c| c.name == name).and_then(|c| c.custom.get("loyalty_tier").cloned());
    assert_eq!(tier(&db, "Nordlicht GmbH"), Some(json!("Silver")));
    assert_eq!(tier(&db, "Südwind AG"), Some(json!("Gold")));
    // A row with a value that is not a choice, or without the required field, is named.
    let csv = "Name;Loyalty tier\nOstsee KG;Bronze\nWestwind OHG;\n";
    let err = refused(&mut db, "admin", import(ImportKind::Customers, csv, false));
    assert!(err.contains("row 2") && err.contains("row 3"), "{err}");
    // An empty cell keeps what is stored.
    run(&mut db, "admin", import(ImportKind::Customers, "Name;City;Loyalty tier\nNordlicht GmbH;Flensburg;\n", false));
    assert_eq!(tier(&db, "Nordlicht GmbH"), Some(json!("Silver")));
    assert_sound(&db);
}

// ── Requests for quotation and vendor scorecards ────────────────────────────

fn rfq_product(db: &Database, sku: &str) -> Id {
    db.products.iter().find(|p| p.sku == sku).map(|p| p.id).expect("a demo product")
}

#[test]
fn a_request_for_quotation_to_three_vendors_is_awarded_line_by_line() {
    let mut db = demo();
    let (p1, p2) = (rfq_product(&db, "LED-MOD"), rfq_product(&db, "ALU-SHEET"));
    let v: Vec<Id> = db.vendors.iter().take(4).map(|v| v.id).collect();
    let needed = util::add_days(TODAY, 30);
    let rfq = save(
        &mut db,
        "lea",
        EntityKind::Rfq,
        json!({
            "date": TODAY,
            "due_date": util::add_days(TODAY, 7),
            "lines": [
                {"product_id": p1, "quantity": 100.0, "needed_on": needed},
                {"product_id": p2, "quantity": 50.0, "needed_on": needed}
            ],
            "vendors": [{"vendor_id": v[0]}, {"vendor_id": v[1]}, {"vendor_id": v[2]}]
        }),
    );
    let quote = |vendor: Id, prices: [f64; 2], freight: f64, received: &str, valid: &str| {
        json!({
            "rfq_id": rfq, "vendor_id": vendor, "received_on": received, "valid_until": valid, "freight": freight, "payment_days": 30,
            "lines": [
                {"rfq_line": 1, "unit_price": prices[0], "lead_time_days": 10},
                {"rfq_line": 2, "unit_price": prices[1], "lead_time_days": 10}
            ]
        })
    };
    let valid = util::add_days(TODAY, 30);
    // A draft has not gone to anybody: no quotes yet.
    let e = refused(&mut db, "lea", Command::Save { kind: EntityKind::VendorQuote, record: quote(v[0], [9.5, 21.0], 0.0, TODAY, &valid) });
    assert!(e.contains("not been sent"), "{e}");
    run(&mut db, "lea", Command::SendRfq { id: rfq });
    let sent = db.get::<Rfq>(rfq).unwrap().clone();
    assert!(sent.number.starts_with("RFQ-2026-") && sent.status == RfqStatus::Sent, "{sent:?}");
    assert!(sent.vendors.iter().all(|x| x.sent_on == TODAY));
    refused(&mut db, "lea", Command::SendRfq { id: rfq });

    // Vendor 1: 9.50 and 21.00 delivered free. Vendor 2: 9.40 and 18.00 plus
    // 40 freight. Vendor 3: cheapest, but its quote ran out yesterday.
    let q1 = save(&mut db, "lea", EntityKind::VendorQuote, quote(v[0], [9.5, 21.0], 0.0, TODAY, &valid));
    let q2 = save(&mut db, "lea", EntityKind::VendorQuote, quote(v[1], [9.4, 18.0], 40.0, TODAY, &valid));
    let q3 = save(&mut db, "lea", EntityKind::VendorQuote, quote(v[2], [8.0, 15.0], 0.0, "2026-12-10", "2026-12-12"));
    // Only vendors asked quote, once each.
    let e = refused(&mut db, "lea", Command::Save { kind: EntityKind::VendorQuote, record: quote(v[3], [7.0, 14.0], 0.0, TODAY, &valid) });
    assert!(e.contains("was not asked"), "{e}");
    let e = refused(&mut db, "lea", Command::Save { kind: EntityKind::VendorQuote, record: quote(v[0], [9.0, 20.0], 0.0, TODAY, &valid) });
    assert!(e.contains("already"), "{e}");

    // Line 1: vendor 2 has the lower price, but with its share of the freight
    // (40 × 940 / 1,840 = 20.43) it lands at 9.60 against 9.50.
    let c = db.compare_quotes(rfq, TODAY).unwrap();
    assert_eq!(c.lines[0].best_price, Some(q2));
    assert_eq!(c.suggested(), vec![RfqAward { line: 1, quote_id: q1 }, RfqAward { line: 2, quote_id: q2 }]);
    assert!(c.quotes.iter().any(|q| q.quote_id == q3 && q.expired && !q.eligible));
    assert!(c.lines.iter().all(|l| l.offers.len() == 3 && l.offers.iter().all(|o| o.in_time)));

    let e = refused(&mut db, "lea", Command::AwardRfq { id: rfq, awards: vec![RfqAward { line: 1, quote_id: q3 }], update_prices: false });
    assert!(e.contains("ran out"), "{e}");
    run(&mut db, "lea", Command::AwardRfq { id: rfq, awards: c.suggested(), update_prices: true });

    let done = db.get::<Rfq>(rfq).unwrap().clone();
    assert_eq!((done.status, done.awarded_by.as_str()), (RfqStatus::Closed, "lea"));
    let (po1, po2) = (done.lines[0].purchase_order_id.unwrap(), done.lines[1].purchase_order_id.unwrap());
    assert_ne!(po1, po2, "one order per vendor");
    for (po, vendor, product, qty, price) in [(po1, v[0], p1, 100.0, 9.5), (po2, v[1], p2, 50.0, 18.0)] {
        let o = db.get::<PurchaseOrder>(po).unwrap();
        assert_eq!((o.vendor_id, o.status, o.lines.len()), (Some(vendor), PoStatus::Draft, 1));
        assert_eq!(o.lines[0].product_id, Some(product));
        assert!(money::same(o.lines[0].quantity, qty) && money::same(o.lines[0].unit_price, price), "{:?}", o.lines[0]);
        assert_eq!(o.expected_date, util::add_days(TODAY, 10));
    }
    let status = |db: &Database, q: Id| db.get::<VendorQuote>(q).unwrap().status;
    assert_eq!([status(&db, q1), status(&db, q2), status(&db, q3)], [QuoteStatus::Selected, QuoteStatus::Selected, QuoteStatus::Rejected]);
    assert!(db.vendor_prices.iter().any(|p| p.vendor_id == Some(v[1]) && p.product_id == Some(p2) && money::same(p.price, 18.0)));
    let e = refused(&mut db, "lea", Command::AwardRfq { id: rfq, awards: vec![RfqAward { line: 2, quote_id: q1 }], update_prices: false });
    assert!(e.contains("already"), "{e}");
    // The orders go the usual way.
    run(&mut db, "admin", Command::OrderPurchase { id: po1 });

    // Sales neither sees nor changes requests for quotation.
    let lukas = db.user_by_name("lukas").unwrap().clone();
    assert!(db.view_for(Some(&lukas)).rfqs.is_empty() && db.view_for(Some(&lukas)).vendor_quotes.is_empty());
    let record = db.new_record(EntityKind::Rfq, TODAY);
    refused(&mut db, "lukas", Command::Save { kind: EntityKind::Rfq, record });
    assert_sound(&db);
}

#[test]
fn approved_purchase_requests_are_put_out_for_quotes() {
    let mut db = demo();
    let req = db.requisitions.iter().find(|r| r.status == ReqStatus::Approved).map(|r| r.id).expect("an approved purchase request");
    let rfq = run(&mut db, "lea", Command::RequestQuotes { ids: vec![req] }).id.unwrap();
    let r = db.get::<Rfq>(rfq).unwrap().clone();
    assert_eq!(r.status, RfqStatus::Draft);
    assert!(!r.lines.is_empty() && r.lines.iter().all(|l| l.requisition_id == Some(req)));
    let vendor = r.vendors.first().and_then(|x| x.vendor_id).expect("the request's vendor is asked");
    let e = refused(&mut db, "lea", Command::RequestQuotes { ids: vec![req] });
    assert!(e.contains("already"), "{e}");

    run(&mut db, "lea", Command::SendRfq { id: rfq });
    let lines: Vec<Value> = (1..=r.lines.len()).map(|i| json!({"rfq_line": i, "unit_price": 6.0, "lead_time_days": 5})).collect();
    let q = save(&mut db, "lea", EntityKind::VendorQuote, json!({"rfq_id": rfq, "vendor_id": vendor, "received_on": TODAY, "lines": lines}));
    let awards = db.compare_quotes(rfq, TODAY).unwrap().all_to(q);
    assert_eq!(awards.len(), r.lines.len());
    run(&mut db, "lea", Command::AwardRfq { id: rfq, awards, update_prices: false });
    let ordered = db.get::<Requisition>(req).unwrap();
    assert_eq!(ordered.status, ReqStatus::Ordered);
    assert_eq!(ordered.purchase_order_id, db.get::<Rfq>(rfq).unwrap().lines[0].purchase_order_id);
    assert_sound(&db);
}

#[test]
fn late_goods_lower_a_vendors_on_time_rate() {
    let mut db = demo();
    let vendor = save(&mut db, "admin", EntityKind::Vendor, json!({"name": "Punctual Parts GmbH"}));
    let p = rfq_product(&db, "SCREW-SET");
    let order = |db: &mut Database, date: &str, expected: &str| {
        let lines = json!([{"product_id": p, "quantity": 10.0, "unit_price": 1.0}]);
        let po = save(db, "admin", EntityKind::PurchaseOrder, json!({"date": date, "expected_date": expected, "vendor_id": vendor, "lines": lines}));
        run(db, "admin", Command::OrderPurchase { id: po });
        run(db, "admin", Command::ReceivePurchase { id: po });
    };
    order(&mut db, TODAY, &util::add_days(TODAY, 7));
    let on_time = db.vendor_scorecard(vendor);
    assert_eq!((on_time.orders, on_time.receipts, on_time.on_time_rate), (1, 1, Some(100.0)));
    assert_eq!(on_time.quantity_accuracy, Some(100.0));
    // Expected on the 5th, received today.
    order(&mut db, "2026-12-01", "2026-12-05");
    let late = db.vendor_scorecard(vendor);
    assert_eq!((late.orders, late.receipts, late.on_time, late.on_time_rate), (2, 2, 1, Some(50.0)));
    assert!(late.score < on_time.score, "{late:?}");
    assert!(money::same(late.spend, 20.0));
    assert_sound(&db);
}

// ── Customer portal ─────────────────────────────────────────────────────────

/// Invite a person at `customer` to the customer portal; their username.
fn portal_user(db: &mut Database, customer: Id, email: &str) -> String {
    let action = PortalAction::Invite { customer_id: customer, contact_id: None, name: "Pat Buyer".into(), email: email.into() };
    let id = run(db, "lukas", Command::Portal { action }).id.expect("the portal account");
    db.get::<User>(id).unwrap().username.clone()
}

/// A quotation for `customer`, shown to it in the portal.
fn shown_quote(db: &mut Database, customer: Id, what: &str) -> Id {
    let lines = json!([{"description": what, "quantity": 1.0, "unit_price": 500.0, "tax_rate": 19.0}]);
    let id = save(db, "lukas", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY, "lines": lines}));
    run(db, "lukas", Command::Portal { action: PortalAction::ShowQuote { id, shown: true } });
    id
}

/// A posted invoice with goods on it: the invoice, its customer and the line.
fn invoiced_goods(db: &Database) -> (Id, Id, u32) {
    db.invoices
        .iter()
        .filter(|i| matches!(i.status, InvoiceStatus::Posted | InvoiceStatus::Partial | InvoiceStatus::Paid))
        .find_map(|i| {
            let line = i.lines.iter().position(|l| l.product_id.is_some() && l.quantity >= 1.0)?;
            Some((i.id, i.customer_id?, line as u32))
        })
        .expect("a posted invoice with goods")
}

fn other_customer(db: &Database, not: Id) -> Id {
    db.customers.iter().find(|c| c.id != not).expect("a second customer").id
}

#[test]
fn portal_accounts_see_only_their_own_customer() {
    let mut db = demo();
    let (_, a, _) = invoiced_goods(&db);
    let b = other_customer(&db, a);
    let user = portal_user(&mut db, a, "Pat.Buyer@Example.com");
    assert_eq!(user, "pat.buyer@example.com", "the e-mail address is the username");
    let u = db.user_by_name(&user).unwrap().clone();
    assert_eq!((u.role, u.customer_id, u.active), (Role::Customer, Some(a), true));
    assert!(db.authenticate(&user, "").is_none(), "no usable password before the link is used");
    // One account per address; a contact of another customer is refused.
    let again = PortalAction::Invite { customer_id: a, contact_id: None, name: "Pat".into(), email: user.clone() };
    refused(&mut db, "lukas", Command::Portal { action: again });
    if let Some(c) = db.contacts.iter().find(|c| c.customer_id == Some(b)).map(|c| c.id) {
        let wrong = PortalAction::Invite { customer_id: a, contact_id: Some(c), name: "Pat".into(), email: "other@example.com".into() };
        refused(&mut db, "lukas", Command::Portal { action: wrong });
    }
    // Staff cannot make portal accounts in the user form.
    refused(&mut db, "admin", Command::Save { kind: EntityKind::User, record: json!({"username": "sneaky", "full_name": "Sneaky", "role": "Customer"}) });

    let mine = shown_quote(&mut db, a, "Work for A");
    let hidden = quote(&mut db, a, 300.0);
    let theirs = shown_quote(&mut db, b, "Confidential work for the other customer");
    let other_user = portal_user(&mut db, b, "someone@other.example");

    let view = db.view_for(Some(&u));
    assert!(view.customers.len() == 1 && view.customers[0].id == a);
    assert!(view.sales_orders.iter().all(|o| o.customer_id == Some(a)));
    assert!(view.sales_orders.iter().any(|o| o.id == mine));
    assert!(!view.sales_orders.iter().any(|o| o.id == hidden || o.id == theirs), "unshown and other customers' quotations stay hidden");
    assert!(view.invoices.iter().all(|i| i.customer_id == Some(a) && i.status != InvoiceStatus::Draft));
    assert!(view.contacts.iter().all(|c| c.customer_id == Some(a)));
    assert!(view.return_orders.iter().all(|r| r.customer_id == Some(a)));
    assert!(view.cases.iter().all(|c| c.customer_id == Some(a)));
    assert!(view.employees.is_empty() && view.journal_entries.is_empty() && view.audit_log.is_empty() && view.leads.is_empty());
    assert!(view.users.iter().any(|x| x.id == u.id));
    assert!(view.users.iter().all(|x| x.password_hash.is_empty() && (x.id == u.id || x.role != Role::Customer)));
    // Serialized, nothing of the other customer is in it, nor in what changed.
    let b_name = db.get::<Customer>(b).unwrap().name.clone();
    let text = serde_json::to_string(&view).unwrap();
    assert!(!text.contains("Confidential work") && !text.contains(&b_name) && !text.contains(&other_user));
    let delta = serde_json::to_string(&db.delta(&[(EntityKind::SalesOrder, theirs), (EntityKind::Customer, b)], 0, &u)).unwrap();
    assert!(!delta.contains("Confidential work") && !delta.contains(&b_name));
    // And the other way round.
    let them = db.user_by_name(&other_user).unwrap().clone();
    let text = serde_json::to_string(&db.view_for(Some(&them))).unwrap();
    assert!(!text.contains("Work for A") && !text.contains(&user));
    assert_sound(&db);
}

#[test]
fn a_customer_answers_its_quotations_in_the_portal() {
    let mut db = demo();
    let (_, a, _) = invoiced_goods(&db);
    let b = other_customer(&db, a);
    let user = portal_user(&mut db, a, "buyer@example.com");
    let mine = shown_quote(&mut db, a, "Work for A");
    let theirs = shown_quote(&mut db, b, "Work for B");
    let hidden = quote(&mut db, a, 300.0);
    let accept = |id: Id| Command::Portal { action: PortalAction::AcceptQuote { id, signed_name: "Pat Buyer".into(), po_reference: "PO-77".into() } };

    // Not another customer's, not one never shown, not signed by staff.
    let e = refused(&mut db, &user, accept(theirs));
    assert!(e.contains("not found"), "{e}");
    refused(&mut db, &user, accept(hidden));
    refused(&mut db, "lukas", accept(mine));
    let unsigned = PortalAction::AcceptQuote { id: mine, signed_name: " ".into(), po_reference: String::new() };
    refused(&mut db, &user, Command::Portal { action: unsigned });

    let todos = db.activities.len();
    run(&mut db, &user, accept(mine));
    let q = db.get::<SalesOrder>(mine).unwrap().clone();
    assert_eq!((q.status, q.signed_name.as_str(), q.customer_reference.as_str(), q.answered_by.as_str()), (OrderStatus::Quotation, "Pat Buyer", "PO-77", user.as_str()));
    assert!(q.accepted_at.starts_with(TODAY));
    assert_eq!(db.activities.len(), todos + 1, "the salesperson is told");
    refused(&mut db, &user, accept(mine));
    // Staff confirm it; the answer stays.
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: mine });
    let q = db.get::<SalesOrder>(mine).unwrap();
    assert_eq!((q.status, q.signed_name.as_str()), (OrderStatus::Confirmed, "Pat Buyer"));

    // Past its date it cannot be accepted, whether expired yet or not.
    let lines = json!([{"description": "Old offer", "quantity": 1.0, "unit_price": 100.0, "tax_rate": 19.0}]);
    let old = save(&mut db, "lukas", EntityKind::SalesOrder, json!({"customer_id": a, "date": "2026-11-01", "valid_until": "2026-11-15", "lines": lines}));
    run(&mut db, "lukas", Command::Portal { action: PortalAction::ShowQuote { id: old, shown: true } });
    let e = refused(&mut db, &user, accept(old));
    assert!(e.contains("valid until"), "{e}");

    // Declining needs a reason and closes the quotation.
    let other = shown_quote(&mut db, a, "Another offer");
    refused(&mut db, &user, Command::Portal { action: PortalAction::DeclineQuote { id: other, reason: String::new() } });
    run(&mut db, &user, Command::Portal { action: PortalAction::DeclineQuote { id: other, reason: "Too expensive".into() } });
    let q = db.get::<SalesOrder>(other).unwrap();
    assert_eq!((q.status, q.decline_reason.as_str()), (OrderStatus::Cancelled, "Too expensive"));
    refused(&mut db, &user, accept(other));
    assert_sound(&db);
}

#[test]
fn the_portal_refuses_everything_else() {
    let mut db = demo();
    let (invoice, a, _) = invoiced_goods(&db);
    let b = other_customer(&db, a);
    let user = portal_user(&mut db, a, "buyer@example.com");
    let id = db.user_by_name(&user).unwrap().id;
    let settings = db.settings.clone();
    let (own, theirs) = (json_of(db.get::<Customer>(a).unwrap()), json_of(db.get::<Customer>(b).unwrap()));
    let draft = quote(&mut db, a, 10.0);
    refused(&mut db, &user, Command::UpdateSettings { settings });
    refused(&mut db, &user, Command::PostInvoice { id: invoice });
    refused(&mut db, &user, Command::Save { kind: EntityKind::Customer, record: own });
    refused(&mut db, &user, Command::Save { kind: EntityKind::Customer, record: theirs });
    refused(&mut db, &user, Command::Save { kind: EntityKind::Case, record: json!({"subject": "Via the back door", "customer_id": a}) });
    refused(&mut db, &user, Command::Portal { action: PortalAction::SetAccess { user_id: id, active: true } });
    refused(&mut db, &user, Command::Portal { action: PortalAction::Invite { customer_id: a, contact_id: None, name: "Friend".into(), email: "friend@example.com".into() } });
    refused(&mut db, &user, Command::Portal { action: PortalAction::ShowQuote { id: draft, shown: true } });
    // Staff do not switch colleagues off here; a switched-off account does nothing.
    let lukas = db.user_by_name("lukas").unwrap().id;
    refused(&mut db, "lukas", Command::Portal { action: PortalAction::SetAccess { user_id: lukas, active: false } });
    run(&mut db, "lukas", Command::Portal { action: PortalAction::SetAccess { user_id: id, active: false } });
    refused(&mut db, &user, Command::Portal { action: PortalAction::OpenCase { subject: "Hello".into(), description: String::new() } });
    assert_sound(&db);
}

#[test]
fn portal_requests_reach_the_company() {
    let mut db = demo();
    let (invoice, a, line) = invoiced_goods(&db);
    let b = other_customer(&db, a);
    let user = portal_user(&mut db, a, "buyer@example.com");
    let sold = db.get::<Invoice>(invoice).unwrap().lines[line as usize].quantity;

    let ask = |quantity: f64| Command::Portal { action: PortalAction::RequestReturn { invoice_id: invoice, line, quantity, reason: "Damaged".into() } };
    refused(&mut db, &user, ask(sold + 1.0));
    refused(&mut db, &user, ask(0.0));
    let id = run(&mut db, &user, ask(1.0)).id.expect("the return");
    let r = db.get::<ReturnOrder>(id).unwrap();
    assert_eq!((r.status, r.customer_id, r.invoice_id), (ReturnStatus::Draft, Some(a), Some(invoice)));
    assert_eq!((r.lines.len(), r.lines[0].source_line, r.lines[0].quantity), (1, Some(line), 1.0));
    // Not on another customer's invoice.
    if let Some(theirs) = db.invoices.iter().find(|i| i.customer_id == Some(b) && i.status != InvoiceStatus::Draft).map(|i| i.id) {
        refused(&mut db, &user, Command::Portal { action: PortalAction::RequestReturn { invoice_id: theirs, line: 0, quantity: 1.0, reason: String::new() } });
    }

    let id = run(&mut db, &user, Command::Portal { action: PortalAction::OpenCase { subject: "Manual missing".into(), description: "Please send it".into() } }).id.unwrap();
    let c = db.get::<Case>(id).unwrap();
    assert_eq!((c.customer_id, c.origin, c.subject.as_str()), (Some(a), CaseOrigin::Web, "Manual missing"));
    // A change of details is a request too: the customer record stays as it is.
    let before = db.get::<Customer>(a).unwrap().clone();
    let change = PortalAction::ChangeDetails { phone: "+49 30 1234".into(), email: String::new(), address: "New street 1".into(), note: String::new() };
    run(&mut db, &user, Command::Portal { action: change });
    assert_eq!(db.get::<Customer>(a).unwrap(), &before);
    assert!(db.cases.iter().any(|c| c.customer_id == Some(a) && c.description.contains("New street 1")));
    let summary = db.portal_summary(a, TODAY);
    assert!(summary.open_requests >= 3, "{summary:?}");
    assert_sound(&db);
}

// ───────────────────────── documents in other currencies ─────────────────────────

/// A company in euros that also invoices in US dollars and buys in pounds:
/// USD at 0.90 from December 1 and 0.92 from December 10, GBP at 1.20 and 1.25.
fn fx_company() -> (Database, Id, Id) {
    let (mut db, customer, vendor) = fin_company();
    change_settings(&mut db, |s| {
        s.currencies.currencies = vec!["usd".into(), "GBP".into()];
        s.currencies.rates = parse_rates("date;currency;rate\n2026-12-01;USD;0,90\n2026-12-10;USD;0,92\n2026-12-01;GBP;1,20\n2026-12-10;GBP;1,25").unwrap();
    });
    (db, customer, vendor)
}

/// 1,000.00 plus 19 % VAT in dollars, posted on December 5 (at 0.90).
fn usd_invoice(db: &mut Database, customer: Id) -> Id {
    fin_invoice(db, customer, 1000.0, json!({"currency": "USD", "date": "2026-12-05"}))
}

fn pay_in(doc: (Option<Id>, Option<Id>), amount: f64, bank: f64) -> Command {
    fin(FinanceAction::PayDocument {
        invoice_id: doc.0,
        bill_id: doc.1,
        amount,
        date: TODAY.into(),
        bank_account: String::new(),
        reference: String::new(),
        rest: ItemRest::Open,
        amount_company: bank,
    })
}

#[test]
fn an_invoice_in_dollars_is_booked_in_euros_and_its_payment_books_the_exchange_gain() {
    let (mut db, customer, _) = fx_company();
    assert_eq!(db.settings.currencies.currencies, vec!["USD".to_string(), "GBP".to_string()], "codes are kept in capitals");
    let inv = usd_invoice(&mut db, customer);
    let i = db.get::<Invoice>(inv).unwrap().clone();
    assert_eq!((i.currency.as_str(), i.exchange_rate), ("USD", 0.90));
    assert!(util::same_amount(i.total(), 1190.0) && util::same_amount(i.company_total, 1071.0));
    // The ledger is in euros: receivable 1,071.00, revenue 900.00, VAT 171.00.
    assert!(util::same_amount(balance(&db, "1100"), 1071.0));
    assert!(util::same_amount(balance(&db, "4000"), 900.0));
    assert!(util::same_amount(balance(&db, "2100"), 171.0));
    let je = db.get::<JournalEntry>(i.journal_id.unwrap()).unwrap();
    let line = je.lines.iter().find(|l| l.account_id == db.acct("1100").ok()).unwrap();
    assert_eq!((line.currency.as_str(), line.amount_currency), ("USD", 1190.0), "the receivable keeps the dollars");
    // Reports and balances are in euros.
    assert!(util::same_amount(db.partner_balance(true, customer), 1071.0));
    assert!(util::same_amount(db.aging(true, TODAY).iter().map(|r| r.total).sum::<f64>(), 1071.0));
    // Paid in full today, at 0.92: the bank gets 1,094.80, the difference is a realized gain.
    run(&mut db, "admin", pay(PaymentDirection::Incoming, inv, 1190.0));
    let i = db.get::<Invoice>(inv).unwrap();
    assert_eq!(i.status, InvoiceStatus::Paid);
    assert!(util::same_amount(i.paid_company, 1071.0));
    let p = db.payments.iter().find(|p| p.invoice_id == Some(inv)).unwrap();
    assert_eq!(p.currency, "USD");
    assert!(util::same_amount(p.amount, 1190.0) && util::same_amount(p.amount_company, 1094.8));
    assert!(util::same_amount(balance(&db, "1100"), 0.0));
    assert!(util::same_amount(balance(&db, "1000"), 1094.8));
    assert!(util::same_amount(balance(&db, "4850"), 23.8));
    assert_sound(&db);
}

#[test]
fn a_payment_in_parts_takes_its_share_of_the_booked_value() {
    let (mut db, customer, _) = fx_company();
    let inv = usd_invoice(&mut db, customer);
    // Half, of which the bank booked 540.00: half the booked 1,071.00 is 535.50.
    run(&mut db, "admin", pay_in((Some(inv), None), 595.0, 540.0));
    let i = db.get::<Invoice>(inv).unwrap();
    assert_eq!(i.status, InvoiceStatus::Partial);
    assert!(util::same_amount(i.paid_company, 535.5) && util::same_amount(i.open_company(), 535.5));
    assert!(util::same_amount(balance(&db, "4850"), 4.5));
    // The rest: what is left of the booked value, whatever the rounding.
    run(&mut db, "admin", pay_in((Some(inv), None), 595.0, 550.0));
    let i = db.get::<Invoice>(inv).unwrap();
    assert_eq!(i.status, InvoiceStatus::Paid);
    assert!(util::same_amount(i.paid_company, 1071.0));
    assert!(util::same_amount(balance(&db, "1100"), 0.0));
    assert!(util::same_amount(balance(&db, "4850"), 19.0));
    assert!(util::same_amount(balance(&db, "1000"), 1090.0));
    assert_sound(&db);
}

#[test]
fn a_bill_in_pounds_paid_at_a_higher_rate_books_the_exchange_loss() {
    let (mut db, _, vendor) = fx_company();
    let mut v = serde_json::to_value(db.get::<Vendor>(vendor).unwrap()).unwrap();
    v["currency"] = json!("gbp");
    save(&mut db, "admin", EntityKind::Vendor, v);
    assert_eq!(db.get::<Vendor>(vendor).unwrap().currency, "GBP");
    // The bill takes the vendor's currency: 100.00 plus 19 % VAT at 1.20.
    let bill = fin_bill(&mut db, vendor, 100.0, json!({"date": "2026-12-05"}));
    let b = db.get::<Bill>(bill).unwrap().clone();
    assert_eq!((b.currency.as_str(), b.exchange_rate), ("GBP", 1.2));
    assert!(util::same_amount(b.company_total, 142.8));
    assert!(util::same_amount(balance(&db, "2000"), 142.8));
    assert!(util::same_amount(balance(&db, "1400"), 22.8));
    // Paid today at 1.25: 148.75 leave the bank, 5.95 more than booked.
    run(&mut db, "admin", pay(PaymentDirection::Outgoing, bill, 119.0));
    assert_eq!(db.get::<Bill>(bill).unwrap().status, InvoiceStatus::Paid);
    assert!(util::same_amount(balance(&db, "2000"), 0.0));
    assert!(util::same_amount(balance(&db, "1000"), -148.75));
    assert!(util::same_amount(balance(&db, "6860"), 5.95));
    assert_sound(&db);
}

#[test]
fn a_document_in_another_currency_needs_its_rate() {
    let (mut db, customer, _) = fx_company();
    // Not one of the company's currencies.
    let e = refused(&mut db, "admin", Command::Save { kind: EntityKind::Invoice, record: json!({"customer_id": customer, "date": TODAY, "currency": "JPY", "lines": [service_line(10.0)]}) });
    assert!(e.contains("JPY"), "{e}");
    // Before the first rate of dollars: no rate, no posting.
    let id = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": "2026-11-15", "currency": "USD", "lines": [service_line(100.0)]}));
    let e = refused(&mut db, "admin", Command::PostInvoice { id });
    assert!(e.contains("exchange rate"), "{e}");
    // A rate entered on the document is used.
    let mut v = db.get_value(EntityKind::Invoice, id).unwrap();
    v["exchange_rate"] = json!(0.95);
    save(&mut db, "admin", EntityKind::Invoice, v);
    run(&mut db, "admin", Command::PostInvoice { id });
    let i = db.get::<Invoice>(id).unwrap();
    assert_eq!(i.exchange_rate, 0.95);
    assert!(util::same_amount(i.company_total, 113.05));
    // A rate on a document in euros means nothing and is dropped.
    let id = save(&mut db, "admin", EntityKind::Invoice, json!({"customer_id": customer, "date": TODAY, "currency": "EUR", "exchange_rate": 2.0, "lines": [service_line(10.0)]}));
    assert_eq!(db.get::<Invoice>(id).unwrap().exchange_rate, 0.0);
    // A currency of open documents stays in the list.
    let mut s = db.settings.clone();
    s.currencies.currencies = vec!["GBP".into()];
    s.currencies.rates.retain(|r| r.currency == "GBP");
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings: s });
    assert!(e.contains("USD"), "{e}");
    assert_sound(&db);
}

#[test]
fn one_bank_line_pays_documents_of_one_currency() {
    let (mut db, customer, _) = fx_company();
    let usd = usd_invoice(&mut db, customer);
    let eur = fin_invoice(&mut db, customer, 100.0, json!({}));
    let item = |invoice_id: Id, amount: f64| SettleItem { invoice_id: Some(invoice_id), bill_id: None, amount, rest: ItemRest::Open };
    let settle = |line: Id, items: Vec<SettleItem>| fin(FinanceAction::SettleBankLine { id: line, items, rest: LineRest::None, account: String::new(), tax_code: String::new(), customer_id: None });
    let both = bank_line(&mut db, 1213.8, "Dollars and euros");
    let e = refused(&mut db, "admin", settle(both, vec![item(usd, 1094.8), item(eur, 119.0)]));
    assert!(e.contains("mix currencies"), "{e}");
    // The euros the bank booked settle the dollar invoice in full.
    let line = bank_line(&mut db, 1094.8, "Invoice in dollars");
    run(&mut db, "admin", settle(line, vec![item(usd, 1094.8)]));
    let i = db.get::<Invoice>(usd).unwrap();
    assert_eq!(i.status, InvoiceStatus::Paid);
    assert!(util::same_amount(balance(&db, "4850"), 23.8));
    let euros = bank_line(&mut db, 119.0, "Invoice in euros");
    run(&mut db, "admin", settle(euros, vec![item(eur, 119.0)]));
    assert!(util::same_amount(balance(&db, "1100"), 0.0));
    assert!(util::same_amount(balance(&db, "1000"), 1213.8));
    assert_sound(&db);
}

#[test]
fn sepa_files_and_customer_credit_stay_in_euros() {
    let (mut db, customer, vendor) = fx_company();
    change_settings(&mut db, |s| s.finance.bank_accounts[0].iban = "DE89370400440532013000".into());
    let mut v = serde_json::to_value(db.get::<Vendor>(vendor).unwrap()).unwrap();
    v["iban"] = json!("DE02 1203 0000 0000 2020 51");
    save(&mut db, "admin", EntityKind::Vendor, v);
    let bill = fin_bill(&mut db, vendor, 100.0, json!({"currency": "USD", "due_date": "2026-12-20"}));
    let row = db.payment_proposal(TODAY, "2026-12-31").into_iter().find(|r| r.bill_id == bill).expect("proposed with a problem");
    assert!(row.problem.contains("euros"), "{}", row.problem);
    assert!(db.sepa_vendor_payments(&[bill], TODAY, "", &format!("{TODAY}T10:00:00")).is_err());
    refused(&mut db, "admin", fin(FinanceAction::RecordPaymentRun { bill_ids: vec![bill], date: TODAY.into(), bank_account: String::new() }));
    // Money kept as customer credit is in euros: it does not settle a dollar invoice.
    let inv = usd_invoice(&mut db, customer);
    let line = bank_line(&mut db, 50.0, "Advance");
    run(&mut db, "admin", fin(FinanceAction::SettleBankLine { id: line, items: vec![], rest: LineRest::Unapplied, account: String::new(), tax_code: String::new(), customer_id: Some(customer) }));
    let payment = db.payments.iter().find(|p| p.invoice_id.is_none() && p.customer_id == Some(customer)).unwrap().id;
    refused(&mut db, "admin", fin(FinanceAction::ApplyCustomerCredit { payment_id: payment, invoice_id: inv, amount: 0.0 }));
    assert_sound(&db);
}

#[test]
fn open_items_are_revalued_and_the_revaluation_is_reversed_the_next_day() {
    let (mut db, customer, vendor) = fx_company();
    let inv = usd_invoice(&mut db, customer);
    let bill = fin_bill(&mut db, vendor, 100.0, json!({"currency": "GBP", "date": "2026-12-05"}));
    // Today: the invoice is worth 1,094.80 (booked 1,071.00), the bill 148.75 (booked 142.80).
    let out = run(&mut db, "admin", fin(FinanceAction::RevalueOpenItems { date: TODAY.into() }));
    assert!(out.message.contains("2026-12-14"), "{}", out.message);
    assert!(util::same_amount(db.balance_of_code("4860", Some(TODAY)), 23.8));
    assert!(util::same_amount(db.balance_of_code("6870", Some(TODAY)), 5.95));
    assert!(util::same_amount(db.balance_of_code("1100", Some(TODAY)), 1094.8));
    assert!(util::same_amount(db.balance_of_code("2000", Some(TODAY)), 148.75));
    // Reversed the next day: the documents keep their booked value.
    for code in ["4860", "6870"] {
        assert!(util::same_amount(balance(&db, code), 0.0), "{code}");
    }
    assert!(util::same_amount(balance(&db, "1100"), 1071.0));
    // Once per day.
    let e = refused(&mut db, "admin", fin(FinanceAction::RevalueOpenItems { date: TODAY.into() }));
    assert!(e.contains("already"), "{e}");
    // The payment still books the difference to the rate of the invoice.
    run(&mut db, "admin", pay(PaymentDirection::Incoming, inv, 1190.0));
    assert!(util::same_amount(balance(&db, "4850"), 23.8));
    run(&mut db, "admin", pay(PaymentDirection::Outgoing, bill, 119.0));
    assert!(util::same_amount(balance(&db, "6860"), 5.95));
    // Nothing open in another currency: nothing to revalue.
    refused(&mut db, "admin", fin(FinanceAction::RevalueOpenItems { date: "2026-12-12".into() }));
    // Not in a closed year.
    let other = save(&mut db, "admin", EntityKind::Account, json!({"code": "1810", "name": "Other receivables", "kind": "Asset"}));
    let income = db.acct("4900").unwrap();
    let je = save(&mut db, "admin", EntityKind::JournalEntry, json!({"date": "2025-06-30", "memo": "Commission", "lines": [
        {"account_id": other, "debit": 500.0}, {"account_id": income, "credit": 500.0}]}));
    run(&mut db, "admin", Command::PostJournal { id: je });
    run(&mut db, "admin", fin(FinanceAction::CloseYear { year: 2025 }));
    let e = refused(&mut db, "admin", fin(FinanceAction::RevalueOpenItems { date: "2025-12-31".into() }));
    assert!(e.contains("closed"), "{e}");
    assert_sound(&db);
}

#[test]
fn documents_in_the_companys_currency_stay_as_they_were() {
    let (mut db, customer, _) = fx_company();
    let eur = fin_invoice(&mut db, customer, 100.0, json!({}));
    let usd = usd_invoice(&mut db, customer);
    // Nothing new is stored on a document in euros.
    let v = serde_json::to_value(db.get::<Invoice>(eur).unwrap()).unwrap();
    for key in ["currency", "exchange_rate", "company_total", "paid_company"] {
        assert!(v.get(key).is_none(), "{key} on an invoice in euros");
    }
    // Data from before currencies loads as it was.
    let old: Invoice = serde_json::from_value(json!({"id": 99, "number": "OLD-1", "status": "Posted", "lines": [service_line(100.0)]})).unwrap();
    assert!(!old.at_rate() && util::same_amount(old.total_company(), 119.0) && util::same_amount(old.open_company(), 119.0));
    run(&mut db, "admin", pay(PaymentDirection::Incoming, eur, 119.0));
    let p = db.payments.iter().find(|p| p.invoice_id == Some(eur)).unwrap();
    assert!(p.currency.is_empty() && util::same_amount(p.amount_company, 0.0), "a payment in euros as before");
    // The VAT return: the dollar invoice at its rate, the euro invoice as it is.
    let vat = db.vat_return("2026-12-01", "2026-12-31");
    assert!(util::same_amount(vat.sales_net, 1000.0), "{vat:?}");
    assert!(util::same_amount(vat.output_vat, 190.0), "{vat:?}");
    // The sales analysis is in euros too.
    let rows = db.sales_analysis("2026-12-01", "2026-12-31", SalesGroup::Customer);
    assert!(util::same_amount(rows.iter().map(|r| r.revenue).sum::<f64>(), 1000.0));
    // The e-invoice of the dollar invoice says so, with its VAT in euros.
    if let Ok((a, b)) = db.einvoice_xml(EntityKind::Invoice, usd, None) {
        let xml = format!("{a}{b}");
        assert!(xml.contains(">USD<") && xml.contains(">EUR<"), "{xml}");
    }
    assert_sound(&db);
}

// ───────────────────────── customer portal: limits ─────────────────────────

#[test]
fn a_portal_account_sends_a_limited_number_of_requests_a_day() {
    let mut db = demo();
    let (invoice, a, line) = invoiced_goods(&db);
    let b = other_customer(&db, a);
    let user = portal_user(&mut db, a, "busy@example.com");
    let elsewhere = portal_user(&mut db, b, "calm@other.example");
    let before = db.portal_requests_on(db.user_by_name(&user).unwrap(), TODAY) as u32;
    change_settings(&mut db, |s| s.sales.portal_requests_per_day = before + 3);
    let case = |n: u32| Command::Portal { action: PortalAction::OpenCase { subject: format!("Request {n}"), description: String::new() } };
    let ret = || Command::Portal { action: PortalAction::RequestReturn { invoice_id: invoice, line, quantity: 1.0, reason: "Damaged".into() } };
    // Cases, returns and changes of details count together.
    run(&mut db, &user, case(1));
    run(&mut db, &user, ret());
    let change = PortalAction::ChangeDetails { phone: "+49 30 1".into(), email: String::new(), address: String::new(), note: String::new() };
    run(&mut db, &user, Command::Portal { action: change });
    let e = refused(&mut db, &user, case(4));
    assert!(e.contains("tomorrow"), "{e}");
    refused(&mut db, &user, ret());
    // Another customer's account is not affected.
    run(&mut db, &elsewhere, case(5));
    // The company decides how many; never none.
    change_settings(&mut db, |s| s.sales.portal_requests_per_day = before + 4);
    run(&mut db, &user, case(6));
    assert_eq!(db.portal_requests_on(db.user_by_name(&user).unwrap(), TODAY) as u32, before + 4);
    let mut settings = db.settings.clone();
    settings.sales.portal_requests_per_day = 0;
    refused(&mut db, "admin", Command::UpdateSettings { settings });
    assert_eq!(SalesSettings::default().portal_requests_per_day, 10);
    assert_sound(&db);
}

#[test]
fn the_daily_count_of_a_portal_account_survives_staff_edits_and_follows_undo() {
    let mut db = demo();
    let (invoice, a, line) = invoiced_goods(&db);
    let user = portal_user(&mut db, a, "counted@example.com");
    let uid = db.user_by_name(&user).unwrap().id;
    let sent = |db: &Database, day: &str| db.portal_requests_on(db.get::<User>(uid).unwrap(), day);
    change_settings(&mut db, |s| s.sales.portal_requests_per_day = 2);
    let case = |n: u32| Command::Portal { action: PortalAction::OpenCase { subject: format!("Counted {n}"), description: String::new() } };
    run(&mut db, &user, case(1));
    run(&mut db, &user, Command::Portal { action: PortalAction::RequestReturn { invoice_id: invoice, line, quantity: 1.0, reason: "Damaged".into() } });
    assert_eq!(sent(&db, TODAY), 2);
    // Staff change the case's origin and contact and the return's note.
    let case_id = db.cases.iter().find(|c| c.subject == "Counted 1").unwrap().id;
    let mut record = db.get_value(EntityKind::Case, case_id).unwrap();
    record["origin"] = json!("Phone");
    record["contact_id"] = Value::Null;
    run(&mut db, "admin", Command::Save { kind: EntityKind::Case, record });
    let return_id = db.return_orders.iter().filter(|r| r.customer_id == Some(a)).map(|r| r.id).max().unwrap();
    let mut record = db.get_value(EntityKind::ReturnOrder, return_id).unwrap();
    record["notes"] = json!("Checked by the warehouse");
    run(&mut db, "admin", Command::Save { kind: EntityKind::ReturnOrder, record });
    // And the account in the users form, sending a count of their own.
    let mut record = db.get_value(EntityKind::User, uid).unwrap();
    record["portal_day"] = json!({"date": TODAY, "sent": 0});
    record["full_name"] = json!("Counted Person");
    run(&mut db, "admin", Command::Save { kind: EntityKind::User, record });
    assert_eq!(sent(&db, TODAY), 2, "staff edits do not give the account more requests");
    let e = refused(&mut db, &user, case(3));
    assert!(e.contains("tomorrow"), "{e}");
    // A refused request is not counted; one taken back gives its count back.
    change_settings(&mut db, |s| s.sales.portal_requests_per_day = 3);
    let refused_one = Command::Portal { action: PortalAction::OpenCase { subject: String::new(), description: String::new() } };
    refused(&mut db, &user, refused_one);
    assert_eq!(sent(&db, TODAY), 2);
    let env = Envelope { user: user.clone(), now: format!("{TODAY}T11:00:00"), cmd: case(4) };
    let (_, undo) = db.execute_undoable(env).unwrap();
    assert_eq!(sent(&db, TODAY), 3);
    db.undo(undo);
    assert_eq!(sent(&db, TODAY), 2, "undone with its command");
    // The next day starts again.
    db.execute(Envelope { user: user.clone(), now: "2026-12-14T08:00:00".into(), cmd: case(5) }).unwrap();
    assert_eq!((sent(&db, "2026-12-14"), sent(&db, TODAY)), (1, 0));
    assert_sound(&db);
}

#[test]
fn the_supplier_portal_counts_answers_on_the_account() {
    let mut db = demo();
    let vendor = db.vendors[0].id;
    let invite = SupplierAction::Invite { vendor_id: vendor, name: String::new(), email: "counted@vendor.example".into() };
    let id = run(&mut db, "admin", Command::SupplierPortal { action: invite }).id.expect("the account");
    let user = db.get::<User>(id).unwrap().username.clone();
    let change = || {
        let action = SupplierAction::ChangeDetails { contact_person: String::new(), phone: "+49 30 9".into(), email: String::new(), address: String::new(), note: String::new() };
        Command::SupplierPortal { action }
    };
    let most = jerp_core::supplier_portal::ACTIONS_PER_DAY;
    for _ in 0..most {
        run(&mut db, &user, change());
    }
    // Staff delete the notes the answers left: the account still sent as many.
    let notes: Vec<Id> = db.comments.iter().filter(|c| c.author == user).map(|c| c.id).collect();
    assert_eq!(notes.len(), most as usize);
    for c in notes {
        run(&mut db, "admin", Command::Delete { kind: EntityKind::Comment, id: c });
    }
    let e = refused(&mut db, &user, change());
    assert!(e.contains("tomorrow"), "{e}");
    db.execute(Envelope { user: user.clone(), now: "2026-12-14T08:00:00".into(), cmd: change() }).unwrap();
    assert_eq!(db.portal_requests_on(db.get::<User>(id).unwrap(), "2026-12-14"), 1);
    assert_sound(&db);
}

#[test]
fn portal_accounts_per_customer_and_vendor_are_capped() {
    let mut db = demo();
    let (_, a, _) = invoiced_goods(&db);
    for n in 0..jerp_core::portal::MAX_ACCOUNTS {
        portal_user(&mut db, a, &format!("p{n}@example.com"));
    }
    let action = PortalAction::Invite { customer_id: a, contact_id: None, name: String::new(), email: "one-more@example.com".into() };
    let e = refused(&mut db, "lukas", Command::Portal { action });
    assert!(e.contains("already"), "{e}");
    let vendor = db.vendors[0].id;
    for n in 0..jerp_core::portal::MAX_ACCOUNTS {
        let action = SupplierAction::Invite { vendor_id: vendor, name: String::new(), email: format!("s{n}@vendor.example") };
        run(&mut db, "admin", Command::SupplierPortal { action });
    }
    let action = SupplierAction::Invite { vendor_id: vendor, name: String::new(), email: "one-more@vendor.example".into() };
    let e = refused(&mut db, "admin", Command::SupplierPortal { action });
    assert!(e.contains("already"), "{e}");
}

// ───────────────────────── fields of your own: what staff learn ─────────────────────────

#[test]
fn staff_do_not_learn_of_fields_kept_from_their_role() {
    let mut db = demo();
    let secret = CustomField { kind: EntityKind::Employee, label: "Union member".into(), roles: vec![Role::Hr], ..Default::default() };
    change_settings(&mut db, |s| s.custom_fields.extend([loyalty_tier(), secret.clone()]));
    let paul = db.user_by_name("paul").unwrap().clone();
    let emp = paul.employee_id.expect("Paul is an employee");
    let mut e = db.get_value(EntityKind::Employee, emp).unwrap();
    e["custom"] = json!({"union_member": "yes"});
    run(&mut db, "felix", Command::Save { kind: EntityKind::Employee, record: e });
    // HR and the administrator get the definition; the others not even its label.
    for name in ["felix", "admin"] {
        let u = db.user_by_name(name).unwrap().clone();
        assert!(db.view_for(Some(&u)).settings.custom_fields.iter().any(|f| f.key == "union_member"), "{name}");
        let history = db.history_for(&u, EntityKind::Employee, emp, &db.audit_log);
        assert!(history.iter().flat_map(|a| &a.changes).any(|c| c.field == "custom.union_member"), "{name}");
    }
    for name in ["paul", "lukas", "emma", "hannah"] {
        let u = db.user_by_name(name).unwrap().clone();
        let view = db.view_for(Some(&u));
        assert!(view.settings.custom_fields.iter().any(|f| f.key == "loyalty_tier"), "{name}: a field for everybody stays");
        let text = serde_json::to_string(&view).unwrap();
        assert!(!text.contains("Union member") && !text.contains("union_member"), "{name} learns of the HR-only field");
        let delta = serde_json::to_string(&db.delta(&[(EntityKind::Employee, emp)], 0, &u)).unwrap();
        assert!(!delta.contains("Union member") && !delta.contains("union_member"), "{name}: in what changed");
        let history = db.history_for(&u, EntityKind::Employee, emp, &db.audit_log);
        assert!(history.iter().flat_map(|a| &a.changes).all(|c| c.field != "custom.union_member"), "{name}: in the history");
        // Only administrators save the settings: never from a view without the field.
        refused(&mut db, name, Command::UpdateSettings { settings: view.settings.clone() });
    }
    // The administrator saves the settings from their view: every field stays.
    let admin = db.user_by_name("admin").unwrap().clone();
    let mut settings = db.view_for(Some(&admin)).settings;
    settings.company_name.push_str(" Group");
    run(&mut db, "admin", Command::UpdateSettings { settings });
    assert!(db.settings.custom_fields.iter().any(|f| f.key == "union_member") && db.settings.custom_fields.len() == 2);
    // Paul saves his own record from his view: the value he does not see stays.
    let mut mine = db.view_for(Some(&paul)).get_value(EntityKind::Employee, emp).unwrap();
    mine["phone"] = json!("+49 30 1112223");
    run(&mut db, "paul", Command::Save { kind: EntityKind::Employee, record: mine });
    assert_eq!(db.get::<Employee>(emp).unwrap().custom.get("union_member"), Some(&json!("yes")));
    assert_sound(&db);
}

// ───────────────────────── a person's own preferences ─────────────────────────

#[test]
fn everybody_keeps_their_own_preferences() {
    let mut db = demo();
    let sent = UserPrefs { theme: Theme::Dark, compact: true, date_format: DateFormat::DayMonthYear, start: StartPage::MyDay, saved: false };
    run(&mut db, "paul", Command::SetPrefs { prefs: sent.clone() });
    // Kept as saved by the person (see `a_saved_choice_wins_over_the_browser`).
    let prefs = UserPrefs { saved: true, ..sent.clone() };
    let paul = db.user_by_name("paul").unwrap().clone();
    assert_eq!(paul.prefs, prefs);
    assert!(db.user_by_name("emma").unwrap().prefs.is_default(), "only their own");
    // Colleagues do not get them; they themselves and the administrator do.
    let emma = db.user_by_name("emma").unwrap().clone();
    assert!(db.view_for(Some(&emma)).users.iter().filter(|u| u.id == paul.id).all(|u| u.prefs.is_default()));
    assert_eq!(db.view_for(Some(&paul)).get::<User>(paul.id).unwrap().prefs, prefs);
    let admin = db.user_by_name("admin").unwrap().clone();
    assert_eq!(db.view_for(Some(&admin)).get::<User>(paul.id).unwrap().prefs, prefs);
    // The administrator saving Paul's account in the users form keeps them.
    let mut record = db.get_value(EntityKind::User, paul.id).unwrap();
    record["prefs"] = json!({});
    record["full_name"] = json!("Paul P.");
    run(&mut db, "admin", Command::Save { kind: EntityKind::User, record });
    assert_eq!(db.get::<User>(paul.id).unwrap().prefs, prefs);
    // A customer portal account chooses its theme and date format only.
    let (_, a, _) = invoiced_goods(&db);
    let portal = portal_user(&mut db, a, "prefs@example.com");
    run(&mut db, &portal, Command::SetPrefs { prefs: sent });
    let mine = &db.user_by_name(&portal).unwrap().prefs;
    assert_eq!((mine.theme, mine.date_format, mine.compact, mine.start, mine.saved), (Theme::Dark, DateFormat::DayMonthYear, false, StartPage::Dashboard, true));
    assert_sound(&db);
}

#[test]
fn a_saved_choice_wins_over_the_browser() {
    let mut db = demo();
    // Never saved: nothing is kept, and each browser follows what it remembers.
    let paul = db.user_by_name("paul").unwrap().clone();
    assert!(!paul.prefs.saved && paul.prefs.is_default());
    let v = serde_json::to_value(&paul).unwrap();
    assert!(v.get("prefs").is_none(), "nothing stored before the first save");
    // Saved with everything as it comes: kept, and marked as the person's choice.
    run(&mut db, "paul", Command::SetPrefs { prefs: UserPrefs::default() });
    let kept = db.user_by_name("paul").unwrap().prefs.clone();
    assert!(kept.saved && kept.theme == Theme::Device && !kept.compact && kept.date_format == DateFormat::Standard, "{kept:?}");
    assert!(!kept.is_default(), "stored, not left out as nothing chosen");
    let v = serde_json::to_value(db.user_by_name("paul").unwrap()).unwrap();
    assert_eq!(v["prefs"]["saved"], json!(true));
    // Paul's own view carries it, so his other browsers follow it.
    let me = db.user_by_name("paul").unwrap().clone();
    assert!(db.view_for(Some(&me)).get::<User>(me.id).unwrap().prefs.saved);
    // An administrator's save of the account keeps it; so does a backup read back.
    let mut record = db.get_value(EntityKind::User, me.id).unwrap();
    record["prefs"] = json!({"theme": "Dark"});
    run(&mut db, "admin", Command::Save { kind: EntityKind::User, record });
    assert_eq!(db.get::<User>(me.id).unwrap().prefs, kept);
    let back: User = serde_json::from_value(serde_json::to_value(db.get::<User>(me.id).unwrap()).unwrap()).unwrap();
    assert!(back.prefs.saved);
    // Saving again with another theme still counts as saved, whatever was sent.
    let again = UserPrefs { theme: Theme::Light, saved: false, ..Default::default() };
    run(&mut db, "paul", Command::SetPrefs { prefs: again });
    let p = &db.user_by_name("paul").unwrap().prefs;
    assert!(p.saved && p.theme == Theme::Light);
    assert_sound(&db);
}

// ── Warehouse mode (handheld scanners) ──────────────────────────────────────

/// A stocked product whose barcode is "400" and its SKU.
fn scanned_product(db: &mut Database, sku: &str, category: &str, tracking: &str) -> Id {
    let record = json!({"sku": sku, "name": sku, "kind": "Stockable", "cost_price": 2.0, "barcode": format!("400{sku}"),
        "category": category, "tracking": tracking, "active": true});
    save(db, "admin", EntityKind::Product, record)
}

/// Goods taken into the first warehouse at 2.00, with a lot, expiry and bin.
fn stock_in(db: &mut Database, product: Id, quantity: f64, lot: &str, expiry: &str, bin: &str) {
    let record = json!({"date": TODAY, "product_id": product, "warehouse_id": db.warehouses[0].id, "quantity": quantity, "unit_cost": 2.0,
        "lot": lot, "expiry_date": expiry, "bin": bin});
    save(db, "admin", EntityKind::StockMove, record);
}

fn floor(db: &mut Database, action: WarehouseAction) -> Outcome {
    run(db, "admin", Command::Warehouse { action })
}

#[test]
fn scanned_codes_are_read_as_what_is_expected() {
    let (mut db, _, vendor) = new_company();
    let wh = db.warehouses[0].id;
    let milk = scanned_product(&mut db, "MILK", "Dairy", "Lot");
    let bolt = scanned_product(&mut db, "BOLT", "Tools", "None");
    stock_in(&mut db, milk, 5.0, "L-7", "2027-01-31", "A-1");
    let any = ScanContext::default();
    assert_eq!(db.scan(" 400MILK ", &any), ScanHit::Product { id: milk, per_scan: 1.0 });
    assert_eq!(db.scan("bolt", &any), ScanHit::Product { id: bolt, per_scan: 1.0 }, "the SKU, in any case");
    assert_eq!(db.scan("l-7", &any), ScanHit::Lot { product_id: milk, lot: "L-7".into(), serial: false });
    assert_eq!(db.scan("a-1", &any), ScanHit::Bin { warehouse_id: wh, bin: "A-1".into() });
    assert_eq!(db.scan("nothing", &any), ScanHit::Unknown);
    let po = sent_po(&mut db, vendor, bolt, 3.0, 1.0);
    let number = db.get::<PurchaseOrder>(po).unwrap().number.clone();
    assert_eq!(db.scan(&number.to_lowercase(), &any), ScanHit::Document { kind: EntityKind::PurchaseOrder, id: po });
    // A code that is a lot and a bin: what is expected comes first.
    stock_in(&mut db, bolt, 1.0, "", "", "L-7");
    let bin = ScanContext { want: ScanWant::Bin, warehouse_id: Some(wh), product_id: None };
    assert_eq!(db.scan("L-7", &bin), ScanHit::Bin { warehouse_id: wh, bin: "L-7".into() });
    assert!(matches!(db.scan("L-7", &any), ScanHit::Lot { .. }));
    // A barcode belongs to one product.
    let copy = json!({"sku": "COPY", "name": "Copy", "kind": "Stockable", "barcode": "400milk"});
    let why = refused(&mut db, "admin", Command::Save { kind: EntityKind::Product, record: copy });
    assert!(why.contains("MILK"), "names the product that has it: {why}");
    let copy = json!({"sku": "COPY", "name": "Copy", "kind": "Stockable", "barcode": "bolt"});
    refused(&mut db, "admin", Command::Save { kind: EntityKind::Product, record: copy });
}

#[test]
fn receiving_by_scanning_adds_up_what_arrives() {
    let (mut db, _, vendor) = new_company();
    let milk = scanned_product(&mut db, "MILK", "Dairy", "Lot");
    let po = sent_po(&mut db, vendor, milk, 10.0, 2.0);
    let gr = floor(&mut db, WarehouseAction::StartReceipt { purchase_order_id: po }).id.unwrap();
    assert_eq!(db.get::<Receipt>(gr).unwrap().lines[0].quantity, 0.0, "nothing has arrived yet");
    let scan = |quantity: f64, lot: &str| WarehouseAction::ReceiveScan {
        receipt_id: gr,
        code: "400MILK".into(),
        quantity,
        lot: lot.into(),
        expiry_date: "2027-03-31".into(),
        bin: "A-1".into(),
    };
    let why = refused(&mut db, "admin", Command::Warehouse { action: scan(1.0, "") });
    assert!(why.contains("lot"), "a product tracked by lot needs its lot: {why}");
    floor(&mut db, scan(4.0, "L-1"));
    floor(&mut db, scan(2.0, "L-1"));
    floor(&mut db, scan(3.0, "L-2"));
    let got: Vec<(f64, String)> = db.get::<Receipt>(gr).unwrap().lines.iter().map(|l| (l.quantity, l.lot.clone())).collect();
    assert_eq!(got, vec![(6.0, "L-1".to_string()), (3.0, "L-2".to_string())], "scans add up by lot");
    // More than ordered needs the company's tolerance.
    refused(&mut db, "admin", Command::Warehouse { action: scan(2.0, "L-2") });
    change_settings(&mut db, |s| s.stock.over_receipt_pct = 10.0);
    floor(&mut db, scan(2.0, "L-2"));
    refused(&mut db, "admin", Command::Warehouse { action: scan(1.0, "L-2") });
    // Starting again goes on with the same receipt.
    assert_eq!(floor(&mut db, WarehouseAction::StartReceipt { purchase_order_id: po }).id, Some(gr));
    run(&mut db, "admin", Command::ValidateReceipt { id: gr });
    assert_eq!(db.qty_at(milk, None, Some("L-1"), Some("A-1")), 6.0);
    assert_eq!(db.qty_at(milk, None, Some("L-2"), Some("A-1")), 5.0);
    assert_eq!(db.lot_expiry(milk, "L-2"), "2027-03-31");
    assert_eq!(db.get::<PurchaseOrder>(po).unwrap().status, PoStatus::Received);
    assert_sound(&db);
}

#[test]
fn put_away_suggests_a_bin_and_moves_the_goods() {
    let (mut db, _, _) = new_company();
    let wh = db.warehouses[0].id;
    let cheese = scanned_product(&mut db, "CHEESE", "Dairy", "None");
    let milk = scanned_product(&mut db, "MILK", "Dairy", "None");
    let bolt = scanned_product(&mut db, "BOLT", "Tools", "None");
    let misc = scanned_product(&mut db, "MISC", "", "None");
    stock_in(&mut db, cheese, 5.0, "", "", "");
    assert_eq!(db.suggest_bin(cheese, wh), PutAwaySuggestion { bin: String::new(), reason: PutAwayReason::NoBin });
    stock_in(&mut db, milk, 2.0, "", "", "B-10");
    stock_in(&mut db, milk, 1.0, "", "", "B-2");
    stock_in(&mut db, bolt, 1.0, "", "", "Z-9");
    let move_bolt = WarehouseAction::PutAway { warehouse_id: wh, product_id: bolt, lot: String::new(), from_bin: "Z-9".into(), to_bin: "C-1".into(), quantity: 1.0 };
    floor(&mut db, move_bolt);
    assert_eq!(db.bins(wh), vec!["B-2", "B-10", "C-1", "Z-9"], "in the order they are walked");
    // The emptiest bin of the same category, then where the product is.
    assert_eq!(db.suggest_bin(cheese, wh), PutAwaySuggestion { bin: "B-2".into(), reason: PutAwayReason::SameCategory });
    let put = |quantity: f64, to: &str| WarehouseAction::PutAway { warehouse_id: wh, product_id: cheese, lot: String::new(), from_bin: String::new(), to_bin: to.into(), quantity };
    floor(&mut db, put(3.0, "B-2"));
    assert_eq!(db.suggest_bin(cheese, wh), PutAwaySuggestion { bin: "B-2".into(), reason: PutAwayReason::SameProduct });
    assert_eq!((db.qty_at(cheese, Some(wh), None, Some("B-2")), db.qty_at(cheese, Some(wh), None, Some(""))), (3.0, 2.0));
    // Not more than is there, and never into quarantine.
    refused(&mut db, "admin", Command::Warehouse { action: put(3.0, "B-2") });
    refused(&mut db, "admin", Command::Warehouse { action: put(1.0, QUARANTINE_BIN) });
    // Without a category: a known bin that is empty now.
    assert_eq!(db.suggest_bin(misc, wh), PutAwaySuggestion { bin: "Z-9".into(), reason: PutAwayReason::EmptyBin });
    assert_eq!(db.on_hand(cheese, None), 5.0, "moving between bins changes no stock");
    assert_stock_value(&db, 18.0);
}

#[test]
fn a_wave_is_picked_along_the_bins_first_expiring_first() {
    let (mut db, customer, _) = new_company();
    let wh = db.warehouses[0].id;
    let milk = scanned_product(&mut db, "MILK", "Dairy", "Lot");
    let bolt = scanned_product(&mut db, "BOLT", "Tools", "None");
    stock_in(&mut db, milk, 4.0, "L-LATE", "2027-06-30", "A-2");
    stock_in(&mut db, milk, 3.0, "L-SOON", "2027-01-31", "B-10");
    stock_in(&mut db, milk, 5.0, "L-OPEN", "", "A-1");
    stock_in(&mut db, bolt, 2.0, "", "", "B-2");
    stock_in(&mut db, bolt, 10.0, "", "", "A-10");
    let first = confirmed_order(&mut db, customer, milk, 5.0, 3.0);
    let second = confirmed_order(&mut db, customer, bolt, 3.0, 1.0);
    let third = confirmed_order(&mut db, customer, milk, 9.0, 3.0);
    let list = db.pick_list(&[first, second, third], wh).unwrap();
    let route: Vec<(&str, &str, f64)> = list.lines.iter().map(|l| (l.bin.as_str(), l.lot.as_str(), l.quantity)).collect();
    // The soonest lot goes first, lots without a date last; the list follows the bins.
    assert_eq!(route, vec![("A-1", "L-OPEN", 5.0), ("A-2", "L-LATE", 4.0), ("A-10", "", 3.0), ("B-10", "L-SOON", 3.0)]);
    let late = &list.lines[1];
    let split: Vec<(Id, f64)> = late.orders.iter().map(|o| (o.sales_order_id, o.quantity)).collect();
    assert_eq!(split, vec![(first, 2.0), (third, 2.0)], "one place picked once for two orders");
    assert_eq!(list.shortages.len(), 1);
    assert_eq!((list.shortages[0].sales_order_id, list.shortages[0].missing), (third, 2.0));

    // Picked as listed: a draft delivery of exactly that for each order.
    let picks: Vec<PickedLine> = list
        .lines
        .iter()
        .flat_map(|l| {
            l.orders.iter().map(|o| PickedLine {
                sales_order_id: o.sales_order_id,
                order_line: o.order_line,
                product_id: l.product_id,
                lot: l.lot.clone(),
                bin: l.bin.clone(),
                quantity: o.quantity,
            })
        })
        .collect();
    let mut too_many = picks.clone();
    too_many[2].quantity = 30.0;
    refused(&mut db, "admin", Command::Warehouse { action: WarehouseAction::Pick { warehouse_id: wh, picks: too_many } });
    floor(&mut db, WarehouseAction::Pick { warehouse_id: wh, picks });
    let dn = db.deliveries.iter().find(|d| d.sales_order_id == Some(first)).unwrap().clone();
    let lines: Vec<(&str, &str, f64)> = dn.lines.iter().map(|l| (l.bin.as_str(), l.lot.as_str(), l.quantity)).collect();
    assert_eq!(lines, vec![("A-2", "L-LATE", 2.0), ("B-10", "L-SOON", 3.0)]);

    // Packed in two parcels, then shipped with the carrier's tracking number.
    let parcel = |line: u32, quantity: f64, weight: f64| Package { weight, contents: vec![PackedItem { line, quantity }], ..Default::default() };
    refused(&mut db, "admin", Command::Warehouse { action: WarehouseAction::Pack { delivery_id: dn.id, packages: vec![parcel(0, 3.0, 1.0)] } });
    floor(&mut db, WarehouseAction::Pack { delivery_id: dn.id, packages: vec![parcel(0, 2.0, 1.5), parcel(1, 3.0, 2.0)] });
    floor(&mut db, WarehouseAction::Ship { delivery_id: dn.id, carrier: "Parcel service".into(), tracking_number: "TRK-1".into() });
    let shipped = db.get::<Delivery>(dn.id).unwrap();
    assert_eq!((shipped.status, shipped.packages.len(), shipped.tracking_number.as_str()), (ShipStatus::Done, 2, "TRK-1"));
    assert_eq!(db.qty_at(milk, Some(wh), Some("L-SOON"), Some("B-10")), 0.0);
    assert_eq!(db.qty_at(milk, Some(wh), Some("L-LATE"), Some("A-2")), 2.0);
    // The third order ships what was picked for it; the rest is its back order.
    let third_dn = db.deliveries.iter().find(|d| d.sales_order_id == Some(third)).unwrap().id;
    floor(&mut db, WarehouseAction::Ship { delivery_id: third_dn, carrier: String::new(), tracking_number: String::new() });
    assert_eq!(db.so_progress(db.get::<SalesOrder>(third).unwrap())[0].open(), 2.0);
    assert_eq!(db.qty_at(milk, Some(wh), None, None), 0.0);
    assert_sound(&db);
}

#[test]
fn a_bin_is_counted_by_scanning() {
    let (mut db, _, _) = new_company();
    let wh = db.warehouses[0].id;
    let bolt = scanned_product(&mut db, "BOLT", "Tools", "None");
    let nut = scanned_product(&mut db, "NUT", "Tools", "None");
    stock_in(&mut db, bolt, 10.0, "", "", "A-1");
    stock_in(&mut db, nut, 4.0, "", "", "A-1");
    stock_in(&mut db, nut, 6.0, "", "", "B-1");
    let count = floor(&mut db, WarehouseAction::StartCount { warehouse_id: wh, bin: "A-1".into() }).id.unwrap();
    assert_eq!(db.get::<StockCount>(count).unwrap().lines.len(), 2, "what the bin holds");
    let item = |bin: &str, quantity: f64| WarehouseAction::CountItem { count_id: count, code: "400BOLT".into(), lot: String::new(), bin: bin.into(), quantity };
    floor(&mut db, item("", 12.0));
    floor(&mut db, item("a-1", 9.0));
    let why = refused(&mut db, "admin", Command::Warehouse { action: item("B-1", 1.0) });
    assert!(why.contains("A-1"), "{why}");
    floor(&mut db, WarehouseAction::FinishCount { count_id: count, missing_are_zero: true });
    assert_eq!(db.qty_at(bolt, Some(wh), None, Some("A-1")), 9.0, "the last count holds");
    assert_eq!(db.qty_at(nut, Some(wh), None, Some("A-1")), 0.0, "not found: none");
    assert_eq!(db.qty_at(nut, Some(wh), None, Some("B-1")), 6.0, "other bins stay as they are");
    assert_stock_value(&db, 30.0);
}

#[test]
fn returns_are_inspected_into_quarantine_and_released() {
    let (mut db, customer, _) = new_company();
    let wh = db.warehouses[0].id;
    let bolt = scanned_product(&mut db, "BOLT", "Tools", "None");
    stock_in(&mut db, bolt, 5.0, "", "", "A-1");
    let order = confirmed_order(&mut db, customer, bolt, 3.0, 10.0);
    run(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    let invoice = run(&mut db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    let back = |quantity: f64| json!({"customer_id": customer, "invoice_id": invoice, "date": TODAY, "restock": false,
        "lines": [{"product_id": bolt, "quantity": quantity, "unit_price": 10.0, "tax_rate": 19.0}]});
    let first = save(&mut db, "admin", EntityKind::ReturnOrder, back(2.0));
    let number = db.get::<ReturnOrder>(first).unwrap().number.clone();
    assert_eq!(db.scan(&number, &ScanContext::default()), ScanHit::Document { kind: EntityKind::ReturnOrder, id: first });
    floor(&mut db, WarehouseAction::InspectReturn { return_id: first, disposition: ReturnDisposition::Quarantine, bin: String::new() });
    assert_eq!(db.quarantined(bolt, Some(wh)), 2.0);
    assert_eq!(db.usable(bolt, Some(wh)), 2.0, "goods in quarantine cannot be used");
    let release = |restock: bool| WarehouseAction::ReleaseReturn { return_id: first, restock, bin: "A-1".into() };
    floor(&mut db, release(true));
    assert_eq!((db.quarantined(bolt, Some(wh)), db.qty_at(bolt, Some(wh), None, Some("A-1"))), (0.0, 4.0));
    refused(&mut db, "admin", Command::Warehouse { action: release(true) });
    // Another one is scrapped after waiting in quarantine.
    let second = save(&mut db, "admin", EntityKind::ReturnOrder, back(1.0));
    floor(&mut db, WarehouseAction::InspectReturn { return_id: second, disposition: ReturnDisposition::Quarantine, bin: String::new() });
    floor(&mut db, WarehouseAction::ReleaseReturn { return_id: second, restock: false, bin: String::new() });
    assert_eq!((db.on_hand(bolt, None), db.quarantined(bolt, Some(wh))), (4.0, 0.0));
    assert_stock_value(&db, 8.0);
}

#[test]
fn warehouse_mode_is_for_the_warehouse_and_purchasing() {
    let mut db = demo();
    let product = stocked_product(&db, 1.0);
    let vendor = db.vendors[0].id;
    let po = sent_po(&mut db, vendor, product.id, 2.0, 1.0);
    let start = || Command::Warehouse { action: WarehouseAction::StartReceipt { purchase_order_id: po } };
    refused(&mut db, "lukas", start());
    run(&mut db, "lea", start());
    let wh = db.warehouses[0].id;
    let put = Command::Warehouse {
        action: WarehouseAction::PutAway { warehouse_id: wh, product_id: product.id, lot: String::new(), from_bin: String::new(), to_bin: "X-1".into(), quantity: 1.0 },
    };
    refused(&mut db, "paul", put);
}

// ───────────────────────── bank accounts and credit in other currencies ─────────────────────────

/// A bank account in US dollars (code `USD`, ledger account 1060) besides the main one in euros.
fn with_dollar_account(db: &mut Database) {
    save(db, "admin", EntityKind::Account, json!({"code": "1060", "name": "Dollar account", "kind": "Asset"}));
    change_settings(db, |s| {
        s.finance.bank_accounts.push(BankAccount { code: "USD".into(), name: "Dollar account".into(), currency: "usd".into(), account: "1060".into(), default: false, ..Default::default() })
    });
}

fn pay_from(bank: &str, invoice_id: Option<Id>, bill_id: Option<Id>, amount: f64, date: &str) -> Command {
    fin(FinanceAction::PayDocument { invoice_id, bill_id, amount, date: date.into(), bank_account: bank.into(), reference: String::new(), rest: ItemRest::Open, amount_company: 0.0 })
}

#[test]
fn a_dollar_account_pays_dollar_documents_and_is_revalued() {
    let (mut db, customer, vendor) = fx_company();
    with_dollar_account(&mut db);
    assert_eq!(db.settings.finance.bank_accounts.last().unwrap().currency, "USD");
    // Paid into the dollar account on the day of the invoice: 1,190.00 dollars, 1,071.00 euros.
    let inv = usd_invoice(&mut db, customer);
    run(&mut db, "admin", pay_from("USD", Some(inv), None, 1190.0, "2026-12-05"));
    assert_eq!(db.get::<Invoice>(inv).unwrap().status, InvoiceStatus::Paid);
    let p = db.payments.iter().find(|p| p.invoice_id == Some(inv)).unwrap();
    assert_eq!((p.currency.as_str(), p.bank_account.as_str()), ("USD", "USD"));
    assert!(util::same_amount(p.amount_company, 1071.0));
    let (own, books) = db.bank_balances("USD", None);
    assert!(util::same_amount(own, 1190.0) && util::same_amount(books, 1071.0), "{own} {books}");
    assert!(util::same_amount(balance(&db, "1000"), 0.0), "the euro account is not touched");
    // A bill in dollars paid from it today at 0.92: 109.48 euros for 107.10 booked, a loss.
    let bill = fin_bill(&mut db, vendor, 100.0, json!({"currency": "USD", "date": "2026-12-05"}));
    run(&mut db, "admin", pay_from("USD", None, Some(bill), 119.0, TODAY));
    assert!(util::same_amount(balance(&db, "6860"), 2.38));
    assert!(util::same_amount(balance(&db, "2000"), 0.0));
    // Documents in euros are paid from an account in euros.
    let eur = fin_invoice(&mut db, customer, 100.0, json!({}));
    let e = refused(&mut db, "admin", pay_from("USD", Some(eur), None, 119.0, TODAY));
    assert!(e.contains("USD only"), "{e}");
    // Only payments and statement lines post to its ledger account.
    let (ledger, income) = (db.acct("1060").unwrap(), db.acct("4900").unwrap());
    let je = save(&mut db, "admin", EntityKind::JournalEntry, json!({"date": TODAY, "memo": "By hand", "lines": [{"account_id": ledger, "debit": 10.0}, {"account_id": income, "credit": 10.0}]}));
    let e = refused(&mut db, "admin", Command::PostJournal { id: je });
    assert!(e.contains("payments and bank statement lines"), "{e}");
    // The default account stays in euros; an account with payments keeps its currency.
    let mut s = db.settings.clone();
    for b in s.finance.bank_accounts.iter_mut() {
        b.default = b.code == "USD";
    }
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings: s });
    assert!(e.contains("default"), "{e}");
    let mut s = db.settings.clone();
    s.finance.bank_accounts.last_mut().unwrap().currency = "GBP".into();
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings: s });
    assert!(e.contains("its currency stays"), "{e}");
    // A statement in dollars is imported into the dollar account only.
    let xml = r#"<Document><BkToCstmrStmt><Stmt><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id><Ccy>USD</Ccy></Acct><Ntry><Amt Ccy="USD">10.00</Amt><CdtDbtInd>CRDT</CdtDbtInd><BookgDt><Dt>2026-12-11</Dt></BookgDt><AddtlNtryInf>Interest</AddtlNtryInf></Ntry></Stmt></BkToCstmrStmt></Document>"#;
    let import = |bank: &str| fin(FinanceAction::ImportStatement { bank_account: bank.into(), format: StatementFormat::Camt053, content: xml.into(), profile: None });
    let e = refused(&mut db, "admin", import(""));
    assert!(e.contains("Choose the bank account in USD"), "{e}");
    run(&mut db, "admin", import("USD"));
    let line = db.bank_transactions.iter().find(|t| t.bank_account == "USD").unwrap().id;
    // Booked to an account: 10.00 dollars are 9.20 euros.
    run(&mut db, "admin", fin(FinanceAction::SettleBankLine { id: line, items: vec![], rest: LineRest::Account, account: "4900".into(), tax_code: String::new(), customer_id: None }));
    let (own, books) = db.bank_balances("USD", None);
    assert!(util::same_amount(own, 1081.0) && util::same_amount(books, 970.72), "{own} {books}");
    // Revalued today: 1,081.00 dollars are 994.52 euros, an unrealized
    // (valuation) gain, as of open items, that is not reversed.
    let out = run(&mut db, "admin", fin(FinanceAction::RevalueOpenItems { date: TODAY.into() }));
    assert!(out.message.contains("Bank accounts revalued"), "{}", out.message);
    assert!(util::same_amount(balance(&db, "4860"), 23.8));
    assert!(util::same_amount(balance(&db, "4850"), 0.0), "no realized difference");
    assert!(util::same_amount(balance(&db, "1060"), 994.52), "kept: not reversed the next day");
    assert!(!db.journal_entries.iter().any(|j| j.memo.contains("Reversal of revaluation")), "nothing reversed");
    let e = refused(&mut db, "admin", fin(FinanceAction::RevalueOpenItems { date: TODAY.into() }));
    assert!(e.contains("already"), "{e}");
    // A payment reversed: its dollars and its loss go back.
    let paid = db.payments.iter().find(|p| p.bill_id == Some(bill)).unwrap().id;
    run(&mut db, "admin", fin(FinanceAction::ReversePayment { id: paid, date: String::new() }));
    let b = db.get::<Bill>(bill).unwrap();
    assert!(util::same_amount(b.open_amount(), 119.0) && util::same_amount(b.open_company(), 107.1));
    assert!(util::same_amount(balance(&db, "6860"), 0.0));
    let (own, books) = db.bank_balances("USD", None);
    assert!(util::same_amount(own, 1200.0) && util::same_amount(books, 1104.0), "{own} {books}");
    assert_sound(&db);
}

#[test]
fn dollar_statement_lines_pay_dollar_invoices_and_keep_dollar_credit() {
    let (mut db, customer, _) = fx_company();
    with_dollar_account(&mut db);
    let inv = usd_invoice(&mut db, customer);
    let eur = fin_invoice(&mut db, customer, 100.0, json!({}));
    let line = |db: &mut Database, amount: f64, text: &str| save(db, "admin", EntityKind::BankTransaction, json!({"date": TODAY, "description": text, "amount": amount, "bank_account": "USD"}));
    let item = |invoice_id: Id, amount: f64| SettleItem { invoice_id: Some(invoice_id), bill_id: None, amount, rest: ItemRest::Open };
    let settle = |id: Id, items: Vec<SettleItem>, rest: LineRest| fin(FinanceAction::SettleBankLine { id, items, rest, account: String::new(), tax_code: String::new(), customer_id: Some(customer) });
    // Dollars do not pay an invoice in euros.
    let l = line(&mut db, 119.0, "Invoice in euros");
    let e = refused(&mut db, "admin", settle(l, vec![item(eur, 119.0)], LineRest::None));
    assert!(e.contains("USD only"), "{e}");
    // Half the invoice: 595.00 dollars, 547.40 euros at 0.92, for half its booked 1,071.00.
    let half = line(&mut db, 595.0, "First half");
    run(&mut db, "admin", settle(half, vec![item(inv, 595.0)], LineRest::None));
    let i = db.get::<Invoice>(inv).unwrap();
    assert_eq!(i.status, InvoiceStatus::Partial);
    assert!(util::same_amount(i.paid_company, 535.5));
    assert!(util::same_amount(balance(&db, "4850"), 11.9));
    // The rest, and 200.00 dollars more kept as the customer's credit in dollars (184.00 euros).
    let more = line(&mut db, 795.0, "Rest and advance");
    run(&mut db, "admin", settle(more, vec![item(inv, 595.0)], LineRest::Unapplied));
    assert_eq!(db.get::<Invoice>(inv).unwrap().status, InvoiceStatus::Paid);
    let credit = db.payments.iter().find(|p| p.invoice_id.is_none() && p.customer_id == Some(customer)).unwrap().clone();
    assert_eq!(credit.currency, "USD");
    assert!(util::same_amount(credit.amount, 200.0) && util::same_amount(credit.amount_company, 184.0));
    assert!(util::same_amount(balance(&db, "2150"), 184.0));
    // Credit in dollars settles invoices in dollars only.
    let e = refused(&mut db, "admin", fin(FinanceAction::ApplyCustomerCredit { payment_id: credit.id, invoice_id: eur, amount: 0.0 }));
    assert!(e.contains("cannot settle"), "{e}");
    // Booked at 0.92, set against an invoice booked at 0.90: 184.00 for 180.00, a gain of 4.00.
    let second = usd_invoice(&mut db, customer);
    run(&mut db, "admin", fin(FinanceAction::ApplyCustomerCredit { payment_id: credit.id, invoice_id: second, amount: 0.0 }));
    let s = db.get::<Invoice>(second).unwrap();
    assert!(util::same_amount(s.paid, 200.0) && util::same_amount(s.paid_company, 180.0));
    assert!(util::same_amount(balance(&db, "4850"), 27.8));
    assert!(util::same_amount(balance(&db, "2150"), 0.0));
    let (own, books) = db.bank_balances("USD", None);
    assert!(util::same_amount(own, 1390.0) && util::same_amount(books, 1278.8), "{own} {books}");
    assert_sound(&db);
}

#[test]
fn a_euro_line_settles_the_part_of_a_dollar_invoice_it_is_worth() {
    let (mut db, customer, _) = fx_company();
    let inv = usd_invoice(&mut db, customer);
    let item = |amount: f64| SettleItem { invoice_id: Some(inv), bill_id: None, amount, rest: ItemRest::Open };
    let settle = |line: Id, amount: f64| fin(FinanceAction::SettleBankLine { id: line, items: vec![item(amount)], rest: LineRest::None, account: String::new(), tax_code: String::new(), customer_id: None });
    // 547.40 euros at today's 0.92 are 595.00 dollars: half the invoice, the rest stays open.
    let line = bank_line(&mut db, 547.4, "First half");
    run(&mut db, "admin", settle(line, 547.4));
    let i = db.get::<Invoice>(inv).unwrap();
    assert_eq!(i.status, InvoiceStatus::Partial);
    assert!(util::same_amount(i.paid, 595.0) && util::same_amount(i.paid_company, 535.5), "{} {}", i.paid, i.paid_company);
    assert!(util::same_amount(balance(&db, "4850"), 11.9));
    // More than the rest is worth: all that is open, the difference is the gain.
    let line = bank_line(&mut db, 550.0, "Second half");
    run(&mut db, "admin", settle(line, 550.0));
    let i = db.get::<Invoice>(inv).unwrap();
    assert_eq!(i.status, InvoiceStatus::Paid);
    assert!(util::same_amount(i.paid_company, 1071.0));
    assert!(util::same_amount(balance(&db, "4850"), 26.4));
    assert!(util::same_amount(balance(&db, "1100"), 0.0));
    assert!(util::same_amount(balance(&db, "1000"), 1097.4));
    assert_sound(&db);
}

#[test]
fn vendor_credit_notes_in_pounds_settle_at_their_rate_and_book_the_difference() {
    let (mut db, _, vendor) = fx_company();
    // 119.00 pounds at 1.20: 142.80 euros.
    let first = fin_bill(&mut db, vendor, 100.0, json!({"currency": "GBP", "date": "2026-12-05"}));
    // A credit note in dollars does not credit a bill in pounds.
    let wrong = save(&mut db, "admin", EntityKind::Bill, json!({"vendor_id": vendor, "date": TODAY, "vendor_reference": "CN-USD", "currency": "USD", "credit_note": true, "credits_bill_id": first, "lines": [service_line(10.0)]}));
    let e = refused(&mut db, "admin", Command::PostBill { id: wrong });
    assert!(e.contains("enter the credit note in GBP"), "{e}");
    // 214.20 pounds credited at the bill's 1.20: 119.00 settle it, 95.20 (114.24 euros) are kept.
    let credit = fin_bill(&mut db, vendor, 180.0, json!({"currency": "GBP", "credit_note": true, "credits_bill_id": first}));
    let c = db.get::<Bill>(credit).unwrap().clone();
    assert_eq!((c.exchange_rate, c.status), (1.2, InvoiceStatus::Partial));
    assert!(util::same_amount(c.company_total, 257.04) && util::same_amount(c.paid_company, 142.8), "{c:?}");
    assert!(util::same_amount(c.credit_left(), 95.2));
    assert_eq!(db.get::<Bill>(first).unwrap().status, InvoiceStatus::Paid);
    assert!(util::same_amount(balance(&db, "2000"), 0.0));
    assert!(util::same_amount(balance(&db, "1450"), 114.24));
    assert_sound(&db);
    // Set against a bill booked at 1.25: 47.60 pounds of credit worth 57.12 settle 59.50, a gain.
    let second = fin_bill(&mut db, vendor, 40.0, json!({"currency": "GBP"}));
    let out = run(&mut db, "admin", Command::SettleVendorCredit { id: credit, refund: false, bank: String::new() });
    assert!(out.message.contains("exchange gain 2.38"), "{}", out.message);
    assert_eq!(db.get::<Bill>(second).unwrap().status, InvoiceStatus::Paid);
    assert!(util::same_amount(balance(&db, "2000"), 0.0));
    assert!(util::same_amount(balance(&db, "1450"), 57.12));
    assert!(util::same_amount(balance(&db, "4850"), 2.38));
    assert_sound(&db);
    // The rest paid back today at 1.25: 59.50 euros for 57.12 booked.
    run(&mut db, "admin", Command::SettleVendorCredit { id: credit, refund: true, bank: String::new() });
    assert_eq!(db.get::<Bill>(credit).unwrap().status, InvoiceStatus::Paid);
    assert!(util::same_amount(balance(&db, "1450"), 0.0));
    assert!(util::same_amount(balance(&db, "1000"), 59.5));
    assert!(util::same_amount(balance(&db, "4850"), 4.76));
    refused(&mut db, "admin", Command::SettleVendorCredit { id: credit, refund: true, bank: String::new() });
    assert_sound(&db);
}

#[test]
fn a_company_in_dollars_pays_euro_bills_by_sepa_from_its_euro_account() {
    let (mut db, _, vendor) = fin_company();
    save(&mut db, "admin", EntityKind::Account, json!({"code": "1060", "name": "Euro account", "kind": "Asset"}));
    change_settings(&mut db, |s| {
        s.currency = "USD".into();
        s.currencies.currencies = vec!["EUR".into()];
        s.currencies.rates = parse_rates("date;currency;rate\n2026-12-01;EUR;1,10").unwrap();
        s.finance.bank_accounts.push(BankAccount {
            code: "EURO".into(),
            name: "Euro account".into(),
            currency: "EUR".into(),
            account: "1060".into(),
            iban: "DE89370400440532013000".into(),
            default: false,
            ..Default::default()
        });
    });
    let mut v = serde_json::to_value(db.get::<Vendor>(vendor).unwrap()).unwrap();
    v["iban"] = json!("DE02 1203 0000 0000 2020 51");
    save(&mut db, "admin", EntityKind::Vendor, v);
    let bill = fin_bill(&mut db, vendor, 100.0, json!({"currency": "EUR", "due_date": "2026-12-20"}));
    let dollars = fin_bill(&mut db, vendor, 50.0, json!({"due_date": "2026-12-20"}));
    let rows = db.payment_proposal(TODAY, "2026-12-31");
    let row = |id: Id| rows.iter().find(|r| r.bill_id == id).unwrap();
    assert!(row(bill).problem.is_empty(), "{}", row(bill).problem);
    assert!(row(dollars).problem.contains("euros only"), "{}", row(dollars).problem);
    let now = format!("{TODAY}T10:00:00");
    let e = db.sepa_vendor_payments(&[bill], TODAY, "", &now).unwrap_err();
    assert!(e.contains("euros only") && e.contains("USD"), "{e}");
    let xml = db.sepa_vendor_payments(&[bill], TODAY, "EURO", &now).unwrap();
    assert!(xml.contains("<InstdAmt Ccy=\"EUR\">119.00</InstdAmt>") && xml.contains("DE89370400440532013000"), "{xml}");
    assert!(db.sepa_vendor_payments(&[dollars], TODAY, "EURO", &now).is_err());
    refused(&mut db, "admin", fin(FinanceAction::RecordPaymentRun { bill_ids: vec![bill], date: TODAY.into(), bank_account: String::new() }));
    run(&mut db, "admin", fin(FinanceAction::RecordPaymentRun { bill_ids: vec![bill], date: TODAY.into(), bank_account: "EURO".into() }));
    assert_eq!(db.get::<Bill>(bill).unwrap().status, InvoiceStatus::Paid);
    // 119.00 euros left the euro account: 130.90 dollars in the books, as booked.
    let (own, books) = db.bank_balances("EURO", None);
    assert!(util::same_amount(own, -119.0) && util::same_amount(books, -130.9), "{own} {books}");
    assert!(util::same_amount(balance(&db, "2000"), 59.5));
    assert_sound(&db);
}

// ── production: routings, work centers, capacity and costing ──

/// A part (10.00) in stock, a product made of two of them, a cutting center
/// (60.00 an hour, 8 hours Monday to Friday), an assembly center (30.00 an
/// hour) and a routing: cut (60 minutes setup, 30 a unit) and assemble (60
/// a unit, with a quality check). Returns (part, made, bom, routing).
fn prod_factory(db: &mut Database) -> (Id, Id, Id, Id) {
    let part = new_product(db, "PART", "Stockable", 10.0);
    let made = new_product(db, "MADE", "Stockable", 0.0);
    adjust_stock(db, part, 100.0, 10.0);
    let bom = new_bom(db, made, &[(part, 2.0)]);
    let week = |code: &str, machine: f64, labour: f64| {
        json!({"code": code, "name": code, "mon": 8.0, "tue": 8.0, "wed": 8.0, "thu": 8.0, "fri": 8.0, "machines": 1, "efficiency_pct": 100.0, "machine_rate": machine, "labor_rate": labour})
    };
    let cut = save(db, "admin", EntityKind::WorkCenter, week("CUT", 60.0, 0.0));
    let assy = save(db, "admin", EntityKind::WorkCenter, week("ASSY", 0.0, 30.0));
    let routing = json!({"bom_id": bom, "operations": [
        {"name": "Cut", "work_center_id": cut, "setup_minutes": 60.0, "run_minutes": 30.0},
        {"name": "Assemble", "work_center_id": assy, "run_minutes": 60.0, "quality_check": true},
    ]});
    let routing = save(db, "admin", EntityKind::Routing, routing);
    (part, made, bom, routing)
}

fn prod_report(work_order_id: Id, operation: usize, setup: f64, run_min: f64, good: f64, scrap: f64, finish: bool) -> Command {
    let report = OperationReport { setup_minutes: setup, run_minutes: run_min, good, scrap, finish, ..Default::default() };
    Command::Production { action: ProductionAction::ReportOperation { work_order_id, operation, report } }
}

fn prod_order(db: &Database, id: Id) -> WorkOrder {
    db.get::<WorkOrder>(id).unwrap().clone()
}

#[test]
fn a_routed_work_order_costs_its_operations_and_posts_the_variance() {
    let mut db = Database::fresh(TODAY);
    let (part, made, bom, routing) = prod_factory(&mut db);
    let id = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 4.0, "planned_date": TODAY}));
    run(&mut db, "admin", Command::StartWorkOrder { id });
    let wo = prod_order(&db, id);
    assert_eq!((wo.routing_id, wo.operations.len()), (Some(routing), 2));
    // Standard a unit: materials 20 + run 30 (cut) + 30 (assembly) + setup 60 over 4 units.
    assert!(util::same_amount(wo.standard_cost, 95.0) && util::same_amount(wo.standard_material, 20.0), "{} {}", wo.standard_cost, wo.standard_material);
    assert_eq!((wo.operations[0].status, wo.operations[1].status), (OpStatus::Ready, OpStatus::Waiting));

    // Assembly waits for cut units; nobody reports more than came in.
    refused(&mut db, "admin", prod_report(id, 1, 0.0, 60.0, 1.0, 0.0, false));
    let why = refused(&mut db, "admin", prod_report(id, 0, 0.0, 30.0, 5.0, 0.0, false));
    assert!(why.contains("reported already"), "{why}");

    run(&mut db, "admin", Command::Production { action: ProductionAction::StartOperation { work_order_id: id, operation: 0 } });
    run(&mut db, "admin", prod_report(id, 0, 60.0, 120.0, 4.0, 0.0, false));
    assert!(util::same_amount(db.wip_balance(&wo.number), 180.0), "time absorbed into work in progress");
    assert_eq!(prod_order(&db, id).operations[1].status, OpStatus::Ready);

    // Partial completion: two good units of the last operation go into stock at standard.
    run(&mut db, "admin", prod_report(id, 1, 0.0, 120.0, 2.0, 0.0, false));
    assert_eq!((db.on_hand(made, None), db.on_hand(part, None)), (2.0, 96.0));
    assert!(util::same_amount(db.wip_balance(&wo.number), 180.0 + 60.0 + 40.0 - 190.0));
    assert_stock_value(&db, 960.0 + 190.0);

    // The rest: one good, one scrapped; the operation is done and asks for an inspection.
    run(&mut db, "admin", prod_report(id, 1, 0.0, 150.0, 1.0, 1.0, true));
    let wo = prod_order(&db, id);
    assert_eq!((wo.produced, wo.scrapped, wo.operations[1].status), (3.0, 1.0, OpStatus::Done));
    assert_eq!(db.inspections.iter().filter(|q| q.work_order_id == Some(id)).count(), 1);
    assert!(util::same_amount(db.wip_balance(&wo.number), 110.0));

    run(&mut db, "admin", Command::CompleteWorkOrder { id, at_standard: false });
    let wo = prod_order(&db, id);
    assert_eq!((wo.status, db.on_hand(made, None)), (WoStatus::Done, 3.0));
    assert!(util::same_amount(db.wip_balance(&wo.number), 0.0), "nothing is left in work in progress");
    let c = db.wo_costs(id).unwrap();
    // Actual: materials of 4 units (80) and 315 of time; standard: 3 good units at 95.
    assert!(util::same_amount(c.actual_total, 395.0) && util::same_amount(c.standard_total, 285.0), "{c:?}");
    assert!(util::same_amount(c.variance, 110.0) && util::same_amount(c.posted_variance, 110.0), "dearer than planned: a debit");
    assert!(util::same_amount(balance(&db, "5300"), 110.0));
    assert!(util::same_amount(balance(&db, "1250"), 0.0));
    assert_stock_value(&db, 920.0 + 285.0);
    refused(&mut db, "admin", prod_report(id, 0, 1.0, 0.0, 0.0, 0.0, false));
}

#[test]
fn completing_confirms_what_was_not_reported_at_standard() {
    let mut db = Database::fresh(TODAY);
    let (_, made, bom, _) = prod_factory(&mut db);
    let id = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 2.0}));
    // Nothing reported: not without saying that all ran at standard times.
    assert!(db.completes_at_standard(id, TODAY));
    let why = refused(&mut db, "admin", Command::CompleteWorkOrder { id, at_standard: false });
    assert!(why.contains("No operations") && why.contains("standard"), "{why}");
    assert_eq!(prod_order(&db, id).status, WoStatus::Planned, "not started silently");
    // Completing a planned order starts it on its routing first.
    run(&mut db, "admin", Command::CompleteWorkOrder { id, at_standard: true });
    let wo = prod_order(&db, id);
    assert!(wo.is_routed() && wo.operations.iter().all(|o| o.status == OpStatus::Done));
    assert!(!db.completes_at_standard(id, TODAY));
    assert_eq!((wo.status, wo.produced, db.on_hand(made, None)), (WoStatus::Done, 2.0, 2.0));
    // Exactly as planned: no variance, and work in progress is empty.
    let c = db.wo_costs(id).unwrap();
    assert!(util::same_amount(c.variance, 0.0) && util::same_amount(db.wip_balance(&wo.number), 0.0), "{c:?}");
    assert!(util::same_amount(balance(&db, "5300"), 0.0));
    assert_sound(&db);
}

#[test]
fn cheaper_than_standard_is_a_credit_variance() {
    let mut db = Database::fresh(TODAY);
    let (_, _, bom, _) = prod_factory(&mut db);
    let id = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 4.0}));
    run(&mut db, "admin", Command::StartWorkOrder { id });
    // No setup and half the time: cut 60 instead of 180 minutes, assembly 120 instead of 240.
    run(&mut db, "admin", prod_report(id, 0, 0.0, 60.0, 4.0, 0.0, true));
    run(&mut db, "admin", prod_report(id, 1, 0.0, 120.0, 4.0, 0.0, true));
    run(&mut db, "admin", Command::CompleteWorkOrder { id, at_standard: false });
    let c = db.wo_costs(id).unwrap();
    // Standard 4 × 95 = 380; actual 80 + 60 + 60 = 200.
    assert!(util::same_amount(c.variance, -180.0) && util::same_amount(balance(&db, "5300"), -180.0), "{c:?}");
    assert!(util::same_amount(db.wip_balance(&prod_order(&db, id).number), 0.0));
    assert_sound(&db);
}

#[test]
fn work_orders_without_a_routing_complete_as_before() {
    let mut db = Database::fresh(TODAY);
    let (part, made, bom, routing) = prod_factory(&mut db);
    let other = new_product(&mut db, "PLAIN", "Stockable", 0.0);
    let plain_bom = new_bom(&mut db, other, &[(part, 1.0)]);
    let plain = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": plain_bom, "quantity": 3.0}));
    // Started before its product had a routing: it stays a one-step order.
    let routed_bom = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 1.0}));
    let mut r = db.get_value(EntityKind::Routing, routing).unwrap();
    r["valid_from"] = json!("2027-01-01");
    run(&mut db, "admin", Command::Save { kind: EntityKind::Routing, record: r });
    run(&mut db, "admin", Command::StartWorkOrder { id: routed_bom });
    for id in [plain, routed_bom] {
        run(&mut db, "admin", Command::CompleteWorkOrder { id, at_standard: false });
        let wo = prod_order(&db, id);
        assert!(!wo.is_routed() && wo.status == WoStatus::Done, "{}", wo.number);
    }
    assert_eq!((db.on_hand(other, None), db.on_hand(made, None), db.on_hand(part, None)), (3.0, 1.0, 95.0));
    assert!(db.journal_entries.iter().all(|j| j.source != PRODUCTION_SOURCE), "no production postings");
    assert_stock_value(&db, 1000.0);
}

#[test]
fn routings_in_use_get_a_new_revision_instead_of_a_change() {
    let mut db = Database::fresh(TODAY);
    let (_, _, bom, routing) = prod_factory(&mut db);
    let first = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 1.0}));
    run(&mut db, "admin", Command::StartWorkOrder { id: first });
    let mut r = db.get_value(EntityKind::Routing, routing).unwrap();
    r["operations"][0]["run_minutes"] = json!(10.0);
    let why = refused(&mut db, "admin", Command::Save { kind: EntityKind::Routing, record: r.clone() });
    assert!(why.contains("new revision"), "{why}");
    // The same operations as a new revision.
    r["id"] = json!(0);
    r["revision"] = json!(0);
    let rev2 = save(&mut db, "admin", EntityKind::Routing, r);
    assert_eq!(db.get::<Routing>(rev2).unwrap().revision, 2);
    let second = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 1.0}));
    run(&mut db, "admin", Command::StartWorkOrder { id: second });
    assert_eq!(prod_order(&db, second).routing_id, Some(rev2));
    assert_eq!(prod_order(&db, first).operations[0].step.run_minutes, 30.0, "the started order keeps its operations");
    // A started order keeps its routing and quantity.
    let cmd = edited(&db, EntityKind::WorkOrder, first, "quantity", json!(9.0));
    run(&mut db, "admin", cmd);
    assert_eq!(prod_order(&db, first).quantity, 1.0);
    assert_sound(&db);
}

#[test]
fn bills_of_materials_in_use_get_a_new_revision_too() {
    let mut db = Database::fresh(TODAY);
    let (part, _, bom, _) = prod_factory(&mut db);
    let first = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 1.0}));
    run(&mut db, "admin", Command::StartWorkOrder { id: first });
    // The order started with revision 1, which stays as it is.
    let mut b = db.get_value(EntityKind::Bom, bom).unwrap();
    assert_eq!(b["revision"], json!(1));
    b["components"] = json!([{"product_id": part, "quantity": 3.0}]);
    let why = refused(&mut db, "admin", Command::Save { kind: EntityKind::Bom, record: b.clone() });
    assert!(why.contains("new revision"), "{why}");
    // A new revision from today: orders that start from today on take it.
    b["id"] = json!(0);
    b["revision"] = json!(0);
    b["valid_from"] = json!(TODAY);
    let rev2 = save(&mut db, "admin", EntityKind::Bom, b.clone());
    assert_eq!(db.get::<Bom>(rev2).unwrap().revision, 2);
    assert!(db.get::<Bom>(rev2).unwrap().title().contains("rev. 2"));
    let second = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 1.0}));
    run(&mut db, "admin", Command::StartWorkOrder { id: second });
    let wo = prod_order(&db, second);
    // The routing of revision 1 fits revision 2 too; materials: 3 parts at 10.00.
    assert_eq!(wo.bom_id, Some(rev2));
    assert!(wo.is_routed() && util::same_amount(wo.standard_material, 30.0), "{}", wo.standard_material);
    let first_wo = prod_order(&db, first);
    assert!(first_wo.bom_id == Some(bom) && util::same_amount(first_wo.standard_material, 20.0), "the started order keeps its revision");
    // A revision valid from a later day waits for it.
    b["valid_from"] = json!("2027-03-01");
    b["components"] = json!([{"product_id": part, "quantity": 1.0}]);
    let rev3 = save(&mut db, "admin", EntityKind::Bom, b);
    assert_eq!(db.get::<Bom>(rev3).unwrap().revision, 3);
    let third = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 1.0}));
    run(&mut db, "admin", Command::StartWorkOrder { id: third });
    assert_eq!(prod_order(&db, third).bom_id, Some(rev2));
    assert_sound(&db);
}

#[test]
fn yield_raises_materials_and_run_time_but_not_setup() {
    let mut db = Database::fresh(TODAY);
    let (_, _, bom, routing) = prod_factory(&mut db);
    // Cutting loses half its units: two units are cut for each good one.
    let mut r = db.get_value(EntityKind::Routing, routing).unwrap();
    r["operations"][0]["yield_pct"] = json!(50.0);
    run(&mut db, "admin", Command::Save { kind: EntityKind::Routing, record: r });
    let b = db.get::<Bom>(bom).unwrap().clone();
    let steps = db.get::<Routing>(routing).unwrap().operations.clone();
    let c = db.standard_of(&b, &steps, 4.0);
    // Materials of two units (20 each); cutting two units (30 each) and
    // assembling the good one (30); setup (60) once for the lot of 4 good units.
    assert!(util::same_amount(c.material, 40.0), "{c:?}");
    assert!(util::same_amount(c.conversion, 60.0 + 30.0 + 15.0), "{c:?}");
    assert!(util::same_amount(c.unit, 145.0), "{c:?}");
}

#[test]
fn cancelling_a_routed_work_order_writes_off_its_work_in_progress() {
    let mut db = Database::fresh(TODAY);
    let (_, _, bom, _) = prod_factory(&mut db);
    let id = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 2.0}));
    run(&mut db, "admin", Command::StartWorkOrder { id });
    run(&mut db, "admin", prod_report(id, 0, 60.0, 30.0, 1.0, 1.0, false));
    let number = prod_order(&db, id).number;
    // 90 minutes at 60.00 and the materials of the scrapped unit.
    assert!(util::same_amount(db.wip_balance(&number), 90.0 + 20.0));
    run(&mut db, "admin", Command::Cancel { kind: EntityKind::WorkOrder, id });
    assert_eq!(prod_order(&db, id).status, WoStatus::Cancelled);
    assert!(util::same_amount(db.wip_balance(&number), 0.0) && util::same_amount(balance(&db, "5300"), 110.0));
    assert_stock_value(&db, 980.0);
}

#[test]
fn production_is_planned_within_capacity_around_holidays() {
    let mut db = Database::fresh(TODAY); // a Sunday
    let (_, _, bom, routing) = prod_factory(&mut db);
    // One operation of an hour a unit on the cutting center.
    let mut r = db.get_value(EntityKind::Routing, routing).unwrap();
    let cut = r["operations"][0]["work_center_id"].clone();
    r["operations"] = json!([{"name": "Cut", "work_center_id": cut, "run_minutes": 60.0}]);
    run(&mut db, "admin", Command::Save { kind: EntityKind::Routing, record: r });
    save(&mut db, "admin", EntityKind::Holiday, json!({"date": "2026-12-15", "name": "Plant closed"}));
    save(&mut db, "admin", EntityKind::Holiday, json!({"date": "2026-12-16", "name": "Inventory", "half_day": true}));
    let big = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 20.0, "planned_date": TODAY}));
    let small = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 4.0, "planned_date": TODAY}));

    let plan = db.production_plan(TODAY);
    let ends = |id: Id| plan.orders.iter().find(|o| o.work_order_id == id).map(|o| (o.ops[0].start.clone(), o.end())).unwrap();
    // 20 hours: Monday 8, Tuesday closed, Wednesday 4, Thursday 8.
    assert_eq!(ends(big), ("2026-12-14".to_string(), "2026-12-17".to_string()));
    // The next order gets the hours left: Friday.
    assert_eq!(ends(small), ("2026-12-18".to_string(), "2026-12-18".to_string()));

    let board = db.capacity_board(TODAY, "2026-12-14", 7);
    let cells = &board.rows.iter().find(|r| r.name.contains("CUT")).unwrap().cells;
    let hours: Vec<(f64, f64)> = cells.iter().map(|c| (c.available, c.planned)).collect();
    assert_eq!(hours, vec![(8.0, 8.0), (0.0, 0.0), (4.0, 4.0), (8.0, 8.0), (8.0, 4.0), (0.0, 0.0), (0.0, 0.0)]);
    assert!(board.rows.iter().flat_map(|r| &r.cells).all(|c| c.planned <= c.available + 1e-9), "never more than available");
    let week = board.weeks();
    assert_eq!((week.days.len(), week.rows[0].cells[0].available), (1, week.rows[0].total().available));

    // Starting the order writes the planned days into its operations.
    run(&mut db, "admin", Command::StartWorkOrder { id: big });
    let op = &prod_order(&db, big).operations[0];
    assert_eq!((op.start_date.as_str(), op.end_date.as_str()), ("2026-12-14", "2026-12-17"));
    run(&mut db, "admin", Command::Production { action: ProductionAction::Reschedule });
    assert_sound(&db);
}

// ── Warehouse mode: split packages, transfers by lot and bin, new bins, returns ──

#[test]
fn a_delivery_line_is_split_over_several_packages() {
    let (mut db, customer, _) = new_company();
    let wh = db.warehouses[0].id;
    let bolt = scanned_product(&mut db, "BOLT", "Tools", "None");
    let nut = scanned_product(&mut db, "NUT", "Tools", "None");
    stock_in(&mut db, bolt, 10.0, "", "", "A-1");
    stock_in(&mut db, nut, 4.0, "", "", "A-2");
    let line = |product: Id, quantity: f64| json!({"product_id": product, "quantity": quantity, "unit_price": 1.0, "tax_rate": 19.0});
    let order = save(&mut db, "admin", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY, "lines": [line(bolt, 10.0), line(nut, 4.0)]}));
    run(&mut db, "admin", Command::ConfirmSalesOrder { id: order });
    let list = db.pick_list(&[order], wh).unwrap();
    let picks: Vec<PickedLine> = list
        .lines
        .iter()
        .flat_map(|l| {
            l.orders.iter().map(|o| PickedLine {
                sales_order_id: o.sales_order_id,
                order_line: o.order_line,
                product_id: l.product_id,
                lot: l.lot.clone(),
                bin: l.bin.clone(),
                quantity: o.quantity,
            })
        })
        .collect();
    floor(&mut db, WarehouseAction::Pick { warehouse_id: wh, picks });
    let dn = db.deliveries.iter().find(|d| d.sales_order_id == Some(order)).unwrap().clone();
    let bolts = dn.lines.iter().position(|l| l.product_id == Some(bolt)).unwrap() as u32;
    let nuts = dn.lines.iter().position(|l| l.product_id == Some(nut)).unwrap() as u32;
    let item = |line: u32, quantity: f64| PackedItem { line, quantity };
    // Ten bolts: six in the first box, four with the nuts in the second.
    let boxes = vec![
        Package { weight: 3.0, contents: vec![item(bolts, 6.0)], ..Default::default() },
        Package { weight: 2.5, contents: vec![item(bolts, 4.0), item(nuts, 4.0)], ..Default::default() },
    ];
    floor(&mut db, WarehouseAction::Pack { delivery_id: dn.id, packages: boxes.clone() });
    assert_eq!(db.get::<Delivery>(dn.id).unwrap().packages, boxes);
    // However a line is split, the packages hold no more than it.
    let too_many = vec![Package { contents: vec![item(bolts, 6.0)], ..Default::default() }, Package { contents: vec![item(bolts, 5.0)], ..Default::default() }];
    let why = refused(&mut db, "admin", Command::Warehouse { action: WarehouseAction::Pack { delivery_id: dn.id, packages: too_many } });
    assert!(why.contains("11 packed"), "{why}");
    assert_eq!(db.get::<Delivery>(dn.id).unwrap().packages, boxes, "refused: the packages stay as they were");
    floor(&mut db, WarehouseAction::Ship { delivery_id: dn.id, carrier: "Parcel service".into(), tracking_number: "TRK-7".into() });
    let shipped = db.get::<Delivery>(dn.id).unwrap();
    assert_eq!((shipped.status, shipped.packages.len()), (ShipStatus::Done, 2));
    assert_eq!((db.qty_at(bolt, Some(wh), None, None), db.qty_at(nut, Some(wh), None, None)), (0.0, 0.0));
    assert_sound(&db);
}

#[test]
fn warehouse_transfers_carry_lots_and_bins() {
    let (mut db, _, _) = new_company();
    let from = db.warehouses[0].id;
    let to = save(&mut db, "admin", EntityKind::Warehouse, json!({"name": "East"}));
    let milk = scanned_product(&mut db, "MILK", "Dairy", "Lot");
    let bolt = scanned_product(&mut db, "BOLT", "Tools", "None");
    let drill = scanned_product(&mut db, "DRILL", "Tools", "Serial");
    stock_in(&mut db, milk, 5.0, "L-1", "2027-02-28", "A-1");
    stock_in(&mut db, milk, 3.0, "L-2", "2027-04-30", "A-2");
    stock_in(&mut db, bolt, 6.0, "", "", "B-1");
    stock_in(&mut db, drill, 1.0, "S-1", "", "C-1");
    stock_in(&mut db, drill, 1.0, "S-2", "", "C-1");
    let line = |product: Id, quantity: f64, lot: &str, from_bin: &str, to_bin: &str| TransferLine {
        product_id: Some(product),
        quantity,
        lot: lot.into(),
        from_bin: from_bin.into(),
        to_bin: to_bin.into(),
    };
    let send = |lines: Vec<TransferLine>| Command::Warehouse { action: WarehouseAction::Transfer { from_warehouse_id: from, to_warehouse_id: to, lines } };
    // Goods tracked by lot need their lot, taken from the bin it is in.
    let why = refused(&mut db, "admin", send(vec![line(milk, 1.0, "", "A-1", "")]));
    assert!(why.contains("lot"), "{why}");
    let why = refused(&mut db, "admin", send(vec![line(milk, 1.0, "L-2", "A-1", "")]));
    assert!(why.contains("Not enough"), "{why}");
    refused(&mut db, "admin", send(vec![line(bolt, 1.0, "", QUARANTINE_BIN, "")]));
    refused(&mut db, "admin", send(vec![line(drill, 2.0, "S-1", "C-1", "")]));
    let lines = vec![line(milk, 2.0, "L-1", "A-1", "E-1"), line(bolt, 6.0, "", "B-1", "E-2"), line(drill, 2.0, "S-1, S-2", "C-1", "E-3")];
    let t = run(&mut db, "admin", send(lines)).id.unwrap();
    assert_eq!(db.get::<Transfer>(t).unwrap().status, TransferStatus::Done);
    assert_eq!((db.qty_at(milk, Some(from), Some("L-1"), Some("A-1")), db.qty_at(milk, Some(to), Some("L-1"), Some("E-1"))), (3.0, 2.0));
    assert_eq!(db.qty_at(bolt, Some(to), Some(""), Some("E-2")), 6.0);
    assert_eq!(db.qty_at(drill, Some(to), Some("S-2"), Some("E-3")), 1.0, "serial numbers one by one");
    let east = db.lots(Some(milk), Some(to));
    assert_eq!((east.len(), east[0].expiry_date.as_str()), (1, "2027-02-28"), "the lot keeps its expiry date");
    let bins = ScanContext { want: ScanWant::Bin, warehouse_id: Some(to), product_id: None };
    assert_eq!(db.scan("e-1", &bins), ScanHit::Bin { warehouse_id: to, bin: "E-1".into() });
    // Taken back: into the bins the goods came from.
    run(&mut db, "admin", Command::ReverseTransfer { id: t });
    assert_eq!(db.qty_at(milk, Some(from), Some("L-1"), Some("A-1")), 5.0);
    assert_eq!(db.qty_at(bolt, Some(from), Some(""), Some("B-1")), 6.0);
    assert_eq!(db.qty_at(drill, Some(from), Some("S-1"), Some("C-1")), 1.0);
    assert_eq!(db.on_hand(milk, Some(to)), 0.0);
    // In two steps: the lot travels, and arrives in its bin.
    change_settings(&mut db, |s| s.transfers_in_transit = true);
    let t = run(&mut db, "admin", send(vec![line(milk, 3.0, "L-2", "A-2", "E-1")])).id.unwrap();
    assert_eq!(db.get::<Transfer>(t).unwrap().status, TransferStatus::InTransit);
    assert_eq!((db.in_transit(milk), db.qty_at(milk, Some(from), Some("L-2"), Some("A-2"))), (3.0, 0.0));
    run(&mut db, "admin", Command::CompleteTransfer { id: t });
    assert_eq!((db.in_transit(milk), db.qty_at(milk, Some(to), Some("L-2"), Some("E-1"))), (0.0, 3.0));
    assert_stock_value(&db, 32.0);
}

#[test]
fn a_new_bin_is_counted_into_stock() {
    let (mut db, _, _) = new_company();
    let wh = db.warehouses[0].id;
    let bolt = scanned_product(&mut db, "BOLT", "Tools", "None");
    stock_in(&mut db, bolt, 2.0, "", "", "A-1");
    let bins = ScanContext { want: ScanWant::Bin, warehouse_id: Some(wh), product_id: None };
    assert_eq!(db.scan("N-1", &bins), ScanHit::Unknown, "no goods were ever in it");
    // Counting a bin that does not exist yet.
    let count = floor(&mut db, WarehouseAction::StartCount { warehouse_id: wh, bin: "N-1".into() }).id.unwrap();
    assert!(db.get::<StockCount>(count).unwrap().lines.is_empty(), "nothing is expected there");
    let item = |count_id: Id, bin: &str, quantity: f64| WarehouseAction::CountItem { count_id, code: "400BOLT".into(), lot: String::new(), bin: bin.into(), quantity };
    floor(&mut db, item(count, "", 3.0));
    floor(&mut db, WarehouseAction::FinishCount { count_id: count, missing_are_zero: true });
    assert_eq!((db.qty_at(bolt, Some(wh), None, Some("N-1")), db.qty_at(bolt, Some(wh), None, Some("A-1"))), (3.0, 2.0));
    assert_eq!(db.bins(wh), vec!["A-1", "N-1"]);
    assert_eq!(db.scan("n-1", &bins), ScanHit::Bin { warehouse_id: wh, bin: "N-1".into() });
    // In a count of the whole warehouse, goods found in a new bin.
    let all = floor(&mut db, WarehouseAction::StartCount { warehouse_id: wh, bin: String::new() }).id.unwrap();
    floor(&mut db, item(all, "N-2", 1.0));
    floor(&mut db, WarehouseAction::FinishCount { count_id: all, missing_are_zero: false });
    assert_eq!(db.qty_at(bolt, Some(wh), None, Some("N-2")), 1.0);
    assert_eq!(db.on_hand(bolt, Some(wh)), 6.0, "what was not counted stays");
    assert_stock_value(&db, 12.0);
}

#[test]
fn quarantined_returns_wait_until_released_once() {
    let (mut db, customer, _) = new_company();
    let wh = db.warehouses[0].id;
    let bolt = scanned_product(&mut db, "BOLT", "Tools", "None");
    stock_in(&mut db, bolt, 3.0, "", "", "A-1");
    let order = confirmed_order(&mut db, customer, bolt, 3.0, 10.0);
    run(&mut db, "admin", Command::DeliverSalesOrder { id: order });
    let invoice = run(&mut db, "admin", Command::InvoiceSalesOrder { id: order }).id.unwrap();
    let back = json!({"customer_id": customer, "invoice_id": invoice, "date": TODAY, "restock": false,
        "lines": [{"product_id": bolt, "quantity": 2.0, "unit_price": 10.0, "tax_rate": 19.0}]});
    let ret = save(&mut db, "admin", EntityKind::ReturnOrder, back);
    let release = |restock: bool, bin: &str| Command::Warehouse { action: WarehouseAction::ReleaseReturn { return_id: ret, restock, bin: bin.into() } };
    let inspect = |bin: &str| Command::Warehouse { action: WarehouseAction::InspectReturn { return_id: ret, disposition: ReturnDisposition::Quarantine, bin: bin.into() } };
    // Nothing to release before the goods are inspected.
    refused(&mut db, "admin", release(true, "A-1"));
    run(&mut db, "admin", inspect("A-9"));
    assert_eq!(db.quarantined(bolt, Some(wh)), 2.0, "into quarantine, not the bin typed");
    assert_eq!(db.qty_at(bolt, Some(wh), None, Some("A-9")), 0.0);
    refused(&mut db, "admin", inspect(""));
    // Goods in quarantine are not picked, put away or moved.
    let next = confirmed_order(&mut db, customer, bolt, 1.0, 10.0);
    let list = db.pick_list(&[next], wh).unwrap();
    assert!(list.lines.is_empty() && list.shortages.len() == 1, "{list:?}");
    let out = WarehouseAction::PutAway { warehouse_id: wh, product_id: bolt, lot: String::new(), from_bin: QUARANTINE_BIN.into(), to_bin: "A-1".into(), quantity: 1.0 };
    refused(&mut db, "admin", Command::Warehouse { action: out });
    refused(&mut db, "admin", release(true, QUARANTINE_BIN));
    // The credit note does not wait for the inspection's end.
    run(&mut db, "admin", Command::CreditReturn { id: ret });
    run(&mut db, "admin", release(true, "A-2"));
    assert_eq!((db.quarantined(bolt, Some(wh)), db.qty_at(bolt, Some(wh), None, Some("A-2"))), (0.0, 2.0));
    // Released once: not again, and not scrapped afterwards.
    refused(&mut db, "admin", release(true, "A-2"));
    refused(&mut db, "admin", release(false, ""));
    assert_stock_value(&db, 4.0);
}

// ───────────────────────── bank accounts in other currencies: the gaps closed ─────────────────────────

/// The money of a dollar account comes in as an opening balance with its
/// dollars; its revaluation is unrealized and stays, and an earlier date
/// does not value it again.
#[test]
fn a_dollar_account_takes_its_opening_balance_in_dollars_and_its_revaluation_stays() {
    let (mut db, _, _) = fx_company();
    with_dollar_account(&mut db);
    // Without its dollars the opening balance would be lost to revaluation.
    let e = refused(&mut db, "admin", import(ImportKind::OpeningBalances, "Account;Debit;Date\n1060;900;2026-12-01\n", false));
    assert!(e.contains("Balance in the account's currency") && e.contains("USD"), "{e}");
    let e = refused(&mut db, "admin", import(ImportKind::OpeningBalances, "Account;Debit;Balance in the account's currency;Date\n1060;900;-1000;2026-12-01\n", false));
    assert!(e.contains("both be debits"), "{e}");
    // 1,000.00 dollars, 900.00 euros on December 1 (at 0.90).
    run(&mut db, "admin", import(ImportKind::OpeningBalances, "Account;Debit;Balance in the account's currency;Date\n1060;900;1000;2026-12-01\n", false));
    let (own, books) = db.bank_balances("USD", None);
    assert!(util::same_amount(own, 1000.0) && util::same_amount(books, 900.0), "{own} {books}");
    // Today at 0.92: 920.00 euros, an unrealized gain of 20.00 that is not reversed.
    let out = run(&mut db, "admin", fin(FinanceAction::RevalueOpenItems { date: TODAY.into() }));
    assert!(out.message.contains("Bank accounts revalued"), "{}", out.message);
    assert!(util::same_amount(balance(&db, "4860"), 20.0) && util::same_amount(balance(&db, "4850"), 0.0));
    assert!(util::same_amount(balance(&db, "1060"), 920.0));
    let (own, books) = db.bank_balances("USD", None);
    assert!(util::same_amount(own, 1000.0) && util::same_amount(books, 920.0), "{own} {books}");
    // An earlier date would count the difference twice.
    let e = refused(&mut db, "admin", fin(FinanceAction::RevalueOpenItems { date: "2026-12-12".into() }));
    assert!(e.contains("revalued on 2026-12-13 already"), "{e}");
    assert_sound(&db);
}

/// A transit account and an account sharing its ledger account stay in the company's currency.
#[test]
fn an_account_in_another_currency_has_a_ledger_account_of_its_own_and_is_no_transit_account() {
    let (mut db, _, _) = fx_company();
    save(&mut db, "admin", EntityKind::Account, json!({"code": "1365", "name": "Money in transit", "kind": "Asset"}));
    let mut s = db.settings.clone();
    s.finance.bank_accounts.push(BankAccount { code: "TRANSIT".into(), name: "Transit".into(), kind: BankAccountKind::Transit, currency: "USD".into(), account: "1365".into(), default: false, ..Default::default() });
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings: s });
    assert!(e.contains("stays in the company's currency"), "{e}");
    let mut s = db.settings.clone();
    s.finance.bank_accounts.push(BankAccount { code: "USD".into(), name: "Dollars".into(), currency: "USD".into(), account: "1000".into(), default: false, ..Default::default() });
    let e = refused(&mut db, "admin", Command::UpdateSettings { settings: s });
    assert!(e.contains("its own ledger account"), "{e}");
}

/// A dollar line that names a dollar invoice and pays exactly what is open
/// settles it by itself; one that pays less is left to settle by hand.
#[test]
fn dollar_lines_settle_dollar_invoices_by_themselves_when_they_pay_them_exactly() {
    let (mut db, customer, _) = fx_company();
    with_dollar_account(&mut db);
    change_settings(&mut db, |s| s.finance.auto_match_open_items = true);
    let (first, second) = (usd_invoice(&mut db, customer), usd_invoice(&mut db, customer));
    let number = |db: &Database, id: Id| db.get::<Invoice>(id).unwrap().number.clone();
    let entry = |amount: &str, text: String| {
        format!(r#"<Ntry><Amt Ccy="USD">{amount}</Amt><CdtDbtInd>CRDT</CdtDbtInd><BookgDt><Dt>2026-12-11</Dt></BookgDt><AddtlNtryInf>{text}</AddtlNtryInf></Ntry>"#)
    };
    let xml = format!(
        "<Document><BkToCstmrStmt><Stmt><Acct><Ccy>USD</Ccy></Acct>{}{}</Stmt></BkToCstmrStmt></Document>",
        entry("1190.00", format!("Payment {}", number(&db, first))),
        entry("100.00", format!("Part of {}", number(&db, second)))
    );
    let out = run(&mut db, "admin", fin(FinanceAction::ImportStatement { bank_account: "USD".into(), format: StatementFormat::Camt053, content: xml, profile: None }));
    assert!(out.message.contains("1 paid open invoices"), "{}", out.message);
    // 1,190.00 dollars at 0.92 are 1,094.80 euros for 1,071.00 booked: a gain of 23.80.
    let i = db.get::<Invoice>(first).unwrap();
    assert_eq!(i.status, InvoiceStatus::Paid);
    assert!(util::same_amount(i.paid_company, 1071.0));
    let p = db.payments.iter().find(|p| p.invoice_id == Some(first)).unwrap();
    assert_eq!((p.currency.as_str(), p.bank_account.as_str()), ("USD", "USD"));
    assert!(util::same_amount(p.amount_company, 1094.8));
    assert!(util::same_amount(balance(&db, "4850"), 23.8));
    let (own, books) = db.bank_balances("USD", None);
    assert!(util::same_amount(own, 1190.0) && util::same_amount(books, 1094.8), "{own} {books}");
    // The part payment waits; its suggestion is in dollars, open and worth the same.
    assert_eq!(db.get::<Invoice>(second).unwrap().status, InvoiceStatus::Posted);
    let line = db.bank_transactions.iter().find(|t| t.status == BankStatus::Unmatched).unwrap().id;
    let s = db.open_item_suggestions(line).into_iter().find(|s| s.invoice_id == Some(second)).unwrap();
    assert_eq!(s.currency, "USD");
    assert!(util::same_amount(s.open, 1190.0) && util::same_amount(s.open_company, 1190.0), "{s:?}");
    assert_sound(&db);
}

/// The open statement lines are totalled per currency.
#[test]
fn the_bank_summary_never_adds_lines_of_two_currencies() {
    let (mut db, _, _) = fx_company();
    with_dollar_account(&mut db);
    bank_line(&mut db, 100.0, "Euros in");
    bank_line(&mut db, -30.0, "Euros out");
    save(&mut db, "admin", EntityKind::BankTransaction, json!({"date": TODAY, "description": "Dollars in", "amount": 250.0, "bank_account": "USD"}));
    let s = db.bank_summary();
    assert_eq!(s.unmatched, 3);
    assert!(util::same_amount(s.unmatched_in, 100.0) && util::same_amount(s.unmatched_out, 30.0), "{s:?}");
    assert_eq!(s.unmatched_other, vec![UnmatchedTotal { currency: "USD".into(), lines: 1, money_in: 250.0, money_out: 0.0 }]);
}

/// A euro account of a company in dollars names its own IBAN in SEPA files:
/// the company's IBAN is of its dollar account.
#[test]
fn sepa_files_of_an_account_in_another_currency_need_its_own_iban() {
    let (mut db, _, vendor) = fin_company();
    save(&mut db, "admin", EntityKind::Account, json!({"code": "1060", "name": "Euro account", "kind": "Asset"}));
    change_settings(&mut db, |s| {
        s.currency = "USD".into();
        s.bank_iban = "DE89370400440532013000".into();
        s.currencies.currencies = vec!["EUR".into()];
        s.currencies.rates = parse_rates("date;currency;rate\n2026-12-01;EUR;1,10").unwrap();
        s.finance.bank_accounts.push(BankAccount { code: "EURO".into(), name: "Euro account".into(), currency: "EUR".into(), account: "1060".into(), default: false, ..Default::default() });
    });
    let mut v = serde_json::to_value(db.get::<Vendor>(vendor).unwrap()).unwrap();
    v["iban"] = json!("DE02 1203 0000 0000 2020 51");
    save(&mut db, "admin", EntityKind::Vendor, v);
    let bill = fin_bill(&mut db, vendor, 100.0, json!({"currency": "EUR", "due_date": "2026-12-20"}));
    let now = format!("{TODAY}T10:00:00");
    let e = db.sepa_vendor_payments(&[bill], TODAY, "EURO", &now).unwrap_err();
    assert!(e.contains("its own IBAN"), "{e}");
    let mut s = db.settings.clone();
    s.finance.bank_accounts.last_mut().unwrap().iban = "DE75512108001245126199".into();
    run(&mut db, "admin", Command::UpdateSettings { settings: s });
    let xml = db.sepa_vendor_payments(&[bill], TODAY, "EURO", &now).unwrap();
    assert!(xml.contains("DE75512108001245126199") && !xml.contains("DE89370400440532013000"), "{xml}");
}

/// A vendor's refund of a credit note in dollars goes into the dollar
/// account by default, or into another account in dollars or euros chosen.
#[test]
fn a_dollar_credit_note_is_refunded_into_the_account_chosen() {
    let (mut db, _, vendor) = fx_company();
    with_dollar_account(&mut db);
    for code in ["1070", "1080"] {
        save(&mut db, "admin", EntityKind::Account, json!({"code": code, "name": format!("Account {code}"), "kind": "Asset"}));
    }
    change_settings(&mut db, |s| {
        s.finance.bank_accounts.push(BankAccount { code: "USD2".into(), name: "Second dollar account".into(), currency: "USD".into(), account: "1070".into(), default: false, ..Default::default() });
        s.finance.bank_accounts.push(BankAccount { code: "GBP".into(), name: "Pound account".into(), currency: "GBP".into(), account: "1080".into(), default: false, ..Default::default() });
    });
    // 119.00 dollars each, kept as credit at today's 0.92 (109.48 euros).
    let note = |db: &mut Database| fin_bill(db, vendor, 100.0, json!({"currency": "USD", "credit_note": true}));
    let refund = |id: Id, bank: &str| Command::SettleVendorCredit { id, refund: true, bank: bank.into() };
    let (first, second) = (note(&mut db), note(&mut db));
    run(&mut db, "admin", refund(first, "USD2"));
    assert_eq!(db.payments.iter().find(|p| p.reference == db.get::<Bill>(first).unwrap().number).unwrap().bank_account, "USD2");
    let (own, books) = db.bank_balances("USD2", None);
    assert!(util::same_amount(own, 119.0) && util::same_amount(books, 109.48), "{own} {books}");
    let e = refused(&mut db, "admin", refund(second, "GBP"));
    assert!(e.contains("choose an account in USD"), "{e}");
    run(&mut db, "admin", refund(second, ""));
    let (own, _) = db.bank_balances("USD", None);
    assert!(util::same_amount(own, 119.0), "the first account in dollars by default: {own}");
    assert!(util::same_amount(balance(&db, "1450"), 0.0));
    assert_sound(&db);
}

/// The vendor's statement shows the credit set against a bill in pounds in
/// pounds, at what it took off the credit and what it settled of the bill,
/// so its balance is what the vendor owes in the books.
#[test]
fn a_vendor_statement_values_credit_in_pounds_as_the_books_do() {
    let (mut db, _, vendor) = fx_company();
    // 119.00 pounds at 1.20; a credit note of 214.20 settles it, 95.20 (114.24 euros) are kept.
    let first = fin_bill(&mut db, vendor, 100.0, json!({"currency": "GBP", "date": "2026-12-05"}));
    let credit = fin_bill(&mut db, vendor, 180.0, json!({"currency": "GBP", "credit_note": true, "credits_bill_id": first}));
    // 47.60 pounds of it (57.12 euros) set against a bill booked at 1.25 (59.50 euros).
    let second = fin_bill(&mut db, vendor, 40.0, json!({"currency": "GBP"}));
    run(&mut db, "admin", Command::SettleVendorCredit { id: credit, refund: false, bank: String::new() });
    let st = db.partner_statement(false, vendor, "", "");
    let number = db.get::<Bill>(second).unwrap().number.clone();
    let line = st.lines.iter().find(|l| l.document == number && l.text.starts_with("Vendor credit set against")).unwrap();
    assert!(line.text.contains("47.60 GBP"), "{line:?}");
    assert!(util::same_amount(line.charge, 57.12) && util::same_amount(line.payment, 59.5), "{line:?}");
    // The vendor owes the 57.12 euros left on vendor credits.
    assert!(util::same_amount(st.closing, -balance(&db, "1450")) && util::same_amount(st.closing, -57.12), "{}", st.closing);
    assert_sound(&db);
}

/// Money a vendor pays back for a credit note is on the vendor's statement,
/// against the credit note: in euros at its amount, in pounds at the value
/// the credit was booked at.
#[test]
fn a_refunded_vendor_credit_note_is_on_the_vendor_statement() {
    let (mut db, _, vendor) = fx_company();
    let before = db.partner_statement(false, vendor, "", "").closing;
    // 119.00 euros of credit, and 119.00 pounds at today's 1.25 (148.75 euros).
    let euros = fin_bill(&mut db, vendor, 100.0, json!({"credit_note": true}));
    let pounds = fin_bill(&mut db, vendor, 100.0, json!({"currency": "GBP", "credit_note": true}));
    for (note, value, text) in [(euros, 119.0, ""), (pounds, 148.75, "119.00 GBP")] {
        let number = db.get::<Bill>(note).unwrap().number.clone();
        run(&mut db, "admin", Command::SettleVendorCredit { id: note, refund: true, bank: String::new() });
        let p = db.payments.iter().find(|p| p.reference == number).unwrap().clone();
        assert_eq!(p.vendor_id, Some(vendor));
        let st = db.partner_statement(false, vendor, "", "");
        let line = st.lines.iter().find(|l| l.document == p.number).expect("the refund is on the statement");
        assert!(line.text.contains(&number) && line.text.contains(text), "{line:?}");
        assert!(util::same_amount(line.charge, value) && util::same_amount(line.payment, 0.0), "{line:?}");
    }
    // The credit notes and the money paid back cancel out.
    let st = db.partner_statement(false, vendor, "", "");
    assert!(util::same_amount(st.closing, before), "{} {before}", st.closing);
    assert!(util::same_amount(balance(&db, "1450"), 0.0));
    assert_sound(&db);
}
