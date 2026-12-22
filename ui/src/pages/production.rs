//! Production planning: the load of the work centers against their
//! capacity, the operations of started work orders and what they cost.

use jerp_core::{
    short_day, Command, Database, EntityKind, Hooks, Id, LoadCell, Module, OpStatus, OperationReport, ProductionAction, WoStatus, WorkCenter, WorkOrder,
};
use leptos::prelude::*;
use serde_json::json;

use crate::api;
use crate::components::{Empty, Kpi, PageHeader};
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

/// Days on the board by day, and by week.
const DAYS: u32 = 14;
const WEEKS_DAYS: u32 = 56;

/// The colour of a load: free, some, busy, full and more than available.
fn load_class(c: &LoadCell) -> &'static str {
    match c.utilization() {
        None if c.planned > 0.005 => "load over",
        None => "load off",
        Some(p) if p > 100.5 => "load over",
        Some(p) if p >= 85.0 => "load high",
        Some(p) if p >= 50.0 => "load mid",
        Some(p) if p > 0.5 => "load low",
        Some(_) => "load free",
    }
}

fn load_text(c: &LoadCell) -> String {
    match c.utilization() {
        Some(p) => format!("{p:.0}%"),
        None if c.planned > 0.005 => fmt::hours(c.planned),
        None => "–".into(),
    }
}

/// A number as an input shows it: no grouping, at most four decimals.
fn plain(x: f64) -> String {
    let s = format!("{:.4}", x.max(0.0));
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn parse(s: &str) -> f64 {
    s.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0)
}

/// What an operator types when reporting an operation.
#[derive(Clone, Copy)]
struct Draft {
    setup: RwSignal<String>,
    run: RwSignal<String>,
    good: RwSignal<String>,
    scrap: RwSignal<String>,
    rework: RwSignal<String>,
    finish: RwSignal<bool>,
    note: RwSignal<String>,
}

impl Draft {
    fn new() -> Draft {
        Draft {
            setup: RwSignal::new(String::new()),
            run: RwSignal::new(String::new()),
            good: RwSignal::new(String::new()),
            scrap: RwSignal::new(String::new()),
            rework: RwSignal::new(String::new()),
            finish: RwSignal::new(false),
            note: RwSignal::new(String::new()),
        }
    }

    /// Start from what is expected: the setup once, the units that came in.
    fn fill(self, setup: f64, run: f64, good: f64) {
        self.setup.set(plain(setup));
        self.run.set(plain(run));
        self.good.set(plain(good));
        self.scrap.set("0".into());
        self.rework.set("0".into());
        self.finish.set(false);
        self.note.set(String::new());
    }

    fn report(self) -> OperationReport {
        OperationReport {
            setup_minutes: parse(&self.setup.get_untracked()),
            run_minutes: parse(&self.run.get_untracked()),
            good: parse(&self.good.get_untracked()),
            scrap: parse(&self.scrap.get_untracked()),
            rework: parse(&self.rework.get_untracked()),
            finish: self.finish.get_untracked(),
            note: self.note.get_untracked(),
        }
    }
}

fn number_field(label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! {
        <label class="field">
            <span class="label">{label}</span>
            <input type="number" min="0" step="any" prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))/>
        </label>
    }
}

/// The form to report time and quantities of operation `index`.
fn report_form(wo: Id, index: usize, draft: Draft, open: RwSignal<Option<usize>>, run: impl Fn(Command) + Copy + Send + Sync + 'static) -> impl IntoView {
    let send = move |_| {
        let report = draft.report();
        open.set(None);
        run(Command::Production { action: ProductionAction::ReportOperation { work_order_id: wo, operation: index, report } });
    };
    view! {
        <div class="op-report">
            <div class="op-report-grid">
                {number_field("Setup (minutes)", draft.setup)}
                {number_field("Run (minutes)", draft.run)}
                {number_field("Good units", draft.good)}
                {number_field("Scrap", draft.scrap)}
                {number_field("Rework", draft.rework)}
                <label class="field">
                    <span class="label">"Note"</span>
                    <input type="text" prop:value=move || draft.note.get() on:input=move |ev| draft.note.set(event_target_value(&ev))/>
                </label>
            </div>
            <div class="op-report-foot">
                <label class="check">
                    <input type="checkbox" prop:checked=move || draft.finish.get() on:change=move |ev| draft.finish.set(event_target_checked(&ev))/>
                    <span>"The operation is done"</span>
                </label>
                <button class="btn ghost sm" on:click=move |_| open.set(None)>"Cancel"</button>
                <button class="btn primary sm" on:click=send><Icon name="check"/><span>"Report"</span></button>
            </div>
        </div>
    }
}

