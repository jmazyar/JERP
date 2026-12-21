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
    let employee = db.get_value(EntityKind::Employee, emma.unwrap()).unwrap();
    refused(&mut db, "emma", Command::Save { kind: EntityKind::Employee, record: employee });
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
    let why = refused(&mut db, "admin", Command::CompleteWorkOrder { id: order });
    assert!(why.contains("need 12"), "{why}");
    adjust_stock(&mut db, part, 2.0, 1.0);
    run(&mut db, "admin", Command::CompleteWorkOrder { id: order });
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
    run(&mut db, "admin", Command::CompleteWorkOrder { id: order });
    assert!(db.stock_moves.iter().all(|m| m.product_id != Some(labour)), "services are not kept in stock");
    assert_eq!((db.on_hand(made, None), db.get::<Product>(made).unwrap().cost_price), (2.0, 4.0));
    assert_stock_value(&db, 8.0);

    // The other way round, the parts would vanish into a service.
    let bom = new_bom(&mut db, labour, &[(part, 1.0)]);
    let order = save(&mut db, "admin", EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": 1.0}));
    refused(&mut db, "admin", Command::CompleteWorkOrder { id: order });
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
    assert!(e.contains("more than one account has the number"), "{e}");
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
        assert!(v.payslips.is_empty() && v.pay_items.is_empty(), "{name} sees payslips");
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
    assert!(util::same_amount(db.balance_of_code("2000", None) - payables, 1_190.0));
    assert!(util::same_amount(db.balance_of_code("1400", None) - input_vat, -209.0), "input VAT goes down");
    assert_sound(&db);

    // The rest is set against the other open bill.
    run(&mut db, "emma", Command::SettleVendorCredit { id: credit, refund: false });
    assert!(util::same_amount(db.get::<Bill>(second).unwrap().open_amount(), 119.0));
    assert_eq!(db.get::<Bill>(credit).unwrap().status, InvoiceStatus::Paid);
    assert!(util::same_amount(db.balance_of_code("1450", None), 0.0));
    refused(&mut db, "emma", Command::SettleVendorCredit { id: credit, refund: true });
    refused(&mut db, "emma", Command::Cancel { kind: EntityKind::Bill, id: credit });
    refused(&mut db, "emma", Command::SettleVendorCredit { id: second, refund: false });

    // A credit note on its own, paid back by the vendor.
    let bank = db.balance_of_code("1000", None);
    let alone = vendor_document(&mut db, 50.0, true, None);
    assert!(util::same_amount(db.balance_of_code("1450", None), 59.5));
    run(&mut db, "emma", Command::SettleVendorCredit { id: alone, refund: true });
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
    assert!(util::same_amount(db.balance_of_code("2400", None) - owed, 80.0), "the employee is owed nothing more");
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
