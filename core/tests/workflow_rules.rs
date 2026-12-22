//! Workflow rules of the company's own ("when … if … then …"): set up in the
//! settings without code, run by the engine right after a command, as part
//! of it. Run them with `cargo test -p jerp-core --test workflow_rules`; see
//! docs/TESTING.md for the whole test catalog.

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

/// The books balance and every stored record passes validation.
fn assert_sound(db: &Database) {
    let tb = db.trial_balance(None, None);
    let debit = money::sum(tb.iter().map(|r| r.debit));
    let credit = money::sum(tb.iter().map(|r| r.credit));
    assert!(util::same_amount(debit, credit), "trial balance {debit} vs {credit}");
    db.validate_changes(&Database::default()).unwrap_or_else(|e| panic!("invalid data: {e}"));
}

fn save(db: &mut Database, user: &str, kind: EntityKind, record: Value) -> Id {
    run(db, user, Command::Save { kind, record }).id.expect("saved record id")
}

fn user(db: &Database, name: &str) -> User {
    db.users.iter().find(|u| u.username == name).cloned().expect("a demo user")
}

/// Save `rules` as the company's workflow rules (as the administrator).
fn set_rules(db: &mut Database, rules: Vec<WorkflowRule>) {
    let mut settings = db.settings.clone();
    settings.workflows.rules = rules;
    run(db, "admin", Command::UpdateSettings { settings });
}

fn condition(field: &str, op: ConditionOp, value: &str) -> RuleCondition {
    RuleCondition { field: field.into(), op, value: value.into() }
}

fn to_role(action: ActionKind, role: Role, subject: &str, days: u32) -> RuleAction {
    RuleAction { action, recipient: Recipient::Role, role, subject: subject.into(), days, ..Default::default() }
}

/// Sales orders over 50,000 for customers abroad: the warehouse plans the
/// transport, the managers hear of it.
fn large_export_rule() -> WorkflowRule {
    WorkflowRule {
        name: "Large export order".into(),
        active: true,
        kind: EntityKind::SalesOrder,
        trigger: RuleTrigger::StatusChanged,
        value: "Confirmed".into(),
        conditions: vec![condition("total", ConditionOp::Above, "50000"), condition("customer_id.country", ConditionOp::NotEquals, "Germany")],
        actions: vec![
            to_role(ActionKind::CreateTodo, Role::Warehouse, "Plan the transport of {number}", 2),
            to_role(ActionKind::Notify, Role::Manager, "Large export order {number}", 0),
        ],
        ..Default::default()
    }
}

fn customer(db: &Database, name: &str) -> Id {
    db.customers.iter().find(|c| c.name.starts_with(name)).expect("a demo customer").id
}

/// A sales order of one line for the customer named `name`, saved as a quotation.
fn order(db: &mut Database, name: &str, price: f64) -> Id {
    let customer = customer(db, name);
    let product = db.products.iter().find(|p| p.active).expect("a product").id;
    let line = json!({"product_id": product, "quantity": 1.0, "unit_price": price, "tax_rate": 0.0});
    save(db, "lukas", EntityKind::SalesOrder, json!({"customer_id": customer, "date": TODAY, "lines": [line]}))
}

fn todos_of(db: &Database, user: Id) -> Vec<Activity> {
    db.activities.iter().filter(|a| a.kind == ActivityKind::Todo && a.owner_id == Some(user)).cloned().collect()
}

/// The rule log's entries about records (not about the rules being saved).
fn runs(db: &Database) -> Vec<RuleLogEntry> {
    db.workflow_state.log.iter().filter(|e| e.record_kind.is_some()).cloned().collect()
}

fn rule_notices(db: &Database, user: &User) -> Vec<Notice> {
    db.notifications_for(user, TODAY).into_iter().filter(|n| n.kind == NoticeKind::Rule).collect()
}

