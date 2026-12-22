//! Company settings: workflow rules of your own ("when … if … then …"),
//! built from dropdowns without code, a test on one record, "Run date rules
//! now" and the rule log.

use jerp_core::{
    meta, rule_fields, rule_kinds, status_field, statuses_of, ActionKind, Command, ConditionOp, EntityKind, Id, Module, Recipient, Role, RuleAction, RuleCondition, RuleField,
    RuleTrigger, Settings, WorkflowRule,
};
use leptos::prelude::*;

use crate::api;
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

/// Most records offered to test a rule on, and values offered for a field.
const OFFERED: usize = 500;

/// The "Workflow rules" card of the company settings.
#[component]
pub fn WorkflowRulesCard(settings: RwSignal<Settings>) -> impl IntoView {
    let st = use_app();
    let s = settings;
    // Drawn again when rules, conditions or actions are added or removed, or
    // change what they show; not while typing.
    let drawn = RwSignal::new(0u32);
    let add = move |_| {
        s.update(|x| {
            x.workflows.rules.push(WorkflowRule {
                name: "New rule".into(),
                kind: EntityKind::SalesOrder,
                actions: vec![RuleAction::default()],
                ..Default::default()
            })
        });
        drawn.update(|n| *n += 1);
    };
    let rows = move || {
        drawn.track();
        let count = s.with_untracked(|x| x.workflows.rules.len());
        if count == 0 {
            return view! { <p class="muted small pad">"No rules yet. Click Add rule: for example, when a sales order is confirmed over 50,000 for a customer abroad, create a to-do for the warehouse and notify the managers."</p> }.into_any();
        }
        (0..count).map(|i| rule_row(i, s, drawn)).collect_view().into_any()
    };
    let run_dates = move |_| st.run(Command::RunDateRules { date: String::new() }, |_| ());
    view! {
        <div class="card">
            <div class="card-head"><h3>"Workflow rules"</h3>
                <button class="btn ghost sm" on:click=add><Icon name="plus"/><span>"Add rule"</span></button>
            </div>
            <p class="muted small pad">"Rules of your own: when a record is created or changed, a field or its status changes, or a date comes up or has passed, and the conditions hold, JERP notifies people, creates a to-do, sets a field, sends an e-mail or adds a comment by itself. Rules run right after the change that starts them and are part of it; what they do is in the audit log (user system) and in the rule log below. A rule that fails never stops the change itself."</p>
            <p class="muted small pad">"Amounts are in the company's currency. In titles and texts, a field name in braces puts in the record's value, e.g. {number} or {customer_id.name}; {record} is the record's name. Rules set plain fields only: amounts, statuses and numbers change through the record's own buttons. Click Save settings to apply the rules; each saved change gives the rule a new version."</p>
            <div class="workflow-rules">{rows}</div>
            <div class="workflow-tools">
                <button class="btn ghost sm" on:click=run_dates disabled=move || st.busy.get()><Icon name="play"/><span>"Run date rules now"</span></button>
                <span class="muted small">"Rules that wait for a date are checked once a day: by the company server with its daily jobs, and by the desktop app when an administrator opens it on a new day. Each record is acted on once per date."</span>
            </div>
            <RuleLog/>
        </div>
    }
}

