//! CRM pages: the personal activity agenda and the sales forecast.

use jerp_core::money::SumExact;
use jerp_core::{util::add_days, Activity, ActivityStatus, Command, Database, EntityKind, ForecastRow, Id};
use leptos::prelude::*;
use serde_json::json;

use crate::api;
use crate::components::{Kpi, PageHeader};
use crate::entity::{activity_icon, EntityPage};
use crate::charts::forecast;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, Page};

// ───────────────────────────── activities ─────────────────────────────

#[derive(Clone, PartialEq)]
struct AgendaItem {
    id: Id,
    icon: &'static str,
    subject: String,
    when: String,
    related: String,
}

/// Open activities split into (overdue, today, next 7 days).
type Agenda = (Vec<AgendaItem>, Vec<AgendaItem>, Vec<AgendaItem>);

/// The record an activity belongs to, for display.
fn related_label(d: &Database, a: &Activity) -> String {
    let pick = [
        (EntityKind::Opportunity, a.opportunity_id),
        (EntityKind::Case, a.case_id),
        (EntityKind::Lead, a.lead_id),
        (EntityKind::Contact, a.contact_id),
        (EntityKind::Customer, a.customer_id),
    ];
    pick.iter()
        .find_map(|(k, id)| id.map(|i| d.title_of(*k, i)))
        .unwrap_or_default()
}