#[test]
fn a_large_export_order_gives_the_warehouse_a_todo_and_tells_the_managers() {
    let mut db = demo();
    set_rules(&mut db, vec![large_export_rule()]);
    let rule = db.settings.workflows.rules[0].clone();
    assert!(rule.id > 0 && rule.version == 1, "a saved rule gets an id and version 1: {rule:?}");
    let (lea, hannah) = (user(&db, "lea"), user(&db, "hannah"));
    let todos = todos_of(&db, lea.id).len();

    // A small order at home: nothing happens.
    let home = order(&mut db, "Northwind", 60_000.0);
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: home });
    let small = order(&mut db, "Fjord", 900.0);
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: small });
    assert_eq!(todos_of(&db, lea.id).len(), todos);
    assert!(rule_notices(&db, &hannah).is_empty());
    assert!(runs(&db).is_empty(), "{:?}", runs(&db));

    // A large one to Denmark: a to-do for the warehouse, due in two days, and
    // a notice for the managers.
    let export = order(&mut db, "Fjord", 60_000.0);
    // Saving the draft starts nothing: the rule waits for the confirmation.
    assert_eq!(todos_of(&db, lea.id).len(), todos);
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: export });
    let number = db.get::<SalesOrder>(export).unwrap().number.clone();
    let new: Vec<Activity> = todos_of(&db, lea.id).into_iter().skip(todos).collect();
    assert_eq!(new.len(), 1, "{new:?}");
    assert_eq!(new[0].subject, format!("Plan the transport of {number}"));
    assert_eq!(new[0].date, util::add_days(TODAY, 2));
    assert_eq!(new[0].customer_id, Some(customer(&db, "Fjord")));
    let notices = rule_notices(&db, &hannah);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].title, format!("Large export order {number}"));
    assert_eq!((notices[0].record_kind, notices[0].record_id), (Some(EntityKind::SalesOrder), export));
    // Only the people the rule names hear of it.
    assert!(rule_notices(&db, &user(&db, "paul")).is_empty());

    // The rule log and the audit log say which rule (and version) did it.
    let log = runs(&db);
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].ok && log[0].version == 1 && log[0].record == export, "{log:?}");
    let audit = db.audit_log.iter().rev().find(|a| a.action == "Workflow rule: Large export order").expect("audited");
    assert_eq!(audit.user, "system");
    assert!(audit.details.contains("version 1"), "{}", audit.details);

    // Each change of the rule gives it a new version; saving it unchanged does not.
    let same = db.settings.workflows.rules.clone();
    set_rules(&mut db, same);
    assert_eq!(db.settings.workflows.rules[0].version, 1);
    let mut changed = db.settings.workflows.rules.clone();
    changed[0].conditions[0].value = "40000".into();
    set_rules(&mut db, changed);
    assert_eq!(db.settings.workflows.rules[0].version, 2);
    assert_eq!(db.settings.workflows.rules[0].id, rule.id);
    // The log stays when the rules are saved.
    assert!(runs(&db).iter().any(|e| e.record == export));
    assert_sound(&db);
}

#[test]
fn a_certificate_running_out_in_30_days_reminds_hr_and_its_holder_once() {
    let mut db = demo();
    let paul = user(&db, "paul");
    let felix = user(&db, "felix");
    set_rules(
        &mut db,
        vec![WorkflowRule {
            name: "Certificate runs out".into(),
            active: true,
            kind: EntityKind::Training,
            trigger: RuleTrigger::DateAhead,
            field: "valid_until".into(),
            days: 30,
            actions: vec![
                to_role(ActionKind::Notify, Role::Hr, "{title} runs out on {valid_until}", 0),
                RuleAction { action: ActionKind::CreateTodo, recipient: Recipient::Owner, subject: "Renew {title}".into(), days: 7, ..Default::default() },
            ],
            ..Default::default()
        }],
    );
    let until = util::add_days(TODAY, 20);
    let training = save(
        &mut db,
        "felix",
        EntityKind::Training,
        json!({"employee_id": paul.employee_id, "title": "Crane operator", "kind": "Certificate", "issued_on": "2024-01-10", "valid_until": until}),
    );
    // Saving it starts no date rule: they are checked once a day.
    assert!(rule_notices(&db, &felix).is_empty());
    assert!(db.date_rules_due(TODAY));

    let todos = todos_of(&db, paul.id).len();
    let out = run(&mut db, "admin", Command::RunDateRules { date: String::new() });
    assert!(out.message.starts_with("Date rules checked"), "{}", out.message);
    assert!(!db.date_rules_due(TODAY));
    let notices = rule_notices(&db, &felix);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].title.contains("Crane operator") && notices[0].title.contains(&until), "{}", notices[0].title);
    assert_eq!(notices[0].record_id, training);
    let new: Vec<Activity> = todos_of(&db, paul.id).into_iter().skip(todos).collect();
    assert_eq!(new.len(), 1, "{new:?}");
    assert_eq!(new[0].subject, "Renew Crane operator");
    assert_eq!(new[0].date, util::add_days(TODAY, 7));

    // Run again the same day: nothing twice.
    run(&mut db, "admin", Command::RunDateRules { date: String::new() });
    assert_eq!(rule_notices(&db, &felix).len(), 1);
    assert_eq!(todos_of(&db, paul.id).len(), todos + 1);
    // Only administrators run them.
    refused(&mut db, "felix", Command::RunDateRules { date: String::new() });
    assert_sound(&db);
}

