use jerp_core::money::SumExact;
use jerp_core::{EntityKind, Id, InterviewStatus, Module};
use leptos::prelude::*;
use serde_json::json;

use crate::api;
use crate::charts;
use crate::components::{Avatar, Kpi};
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, AppState, Modal, Page};

fn greeting() -> &'static str {
    let h = js_sys::Date::new_0().get_hours();
    match h {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

#[component]
pub fn Dashboard() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let t1 = today.clone();
    let t2 = today.clone();
    let kpis = Memo::new(move |_| st.db.with(|d| d.kpis(&t1)));
    let t3 = today.clone();
    let crm = Memo::new(move |_| st.db.with(|d| d.crm_stats(&t3)));
    let series = Memo::new(move |_| st.db.with(|d| d.monthly_series(6, &t2)));
    let first_name = move || {
        st.user.with(|u| u.as_ref().map(|u| u.full_name.split_whitespace().next().unwrap_or(&u.username).to_string()))
            .unwrap_or_default()
    };
    let fin = move || st.can(Module::Finance);
    let people = move || st.can(Module::Hr) || st.can(Module::Recruiting);
    let cur = move || st.currency();

    let quick = move || {
        [
            ("Log activity", "activity", EntityKind::Activity),
            ("New lead", "target", EntityKind::Lead),
            ("New quote", "cart", EntityKind::SalesOrder),
            ("New case", "headset", EntityKind::Case),
            ("New invoice", "receipt", EntityKind::Invoice),
            ("New purchase", "clipboard", EntityKind::PurchaseOrder),
            ("Add employee", "user-plus", EntityKind::Employee),
            ("Post a job", "briefcase", EntityKind::Job),
            ("Log time", "clock", EntityKind::TimeEntry),
        ]
            .into_iter()
            .filter(|(_, _, kind)| st.can_edit(*kind))
            .map(|(label, icon, kind)| {
                view! {
                    <button class="btn ghost" on:click=move |_| st.open_new(kind, json!({}))>
                        <Icon name=icon/><span>{label}</span>
                    </button>
                }
            })
            .collect_view()
    };

    let date_line = fmt::date(&today);

    view! {
        <div class="page dashboard">
            <div class="hero">
                <div>
                    <p class="eyebrow">{date_line}</p>
                    <h1>{greeting()} ", " {first_name} " 👋"</h1>
                    <p class="muted">{move || st.db.with(|d| format!("Here is what's happening at {} today.", d.settings.company_name))}</p>
                </div>
                <div class="quick">{quick}</div>
            </div>

            <div class="kpi-grid">
                {move || {
                    let k = kpis.get();
                    let c = cur();
                    let mut cards = Vec::new();
                    if fin() {
                        let delta = if k.revenue_prev_month > 0.0 {
                            // The same days of last month, short enough for the card: "vs 1–18 Nov".
                            let same_day = fmt::date(&jerp_core::util::add_months(&api::today(), -1));
                            let mut part = same_day.split(' ');
                            let (day, month) = (part.next().unwrap_or_default(), part.next().unwrap_or_default());
                            let days = if day == "1" { format!("1 {month}") } else { format!("1–{day} {month}") };
                            format!("{:+.0}% vs {days}", (k.revenue_month / k.revenue_prev_month - 1.0) * 100.0)
                        } else {
                            "this month".to_string()
                        };
                        cards.push(view! { <Kpi label="Revenue (month)" value=fmt::compact(k.revenue_month, &c) icon="trending-up" tone="violet" sub=delta/> }.into_any());
                        cards.push(view! { <Kpi label="Profit (year to date)" value=fmt::compact(k.profit_ytd, &c) icon="chart" tone="teal" sub=format!("Revenue {}", fmt::compact(k.revenue_ytd, &c))/> }.into_any());
                        cards.push(view! { <Kpi label="Cash in bank" value=fmt::compact(k.cash, &c) icon="wallet" tone="blue"/> }.into_any());
                        cards.push(view! { <Kpi label="Receivables" value=fmt::compact(k.receivables, &c) icon="receipt" tone="amber" sub=format!("{} overdue", fmt::compact(k.overdue_receivables, &c))/> }.into_any());
                        cards.push(view! { <Kpi label="Payables" value=fmt::compact(k.payables, &c) icon="file" tone="rose"/> }.into_any());
                    }
                    if st.can(Module::Inventory) {
                        cards.push(view! { <Kpi label="Inventory value" value=fmt::compact(k.inventory_value, &c) icon="box" tone="teal" sub=format!("{} low on stock", fmt::count(k.low_stock, "item", "items"))/> }.into_any());
                    }
                    let cs = crm.get();
                    if st.can(Module::Sales) {
                        cards.push(view! { <Kpi label="Weighted pipeline" value=fmt::compact(k.pipeline_value, &c) icon="trending-up" tone="violet" sub=format!("{} · {}", fmt::count(cs.open_opportunities, "open deal", "open deals"), fmt::count(k.open_sales_orders, "open order", "open orders"))/> }.into_any());
                        cards.push(view! { <Kpi label="Won this year" value=fmt::compact(cs.won_ytd, &c) icon="target" tone="teal" sub=format!("win rate {}%", fmt::num(cs.win_rate))/> }.into_any());
                    }
                    if st.can(Module::Service) {
                        cards.push(view! { <Kpi label="Open cases" value=cs.open_cases.to_string() icon="headset" tone="rose" sub=format!("{} overdue · {} urgent", cs.overdue_cases, cs.urgent_cases)/> }.into_any());
                    }
                    cards.push(view! { <Kpi label="Activities due today" value=cs.activities_today.to_string() icon="activity" tone="blue" sub=format!("{} overdue", cs.activities_overdue)/> }.into_any());
                    if people() {
                        cards.push(view! { <Kpi label="Headcount" value=k.headcount.to_string() icon="users" tone="blue" sub=fmt::count(k.open_positions as usize, "open position", "open positions")/> }.into_any());
                        cards.push(view! { <Kpi label="Active candidates" value=k.active_candidates.to_string() icon="user-plus" tone="amber" sub=format!("{} pending", fmt::count(k.pending_approvals, "approval", "approvals"))/> }.into_any());
                    }
                    if st.can(Module::Projects) {
                        cards.push(view! { <Kpi label="Active projects" value=k.active_projects.to_string() icon="folder" tone="rose" sub=fmt::count(k.open_tasks, "open task", "open tasks")/> }.into_any());
                    }
                    cards
                }}
            </div>

            <div class="grid-2-1">
                {move || fin().then(|| view! {
                    <div class="card">
                        <div class="card-head">
                            <h3>"Income vs expenses"</h3>
                            <div class="legend"><span class="dot a"></span>"Income"<span class="dot b"></span>"Expenses"</div>
                        </div>
                        <div class="chart" inner_html=move || charts::bars(&series.get(), &cur())></div>
                    </div>
                })}
                {move || st.can(Module::Sales).then(|| view! { <PipelineCard/> })}
            </div>

            <div class="grid-3">
                <crate::pages::my_day::MyDayCard/>
                <AttentionCard/>
                {move || st.can(Module::Recruiting).then(|| view! { <InterviewsCard/> })}
                {move || (!st.can(Module::Recruiting) && has_own_interviews(st)).then(|| view! { <MyInterviewsCard/> })}
                {move || people().then(|| view! { <HeadcountCard/> })}
            </div>
        </div>
    }
}

