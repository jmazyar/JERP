//! Report builder: group any list by a field and count or sum it.

use jerp_core::money::SumExact;
use jerp_core::{meta, schema, EntityKind, Field, FieldKind};
use leptos::prelude::*;

use crate::api;
use crate::components::{Empty, PageHeader};
use crate::entity::{cell, custom_columns, is_custom_column, vstr, Sums};
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

#[derive(Clone, PartialEq)]
struct Group {
    label: String,
    count: usize,
    sum: f64,
    /// Records that have a value to add up ("—" is not a zero).
    with_value: usize,
}

impl Group {
    fn average(&self) -> f64 {
        if self.with_value > 0 { self.sum / self.with_value as f64 } else { 0.0 }
    }
}

fn groupable(f: &Field) -> bool {
    matches!(f.kind, FieldKind::Select(_) | FieldKind::Status | FieldKind::Ref(_) | FieldKind::Bool | FieldKind::Date)
        || (f.kind == FieldKind::Text && matches!(f.key, "category" | "city" | "country" | "industry" | "source" | "location" | "unit" | "period"))
        // Fields of your own: texts and choices.
        || (f.kind == FieldKind::Text && is_custom_column(f.key))
}

fn measurable(f: &Field) -> bool {
    matches!(f.kind, FieldKind::Money | FieldKind::Number | FieldKind::Integer | FieldKind::Computed)
}

/// Is the sum an amount of money? ("unbilled" adds up hours.)
fn is_money(f: &Field) -> bool {
    f.kind == FieldKind::Money
        || (f.kind == FieldKind::Computed
            && matches!(f.key, "total" | "open" | "balance" | "book_value" | "weighted" | "won" | "mrr" | "actual"))
}

