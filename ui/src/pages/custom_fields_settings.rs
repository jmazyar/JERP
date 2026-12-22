//! Company settings: fields of your own that administrators add to records
//! (a customer's tier, an employee's T-shirt size …) without changing code.

use jerp_core::custom_fields::kinds;
use jerp_core::{meta, CustomField, CustomType, EntityKind, Module, Role, Settings};
use leptos::prelude::*;

use crate::fmt;
use crate::icons::Icon;

/// The "Fields of your own" card of the company settings.
#[component]
pub fn CustomFieldsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let s = settings;
    let all_kinds = kinds();
    let kind = RwSignal::new(all_kinds.first().copied().unwrap_or(EntityKind::Customer));
    // Drawn again when fields are added, moved or removed, or change their
    // type; not while typing.
    let drawn = RwSignal::new(0u32);
    let kind_options = all_kinds
        .iter()
        .map(|k| {
            let k = *k;
            view! { <option value=k.as_str() prop:selected=move || kind.get() == k>{meta(k).plural}</option> }
        })
        .collect_view();
    let add = move |_| {
        let k = kind.get_untracked();
        s.update(|x| x.custom_fields.push(CustomField { kind: k, label: "New field".into(), ..Default::default() }));
        drawn.update(|n| *n += 1);
    };
    let rows = move || {
        drawn.track();
        let k = kind.get();
        let fields: Vec<(usize, CustomField)> =
            s.with_untracked(|x| x.custom_fields.iter().cloned().enumerate().filter(|(_, f)| f.kind == k).collect());
        if fields.is_empty() {
            let text = format!("{} have no fields of your own yet.", meta(k).plural);
            return view! { <p class="muted small pad">{text}</p> }.into_any();
        }
        let positions: Vec<usize> = fields.iter().map(|(i, _)| *i).collect();
        fields
            .into_iter()
            .enumerate()
            .map(|(n, (i, f))| {
                let prev = n.checked_sub(1).and_then(|p| positions.get(p).copied());
                let next = positions.get(n + 1).copied();
                field_row(i, f, prev, next, s, drawn)
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="card">
            <div class="card-head"><h3>"Fields of your own"</h3>
                <button class="btn ghost sm" on:click=add><Icon name="plus"/><span>"Add field"</span></button>
            </div>
            <p class="muted small pad">"Add the fields your company needs to records, without changing JERP: a customer's tier, an employee's T-shirt size, the project's internal code. They show in the record's form after its own fields, can be list columns and filters, are in exported and imported spreadsheet files and in the report builder, and their changes are in the record's history."</p>
            <p class="muted small pad">"A field keeps its key once saved, so its label can change. A field whose records have values cannot be removed: archive it to hide it and keep the values. With roles ticked, only those roles (and administrators) see and change it, for example HR only on employees."</p>
            <label class="field pad">
                <span class="label">"Records"</span>
                <select on:change=move |ev| {
                    if let Some(k) = EntityKind::parse(&event_target_value(&ev)) {
                        kind.set(k);
                    }
                }>{kind_options}</select>
            </label>
            <div class="custom-fields">{rows}</div>
        </div>
    }
}

/// One field (at `i` in the settings), with the positions of the fields of
/// the same kind before and after it.
fn field_row(i: usize, f: CustomField, prev: Option<usize>, next: Option<usize>, s: RwSignal<Settings>, drawn: RwSignal<u32>) -> AnyView {
    let redraw = move || drawn.update(|n| *n += 1);
    let change = move |edit: &dyn Fn(&mut CustomField)| {
        s.update(|x| {
            if let Some(c) = x.custom_fields.get_mut(i) {
                edit(c);
            }
        })
    };
    let types = CustomType::ALL
        .iter()
        .map(|t| {
            let t = *t;
            view! { <option value=t.as_str() prop:selected={f.field_type == t}>{t.label()}</option> }
        })
        .collect_view();
    let key = if f.key.is_empty() { "Its key is made from the label when you save".to_string() } else { format!("Key: {}", f.key) };
    let options = f.field_type.has_options().then(|| {
        let text = f.options.join("\n");
        view! {
            <label class="field wide">
                <span class="label">"Choices (one per line)"</span>
                <textarea rows="4" prop:value=text on:input=move |ev| {
                    let v = event_target_value(&ev);
                    change(&|c| c.options = v.lines().map(str::to_string).collect());
                }></textarea>
            </label>
        }
    });
    let link = (f.field_type == CustomType::Link).then(|| {
        let cur = f.link;
        let kinds = EntityKind::ALL
            .iter()
            .filter_map(|k| EntityKind::parse(k))
            .filter(|k| !matches!(k, EntityKind::Comment | EntityKind::Attachment))
            .map(|k| view! { <option value=k.as_str() prop:selected={cur == Some(k)}>{meta(k).plural}</option> })
            .collect_view();
        view! {
            <label class="field">
                <span class="label">"Links to"</span>
                <select on:change=move |ev| {
                    let k = EntityKind::parse(&event_target_value(&ev));
                    change(&|c| c.link = k);
                }>
                    <option value="" prop:selected={cur.is_none()}>"—"</option>
                    {kinds}
                </select>
            </label>
        }
    });
    let roles = Role::ALL
        .iter()
        .filter_map(|r| Role::parse(r))
        // Administrators always see every field.
        .filter(|r| *r != Role::Admin && r.can(Module::Dashboard))
        .map(|r| {
            let on = f.roles.contains(&r);
            let name = fmt::humanize(r.as_str());
            view! {
                <label class="check">
                    <input type="checkbox" prop:checked=on on:change=move |ev| {
                        let on = event_target_checked(&ev);
                        change(&|c| {
                            c.roles.retain(|x| *x != r);
                            if on {
                                c.roles.push(r);
                            }
                        });
                    }/>
                    {name}
                </label>
            }
        })
        .collect_view();
    let yes_no = f.field_type == CustomType::YesNo;
    let title = format!("{} ({})", f.label, f.field_type.label());
    view! {
        <div class={if f.archived { "custom-field-row archived" } else { "custom-field-row" }}>
            <div class="custom-field-head">
                <strong>{title}</strong>
                <span class="muted small">{key}</span>
                <span class="custom-field-tools">
                    <button class="icon-btn sm" title="Move up" aria-label="Move up" disabled={prev.is_none()} on:click=move |_| {
                        if let Some(p) = prev {
                            s.update(|x| x.custom_fields.swap(i, p));
                            redraw();
                        }
                    }>"↑"</button>
                    <button class="icon-btn sm" title="Move down" aria-label="Move down" disabled={next.is_none()} on:click=move |_| {
                        if let Some(n) = next {
                            s.update(|x| x.custom_fields.swap(i, n));
                            redraw();
                        }
                    }>"↓"</button>
                    <button class="icon-btn sm" title="Remove this field (only while no record has a value)" aria-label="Remove this field" on:click=move |_| {
                        s.update(|x| {
                            if i < x.custom_fields.len() {
                                x.custom_fields.remove(i);
                            }
                        });
                        redraw();
                    }><Icon name="trash"/></button>
                </span>
            </div>
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Label"</span>
                    <input type="text" prop:value={f.label.clone()} on:input=move |ev| {
                        let v = event_target_value(&ev);
                        change(&|c| c.label = v.clone());
                    }/>
                </label>
                <label class="field">
                    <span class="label">"Type"</span>
                    <select on:change=move |ev| {
                        if let Some(t) = CustomType::parse(&event_target_value(&ev)) {
                            change(&|c| c.field_type = t);
                            redraw();
                        }
                    }>{types}</select>
                </label>
                {link}
                <label class="field">
                    <span class="label">"Default for new records"</span>
                    <input type="text" prop:value={f.default.clone()} placeholder={if yes_no { "yes or no" } else { "" }} on:input=move |ev| {
                        let v = event_target_value(&ev);
                        change(&|c| c.default = v.clone());
                    }/>
                </label>
                <label class="field">
                    <span class="label">"Help text"</span>
                    <input type="text" prop:value={f.help.clone()} on:input=move |ev| {
                        let v = event_target_value(&ev);
                        change(&|c| c.help = v.clone());
                    }/>
                </label>
                {options}
            </div>
            <div class="check-grid">
                {(!yes_no).then(|| view! {
                    <label class="check">
                        <input type="checkbox" prop:checked={f.required} on:change=move |ev| {
                            let v = event_target_checked(&ev);
                            change(&|c| c.required = v);
                        }/>
                        "Required"
                    </label>
                })}
                <label class="check">
                    <input type="checkbox" prop:checked={f.list} on:change=move |ev| {
                        let v = event_target_checked(&ev);
                        change(&|c| c.list = v);
                    }/>
                    "Column in lists"
                </label>
                <label class="check">
                    <input type="checkbox" prop:checked={f.archived} on:change=move |ev| {
                        let v = event_target_checked(&ev);
                        change(&|c| c.archived = v);
                    }/>
                    "Archived (hidden, values kept)"
                </label>
            </div>
            <p class="muted small">"Only these roles (none ticked: everybody who sees the record):"</p>
            <div class="check-grid">{roles}</div>
        </div>
    }
    .into_any()
}
