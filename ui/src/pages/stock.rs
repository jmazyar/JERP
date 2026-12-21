//! Stock levels by warehouse, reorder alerts and valuation.

use jerp_core::money::SumExact;
use jerp_core::{AvailabilityRule, EntityKind, InvoicePolicy, LandedSplit, Settings};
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
                            <td class="num" title="Reserved by confirmed orders not delivered yet">{fmt::num(r.reserved)}</td>
                            <td class={if r.available < 0.0 { "num neg" } else { "num" }} title="Out of quarantine and not reserved">{fmt::num(r.available)}</td>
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
                <button class="btn ghost" on:click=move |_| st.go(crate::state::Page::InventoryReports)><Icon name="chart"/><span>"Reports"</span></button>
            </PageHeader>
            <ExpiringLots/>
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
                                <th class="num">"Reserved"</th>
                                <th class="num">"Available"</th>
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

/// Lots that expire within the company's warning period, or have expired.
#[component]
fn ExpiringLots() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let lots = Memo::new(move |_| st.db.with(|d| d.expiring_lots(&today)));
    move || {
        let list = lots.get();
        if list.is_empty() {
            return ().into_any();
        }
        let now = api::today();
        let rows = st.db.with_untracked(|d| {
            list.iter()
                .map(|l| {
                    let product = d.title_of(EntityKind::Product, l.product_id);
                    let wh = l.warehouse_id.map(|w| d.title_of(EntityKind::Warehouse, w)).unwrap_or_default();
                    let expired = l.expiry_date.as_str() < now.as_str();
                    view! {
                        <tr>
                            <td>{product}</td>
                            <td class="mono">{l.lot.clone()}</td>
                            <td>{wh}</td>
                            <td>{l.bin.clone()}</td>
                            <td class="num">{fmt::num(l.quantity)}</td>
                            <td><span class={if expired { "badge red" } else { "badge amber" }}>{fmt::date(&l.expiry_date)}</span></td>
                        </tr>
                    }
                })
                .collect_view()
        });
        view! {
            <div class="card table-card">
                <div class="card-head"><h3>"Expiring lots"</h3></div>
                <div class="table-wrap">
                    <table class="table">
                        <thead><tr><th>"Product"</th><th>"Lot"</th><th>"Warehouse"</th><th>"Bin"</th><th class="num">"Quantity"</th><th>"Expires"</th></tr></thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
            </div>
        }
        .into_any()
    }
}