#[component]
pub fn ActivitiesPage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let week = add_days(&today, 7);
    let mine_only = RwSignal::new(true);

    let t = today.clone();
    let agenda = Memo::new(move |_| {
        let me = st.my_id();
        let only = mine_only.get();
        st.db.with(|d| {
            let mut open: Vec<&Activity> = d
                .activities
                .iter()
                .filter(|a| a.status == ActivityStatus::Open && (!only || a.owner_id == me))
                .collect();
            open.sort_by(|a, b| (a.date.as_str(), a.time.as_str()).cmp(&(b.date.as_str(), b.time.as_str())));
            let (mut overdue, mut due_today, mut upcoming) = (Vec::new(), Vec::new(), Vec::new());
            for a in open {
                let item = AgendaItem {
                    id: a.id,
                    icon: activity_icon(a.kind),
                    subject: a.subject.clone(),
                    when: if a.time.is_empty() { fmt::date(&a.date) } else { format!("{} {}", fmt::date(&a.date), a.time) },
                    related: related_label(d, a),
                };
                if a.date.as_str() < t.as_str() {
                    overdue.push(item);
                } else if a.date == t {
                    due_today.push(item);
                } else if a.date.as_str() <= week.as_str() {
                    upcoming.push(item);
                }
            }
            (overdue, due_today, upcoming)
        })
    });

    let column = move |title: &'static str, tone: &'static str, empty: &'static str, pick: fn(&Agenda) -> &Vec<AgendaItem>| {
        view! {
            <div class={format!("card agenda {tone}")}>
                <div class="card-head">
                    <h3>{title}</h3>
                    <span class="col-count">{move || agenda.with(|g| pick(g).len().to_string())}</span>
                </div>
                <div class="list">
                    {move || {
                        let items = agenda.with(|g| pick(g).clone());
                        if items.is_empty() {
                            return view! { <p class="muted small">{empty}</p> }.into_any();
                        }
                        items
                            .into_iter()
                            .map(|it| {
                                let id = it.id;
                                let done = move |ev: leptos::ev::MouseEvent| {
                                    ev.stop_propagation();
                                    st.run(Command::SetStage { kind: EntityKind::Activity, id, stage: "Done".into() }, |_| ());
                                };
                                view! {
                                    <div class="tl-item">
                                        <button class="tl-check" title="Mark as done" on:click=done></button>
                                        <span class="tl-icon"><Icon name=it.icon/></span>
                                        <button class="tl-body" on:click=move |_| st.open(EntityKind::Activity, id)>
                                            <strong>{it.subject}</strong>
                                            <span class="muted small">{it.when} {(!it.related.is_empty()).then(|| format!(" · {}", it.related))}</span>
                                        </button>
                                    </div>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </div>
            </div>
        }
    };

    let quick = move |label: &'static str, icon: &'static str, kind: &'static str, status: &'static str| {
        view! {
            <button class="btn ghost" aria-label=label on:click=move |_| st.open_new(EntityKind::Activity, json!({"kind": kind, "status": status}))>
                <Icon name=icon/><span class="hide-sm">{label}</span>
            </button>
        }
    };

    view! {
        <div class="page">
            <PageHeader title="Activities" icon="activity" subtitle="Your calls, e-mails, meetings and to-dos. Tick them off as you go.">
                <div class="segmented">
                    <button title="Mine" class=move || if mine_only.get() { "active" } else { "" } on:click=move |_| mine_only.set(true)>
                        <Icon name="user"/><span class="hide-sm">"Mine"</span>
                    </button>
                    <button title="Everyone" class=move || if mine_only.get() { "" } else { "active" } on:click=move |_| mine_only.set(false)>
                        <Icon name="users"/><span class="hide-sm">"Everyone"</span>
                    </button>
                </div>
                {quick("Log a call", "phone", "Call", "Done")}
                {quick("Schedule meeting", "video", "Meeting", "Open")}
                <button class="btn primary" on:click=move |_| st.open_new(EntityKind::Activity, json!({"kind": "Todo"}))>
                    <Icon name="plus"/><span>"New to-do"</span>
                </button>
            </PageHeader>
            <div class="grid-3 agenda-grid">
                {column("Overdue", "late", "Nothing overdue. Nice!", |g| &g.0)}
                {column("Today", "today", "Nothing planned for today.", |g| &g.1)}
                {column("Next 7 days", "soon", "Nothing planned this week.", |g| &g.2)}
            </div>
            <h3 class="section-title">"All activities"</h3>
            <EntityPage kind=EntityKind::Activity hide_header=true/>
        </div>
    }
}

// ───────────────────────────── forecast ─────────────────────────────

#[component]
pub fn ForecastPage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let months = RwSignal::new(6i32);
    let (t1, t2, t3) = (today.clone(), today.clone(), today.clone());
    let stats = Memo::new(move |_| st.db.with(|d| d.crm_stats(&t1)));
    let rows = Memo::new(move |_| {
        let m = months.get();
        st.db.with(|d| d.forecast(&t2, m))
    });
    let owners = Memo::new(move |_| st.db.with(|d| d.sales_by_owner(&t3)));
    let sources = Memo::new(move |_| st.db.with(|d| d.leads_by_source()));
    // Stages the company does not use are left out while no deal is in them.
    let stages = Memo::new(move |_| {
        st.db.with(|d| d.pipeline_by_stage().into_iter().filter(|r| r.2 > 0 || jerp_core::OppStage::parse(&r.0).is_none_or(|s| d.stage_used(s))).collect::<Vec<_>>())
    });
    let categories = Memo::new(move |_| {
        st.db.with(|d| {
            let name = |s: jerp_core::OppStage| d.stage_label(s).to_lowercase();
            format!(
                "Commit = {}, best case = {}, pipeline = earlier stages. Open deals past their close date count in the current month.",
                name(jerp_core::OppStage::Negotiation),
                name(jerp_core::OppStage::Proposal)
            )
        })
    });
    let cur = move || st.currency();
    let year = today.get(..4).unwrap_or("2026").to_string();
    let quotas = Memo::new(move |_| st.db.with(|d| d.quota_rows(&year)));
    let quota_rows = move || {
        let rows = quotas.get();
        if rows.is_empty() {
            return view! { <p class="muted pad">"No quotas for this year. Add them under Sales & CRM → Sales quotas."</p> }.into_any();
        }
        let c = cur();
        rows.into_iter()
            .map(|r| {
                let qid = r.quota_id;
                let tone = if r.pct >= 100.0 { "s-closedwon" } else if r.pct >= 60.0 { "s-negotiation" } else { "s-proposal" };
                view! {
                    <button class="stage-bar link" on:click=move |_| st.open(jerp_core::EntityKind::Quota, qid)>
                        <div class="stage-label">
                            <span>{format!("{} · {}", r.user, r.period)}</span>
                            <span class="muted">{format!("{} of {} · {:.0}%", fmt::compact(r.won, &c), fmt::compact(r.target, &c), r.pct)}</span>
                        </div>
                        <div class="bar-track"><span class={format!("bar-fill {tone}")} style={format!("width:{:.1}%", r.pct.clamp(2.0, 100.0))}></span></div>
                    </button>
                }
            })
            .collect_view()
            .into_any()
    };

    let kpis = move || {
        let k = stats.get();
        let c = cur();
        view! {
            <Kpi label="Open pipeline" value=fmt::compact(k.open_pipeline, &c) icon="trending-up" tone="violet"
                sub=format!("{} · weighted {}", fmt::count(k.open_opportunities, "deal", "deals"), fmt::compact(k.weighted_pipeline, &c))/>
            <Kpi label="Won this year" value=fmt::compact(k.won_ytd, &c) icon="check" tone="teal"
                sub=format!("{} · average {}", fmt::count(k.won_count_ytd, "deal", "deals"), fmt::compact(k.avg_deal, &c))/>
            <Kpi label="Win rate" value=format!("{}%", fmt::num(k.win_rate)) icon="target" tone="blue"
                sub=format!("{} won · {} lost", k.won_count_ytd, k.lost_count_ytd)/>
            <Kpi label="Open leads" value=k.open_leads.to_string() icon="user-plus" tone="amber"
                sub=format!("{}% converted", fmt::num(k.lead_conversion))/>
            <Kpi label="Open cases" value=k.open_cases.to_string() icon="headset" tone="rose"
                sub=format!("{} overdue · {} urgent", k.overdue_cases, k.urgent_cases)/>
            <Kpi label="Service level met" value=format!("{}%", fmt::num(k.sla_met)) icon="shield" tone="teal"
                sub=format!("{} to resolve on average", fmt::days(k.avg_resolution_days))/>
        }
    };

    let table = move || {
        let rs = rows.get();
        let c = cur();
        let sum = |f: fn(&ForecastRow) -> f64| rs.iter().map(f).sum_exact();
        let total = (sum(|r| r.closed), sum(|r| r.commit), sum(|r| r.best_case), sum(|r| r.pipeline), sum(|r| r.weighted));
        let body = rs
            .iter()
            .map(|r| {
                view! {
                    <tr>
                        <td>{fmt::period(&r.period)}</td>
                        <td class="num">{fmt::money(r.closed, &c)}</td>
                        <td class="num">{fmt::money(r.commit, &c)}</td>
                        <td class="num">{fmt::money(r.best_case, &c)}</td>
                        <td class="num">{fmt::money(r.pipeline, &c)}</td>
                        <td class="num">{fmt::money(r.weighted, &c)}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <table class="table">
                <thead><tr><th>"Month"</th><th class="num">"Closed"</th><th class="num">"Commit"</th><th class="num">"Best case"</th><th class="num">"Pipeline"</th><th class="num">"Weighted"</th></tr></thead>
                <tbody>
                    {body}
                    <tr class="total-row">
                        <td>"Total"</td>
                        <td class="num">{fmt::money(total.0, &c)}</td>
                        <td class="num">{fmt::money(total.1, &c)}</td>
                        <td class="num">{fmt::money(total.2, &c)}</td>
                        <td class="num">{fmt::money(total.3, &c)}</td>
                        <td class="num">{fmt::money(total.4, &c)}</td>
                    </tr>
                </tbody>
            </table>
        }
    };

    let owner_table = move || {
        let c = cur();
        owners
            .get()
            .into_iter()
            .map(|o| {
                view! {
                    <tr>
                        <td>{o.owner}</td>
                        <td class="num">{o.open_deals.to_string()}</td>
                        <td class="num">{fmt::money(o.open, &c)}</td>
                        <td class="num">{fmt::money(o.weighted, &c)}</td>
                        <td class="num">{fmt::money(o.won_ytd, &c)}</td>
                        <td class="num">{format!("{}%", fmt::num(o.win_rate))}</td>
                    </tr>
                }
            })
            .collect_view()
    };

    let funnel = move || {
        let rs: Vec<(String, f64, usize)> = stages.get().into_iter().filter(|r| r.0 != "ClosedLost").collect();
        let max = rs.iter().map(|r| r.1).fold(1.0_f64, f64::max);
        let c = cur();
        rs.into_iter()
            .map(|(stage, value, n)| {
                let pct = value / max * 100.0;
                // The company's names of the pipeline stages.
                let label = st.db.with_untracked(|d| d.stage_name(&stage));
                view! {
                    <div class="stage-bar">
                        <div class="stage-label"><span>{label}</span><span class="muted">{format!("{n} · {}", fmt::compact(value, &c))}</span></div>
                        <div class="bar-track"><span class={format!("bar-fill s-{}", stage.to_lowercase())} style={format!("width:{pct:.1}%")}></span></div>
                    </div>
                }
            })
            .collect_view()
    };

    let source_rows = move || {
        sources
            .get()
            .into_iter()
            .map(|(src, n, conv)| {
                let rate = if n > 0 { conv as f64 * 100.0 / n as f64 } else { 0.0 };
                view! {
                    <div class="stage-bar">
                        <div class="stage-label"><span>{fmt::humanize(&src)}</span><span class="muted">{format!("{} · {conv} converted", fmt::count(n, "lead", "leads"))}</span></div>
                        <div class="bar-track"><span class="bar-fill" style={format!("width:{:.1}%", rate.max(3.0))}></span></div>
                    </div>
                }
            })
            .collect_view()
    };

    let month_btn = move |m: i32| {
        view! {
            <button class=move || if months.get() == m { "active" } else { "" } on:click=move |_| months.set(m)>
                {format!("{m} months")}
            </button>
        }
    };

    view! {
        <div class="page">
            <PageHeader title="Sales forecast" icon="chart" subtitle="Pipeline, forecast and service figures, live from your CRM.">
                <div class="segmented">{month_btn(3)}{month_btn(6)}{month_btn(12)}</div>
                <button class="btn primary" on:click=move |_| st.go(Page::Opportunities)>
                    <Icon name="trending-up"/><span>"Open pipeline"</span>
                </button>
            </PageHeader>
            <div class="kpi-grid">{kpis}</div>
            <div class="grid-2-1">
                <div class="card">
                    <div class="card-head">
                        <h3>"Forecast by close month"</h3>
                        <div class="legend">
                            <span class="dot fc-closed"></span>"Closed"
                            <span class="dot fc-commit"></span>"Commit"
                            <span class="dot fc-best"></span>"Best case"
                            <span class="dot fc-pipe"></span>"Pipeline"
                            <span class="dot fc-weighted"></span>"Weighted"
                        </div>
                    </div>
                    <div class="chart" inner_html=move || forecast(&rows.get(), &cur())></div>
                    <p class="muted small">{move || categories.get()}</p>
                </div>
                <div class="card">
                    <div class="card-head"><h3>"Pipeline by stage"</h3></div>
                    <div class="stage-bars">{funnel}</div>
                </div>
            </div>
            <div class="card table-card">
                <div class="card-head"><h3>"Forecast table"</h3></div>
                <div class="table-wrap">{table}</div>
            </div>
            <div class="grid-2-1">
                <div class="card table-card">
                    <div class="card-head"><h3>"By owner"</h3></div>
                    <div class="table-wrap">
                        <table class="table">
                            <thead><tr><th>"Owner"</th><th class="num">"Open deals"</th><th class="num">"Open"</th><th class="num">"Weighted"</th><th class="num">"Won (year)"</th><th class="num">"Win rate"</th></tr></thead>
                            <tbody>{owner_table}</tbody>
                        </table>
                    </div>
                </div>
                <div class="card">
                    <div class="card-head"><h3>"Lead sources"</h3></div>
                    <div class="stage-bars">{source_rows}</div>
                </div>
            </div>
            <div class="card">
                <div class="card-head"><h3>"Quota attainment"</h3><span class="muted small">"Closed-won amount against each salesperson's target"</span></div>
                <div class="stage-bars pad">{quota_rows}</div>
            </div>
        </div>
    }
}
