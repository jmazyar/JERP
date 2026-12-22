//! Property-based tests: random sequences of business operations must never
//! break the rules, whatever the order, amounts or dates.

use jerp_core::*;
use proptest::prelude::*;
use serde_json::{json, Value};

const TODAY: &str = "2026-12-13";

fn env(user: &str, cmd: Command) -> Envelope {
    Envelope { user: user.into(), now: format!("{TODAY}T10:00:00"), cmd }
}

/// One random operation, chosen and parameterized by the strategy below.
#[derive(Debug, Clone)]
enum Op {
    Pay { doc: usize, amount: f64, bill: bool },
    Return { doc: usize, qty: f64 },
    Receive { ret: usize },
    Credit { ret: usize },
    Refund { ret: usize },
    BillContracts { days: i64 },
    SaveContractEnd { contract: usize, end: String },
    CloseBooks { days: i64 },
    /// Warehouse mode: goods without a bin put away into one.
    PutAway { product: usize, qty: f64, to: usize },
    /// Warehouse mode: a return received into a bin or into quarantine.
    InspectReturn { ret: usize, quarantine: bool },
}

fn date_text() -> impl Strategy<Value = String> {
    prop_oneof![
        (2024i32..2030, 1u32..13, 1u32..32).prop_map(|(y, m, d)| format!("{y}-{m:02}-{d:02}")),
        Just("2024-02-30".to_string()),
        Just("2026-13-01".to_string()),
        Just("".to_string()),
        Just("not a date".to_string()),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0usize..40, 0.01f64..20_000.0, any::<bool>()).prop_map(|(doc, amount, bill)| Op::Pay { doc, amount, bill }),
        (0usize..40, prop_oneof![0.5f64..5.0, 1.0f64..1_000_000.0]).prop_map(|(doc, qty)| Op::Return { doc, qty }),
        (0usize..8).prop_map(|ret| Op::Receive { ret }),
        (0usize..8).prop_map(|ret| Op::Credit { ret }),
        (0usize..8).prop_map(|ret| Op::Refund { ret }),
        (-400i64..400).prop_map(|days| Op::BillContracts { days }),
        (0usize..5, date_text()).prop_map(|(contract, end)| Op::SaveContractEnd { contract, end }),
        (-400i64..0).prop_map(|days| Op::CloseBooks { days }),
        (0usize..40, prop_oneof![0.5f64..5.0, 1.0f64..1_000.0], 0usize..3).prop_map(|(product, qty, to)| Op::PutAway { product, qty, to }),
        (0usize..8, any::<bool>()).prop_map(|(ret, quarantine)| Op::InspectReturn { ret, quarantine }),
    ]
}

fn day(offset: i64) -> String {
    util::add_days(TODAY, offset)
}