/// One rule (at `i` in the settings).
fn rule_row(i: usize, s: RwSignal<Settings>, drawn: RwSignal<u32>) -> AnyView {
    let st = use_app();
    let Some(rule) = s.with_untracked(|x| x.workflows.rules.get(i).cloned()) else {
        return ().into_any();
    };
    let redraw = move || drawn.update(|n| *n += 1);
    let change = move |edit: &dyn Fn(&mut WorkflowRule)| {
        s.update(|x| {
            if let Some(r) = x.workflows.rules.get_mut(i) {
                edit(r);
            }
        })
    };
    let fields: Vec<RuleField> = s.with_untracked(|x| rule_fields(x, rule.kind));
    let summary = move || s.with(|x| x.workflows.rules.get(i).map(|r| r.describe(x)).unwrap_or_default());

    let kinds = rule_kinds()
        .into_iter()
        .map(|k| view! { <option value=k.as_str() prop:selected={rule.kind == k}>{meta(k).plural}</option> })
        .collect_view();
    let triggers = RuleTrigger::ALL
        .iter()
        .map(|t| {
            let t = *t;
            view! { <option value=t.as_str() prop:selected={rule.trigger == t}>{t.label()}</option> }
        })
        .collect_view();

    // The field of a field or date trigger.
    let trigger_field = matches!(rule.trigger, RuleTrigger::FieldChanged | RuleTrigger::DateAhead | RuleTrigger::DatePast).then(|| {
        let date = rule.trigger.is_date();
        let options = fields
            .iter()
            .filter(|f| !f.derived && (!date || f.date))
            .map(|f| {
                let selected = rule.field == f.key;
                view! { <option value=f.key.clone() prop:selected=selected>{f.label.clone()}</option> }
            })
            .collect_view();
        view! {
            <label class="field">
                <span class="label">{if date { "Date field" } else { "Field" }}</span>
                <select on:change=move |ev| {
                    let v = event_target_value(&ev);
                    change(&|r| r.field = v.clone());
                    redraw();
                }>
                    <option value="" prop:selected={rule.field.is_empty()}>"—"</option>
                    {options}
                </select>
            </label>
        }
    });
    // The value a field or the status changes to.
    let trigger_value = matches!(rule.trigger, RuleTrigger::FieldChanged | RuleTrigger::StatusChanged).then(|| {
        let key = match rule.trigger {
            RuleTrigger::StatusChanged => status_field(rule.kind).unwrap_or("status").to_string(),
            _ => rule.field.clone(),
        };
        let set = move |v: String| change(&|r| r.value = v.clone());
        let (label, input) = if rule.trigger == RuleTrigger::StatusChanged {
            // The statuses records of this kind can have (the settings refuse others).
            let current = rule.value.clone();
            let options = statuses_of(rule.kind)
                .into_iter()
                .map(|x| {
                    let selected = x.eq_ignore_ascii_case(current.trim());
                    view! { <option value=x prop:selected=selected>{fmt::humanize(x)}</option> }
                })
                .collect_view();
            let input = view! {
                <select aria-label="Status" on:change=move |ev| { set(event_target_value(&ev)); }>
                    <option value="" prop:selected={current.trim().is_empty()}>"Choose a status…"</option>
                    {options}
                </select>
            };
            ("Status", input.into_any())
        } else {
            ("Changes to (empty: any change)", value_input(&fields, &key, &rule.value, "", set))
        };
        view! {
            <label class="field">
                <span class="label">{label}</span>
                {input}
            </label>
        }
    });
    let days = rule.trigger.is_date().then(|| {
        let label = if rule.trigger == RuleTrigger::DateAhead { "Days before the date" } else { "Days after the date" };
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="number" min="0" max="3650" step="1" class="num" prop:value=rule.days.to_string() on:input=move |ev| {
                    let v = event_target_value(&ev).trim().parse::<u32>().unwrap_or(0);
                    change(&|r| r.days = v);
                }/>
            </label>
        }
    });

    let conditions = rule.conditions.iter().enumerate().map(|(n, c)| condition_row(i, n, c, &fields, s, drawn)).collect_view();
    let actions = rule.actions.iter().enumerate().map(|(n, a)| action_row(i, n, a, &fields, s, drawn)).collect_view();
    let add_condition = move |_| {
        change(&|r| r.conditions.push(RuleCondition::default()));
        redraw();
    };
    let add_action = move |_| {
        change(&|r| r.actions.push(RuleAction::default()));
        redraw();
    };
    let any = rule.any;

    // A test on one record: what would happen now.
    let record = RwSignal::new(Id::default());
    let result = RwSignal::new(Vec::<String>::new());
    let records = st
        .db
        .with_untracked(|d| d.options(rule.kind))
        .into_iter()
        .take(OFFERED)
        .map(|(id, title)| view! { <option value=id.to_string()>{title}</option> })
        .collect_view();
    let test = move |_| {
        let id = record.get_untracked();
        if id == 0 {
            result.set(vec!["Choose a record to test the rule on.".into()]);
            return;
        }
        let Some(r) = s.with_untracked(|x| x.workflows.rules.get(i).cloned()) else { return };
        let found = st.db.with_untracked(|d| d.test_rule(&r, id, &api::now()));
        result.set(found.lines);
    };

    let version = (rule.version > 0).then(|| view! { <span class="badge gray">{format!("Version {}", rule.version)}</span> });
    view! {
        <div class={if rule.active { "workflow-rule" } else { "workflow-rule inactive" }}>
            <div class="workflow-rule-head">
                <strong>{rule.name.clone()}</strong>
                {version}
                <span class="custom-field-tools">
                    <label class="switch" title="Active">
                        <input type="checkbox" aria-label="Active" prop:checked=rule.active on:change=move |ev| {
                            let v = event_target_checked(&ev);
                            change(&|r| r.active = v);
                        }/>
                        <span class="slider"></span>
                    </label>
                    <button class="icon-btn sm" title="Remove this rule" aria-label="Remove this rule" on:click=move |_| {
                        s.update(|x| {
                            if i < x.workflows.rules.len() {
                                x.workflows.rules.remove(i);
                            }
                        });
                        redraw();
                    }><Icon name="trash"/></button>
                </span>
            </div>
            <p class="muted small">{summary}</p>
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Name"</span>
                    <input type="text" prop:value=rule.name.clone() on:input=move |ev| {
                        let v = event_target_value(&ev);
                        change(&|r| r.name = v.clone());
                    }/>
                </label>
                <label class="field">
                    <span class="label">"When a record of"</span>
                    <select on:change=move |ev| {
                        if let Some(k) = EntityKind::parse(&event_target_value(&ev)) {
                            change(&|r| {
                                r.kind = k;
                                r.field.clear();
                                r.value.clear();
                                r.conditions.clear();
                                for a in &mut r.actions {
                                    a.field.clear();
                                    a.value.clear();
                                }
                            });
                            redraw();
                        }
                    }>{kinds}</select>
                </label>
                <label class="field">
                    <span class="label">"…"</span>
                    <select on:change=move |ev| {
                        if let Some(t) = RuleTrigger::parse(&event_target_value(&ev)) {
                            change(&|r| {
                                r.trigger = t;
                                r.field.clear();
                                r.value.clear();
                            });
                            redraw();
                        }
                    }>{triggers}</select>
                </label>
                {trigger_field}
                {trigger_value}
                {days}
            </div>
            <div class="workflow-sub">
                <div class="workflow-sub-head">
                    <span class="label">"If"</span>
                    <select aria-label="All or any of the conditions" on:change=move |ev| {
                        let v = event_target_value(&ev) == "any";
                        change(&|r| r.any = v);
                    }>
                        <option value="all" prop:selected={!any}>"all conditions hold"</option>
                        <option value="any" prop:selected=any>"any condition holds"</option>
                    </select>
                    <button class="btn ghost sm" on:click=add_condition><Icon name="plus"/><span>"Add condition"</span></button>
                </div>
                {conditions}
            </div>
            <div class="workflow-sub">
                <div class="workflow-sub-head">
                    <span class="label">"Then"</span>
                    <button class="btn ghost sm" on:click=add_action><Icon name="plus"/><span>"Add action"</span></button>
                </div>
                {actions}
            </div>
            <div class="workflow-sub">
                <div class="workflow-sub-head">
                    <span class="label">"Test"</span>
                    <select aria-label="Record to test the rule on" on:change=move |ev| { record.set(event_target_value(&ev).parse::<Id>().unwrap_or(0)); }>
                        <option value="0">"Choose a record…"</option>
                        {records}
                    </select>
                    <button class="btn ghost sm" on:click=test><Icon name="check-circle"/><span>"Test on this record"</span></button>
                </div>
                <ul class="workflow-test">{move || result.get().into_iter().map(|l| view! { <li>{l}</li> }).collect_view()}</ul>
            </div>
        </div>
    }
    .into_any()
}

