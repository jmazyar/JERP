//! Robustness tests: whatever a client sends, the engine answers with a
//! result or an error. It never panics, never hangs, and a refused command
//! never leaves half a change behind.
//!
//! Run with `cargo test -p jerp-core --test robustness`. The number of random
//! cases can be raised for a longer soak: `PROPTEST_CASES=2000 cargo test …`.

use jerp_core::*;
use proptest::prelude::*;
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};

const TODAY: &str = "2026-12-13";

fn without_audit(db: &Database) -> Value {
    let mut v = serde_json::to_value(db).unwrap();
    v["audit_log"] = Value::Null;
    v
}

/// Execute and check the contract every command must keep.
fn execute_safely(db: &mut Database, user: &str, cmd: Command) -> Result<Outcome, String> {
    let label = format!("{cmd:?}");
    let label: String = label.chars().take(300).collect();
    let before = without_audit(db);
    // A copy shares the records with `db` but keeps them as they are.
    let copy = db.clone();
    // Commands that replace all data are validated as a whole instead.
    let in_place = !matches!(cmd, Command::Import { .. } | Command::ClearAll { .. } | Command::ResetDemo { .. });
    let env = Envelope { user: user.into(), now: format!("{TODAY}T10:00:00"), cmd };
    let result = catch_unwind(AssertUnwindSafe(|| db.execute_undoable(env))).unwrap_or_else(|_| panic!("panicked on {label}"));
    match result {
        Err(e) => {
            assert_eq!(before, without_audit(db), "refused but changed data: {label}");
            Err(e)
        }
        Ok((out, undo)) => {
            db.validate_changes(&Database::default()).unwrap_or_else(|e| panic!("accepted invalid data ({e}): {label}"));
            // What the command changed (from its journal) is what differs from the copy.
            if in_place {
                db.validate_changes(&copy).unwrap_or_else(|e| panic!("accepted a change that fails validation ({e}): {label}"));
            }
            let mut snap = store::Snapshot::default();
            snap.commit(snap.diff(&copy).unwrap().1);
            let rows = |c: store::Changes| {
                let mut u: Vec<_> = c.upserts.into_iter().map(|r| (r.kind, r.id, r.data)).collect();
                let mut d = c.deletes;
                u.sort();
                d.sort();
                (u, d)
            };
            let full = rows(snap.diff(db).unwrap().0);
            assert_eq!(full, rows(snap.diff_since(undo.before(), db).unwrap().0), "rows to store: {label}");
            // Taking it back restores exactly.
            let after = db.clone();
            db.undo(undo);
            assert_eq!(before, without_audit(db), "undo: {label}");
            *db = after;
            Ok(out)
        }
    }
}

