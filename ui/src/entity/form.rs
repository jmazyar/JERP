//! The form fields of a record and its line editor.

use std::collections::HashMap;

use jerp_core::money::SumExact;
use jerp_core::{totals, DocLine, EntityKind, Field, FieldKind, Id};
use leptos::prelude::*;
use serde_json::{json, Value};

use super::cells::{cell, vid, vnum, vstr, Sums};
use crate::api;
use crate::components::Badge;
use crate::fmt;
use crate::icons::Icon;
use crate::state::AppState;

fn set(rec: RwSignal<Value>, key: &'static str, val: Value) {
    rec.update(|r| r[key] = val);
}

fn parse_num(s: &str) -> f64 {
    s.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0)
}

pub(super) fn field_view(f: Field, rec: RwSignal<Value>, st: AppState, kind: EntityKind, read_only: bool) -> AnyView {
    let key = f.key;
    let label = f.label;
    let initial = rec.with_untracked(|r| r.get(key).cloned().unwrap_or(Value::Null));
    let disabled = read_only || !f.editable();
    let wide = f.wide || matches!(f.kind, FieldKind::Lines(_) | FieldKind::TextArea);
    let class = if wide { "field wide" } else { "field" };
    let required = f.required && !disabled;

    let input: AnyView = match f.kind.clone() {
        FieldKind::Text if matches!(key, "sales_tax_code" | "purchase_tax_code") => {
            let cur = initial.as_str().unwrap_or("").to_string();
            let codes: Vec<(String, String)> = st.db.with_untracked(|d| {
                d.settings.tax.codes.iter().filter(|c| c.active || c.code == cur).map(|c| (c.code.clone(), c.label())).collect()
            });
            let known = cur.is_empty() || codes.iter().any(|(c, _)| *c == cur);
            let extra = (!known).then(|| {
                let (value, label) = (cur.clone(), cur.clone());
                view! { <option value=value prop:selected=true>{label}</option> }
            });
            let none = cur.is_empty();
            let options = codes
                .into_iter()
                .map(|(c, l)| {
                    let selected = c == cur;
                    view! { <option value=c prop:selected=selected>{l}</option> }
                })
                .collect_view();
            view! {
                <select disabled=disabled on:change=move |ev| set(rec, key, Value::String(event_target_value(&ev)))>
                    <option value="" prop:selected=none>"By the product's tax rate"</option>
                    {extra}
                    {options}
                </select>
            }
            .into_any()
        }
        FieldKind::Text | FieldKind::Email | FieldKind::Phone | FieldKind::Url => {
            let ty = match f.kind {
                FieldKind::Email => "email",
                FieldKind::Phone => "tel",
                FieldKind::Url => "url",
                _ => "text",
            };
            let value = initial.as_str().unwrap_or("").to_string();
            view! {
                <input type=ty prop:value=value disabled=disabled
                    on:input=move |ev| set(rec, key, Value::String(event_target_value(&ev)))/>
            }
            .into_any()
        }
        FieldKind::TextArea => {
            let value = initial.as_str().unwrap_or("").to_string();
            view! {
                <textarea rows="3" prop:value=value disabled=disabled
                    on:input=move |ev| set(rec, key, Value::String(event_target_value(&ev)))></textarea>
            }
            .into_any()
        }
        FieldKind::Integer => {
            let value = initial.as_i64().map(|x| x.to_string()).unwrap_or_default();
            view! {
                <input type="number" step="1" min="0" prop:value=value disabled=disabled
                    on:input=move |ev| {
                        let x = parse_num(&event_target_value(&ev)).max(0.0).round() as i64;
                        set(rec, key, json!(x));
                    }/>
            }
            .into_any()
        }
        FieldKind::Number | FieldKind::Money | FieldKind::Percent => {
            let value = initial.as_f64().map(fmt::num).map(|s| s.replace(',', "")).unwrap_or_default();
            let step = if matches!(f.kind, FieldKind::Number) { "any" } else { "0.01" };
            view! {
                <input type="number" step=step prop:value=value disabled=disabled class="num"
                    on:input=move |ev| set(rec, key, json!(parse_num(&event_target_value(&ev))))/>
            }
            .into_any()
        }
        FieldKind::Date => {
            let value = initial.as_str().unwrap_or("").to_string();
            view! {
                <input type="date" prop:value=value disabled=disabled
                    on:input=move |ev| set(rec, key, Value::String(event_target_value(&ev)))/>
            }
            .into_any()
        }
        FieldKind::Bool => {
            let checked = initial.as_bool().unwrap_or(false);
            view! {
                <label class="switch">
                    <input type="checkbox" aria-label=label prop:checked=checked disabled=disabled
                        on:change=move |ev| set(rec, key, Value::Bool(event_target_checked(&ev)))/>
                    <span class="slider"></span>
                </label>
            }
            .into_any()
        }
        FieldKind::Select(opts) => {
            let cur = initial.as_str().unwrap_or("").to_string();
            // A deal's stage: the company's names, without the stages it does
            // not use (unless the deal is in one).
            let stages = kind == EntityKind::Opportunity && key == "stage";
            let name = move |o: &str| if stages { st.db.with_untracked(|d| d.stage_name(o)) } else { fmt::humanize(o) };
            let shown = move |o: &str| !stages || st.db.with_untracked(|d| jerp_core::OppStage::parse(o).is_none_or(|s| d.stage_used(s)));
            // values set by workflows (e.g. a converted lead) are shown even if not selectable
            let extra = (!cur.is_empty() && !opts.contains(&cur.as_str())).then(|| {
                let (c, text) = (cur.clone(), name(cur.as_str()));
                view! { <option value=c prop:selected=true>{text}</option> }
            });
            let options = opts
                .iter()
                .filter(|o| **o == cur.as_str() || shown(o))
                .map(|o| {
                    let text = name(o);
                    view! { <option value={*o} prop:selected={cur == *o}>{text}</option> }
                })
                .collect_view();
            view! {
                <select disabled=disabled on:change=move |ev| set(rec, key, Value::String(event_target_value(&ev)))>
                    {extra}
                    {options}
                </select>
            }
            .into_any()
        }
        FieldKind::Ref(rk) => {
            let cur = initial.as_u64();
            let opts = st.db.with_untracked(|d| d.options(rk));
            ref_select(None, opts, cur, disabled, move |val| set(rec, key, val))
        }
        FieldKind::Status => {
            let s = initial.as_str().unwrap_or("").to_string();
            if s.is_empty() {
                view! { <span class="muted">"—"</span> }.into_any()
            } else {
                view! { <div><Badge status=s/></div> }.into_any()
            }
        }
        FieldKind::ReadOnly => {
            let s = match &initial {
                Value::String(s) if !s.is_empty() => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => "—".into(),
            };
            view! { <div class="readonly">{s}</div> }.into_any()
        }
        FieldKind::Computed => {
            let f2 = f.clone();
            let sums = Memo::new(move |_| st.db.with(|d| Sums::new(d, kind)));
            view! {
                <div class="readonly">
                    {move || {
                        let v = rec.get();
                        sums.with(|sums| st.db.with(|d| cell(d, sums, kind, &f2, &v).text))
                    }}
                </div>
            }
            .into_any()
        }
        FieldKind::Lines(sub) => lines_editor(key, transfer_extras(kind, key, sub, rec, disabled), rec, st, kind, disabled),
    };

    let caption = view! { <span class="label">{label}{required.then(|| view! { <em class="req">" *"</em> })}</span> };
    // A <label> around one control names it; tables of lines and read-only values stay a <div>.
    let single_control = matches!(
        f.kind,
        FieldKind::Text | FieldKind::Email | FieldKind::Phone | FieldKind::Url | FieldKind::TextArea
            | FieldKind::Integer | FieldKind::Number | FieldKind::Money | FieldKind::Percent
            | FieldKind::Date | FieldKind::Select(_) | FieldKind::Ref(_)
    );
    if single_control {
        view! { <label class=class>{caption}{input}</label> }.into_any()
    } else {
        view! { <div class=class>{caption}{input}</div> }.into_any()
    }
}