/// The value to compare with or to set: a dropdown of the field's choices
/// or of the records it links to, otherwise a text box.
fn value_input(fields: &[RuleField], key: &str, current: &str, hint: &'static str, set: impl Fn(String) + Copy + Send + Sync + 'static) -> AnyView {
    let options: Vec<(String, String)> = match fields.iter().find(|f| f.key == key) {
        Some(RuleField { link: Some(link), .. }) => {
            let st = use_app();
            st.db.with_untracked(|d| d.options(*link)).into_iter().take(OFFERED).map(|(id, title)| (id.to_string(), title)).collect()
        }
        Some(f) => f.choices.iter().map(|c| (c.clone(), c.clone())).collect(),
        None => Vec::new(),
    };
    if options.is_empty() {
        return view! {
            <input type="text" aria-label="Value" placeholder=hint prop:value=current.to_string() on:input=move |ev| { set(event_target_value(&ev)); }/>
        }
        .into_any();
    }
    let options = options
        .into_iter()
        .map(|(value, label)| {
            let selected = value == current;
            view! { <option value=value prop:selected=selected>{label}</option> }
        })
        .collect_view();
    view! {
        <select aria-label="Value" on:change=move |ev| { set(event_target_value(&ev)); }>
            <option value="" prop:selected={current.is_empty()}>"—"</option>
            {options}
        </select>
    }
    .into_any()
}

