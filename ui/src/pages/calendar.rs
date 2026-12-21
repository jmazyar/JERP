//! Company calendar: one month grid with everything that has a date.

use jerp_core::util::{add_days, add_months, days_between, period_end};
use jerp_core::{
    ActivityStatus, Approval, ContractStatus, Database, EntityKind, Id, InterviewStatus, Module, TaskStatus, WoStatus,
};
use leptos::prelude::*;

use crate::api;
use crate::components::PageHeader;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, Page};

#[derive(Clone, PartialEq)]
struct Event {
    date: String,
    time: String,
    title: String,
    /// CSS tone: blue, teal, violet, green, amber, rose, gray.
    tone: &'static str,
    kind: EntityKind,
    id: Id,
    mine: bool,
}

/// What the calendar can show. Each layer belongs to one module, so everyone
/// gets the layers of the areas they work in (activities: everybody).
#[derive(Clone, Copy, PartialEq)]
enum Layer {
    Activities,
    Contracts,
    Service,
    People,
    Recruiting,
    Projects,
    Operations,
}

impl Layer {
    const ALL: [Layer; 7] = [
        Layer::Activities, Layer::Contracts, Layer::Service, Layer::People, Layer::Recruiting, Layer::Projects, Layer::Operations,
    ];

    /// Label, colour and module.
    fn info(self) -> (&'static str, &'static str, Module) {
        match self {
            Layer::Activities => ("Activities", "blue", Module::Dashboard),
            Layer::Contracts => ("Contracts", "teal", Module::Sales),
            Layer::Service => ("Service", "rose", Module::Service),
            Layer::People => ("Time off", "gray", Module::Hr),
            Layer::Recruiting => ("Recruiting", "green", Module::Recruiting),
            Layer::Projects => ("Projects", "violet", Module::Projects),
            Layer::Operations => ("Maintenance", "amber", Module::Manufacturing),
        }
    }
    fn label(self) -> &'static str {
        self.info().0
    }
    fn tone(self) -> &'static str {
        self.info().1
    }
    fn module(self) -> Module {
        self.info().2
    }
}

/// Events between `from` and `to` (inclusive) for the chosen layers.
fn collect(d: &Database, from: &str, to: &str, layers: &[Layer], me: Option<Id>, my_emp: Option<Id>) -> Vec<Event> {
    let inside = |s: &str| !s.is_empty() && s >= from && s <= to;
    let mut v = Vec::new();
    let on = |l: Layer| layers.contains(&l);
    if on(Layer::Activities) {
        for a in d.activities.iter().filter(|a| inside(&a.date)) {
            v.push(Event {
                date: a.date.clone(),
                time: a.time.clone(),
                title: format!("{}{}", if a.status == ActivityStatus::Done { "✓ " } else { "" }, a.subject),
                tone: Layer::Activities.tone(),
                kind: EntityKind::Activity,
                id: a.id,
                mine: a.owner_id.is_some() && a.owner_id == me,
            });
        }
    }
    if on(Layer::Contracts) {
        for c in d.contracts.iter().filter(|c| c.status == ContractStatus::Active && inside(&c.end_date)) {
            v.push(Event {
                date: c.end_date.clone(),
                time: String::new(),
                title: format!("{} {} {}", if c.auto_renew { "Renews" } else { "Ends" }, c.number, c.name),
                tone: if c.auto_renew { Layer::Contracts.tone() } else { "rose" },
                kind: EntityKind::Contract,
                id: c.id,
                mine: c.owner_id.is_some() && c.owner_id == me,
            });
        }
    }
    if on(Layer::Service) {
        for c in d.cases.iter().filter(|c| c.is_open() && inside(&c.due_date)) {
            v.push(Event {
                date: c.due_date.clone(),
                time: String::new(),
                title: format!("Due {} {}", c.number, c.subject),
                tone: Layer::Service.tone(),
                kind: EntityKind::Case,
                id: c.id,
                mine: c.owner_id.is_some() && c.owner_id == me,
            });
        }
    }
    if on(Layer::Recruiting) {
        let tone = Layer::Recruiting.tone();
        for i in d.interviews.iter().filter(|i| i.status != InterviewStatus::Cancelled && inside(&i.date)) {
            let who = i.candidate_id.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default();
            v.push(Event {
                date: i.date.clone(),
                time: i.time.clone(),
                title: format!("Interview {who}"),
                tone,
                kind: EntityKind::Interview,
                id: i.id,
                mine: i.interviewer_id.is_some() && i.interviewer_id == my_emp,
            });
        }
        for o in d.offers.iter().filter(|o| o.status == jerp_core::OfferStatus::Accepted && inside(&o.start_date)) {
            let who = o.candidate_id.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default();
            v.push(Event {
                date: o.start_date.clone(),
                time: String::new(),
                title: format!("First day: {who}"),
                tone,
                kind: EntityKind::Offer,
                id: o.id,
                mine: false,
            });
        }
    }
    if on(Layer::People) {
        for l in d.leave_requests.iter().filter(|l| l.status == Approval::Approved) {
            let who = l.employee_id.map(|e| d.title_of(EntityKind::Employee, e)).unwrap_or_default();
            // One entry per day of the absence that falls into the range.
            let start = if l.start_date.as_str() < from { from.to_string() } else { l.start_date.clone() };
            let end = if l.end_date.as_str() > to { to.to_string() } else { l.end_date.clone() };
            let n = days_between(&start, &end);
            if start.is_empty() || !(0..=62).contains(&n) {
                continue;
            }
            for k in 0..=n {
                v.push(Event {
                    date: add_days(&start, k),
                    time: String::new(),
                    title: format!("{who} · {}", jerp_core::humanize(l.kind.as_str())),
                    tone: Layer::People.tone(),
                    kind: EntityKind::LeaveRequest,
                    id: l.id,
                    mine: l.employee_id.is_some() && l.employee_id == my_emp,
                });
            }
        }
    }
    if on(Layer::Projects) {
        for t in d.tasks.iter().filter(|t| t.status != TaskStatus::Done && inside(&t.due_date)) {
            v.push(Event {
                date: t.due_date.clone(),
                time: String::new(),
                title: t.title.clone(),
                tone: Layer::Projects.tone(),
                kind: EntityKind::Task,
                id: t.id,
                mine: t.assignee_id.is_some() && t.assignee_id == my_emp,
            });
        }
    }
    if on(Layer::Operations) {
        for m in d
            .maintenance_orders
            .iter()
            .filter(|m| matches!(m.status, WoStatus::Planned | WoStatus::InProgress) && inside(&m.planned_date))
        {
            let eq = m.equipment_id.map(|e| d.title_of(EntityKind::Equipment, e)).unwrap_or_default();
            v.push(Event {
                date: m.planned_date.clone(),
                time: String::new(),
                title: format!("{} {eq}", m.number),
                tone: Layer::Operations.tone(),
                kind: EntityKind::MaintenanceOrder,
                id: m.id,
                mine: m.assigned_to.is_some() && m.assigned_to == my_emp,
            });
        }
    }
    v.sort_by(|a, b| (a.date.as_str(), a.time.as_str(), a.title.as_str()).cmp(&(b.date.as_str(), b.time.as_str(), b.title.as_str())));
    v
}