/// A dropdown for a reference to another record. `label` names it where no
/// label is around it.
pub(super) fn ref_select(label: Option<String>, opts: Vec<(Id, String)>, cur: Option<Id>, disabled: bool, on_set: impl Fn(Value) + 'static) -> AnyView {
    let options = opts
        .into_iter()
        .map(|(oid, title)| view! { <option value={oid.to_string()} prop:selected={cur == Some(oid)}>{title}</option> })
        .collect_view();
    view! {
        <select aria-label=label disabled=disabled on:change=move |ev| {
            let s = event_target_value(&ev);
            on_set(s.parse::<u64>().map(|x| json!(x)).unwrap_or(Value::Null));
        }>
            <option value="" prop:selected={cur.is_none()}>"—"</option>
            {options}
        </select>
    }
    .into_any()
}

/// The lines of a transfer also name the lot (or serial numbers) moved and
/// the bins they leave and go into. Shown while the transfer can be changed,
/// or when a line has them: other transfers read as before.
fn transfer_extras(kind: EntityKind, key: &'static str, mut sub: Vec<Field>, rec: RwSignal<Value>, disabled: bool) -> Vec<Field> {
    const EXTRAS: [(&str, &str); 3] = [("lot", "Lot / serial"), ("from_bin", "From bin"), ("to_bin", "To bin")];
    if kind != EntityKind::Transfer || key != "lines" || sub.iter().any(|f| f.key == "lot") {
        return sub;
    }
    let used = rec.with_untracked(|r| {
        r.get(key).and_then(Value::as_array).is_some_and(|a| a.iter().any(|l| EXTRAS.iter().any(|&(k, _)| !vstr(l, k).trim().is_empty())))
    });
    if disabled && !used {
        return sub;
    }
    sub.extend(EXTRAS.iter().map(|&(key, label)| Field { key, label, kind: FieldKind::Text, required: false, list: false, wide: false }));
    sub
}