/// One condition (`n`) of rule `i`.
fn condition_row(i: usize, n: usize, c: &RuleCondition, fields: &[RuleField], s: RwSignal<Settings>, drawn: RwSignal<u32>) -> AnyView {
    let redraw = move || drawn.update(|x| *x += 1);
    let change = move |edit: &dyn Fn(&mut RuleCondition)| {
        s.update(|x| {
            if let Some(c) = x.workflows.rules.get_mut(i).and_then(|r| r.conditions.get_mut(n)) {
                edit(c);
            }
        })
    };
    let options = fields
        .iter()
        .map(|f| {
            let selected = f.key == c.field;
            view! { <option value=f.key.clone() prop:selected=selected>{f.label.clone()}</option> }
        })
        .collect_view();
    let ops = ConditionOp::ALL
        .iter()
        .map(|o| {
            let o = *o;
            view! { <option value=o.as_str() prop:selected={c.op == o}>{o.label()}</option> }
        })
        .collect_view();
    let field = fields.iter().find(|f| f.key == c.field);
    let hint = match field {
        Some(f) if f.money => "Amount in the company's currency",
        Some(f) if f.date => "YYYY-MM-DD",
        _ => "",
    };
    let value = c.op.has_value().then(|| value_input(fields, &c.field, &c.value, hint, move |v| change(&|c| c.value = v.clone())));
    view! {
        <div class="workflow-line">
            <select aria-label="Field" on:change=move |ev| {
                let v = event_target_value(&ev);
                change(&|c| c.field = v.clone());
                redraw();
            }>
                <option value="" prop:selected={c.field.is_empty()}>"Choose a field…"</option>
                {options}
            </select>
            <select aria-label="Comparison" on:change=move |ev| {
                if let Some(o) = ConditionOp::parse(&event_target_value(&ev)) {
                    change(&|c| c.op = o);
                    redraw();
                }
            }>{ops}</select>
            {value}
            <button class="icon-btn sm" title="Remove this condition" aria-label="Remove this condition" on:click=move |_| {
                s.update(|x| {
                    if let Some(r) = x.workflows.rules.get_mut(i) {
                        if n < r.conditions.len() {
                            r.conditions.remove(n);
                        }
                    }
                });
                redraw();
            }><Icon name="trash"/></button>
        </div>
    }
    .into_any()
}

