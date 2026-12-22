//! Fields of your own (Company settings → Fields of your own) in the record
//! form, list columns and filters, CSV files, reports and the history.
//!
//! Lists and reports read a field of your own as `custom.<key>` of the
//! record flattened by `jerp_core::custom_fields::flatten`; its column is an
//! ordinary [`Field`] whose key and label are kept for as long as the app
//! runs (see [`lasting`]).

use std::cell::RefCell;
use std::collections::HashSet;

use jerp_core::{CustomField, CustomType, EntityKind, Field, FieldKind, Role};
use leptos::prelude::*;
use serde_json::{json, Value};

use super::form::ref_select;
use crate::fmt;
use crate::state::AppState;

thread_local! {
    static NAMES: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
}

/// `s` for as long as the app runs, each text once: list columns and report
/// fields name their key and label so.
fn lasting(s: &str) -> &'static str {
    NAMES.with(|names| {
        let mut names = names.borrow_mut();
        if let Some(x) = names.get(s) {
            return *x;
        }
        let x: &'static str = Box::leak(s.to_string().into_boxed_str());
        names.insert(x);
        x
    })
}

fn role(st: AppState) -> Option<Role> {
    st.user.with_untracked(|u| u.as_ref().map(|u| u.role))
}

/// The fields of your own of `kind` the user sees, in their order (not the
/// archived ones).
fn shown(st: AppState, kind: EntityKind) -> Vec<CustomField> {
    let Some(role) = role(st) else { return Vec::new() };
    st.db.with_untracked(|d| d.settings.custom_fields_of(kind).filter(|f| !f.archived && f.visible_to(role)).cloned().collect())
}

/// A field of your own as a column of a list or a field of a report.
fn as_column(f: &CustomField) -> Field {
    let kind = match f.field_type {
        CustomType::Number => FieldKind::Number,
        CustomType::Money => FieldKind::Money,
        CustomType::Date => FieldKind::Date,
        CustomType::YesNo => FieldKind::Bool,
        CustomType::LongText => FieldKind::TextArea,
        CustomType::Link => match f.link {
            Some(k) => FieldKind::Ref(k),
            None => FieldKind::Text,
        },
        CustomType::Text | CustomType::Choice | CustomType::Choices => FieldKind::Text,
    };
    Field { key: lasting(&f.change_name()), label: lasting(&f.label), kind, required: false, list: f.list, wide: false }
}

/// The user's fields of your own of `kind` as columns: those shown in lists,
/// or (`all`) every one, for reports.
pub fn custom_columns(st: AppState, kind: EntityKind, all: bool) -> Vec<Field> {
    shown(st, kind).iter().filter(|f| all || f.list).map(as_column).collect()
}

/// Is `field` (a column key) a field of your own?
pub fn is_custom_column(field: &str) -> bool {
    field.starts_with(jerp_core::custom_fields::CHANGE_PREFIX)
}

/// Set the value of a field of your own in a record being edited (`Null`:
/// emptied).
fn put(r: &mut Value, key: &str, val: Value) {
    if !r.get("custom").is_some_and(Value::is_object) {
        r["custom"] = json!({});
    }
    if let Some(m) = r["custom"].as_object_mut() {
        m.insert(key.to_string(), val);
    }
}