/// Turn an operation into a command on the current data (None: not applicable).
fn command(db: &Database, op: &Op) -> Option<Command> {
    Some(match op {
        Op::Pay { doc, amount, bill } => {
            let (direction, doc_id) = if *bill {
                (PaymentDirection::Outgoing, db.bills.get(doc % db.bills.len().max(1))?.id)
            } else {
                (PaymentDirection::Incoming, db.invoices.get(doc % db.invoices.len().max(1))?.id)
            };
            Command::RegisterPayment { direction, doc_id, amount: util::round2(*amount), method: "Bank".into(), date: TODAY.into(), reference: String::new() }
        }
        Op::Return { doc, qty } => {
            let inv = db.invoices.get(doc % db.invoices.len().max(1))?;
            let l = inv.lines.iter().find(|l| l.product_id.is_some())?;
            let record = json!({"customer_id": inv.customer_id, "invoice_id": inv.id, "date": TODAY, "restock": true,
                "lines": [{"product_id": l.product_id, "description": "", "quantity": qty, "unit_price": 1.0, "discount_pct": 0.0, "tax_rate": 0.0}]});
            Command::Save { kind: EntityKind::ReturnOrder, record }
        }
        Op::Receive { ret } => Command::ReceiveReturn { id: db.return_orders.get(ret % db.return_orders.len().max(1))?.id },
        Op::Credit { ret } => Command::CreditReturn { id: db.return_orders.get(ret % db.return_orders.len().max(1))?.id },
        Op::Refund { ret } => Command::RefundReturn { id: db.return_orders.get(ret % db.return_orders.len().max(1))?.id },
        Op::BillContracts { days } => Command::BillContracts { date: day(*days) },
        Op::SaveContractEnd { contract, end } => {
            let mut c: Value = serde_json::to_value(db.contracts.get(contract % db.contracts.len().max(1))?).ok()?;
            c["end_date"] = json!(end);
            Command::Save { kind: EntityKind::Contract, record: c }
        }
        Op::CloseBooks { days } => Command::CloseBooks { until: day(*days) },
        Op::PutAway { product, qty, to } => {
            let product_id = db.products.get(product % db.products.len().max(1))?.id;
            let warehouse_id = db.warehouses.first()?.id;
            let to_bin = ["A-1", "B-2", ""][to % 3].to_string();
            let action = WarehouseAction::PutAway { warehouse_id, product_id, lot: String::new(), from_bin: String::new(), to_bin, quantity: util::round2(*qty) };
            Command::Warehouse { action }
        }
        Op::InspectReturn { ret, quarantine } => {
            let return_id = db.return_orders.get(ret % db.return_orders.len().max(1))?.id;
            let disposition = if *quarantine { ReturnDisposition::Quarantine } else { ReturnDisposition::Restock };
            Command::Warehouse { action: WarehouseAction::InspectReturn { return_id, disposition, bin: "R-1".into() } }
        }
    })
}

fn without_audit(db: &Database) -> Value {
    let mut v = serde_json::to_value(db).unwrap();
    v["audit_log"] = Value::Null;
    v
}

fn assert_rules(db: &Database, after: &str) {
    let tb = db.trial_balance(None, None);
    let debit = money::sum(tb.iter().map(|r| r.debit));
    let credit = money::sum(tb.iter().map(|r| r.credit));
    assert!(util::same_amount(debit, credit), "{after}: trial balance {debit} vs {credit}");
    for i in &db.invoices {
        assert!(i.paid >= -0.005 && i.paid <= i.total() + 0.005, "{after}: invoice {} paid {} of {}", i.number, i.paid, i.total());
    }
    for b in &db.bills {
        assert!(b.paid >= -0.005 && b.paid <= b.total() + 0.005, "{after}: bill {} paid {} of {}", b.number, b.paid, b.total());
    }
    for r in &db.return_orders {
        assert!(r.refunded <= r.customer_credit + 0.005, "{after}: return {} refunded more than its credit", r.number);
    }
    // Everything stored passes the same validation as a new write.
    db.validate_changes(&Database::default()).unwrap_or_else(|e| panic!("{after}: invalid data stored: {e}"));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// Any sequence of payments, returns, credits, refunds, contract billing
    /// and period closing keeps the books balanced and the data valid; a
    /// refused operation changes nothing.
    #[test]
    fn random_operations_never_break_the_rules(ops in prop::collection::vec((op(), prop_oneof![Just("admin"), Just("emma"), Just("hannah")]), 1..25)) {
        let mut db = Database::demo(TODAY);
        for (op, user) in &ops {
            let Some(cmd) = command(&db, op) else { continue };
            let before = without_audit(&db);
            let copy = db.clone();
            let label = format!("{op:?} as {user}");
            match db.execute_undoable(env(user, cmd)) {
                Err(_) => prop_assert_eq!(&before, &without_audit(&db), "{} failed but changed data", label),
                Ok((_, undo)) => {
                    // The journal of the command saw every change a full comparison sees.
                    db.validate_changes(&copy).unwrap_or_else(|e| panic!("{label}: {e}"));
                    let after = db.clone();
                    db.undo(undo);
                    prop_assert_eq!(&before, &without_audit(&db), "{} not undone exactly", label);
                    db = after;
                }
            }
            assert_rules(&db, &label);
        }
    }

    /// A payment larger than what is open is refused; otherwise the open
    /// amount goes down by exactly the payment.
    #[test]
    fn payments_never_overpay(doc in 0usize..40, amount in 0.01f64..50_000.0) {
        let mut db = Database::demo(TODAY);
        let inv = db.invoices[doc % db.invoices.len()].clone();
        let open = inv.open_amount();
        let amount = util::round2(amount);
        let cmd = Command::RegisterPayment { direction: PaymentDirection::Incoming, doc_id: inv.id, amount, method: "Bank".into(), date: TODAY.into(), reference: String::new() };
        let result = db.execute(env("admin", cmd));
        if amount > open + 0.005 {
            prop_assert!(result.is_err(), "paid {} on {} open", amount, open);
        }
        if result.is_ok() {
            let now = db.get::<Invoice>(inv.id).unwrap().open_amount();
            prop_assert!(util::same_amount(now, open - amount));
        }
        assert_rules(&db, "payment");
    }

    /// Only real calendar dates are dates.
    #[test]
    fn dates_are_real_calendar_dates(y in 1900i32..2200, m in 0u32..14, d in 0u32..33) {
        let s = format!("{y}-{m:02}-{d:02}");
        prop_assert_eq!(util::parse_date(&s).is_some(), chrono::NaiveDate::from_ymd_opt(y, m, d).is_some());
        let longer = format!("{s}x");
        prop_assert!(util::parse_date(&longer).is_none());
    }

    /// Merging only the changes gives the same screen as a full download.
    #[test]
    fn syncing_changes_matches_a_full_download(ops in prop::collection::vec(op(), 1..12)) {
        let mut server = Database::demo(TODAY);
        let user = server.users.iter().find(|u| u.username == "hannah").unwrap().clone();
        let mut screen = server.view_for(Some(&user));
        for op in &ops {
            let Some(cmd) = command(&server, op) else { continue };
            let before = server.clone();
            if server.execute(env("admin", cmd)).is_ok() {
                let keys = changed_keys(&before, &server);
                let audit_after = screen.audit_log.last().map(|a| a.id).unwrap_or(0);
                screen.merge(server.delta(&keys, audit_after, &user));
            }
        }
        prop_assert_eq!(serde_json::to_value(&screen).unwrap(), serde_json::to_value(server.view_for(Some(&user))).unwrap());
    }
}