/// One action (`n`) of rule `i`.
fn action_row(i: usize, n: usize, a: &RuleAction, fields: &[RuleField], s: RwSignal<Settings>, drawn: RwSignal<u32>) -> AnyView {
    let st = use_app();
    let redraw = move || drawn.update(|x| *x += 1);
    let change = move |edit: &dyn Fn(&mut RuleAction)| {
        s.update(|x| {
            if let Some(a) = x.workflows.rules.get_mut(i).and_then(|r| r.actions.get_mut(n)) {
                edit(a);
            }
        })
    };
    let kinds = ActionKind::ALL
        .iter()
        .map(|k| {
            let k = *k;
            view! { <option value=k.as_str() prop:selected={a.action == k}>{k.label()}</option> }
        })
        .collect_view();
    let action = a.action;
    let recipient = action.has_recipient().then(|| {
        let options = Recipient::ALL
            .iter()
            .filter(|r| r.fits(action))
            .map(|r| {
                let r = *r;
                view! { <option value=r.as_str() prop:selected={a.recipient == r}>{r.label()}</option> }
            })
            .collect_view();
        let who = match a.recipient {
            Recipient::User => {
                let users = st.db.with_untracked(|d| {
                    d.users
                        .iter()
                        .filter(|u| u.active && u.role.can(Module::Dashboard))
                        .map(|u| (u.id, if u.full_name.trim().is_empty() { u.username.clone() } else { u.full_name.clone() }))
                        .collect::<Vec<_>>()
                });
                let chosen = a.user;
                let users = users.into_iter().map(|(id, name)| view! { <option value=id.to_string() prop:selected={id == chosen}>{name}</option> }).collect_view();
                Some(
                    view! {
                        <select aria-label="User" on:change=move |ev| {
                            let v = event_target_value(&ev).parse::<Id>().unwrap_or(0);
                            change(&|a| a.user = v);
                        }>
                            <option value="0" prop:selected={chosen == 0}>"Choose a user…"</option>
                            {users}
                        </select>
                    }
                    .into_any(),
                )
            }
            Recipient::Role => {
                let chosen = a.role;
                let roles = Role::ALL
                    .iter()
                    .copied()
                    .filter_map(Role::parse)
                    .filter(|r| r.can(Module::Dashboard))
                    .map(|r| view! { <option value=r.as_str() prop:selected={r == chosen}>{fmt::humanize(r.as_str())}</option> })
                    .collect_view();
                Some(
                    view! {
                        <select aria-label="Role" on:change=move |ev| {
                            if let Some(r) = Role::parse(&event_target_value(&ev)) {
                                change(&|a| a.role = r);
                            }
                        }>{roles}</select>
                    }
                    .into_any(),
                )
            }
            Recipient::Owner | Recipient::Contact => None,
        };
        view! {
            <select aria-label="Who" on:change=move |ev| {
                if let Some(r) = Recipient::parse(&event_target_value(&ev)) {
                    change(&|a| a.recipient = r);
                    redraw();
                }
            }>{options}</select>
            {who}
        }
    });
    let set_field = (action == ActionKind::SetField).then(|| {
        let options = fields
            .iter()
            .filter(|f| f.settable)
            .map(|f| {
                let selected = f.key == a.field;
                view! { <option value=f.key.clone() prop:selected=selected>{f.label.clone()}</option> }
            })
            .collect_view();
        let date = fields.iter().any(|f| f.key == a.field && f.date);
        let hint = if date { "YYYY-MM-DD, today or today+7" } else { "New value" };
        view! {
            <select aria-label="Field to set" on:change=move |ev| {
                let v = event_target_value(&ev);
                change(&|a| a.field = v.clone());
                redraw();
            }>
                <option value="" prop:selected={a.field.is_empty()}>"Choose a field…"</option>
                {options}
            </select>
            {value_input(fields, &a.field, &a.value, hint, move |v| change(&|a| a.value = v.clone()))}
        }
    });
    let subject = matches!(action, ActionKind::Notify | ActionKind::CreateTodo | ActionKind::SendEmail).then(|| {
        let label = if action == ActionKind::SendEmail { "Subject" } else { "Title (empty: the rule's name and the record)" };
        view! {
            <label class="field wide">
                <span class="label">{label}</span>
                <input type="text" prop:value=a.subject.clone() on:input=move |ev| {
                    let v = event_target_value(&ev);
                    change(&|a| a.subject = v.clone());
                }/>
            </label>
        }
    });
    let text = (action != ActionKind::SetField).then(|| {
        let label = match action {
            ActionKind::AddComment => "Comment",
            ActionKind::SendEmail => "Text of the e-mail (the company's signature is added)",
            ActionKind::CreateTodo => "Notes of the to-do",
            _ => "Text",
        };
        view! {
            <label class="field wide">
                <span class="label">{label}</span>
                <textarea rows="3" prop:value=a.text.clone() on:input=move |ev| {
                    let v = event_target_value(&ev);
                    change(&|a| a.text = v.clone());
                }></textarea>
            </label>
        }
    });
    let due = (action == ActionKind::CreateTodo).then(|| {
        view! {
            <label class="field">
                <span class="label">"Due after (days)"</span>
                <input type="number" min="0" max="3650" step="1" class="num" prop:value=a.days.to_string() on:input=move |ev| {
                    let v = event_target_value(&ev).trim().parse::<u32>().unwrap_or(0);
                    change(&|a| a.days = v);
                }/>
            </label>
        }
    });
    view! {
        <div class="workflow-action">
            <div class="workflow-line">
                <select aria-label="Action" on:change=move |ev| {
                    if let Some(k) = ActionKind::parse(&event_target_value(&ev)) {
                        change(&|a| {
                            a.action = k;
                            if !a.recipient.fits(k) {
                                a.recipient = Recipient::Owner;
                            }
                        });
                        redraw();
                    }
                }>{kinds}</select>
                {recipient}
                {set_field}
                <button class="icon-btn sm" title="Remove this action" aria-label="Remove this action" on:click=move |_| {
                    s.update(|x| {
                        if let Some(r) = x.workflows.rules.get_mut(i) {
                            if n < r.actions.len() {
                                r.actions.remove(n);
                            }
                        }
                    });
                    redraw();
                }><Icon name="trash"/></button>
            </div>
            <div class="form-grid">
                {subject}
                {text}
                {due}
            </div>
        </div>
    }
    .into_any()
}