fn blank_line(sub: &[Field], tax: f64) -> Value {
    let mut o = serde_json::Map::new();
    for f in sub {
        let v = match (&f.kind, f.key) {
            (FieldKind::Ref(_), _) => Value::Null,
            (FieldKind::Bool, _) => json!(false),
            (FieldKind::Select(opts), _) => json!(opts.first().copied().unwrap_or("")),
            (_, "quantity") | (_, "min_qty") => json!(1.0),
            (_, "tax_rate") => json!(tax),
            (FieldKind::Number | FieldKind::Money | FieldKind::Percent | FieldKind::Integer, _) => json!(0.0),
            _ => json!(""),
        };
        o.insert(f.key.to_string(), v);
    }
    Value::Object(o)
}

fn lines_editor(key: &'static str, sub: Vec<Field>, rec: RwSignal<Value>, st: AppState, kind: EntityKind, disabled: bool) -> AnyView {
    let rev = RwSignal::new(0u32);
    let count = Memo::new(move |_| rec.with(|r| r.get(key).and_then(|a| a.as_array()).map(|a| a.len()).unwrap_or(0)));
    let is_doc = sub.iter().any(|f| f.key == "unit_price") && sub.iter().any(|f| f.key == "quantity");
    let is_journal = sub.iter().any(|f| f.key == "debit");
    let purchase = matches!(kind, EntityKind::PurchaseOrder | EntityKind::Bill | EntityKind::Requisition);
    // Returns of an invoice show which invoice line each line takes back.
    // A credit note only credits amounts: its lines take nothing back.
    let from_invoice = Memo::new(move |_| {
        kind == EntityKind::ReturnOrder && rec.with(|r| vid(r, "invoice_id").is_some() && !r.get("credit_only").and_then(|b| b.as_bool()).unwrap_or(false))
    });

    let header = sub
        .iter()
        .map(|f| {
            let numeric = matches!(f.kind, FieldKind::Number | FieldKind::Money | FieldKind::Percent);
            view! { <th class={if numeric { "num" } else { "" }}>{f.label}</th> }
        })
        .collect_view();

    // The dropdowns' choices, read once for all lines.
    let choices = StoredValue::new(
        sub.iter()
            .filter_map(|f| match f.kind {
                FieldKind::Ref(k) => Some((k, st.db.with_untracked(|d| d.options(k)))),
                _ => None,
            })
            .collect::<HashMap<_, _>>(),
    );
    let sub_rows = sub.clone();
    let rows = move || {
        let _ = rev.get();
        let n = count.get();
        (0..n)
            .map(|i| line_row(i, key, sub_rows.clone(), rec, st, disabled, purchase, is_doc, from_invoice, rev, choices))
            .collect_view()
    };

    let sub_add = sub.clone();
    let add = move |_| {
        let tax = st.db.with_untracked(|d| d.settings.default_tax_rate);
        let line = blank_line(&sub_add, tax);
        rec.update(|r| {
            if !r[key].is_array() {
                r[key] = json!([]);
            }
            if let Some(a) = r[key].as_array_mut() {
                a.push(line);
            }
        });
    };

    let summary = move || {
        let cur = st.currency();
        if is_doc {
            let lines: Vec<DocLine> = rec.with(|r| serde_json::from_value(r.get(key).cloned().unwrap_or(Value::Null)).unwrap_or_default());
            let (s, t, total) = totals(&lines);
            view! {
                <div class="totals">
                    <div><span>"Subtotal"</span><span>{fmt::money(s, &cur)}</span></div>
                    <div><span>"Tax"</span><span>{fmt::money(t, &cur)}</span></div>
                    <div class="grand"><span>"Total"</span><span>{fmt::money(total, &cur)}</span></div>
                </div>
            }
            .into_any()
        } else if is_journal {
            let (dr, cr) = rec.with(|r| {
                r.get(key).and_then(|a| a.as_array()).map(|a| {
                    (a.iter().map(|l| vnum(l, "debit")).sum_exact(), a.iter().map(|l| vnum(l, "credit")).sum_exact())
                })
            }).unwrap_or((0.0, 0.0));
            let ok = (dr - cr).abs() < 0.005 && dr > 0.0;
            view! {
                <div class="totals">
                    <div><span>"Debit"</span><span>{fmt::money(dr, &cur)}</span></div>
                    <div><span>"Credit"</span><span>{fmt::money(cr, &cur)}</span></div>
                    <div class={if ok { "grand ok" } else { "grand bad" }}>
                        <span>{if ok { "Balanced ✓" } else { "Difference" }}</span>
                        <span>{fmt::money(dr - cr, &cur)}</span>
                    </div>
                </div>
            }
            .into_any()
        } else {
            view! { <span></span> }.into_any()
        }
    };

    view! {
        <div class="lines">
            <div class="table-wrap">
                <table class="table lines-table">
                    <thead>
                        <tr>
                            {header}
                            {move || from_invoice.get().then(|| view! { <th>"Invoice line"</th> })}
                            {is_doc.then(|| view! { <th class="num">"Amount"</th> })}
                            <th></th>
                        </tr>
                    </thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
            <div class="lines-foot">
                {(!disabled).then(|| view! {
                    <button class="btn ghost sm" on:click=add><Icon name="plus"/><span>"Add line"</span></button>
                })}
                {summary}
            </div>
        </div>
    }
    .into_any()
}