fn changed_keys(a: &Database, b: &Database) -> Vec<(EntityKind, Id)> {
    use std::collections::HashMap;
    let rows = |d: &Database| -> HashMap<(EntityKind, Id), String> { d.record_rows().unwrap().into_iter().map(|(k, id, s)| ((k, id), s)).collect() };
    let (ra, rb) = (rows(a), rows(b));
    let mut keys: Vec<_> = ra.keys().chain(rb.keys()).filter(|k| ra.get(*k) != rb.get(*k)).copied().collect();
    keys.sort_by_key(|(k, id)| (format!("{k:?}"), *id));
    keys.dedup();
    keys
}

// ───────────────────────── documents in another currency ─────────────────────────

/// A rate between 0.5 and 2 with four decimals.
fn rate() -> impl Strategy<Value = f64> {
    (5_000u32..20_000).prop_map(|x| f64::from(x) / 10_000.0)
}

/// One operation on documents in US dollars.
#[derive(Debug, Clone)]
enum FxOp {
    /// Pay part or all of a document; `bank`: what the bank booked (0: at the rate of the day).
    Pay { doc: usize, share: f64, bank: f64, bill: bool },
    /// Revalue the open items `days` before today.
    Revalue { days: i64 },
}

fn fx_op() -> impl Strategy<Value = FxOp> {
    prop_oneof![
        (0usize..6, 0.05f64..1.2, prop_oneof![Just(0.0), 0.01f64..5_000.0], any::<bool>()).prop_map(|(doc, share, bank, bill)| FxOp::Pay { doc, share, bank, bill }),
        (0i64..5).prop_map(|days| FxOp::Revalue { days }),
    ]
}