#[component]
pub fn ReportBuilder() -> impl IntoView {
    let st = use_app();
    let kinds: Vec<EntityKind> = EntityKind::ALL
        .iter()
        .filter_map(|s| EntityKind::parse(s))
        .filter(|k| !matches!(k, EntityKind::Comment | EntityKind::Attachment) && st.sees(*k))
        .collect();
    let first = kinds.iter().copied().find(|k| *k == EntityKind::Opportunity).or(kinds.first().copied()).unwrap_or_default();
    let kind = RwSignal::new(first);
    let group_by = RwSignal::new(String::new());
    let measure = RwSignal::new(String::new()); // "" = count
    let by_month = RwSignal::new(true);
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());
    let sort_by_value = RwSignal::new(true);
    // Only the records whose field contains a text.
    let only_field = RwSignal::new(String::new());
    let only_value = RwSignal::new(String::new());

    // Sensible defaults whenever the record type changes.
    Effect::new(move |_| {
        let k = kind.get();
        let fs = schema(k);
        let g = fs
            .iter()
            .find(|f| matches!(f.kind, FieldKind::Status) || matches!(f.key, "stage" | "status"))
            .or_else(|| fs.iter().find(|f| groupable(f)))
            .map(|f| f.key.to_string())
            .unwrap_or_default();
        group_by.set(g);
        measure.set(String::new());
        only_field.set(String::new());
        only_value.set(String::new());
    });

    // The record's own fields and the user's fields of your own.
    let fields = Memo::new(move |_| {
        let k = kind.get();
        let mut fs = schema(k);
        fs.extend(custom_columns(st, k, true));
        fs
    });
    let date_field = Memo::new(move |_| fields.with(|fs| fs.iter().find(|f| f.kind == FieldKind::Date).map(|f| (f.key, f.label))));

    let groups = Memo::new(move |_| {
        let k = kind.get();
        let fs = fields.get();
        let gkey = group_by.get();
        let mkey = measure.get();
        let monthly = by_month.get();
        let (from, to) = (from.get(), to.get());
        let dkey = date_field.get().map(|d| d.0);
        let Some(gf) = fs.iter().find(|f| f.key == gkey).cloned() else { return Vec::new() };
        let mf = fs.iter().find(|f| f.key == mkey).cloned();
        let only = only_field.with(|k| fs.iter().find(|f| f.key == *k).cloned());
        let wanted = only_value.get().trim().to_lowercase();
        st.db.with(|d| {
            let sums = Sums::new(d, k);
            let mut out: Vec<Group> = Vec::new();
            for v in d.list_values(k) {
                // Fields of your own are read as `custom.<key>`.
                let v = jerp_core::custom_fields::flatten(d, k, &v).unwrap_or(v);
                if let Some(of) = &only {
                    if !wanted.is_empty() && !cell(d, &sums, k, of, &v).text.to_lowercase().contains(&wanted) {
                        continue;
                    }
                }
                if let Some(dk) = dkey {
                    let date = vstr(&v, dk);
                    if (!from.is_empty() && date.as_str() < from.as_str()) || (!to.is_empty() && (date.is_empty() || date.as_str() > to.as_str())) {
                        continue;
                    }
                }
                let label = if gf.kind == FieldKind::Date {
                    let raw = vstr(&v, gf.key);
                    if raw.is_empty() {
                        "No date".to_string()
                    } else if monthly {
                        raw.get(..7).unwrap_or("").to_string()
                    } else {
                        raw.get(..4).unwrap_or("").to_string()
                    }
                } else {
                    let c = cell(d, &sums, k, &gf, &v);
                    if c.text.is_empty() { "(none)".to_string() } else { c.text }
                };
                let x = match &mf {
                    Some(f) => cell(d, &sums, k, f, &v).number(),
                    None => None,
                };
                let i = out.iter().position(|g| g.label == label).unwrap_or_else(|| {
                    out.push(Group { label, count: 0, sum: 0.0, with_value: 0 });
                    out.len() - 1
                });
                let g = &mut out[i];
                g.count += 1;
                if let Some(x) = x {
                    g.sum += x;
                    g.with_value += 1;
                }
            }
            out
        })
    });

    let sorted = move || {
        let mut g = groups.get();
        let by_sum = !measure.get().is_empty();
        let is_date = fields.with(|fs| fs.iter().any(|f| f.key == group_by.get() && f.kind == FieldKind::Date));
        if sort_by_value.get() && !is_date {
            g.sort_by(|a, b| {
                let (x, y) = if by_sum { (a.sum, b.sum) } else { (a.count as f64, b.count as f64) };
                y.partial_cmp(&x).unwrap_or(std::cmp::Ordering::Equal)
            });
        } else {
            g.sort_by(|a, b| a.label.cmp(&b.label));
        }
        g
    };

    let fmt_value = move |x: f64| {
        let mk = measure.get_untracked();
        let money = fields.with_untracked(|fs| fs.iter().any(|f| f.key == mk && is_money(f)));
        if money { fmt::money(x, &st.currency()) } else { fmt::num(x) }
    };

    let export = move |_| {
        let k = kind.get_untracked();
        let mk = measure.get_untracked();
        let gk = group_by.get_untracked();
        let fs = fields.get_untracked();
        let glabel = fs.iter().find(|f| f.key == gk).map(|f| f.label).unwrap_or("Group");
        let mlabel = fs.iter().find(|f| f.key == mk).map(|f| f.label);
        let mut header = vec![fmt::csv_text(glabel), "Count".to_string()];
        header.extend(mlabel.map(|l| fmt::csv_text(&format!("Sum of {l}"))));
        let rows = sorted().into_iter().map(|g| {
            let mut row = vec![fmt::csv_text(&g.label), g.count.to_string()];
            row.extend(mlabel.map(|_| fmt::csv_num(g.sum)));
            row
        });
        let csv = fmt::csv(&header, rows, st.db.with_untracked(|d| d.settings.csv_semicolon));
        let name = format!("report-{}-{}.csv", meta(k).plural.to_lowercase().replace(' ', "-"), api::today());
        st.save_file(name, csv, "text/csv");
    };

    let result = move || {
        let g = sorted();
        if g.is_empty() {
            return view! { <Empty icon="chart" title="No records" text="Nothing matches this selection."/> }.into_any();
        }
        let by_sum = !measure.get().is_empty();
        let is_date = {
            let gk = group_by.get();
            fields.with(|fs| fs.iter().any(|f| f.key == gk && f.kind == FieldKind::Date))
        };
        let total_n: usize = g.iter().map(|x| x.count).sum();
        let total_s: f64 = g.iter().map(|x| x.sum).sum_exact();
        let total = Group { label: "Total".into(), count: total_n, sum: total_s, with_value: g.iter().map(|x| x.with_value).sum() };
        let max = g.iter().map(|x| if by_sum { x.sum.abs() } else { x.count as f64 }).fold(0.0_f64, f64::max).max(1e-9);
        let bars = g
            .iter()
            .take(25)
            .map(|x| {
                let val = if by_sum { x.sum } else { x.count as f64 };
                let pct = (val.abs() / max * 100.0).max(1.5);
                let label = if is_date && x.label.len() == 7 {
                    fmt::period(&x.label)
                } else {
                    x.label.clone()
                };
                let right = if by_sum { format!("{} · {}", fmt_value(x.sum), x.count) } else { x.count.to_string() };
                view! {
                    <div class="stage-bar">
                        <div class="stage-label"><span>{label}</span><span class="muted">{right}</span></div>
                        <div class="bar-track"><span class="bar-fill" style={format!("width:{pct:.1}%")}></span></div>
                    </div>
                }
            })
            .collect_view();
        let mlabel = {
            let mk = measure.get();
            fields.with(|fs| fs.iter().find(|f| f.key == mk).map(|f| f.label.to_string()))
        };
        let rows = g
            .iter()
            .map(|x| {
                let share = if by_sum && total_s.abs() > 1e-9 { x.sum / total_s * 100.0 } else { x.count as f64 / total_n.max(1) as f64 * 100.0 };
                view! {
                    <tr>
                        <td>{x.label.clone()}</td>
                        <td class="num">{x.count.to_string()}</td>
                        {by_sum.then(|| view! { <td class="num">{fmt_value(x.sum)}</td> })}
                        {by_sum.then(|| view! { <td class="num">{fmt_value(x.average())}</td> })}
                        <td class="num">{format!("{share:.1}%")}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="grid-2-1 builder-out">
                <div class="card table-card">
                    <div class="table-wrap">
                        <table class="table report">
                            <thead>
                                <tr>
                                    <th>"Group"</th>
                                    <th class="num">"Count"</th>
                                    {mlabel.clone().map(|l| view! { <th class="num">{format!("Sum of {l}")}</th> })}
                                    {mlabel.clone().map(|_| view! { <th class="num">"Average"</th> })}
                                    <th class="num">"Share"</th>
                                </tr>
                            </thead>
                            <tbody>{rows}</tbody>
                            <tfoot>
                                <tr>
                                    <th>"Total"</th>
                                    <th class="num">{total_n.to_string()}</th>
                                    {by_sum.then(|| view! { <th class="num">{fmt_value(total_s)}</th> })}
                                    {by_sum.then(|| view! { <th class="num">{fmt_value(total.average())}</th> })}
                                    <th class="num">"100%"</th>
                                </tr>
                            </tfoot>
                        </table>
                    </div>
                </div>
                <div class="card pad">
                    <div class="stage-bars">{bars}</div>
                </div>
            </div>
        }
        .into_any()
    };

    let kinds_view = kinds.clone();
    view! {
        <div class="page">
            <PageHeader title="Report builder" icon="sliders" subtitle="Pick a list, choose how to group it and what to add up. Export the result as CSV.">
                <button class="btn ghost" aria-label="Export CSV" on:click=export><Icon name="download"/><span class="hide-sm">"Export CSV"</span></button>
                <button class="btn ghost" aria-label="Print" on:click=move |_| api::print()><Icon name="printer"/><span class="hide-sm">"Print"</span></button>
            </PageHeader>
            <div class="card filters no-print">
                <label class="field">
                    <span class="label">"Records"</span>
                    <select on:change=move |ev| if let Some(k) = EntityKind::parse(&event_target_value(&ev)) { kind.set(k) }>
                        {kinds_view.into_iter().map(|k| view! {
                            <option value=k.as_str() prop:selected=move || kind.get() == k>{meta(k).plural}</option>
                        }).collect_view()}
                    </select>
                </label>
                <label class="field">
                    <span class="label">"Group by"</span>
                    <select on:change=move |ev| group_by.set(event_target_value(&ev))>
                        {move || fields.get().into_iter().filter(groupable).map(|f| {
                            let key = f.key;
                            view! { <option value=key prop:selected=move || group_by.get() == key>{f.label}</option> }
                        }).collect_view()}
                    </select>
                </label>
                {move || {
                    let gk = group_by.get();
                    fields.with(|fs| fs.iter().any(|f| f.key == gk && f.kind == FieldKind::Date)).then(|| view! {
                        <div class="field">
                            <span class="label">"Interval"</span>
                            <div class="segmented">
                                <button class=move || if by_month.get() { "active" } else { "" } on:click=move |_| by_month.set(true)>"Month"</button>
                                <button class=move || if by_month.get() { "" } else { "active" } on:click=move |_| by_month.set(false)>"Year"</button>
                            </div>
                        </div>
                    })
                }}
                <label class="field">
                    <span class="label">"Measure"</span>
                    <select on:change=move |ev| measure.set(event_target_value(&ev))>
                        <option value="" prop:selected=move || measure.get().is_empty()>"Number of records"</option>
                        {move || fields.get().into_iter().filter(measurable).map(|f| {
                            let key = f.key;
                            view! { <option value=key prop:selected=move || measure.get() == key>{format!("Sum of {}", f.label)}</option> }
                        }).collect_view()}
                    </select>
                </label>
                {move || date_field.get().map(|(_, label)| view! {
                    <label class="field">
                        <span class="label">{format!("{label} from")}</span>
                        <input type="date" prop:value=move || from.get() on:input=move |ev| from.set(event_target_value(&ev))/>
                    </label>
                    <label class="field">
                        <span class="label">"to"</span>
                        <input type="date" prop:value=move || to.get() on:input=move |ev| to.set(event_target_value(&ev))/>
                    </label>
                })}
                <label class="field">
                    <span class="label">"Only where"</span>
                    <select on:change=move |ev| only_field.set(event_target_value(&ev))>
                        <option value="" prop:selected=move || only_field.get().is_empty()>"All records"</option>
                        {move || fields.get().into_iter().filter(groupable).map(|f| {
                            let key = f.key;
                            view! { <option value=key prop:selected=move || only_field.get() == key>{f.label}</option> }
                        }).collect_view()}
                    </select>
                </label>
                {move || (!only_field.get().is_empty()).then(|| view! {
                    <label class="field">
                        <span class="label">"contains"</span>
                        <input type="text" prop:value=move || only_value.get() on:input=move |ev| only_value.set(event_target_value(&ev))/>
                    </label>
                })}
                <div class="field">
                    <span class="label">"Sort"</span>
                    <div class="segmented">
                        <button class=move || if sort_by_value.get() { "active" } else { "" } on:click=move |_| sort_by_value.set(true)>"Largest first"</button>
                        <button class=move || if sort_by_value.get() { "" } else { "active" } on:click=move |_| sort_by_value.set(false)>"A–Z"</button>
                    </div>
                </div>
            </div>
            <p class="print-only">{move || {
                let by = fields.with(|fs| fs.iter().find(|f| f.key == group_by.get()).map(|f| f.label).unwrap_or(""));
                let (a, b) = (from.get(), to.get());
                let range = match (a.is_empty(), b.is_empty()) {
                    (true, true) => String::new(),
                    (false, true) => format!(", from {}", fmt::date(&a)),
                    (true, false) => format!(", up to {}", fmt::date(&b)),
                    (false, false) => format!(", {} – {}", fmt::date(&a), fmt::date(&b)),
                };
                format!("{} by {}{range}", meta(kind.get()).plural, by.to_lowercase())
            }}</p>
            {result}
        </div>
    }
}