/// What the rules did, newest first (administrators only get it).
#[component]
fn RuleLog() -> impl IntoView {
    let st = use_app();
    let log = Memo::new(move |_| st.db.with(|d| d.workflow_state.log.clone()));
    let rows = move || {
        log.with(|entries| {
            if entries.is_empty() {
                return view! { <tr><td colspan="5" class="muted">"Nothing yet."</td></tr> }.into_any();
            }
            entries
                .iter()
                .rev()
                .map(|e| {
                    let record = match e.record_kind {
                        Some(k) => format!("{} {}", meta(k).singular, e.title),
                        None => String::new(),
                    };
                    let rule = if e.version > 0 { format!("{} (version {})", e.rule_name, e.version) } else { e.rule_name.clone() };
                    let result = if e.ok { view! { <span class="badge green">"Done"</span> }.into_any() } else { view! { <span class="badge red">"Failed"</span> }.into_any() };
                    view! {
                        <tr>
                            <td class="nowrap">{fmt::datetime(&e.when)}</td>
                            <td>{rule}</td>
                            <td>{record}</td>
                            <td>{result}</td>
                            <td>{e.message.clone()}</td>
                        </tr>
                    }
                })
                .collect_view()
                .into_any()
        })
    };
    view! {
        <div class="card-head"><h3>"Rule log"</h3></div>
        <p class="muted small pad">"The newest 200 entries: what each rule did, the version it ran in, and why a rule failed (the change that started it went through)."</p>
        <div class="table-wrap">
            <table class="table">
                <thead><tr><th>"When"</th><th>"Rule"</th><th>"Record"</th><th>"Result"</th><th>"Details"</th></tr></thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

/// The desktop and browser editions (no company server to run the daily
/// jobs): when an administrator opens the app on a new day, the rules that
/// wait for a date are checked once.
pub fn date_rules_at_start() {
    if api::is_server() {
        return;
    }
    let st = use_app();
    let due = Memo::new(move |_| {
        let today = api::today();
        st.user.with(|u| u.as_ref().is_some_and(|u| u.role == Role::Admin)) && st.db.with(|d| d.date_rules_due(&today))
    });
    Effect::new(move |_| {
        if due.get() {
            st.run(Command::RunDateRules { date: String::new() }, |_| ());
        }
    });
}