/// The demo company with US dollars at `then` from December 1 and at
/// `now` from December 10, and three posted invoices and bills in dollars.
fn dollar_company(then: f64, now: f64) -> Database {
    let mut db = Database::demo(TODAY);
    let mut s = db.settings.clone();
    s.currencies.currencies = vec!["USD".into()];
    s.currencies.rates = vec![
        ExchangeRate { date: "2026-12-01".into(), currency: "USD".into(), rate: then },
        ExchangeRate { date: "2026-12-10".into(), currency: "USD".into(), rate: now },
    ];
    db.execute(env("admin", Command::UpdateSettings { settings: s })).expect("settings");
    let (customer, vendor) = (db.customers[0].id, db.vendors[0].id);
    for (n, price) in [333.33, 1000.0, 49.99].into_iter().enumerate() {
        let line = json!([{"description": "Consulting", "quantity": 1.0, "unit_price": price, "discount_pct": 0.0, "tax_rate": 19.0}]);
        let inv = json!({"customer_id": customer, "date": "2026-12-05", "currency": "USD", "lines": line});
        let id = db.execute(env("admin", Command::Save { kind: EntityKind::Invoice, record: inv })).expect("invoice").id.unwrap();
        db.execute(env("admin", Command::PostInvoice { id })).expect("post invoice");
        let bill = json!({"vendor_id": vendor, "date": "2026-12-05", "currency": "USD", "vendor_reference": format!("USD-{n}"), "lines": line});
        let id = db.execute(env("admin", Command::Save { kind: EntityKind::Bill, record: bill })).expect("bill").id.unwrap();
        db.execute(env("admin", Command::PostBill { id })).expect("post bill");
    }
    db
}

fn fx_command(db: &Database, op: &FxOp) -> Option<Command> {
    Some(match op {
        FxOp::Pay { doc, share, bank, bill } => {
            let (invoice_id, bill_id, open) = if *bill {
                let list: Vec<&Bill> = db.bills.iter().filter(|b| b.at_rate()).collect();
                let b = list.get(doc % list.len().max(1))?;
                (None, Some(b.id), b.open_amount())
            } else {
                let list: Vec<&Invoice> = db.invoices.iter().filter(|i| i.at_rate()).collect();
                let i = list.get(doc % list.len().max(1))?;
                (Some(i.id), None, i.open_amount())
            };
            let amount = util::round2(open * share);
            let action = FinanceAction::PayDocument {
                invoice_id,
                bill_id,
                amount,
                date: TODAY.into(),
                bank_account: String::new(),
                reference: String::new(),
                rest: ItemRest::Open,
                amount_company: util::round2(*bank),
            };
            Command::Finance { action }
        }
        FxOp::Revalue { days } => Command::Finance { action: FinanceAction::RevalueOpenItems { date: day(-days) } },
    })
}

fn assert_fx_rules(db: &Database, after: &str) {
    assert_rules(db, after);
    let total = |t: f64, paid: f64, value: f64, settled: f64, open: f64, what: &str| {
        assert!((-0.005..=value + 0.005).contains(&settled), "{after}: {what} settled {settled} of its value {value}");
        if util::same_amount(paid, t) {
            assert!(util::same_amount(settled, value), "{after}: {what} paid in full but only {settled} of {value} taken off");
        }
        assert!(open >= -0.005, "{after}: {what} open {open}");
    };
    for i in db.invoices.iter().filter(|i| i.at_rate()) {
        total(i.total(), i.paid, i.total_company(), i.paid_company, i.open_company(), &i.number);
    }
    for b in db.bills.iter().filter(|b| b.at_rate()) {
        total(b.total(), b.paid, b.total_company(), b.paid_company, b.open_company(), &b.number);
    }
    let report = db.integrity_check(&format!("{TODAY}T10:00:00"));
    let critical: Vec<_> = report.findings().filter(|f| f.severity == Severity::Critical).map(|f| f.message.clone()).collect();
    assert!(critical.is_empty(), "{after}: critical integrity findings: {critical:?}");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Payments in parts at any rate and revaluations of documents in
    /// another currency keep the books balanced, the receivables and
    /// payables equal to their documents, and a document paid in full takes
    /// exactly its booked value off them; a refused operation changes nothing.
    #[test]
    fn documents_in_another_currency_keep_the_books_sound(then in rate(), now in rate(), ops in prop::collection::vec(fx_op(), 1..16)) {
        let mut db = dollar_company(then, now);
        assert_fx_rules(&db, "setup");
        for op in &ops {
            let Some(cmd) = fx_command(&db, op) else { continue };
            let before = without_audit(&db);
            let label = format!("{op:?}");
            if db.execute(env("admin", cmd)).is_err() {
                prop_assert_eq!(&before, &without_audit(&db), "{} failed but changed data", label);
            }
            assert_fx_rules(&db, &label);
        }
    }
}

