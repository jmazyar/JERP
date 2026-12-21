use super::*;
use crate::model::*;

const NOW: &str = "2026-12-13T12:00:00";

fn demo() -> Database {
    Database::demo("2026-12-13")
}

fn run(db: &Database) -> IntegrityReport {
    db.integrity_check(NOW)
}

/// Findings of an area with a severity.
fn found<'a>(rep: &'a IntegrityReport, area: &str, s: Severity) -> Vec<&'a Finding> {
    rep.findings().filter(|f| f.area == area && f.severity == s).collect()
}

#[test]
fn demo_report() {
    let rep = run(&demo());
    for a in &rep.areas {
        println!("{}: checked {}, findings {}", a.area, a.checked, a.findings.len());
    }
    for f in rep.findings() {
        println!("{:?} [{}] {} — {} (expected {:?}, actual {:?})", f.severity, f.area, f.label, f.message, f.expected, f.actual);
    }
    assert_eq!(rep.count(Severity::Critical), 0);
}

fn has(rep: &IntegrityReport, area: &str, s: Severity, text: &str) -> bool {
    found(rep, area, s).iter().any(|f| f.message.contains(text))
}

fn assert_has(db: &Database, area: &str, s: Severity, text: &str) -> IntegrityReport {
    let rep = run(db);
    assert!(
        has(&rep, area, s, text),
        "expected a {s:?} finding in {area} containing '{text}', got:\n{:#?}",
        rep.findings().collect::<Vec<_>>()
    );
    rep
}

#[test]
fn areas_come_in_order() {
    let rep = run(&demo());
    let names: Vec<&str> = rep.areas.iter().map(|a| a.area.as_str()).collect();
    assert_eq!(
        names,
        [
            "Financial ledger",
            "Accounts receivable",
            "Accounts payable",
            "Inventory valuation",
            "Payroll consistency",
            "Tax (VAT)",
            "Fixed assets",
            "Sales & returns",
            "Purchasing",
            "Contracts",
            "HR & leave",
            "Document references",
            "Duplicate records",
            "Dates",
            "Audit continuity",
        ]
    );
    assert!(rep.areas.iter().take(14).all(|a| a.checked > 0));
}

#[test]
fn every_reference_field_is_understood() {
    let db = demo();
    assert!(references::unmapped(&Snapshot::new(&db)).is_empty(), "{:?}", references::unmapped(&Snapshot::new(&db)));
}

#[test]
fn normal_workflows_stay_consistent() {
    let mut db = demo();
    let exec = |db: &mut Database, cmd: crate::db::Command| {
        db.execute(crate::db::Envelope { user: "admin".into(), now: "2026-12-13T15:00:00".into(), cmd }).unwrap();
    };
    let open = db.invoices.iter().find(|i| i.status == InvoiceStatus::Posted && i.contract_id.is_none()).unwrap().id;
    exec(&mut db, crate::db::Command::Cancel { kind: EntityKind::Invoice, id: open });
    let partial = db.invoices.iter().find(|i| i.status == InvoiceStatus::Partial).unwrap().clone();
    exec(
        &mut db,
        crate::db::Command::RegisterPayment {
            direction: PaymentDirection::Incoming,
            doc_id: partial.id,
            amount: partial.open_amount(),
            method: String::new(),
            date: "2026-12-13".into(),
            reference: String::new(),
        },
    );
    exec(&mut db, crate::db::Command::RunPayroll { period: "2026-12".into() });
    db.settings.payroll_needs_second_person = false;
    exec(&mut db, crate::db::Command::PayPayroll { period: "2026-12".into() });
    let rep = run(&db);
    let critical: Vec<_> = rep.findings().filter(|f| f.severity == Severity::Critical).collect();
    assert!(critical.is_empty(), "{critical:#?}");
}

#[test]
fn unbalanced_journal_entry() {
    let mut db = demo();
    let je = db.journal_entries.iter_mut().find(|j| j.status == DocStatus::Posted && j.source == "Manual").unwrap();
    je.lines[0].debit += 10.0;
    let rep = assert_has(&db, "Financial ledger", Severity::Critical, "is not balanced");
    assert!(has(&rep, "Financial ledger", Severity::Critical, "trial balance does not balance"));
    let f = found(&rep, "Financial ledger", Severity::Critical)[0];
    assert_eq!(f.record.map(|r| r.0), Some(EntityKind::JournalEntry));
    assert!(!f.label.is_empty() && !f.suggestion.is_empty() && f.expected.is_some());
}

#[test]
fn journal_line_with_unknown_account() {
    let mut db = demo();
    let je = db.journal_entries.iter_mut().find(|j| j.status == DocStatus::Posted).unwrap();
    je.lines[0].account_id = Some(99_999);
    assert_has(&db, "Financial ledger", Severity::Critical, "not in the chart of accounts");
}

