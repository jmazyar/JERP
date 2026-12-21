//! Drag-and-drop boards for opportunities, cases, candidates and tasks.

use jerp_core::money::SumExact;
use jerp_core::{meta, CaseStatus, Command, EntityKind, Id, OppStage, Stage, TaskStatus};
use leptos::prelude::*;
use serde_json::{json, Value};

use crate::api;
use crate::components::{stars, Avatar, PageHeader};
use crate::entity::{focus_effect, vid, vnum, vstr, EntityPage, RecordDrawer};
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

fn stages(kind: EntityKind) -> (&'static str, &'static [&'static str]) {
    match kind {
        EntityKind::Opportunity => ("stage", OppStage::ALL),
        EntityKind::Case => ("status", CaseStatus::ALL),
        EntityKind::Candidate => ("stage", Stage::ALL),
        _ => ("status", TaskStatus::ALL),
    }
}

/// Finished work piles up over the years: such a column shows the newest
/// cards first.
fn is_closed(stage: &str) -> bool {
    matches!(stage, "ClosedWon" | "ClosedLost" | "Resolved" | "Closed" | "Hired" | "Rejected" | "Done")
}

/// Cards drawn per column until the user asks for all of them.
const CARDS: usize = 50;

#[derive(Clone, PartialEq)]
struct CardData {
    id: Id,
    value: Value,
    title: String,
    subtitle: String,
    person: String,
    meta: String,
    chip: String,
    amount: f64,
    overdue: bool,
}

#[component]
pub fn Board(kind: EntityKind) -> impl IntoView {
    let st = use_app();
    let m = meta(kind);
    let (field, all_cols) = stages(kind);
    // Deals: the stages the company uses (and any that still has deals),
    // named as in the sales settings.
    let cols: Vec<&'static str> = st.db.with_untracked(|d| {
        all_cols
            .iter()
            .copied()
            .filter(|s| match OppStage::parse(s).filter(|_| kind == EntityKind::Opportunity) {
                Some(x) => d.stage_used(x) || d.opportunities.iter().any(|o| o.stage == x),
                None => true,
            })
            .collect()
    });
    let title = move |s: &str| match OppStage::parse(s).filter(|_| kind == EntityKind::Opportunity) {
        Some(x) => st.db.with_untracked(|d| d.stage_label(x)),
        None => fmt::humanize(s),
    };
    let filter: RwSignal<Option<Id>> = RwSignal::new(None);
    let list_view = RwSignal::new(false);
    let dragging: RwSignal<Option<Id>> = RwSignal::new(None);
    let over: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let open: RwSignal<Option<Value>> = RwSignal::new(None);
    let today = api::today();
    focus_effect(kind, open);

    // Filter options: jobs for candidates, projects for tasks, owners for CRM.
    let filter_kind = match kind {
        EntityKind::Candidate => Some((EntityKind::Job, "job_id", "All jobs")),
        EntityKind::Task => Some((EntityKind::Project, "project_id", "All projects")),
        EntityKind::Opportunity | EntityKind::Case => Some((EntityKind::User, "owner_id", "All owners")),
        _ => None,
    };

    let cards = Memo::new(move |_| {
        let f = filter.get();
        st.db.with(|d| {
            let cur = d.settings.currency.clone();
            d.list_values(kind)
                .into_iter()
                .filter(|v| match (filter_kind, f) {
                    (Some((_, key, _)), Some(fid)) => vid(v, key) == Some(fid),
                    _ => true,
                })
                .map(|v| {
                    let id = vid(&v, "id").unwrap_or(0);
                    let (title, subtitle, person, meta, chip, amount, overdue) = match kind {
                        EntityKind::Opportunity => {
                            let close = vstr(&v, "close_date");
                            let stage = vstr(&v, "stage");
                            let open_deal = !matches!(stage.as_str(), "ClosedWon" | "ClosedLost");
                            let value = d.get::<jerp_core::Opportunity>(id).map_or(0.0, |o| o.value());
                            (
                                vstr(&v, "name"),
                                vid(&v, "customer_id").map(|c| d.title_of(EntityKind::Customer, c)).unwrap_or_default(),
                                vid(&v, "owner_id").map(|u| d.title_of(EntityKind::User, u)).unwrap_or_default(),
                                format!("{}% · close {}", fmt::num(vnum(&v, "probability")), fmt::date(&close)),
                                fmt::money(value, &cur),
                                value,
                                open_deal && !close.is_empty() && close < today,
                            )
                        }
                        EntityKind::Case => {
                            let due = vstr(&v, "due_date");
                            let status = vstr(&v, "status");
                            let open_case = !matches!(status.as_str(), "Resolved" | "Closed");
                            (
                                vstr(&v, "subject"),
                                format!(
                                    "{} · {}",
                                    vstr(&v, "number"),
                                    vid(&v, "customer_id").map(|c| d.title_of(EntityKind::Customer, c)).unwrap_or_default()
                                ),
                                vid(&v, "owner_id").map(|u| d.title_of(EntityKind::User, u)).unwrap_or_default(),
                                if due.is_empty() { String::new() } else { format!("due {}", fmt::date(&due)) },
                                vstr(&v, "priority"),
                                0.0,
                                open_case && !due.is_empty() && due < today,
                            )
                        }
                        EntityKind::Candidate => {
                            let job = vid(&v, "job_id").map(|j| d.title_of(EntityKind::Job, j)).unwrap_or_default();
                            let applied = vstr(&v, "applied_on");
                            let days = jerp_core::util::days_between(&applied, &today);
                            (
                                format!("{} {}", vstr(&v, "first_name"), vstr(&v, "last_name")),
                                job,
                                format!("{} {}", vstr(&v, "first_name"), vstr(&v, "last_name")),
                                if days <= 0 { "applied today".into() } else { format!("applied {days}d ago") },
                                stars(v.get("rating").and_then(|r| r.as_u64()).unwrap_or(0) as u32),
                                0.0,
                                false,
                            )
                        }
                        _ => {
                            let project = vid(&v, "project_id").map(|p| d.title_of(EntityKind::Project, p)).unwrap_or_default();
                            let who = vid(&v, "assignee_id").map(|e| d.title_of(EntityKind::Employee, e)).unwrap_or_default();
                            let due = vstr(&v, "due_date");
                            let late = !due.is_empty() && due < today && vstr(&v, "status") != "Done";
                            (
                                vstr(&v, "title"),
                                project,
                                who,
                                if due.is_empty() { String::new() } else { format!("due {}", fmt::date(&due)) },
                                vstr(&v, "priority"),
                                0.0,
                                late,
                            )
                        }
                    };
                    CardData { id, value: v, title, subtitle, person, meta, chip, amount, overdue }
                })
                .collect::<Vec<_>>()
        })
    });

    let filter_view = filter_kind.map(|(fk, _, all)| {
        let opts = move || {
            st.db.with(|d| d.options(fk))
                .into_iter()
                .map(|(id, t)| view! { <option value={id.to_string()} prop:selected=move || filter.get() == Some(id)>{t}</option> })
                .collect_view()
        };
        view! {
            <select class="filter-select" aria-label="Filter" prop:value=move || filter.get().map(|f| f.to_string()).unwrap_or_default() on:change=move |ev| filter.set(event_target_value(&ev).parse::<u64>().ok())>
                <option value="">{all}</option>
                {opts}
            </select>
        }
    });

    let new_click = move |_| {
        let mut v = st.blank(kind);
        if let (Some((_, key, _)), Some(fid)) = (filter_kind, filter.get_untracked()) {
            v[key] = json!(fid);
        }
        open.set(Some(v));
    };

    let move_to = move |id: Id, stage: &'static str| {
        st.run(Command::SetStage { kind, id, stage: stage.to_string() }, |_| ());
    };

    // Columns that show all their cards.
    let full: RwSignal<Vec<&'static str>> = RwSignal::new(Vec::new());

    let columns = move || {
        cols.iter()
            .enumerate()
            .map(|(ci, stage)| {
                let stage: &'static str = stage;
                let in_col = move || {
                    let most = if full.with(|f| f.contains(&stage)) { usize::MAX } else { CARDS };
                    cards.with(|cs| {
                        let mine = cs.iter().filter(|c| vstr(&c.value, field) == stage);
                        if is_closed(stage) { mine.rev().take(most).cloned().collect::<Vec<_>>() } else { mine.take(most).cloned().collect() }
                    })
                };
                let count = move || cards.with(|cs| cs.iter().filter(|c| vstr(&c.value, field) == stage).count());
                let sum = move || {
                    let total: f64 = cards.with(|cs| cs.iter().filter(|c| vstr(&c.value, field) == stage).map(|c| c.amount).sum_exact());
                    if total > 0.0 { fmt::compact(total, &st.currency()) } else { String::new() }
                };
                let prev = if ci > 0 { Some(cols[ci - 1]) } else { None };
                let next = cols.get(ci + 1).copied();
                view! {
                    <section
                        class=move || if over.get() == Some(stage) { "column over" } else { "column" }
                        on:dragover=move |ev| { ev.prevent_default(); over.set(Some(stage)); }
                        on:dragleave=move |_| over.set(None)
                        on:drop=move |ev| {
                            ev.prevent_default();
                            over.set(None);
                            if let Some(id) = dragging.get_untracked() {
                                dragging.set(None);
                                move_to(id, stage);
                            }
                        }
                    >
                        <header class={format!("column-head s-{}", stage.to_lowercase())}>
                            <span class="col-title">{title(stage)}</span>
                            <span class="col-count">{count}</span>
                            <span class="col-sum muted">{sum}</span>
                        </header>
                        <div class="column-body">
                            {move || {
                                let list = in_col();
                                if list.is_empty() {
                                    return view! { <p class="muted small center column-empty">"No cards yet"</p> }.into_any();
                                }
                                list.into_iter().map(|c| {
                                let id = c.id;
                                let v = c.value.clone();
                                let v2 = v.clone();
                                let person = c.person.clone();
                                let chip = c.chip.clone();
                                let badge = matches!(kind, EntityKind::Task | EntityKind::Case);
                                let chip_cls = if badge { fmt::badge_class(&chip) } else { "chip-plain" };
                                let chip_text = if badge { fmt::humanize(&chip) } else { chip.clone() };
                                view! {
                                    <article
                                        class={if c.overdue { "kcard overdue" } else { "kcard" }}
                                        draggable="true"
                                        on:dragstart=move |ev: leptos::ev::DragEvent| {
                                            if let Some(dt) = ev.data_transfer() {
                                                let _ = dt.set_data("text/plain", &id.to_string());
                                            }
                                            dragging.set(Some(id));
                                        }
                                        on:dragend=move |_| dragging.set(None)
                                        tabindex="0"
                                        on:click=move |_| open.set(Some(v.clone()))
                                        on:keydown=move |ev| {
                                            // Enter on the card itself, not on its move buttons.
                                            if ev.key() == "Enter" && ev.target() == ev.current_target() {
                                                open.set(Some(v2.clone()));
                                            }
                                        }
                                    >
                                        <div class="kcard-top">
                                            <strong>{c.title.clone()}</strong>
                                            {(!person.is_empty()).then(|| view! { <Avatar name=person.clone() small=true/> })}
                                        </div>
                                        <p class="muted">{c.subtitle.clone()}</p>
                                        <div class="kcard-foot">
                                            <span class={chip_cls}>{chip_text}</span>
                                            <span class="muted small">{c.meta.clone()}</span>
                                        </div>
                                        <div class="kcard-move">
                                            {prev.map(|p| view! {
                                                <button class="icon-btn sm" title={format!("Move to {}", title(p))}
                                                    on:click=move |ev| { ev.stop_propagation(); move_to(id, p); }>
                                                    <Icon name="chevron-left"/>
                                                </button>
                                            })}
                                            {next.map(|n| view! {
                                                <button class="icon-btn sm" title={format!("Move to {}", title(n))}
                                                    on:click=move |ev| { ev.stop_propagation(); move_to(id, n); }>
                                                    <Icon name="chevron-right"/>
                                                </button>
                                            })}
                                        </div>
                                    </article>
                                }
                            }).collect_view().into_any()
                            }}
                            {move || {
                                let n = count();
                                (n > CARDS && full.with(|f| !f.contains(&stage))).then(|| view! {
                                    <button class="btn ghost sm" on:click=move |_| full.update(|f| f.push(stage))>{format!("Show all {n}")}</button>
                                })
                            }}
                        </div>
                    </section>
                }
            })
            .collect_view()
    };

    let title = match kind {
        EntityKind::Opportunity => "Opportunities",
        EntityKind::Case => "Cases",
        EntityKind::Candidate => "Hiring pipeline",
        _ => "Task board",
    };
    let subtitle = match kind {
        EntityKind::Opportunity => "Your sales pipeline. Drag deals between stages; red cards are past their close date.",
        EntityKind::Case => "Customer service requests. Red cards have missed their deadline.",
        EntityKind::Candidate => "Drag candidates through your hiring stages. Dropping on Hired creates an employee.",
        _ => "Plan and track work across projects.",
    };

    view! {
        <div class="page">
            <PageHeader title=title icon=m.icon subtitle=subtitle>
                {filter_view}
                <div class="segmented">
                    <button title="Board" class=move || if list_view.get() { "" } else { "active" } aria-pressed=move || (!list_view.get()).to_string() on:click=move |_| list_view.set(false)>
                        <Icon name="kanban"/><span class="hide-sm">"Board"</span>
                    </button>
                    <button title="List" class=move || if list_view.get() { "active" } else { "" } aria-pressed=move || list_view.get().to_string() on:click=move |_| list_view.set(true)>
                        <Icon name="list"/><span class="hide-sm">"List"</span>
                    </button>
                </div>
                {(m.creatable && st.can_edit(kind)).then(|| view! {
                    <button class="btn primary" on:click=new_click><Icon name="plus"/><span>"New " {m.singular.to_lowercase()}</span></button>
                })}
            </PageHeader>
            {move || if list_view.get() {
                let only = Signal::derive(move || filter_kind.zip(filter.get()).map(|((_, key, _), id)| (key, id)));
                view! { <EntityPage kind=kind hide_header=true only=only/> }.into_any()
            } else {
                view! { <div class="board">{columns.clone()}</div> }.into_any()
            }}
            <RecordDrawer kind=kind open=open/>
        </div>
    }
}