// ───────────────────────── bank accounts and credit in another currency ─────────────────────────

/// One operation with a bank account in dollars, customer credit in dollars
/// and vendor credit notes in dollars.
#[derive(Debug, Clone)]
enum BankFxOp {
    /// Pay part or all of a dollar document from the dollar account (or the euro one).
    Pay { doc: usize, share: f64, bill: bool, dollars: bool },
    /// Settle a dollar statement line with a dollar invoice, what is left kept as credit.
    Settle { line: usize, doc: usize },
    /// Set dollar credit against a dollar invoice.
    ApplyCredit { payment: usize, doc: usize },
    /// Post one of the vendor credit notes in dollars.
    PostCredit { note: usize },
    /// Set what is left of a vendor credit note against bills, or record its refund.
    UseCredit { note: usize, refund: bool },
    /// Reverse a payment in dollars.
    Reverse { payment: usize },
    /// Revalue open items and bank accounts `days` before today.
    Revalue { days: i64 },
}

fn bank_fx_op() -> impl Strategy<Value = BankFxOp> {
    prop_oneof![
        (0usize..6, 0.05f64..1.2, any::<bool>(), any::<bool>()).prop_map(|(doc, share, bill, dollars)| BankFxOp::Pay { doc, share, bill, dollars }),
        (0usize..4, 0usize..6).prop_map(|(line, doc)| BankFxOp::Settle { line, doc }),
        (0usize..4, 0usize..6).prop_map(|(payment, doc)| BankFxOp::ApplyCredit { payment, doc }),
        (0usize..3).prop_map(|note| BankFxOp::PostCredit { note }),
        (0usize..3, any::<bool>()).prop_map(|(note, refund)| BankFxOp::UseCredit { note, refund }),
        (0usize..8).prop_map(|payment| BankFxOp::Reverse { payment }),
        (0i64..5).prop_map(|days| BankFxOp::Revalue { days }),
    ]
}

/// [`dollar_company`] with a bank account in dollars (`USD`), four dollar
/// statement lines on it and three draft vendor credit notes in dollars.
fn dollar_bank_company(then: f64, now: f64) -> Database {
    let mut db = dollar_company(then, now);
    let account = json!({"code": "1060", "name": "Dollar account", "kind": "Asset"});
    db.execute(env("admin", Command::Save { kind: EntityKind::Account, record: account })).expect("account");
    let mut s = db.settings.clone();
    s.finance.bank_accounts.push(BankAccount { code: "USD".into(), name: "Dollar account".into(), currency: "USD".into(), account: "1060".into(), default: false, ..Default::default() });
    db.execute(env("admin", Command::UpdateSettings { settings: s })).expect("dollar account");
    for amount in [250.0, 595.0, 1200.0, 77.77] {
        let line = json!({"date": TODAY, "description": "Dollars", "amount": amount, "bank_account": "USD"});
        db.execute(env("admin", Command::Save { kind: EntityKind::BankTransaction, record: line })).expect("line");
    }
    let vendor = db.vendors[0].id;
    let bills: Vec<Id> = db.bills.iter().filter(|b| b.at_rate()).map(|b| b.id).collect();
    for (n, (price, bill)) in [100.0, 500.0, 20.0].into_iter().zip(bills).enumerate() {
        let lines = json!([{"description": "Credit", "quantity": 1.0, "unit_price": price, "discount_pct": 0.0, "tax_rate": 19.0}]);
        let note = json!({"vendor_id": vendor, "date": TODAY, "currency": "USD", "vendor_reference": format!("CN-USD-{n}"), "credit_note": true, "credits_bill_id": bill, "lines": lines});
        db.execute(env("admin", Command::Save { kind: EntityKind::Bill, record: note })).expect("credit note");
    }
    db
}