/// The choices ticked in a record being edited.
fn ticked(r: &Value, key: &str) -> Vec<String> {
    r.get("custom")
        .and_then(|c| c.get(key))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// The inputs of the user's fields of your own, after the record's own.
pub(super) fn custom_form(kind: EntityKind, rec: RwSignal<Value>, st: AppState, read_only: bool) -> Vec<AnyView> {
    shown(st, kind).into_iter().map(|f| custom_input(f, rec, st, read_only)).collect()
}

fn custom_input(f: CustomField, rec: RwSignal<Value>, st: AppState, read_only: bool) -> AnyView {
    let disabled = read_only;
    let key = f.key.clone();
    let initial = rec.with_untracked(|r| r.get("custom").and_then(|c| c.get(&key)).cloned().unwrap_or(Value::Null));
    let set = {
        let key = key.clone();
        move |val: Value| rec.update(|r| put(r, &key, val))
    };
    let label = f.label.clone();
    let input: AnyView = match f.field_type {
        CustomType::Text => {
            let value = as_text(&initial);
            view! {
                <input type="text" prop:value=value disabled=disabled
                    on:input=move |ev| set(Value::String(event_target_value(&ev)))/>
            }
            .into_any()
        }
        CustomType::LongText => {
            let value = as_text(&initial);
            view! {
                <textarea rows="3" prop:value=value disabled=disabled
                    on:input=move |ev| set(Value::String(event_target_value(&ev)))></textarea>
            }
            .into_any()
        }
        CustomType::Number | CustomType::Money => {
            let value = initial.as_f64().map(|x| x.to_string()).unwrap_or_default();
            let step = if f.field_type == CustomType::Money { "0.01" } else { "any" };
            view! {
                <input type="number" step=step class="num" prop:value=value disabled=disabled
                    on:input=move |ev| {
                        let s = event_target_value(&ev);
                        let t = s.trim().replace(',', ".");
                        let v = if t.is_empty() {
                            Value::Null
                        } else if let Ok(x) = t.parse::<f64>() {
                            json!(x)
                        } else {
                            Value::String(s)
                        };
                        set(v);
                    }/>
            }
            .into_any()
        }
        CustomType::Date => {
            let value = as_text(&initial);
            view! {
                <input type="date" prop:value=value disabled=disabled
                    on:input=move |ev| {
                        let s = event_target_value(&ev);
                        set(if s.is_empty() { Value::Null } else { Value::String(s) });
                    }/>
            }
            .into_any()
        }
        CustomType::YesNo => {
            let checked = initial.as_bool().unwrap_or(false);
            let aria = label.clone();
            view! {
                <label class="switch">
                    <input type="checkbox" aria-label=aria prop:checked=checked disabled=disabled
                        on:change=move |ev| set(Value::Bool(event_target_checked(&ev)))/>
                    <span class="slider"></span>
                </label>
            }
            .into_any()
        }
        CustomType::Choice => {
            let cur = as_text(&initial);
            let none = cur.is_empty();
            // A choice that was taken out of the list since stays shown.
            let extra = (!none && !f.options.contains(&cur)).then(|| {
                let (value, text) = (cur.clone(), cur.clone());
                view! { <option value=value prop:selected=true>{text}</option> }
            });
            let options = f
                .options
                .iter()
                .map(|o| {
                    let selected = *o == cur;
                    let (value, text) = (o.clone(), o.clone());
                    view! { <option value=value prop:selected=selected>{text}</option> }
                })
                .collect_view();
            view! {
                <select disabled=disabled on:change=move |ev| {
                    let s = event_target_value(&ev);
                    set(if s.is_empty() { Value::Null } else { Value::String(s) });
                }>
                    <option value="" prop:selected=none>"—"</option>
                    {extra}
                    {options}
                </select>
            }
            .into_any()
        }
        CustomType::Choices => {
            let chosen = rec.with_untracked(|r| ticked(r, &key));
            let boxes = f
                .options
                .iter()
                .map(|o| {
                    let checked = chosen.contains(o);
                    let option = o.clone();
                    let text = o.clone();
                    let key = key.clone();
                    let set = set.clone();
                    view! {
                        <label class="check">
                            <input type="checkbox" prop:checked=checked disabled=disabled
                                on:change=move |ev| {
                                    let on = event_target_checked(&ev);
                                    let mut now = rec.with_untracked(|r| ticked(r, &key));
                                    now.retain(|x| *x != option);
                                    if on {
                                        now.push(option.clone());
                                    }
                                    set(json!(now));
                                }/>
                            {text}
                        </label>
                    }
                })
                .collect_view();
            view! { <div class="custom-choices">{boxes}</div> }.into_any()
        }
        CustomType::Link => match f.link {
            Some(lk) => {
                let opts = st.db.with_untracked(|d| d.options(lk));
                ref_select(Some(label.clone()), opts, initial.as_u64(), disabled, set)
            }
            None => view! { <span class="muted">"—"</span> }.into_any(),
        },
    };
    let required = f.required && !disabled;
    let help = (!f.help.is_empty()).then(|| {
        let text = f.help.clone();
        view! { <small class="muted custom-help">{text}</small> }
    });
    let class = if matches!(f.field_type, CustomType::LongText | CustomType::Choices) { "field wide custom-field" } else { "field custom-field" };
    let caption = view! { <span class="label">{label}{required.then(|| view! { <em class="req">" *"</em> })}</span> };
    // A <label> around one control names it; switches and several boxes stay a <div>.
    if matches!(f.field_type, CustomType::YesNo | CustomType::Choices) {
        view! { <div class=class>{caption}{input}{help}</div> }.into_any()
    } else {
        view! { <label class=class>{caption}{input}{help}</label> }.into_any()
    }
}

/// Filters of a list by its columns of fields of your own with choices or
/// yes/no: `(key, value)` pairs, a record passes when it has all of them.
pub(super) fn filter_view(st: AppState, kind: EntityKind, filter: RwSignal<Vec<(String, String)>>, page_no: RwSignal<usize>) -> Vec<AnyView> {
    shown(st, kind)
        .into_iter()
        .filter(|f| f.list && matches!(f.field_type, CustomType::Choice | CustomType::Choices | CustomType::YesNo))
        .map(|f| {
            let key = f.key.clone();
            let values: Vec<(String, String)> = if f.field_type == CustomType::YesNo {
                vec![("true".to_string(), "Yes".to_string()), ("false".to_string(), "No".to_string())]
            } else {
                f.options.iter().map(|o| (o.clone(), o.clone())).collect()
            };
            let options = values.into_iter().map(|(value, text)| view! { <option value=value>{text}</option> }).collect_view();
            let all = format!("{}: all", f.label);
            let aria = format!("Filter by {}", f.label);
            let shown_key = key.clone();
            let chosen = move || filter.with(|fs| fs.iter().find(|(k, _)| *k == shown_key).map(|(_, v)| v.clone()).unwrap_or_default());
            view! {
                <select class="chip-select" aria-label=aria prop:value=chosen on:change=move |ev| {
                    let want = event_target_value(&ev);
                    filter.update(|fs| {
                        fs.retain(|(k, _)| *k != key);
                        if !want.is_empty() {
                            fs.push((key.clone(), want));
                        }
                    });
                    page_no.set(0);
                }>
                    <option value="">{all}</option>
                    {options}
                </select>
            }
            .into_any()
        })
        .collect()
}

/// Does a record (as JSON) pass the filters of [`filter_view`]?
pub(super) fn passes(v: &Value, filters: &[(String, String)]) -> bool {
    filters.iter().all(|(key, want)| match v.get("custom").and_then(|c| c.get(key.as_str())) {
        Some(Value::String(s)) => s == want,
        Some(Value::Array(a)) => a.iter().any(|x| x.as_str() == Some(want.as_str())),
        Some(Value::Bool(b)) => b.to_string() == *want,
        // Not answered is no.
        None | Some(Value::Null) => want == "false",
        Some(_) => false,
    })
}

/// For the CSV file of a list: the fields of your own the user sees that are
/// not columns of the list (`cols`), their names, and their values for each
/// record of `values`.
pub(super) fn csv_extra(st: AppState, kind: EntityKind, cols: &[Field], values: &[&Value]) -> (Vec<String>, Vec<Vec<String>>) {
    let extra: Vec<CustomField> = shown(st, kind).into_iter().filter(|f| !cols.iter().any(|c| c.key == f.change_name())).collect();
    let header: Vec<String> = extra.iter().map(|f| fmt::csv_text(&f.label)).collect();
    let rows = st.db.with_untracked(|d| {
        values
            .iter()
            .map(|v| {
                let m = v.get("custom");
                extra
                    .iter()
                    .map(|f| {
                        let x = m.and_then(|m| m.get(f.key.as_str())).unwrap_or(&Value::Null);
                        match (f.field_type, x) {
                            (CustomType::Number | CustomType::Money, Value::Number(n)) => fmt::csv_num(n.as_f64().unwrap_or(0.0)),
                            _ => fmt::csv_text(&f.text(x, d)),
                        }
                    })
                    .collect::<Vec<String>>()
            })
            .collect::<Vec<Vec<String>>>()
    });
    (header, rows)
}

/// The name of a field in the history of a record: a field of your own by
/// its label.
pub(super) fn field_label(st: AppState, kind: EntityKind, field: &str) -> String {
    st.db.with_untracked(|d| d.change_label(kind, field))
}