#[test]
fn invoice_paid_more_than_total() {
    let mut db = demo();
    let inv = db.invoices.iter_mut().find(|i| i.status == InvoiceStatus::Paid).unwrap();
    inv.paid += 100.0;
    let rep = assert_has(&db, "Accounts receivable", Severity::Critical, "is overpaid");
    assert!(has(&rep, "Accounts receivable", Severity::Critical, "add up to"));
    assert!(has(&rep, "Accounts receivable", Severity::Critical, "control account 1100"));
}

#[test]
fn invoice_marked_paid_but_open() {
    let mut db = demo();
    let inv = db.invoices.iter_mut().find(|i| i.status == InvoiceStatus::Partial).unwrap();
    inv.status = InvoiceStatus::Paid;
    assert_has(&db, "Accounts receivable", Severity::Critical, "is marked Paid but only");
}

#[test]
fn receivables_account_touched_by_hand() {
    let mut db = demo();
    let (ar, other) = (db.acct("1100").unwrap(), db.acct("4900").unwrap());
    db.post_je("2026-12-13", "Manual fix", "Manual", "X", vec![(ar, 50.0, 0.0), (other, 0.0, 50.0)]).unwrap();
    let rep = assert_has(&db, "Accounts receivable", Severity::Critical, "control account 1100");
    let f = found(&rep, "Accounts receivable", Severity::Critical)[0];
    assert_eq!(f.actual.as_deref().map(|a| a.parse::<f64>().unwrap() - f.expected.as_deref().unwrap().parse::<f64>().unwrap()).map(|d| (d * 100.0).round()), Some(5000.0));
}

#[test]
fn bill_payment_missing() {
    let mut db = demo();
    let bill = db.bills.iter().find(|b| b.status == InvoiceStatus::Paid).unwrap().id;
    db.payments.retain(|p| p.bill_id != Some(bill));
    assert_has(&db, "Accounts payable", Severity::Critical, "The payments recorded for bill");
}

#[test]
fn negative_stock() {
    let mut db = demo();
    let p = db.products.iter().find(|p| p.kind == ProductKind::Stockable).unwrap().id;
    let wh = db.warehouses[0].id;
    db.add(StockMove { date: "2026-12-13".into(), product_id: Some(p), warehouse_id: Some(wh), quantity: -100_000.0, unit_cost: 1.0, kind: MoveKind::Delivery, reference: "SO-X".into(), ..Default::default() });
    let rep = assert_has(&db, "Inventory valuation", Severity::Critical, "is negative");
    // The move posted nothing, so the stock ledger no longer matches account 1200.
    assert!(has(&rep, "Inventory valuation", Severity::Critical, "inventory account 1200"));
}

#[test]
fn duplicate_payslip() {
    let mut db = demo();
    let mut dup = db.payslips[0].clone();
    dup.id = 0;
    db.add(dup);
    let rep = assert_has(&db, "Payroll consistency", Severity::Critical, "has two payslips");
    assert!(has(&rep, "Payroll consistency", Severity::Critical, "its payslips add up to"));
}

#[test]
fn payslip_net_wrong() {
    let mut db = demo();
    db.payslips[0].net += 1.0;
    assert_has(&db, "Payroll consistency", Severity::Critical, "is not gross");
}

#[test]
fn vat_account_differs() {
    let mut db = demo();
    let (vat, bank) = (db.acct("2100").unwrap(), db.acct("1000").unwrap());
    db.post_je("2026-12-13", "VAT payment", "Manual", "VAT", vec![(vat, 1000.0, 0.0), (bank, 0.0, 1000.0)]).unwrap();
    let rep = assert_has(&db, "Tax (VAT)", Severity::Warning, "Output VAT");
    assert!(found(&rep, "Tax (VAT)", Severity::Critical).is_empty());
}

#[test]
fn asset_overdepreciated() {
    let mut db = demo();
    let a = &mut db.assets[0];
    a.accumulated_depreciation = a.cost - a.salvage_value + 500.0;
    let rep = assert_has(&db, "Fixed assets", Severity::Critical, "more than its depreciable value");
    assert!(has(&rep, "Fixed assets", Severity::Warning, "account 1590"));
}

#[test]
fn excessive_return() {
    let mut db = demo();
    let inv = db.invoices.iter().find(|i| i.status == InvoiceStatus::Paid && i.lines.iter().any(|l| l.product_id.is_some())).unwrap().clone();
    let at = inv.lines.iter().position(|l| l.product_id.is_some()).unwrap();
    let mut line = inv.lines[at].clone();
    line.quantity += 5.0;
    line.source_line = Some(at as u32);
    db.add(ReturnOrder {
        customer_id: inv.customer_id,
        invoice_id: Some(inv.id),
        date: "2026-12-13".into(),
        status: ReturnStatus::Received,
        lines: vec![line],
        ..Default::default()
    });
    assert_has(&db, "Sales & returns", Severity::Critical, "were invoiced");
}