/// The unit price and discount JERP gives a sales line of `product` for
/// `qty`: the customer's price list, or else the product's sale price; in
/// the document's `currency` (empty: the customer's).
fn system_price(st: AppState, customer: Option<Id>, date: &str, currency: &str, product: Id, qty: f64) -> Option<(f64, f64)> {
    let date = if date.is_empty() { api::today() } else { date.to_string() };
    st.db.with_untracked(|d| {
        let list = d.get::<jerp_core::Product>(product)?.sale_price;
        let currency = if currency.trim().is_empty() { d.customer_currency(customer) } else { currency.to_string() };
        Some(d.price_for_in(customer, product, qty.max(1.0), &date, &currency).unwrap_or((list, 0.0)))
    })
}

/// The new price and discount of a sales line whose quantity changes to
/// `qty`, if JERP set its price (a price typed by hand stays) and the price
/// for the new quantity differs (a volume price begins or ends).
fn reprice(st: AppState, customer: Option<Id>, date: &str, currency: &str, before: &Value, qty: f64) -> Option<(f64, f64)> {
    let product = vid(before, "product_id")?;
    let same = |a: f64, b: f64| (a - b).abs() < 0.005;
    let (price, disc) = system_price(st, customer, date, currency, product, vnum(before, "quantity"))?;
    let has_disc = before.get("discount_pct").is_some();
    if !same(vnum(before, "unit_price"), price) || (has_disc && !same(vnum(before, "discount_pct"), disc)) {
        return None;
    }
    let new = system_price(st, customer, date, currency, product, qty)?;
    (!same(new.0, price) || (has_disc && !same(new.1, disc))).then_some(new)
}

