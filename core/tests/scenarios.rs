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
    // Today is still open.
    run(&mut db, "emma", pay(PaymentDirection::Incoming, open.id, 1.0));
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
        Command::ClearAll,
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
    refused(&mut db, "", Command::ClearAll);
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
}

#[test]
fn a_backup_restores_to_the_same_data() {
    let db = demo();
    let backup = serde_json::to_value(&db).unwrap();
    let restored = Database::from_value(backup.clone()).unwrap();
    assert_eq!(backup, serde_json::to_value(&restored).unwrap(), "export → import changes data");

    let mut other = Database::demo(TODAY);
    run(&mut other, "admin", Command::ClearAll);
    run(&mut other, "admin", Command::Import { data: Box::new(restored) });
    assert_eq!(without_audit(&db)["invoices"], without_audit(&other)["invoices"]);
    assert_eq!(db.customers.len(), other.customers.len());
    assert_sound(&other);
}

#[test]
fn a_broken_backup_is_refused_and_nothing_changes() {
    let mut db = demo();
    let mut broken = db.clone();
    broken.invoices[0].customer_id = Some(9_999_999);
    refused(&mut db, "admin", Command::Import { data: Box::new(broken) });
    assert!(Database::from_value(json!({"invoices": "not a list"})).is_err());
}