#[test]
fn credits_above_invoice_total() {
    let mut db = demo();
    let inv = db.invoices.iter().find(|i| i.status == InvoiceStatus::Paid && i.lines.len() > 1).unwrap().clone();
    for l in &inv.lines {
        for _ in 0..2 {
            let mut half = l.clone();
            half.quantity /= 2.0;
            half.unit_price += 1.0;
            let customer_credit = half.total();
            db.add(ReturnOrder { customer_id: inv.customer_id, invoice_id: Some(inv.id), status: ReturnStatus::Credited, lines: vec![half], customer_credit, ..Default::default() });
        }
    }
    assert_has(&db, "Sales & returns", Severity::Critical, "more than the invoice total");
}

#[test]
fn refund_above_payments_and_credit_on_cancelled_invoice() {
    let mut db = demo();
    let inv = db.invoices.iter().find(|i| i.status == InvoiceStatus::Posted && i.lines.iter().any(|l| l.product_id.is_some())).unwrap().clone();
    let line = inv.lines.iter().find(|l| l.product_id.is_some()).unwrap().clone();
    let value = totals(std::slice::from_ref(&line)).2;
    // As older versions allowed: credited and refunded after the unpaid invoice was cancelled.
    db.get_mut::<Invoice>(inv.id).unwrap().status = InvoiceStatus::Cancelled;
    db.add(ReturnOrder {
        customer_id: inv.customer_id,
        invoice_id: Some(inv.id),
        status: ReturnStatus::Credited,
        lines: vec![line],
        customer_credit: value,
        refunded: value,
        ..Default::default()
    });
    let rep = assert_has(&db, "Sales & returns", Severity::Critical, "but the customer only paid");
    assert!(has(&rep, "Sales & returns", Severity::Critical, "had already been cancelled"));
}

#[test]
fn lead_converted_but_reopened() {
    let mut db = demo();
    let l = db.leads.iter_mut().find(|l| l.status == LeadStatus::Converted).unwrap();
    l.status = LeadStatus::Working;
    assert_has(&db, "Sales & returns", Severity::Warning, "converting it again");
}

#[test]
fn purchase_received_more_than_ordered() {
    let mut db = demo();
    let po = db.purchase_orders.iter().find(|p| p.status == PoStatus::Billed).unwrap().clone();
    let line = po.lines.iter().find(|l| l.product_id.is_some()).unwrap();
    db.add(StockMove {
        date: "2026-12-13".into(),
        product_id: line.product_id,
        warehouse_id: Some(db.warehouses[0].id),
        quantity: 7.0,
        unit_cost: 1.0,
        kind: MoveKind::Receipt,
        reference: po.number.clone(),
        ..Default::default()
    });
    assert_has(&db, "Purchasing", Severity::Critical, "were received on purchase order");
}

#[test]
fn purchase_billed_twice() {
    let mut db = demo();
    let bill = db.bills.iter().find(|b| b.purchase_order_id.is_some()).unwrap().clone();
    let mut dup = bill.clone();
    dup.number.clear();
    db.add(dup);
    assert_has(&db, "Purchasing", Severity::Critical, "was billed 2 times");
}

#[test]
fn overlapping_contract_invoices() {
    let mut db = demo();
    let inv = db.invoices.iter().find(|i| i.contract_id.is_some()).unwrap().clone();
    let mut dup = inv.clone();
    dup.number.clear();
    db.add(dup);
    let rep = assert_has(&db, "Contracts", Severity::Critical, "overlapping periods");
    let f = found(&rep, "Contracts", Severity::Critical)[0];
    assert_eq!(f.record.map(|r| r.0), Some(EntityKind::Invoice));
}

#[test]
fn contract_billed_after_end() {
    let mut db = demo();
    let c = db.contracts.iter_mut().find(|c| !c.billed_until.is_empty()).unwrap();
    c.billed_until = crate::util::add_days(&c.end_date, 30);
    assert_has(&db, "Contracts", Severity::Critical, "after it ends");
}

#[test]
fn overlapping_leave() {
    let mut db = demo();
    let mut l = db.leave_requests.iter().find(|l| l.status == Approval::Approved && l.start_date != l.end_date).unwrap().clone();
    l.start_date = crate::util::add_days(&l.start_date, 1);
    l.end_date = crate::util::add_days(&l.end_date, 3);
    db.add(l);
    assert_has(&db, "HR & leave", Severity::Critical, "overlapping approved leave");
}