/// The operations of a started work order, with start and report buttons
/// (`can`: the user may work on it). `run` sends a command.
pub fn operations_view(d: &Database, wo: &WorkOrder, can: bool, run: impl Fn(Command) + Copy + Send + Sync + 'static) -> AnyView {
    let id = wo.id;
    let open: RwSignal<Option<usize>> = RwSignal::new(None);
    let draft = Draft::new();
    let rows = wo
        .operations
        .iter()
        .enumerate()
        .map(|(i, op)| {
            let center = op.step.work_center_id.map(|c| d.title_of(EntityKind::WorkCenter, c)).unwrap_or_default();
            let planned = match (op.start_date.is_empty(), op.start_date == op.end_date || op.end_date.is_empty()) {
                (true, _) if op.status != OpStatus::Done => " · not planned".to_string(),
                (true, _) => String::new(),
                (false, true) => format!(" · planned {}", fmt::date(&op.start_date)),
                (false, false) => format!(" · planned {} – {}", fmt::date(&op.start_date), fmt::date(&op.end_date)),
            };
            let mut done = format!("{} good", fmt::num(op.good()));
            if op.scrap() > 0.0 {
                done.push_str(&format!(" · {} scrap", fmt::num(op.scrap())));
            }
            if op.rework() > 0.0 {
                done.push_str(&format!(" · {} rework", fmt::num(op.rework())));
            }
            let time = format!("{} · {}", fmt::hours(op.minutes() / 60.0), fmt::money(op.cost(), &d.settings.currency));
            let check = op.inspection_id.map(|q| view! { <span class="muted small">{format!("Inspection {}", d.title_of(EntityKind::Inspection, q))}</span> });
            let flag = (op.step.quality_check && op.inspection_id.is_none()).then(|| view! { <span class="muted small" title="An inspection is planned when it is done">"Quality check"</span> });
            // Into this operation: the good units of the one before it.
            let came = if i == 0 { wo.quantity } else { wo.operations[i - 1].good() };
            let left = (came - op.processed()).max(0.0);
            let setup = if op.entries.is_empty() { op.step.setup_minutes } else { 0.0 };
            let run_min = op.step.run_minutes * left;
            let status = op.status;
            let buttons = (can && status != OpStatus::Done).then(|| {
                let start = (status == OpStatus::Ready).then(|| {
                    view! {
                        <button class="btn ghost sm" on:click=move |_| run(Command::Production { action: ProductionAction::StartOperation { work_order_id: id, operation: i } })>
                            <Icon name="play"/><span>"Start"</span>
                        </button>
                    }
                });
                let report = (status != OpStatus::Waiting).then(|| {
                    view! {
                        <button class="btn sm" on:click=move |_| {
                            draft.fill(setup, run_min, left);
                            open.set(Some(i));
                        }>
                            <Icon name="clock"/><span>"Report"</span>
                        </button>
                    }
                });
                view! { <span class="op-buttons">{start}{report}</span> }
            });
            view! {
                <div class="op-row">
                    <span class="op-seq">{op.step.sequence}</span>
                    <div class="op-main">
                        <strong>{op.step.name.clone()}</strong>
                        <span class="muted small">{format!("{center}{planned}")}</span>
                        {check}
                        {flag}
                    </div>
                    <div class="op-done">
                        <span>{done}</span>
                        <span class="muted small">{time}</span>
                    </div>
                    <span class={fmt::badge_class(status.as_str())}>{status.as_str()}</span>
                    {buttons}
                </div>
                {move || (open.get() == Some(i)).then(|| report_form(id, i, draft, open, run))}
            }
        })
        .collect_view();
    view! { <div class="op-list">{rows}</div> }.into_any()
}