/// The tax code of a document line: choosing one sets the line's rate.
#[allow(clippy::too_many_arguments)]
fn tax_code_select(
    label: String,
    cur: String,
    rec: RwSignal<Value>,
    key: &'static str,
    i: usize,
    st: AppState,
    disabled: bool,
    rev: RwSignal<u32>,
) -> AnyView {
    let codes: Vec<(String, String, f64)> = st.db.with_untracked(|d| {
        d.settings
            .tax
            .codes
            .iter()
            .filter(|c| c.active || c.code == cur)
            .map(|c| (c.code.clone(), c.label(), c.charged_rate()))
            .collect()
    });
    let known = cur.is_empty() || codes.iter().any(|(c, _, _)| *c == cur);
    let extra = (!known).then(|| {
        let (value, label) = (cur.clone(), cur.clone());
        view! { <option value=value prop:selected=true>{label}</option> }
    });
    let rates = StoredValue::new(codes.iter().map(|(c, _, r)| (c.clone(), *r)).collect::<HashMap<String, f64>>());
    let options = codes
        .into_iter()
        .map(|(c, l, _)| {
            let selected = c == cur;
            view! { <option value=c prop:selected=selected>{l}</option> }
        })
        .collect_view();
    let none = cur.is_empty();
    view! {
        <select aria-label=label disabled=disabled title="Tax code (empty: the domestic code of the rate)" on:change=move |ev| {
            let v = event_target_value(&ev);
            let rate = rates.with_value(|m| m.get(&v).copied());
            rec.update(|r| {
                let line = &mut r[key][i];
                line["tax_code"] = Value::String(v);
                if let Some(rate) = rate {
                    if line.get("tax_rate").is_some() {
                        line["tax_rate"] = json!(rate);
                    }
                }
            });
            rev.update(|x| *x += 1);
        }>
            <option value="" prop:selected=none>"By rate"</option>
            {extra}
            {options}
        </select>
    }
    .into_any()
}