#[test]
fn a_rule_may_not_set_money_statuses_or_numbers() {
    let mut db = demo();
    let set = |kind: EntityKind, field: &str, value: &str| WorkflowRule {
        name: "Sets a field".into(),
        active: true,
        kind,
        trigger: RuleTrigger::Changed,
        actions: vec![RuleAction { action: ActionKind::SetField, field: field.into(), value: value.into(), ..Default::default() }],
        ..Default::default()
    };
    for (kind, field, value) in [
        (EntityKind::SalesOrder, "status", "Confirmed"),
        (EntityKind::Customer, "credit_limit", "1000000"),
        (EntityKind::Invoice, "number", "INV-1"),
        (EntityKind::Employee, "salary", "1"),
        (EntityKind::JournalEntry, "memo", "x"),
    ] {
        let mut settings = db.settings.clone();
        settings.workflows.rules = vec![set(kind, field, value)];
        let e = refused(&mut db, "admin", Command::UpdateSettings { settings });
        assert!(!e.is_empty(), "{kind:?}.{field}");
    }
    // A plain field is fine.
    set_rules(&mut db, vec![set(EntityKind::Customer, "industry", "Logistics")]);
    assert_eq!(db.settings.workflows.rules.len(), 1);
    // Only administrators change the rules.
    let mut settings = db.settings.clone();
    settings.workflows.rules.clear();
    refused(&mut db, "lukas", Command::UpdateSettings { settings });
}

#[test]
fn a_failing_rule_never_stops_the_change_and_is_logged() {
    let mut db = demo();
    // A product has no owner to notify.
    set_rules(
        &mut db,
        vec![WorkflowRule {
            name: "Tell the owner".into(),
            active: true,
            kind: EntityKind::Product,
            trigger: RuleTrigger::Created,
            actions: vec![RuleAction { action: ActionKind::Notify, recipient: Recipient::Owner, ..Default::default() }],
            ..Default::default()
        }],
    );
    let products = db.products.len();
    let id = save(&mut db, "admin", EntityKind::Product, json!({"name": "Workflow widget", "sku": "WF-1", "kind": "Service", "sale_price": 10.0}));
    assert_eq!(db.products.len(), products + 1);
    assert!(db.get::<Product>(id).is_some());
    let log = runs(&db);
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(!log[0].ok && log[0].record == id && log[0].message.contains("owner"), "{log:?}");
    assert_sound(&db);
}

#[test]
fn rules_do_not_start_rules_nor_themselves() {
    let mut db = demo();
    let admin = user(&db, "admin");
    set_rules(
        &mut db,
        vec![
            // Any change of a customer sets its industry …
            WorkflowRule {
                name: "Mark changed customers".into(),
                active: true,
                kind: EntityKind::Customer,
                trigger: RuleTrigger::Changed,
                actions: vec![RuleAction { action: ActionKind::SetField, field: "industry".into(), value: "Checked".into(), ..Default::default() }],
                ..Default::default()
            },
            // … which would start this one, were rules started by rules.
            WorkflowRule {
                name: "Industry changed".into(),
                active: true,
                kind: EntityKind::Customer,
                trigger: RuleTrigger::FieldChanged,
                field: "industry".into(),
                actions: vec![RuleAction { action: ActionKind::Notify, recipient: Recipient::User, user: admin.id, ..Default::default() }],
                ..Default::default()
            },
        ],
    );
    let id = customer(&db, "Kestrel");
    let mut record = db.get_value(EntityKind::Customer, id).unwrap();
    record["phone"] = json!("+49 89 555 0199");
    save(&mut db, "lukas", EntityKind::Customer, record);
    assert_eq!(db.get::<Customer>(id).unwrap().industry, "Checked");
    let log = runs(&db);
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].rule_name, "Mark changed customers");
    assert!(rule_notices(&db, &admin).is_empty());
    // The rule's own change does not start it again: one entry per command.
    let mut record = db.get_value(EntityKind::Customer, id).unwrap();
    record["phone"] = json!("+49 89 555 0198");
    save(&mut db, "lukas", EntityKind::Customer, record);
    assert_eq!(runs(&db).len(), 2);
    assert_sound(&db);
}