/// 0 = Monday … 6 = Sunday. 2024-01-01 was a Monday.
fn weekday(date: &str) -> i64 {
    days_between("2024-01-01", date).rem_euclid(7)
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

#[component]
pub fn CalendarPage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let month = RwSignal::new(today.get(..7).unwrap_or("2026-01").to_string());
    // Interviewers outside recruiting see their own interviews; every
    // employee who and when colleagues are away (as `Absent`, unless they
    // may know why) and their own time off with its type.
    let employee = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.employee_id.is_some()));
    let shown = move |l: Layer| st.can(l.module()) || (l == Layer::Recruiting && st.allows(Page::Interviews)) || (l == Layer::People && employee);
    // Without HR, of time off only one's own opens (a colleague's is just shown).
    let all_leave = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role.sees(EntityKind::LeaveRequest)));
    let opens = move |e: &Event| e.kind != EntityKind::LeaveRequest || all_leave || e.mine;
    let layers = RwSignal::new(Layer::ALL.iter().copied().filter(|l| shown(*l)).collect::<Vec<_>>());
    let only_mine = RwSignal::new(false);
    let selected = RwSignal::new(today.clone());

    let shift = move |n: i32| month.update(|m| *m = add_months(&format!("{m}-01"), n).get(..7).unwrap_or("").to_string());

    // Grid starts on the Monday on or before the 1st and ends on the Sunday after the last day.
    let grid = Memo::new(move |_| {
        let m = month.get();
        let first = format!("{m}-01");
        let last = period_end(&m);
        let start = add_days(&first, -weekday(&first));
        let end = add_days(&last, 6 - weekday(&last));
        let ls = layers.get();
        let mine = only_mine.get();
        let me = st.my_id();
        let events = st.db.with(|d| {
            let my_emp = me.and_then(|u| d.users.iter().find(|x| x.id == u)).and_then(|u| u.employee_id);
            collect(d, &start, &end, &ls, me, my_emp)
        });
        let events: Vec<Event> = events.into_iter().filter(|e| !mine || e.mine).collect();
        let n = days_between(&start, &end);
        (0..=n)
            .map(|k| {
                let day = add_days(&start, k);
                let list: Vec<Event> = events.iter().filter(|e| e.date == day).cloned().collect();
                (day, list)
            })
            .collect::<Vec<_>>()
    });

    let title = move || {
        let m = month.get();
        let mi: usize = m.get(5..7).and_then(|x| x.parse().ok()).unwrap_or(1);
        format!("{} {}", MONTHS[(mi.clamp(1, 12)) - 1], m.get(..4).unwrap_or(""))
    };

    let t = today.clone();
    let cells = move || {
        let m = month.get();
        let t = t.clone();
        grid.get()
            .into_iter()
            .map(|(day, list)| {
                let out = !day.starts_with(&m);
                let is_today = day == t;
                let d2 = day.clone();
                let d3 = day.clone();
                let label = format!("{}, {} items", fmt::date(&day), list.len());
                let is_selected = {
                    let day = day.clone();
                    move || if selected.get() == day { "true" } else { "false" }
                };
                let more = list.len().saturating_sub(3);
                let cls = move || {
                    let mut c = String::from("cal-day");
                    if out {
                        c.push_str(" out");
                    }
                    if is_today {
                        c.push_str(" today");
                    }
                    if selected.get() == d3 {
                        c.push_str(" selected");
                    }
                    c
                };
                let num: u32 = day.get(8..10).and_then(|x| x.parse().ok()).unwrap_or(0);
                view! {
                    <div class=cls on:click=move |_| selected.set(d2.clone())>
                        // The button gives keyboard access; its click bubbles to the day.
                        <button type="button" class="cal-num" aria-label=label aria-pressed=is_selected>{num.to_string()}</button>
                        {list.into_iter().take(3).map(|e| {
                            let (k, id, link) = (e.kind, e.id, opens(&e));
                            view! {
                                <button class={format!("cal-event {}", e.tone)} title=e.title.clone()
                                    on:click=move |ev| { ev.stop_propagation(); if link { st.open(k, id); } }>
                                    {(!e.time.is_empty()).then(|| view! { <b>{e.time.clone()}</b> })}
                                    {e.title.clone()}
                                </button>
                            }
                        }).collect_view()}
                        {(more > 0).then(|| view! { <span class="cal-more">{format!("+{more} more")}</span> })}
                    </div>
                }
            })
            .collect_view()
    };

    let agenda = move || {
        let day = selected.get();
        let list = grid.with(|g| g.iter().find(|(d, _)| *d == day).map(|(_, l)| l.clone()).unwrap_or_default());
        let heading = fmt::date(&day);
        view! {
            <div class="card cal-agenda">
                <div class="card-head"><h3>{heading}</h3><span class="muted small">{fmt::count(list.len(), "item", "items")}</span></div>
                {if list.is_empty() {
                    view! { <p class="muted pad">"Nothing scheduled."</p> }.into_any()
                } else {
                    list.into_iter().map(|e| {
                        let (k, id, link) = (e.kind, e.id, opens(&e));
                        let icon = jerp_core::meta(k).icon;
                        view! {
                            <button class="agenda-item" on:click=move |_| { if link { st.open(k, id); } }>
                                <span class={format!("dot {}", e.tone)}></span>
                                <Icon name=icon/>
                                <span class="agenda-title">{e.title.clone()}</span>
                                <span class="muted small">{if e.time.is_empty() { jerp_core::meta(k).singular.to_string() } else { e.time.clone() }}</span>
                            </button>
                        }
                    }).collect_view().into_any()
                }}
            </div>
        }
    };

    let t2 = today.clone();
    view! {
        <div class="page">
            <PageHeader title="Calendar" icon="calendar" subtitle="Meetings, interviews, absences, due dates, maintenance and contract ends in one place.">
                <button class="btn ghost" on:click=move |_| st.open_new(EntityKind::Activity, serde_json::json!({"kind": "Meeting", "date": selected.get_untracked()}))>
                    <Icon name="plus"/><span>"New meeting"</span>
                </button>
            </PageHeader>
            <div class="cal-toolbar">
                <div class="cal-nav">
                    <button class="icon-btn" on:click=move |_| shift(-1) title="Previous month"><Icon name="chevron-left"/></button>
                    <h2>{title}</h2>
                    <button class="icon-btn" on:click=move |_| shift(1) title="Next month"><Icon name="chevron-right"/></button>
                    <button class="btn ghost" on:click=move |_| { month.set(t2.get(..7).unwrap_or("").to_string()); selected.set(t2.clone()); }>"Today"</button>
                </div>
                <div class="chips">
                    {Layer::ALL.into_iter().filter(|l| shown(*l)).map(|l| view! {
                        <button
                            class=move || if layers.with(|v| v.contains(&l)) { format!("chip active {}", l.tone()) } else { "chip".to_string() }
                            on:click=move |_| layers.update(|v| if let Some(i) = v.iter().position(|x| *x == l) { v.remove(i); } else { v.push(l); })
                        >{l.label()}</button>
                    }).collect_view()}
                    <button class=move || if only_mine.get() { "chip active" } else { "chip" } on:click=move |_| only_mine.update(|v| *v = !*v)>
                        "Only mine"
                    </button>
                </div>
            </div>
            <div class="cal-layout">
                <div class="card cal-card">
                    <div class="cal-grid cal-head">
                        {["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].into_iter().map(|d| view! { <span>{d}</span> }).collect_view()}
                    </div>
                    <div class="cal-grid">{cells}</div>
                </div>
                {agenda}
            </div>
        </div>
    }
}