#[component]
fn PipelineCard() -> impl IntoView {
    let st = use_app();
    let data = Memo::new(move |_| {
        // Stages the company does not use are left out while no deal is in them.
        st.db.with(|d| {
            d.pipeline_by_stage()
                .into_iter()
                .filter(|r| r.0 != "ClosedLost" && (r.2 > 0 || jerp_core::OppStage::parse(&r.0).is_none_or(|s| d.stage_used(s))))
                .collect::<Vec<_>>()
        })
    });
    view! {
        <div class="card">
            <div class="card-head">
                <h3>"Sales pipeline"</h3>
                <button class="link-btn" on:click=move |_| st.go(Page::Opportunities)>"Open pipeline →"</button>
            </div>
            <div class="stage-bars">
                {move || {
                    let rows = data.get();
                    let max = rows.iter().map(|r| r.1).fold(1.0_f64, f64::max);
                    let c = st.currency();
                    rows.into_iter()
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
                }}
            </div>
        </div>
    }
}

#[component]
fn AttentionCard() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let items = Memo::new(move |_| {
        st.db.with(|d| {
            let mut v: Vec<(String, String, String, EntityKind, u64)> = Vec::new();
            let c = d.settings.currency.as_str();
            for i in d.invoices.iter().filter(|i| i.open_amount() > 0.0 && i.due_date.as_str() < today.as_str()).take(4) {
                let who = i.customer_id.map(|x| d.title_of(EntityKind::Customer, x)).unwrap_or_default();
                v.push(("alert".into(), format!("{} overdue · {}", i.number, who), fmt::money(i.open_amount(), c), EntityKind::Invoice, i.id));
            }
            for r in d.stock_levels().into_iter().filter(|r| r.low()).take(4) {
                v.push(("box".into(), format!("Low stock: {}", r.name), format!("{} left", fmt::num(r.total)), EntityKind::Product, r.product_id));
            }
            let me = st.my_id();
            for a in d
                .activities
                .iter()
                .filter(|a| a.status == jerp_core::ActivityStatus::Open && a.owner_id == me && !a.date.is_empty() && a.date.as_str() < today.as_str())
                .take(3)
            {
                v.push(("activity".into(), format!("Overdue: {}", a.subject), fmt::date(&a.date), EntityKind::Activity, a.id));
            }
            if st.can(Module::Service) {
                for c in d.cases.iter().filter(|c| c.is_open() && !c.due_date.is_empty() && c.due_date.as_str() < today.as_str()).take(3) {
                    let who = c.customer_id.map(|x| d.title_of(EntityKind::Customer, x)).unwrap_or_default();
                    v.push(("headset".into(), format!("Case {} overdue · {who}", c.number), fmt::humanize(c.priority.as_str()), EntityKind::Case, c.id));
                }
            }
            let may = |kind, id| st.user.with(|u| u.as_ref().is_some_and(|u| d.may_approve(u, kind, id)));
            for l in d.leave_requests.iter().filter(|l| l.status == jerp_core::Approval::Pending && may(EntityKind::LeaveRequest, l.id)).take(3) {
                let who = l.employee_id.map(|x| d.title_of(EntityKind::Employee, x)).unwrap_or_default();
                v.push(("calendar".into(), format!("Time off request · {who}"), fmt::days(l.days), EntityKind::LeaveRequest, l.id));
            }
            for e in d.expense_claims.iter().filter(|e| e.status == jerp_core::Approval::Pending && may(EntityKind::ExpenseClaim, e.id)).take(3) {
                let who = e.employee_id.map(|x| d.title_of(EntityKind::Employee, x)).unwrap_or_default();
                v.push(("coins".into(), format!("Expense claim · {who}"), fmt::money(e.amount, c), EntityKind::ExpenseClaim, e.id));
            }
            for r in d.requisitions.iter().filter(|r| r.status == jerp_core::ReqStatus::Submitted && may(EntityKind::Requisition, r.id)).take(3) {
                v.push(("inbox".into(), format!("Purchase request {} to approve", r.number), fmt::money(jerp_core::totals(&r.lines).2, c), EntityKind::Requisition, r.id));
            }
            if st.can_approve(EntityKind::Offer) {
                for o in d.offers.iter().filter(|o| o.status == jerp_core::OfferStatus::PendingApproval && may(EntityKind::Offer, o.id)).take(3) {
                    let who = o.candidate_id.map(|x| d.title_of(EntityKind::Candidate, x)).unwrap_or_default();
                    v.push(("send".into(), format!("Job offer to approve · {who}"), fmt::money(o.salary, c), EntityKind::Offer, o.id));
                }
            }
            if st.can(Module::Recruiting) {
                for o in d.offers.iter().filter(|o| o.status == jerp_core::OfferStatus::Sent && !o.expires_on.is_empty() && o.expires_on.as_str() < today.as_str()).take(3) {
                    let who = o.candidate_id.map(|x| d.title_of(EntityKind::Candidate, x)).unwrap_or_default();
                    v.push(("send".into(), format!("Offer expired without answer · {who}"), fmt::date(&o.expires_on), EntityKind::Offer, o.id));
                }
            }
            // Certificates and sick notes: HR and managers for their people, everybody for themselves.
            let my_employee = st.user.with(|u| u.as_ref().and_then(|u| u.employee_id));
            let sees_people = st.user.with(|u| u.as_ref().is_some_and(|u| u.role.manages_people()));
            let concerns = |e: Option<Id>| sees_people || (e.is_some() && e == my_employee);
            for a in d.certificate_alerts(&today).into_iter().filter(|a| concerns(Some(a.employee_id))).take(4) {
                let who = d.title_of(EntityKind::Employee, a.employee_id);
                let (text, meta) = if a.missing {
                    (format!("Certificate missing: {} · {who}", a.title), "Required for the job".to_string())
                } else if a.expired {
                    (format!("Certificate expired: {} · {who}", a.title), fmt::date(&a.valid_until))
                } else {
                    (format!("Certificate runs out: {} · {who}", a.title), fmt::date(&a.valid_until))
                };
                let (kind, id) = match a.training_id {
                    Some(t) => (EntityKind::Training, t),
                    None => (EntityKind::Employee, a.employee_id),
                };
                v.push(("badge-check".into(), text, meta, kind, id));
            }
            for l in d.leave_requests.iter().filter(|l| concerns(l.employee_id) && d.sick_note_missing(l)).take(3) {
                let who = l.employee_id.map(|x| d.title_of(EntityKind::Employee, x)).unwrap_or_default();
                v.push(("file".into(), format!("Sick note missing · {who}"), fmt::date(&l.start_date), EntityKind::LeaveRequest, l.id));
            }
            let unmatched: Vec<&jerp_core::BankTransaction> =
                d.bank_transactions.iter().filter(|b| b.status == jerp_core::BankStatus::Unmatched).collect();
            if let Some(first) = unmatched.first() {
                let total: f64 = unmatched.iter().map(|b| b.amount).sum_exact();
                v.push(("landmark".into(), format!("{} to reconcile", fmt::count(unmatched.len(), "bank line", "bank lines")), fmt::money(total, c), EntityKind::BankTransaction, first.id));
            }
            let soon = jerp_core::util::add_days(&today, 30);
            for k in d
                .contracts
                .iter()
                .filter(|k| k.status == jerp_core::ContractStatus::Active && !k.auto_renew && !k.end_date.is_empty() && k.end_date.as_str() <= soon.as_str())
                .take(3)
            {
                v.push(("file-text".into(), format!("Contract {} ends", k.number), fmt::date(&k.end_date), EntityKind::Contract, k.id));
            }
            for m in d
                .maintenance_orders
                .iter()
                .filter(|m| m.status == jerp_core::WoStatus::Planned && !m.planned_date.is_empty() && m.planned_date.as_str() < today.as_str())
                .take(3)
            {
                let eq = m.equipment_id.map(|x| d.title_of(EntityKind::Equipment, x)).unwrap_or_default();
                v.push(("tool".into(), format!("Maintenance overdue · {eq}"), fmt::date(&m.planned_date), EntityKind::MaintenanceOrder, m.id));
            }
            v
        })
    });
    view! {
        <div class="card">
            <div class="card-head"><h3>"Needs attention"</h3></div>
            <div class="list">
                {move || {
                    let list: Vec<_> = items.get().into_iter().filter(|x| st.can(x.3.module())).collect();
                    if list.is_empty() {
                        view! { <p class="muted pad">"All caught up — nothing needs your attention. 🎉"</p> }.into_any()
                    } else {
                        list.into_iter()
                            .map(|(icon, text, meta, kind, id)| {
                                view! {
                                    <button class="list-item" on:click=move |_| st.open(kind, id)>
                                        <span class="li-icon"><Icon name=icon/></span>
                                        <span class="li-text">{text}</span>
                                        <span class="li-meta">{meta}</span>
                                    </button>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }
                }}
            </div>
        </div>
    }
}

/// The interviews of the signed-in user (as interviewer), waiting for feedback.
fn own_interviews(st: AppState) -> Vec<(String, String, String, u64)> {
    let me = st.user.with(|u| u.as_ref().and_then(|u| u.employee_id));
    let Some(me) = me else { return Vec::new() };
    st.db.with(|d| {
        let mut v: Vec<_> = d
            .interviews
            .iter()
            .filter(|i| i.interviewer_id == Some(me) && i.status == InterviewStatus::Scheduled)
            .map(|i| {
                let who = i.candidate_id.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default();
                (i.date.clone(), i.time.clone(), who, i.id)
            })
            .collect();
        v.sort();
        v
    })
}

fn has_own_interviews(st: AppState) -> bool {
    !own_interviews(st).is_empty()
}

/// For interviewers without access to recruiting: their interviews, and
/// feedback straight from the dashboard.
#[component]
fn MyInterviewsCard() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    view! {
        <div class="card">
            <div class="card-head"><h3>"My interviews"</h3></div>
            <div class="list">
                {move || {
                    own_interviews(st)
                        .into_iter()
                        .map(|(date, time, who, id)| {
                            let due = date.as_str() <= today.as_str();
                            let open = move |_| st.modal.set(Some(Modal::Feedback { interview_id: id, base: api::rev(), refresh: None }));
                            view! {
                                <button class="list-item" on:click=open>
                                    <Avatar name=who.clone() small=true/>
                                    <span class="li-text">{who}<small class="muted">{if due { "Record your feedback" } else { "Upcoming" }}</small></span>
                                    <span class="li-meta">{format!("{} {}", fmt::date(&date), time)}</span>
                                </button>
                            }
                        })
                        .collect_view()
                }}
            </div>
        </div>
    }
}

#[component]
fn InterviewsCard() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let list = Memo::new(move |_| {
        st.db.with(|d| {
            let mut v: Vec<_> = d
                .interviews
                .iter()
                .filter(|i| i.status == InterviewStatus::Scheduled && i.date.as_str() >= today.as_str())
                .map(|i| {
                    let cand = i.candidate_id.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default();
                    let job = i
                        .candidate_id
                        .and_then(|c| d.get::<jerp_core::Candidate>(c))
                        .and_then(|c| c.job_id)
                        .map(|j| d.title_of(EntityKind::Job, j))
                        .unwrap_or_default();
                    (i.date.clone(), i.time.clone(), cand, job, i.id)
                })
                .collect();
            v.sort();
            v.truncate(5);
            v
        })
    });
    view! {
        <div class="card">
            <div class="card-head">
                <h3>"Upcoming interviews"</h3>
                <button class="link-btn" on:click=move |_| st.go(Page::Pipeline)>"Pipeline →"</button>
            </div>
            <div class="list">
                {move || {
                    let l = list.get();
                    if l.is_empty() {
                        view! { <p class="muted pad">"No interviews scheduled."</p> }.into_any()
                    } else {
                        l.into_iter()
                            .map(|(date, time, cand, job, id)| {
                                view! {
                                    <button class="list-item" on:click=move |_| st.open(EntityKind::Interview, id)>
                                        <Avatar name=cand.clone() small=true/>
                                        <span class="li-text">{cand}<small class="muted">{job}</small></span>
                                        <span class="li-meta">{format!("{} {}", fmt::date(&date), time)}</span>
                                    </button>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }
                }}
            </div>
        </div>
    }
}

#[component]
fn HeadcountCard() -> impl IntoView {
    let st = use_app();
    let data = Memo::new(move |_| st.db.with(|d| d.headcount_by_department()));
    view! {
        <div class="card">
            <div class="card-head">
                <h3>"Team"</h3>
                <button class="link-btn" on:click=move |_| st.go(Page::Employees)>"Employees →"</button>
            </div>
            {move || {
                let rows = data.get();
                let total: usize = rows.iter().map(|r| r.1).sum();
                let svg = charts::donut(
                    &rows.iter().map(|(n, c)| (n.clone(), *c as f64)).collect::<Vec<_>>(),
                    &total.to_string(),
                    "people",
                );
                let legend = rows
                    .into_iter()
                    .enumerate()
                    .map(|(i, (n, c))| {
                        let color = charts::PALETTE[i % charts::PALETTE.len()];
                        view! { <div class="legend-row"><span class="dot" style={format!("background:{color}")}></span><span>{n}</span><strong>{c}</strong></div> }
                    })
                    .collect_view();
                view! {
                    <div class="donut-wrap">
                        <div class="donut" inner_html=svg></div>
                        <div class="donut-legend">{legend}</div>
                    </div>
                }
            }}
        </div>
    }
}