/// Standard against actual cost of a work order made by a routing.
pub fn costs_view(d: &Database, id: Id) -> AnyView {
    let Some(c) = d.wo_costs(id) else { return view! { <span></span> }.into_any() };
    let cur = d.settings.currency.clone();
    let row = |label: &'static str, standard: f64, actual: f64| {
        let diff = actual - standard;
        let tone = if diff > 0.005 {
            "num var-up"
        } else if diff < -0.005 {
            "num var-down"
        } else {
            "num"
        };
        view! {
            <tr>
                <td>{label}</td>
                <td class="num">{fmt::money(standard, &cur)}</td>
                <td class="num">{fmt::money(actual, &cur)}</td>
                <td class=tone>{fmt::money(diff, &cur)}</td>
            </tr>
        }
    };
    let rows = view! {
        {row("Materials", c.standard_material, c.actual_material)}
        {row("Machine and labour time", c.standard_conversion, c.actual_conversion)}
        {row("Total", c.standard_total, c.actual_total)}
    };
    let mut notes = vec![format!("{} good · {} scrapped", fmt::num(c.produced), fmt::num(c.scrapped))];
    if c.scrap_cost > 0.0 {
        notes.push(format!("materials in scrap {}", fmt::money(c.scrap_cost, &cur)));
    }
    if c.wip.abs() > 0.005 {
        notes.push(format!("in work in progress {}", fmt::money(c.wip, &cur)));
    }
    if c.posted_variance.abs() > 0.005 {
        notes.push(format!("variance posted {}", fmt::money(c.posted_variance, &cur)));
    }
    view! {
        <div class="table-wrap">
            <table class="table wo-costs">
                <thead><tr><th></th><th class="num">"Standard"</th><th class="num">"Actual"</th><th class="num">"Difference"</th></tr></thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="muted small">{notes.join(" · ")}</p>
    }
    .into_any()
}

