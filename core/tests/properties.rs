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