/// Any JSON value, with a bias towards the shapes records use.
fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| json!(n)),
        prop_oneof![any::<f64>(), Just(1e300), Just(-0.0), Just(f64::MAX)].prop_map(|n| json!(n)),
        prop_oneof![
            ".{0,12}",
            Just("2024-02-30".to_string()),
            Just("2026-12-13".to_string()),
            Just("9999-99-99".to_string()),
            Just("'; DROP TABLE records; --".to_string()),
            Just("<script>alert(1)</script>".to_string()),
            Just("ü€😀".repeat(50)),
        ]
        .prop_map(Value::String),
    ];
    leaf.prop_recursive(3, 24, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::btree_map(
                prop_oneof![
                    Just("id".to_string()),
                    Just("customer_id".to_string()),
                    Just("product_id".to_string()),
                    Just("date".to_string()),
                    Just("end_date".to_string()),
                    Just("quantity".to_string()),
                    Just("unit_price".to_string()),
                    Just("lines".to_string()),
                    Just("status".to_string()),
                    "[a-z_]{1,10}",
                ],
                inner,
                0..6
            )
            .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

fn kinds() -> Vec<EntityKind> {
    EntityKind::ALL.iter().filter_map(|k| EntityKind::parse(k)).collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// A blank record of any kind, with random fields overwritten, is either
    /// saved as valid data or refused without a trace.
    #[test]
    fn random_records_are_saved_valid_or_refused(kind in 0usize..200, fields in prop::collection::btree_map("[a-z_]{2,14}", any_json(), 0..6), keep_fields in any::<bool>()) {
        let mut db = Database::demo(TODAY);
        let kinds = kinds();
        let kind = kinds[kind % kinds.len()];
        let mut record = if keep_fields { db.new_record(kind, TODAY) } else { json!({}) };
        for (k, v) in fields {
            record[k] = v;
        }
        let _ = execute_safely(&mut db, "admin", Command::Save { kind, record });
    }

    /// Existing records changed at random: the same contract.
    #[test]
    fn random_changes_to_existing_records(kind in 0usize..200, index in 0usize..50, field in "[a-z_]{2,14}", value in any_json()) {
        let mut db = Database::demo(TODAY);
        let kinds = kinds();
        let kind = kinds[kind % kinds.len()];
        let all = db.list_values(kind);
        let Some(mut record) = all.get(index % all.len().max(1)).cloned() else { return Ok(()) };
        let field = record.as_object().and_then(|o| o.keys().nth(index % o.len().max(1)).cloned()).unwrap_or(field);
        record[field] = value;
        let _ = execute_safely(&mut db, "admin", Command::Save { kind, record });
    }

    /// Any command decoded from random JSON (as a client could send it) is
    /// safe, for every role.
    #[test]
    fn random_commands_from_the_wire(cmd in any_json(), tag in 0usize..COMMAND_TYPES.len(), user in prop_oneof![Just("admin"), Just("lukas"), Just("paul"), Just(""), Just("nobody")]) {
        let mut cmd = if cmd.is_object() { cmd } else { json!({}) };
        cmd["type"] = json!(COMMAND_TYPES[tag % COMMAND_TYPES.len()]);
        if let Ok(cmd) = serde_json::from_value::<Command>(cmd) {
            if matches!(cmd, Command::ResetDemo { .. }) {
                return Ok(());
            }
            let mut db = Database::demo(TODAY);
            let _ = execute_safely(&mut db, user, cmd);
        }
    }
}

const COMMAND_TYPES: &[&str] = &[
    "Save", "Delete", "SetStage", "Cancel", "ConfirmSalesOrder", "DeliverSalesOrder", "InvoiceSalesOrder", "ConvertLead",
    "QuoteOpportunity", "OrderPurchase", "ReceivePurchase", "BillPurchase", "PostInvoice", "PostBill", "SettleVendorCredit", "PostJournal",
    "RegisterPayment", "RunDepreciation", "CloseBooks", "ImportBank", "AutoReconcile", "MatchBank", "BookBank", "UnmatchBank",
    "RemindInvoice", "ReceiveReturn", "CreditReturn", "RefundReturn", "BillContracts", "RenewContract", "SubmitRequisition",
    "DecideRequisition", "OrderRequisition", "RequestQuotes", "SendRfq", "AwardRfq", "RunMrp", "PlanMaintenance", "CompleteMaintenance", "InvoiceProject",
    "DecideTime", "ApproveProjectTime",
    "RejectCandidate", "SubmitOffer", "DecideOffer", "ReviseOffer", "SendOffer", "RespondOffer", "EmailCandidate", "AnonymizeCandidate",
    "PurgeCandidates", "StartWorkOrder", "CompleteWorkOrder", "ShipTransfer", "CompleteTransfer", "ReverseTransfer", "DecideLeave", "DecideExpense", "PayExpenses", "RunPayroll", "ImportPayroll", "PayPayroll", "UndoPayroll",
    "HireCandidate", "Apply", "Attach", "SetPassword", "UpdateSettings", "ResetDemo", "ClearAll", "Import", "RecordFeedback", "ImportRecords",
    "SendDocument", "SetNotifyPrefs", "SetPrefs", "MergeRecords", "ReviseQuote", "ExpireQuotes", "AnonymizePerson", "PurgePersonalData",
    "CreateDelivery", "ShipDelivery", "CreateReceipt", "ValidateReceipt", "ReturnToVendor", "ReverseReceipt", "DraftVendorBill",
    "ApproveBillVariance", "PostCount", "ScanItem", "RunMrpFor", "Finance", "Portal", "SupplierPortal", "Warehouse",
    "Production", "RunDateRules",
];

/// Every command that names a record, given ids that do not exist.
#[test]
fn unknown_ids_are_refused() {
    for tag in COMMAND_TYPES {
        for id in [0u64, 9_999_999, u64::MAX] {
            let cmd = json!({"type": tag, "id": id, "kind": "Invoice", "doc_id": id, "payment_id": id, "account_id": id,
                "user_id": id, "job_id": id, "approve": true, "accept": true, "stage": "Won", "reason": "x",
                "subject": "x", "body": "x", "direction": "Incoming", "amount": 1.0, "method": "Bank", "date": TODAY, "reference": ""});
            let Ok(cmd) = serde_json::from_value::<Command>(cmd) else { continue };
            if cmd.target().is_none() && !matches!(cmd, Command::RegisterPayment { .. } | Command::MatchBank { .. } | Command::BookBank { .. }) {
                continue;
            }
            let mut db = Database::demo(TODAY);
            assert!(execute_safely(&mut db, "admin", cmd).is_err(), "{tag} accepted id {id}");
        }
    }
}

/// Batch commands with extreme parameters finish quickly or are refused.
#[test]
fn extreme_parameters_finish() {
    let cases = [
        Command::BillContracts { date: "9999-12-31".into() },
        Command::BillContracts { date: "0001-01-01".into() },
        Command::BillContracts { date: "2024-02-30".into() },
        Command::PlanMaintenance { days: u32::MAX },
        Command::PurgeCandidates { months: 0 },
        Command::PurgeCandidates { months: u32::MAX },
        Command::RunPayroll { period: "9999-99".into() },
        Command::RunDepreciation { period: "0000-00".into() },
        Command::CloseBooks { until: "9999-12-31".into() },
        Command::ImportBank { csv: "date,amount\n".repeat(10_000) },
        Command::ImportBank { csv: "\u{0}\u{1}\u{2},,,\n;;;".into() },
        import_customers(MAX_IMPORT_ROWS, true),
        import_customers(MAX_IMPORT_ROWS + 1, false),
    ];
    for cmd in cases {
        let label = format!("{:.80}", format!("{cmd:?}"));
        let started = std::time::Instant::now();
        let mut db = Database::demo(TODAY);
        let _ = execute_safely(&mut db, "admin", cmd);
        assert!(started.elapsed().as_secs() < 20, "{label} took {:?}", started.elapsed());
    }
}

/// A file of `n` new customers.
fn import_customers(n: usize, dry_run: bool) -> Command {
    let rows = (0..n).map(|i| vec![format!("Customer {i}"), format!("c{i}@example.com")]).collect();
    Command::ImportRecords { kind: ImportKind::Customers, columns: vec!["Name".into(), "E-mail".into()], rows, decimal_comma: false, date: String::new(), dry_run }
}

/// The data a client gets back always parses again into the same data: the
/// app, the server and backups all depend on it.
#[test]
fn serialization_round_trips() {
    let db = Database::demo(TODAY);
    let text = serde_json::to_string(&db).unwrap();
    let back: Database = serde_json::from_str(&text).unwrap();
    assert_eq!(text, serde_json::to_string(&back).unwrap());
    for user in &db.users {
        let view = db.view_for(Some(user));
        let text = serde_json::to_string(&view).unwrap();
        assert!(serde_json::from_str::<Database>(&text).is_ok(), "view for {} does not parse", user.username);
    }
}
