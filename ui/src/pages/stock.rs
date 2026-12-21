//! Stock levels by warehouse, reorder alerts and valuation.

use jerp_core::money::SumExact;
use jerp_core::EntityKind;
use leptos::prelude::*;
use serde_json::{json, Value};

use crate::api;
use crate::components::{Kpi, PageHeader};
use crate::entity::RecordDrawer;
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

#[component]
pub fn StockPage() -> impl IntoView {
    let st = use_app();
    let query = RwSignal::new(String::new());
    let low_only = RwSignal::new(false);
    let open: RwSignal<Option<Value>> = RwSignal::new(None);
    let levels = Memo::new(move |_| st.db.with(|d| d.stock_levels()));
    let warehouses = Memo::new(move |_| st.db.with(|d| d.warehouses.iter().map(|w| w.name.clone()).collect::<Vec<_>>()));
    // A column for goods between warehouses, while there are any.
    let transit = Memo::new(move |_| levels.with(|l| l.iter().any(|r| r.in_transit != 0.0)));

    let adjust = move |product: u64, cost: f64| {
        let mut v = st.db.with_untracked(|d| d.new_record(EntityKind::StockMove, &api::today()));
        v["product_id"] = json!(product);
        v["unit_cost"] = json!(cost);
        v["reference"] = json!("Stock count");
        open.set(Some(v));
    };

    let rows = move || {
        let q = query.get().to_lowercase();
        let low = low_only.get();
        let cur = st.currency();
        let show_transit = transit.get();
        // Read in place: the levels are not copied on every key press.
        levels.with(|all| {
            let shown: Vec<_> = all
                .iter()
                .filter(|r| (!low || r.low()) && (q.is_empty() || r.name.to_lowercase().contains(&q) || r.sku.to_lowercase().contains(&q)))
                .collect();
            if shown.is_empty() {
                let text = if all.is_empty() { "No stocked products yet." } else { "No products match your search or filter." };
                return view! { <tr><td colspan="99" class="table-empty">{text}</td></tr> }.into_any();
            }
            shown
                .into_iter()
                .map(|r| {
                    let per = r.per_warehouse.iter().map(|q| view! { <td class="num">{fmt::num(*q)}</td> }).collect_view();
                    let in_transit = show_transit.then(|| view! { <td class="num">{fmt::num(r.in_transit)}</td> });
                    let pid = r.product_id;
                    let cost = r.unit_cost;
                    let status = if r.total <= 0.0 { ("Out of stock", "badge red") } else if r.low() { ("Reorder", "badge amber") } else { ("OK", "badge green") };
                    view! {
                        <tr>
                            <td class="mono">{r.sku.clone()}</td>
                            <td><strong>{r.name.clone()}</strong><br/><small class="muted">{r.category.clone()}</small></td>
                            {per}
                            {in_transit}
                            <td class="num strong">{format!("{} {}", fmt::num(r.total), r.unit)}</td>
                            <td class="num">{fmt::num(r.reorder_level)}</td>
                            <td class="num">{fmt::money(r.unit_cost, &cur)}</td>
                            <td class="num">{fmt::money(r.value, &cur)}</td>
                            <td><span class={status.1}>{status.0}</span></td>
                            <td><button class="btn ghost sm" aria-label="Adjust stock" on:click=move |_| adjust(pid, cost)><Icon name="arrows"/><span class="hide-sm">"Adjust"</span></button></td>
                        </tr>
                    }
                })
                .collect_view()
                .into_any()
        })
    };

    view! {
        <div class="page">
            <PageHeader title="Stock levels" icon="bars" subtitle="On-hand quantities per warehouse and in transit between them, valued at moving average cost.">
                <button class="btn ghost" on:click=move |_| st.go(crate::state::Page::StockMoves)><Icon name="arrows"/><span>"Stock ledger"</span></button>
                <button class="btn ghost" on:click=move |_| st.go(crate::state::Page::Transfers)><Icon name="truck"/><span>"Transfers"</span></button>
            </PageHeader>
            <div class="kpi-grid">
                {move || {
                    let c = st.currency();
                    let (value, n, low, out) = levels.with(|l| {
                        let value: f64 = l.iter().map(|r| r.value).sum_exact();
                        (value, l.len(), l.iter().filter(|r| r.low()).count(), l.iter().filter(|r| r.total <= 0.0).count())
                    });
                    view! {
                        <Kpi label="Inventory value" value=fmt::money(value, &c) icon="wallet" tone="violet"/>
                        <Kpi label="Stocked items" value=n.to_string() icon="box" tone="teal"/>
                        <Kpi label="Below reorder level" value=low.to_string() icon="alert" tone="amber"/>
                        <Kpi label="Out of stock" value=out.to_string() icon="ban" tone="rose"/>
                    }
                }}
            </div>
            <div class="card table-card">
                <div class="toolbar">
                    <div class="search">
                        <Icon name="search"/>
                        <input type="search" aria-label="Search stock" placeholder="Search SKU or product…" on:input=move |ev| query.set(event_target_value(&ev))/>
                    </div>
                    <label class="check">
                        <input type="checkbox" on:change=move |ev| low_only.set(event_target_checked(&ev))/>
                        <span>"Only items to reorder"</span>
                    </label>
                </div>
                <div class="table-wrap">
                    <table class="table">
                        <thead>
                            <tr>
                                <th>"SKU"</th>
                                <th>"Product"</th>
                                {move || warehouses.get().into_iter().map(|w| view! { <th class="num">{w}</th> }).collect_view()}
                                {move || transit.get().then(|| view! { <th class="num">"In transit"</th> })}
                                <th class="num">"Total"</th>
                                <th class="num">"Reorder at"</th>
                                <th class="num">"Unit cost"</th>
                                <th class="num">"Value"</th>
                                <th>"Status"</th>
                                <th></th>
                            </tr>
                        </thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
            </div>
            <RecordDrawer kind=EntityKind::StockMove open=open/>
        </div>
    }
}