#[test]
fn leave_beyond_allowance_and_bad_employment_dates() {
    let mut db = demo();
    let l = db.leave_requests.iter().find(|l| l.status == Approval::Approved && l.kind == LeaveKind::Vacation).unwrap().clone();
    let e = db.employees.iter_mut().find(|e| Some(e.id) == l.employee_id).unwrap();
    e.annual_leave_days = 1.0;
    e.exit_date = "2000-01-01".into();
    let rep = assert_has(&db, "HR & leave", Severity::Warning, "more than the allowance");
    assert!(has(&rep, "HR & leave", Severity::Critical, "before being hired"));
}

#[test]
fn dangling_references() {
    let mut db = demo();
    let inv = db.invoices.iter_mut().find(|i| i.status == InvoiceStatus::Paid).unwrap();
    inv.customer_id = Some(99_999);
    let label = inv.number.clone();
    db.activities[0].owner_id = Some(88_888);
    db.invoices.iter_mut().find(|i| i.status == InvoiceStatus::Paid && i.number != label).unwrap().lines[0].product_id = Some(77_777);
    let rep = assert_has(&db, "Document references", Severity::Critical, "customer #99999");
    assert!(found(&rep, "Document references", Severity::Critical).iter().any(|f| f.label == label));
    assert!(has(&rep, "Document references", Severity::Critical, "product #77777"));
    assert!(has(&rep, "Document references", Severity::Warning, "user #88888"));
}

#[test]
fn duplicate_customer_and_invoice_number() {
    let mut db = demo();
    let mut c = db.customers[0].clone();
    c.name = format!("{}, GmbH", c.name.to_uppercase());
    db.add(c);
    // A posted one: drafts have no number yet.
    let mut inv = db.invoices.iter().find(|i| !i.number.is_empty()).unwrap().clone();
    inv.id = 0;
    db.invoices.push(Invoice { id: 95_000, ..inv });
    let rep = assert_has(&db, "Duplicate records", Severity::Warning, "same e-mail address");
    assert!(has(&rep, "Duplicate records", Severity::Info, "same name"));
    assert!(has(&rep, "Duplicate records", Severity::Warning, "same invoice number"));
}

#[test]
fn invalid_dates() {
    let mut db = demo();
    db.invoices[0].due_date = "2024-02-30".into();
    db.employees[0].birth_date = "soon".into();
    let rep = assert_has(&db, "Dates", Severity::Critical, "2024-02-30");
    assert!(has(&rep, "Dates", Severity::Warning, "'soon'"));
}

#[test]
fn audit_out_of_order_and_in_the_future() {
    let mut db = demo();
    let entry = |id: u64, at: &str| AuditEntry { id, at: at.into(), user: "admin".into(), action: "Save".into(), ..Default::default() };
    db.audit_log = vec![entry(1, "2026-12-01T10:00:00"), entry(3, "2026-12-02T10:00:00"), entry(2, "2026-12-03T10:00:00"), entry(4, "2027-01-01T00:00:00")];
    let rep = assert_has(&db, "Audit continuity", Severity::Critical, "out of order");
    assert!(has(&rep, "Audit continuity", Severity::Warning, "in the future"));
}

#[test]
fn findings_serialize_for_the_ui() {
    let mut db = demo();
    db.payslips[0].net += 1.0;
    let rep = run(&db);
    let json = serde_json::to_string(&rep).unwrap();
    let back: IntegrityReport = serde_json::from_str(&json).unwrap();
    assert_eq!(back, rep);
}

/// 100 000 invoices with payments: `cargo test --release -- --ignored`.
#[test]
#[ignore]
fn large_database_is_fast() {
    let mut db = demo();
    let inv = db.invoices.iter().find(|i| i.status == InvoiceStatus::Paid).unwrap().clone();
    let next = db.invoices.iter().map(|i| i.id).max().unwrap();
    for k in 1..=100_000u64 {
        db.invoices.push(Invoice { id: next + k, number: format!("BULK-{k}"), ..inv.clone() });
        db.payments.push(Payment { id: 1_000_000 + k, number: format!("PB-{k}"), invoice_id: Some(next + k), amount: inv.paid, direction: PaymentDirection::Incoming, journal_id: db.payments.iter().find(|p| p.invoice_id == Some(inv.id)).and_then(|p| p.journal_id), ..Default::default() });
    }
    let t = std::time::Instant::now();
    let rep = run(&db);
    let took = t.elapsed();
    println!("100k invoices checked in {took:?}");
    assert!(rep.areas.len() == 15);
    assert!(took.as_secs_f64() < 5.0);
}