#[allow(clippy::too_many_arguments)]
fn line_row(
    i: usize,
    key: &'static str,
    sub: Vec<Field>,
    rec: RwSignal<Value>,
    st: AppState,
    disabled: bool,
    purchase: bool,
    is_doc: bool,
    from_invoice: Memo<bool>,
    rev: RwSignal<u32>,
    choices: StoredValue<HashMap<EntityKind, Vec<(Id, String)>>>,
) -> impl IntoView {
    // Bumped when quantity re-prices the line, so price and discount show it.
    let repriced = RwSignal::new(0u32);
    let has_code = sub.iter().any(|f| f.key == "tax_code");
    // Order lines in a unit of their own (a box of 12): the product's purchase
    // or sales unit, priced per that unit.
    let has_unit = is_doc && sub.iter().any(|f| f.key == "unit");
    let cells = sub
        .into_iter()
        .map(|f| {
            let k = f.key;
            let init = rec.with_untracked(|r| r.get(key).and_then(|a| a.get(i)).and_then(|l| l.get(k)).cloned().unwrap_or(Value::Null));
            let integer = matches!(f.kind, FieldKind::Integer);
            let label = format!("{}, line {}", f.label, i + 1);
            let cell: AnyView = match f.kind {
                _ if k == "tax_code" => tax_code_select(label, init.as_str().unwrap_or("").to_string(), rec, key, i, st, disabled, rev),
                FieldKind::Ref(rk) => {
                    let opts = choices.with_value(|c| c.get(&rk).cloned()).unwrap_or_default();
                    let autofill = rk == EntityKind::Product && k == "product_id";
                    ref_select(Some(label), opts, init.as_u64(), disabled, move |val| {
                        let pid = val.as_u64();
                        rec.update(|r| {
                            r[key][i][k] = val;
                            // Another product: core links the return line again.
                            if autofill {
                                if let Some(l) = r[key][i].as_object_mut() {
                                    l.remove("source_line");
                                }
                            }
                        });
                        if autofill {
                            if let Some(p) = pid.and_then(|p| st.db.with_untracked(|d| d.get::<jerp_core::Product>(p).cloned())) {
                                // The product's tax code for this partner's tax position.
                                let code = if has_code {
                                    let (cust, vend) = rec.with_untracked(|r| (vid(r, "customer_id"), vid(r, "vendor_id")));
                                    st.db.with_untracked(|d| {
                                        let pos = if purchase { d.vendor_position(vend) } else { d.customer_position(cust) };
                                        d.suggested_tax_code(Some(p.id), p.tax_rate, pos, purchase).map(|c| (c.code.clone(), c.charged_rate()))
                                    })
                                } else {
                                    None
                                };
                                rec.update(|r| {
                                    let line = &mut r[key][i];
                                    if line.get("description").is_some() {
                                        line["description"] = json!(p.name);
                                    }
                                    if line.get("unit_price").is_some() {
                                        line["unit_price"] = json!(if purchase { p.cost_price } else { p.sale_price });
                                    }
                                    if line.get("discount_pct").is_some() && line.get("quantity").is_some() {
                                        line["discount_pct"] = json!(0.0);
                                    }
                                    if line.get("tax_rate").is_some() {
                                        line["tax_rate"] = json!(p.tax_rate);
                                    }
                                    if has_code {
                                        if let Some((c, rate)) = &code {
                                            line["tax_code"] = json!(c);
                                            line["tax_rate"] = json!(rate);
                                        } else {
                                            line["tax_code"] = json!("");
                                        }
                                    }
                                });
                                // Customer price list (sales documents only).
                                if !purchase {
                                    let (cust, date, qty, currency) = rec.with_untracked(|r| {
                                        (vid(r, "customer_id"), vstr(r, "date"), vnum(&r[key][i], "quantity"), vstr(r, "currency"))
                                    });
                                    let date = if date.is_empty() { api::today() } else { date };
                                    // In the document's currency (empty: the customer's).
                                    let found = st.db.with_untracked(|d| {
                                        let currency = if currency.trim().is_empty() { d.customer_currency(cust) } else { currency };
                                        d.price_for_in(cust, p.id, qty.max(1.0), &date, &currency)
                                    });
                                    if let Some((price, disc)) = found {
                                        rec.update(|r| {
                                            let line = &mut r[key][i];
                                            if line.get("quantity").is_some() {
                                                line["unit_price"] = json!(price);
                                                if line.get("discount_pct").is_some() {
                                                    line["discount_pct"] = json!(disc);
                                                }
                                            }
                                        });
                                    }
                                }
                                if has_unit {
                                    let unit = if purchase { p.purchase_unit.clone() } else { p.sales_unit.clone() };
                                    let factor = st.db.with_untracked(|d| d.unit_factor(p.id, &unit)).unwrap_or(1.0);
                                    let (vendor, date, qty) = rec.with_untracked(|r| (vid(r, "vendor_id"), vstr(r, "date"), vnum(&r[key][i], "quantity")));
                                    let date = if date.is_empty() { api::today() } else { date };
                                    let line = jerp_core::DocLine {
                                        product_id: Some(p.id),
                                        quantity: qty.max(1.0),
                                        unit: unit.clone(),
                                        unit_factor: if factor == 1.0 { 0.0 } else { factor },
                                        ..Default::default()
                                    };
                                    // Purchases: the vendor's price for the quantity, if it has one.
                                    let vendor_price = if purchase { st.db.with_untracked(|d| d.vendor_line_price(vendor, &line, &date)) } else { None };
                                    rec.update(|r| {
                                        let l = &mut r[key][i];
                                        l["unit"] = json!(unit);
                                        if let Some(price) = vendor_price {
                                            l["unit_price"] = json!(price);
                                        } else if factor != 1.0 {
                                            let per_unit = vnum(l, "unit_price");
                                            l["unit_price"] = json!((per_unit * factor * 1_000_000.0).round() / 1_000_000.0);
                                        }
                                    });
                                }
                                // Purchase prices are kept in the company's currency: a
                                // document in another one gets them at the rate of its date.
                                if purchase {
                                    let (vendor, date, currency, price) = rec.with_untracked(|r| (vid(r, "vendor_id"), vstr(r, "date"), vstr(r, "currency"), vnum(&r[key][i], "unit_price")));
                                    let date = if date.is_empty() { api::today() } else { date };
                                    let converted = st.db.with_untracked(|d| {
                                        let currency = if currency.trim().is_empty() { d.vendor_currency(vendor) } else { currency };
                                        d.is_foreign(&currency).then(|| d.from_company(&currency, price, &date))
                                    });
                                    if let Some(x) = converted {
                                        rec.update(|r| {
                                            if r[key][i].get("unit_price").is_some() {
                                                r[key][i]["unit_price"] = json!(x);
                                            }
                                        });
                                    }
                                }
                                rev.update(|x| *x += 1);
                            }
                        }
                    })
                }
                FieldKind::Select(opts) => {
                    let cur = init.as_str().unwrap_or("").to_string();
                    view! {
                        <select aria-label=label disabled=disabled on:change=move |ev| {
                            let v = event_target_value(&ev);
                            rec.update(|r| r[key][i][k] = Value::String(v));
                        }>
                            {opts.iter().map(|o| {
                                let o = *o;
                                view! { <option value=o prop:selected={o == cur}>{fmt::humanize(o)}</option> }
                            }).collect_view()}
                        </select>
                    }
                    .into_any()
                }
                FieldKind::Bool => {
                    let checked = init.as_bool().unwrap_or(false);
                    view! {
                        <input type="checkbox" class="line-check" aria-label=label prop:checked=checked disabled=disabled
                            on:change=move |ev| {
                                let on = event_target_checked(&ev);
                                rec.update(|r| r[key][i][k] = json!(on));
                            }/>
                    }
                    .into_any()
                }
                FieldKind::Number | FieldKind::Money | FieldKind::Percent | FieldKind::Integer => {
                    let shown = |v: Option<f64>| v.map(fmt::num).map(|s| s.replace(',', "")).unwrap_or_default();
                    // Price and discount follow a change of quantity (volume
                    // prices); what is typed into them is not rewritten.
                    let follows = matches!(k, "unit_price" | "discount_pct");
                    let value = move || {
                        if follows {
                            repriced.track();
                            shown(rec.with_untracked(|r| r[key][i][k].as_f64()))
                        } else {
                            shown(init.as_f64())
                        }
                    };
                    let reprices = !purchase && k == "quantity";
                    view! {
                        <input type="number" step="any" class="num" aria-label=label prop:value=value disabled=disabled
                            on:input=move |ev| {
                                let x = parse_num(&event_target_value(&ev));
                                let before = rec.with_untracked(|r| r[key][i].clone());
                                if integer {
                                    rec.update(|r| r[key][i][k] = json!(x.max(0.0).round() as u64));
                                } else {
                                    rec.update(|r| r[key][i][k] = json!(x));
                                }
                                if reprices {
                                    let (cust, date, currency) = rec.with_untracked(|r| (vid(r, "customer_id"), vstr(r, "date"), vstr(r, "currency")));
                                    if let Some((price, disc)) = reprice(st, cust, &date, &currency, &before, x) {
                                        rec.update(|r| {
                                            let line = &mut r[key][i];
                                            line["unit_price"] = json!(price);
                                            if line.get("discount_pct").is_some() {
                                                line["discount_pct"] = json!(disc);
                                            }
                                        });
                                        repriced.update(|n| *n += 1);
                                    }
                                }
                            }/>
                    }
                    .into_any()
                }
                _ => {
                    let value = init.as_str().unwrap_or("").to_string();
                    view! {
                        <input type="text" aria-label=label prop:value=value disabled=disabled
                            on:input=move |ev| {
                                let s = event_target_value(&ev);
                                rec.update(|r| r[key][i][k] = Value::String(s));
                            }/>
                    }
                    .into_any()
                }
            };
            view! { <td>{cell}</td> }
        })
        .collect_view();

    let amount = move || {
        let l: DocLine = rec.with(|r| serde_json::from_value(r[key][i].clone()).unwrap_or_default());
        crate::fmt::money(l.subtotal(), &st.currency())
    };

    // Read-only: set when the return is saved (or prefilled from the invoice).
    let source = move || {
        let n = rec.with(|r| r[key][i].get("source_line").and_then(|x| x.as_u64()));
        n.map(|n| format!("Line {}", n + 1)).unwrap_or_else(|| "—".into())
    };

    let remove = move |_| {
        rec.update(|r| {
            if let Some(a) = r[key].as_array_mut() {
                if i < a.len() {
                    a.remove(i);
                }
            }
        });
        rev.update(|x| *x += 1);
    };

    view! {
        <tr>
            {cells}
            {move || from_invoice.get().then(|| view! { <td class="muted">{source}</td> })}
            {is_doc.then(|| view! { <td class="num amount">{amount}</td> })}
            <td class="row-actions">
                {(!disabled).then(|| view! {
                    <button class="icon-btn sm" title="Remove line" aria-label=format!("Remove line {}", i + 1) on:click=remove><Icon name="x"/></button>
                })}
            </td>
        </tr>
    }
}