/// Inventory reports: valuation on a past date, movements of a period,
/// stock aging and the traceability of a lot or serial number.
#[component]
pub fn InventoryReports() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let tab = RwSignal::new("valuation");
    let as_of = RwSignal::new(today.clone());
    let from = RwSignal::new(format!("{}-01", &today[..7.min(today.len())]));
    let to = RwSignal::new(today.clone());
    let lot = RwSignal::new(String::new());

    let valuation = move || {
        let cur = st.currency();
        let date = as_of.get();
        let rows = st.db.with(|d| d.valuation_at(&date));
        let total: f64 = rows.iter().map(|r| r.value).sum_exact();
        let body = rows
            .into_iter()
            .map(|r| {
                view! {
                    <tr>
                        <td class="mono">{r.sku}</td>
                        <td>{r.name}</td>
                        <td class="num">{format!("{} {}", fmt::num(r.quantity), r.unit)}</td>
                        <td class="num">{fmt::money(r.value, &cur)}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table report">
                    <thead><tr><th>"SKU"</th><th>"Product"</th><th class="num">"Quantity"</th><th class="num">"Value"</th></tr></thead>
                    <tbody>{body}</tbody>
                    <tfoot><tr><td colspan="3"><strong>"Total"</strong></td><td class="num strong">{fmt::money(total, &cur)}</td></tr></tfoot>
                </table>
            </div>
            <p class="muted small pad">"Quantities on the date, valued at the cost of each stock move up to then (moving average cost); it matches account 1200 on that date."</p>
        }
        .into_any()
    };

    let movements = move || {
        let (f, t) = (from.get(), to.get());
        let rows = st.db.with(|d| d.movement_summary(&f, &t));
        let body = rows
            .into_iter()
            .map(|r| {
                view! {
                    <tr>
                        <td class="mono">{r.sku}</td>
                        <td>{r.name}</td>
                        <td class="num">{fmt::num(r.opening)}</td>
                        <td class="num">{fmt::num(r.received)}</td>
                        <td class="num">{fmt::num(r.issued)}</td>
                        <td class="num">{fmt::num(r.adjusted)}</td>
                        <td class="num">{fmt::num(r.transferred)}</td>
                        <td class="num strong">{format!("{} {}", fmt::num(r.closing), r.unit)}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table report">
                    <thead><tr><th>"SKU"</th><th>"Product"</th><th class="num">"Opening"</th><th class="num">"Received"</th><th class="num">"Issued"</th><th class="num">"Adjusted"</th><th class="num">"Transfers"</th><th class="num">"Closing"</th></tr></thead>
                    <tbody>{body}</tbody>
                </table>
            </div>
        }
        .into_any()
    };

    let aging = move || {
        let cur = st.currency();
        let rows = st.db.with(|d| d.stock_aging(&api::today()));
        let body = rows
            .into_iter()
            .map(|r| {
                let buckets = r.buckets.iter().map(|b| view! { <td class="num">{fmt::num(*b)}</td> }).collect_view();
                view! {
                    <tr>
                        <td class="mono">{r.sku}</td>
                        <td>{r.name}</td>
                        <td class="num">{format!("{} {}", fmt::num(r.quantity), r.unit)}</td>
                        {buckets}
                        <td class="num">{fmt::money(r.value, &cur)}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table report">
                    <thead>
                        <tr>
                            <th>"SKU"</th><th>"Product"</th><th class="num">"In stock"</th>
                            {jerp_core::STOCK_AGE_BUCKETS.iter().map(|b| view! { <th class="num">{*b}</th> }).collect_view()}
                            <th class="num">"Value"</th>
                        </tr>
                    </thead>
                    <tbody>{body}</tbody>
                </table>
            </div>
            <p class="muted small pad">"How long the goods have been in stock, oldest goods leaving first."</p>
        }
        .into_any()
    };

    let trace = move || {
        let code = lot.get();
        if code.trim().is_empty() {
            return view! { <p class="muted pad">"Enter a lot or serial number to see where it came from and where it went."</p> }.into_any();
        }
        let body = st.db.with(|d| {
            d.lot_trace(&code)
                .into_iter()
                .map(|r| {
                    let product = r.product_id.map(|p| d.title_of(EntityKind::Product, p)).unwrap_or_default();
                    let wh = r.warehouse_id.map(|w| d.title_of(EntityKind::Warehouse, w)).unwrap_or_default();
                    view! {
                        <tr>
                            <td>{fmt::date(&r.date)}</td>
                            <td>{product}</td>
                            <td class="mono">{r.lot}</td>
                            <td><span class={fmt::badge_class(r.kind.as_str())}>{jerp_core::humanize(r.kind.as_str())}</span></td>
                            <td class="num">{fmt::num(r.quantity)}</td>
                            <td>{wh}</td>
                            <td>{r.document}</td>
                            <td>{r.reference}</td>
                            <td>{r.partner}</td>
                        </tr>
                    }
                })
                .collect_view()
        });
        view! {
            <div class="table-wrap">
                <table class="table report">
                    <thead><tr><th>"Date"</th><th>"Product"</th><th>"Lot"</th><th>"Move"</th><th class="num">"Quantity"</th><th>"Warehouse"</th><th>"Document"</th><th>"Order"</th><th>"Customer / vendor"</th></tr></thead>
                    <tbody>{body}</tbody>
                </table>
            </div>
        }
        .into_any()
    };

    let tabs = [("valuation", "Valuation"), ("movements", "Movements"), ("aging", "Stock aging"), ("trace", "Lot trace")]
        .into_iter()
        .map(|(k, label)| view! { <button class=move || if tab.get() == k { "tab active" } else { "tab" } on:click=move |_| tab.set(k)>{label}</button> })
        .collect_view();

    view! {
        <div class="page">
            <PageHeader title="Inventory reports" icon="chart" subtitle="Stock value on any date, movements of a period, stock aging and lot traceability.">
                <button class="btn ghost" aria-label="Print" on:click=move |_| api::print()><Icon name="printer"/><span class="hide-sm">"Print"</span></button>
            </PageHeader>
            <div class="tabs no-print">{tabs}</div>
            <div class="card filters no-print">
                {move || match tab.get() {
                    "valuation" => view! {
                        <label class="field">
                            <span class="label">"As of"</span>
                            <input type="date" prop:value=move || as_of.get() on:input=move |ev| as_of.set(event_target_value(&ev))/>
                        </label>
                    }.into_any(),
                    "movements" => view! {
                        <label class="field">
                            <span class="label">"From"</span>
                            <input type="date" prop:value=move || from.get() on:input=move |ev| from.set(event_target_value(&ev))/>
                        </label>
                        <label class="field">
                            <span class="label">"To"</span>
                            <input type="date" prop:value=move || to.get() on:input=move |ev| to.set(event_target_value(&ev))/>
                        </label>
                    }.into_any(),
                    "trace" => view! {
                        <label class="field">
                            <span class="label">"Lot or serial number"</span>
                            <input type="search" prop:value=move || lot.get() on:change=move |ev| lot.set(event_target_value(&ev))/>
                        </label>
                    }.into_any(),
                    _ => ().into_any(),
                }}
            </div>
            <div class="card">
                {move || match tab.get() {
                    "movements" => movements(),
                    "aging" => aging(),
                    "trace" => trace(),
                    _ => valuation(),
                }}
            </div>
        </div>
    }
}

/// Company settings for stock: transfers, deliveries and receipts in parts,
/// tolerances of the three-way match, availability, landed costs, counts,
/// quarantine and expiry warnings.
#[component]
pub fn InventorySettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let s = settings;
    let toggle = move |label: &'static str, hint: &'static str, get: fn(&Settings) -> bool, put: fn(&mut Settings, bool)| {
        let initial = s.with_untracked(get);
        view! {
            <label class="setting-row">
                <span class="setting-text"><strong>{label}</strong><span class="muted small">{hint}</span></span>
                <span class="switch">
                    <input type="checkbox" aria-label=label prop:checked=initial on:change=move |ev| { let v = event_target_checked(&ev); s.update(|x| put(x, v)); }/>
                    <span class="slider"></span>
                </span>
            </label>
        }
    };
    let percent = move |label: &'static str, get: fn(&Settings) -> f64, put: fn(&mut Settings, f64)| {
        let initial = fmt::num(s.with_untracked(get)).replace(',', "");
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="number" step="0.1" min="0" max="100" class="num" prop:value=initial
                    on:input=move |ev| { let v = event_target_value(&ev).parse::<f64>().unwrap_or(0.0); s.update(|x| put(x, v)); }/>
            </label>
        }
    };
    let policy = s.with_untracked(|x| x.stock.invoice_policy);
    let rule = s.with_untracked(|x| x.stock.availability);
    let split = s.with_untracked(|x| x.stock.landed_split);
    let days = s.with_untracked(|x| x.stock.expiry_warning_days);
    view! {
        <div class="card">
            <div class="card-head"><h3>"Inventory"</h3></div>
            <p class="muted pad">"Stock is valued at moving average cost: goods coming in blend their cost into the average, goods going out leave at it."</p>
            {toggle("Transfers are shipped and received", "Two steps: the goods leave one warehouse when shipped and show as in transit until the other warehouse receives them. Off: a transfer moves the goods at once.",
                |x| x.transfers_in_transit, |x, v| x.transfers_in_transit = v)}
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Invoice sales orders"</span>
                    <select on:change=move |ev| { if let Some(p) = InvoicePolicy::parse(&event_target_value(&ev)) { s.update(|x| x.stock.invoice_policy = p); } }>
                        {[(InvoicePolicy::Delivered, "For what was delivered"), (InvoicePolicy::Ordered, "For what was ordered (before delivery)")]
                            .map(|(p, name)| view! { <option value=p.as_str() prop:selected={p == policy}>{name}</option> })
                            .collect_view()}
                    </select>
                </label>
                <label class="field">
                    <span class="label">"Confirming orders beyond available stock"</span>
                    <select on:change=move |ev| { if let Some(r) = AvailabilityRule::parse(&event_target_value(&ev)) { s.update(|x| x.stock.availability = r); } }>
                        {[(AvailabilityRule::Warn, "Confirm, with a warning"), (AvailabilityRule::Refuse, "Cannot be confirmed"), (AvailabilityRule::Ignore, "Do not check")]
                            .map(|(r, name)| view! { <option value=r.as_str() prop:selected={r == rule}>{name}</option> })
                            .collect_view()}
                    </select>
                </label>
                {percent("Over-delivery allowed (%)", |x| x.stock.over_delivery_pct, |x, v| x.stock.over_delivery_pct = v)}
                {percent("Over-receipt allowed (%)", |x| x.stock.over_receipt_pct, |x, v| x.stock.over_receipt_pct = v)}
                {percent("Bills: more than received allowed (%)", |x| x.stock.bill_quantity_tolerance_pct, |x, v| x.stock.bill_quantity_tolerance_pct = v)}
                {percent("Bills: price difference allowed without approval (%)", |x| x.stock.price_tolerance_pct, |x, v| x.stock.price_tolerance_pct = v)}
                <label class="field">
                    <span class="label">"Landed costs are shared"</span>
                    <select on:change=move |ev| { if let Some(l) = LandedSplit::parse(&event_target_value(&ev)) { s.update(|x| x.stock.landed_split = l); } }>
                        {[(LandedSplit::ByValue, "By the value of the goods"), (LandedSplit::ByQuantity, "By quantity")]
                            .map(|(l, name)| view! { <option value=l.as_str() prop:selected={l == split}>{name}</option> })
                            .collect_view()}
                    </select>
                </label>
                <label class="field">
                    <span class="label">"Warn about lots expiring within (days)"</span>
                    <input type="number" step="1" min="0" class="num" prop:value=days.to_string()
                        on:input=move |ev| { let v = event_target_value(&ev).parse::<u32>().unwrap_or(0); s.update(|x| x.stock.expiry_warning_days = v); }/>
                </label>
            </div>
            {toggle("No goods move while a warehouse is counted", "From starting a stock count until it is posted, deliveries, receipts and adjustments in that warehouse are refused, so the count stays right.",
                |x| x.stock.freeze_during_count, |x, v| x.stock.freeze_during_count = v)}
            {toggle("Receive goods into quarantine until inspected", "Goods received go to the QUARANTINE bin with an incoming inspection; they are on hand but cannot be delivered until the inspection passes.",
                |x| x.stock.quarantine_receipts, |x, v| x.stock.quarantine_receipts = v)}
        </div>
    }
}