fn bank_fx_command(db: &Database, op: &BankFxOp) -> Option<Command> {
    let pick = |list: Vec<Id>, n: usize| list.get(n % list.len().max(1)).copied();
    let invoices: Vec<&Invoice> = db.invoices.iter().filter(|i| i.at_rate()).collect();
    let notes: Vec<Id> = db.bills.iter().filter(|b| b.credit_note && b.currency == "USD").map(|b| b.id).collect();
    let action = match op {
        BankFxOp::Pay { doc, share, bill, dollars } => {
            let (invoice_id, bill_id, open) = if *bill {
                let list: Vec<&Bill> = db.bills.iter().filter(|b| b.at_rate() && !b.credit_note).collect();
                let b = list.get(doc % list.len().max(1))?;
                (None, Some(b.id), b.open_amount())
            } else {
                let i = invoices.get(doc % invoices.len().max(1))?;
                (Some(i.id), None, i.open_amount())
            };
            FinanceAction::PayDocument {
                invoice_id,
                bill_id,
                amount: util::round2(open * share),
                date: TODAY.into(),
                bank_account: if *dollars { "USD".into() } else { String::new() },
                reference: String::new(),
                rest: ItemRest::Open,
                amount_company: 0.0,
            }
        }
        BankFxOp::Settle { line, doc } => {
            let lines: Vec<&BankTransaction> = db.bank_transactions.iter().filter(|t| t.bank_account == "USD" && t.status == BankStatus::Unmatched).collect();
            let t = lines.get(line % lines.len().max(1))?;
            let i = invoices.get(doc % invoices.len().max(1))?;
            let amount = util::round2(t.amount.min(i.open_amount()));
            let rest = if amount < t.amount { LineRest::Unapplied } else { LineRest::None };
            let items = vec![SettleItem { invoice_id: Some(i.id), bill_id: None, amount, rest: ItemRest::Open }];
            FinanceAction::SettleBankLine { id: t.id, items, rest, account: String::new(), tax_code: String::new(), customer_id: i.customer_id }
        }
        BankFxOp::ApplyCredit { payment, doc } => {
            let credits: Vec<Id> = db.payments.iter().filter(|p| p.currency == "USD" && Database::unapplied_left(p) > 0.0).map(|p| p.id).collect();
            let i = invoices.get(doc % invoices.len().max(1))?;
            FinanceAction::ApplyCustomerCredit { payment_id: pick(credits, *payment)?, invoice_id: i.id, amount: 0.0 }
        }
        BankFxOp::PostCredit { note } => return Some(Command::PostBill { id: pick(notes, *note)? }),
        // A refund into the dollar account (the default choice) or into the euro one.
        BankFxOp::UseCredit { note, refund } => {
            let bank = if *refund && note % 2 == 1 { db.bank_account("").code } else { String::new() };
            return Some(Command::SettleVendorCredit { id: pick(notes, *note)?, refund: *refund, bank });
        }
        BankFxOp::Reverse { payment } => {
            let list: Vec<Id> = db.payments.iter().filter(|p| !p.currency.is_empty() && p.reverses_payment.is_none() && p.reversed_by_payment.is_none()).map(|p| p.id).collect();
            FinanceAction::ReversePayment { id: pick(list, *payment)?, date: String::new() }
        }
        BankFxOp::Revalue { days } => FinanceAction::RevalueOpenItems { date: day(-days) },
    };
    Some(Command::Finance { action })
}