#[component]
pub fn ProductionPage() -> impl IntoView {
    let st = use_app();
    let weekly = RwSignal::new(false);
    let can = st.can(Module::Manufacturing);
    let t = api::today();
    let board = Memo::new(move |_| {
        let by_week = weekly.get();
        st.db.with(|d| {
            if by_week {
                d.capacity_board(&t, &t, WEEKS_DAYS).weeks()
            } else {
                d.capacity_board(&t, &t, DAYS)
            }
        })
    });
    let started = Memo::new(move |_| {
        st.db.with(|d| d.work_orders.iter().filter(|w| w.status == WoStatus::InProgress && w.is_routed()).cloned().collect::<Vec<WorkOrder>>())
    });
    let finished = Memo::new(move |_| {
        st.db.with(|d| {
            let mut done: Vec<Id> = d.work_orders.iter().filter(|w| w.status == WoStatus::Done && w.is_routed()).map(|w| w.id).collect();
            done.reverse();
            done.truncate(10);
            done.into_iter().filter_map(|id| d.wo_costs(id).map(|c| (id, d.title_of(EntityKind::WorkOrder, id), c))).collect::<Vec<_>>()
        })
    });
    let centers = Memo::new(move |_| st.db.with(|d| d.work_centers.len()));
    let plan_again = move |_| st.run(Command::Production { action: ProductionAction::Reschedule }, |_| ());

    let kpis = move || {
        let b = board.get();
        let cur = st.currency();
        let (available, planned) = b.rows.iter().map(|r| r.total()).fold((0.0, 0.0), |(a, p), c| (a + c.available, p + c.planned));
        let use_pct = if available > 0.005 { format!("{:.0}%", planned / available * 100.0) } else { "–".into() };
        let unplanned = b.orders.iter().filter(|o| !o.planned()).count();
        let variance: f64 = finished.with(|f| f.iter().map(|(_, _, c)| c.posted_variance).sum());
        view! {
            <Kpi label="Work centers" value=centers.get().to_string() icon="factory" tone="violet"/>
            <Kpi label="Load of the period" value=use_pct icon="activity" tone="blue" sub=format!("{} of {} planned", fmt::hours(planned), fmt::hours(available))/>
            <Kpi label="Orders to make" value=b.orders.len().to_string() icon="workflow" tone={if unplanned > 0 { "rose" } else { "green" }}
                sub={if unplanned > 0 { format!("{unplanned} do not fit in two years") } else { "all planned".to_string() }}/>
            <Kpi label="Variance of recent orders" value=fmt::money(variance, &cur) icon="chart" tone={if variance > 0.005 { "amber" } else { "green" }} sub="actual − standard"/>
        }
    };

    let board_view = move || {
        let b = board.get();
        if b.rows.is_empty() {
            return view! { <Empty icon="factory" title="No work centers yet" text="Add the machines, lines and workplaces where work is done, with their hours per weekday."/> }.into_any();
        }
        let by_week = weekly.get_untracked();
        let head = b
            .days
            .iter()
            .map(|d| {
                let label = if by_week { format!("Week of {}", short_day(d)) } else { short_day(d) };
                view! { <th class="num">{label}</th> }
            })
            .collect_view();
        let rows = b
            .rows
            .iter()
            .map(|r| {
                let id = r.work_center_id;
                let cells = r
                    .cells
                    .iter()
                    .map(|c| {
                        let tip = format!("{} planned of {} available", fmt::hours(c.planned), fmt::hours(c.available));
                        view! { <td class={format!("num {}", load_class(c))} title=tip>{load_text(c)}</td> }
                    })
                    .collect_view();
                let total = r.total();
                view! {
                    <tr>
                        <td><button class="link-btn" on:click=move |_| st.show_record(EntityKind::WorkCenter, id, None)>{r.name.clone()}</button></td>
                        {cells}
                        <td class={format!("num {}", load_class(&total))}>{load_text(&total)}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table capacity-board">
                    <thead><tr><th>"Work center"</th>{head}<th class="num">"Period"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
            <p class="muted small">"Planned hours of the open work orders against the hours available (holidays, machines under maintenance and efficiency taken off). Work orders are planned one after the other by planned date."</p>
        }
        .into_any()
    };

    let orders_view = move || {
        let b = board.get();
        if b.orders.is_empty() {
            return view! { <p class="muted">"No open work orders with a routing."</p> }.into_any();
        }
        let rows = b
            .orders
            .iter()
            .map(|o| {
                let id = o.work_order_id;
                let first = o.ops.iter().map(|p| p.start.clone()).find(|s| !s.is_empty()).unwrap_or_default();
                let end = o.end();
                let when = if end.is_empty() {
                    "does not fit in the next two years".to_string()
                } else if first.is_empty() || first == end {
                    fmt::date(&end)
                } else {
                    format!("{} – {}", fmt::date(&first), fmt::date(&end))
                };
                let state = if o.started { "In progress" } else { "Planned" };
                let hours: f64 = o.ops.iter().map(|p| p.hours).sum();
                view! {
                    <button class="mini-row link" on:click=move |_| st.show_record(EntityKind::WorkOrder, id, None)>
                        <span>{o.number.clone()}</span>
                        <span class="muted small">{format!("{} operations · {}", o.ops.len(), fmt::hours(hours))}</span>
                        <span class={if end.is_empty() { "muted small warn" } else { "muted small" }}>{when}</span>
                        <span class={fmt::badge_class(state)}>{state}</span>
                    </button>
                }
            })
            .collect_view();
        view! { <div>{rows}</div> }.into_any()
    };

    let run = move |cmd: Command| st.run(cmd, |_| ());
    let started_view = move || {
        let orders = started.get();
        if orders.is_empty() {
            return view! { <p class="muted">"No work order with operations is in progress. Start a work order whose product has a routing."</p> }.into_any();
        }
        st.db.with_untracked(|d| {
            orders
                .iter()
                .map(|w| {
                    let id = w.id;
                    let product = w.bom_id.and_then(|b| d.get::<jerp_core::Bom>(b)).and_then(|b| b.product_id).map(|p| d.title_of(EntityKind::Product, p)).unwrap_or_default();
                    let head = format!("{} · {} × {product}", w.number, fmt::num(w.quantity));
                    let made = format!("{} made · {} scrapped", fmt::num(w.produced), fmt::num(w.scrapped));
                    let ops = operations_view(d, w, can, run);
                    view! {
                        <div class="card wo-card">
                            <div class="wo-card-head">
                                <button class="link-btn" on:click=move |_| st.show_record(EntityKind::WorkOrder, id, None)><strong>{head}</strong></button>
                                <span class="muted small">{made}</span>
                            </div>
                            {ops}
                        </div>
                    }
                })
                .collect_view()
                .into_any()
        })
    };

    let finished_view = move || {
        let rows = finished.get();
        if rows.is_empty() {
            return view! { <p class="muted">"Completed work orders with a routing show their standard and actual cost here."</p> }.into_any();
        }
        let cur = st.currency();
        let rows = rows
            .into_iter()
            .map(|(id, title, c)| {
                let tone = if c.variance > 0.005 {
                    "num var-up"
                } else if c.variance < -0.005 {
                    "num var-down"
                } else {
                    "num"
                };
                view! {
                    <tr>
                        <td><button class="link-btn" on:click=move |_| st.show_record(EntityKind::WorkOrder, id, None)>{title}</button></td>
                        <td class="num">{fmt::num(c.produced)}</td>
                        <td class="num">{fmt::num(c.scrapped)}</td>
                        <td class="num">{fmt::money(c.standard_total, &cur)}</td>
                        <td class="num">{fmt::money(c.actual_total, &cur)}</td>
                        <td class=tone>{fmt::money(c.variance, &cur)}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table">
                    <thead><tr><th>"Work order"</th><th class="num">"Good"</th><th class="num">"Scrap"</th><th class="num">"Standard"</th><th class="num">"Actual"</th><th class="num">"Variance"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        }
        .into_any()
    };

    view! {
        <div class="page">
            <PageHeader title="Production planning" icon="activity" subtitle="The load of the work centers against their capacity, the operations of the work orders in progress and what they cost.">
                <button class="btn ghost" on:click=move |_| weekly.update(|w| *w = !*w)>
                    <Icon name="calendar"/><span>{move || if weekly.get() { "By day" } else { "By week" }}</span>
                </button>
                {can.then(|| view! {
                    <button class="btn ghost" disabled=move || st.busy.get() on:click=plan_again title="Plan the operations of the work orders in progress again">
                        <Icon name="refresh"/><span>"Plan again"</span>
                    </button>
                    <button class="btn ghost" on:click=move |_| st.open_new(EntityKind::Routing, json!({}))>
                        <Icon name="workflow"/><span>"New routing"</span>
                    </button>
                    <button class="btn primary" on:click=move |_| st.open_new(EntityKind::WorkCenter, json!({}))>
                        <Icon name="plus"/><span>"New work center"</span>
                    </button>
                })}
            </PageHeader>
            <div class="kpi-grid">{kpis}</div>
            <section class="card">
                <h3>{move || if weekly.get() { "Capacity by week" } else { "Capacity by day" }}</h3>
                {board_view}
            </section>
            <section class="card">
                <h3>"Open work orders"</h3>
                {orders_view}
            </section>
            <section>
                <h3>"Operations in progress"</h3>
                {started_view}
            </section>
            <section class="card">
                <h3>"Recently completed"</h3>
                {finished_view}
            </section>
        </div>
    }
}

/// The routing a planned work order will take, and its standard cost.
pub fn routing_note(d: &Database, wo: &WorkOrder, today: &str) -> Option<(Id, String, String)> {
    let day = if wo.planned_date.as_str() > today { wo.planned_date.as_str() } else { today };
    // The revision of the bill of materials it will start with.
    let bom = d.bom_for(wo.bom_id.and_then(|b| d.get::<jerp_core::Bom>(b))?, day);
    let r = match wo.routing_id {
        Some(r) => d.get::<jerp_core::Routing>(r)?,
        None => d.routing_for(bom, day)?,
    };
    let cost = d.standard_of(bom, &r.operations, wo.quantity);
    let centers: Vec<String> = r
        .operations
        .iter()
        .filter_map(|o| o.work_center_id.and_then(|c| d.get::<WorkCenter>(c)).map(|c| c.title()))
        .collect();
    Some((r.id, r.title(), format!("{} operations ({}) · standard cost {} a unit", r.operations.len(), centers.join(", "), fmt::money(cost.unit, &d.settings.currency))))
}