#[test]
fn what_rules_did_is_taken_back_with_the_command() {
    let mut db = demo();
    set_rules(&mut db, vec![large_export_rule()]);
    let lea = user(&db, "lea");
    let export = order(&mut db, "Fjord", 60_000.0);
    let before = without_audit(&db);
    let audit = db.audit_log.len();

    // Taken back (the server could not store it): the to-do, the notice and
    // the log entry go with the confirmation.
    let (_, undo) = db
        .execute_undoable(Envelope { user: "lukas".into(), now: format!("{TODAY}T10:00:00"), cmd: Command::ConfirmSalesOrder { id: export } })
        .unwrap();
    assert!(!runs(&db).is_empty());
    db.undo(undo);
    assert_eq!(before, without_audit(&db));
    assert_eq!(db.audit_log.len(), audit);
    assert!(todos_of(&db, lea.id).iter().all(|a| !a.notes.contains("Large export order")));

    // Refused: nothing happens, and no rule runs.
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: export });
    let after = runs(&db).len();
    refused(&mut db, "lukas", Command::ConfirmSalesOrder { id: export });
    assert_eq!(runs(&db).len(), after);
    assert_sound(&db);
}

#[test]
fn a_rule_can_be_tried_on_a_record_without_changing_anything() {
    let mut db = demo();
    let rule = large_export_rule();
    let export = order(&mut db, "Fjord", 60_000.0);
    let before = without_audit(&db);
    let test = db.test_rule(&rule, export, &format!("{TODAY}T10:00:00"));
    assert!(test.would_run, "{:?}", test.lines);
    assert!(test.lines.iter().any(|l| l.contains("To-do")), "{:?}", test.lines);
    assert_eq!(before, without_audit(&db));
    let home = order(&mut db, "Northwind", 60_000.0);
    assert!(!db.test_rule(&rule, home, &format!("{TODAY}T10:00:00")).would_run);
}

#[test]
fn others_see_neither_the_rules_nor_the_log() {
    let mut db = demo();
    set_rules(&mut db, vec![large_export_rule()]);
    let export = order(&mut db, "Fjord", 60_000.0);
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: export });
    let seen = db.view_for(Some(&user(&db, "lukas")));
    assert!(seen.settings.workflows.rules.is_empty() && seen.workflow_state.log.is_empty());
    // Their own notices only.
    assert!(seen.workflow_state.notices.iter().all(|n| n.users == vec![user(&db, "lukas").id]));
    let admin = db.view_for(Some(&user(&db, "admin")));
    assert_eq!(admin.settings.workflows.rules.len(), 1);
}

#[test]
fn a_status_trigger_waits_for_a_real_status() {
    let mut db = demo();
    assert!(statuses_of(EntityKind::SalesOrder).contains(&"Confirmed"));
    assert!(statuses_of(EntityKind::Lead).contains(&"Converted"), "also the statuses set by buttons");
    assert!(statuses_of(EntityKind::Opportunity).len() > 1, "stages count");
    assert!(statuses_of(EntityKind::Customer).is_empty());
    let mut rule = large_export_rule();
    rule.value = "Shipped".into();
    let mut settings = db.settings.clone();
    settings.workflows.rules = vec![rule.clone()];
    let why = refused(&mut db, "admin", Command::UpdateSettings { settings });
    assert!(why.contains("not a status") && why.contains("Confirmed"), "{why}");
    // Typed in another case: stored as the status is.
    rule.value = "confirmed".into();
    set_rules(&mut db, vec![rule]);
    assert_eq!(db.settings.workflows.rules[0].value, "Confirmed");
}

#[test]
fn what_rules_do_leaves_the_settings_alone() {
    let mut db = demo();
    set_rules(&mut db, vec![large_export_rule()]);
    let settings = db.settings.clone();
    let export = order(&mut db, "Fjord", 60_000.0);
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: export });
    assert_eq!(runs(&db).len(), 1);
    assert!(!db.workflow_state.notices.is_empty());
    assert!(!workflows::settings_edited(&settings, &db.settings), "a rule run is no edit of the settings");
    assert_eq!(settings, db.settings);
}

#[test]
fn older_data_with_the_rule_log_in_the_settings_still_loads() {
    let mut db = demo();
    set_rules(&mut db, vec![large_export_rule()]);
    let export = order(&mut db, "Fjord", 60_000.0);
    run(&mut db, "lukas", Command::ConfirmSalesOrder { id: export });
    let state = db.workflow_state.clone();
    // As older versions stored it: the log, notices and dates in the settings.
    let mut v = serde_json::to_value(&db).unwrap();
    let old = v.as_object_mut().unwrap().remove("workflow_state").unwrap();
    for (k, x) in old.as_object().unwrap() {
        v["settings"]["workflows"][k] = x.clone();
    }
    let back = Database::from_value(v).unwrap();
    assert_eq!(back.workflow_state, state);
    assert_eq!(back.settings.workflows.rules, db.settings.workflows.rules);
    let saved = serde_json::to_value(&back).unwrap();
    assert!(saved["settings"]["workflows"].get("log").is_none(), "not kept twice");
}