/// Besides [`assert_fx_rules`]: the dollar account holds the dollars its
/// payments moved, and what vendor credit notes take off their value stays
/// within it.
fn assert_bank_fx_rules(db: &Database, after: &str) {
    assert_fx_rules(db, after);
    let moved = money::sum(db.payments.iter().filter(|p| p.bank_account == "USD").map(|p| if p.direction == PaymentDirection::Incoming { p.amount } else { -p.amount }));
    let booked = money::sum(db.bank_transactions.iter().filter(|t| t.bank_account == "USD" && t.status == BankStatus::Booked).map(|t| t.amount));
    let (own, _) = db.bank_balances("USD", None);
    assert!(util::same_amount(own, money::add(moved, booked)), "{after}: the dollar account holds {own}, its payments moved {moved}");
    // The open dollar lines are totalled on their own, never with the euro ones.
    let open = |t: &&BankTransaction| t.bank_account == "USD" && t.status == BankStatus::Unmatched;
    let dollars = money::sum(db.bank_transactions.iter().filter(open).map(|t| t.amount));
    let s = db.bank_summary();
    let usd = s.unmatched_other.iter().find(|o| o.currency == "USD").map_or(0.0, |o| money::add(o.money_in, -o.money_out));
    assert!(util::same_amount(usd, dollars), "{after}: open dollar lines {dollars}, summary {usd}");
    let euros = money::sum(db.bank_transactions.iter().filter(|t| t.status == BankStatus::Unmatched && db.bank_currency(&t.bank_account).is_empty()).map(|t| t.amount));
    assert!(util::same_amount(money::add(s.unmatched_in, -s.unmatched_out), euros), "{after}: open euro lines {euros}, summary {s:?}");
    for c in db.bills.iter().filter(|b| b.credit_note && b.at_rate()) {
        assert!(c.credit_left() >= -0.005, "{after}: credit note {} has {} left", c.number, c.credit_left());
        assert!((-0.005..=c.total_company() + 0.005).contains(&c.paid_company), "{after}: credit note {} took {} of {}", c.number, c.paid_company, c.total_company());
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Payments through a bank account in dollars, statement lines of it,
    /// customer credit and vendor credit notes in dollars, reversals and
    /// revaluations keep the books balanced and sound at any rates; a
    /// refused operation changes nothing.
    #[test]
    fn dollar_accounts_and_dollar_credit_keep_the_books_sound(then in rate(), now in rate(), ops in prop::collection::vec(bank_fx_op(), 1..16)) {
        let mut db = dollar_bank_company(then, now);
        assert_bank_fx_rules(&db, "setup");
        for op in &ops {
            let Some(cmd) = bank_fx_command(&db, op) else { continue };
            let before = without_audit(&db);
            let label = format!("{op:?}");
            if db.execute(env("admin", cmd)).is_err() {
                prop_assert_eq!(&before, &without_audit(&db), "{} failed but changed data", label);
            }
            assert_bank_fx_rules(&db, &label);
        }
    }
}

// ── production by routings ──

/// One random step on one of three work orders made by a routing.
#[derive(Debug, Clone)]
enum ProdOp {
    Start { wo: usize },
    Report { wo: usize, op: usize, minutes: f64, good: f64, scrap: f64, finish: bool },
    Complete { wo: usize },
    Cancel { wo: usize },
}

fn prod_op() -> impl Strategy<Value = ProdOp> {
    let half = || (0u32..12).prop_map(|n| f64::from(n) / 2.0);
    prop_oneof![
        1 => (0usize..3).prop_map(|wo| ProdOp::Start { wo }),
        5 => (0usize..3, 0usize..3, 0u32..300, half(), half(), any::<bool>()).prop_map(|(wo, op, minutes, good, scrap, finish)| ProdOp::Report {
            wo,
            op,
            minutes: f64::from(minutes),
            good,
            scrap: (scrap / 2.0).floor(),
            finish,
        }),
        1 => (0usize..3).prop_map(|wo| ProdOp::Complete { wo }),
        1 => (0usize..3).prop_map(|wo| ProdOp::Cancel { wo }),
    ]
}

/// Parts at odd costs, a product made of them by three operations (one of
/// them losing 10 %) at odd rates, and three planned work orders.
fn prod_company() -> Database {
    let mut db = Database::fresh(TODAY);
    let save = |db: &mut Database, kind: EntityKind, record: Value| db.execute(env("admin", Command::Save { kind, record })).unwrap().id.unwrap();
    let a = save(&mut db, EntityKind::Product, json!({"sku": "A", "name": "A", "kind": "Stockable", "cost_price": 3.33, "active": true}));
    let b = save(&mut db, EntityKind::Product, json!({"sku": "B", "name": "B", "kind": "Stockable", "cost_price": 0.07, "active": true}));
    let made = save(&mut db, EntityKind::Product, json!({"sku": "M", "name": "M", "kind": "Stockable", "cost_price": 0.0, "active": true}));
    let wh = db.warehouses[0].id;
    for (p, cost) in [(a, 3.33), (b, 0.07)] {
        save(&mut db, EntityKind::StockMove, json!({"date": TODAY, "product_id": p, "warehouse_id": wh, "quantity": 1000.0, "unit_cost": cost}));
    }
    let bom = save(&mut db, EntityKind::Bom, json!({"product_id": made, "quantity": 1.0, "components": [{"product_id": a, "quantity": 3.0}, {"product_id": b, "quantity": 7.0}]}));
    let center = |code: &str, rate: f64| json!({"code": code, "name": code, "mon": 8.0, "tue": 8.0, "wed": 8.0, "thu": 8.0, "fri": 8.0, "machines": 1, "machine_rate": rate, "labor_rate": 11.11});
    let c1 = save(&mut db, EntityKind::WorkCenter, center("C1", 47.5));
    let c2 = save(&mut db, EntityKind::WorkCenter, center("C2", 13.13));
    let ops = json!([
        {"name": "One", "work_center_id": c1, "setup_minutes": 25.0, "run_minutes": 7.0, "yield_pct": 90.0},
        {"name": "Two", "work_center_id": c2, "run_minutes": 11.0},
        {"name": "Three", "work_center_id": c1, "setup_minutes": 5.0, "run_minutes": 3.0, "quality_check": true},
    ]);
    save(&mut db, EntityKind::Routing, json!({"bom_id": bom, "operations": ops}));
    for qty in [5.0, 3.0, 7.0] {
        save(&mut db, EntityKind::WorkOrder, json!({"bom_id": bom, "quantity": qty, "planned_date": TODAY}));
    }
    db
}

fn prod_command(db: &Database, op: &ProdOp) -> Command {
    let id = |wo: usize| db.work_orders.iter().map(|w| w.id).nth(wo).unwrap_or(0);
    match *op {
        ProdOp::Start { wo } => Command::StartWorkOrder { id: id(wo) },
        ProdOp::Report { wo, op, minutes, good, scrap, finish } => {
            let report = OperationReport { setup_minutes: 0.0, run_minutes: minutes, good, scrap, finish, ..Default::default() };
            Command::Production { action: ProductionAction::ReportOperation { work_order_id: id(wo), operation: op, report } }
        }
        ProdOp::Complete { wo } => Command::CompleteWorkOrder { id: id(wo), at_standard: true },
        ProdOp::Cancel { wo } => Command::Cancel { kind: EntityKind::WorkOrder, id: id(wo) },
    }
}

fn assert_production_rules(db: &Database, after: &str) {
    assert_rules(db, after);
    let report = db.integrity_check(&format!("{TODAY}T10:00:00"));
    let critical: Vec<_> = report.findings().filter(|f| f.severity == Severity::Critical).map(|f| f.message.clone()).collect();
    assert!(critical.is_empty(), "{after}: critical integrity findings: {critical:?}");
    let mut wip = 0.0;
    for w in db.work_orders.iter() {
        let left = db.wip_balance(&w.number);
        wip = money::add(wip, left);
        if matches!(w.status, WoStatus::Done | WoStatus::Cancelled) {
            assert!(util::same_amount(left, 0.0), "{after}: {} is closed with {left} in work in progress", w.number);
        }
        assert!(w.produced + w.scrapped <= w.quantity / 0.9 + 0.001, "{after}: {} made {} and scrapped {} of {}", w.number, w.produced, w.scrapped, w.quantity);
    }
    assert!(util::same_amount(db.balance_of_code("1250", None), wip), "{after}: work in progress is the work orders' own");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Starting, reporting, completing and cancelling work orders made by a
    /// routing in any order keeps the books sound and the inventory account
    /// at the value of the stock; closed orders leave nothing in work in
    /// progress; a refused step changes nothing.
    #[test]
    fn production_keeps_inventory_and_work_in_progress_sound(ops in prop::collection::vec(prod_op(), 1..24)) {
        let mut db = prod_company();
        assert_production_rules(&db, "setup");
        for op in &ops {
            let cmd = prod_command(&db, op);
            let before = without_audit(&db);
            let label = format!("{op:?}");
            if db.execute(env("admin", cmd)).is_err() {
                prop_assert_eq!(&before, &without_audit(&db), "{} failed but changed data", label);
            }
            assert_production_rules(&db, &label);
        }
    }
}
