//! People pages: org chart, holiday calendar, working time, training and
//! certificates, and the People card of the company settings.

use std::collections::{HashMap, HashSet};

use jerp_core::{
    Accrual, Database, EmployeeStatus, EntityKind, ExitLeave, Id, JobStatus, LeaveKind, LeavePolicy, Settings, TimeTracking,
    HOLIDAY_REGIONS,
};
use leptos::prelude::*;
use serde_json::json;

use crate::api;
use crate::components::{Avatar, Empty, Kpi, PageHeader};
use crate::entity::EntityPage;
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

/// The name of a holiday region for lists.
fn region_label(code: &str) -> String {
    if code.is_empty() {
        return "No public holidays".into();
    }
    jerp_core::region_name(code).map_or_else(|| code.to_string(), |n| format!("{n} ({code})"))
}

fn this_year() -> i32 {
    api::today().get(..4).and_then(|y| y.parse().ok()).unwrap_or(2026)
}

// ───────────────────────────── org chart ─────────────────────────────

#[derive(Clone, PartialEq)]
struct Person {
    id: Id,
    name: String,
    title: String,
    dept: String,
    manager: Option<Id>,
}

#[derive(Clone, PartialEq)]
struct Opening {
    id: Id,
    title: String,
    dept: String,
    openings: u32,
    manager: Option<Id>,
}

#[derive(Clone, PartialEq, Default)]
struct Chart {
    people: Vec<Person>,
    openings: Vec<Opening>,
}

fn chart_of(d: &Database) -> Chart {
    let dept = |id: Option<Id>| id.map(|x| d.title_of(EntityKind::Department, x)).unwrap_or_default();
    let people = d
        .employees
        .iter()
        .filter(|e| e.status != EmployeeStatus::Terminated)
        .map(|e| Person { id: e.id, name: e.full_name(), title: e.job_title.clone(), dept: dept(e.department_id), manager: e.manager_id })
        .collect();
    let openings = d
        .jobs
        .iter()
        .filter(|j| j.status == JobStatus::Published)
        .map(|j| Opening { id: j.id, title: j.title.clone(), dept: dept(j.department_id), openings: j.openings.max(1), manager: j.hiring_manager_id })
        .collect();
    Chart { people, openings }
}

/// Who reports to whom, with open positions under their hiring manager.
#[component]
pub fn OrgChart() -> impl IntoView {
    let st = use_app();
    let chart = Memo::new(move |_| st.db.with(chart_of));
    let query = RwSignal::new(String::new());
    let collapsed = RwSignal::new(HashSet::<Id>::new());
    let show_open = RwSignal::new(true);

    let tree = move || {
        let c = chart.get();
        if c.people.is_empty() {
            return view! { <Empty icon="sitemap" title="Nobody here yet" text="Employees and their managers appear here as a chart."/> }.into_any();
        }
        let q = query.get().trim().to_lowercase();
        let closed = collapsed.get();
        let openings = show_open.get();
        let ids: HashSet<Id> = c.people.iter().map(|p| p.id).collect();
        let mut children: HashMap<Id, Vec<usize>> = HashMap::new();
        let mut roots = Vec::new();
        for (i, p) in c.people.iter().enumerate() {
            match p.manager.filter(|m| ids.contains(m) && *m != p.id) {
                Some(m) => children.entry(m).or_default().push(i),
                None => roots.push(i),
            }
        }
        // Who to show while searching: the matches and the people above them.
        let by_id: HashMap<Id, usize> = c.people.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
        let shown: Option<HashSet<Id>> = (!q.is_empty()).then(|| {
            let mut s = HashSet::new();
            for p in c.people.iter().filter(|p| {
                p.name.to_lowercase().contains(&q) || p.title.to_lowercase().contains(&q) || p.dept.to_lowercase().contains(&q)
            }) {
                let mut cur = Some(p.id);
                while let Some(id) = cur {
                    if !s.insert(id) {
                        break;
                    }
                    cur = by_id.get(&id).and_then(|&i| c.people[i].manager);
                }
            }
            s
        });
        // People in a circle of managers have no root: show them at the top.
        let mut reached = HashSet::new();
        let mut stack: Vec<usize> = roots.clone();
        while let Some(i) = stack.pop() {
            if reached.insert(c.people[i].id) {
                stack.extend(children.get(&c.people[i].id).into_iter().flatten().copied());
            }
        }
        for (i, p) in c.people.iter().enumerate() {
            if !reached.contains(&p.id) {
                roots.push(i);
                reached.insert(p.id);
            }
        }
        let ctx = Tree { c: &c, children: &children, shown: shown.as_ref(), closed: &closed, openings, collapsed };
        let mut seen = HashSet::new();
        let top: Vec<AnyView> = roots.iter().filter_map(|&i| ctx.node(i, 0, &mut seen)).collect();
        let loose: Vec<AnyView> = if openings && shown.is_none() {
            c.openings.iter().filter(|o| o.manager.is_none_or(|m| !ids.contains(&m))).map(vacancy).collect()
        } else {
            Vec::new()
        };
        if top.is_empty() {
            return view! { <Empty icon="search" title="Nobody found" text="Try another name, job title or department."/> }.into_any();
        }
        view! { <ul class="org-tree">{top}{loose}</ul> }.into_any()
    };

    let stats = move || {
        let c = chart.get();
        let managers: HashSet<Id> = c.people.iter().filter_map(|p| p.manager).collect();
        let open: u32 = c.openings.iter().map(|o| o.openings).sum();
        view! {
            <Kpi label="People" value=c.people.len().to_string() icon="users" tone="violet"/>
            <Kpi label="Managers" value=managers.len().to_string() icon="sitemap" tone="blue"/>
            <Kpi label="Open positions" value=open.to_string() icon="briefcase" tone={if open > 0 { "amber" } else { "green" }} sub="published jobs"/>
        }
    };

    view! {
        <div class="page">
            <PageHeader title="Org chart" icon="sitemap" subtitle="Who reports to whom. Open positions of published jobs show under their hiring manager."/>
            <div class="kpi-grid">{stats}</div>
            <div class="card">
                <div class="toolbar">
                    <label class="search">
                        <Icon name="search"/>
                        <input type="search" placeholder="Find a person, job title or department" prop:value=move || query.get()
                            on:input=move |ev| query.set(event_target_value(&ev))/>
                    </label>
                    <label class="check">
                        <input type="checkbox" prop:checked=move || show_open.get() on:change=move |ev| show_open.set(event_target_checked(&ev))/>
                        "Open positions"
                    </label>
                    <button class="btn ghost sm" on:click=move |_| collapsed.set(HashSet::new())><Icon name="chevron-down"/><span>"Expand all"</span></button>
                    <button class="btn ghost sm" on:click=move |_| {
                        let all: HashSet<Id> = chart.with_untracked(|c| c.people.iter().filter_map(|p| p.manager).collect());
                        collapsed.set(all);
                    }><Icon name="chevron-right"/><span>"Collapse all"</span></button>
                </div>
                <div class="org-wrap pad">{tree}</div>
            </div>
        </div>
    }
}

struct Tree<'a> {
    c: &'a Chart,
    children: &'a HashMap<Id, Vec<usize>>,
    shown: Option<&'a HashSet<Id>>,
    closed: &'a HashSet<Id>,
    openings: bool,
    collapsed: RwSignal<HashSet<Id>>,
}

impl Tree<'_> {
    fn node(&self, i: usize, depth: usize, seen: &mut HashSet<Id>) -> Option<AnyView> {
        let p = &self.c.people[i];
        if depth > 60 || !seen.insert(p.id) || self.shown.is_some_and(|s| !s.contains(&p.id)) {
            return None;
        }
        let st = use_app();
        let id = p.id;
        let kids: &[usize] = self.children.get(&id).map_or(&[], |v| v.as_slice());
        let jobs: Vec<&Opening> = if self.openings && self.shown.is_none() { self.c.openings.iter().filter(|o| o.manager == Some(id)).collect() } else { Vec::new() };
        let has_kids = !kids.is_empty() || !jobs.is_empty();
        // While searching everything on the way is open.
        let open = self.shown.is_some() || !self.closed.contains(&id);
        let toggle = has_kids.then(|| {
            let collapsed = self.collapsed;
            let icon = if open { "chevron-down" } else { "chevron-right" };
            let label = if open { "Hide the team" } else { "Show the team" };
            view! {
                <button class="icon-btn sm" title=label aria-label=label on:click=move |_| collapsed.update(|c| {
                    if !c.remove(&id) {
                        c.insert(id);
                    }
                })><Icon name=icon/></button>
            }
        });
        let team = kids.len();
        let below = (open && has_kids).then(|| {
            let mut list: Vec<AnyView> = kids.iter().filter_map(|&k| self.node(k, depth + 1, seen)).collect();
            list.extend(jobs.into_iter().map(vacancy));
            view! { <ul class="org-children">{list}</ul> }
        });
        let meta = [p.title.as_str(), p.dept.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let name = p.name.clone();
        Some(
            view! {
                <li class="org-node">
                    <div class="org-card">
                        {toggle}
                        <Avatar name=name.clone() small=true/>
                        <span class="org-text">
                            <button class="link" on:click=move |_| st.open(EntityKind::Employee, id)>{name}</button>
                            <span class="muted small">{meta}</span>
                        </span>
                        {(team > 0).then(|| view! { <span class="badge gray" title="Direct reports">{team.to_string()}</span> })}
                    </div>
                    {below}
                </li>
            }
            .into_any(),
        )
    }
}

fn vacancy(o: &Opening) -> AnyView {
    let st = use_app();
    let id = o.id;
    let meta = if o.dept.is_empty() { fmt::count(o.openings as usize, "opening", "openings") } else { format!("{} · {}", o.dept, fmt::count(o.openings as usize, "opening", "openings")) };
    view! {
        <li class="org-node">
            <div class="org-card vacancy">
                <span class="li-icon"><Icon name="briefcase"/></span>
                <span class="org-text">
                    <button class="link" on:click=move |_| st.open(EntityKind::Job, id)>{format!("Open: {}", o.title)}</button>
                    <span class="muted small">{meta}</span>
                </span>
            </div>
        </li>
    }
    .into_any()
}

// ───────────────────────────── holidays ─────────────────────────────

/// The public holidays of a region and the company's own days off.
#[component]
pub fn HolidaysPage() -> impl IntoView {
    let st = use_app();
    let region = RwSignal::new(st.db.with_untracked(|d| d.settings.hr.holiday_region.clone()));
    let year = RwSignal::new(this_year());
    let list = Memo::new(move |_| {
        let (r, y) = (region.get(), year.get());
        st.db.with(|d| d.holiday_list(&r, y))
    });
    let regions = HOLIDAY_REGIONS
        .iter()
        .map(|code| view! { <option value=*code prop:selected={region.get_untracked() == *code}>{region_label(code)}</option> })
        .collect_view();
    let can = st.can_edit(EntityKind::Holiday);
    let rows = move || {
        let l = list.get();
        if l.is_empty() {
            return view! { <p class="muted pad">"No days off for this region and year. Choose a region here, or the company's region under Company settings → People."</p> }.into_any();
        }
        l.into_iter()
            .map(|(date, name, half)| {
                view! {
                    <div class="mini-row">
                        <span>{fmt::date(&date)}</span>
                        <span>{name}</span>
                        {if half { view! { <span class="badge amber">"Half day"</span> }.into_any() } else { view! { <span class="badge blue">"Day off"</span> }.into_any() }}
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="page">
            <PageHeader title="Holiday calendar" icon="sun" subtitle="Public holidays come from the region's template and need no typing. Add the company's own days off, half days, and template holidays that are worked, below. Leave days are counted without them.">
                {can.then(|| view! {
                    <button class="btn primary" on:click=move |_| st.open_new(EntityKind::Holiday, json!({}))>
                        <Icon name="plus"/><span>"Company holiday"</span>
                    </button>
                })}
            </PageHeader>
            <div class="card">
                <div class="toolbar">
                    <label class="field">
                        <span class="label">"Region"</span>
                        <select on:change=move |ev| region.set(event_target_value(&ev))>{regions}</select>
                    </label>
                    <button class="icon-btn" title="Previous year" aria-label="Previous year" on:click=move |_| year.update(|y| *y = (*y - 1).max(1950))><Icon name="chevron-left"/></button>
                    <strong>{move || year.get().to_string()}</strong>
                    <button class="icon-btn" title="Next year" aria-label="Next year" on:click=move |_| year.update(|y| *y = (*y + 1).min(2200))><Icon name="chevron-right"/></button>
                </div>
                <div class="pad">{rows}</div>
            </div>
            <EntityPage kind=EntityKind::Holiday hide_header=true/>
        </div>
    }
}

// ───────────────────────────── working time ─────────────────────────────

#[derive(Clone, PartialEq)]
struct OvertimeRow {
    id: Id,
    name: String,
    expected: f64,
    worked: f64,
    balance: f64,
    since: String,
}

/// Recorded hours and overtime of the people one may see.
#[component]
pub fn WorkingTimePage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let rows = Memo::new(move |_| {
        st.db.with(|d| {
            let mut ids: Vec<Id> = d.attendance.iter().filter_map(|a| a.employee_id).collect();
            ids.sort_unstable();
            ids.dedup();
            ids.into_iter()
                .filter_map(|id| {
                    let o = d.overtime(id, &today)?;
                    Some(OvertimeRow { id, name: d.title_of(EntityKind::Employee, id), expected: o.expected, worked: o.worked, balance: o.balance, since: o.since })
                })
                .collect::<Vec<_>>()
        })
    });
    let mode = st.db.with_untracked(|d| d.settings.hr.time_tracking);
    let hint = match mode {
        TimeTracking::Off => "Working time is not recorded (Company settings → People). Entries made anyway still count.",
        TimeTracking::HoursPerDay => "Everybody enters the hours worked each day.",
        TimeTracking::ClockInOut => "Everybody enters when they started and stopped, and their breaks.",
    };
    let table = move || {
        let list = rows.get();
        if list.is_empty() {
            return view! { <Empty icon="clock" title="No working time recorded" text="Hours entered below show here against the contract hours."/> }.into_any();
        }
        let body = list
            .into_iter()
            .map(|r| {
                let id = r.id;
                let cls = if r.balance < 0.0 { "num neg" } else { "num" };
                view! {
                    <tr class="clickable" on:click=move |_| st.open(EntityKind::Employee, id)>
                        <td>{r.name}</td>
                        <td>{fmt::date(&r.since)}</td>
                        <td class="num">{fmt::hours(r.expected)}</td>
                        <td class="num">{fmt::hours(r.worked)}</td>
                        <td class=cls><strong>{fmt::hours(r.balance)}</strong></td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table">
                    <thead><tr><th>"Employee"</th><th>"Counted since"</th><th class="num">"Contract hours"</th><th class="num">"Worked"</th><th class="num">"Overtime"</th></tr></thead>
                    <tbody>{body}</tbody>
                </table>
            </div>
        }
        .into_any()
    };
    view! {
        <div class="page">
            <PageHeader title="Working time" icon="clock" subtitle=format!("{hint} Overtime is worked hours minus contract hours on working days that were no holiday or time off; time off in lieu uses it up.")>
                <button class="btn primary" on:click=move |_| st.open_new(EntityKind::Attendance, json!({}))>
                    <Icon name="plus"/><span>"Record time"</span>
                </button>
            </PageHeader>
            <div class="card">
                <div class="card-head"><h3>"Overtime"</h3></div>
                {table}
            </div>
            <EntityPage kind=EntityKind::Attendance hide_header=true/>
        </div>
    }
}

// ───────────────────────────── training ─────────────────────────────

/// Courses and certificates, with the ones running out.
#[component]
pub fn TrainingsPage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let alerts = Memo::new(move |_| {
        st.db.with(|d| {
            d.certificate_alerts(&today)
                .into_iter()
                .map(|a| {
                    let who = d.title_of(EntityKind::Employee, a.employee_id);
                    (a, who)
                })
                .collect::<Vec<_>>()
        })
    });
    let days = st.db.with_untracked(|d| d.settings.hr.certificate_warning_days);
    let list = move || {
        let l = alerts.get();
        if l.is_empty() {
            return view! { <p class="muted pad">{format!("No certificate runs out in the next {days} days, and nobody misses one their job needs.")}</p> }.into_any();
        }
        l.into_iter()
            .map(|(a, who)| {
                let (badge, cls, when) = if a.missing {
                    ("Missing", "badge red", "Required for the job".to_string())
                } else if a.expired {
                    ("Expired", "badge red", fmt::date(&a.valid_until))
                } else {
                    ("Runs out", "badge amber", fmt::date(&a.valid_until))
                };
                let (kind, id) = match a.training_id {
                    Some(t) => (EntityKind::Training, t),
                    None => (EntityKind::Employee, a.employee_id),
                };
                view! {
                    <button class="mini-row link" on:click=move |_| st.open(kind, id)>
                        <span>{format!("{} · {who}", a.title)}</span>
                        <span class="muted">{when}</span>
                        <span class=cls>{badge}</span>
                    </button>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="page">
            <PageHeader title="Training & certificates" icon="badge-check" subtitle="Courses taken and certificates or licences held. Certificates that run out soon, and those a job title needs (Company settings → People), show here and on the dashboard.">
                <button class="btn primary" on:click=move |_| st.open_new(EntityKind::Training, json!({}))>
                    <Icon name="plus"/><span>"Add training"</span>
                </button>
            </PageHeader>
            <div class="card">
                <div class="card-head"><h3>"Needs attention"</h3></div>
                <div class="pad">{list}</div>
            </div>
            <EntityPage kind=EntityKind::Training hide_header=true/>
        </div>
    }
}

// ───────────────────────────── settings ─────────────────────────────

/// The People card of the company settings.
#[component]
pub fn PeopleSettings(settings: RwSignal<Settings>) -> impl IntoView {
    let s = settings;
    let st = use_app();
    let regions = HOLIDAY_REGIONS
        .iter()
        .map(|code| view! { <option value=*code prop:selected={s.with_untracked(|x| x.hr.holiday_region == *code)}>{region_label(code)}</option> })
        .collect_view();
    let preview_year = this_year();
    let preview = move || {
        let region = s.with(|x| x.hr.holiday_region.clone());
        if region.is_empty() {
            return view! { <p class="muted small">"No public holidays: only the company holidays of the holiday calendar are days off."</p> }.into_any();
        }
        let days: Vec<String> = jerp_core::public_holidays(&region, preview_year).into_iter().map(|(d, name)| format!("{} {name}", fmt::date(&d.to_string()))).collect();
        view! { <p class="muted small">{format!("{} public holidays in {preview_year}: {}", days.len(), days.join(" · "))}</p> }.into_any()
    };
    let tracking = [
        (TimeTracking::Off, "Not recorded"),
        (TimeTracking::HoursPerDay, "Hours per day"),
        (TimeTracking::ClockInOut, "Start and end times (clock in / out)"),
    ]
    .map(|(t, name)| view! { <option value=t.as_str() prop:selected={s.with_untracked(|x| x.hr.time_tracking == t)}>{name}</option> })
    .collect_view();
    let exit = [(ExitLeave::PayOut, "Paid out with the last salary"), (ExitLeave::TakeBeforeLeaving, "Taken before the last working day")]
        .map(|(t, name)| view! { <option value=t.as_str() prop:selected={s.with_untracked(|x| x.hr.unused_leave_on_exit == t)}>{name}</option> })
        .collect_view();
    let cur = st.currency();

    let num = move |label: String, get: fn(&Settings) -> f64, put: fn(&mut Settings, f64)| {
        let initial = s.with_untracked(get).to_string();
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="number" min="0" step="0.01" class="num" prop:value=initial
                    on:input=move |ev| { let v = event_target_value(&ev).parse::<f64>().unwrap_or(0.0); s.update(|x| put(x, v)); }/>
            </label>
        }
    };
    let text = move |label: &'static str, get: fn(&Settings) -> String, put: fn(&mut Settings, String)| {
        let initial = s.with_untracked(get);
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="text" prop:value=initial on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| put(x, v)); }/>
            </label>
        }
    };
    let area = move |label: &'static str, rows: &'static str, get: fn(&Settings) -> String, put: fn(&mut Settings, String)| {
        let initial = s.with_untracked(get);
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <textarea rows=rows prop:value=initial on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| put(x, v)); }></textarea>
            </label>
        }
    };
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

    view! {
        <div class="card">
            <div class="card-head"><h3>"People: working days & holidays"</h3></div>
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Public holidays"</span>
                    <select on:change=move |ev| { let v = event_target_value(&ev); s.update(|x| x.hr.holiday_region = v); }>{regions}</select>
                </label>
                {num("Usual hours per week".into(), |x| x.hr.weekly_hours, |x, v| x.hr.weekly_hours = v)}
                {text("Working days (1 = Monday … 7 = Sunday)", |x| x.hr.work_days.clone(), |x, v| x.hr.work_days = v.trim().to_string())}
                {num("Sick note needed after (calendar days)".into(), |x| f64::from(x.hr.sick_note_after_days), |x, v| x.hr.sick_note_after_days = v.clamp(0.0, 366.0) as u32)}
            </div>
            {preview}
            <p class="muted small">"Employees can have their own region, hours and working days (on the employee). Leave days are counted on working days without holidays; HR may enter them by hand."</p>
        </div>
        <LeavePolicies settings=s/>
        <div class="card">
            <div class="card-head"><h3>"People: working time"</h3></div>
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Working time is recorded as"</span>
                    <select on:change=move |ev| { if let Some(t) = TimeTracking::parse(&event_target_value(&ev)) { s.update(|x| x.hr.time_tracking = t); } }>{tracking}</select>
                </label>
                {text("Overtime counted from (empty: the first entry)", |x| x.hr.time_tracking_since.clone(), |x, v| x.hr.time_tracking_since = v.trim().to_string())}
            </div>
            {toggle("Time off in lieu may run into minus", "Off: time off in lieu is only approved while there is overtime to take it from.",
                |x| x.hr.allow_negative_overtime, |x, v| x.hr.allow_negative_overtime = v)}
        </div>
        <div class="card">
            <div class="card-head"><h3>"People: leavers"</h3></div>
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Vacation left on the last day is"</span>
                    <select on:change=move |ev| { if let Some(t) = ExitLeave::parse(&event_target_value(&ev)) { s.update(|x| x.hr.unused_leave_on_exit = t); } }>{exit}</select>
                </label>
            </div>
            {area("Offboarding checklist (one task per line)", "6", |x| x.hr.offboarding_checklist.clone(), |x, v| x.hr.offboarding_checklist = v)}
            <p class="muted small">"Recording a termination creates a project with these tasks, one task per company asset the person holds, and a reminder to plan the remaining vacation when it is to be taken."</p>
            {toggle("Sign-ins end after the last working day", "The user of a leaver can no longer sign in once the last working day has passed (never the last administrator).",
                |x| x.hr.deactivate_users_on_exit, |x, v| x.hr.deactivate_users_on_exit = v)}
        </div>
        <div class="card">
            <div class="card-head"><h3>"People: training & certificates"</h3></div>
            <div class="form-grid">
                {num("Warn this many days before a certificate runs out".into(), |x| f64::from(x.hr.certificate_warning_days), |x, v| x.hr.certificate_warning_days = v.clamp(0.0, 3660.0) as u32)}
            </div>
            {area("Certificates required per job title (Job title: certificate, certificate)", "4", |x| x.hr.required_certificates.clone(), |x, v| x.hr.required_certificates = v)}
        </div>
        <div class="card">
            <div class="card-head"><h3>"People: travel & expenses"</h3></div>
            <div class="form-grid">
                {num(format!("Mileage rate ({cur} per km)"), |x| x.hr.mileage_rate, |x, v| x.hr.mileage_rate = v)}
                {num(format!("Receipt needed above ({cur})"), |x| x.hr.receipt_required_above, |x, v| x.hr.receipt_required_above = v)}
            </div>
            {area("Per diem rates (Country = full day / partial day)", "4", |x| x.hr.per_diem_rates.clone(), |x, v| x.hr.per_diem_rates = v)}
            {toggle("Receipts are required", "An expense claim with a receipt amount above the limit is approved only with an attached receipt. Mileage and per diem need none.",
                |x| x.hr.receipt_required, |x, v| x.hr.receipt_required = v)}
            {toggle("Reclaim the VAT of expenses", "The VAT entered on a claim is booked as input VAT; the expense account gets the net amount.",
                |x| x.hr.expense_vat_reclaim, |x, v| x.hr.expense_vat_reclaim = v)}
        </div>
        <div class="card">
            <div class="card-head"><h3>"People: self-service"</h3></div>
            {toggle("Self-service for all employees", "Every user linked to an employee gets My HR, whatever their role: their own payslips, certificates and contact details, and what is switched on below. Never anything of colleagues. Off: only roles with Human resources.",
                |x| x.hr.self_service, |x, v| x.hr.self_service = v)}
            {toggle("Request time off", "Employees request their own time off and see their balances.",
                |x| x.hr.self_service_leave, |x, v| x.hr.self_service_leave = v)}
            {toggle("File expense claims", "Employees file their own receipts, mileage and per diem, with the documents.",
                |x| x.hr.self_service_expenses, |x, v| x.hr.self_service_expenses = v)}
            {toggle("Record working time", "Employees record their own hours (when working time is recorded at all, see above).",
                |x| x.hr.self_service_time, |x, v| x.hr.self_service_time = v)}
        </div>
    }
}

/// The allowances of the leave types.
#[component]
fn LeavePolicies(settings: RwSignal<Settings>) -> impl IntoView {
    // Drawn again when a policy is added or removed, not while typing.
    let drawn = RwSignal::new(0u32);
    let redraw = move || drawn.update(|n| *n += 1);
    let change = move |i: usize, f: &dyn Fn(&mut LeavePolicy)| {
        settings.update(|s| {
            if let Some(p) = s.hr.leave_policies.get_mut(i) {
                f(p);
            }
        })
    };
    let add = move |_| {
        settings.update(|s| {
            let free = [LeaveKind::Vacation, LeaveKind::Parental, LeaveKind::Other, LeaveKind::Sick, LeaveKind::Unpaid]
                .into_iter()
                .find(|k| s.hr.policy(*k).is_none())
                .unwrap_or(LeaveKind::Other);
            s.hr.leave_policies.push(LeavePolicy { kind: free, days_per_year: 5.0, ..LeavePolicy::default() });
        });
        redraw();
    };
    let rows = move || {
        drawn.track();
        let list = settings.with_untracked(|s| s.hr.leave_policies.clone());
        if list.is_empty() {
            return view! { <p class="muted small">"No leave policy: time off has no allowance and is never refused for a lack of days."</p> }.into_any();
        }
        list.into_iter()
            .enumerate()
            .map(|(i, p)| {
                let kinds = LeaveKind::ALL
                    .iter()
                    .filter_map(|k| LeaveKind::parse(k))
                    .filter(|k| !matches!(k, LeaveKind::Absent | LeaveKind::TimeInLieu))
                    .map(|k| view! { <option value=k.as_str() prop:selected={p.kind == k}>{fmt::humanize(k.as_str())}</option> })
                    .collect_view();
                let accruals = [(Accrual::Yearly, "All on 1 January"), (Accrual::Monthly, "A twelfth each month")]
                    .map(|(a, name)| view! { <option value=a.as_str() prop:selected={p.accrual == a}>{name}</option> })
                    .collect_view();
                view! {
                    <div class="limit-row policy-row">
                        <label class="field">
                            <span class="label">"Type"</span>
                            <select on:change=move |ev| { if let Some(k) = LeaveKind::parse(&event_target_value(&ev)) { change(i, &|p| p.kind = k); } }>{kinds}</select>
                        </label>
                        <label class="field">
                            <span class="label">"Days per year (0: the contract's)"</span>
                            <input type="number" min="0" step="0.5" class="num" prop:value=p.days_per_year.to_string()
                                on:input=move |ev| { let v = event_target_value(&ev).parse::<f64>().unwrap_or(0.0); change(i, &|p| p.days_per_year = v); }/>
                        </label>
                        <label class="field">
                            <span class="label">"Becomes available"</span>
                            <select on:change=move |ev| { if let Some(a) = Accrual::parse(&event_target_value(&ev)) { change(i, &|p| p.accrual = a); } }>{accruals}</select>
                        </label>
                        <label class="field">
                            <span class="label">"Carry over at most"</span>
                            <input type="number" min="0" step="0.5" class="num" prop:value=p.carry_over_days.to_string()
                                on:input=move |ev| { let v = event_target_value(&ev).parse::<f64>().unwrap_or(0.0); change(i, &|p| p.carry_over_days = v); }/>
                        </label>
                        <label class="field">
                            <span class="label">"Carried days expire (MM-DD, empty: never)"</span>
                            <input type="text" prop:value=p.carry_over_until.clone()
                                on:input=move |ev| { let v = event_target_value(&ev).trim().to_string(); change(i, &|p| p.carry_over_until = v.clone()); }/>
                        </label>
                        <label class="check">
                            <input type="checkbox" prop:checked=p.allow_negative on:change=move |ev| { let v = event_target_checked(&ev); change(i, &|p| p.allow_negative = v); }/>
                            "may run into minus"
                        </label>
                        <button class="icon-btn" title="Remove this policy" aria-label="Remove this policy" on:click=move |_| {
                            settings.update(|s| { s.hr.leave_policies.remove(i); });
                            redraw();
                        }><Icon name="trash"/></button>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="card">
            <div class="card-head"><h3>"People: leave policies"</h3>
                <button class="btn ghost sm" on:click=add><Icon name="plus"/><span>"Add policy"</span></button>
            </div>
            <p class="muted small">"How many days each type of leave allows a year. Joiners and leavers get their share of the year. Requests beyond what is left are refused unless the policy may run into minus. Sick leave usually has no policy."</p>
            <div class="stack">{rows}</div>
        </div>
    }
}

// ───────────────────────────── employee panel ─────────────────────────────

/// Leave balances, sick days, overtime, contract history, certificates and
/// the exit of an employee, under the employee form.
pub fn employee_extras(d: &Database, id: Id) -> AnyView {
    let today = api::today();
    let year: i32 = today.get(..4).and_then(|y| y.parse().ok()).unwrap_or(2026);
    let balances = d
        .leave_balances(id, &today)
        .into_iter()
        .map(|b| {
            let total = b.accrued + b.carried - b.expired;
            let pct = if total > 0.0 { (b.taken / total * 100.0).clamp(0.0, 100.0) } else { 0.0 };
            let mut parts = vec![format!("{} of {} used", fmt::num(b.taken), fmt::num(total)), format!("{} left", fmt::num(b.left))];
            if b.pending > 0.0 {
                parts.push(format!("{} requested", fmt::num(b.pending)));
            }
            if b.carried != 0.0 {
                parts.push(format!("{} carried over", fmt::num(b.carried)));
            }
            if b.expired > 0.0 {
                parts.push(format!("{} expired", fmt::num(b.expired)));
            }
            if b.accrued < b.entitlement {
                parts.push(format!("{} of {} accrued so far", fmt::num(b.accrued), fmt::num(b.entitlement)));
            }
            view! {
                <div>
                    <strong>{fmt::humanize(b.kind.as_str())}</strong>
                    <div class="progress"><span style={format!("width:{pct:.0}%")}></span></div>
                    <p class="muted">{parts.join(" · ")}</p>
                </div>
            }
        })
        .collect_view();
    let sick = d.sick_days(id, year);
    let overtime = d.overtime(id, &today).map(|o| format!("Overtime {} (since {})", fmt::hours(o.balance), fmt::date(&o.since)));
    let mut facts = vec![format!("{} sick days in {year}", fmt::num(sick))];
    facts.extend(overtime);
    let history: Vec<_> = d
        .employment_of(id)
        .into_iter()
        .rev()
        .map(|e| {
            let what = if e.reason.is_empty() { e.job_title.clone() } else { format!("{} · {}", e.job_title, e.reason) };
            (e.id, fmt::date(&e.valid_from), what)
        })
        .collect();
    let history_view = (!history.is_empty()).then(|| {
        let n = history.len();
        let rows = history
            .into_iter()
            .map(|(eid, when, what)| row(EntityKind::Employment, eid, when, what, String::new()))
            .collect_view();
        view! { <section class="extra"><h4>"Employment history"<span class="muted">{format!(" · {n}")}</span></h4>{rows}</section> }
    });
    let mut certs: Vec<&jerp_core::Training> = d.trainings.iter().filter(|t| t.employee_id == Some(id)).collect();
    certs.sort_by(|a, b| b.issued_on.cmp(&a.issued_on));
    let warn = jerp_core::util::add_days(&today, i64::from(d.settings.hr.certificate_warning_days));
    let certs_view = (!certs.is_empty()).then(|| {
        let n = certs.len();
        let rows = certs
            .into_iter()
            .map(|t| {
                let status = if t.valid_until.is_empty() {
                    String::new()
                } else if t.valid_until.as_str() < today.as_str() {
                    "Expired".into()
                } else if t.valid_until <= warn {
                    "Runs out".into()
                } else {
                    "Valid".into()
                };
                let meta = if t.valid_until.is_empty() { fmt::date(&t.issued_on) } else { format!("until {}", fmt::date(&t.valid_until)) };
                row(EntityKind::Training, t.id, t.title.clone(), meta, status)
            })
            .collect_view();
        view! { <section class="extra"><h4>"Training & certificates"<span class="muted">{format!(" · {n}")}</span></h4>{rows}</section> }
    });
    let exit = d.terminations.iter().find(|t| t.employee_id == Some(id)).map(|t| {
        let text = format!("Leaves · {}", fmt::humanize(t.reason.as_str()));
        let meta = format!("last day {}", fmt::date(&t.exit_date));
        view! { <section class="extra"><h4>"Exit"</h4>{row(EntityKind::Termination, t.id, text, meta, String::new())}</section> }
    });
    view! {
        <section class="extra">
            <h4>{format!("Time off {year}")}</h4>
            {balances}
            <p class="muted">{facts.join(" · ")}</p>
        </section>
        {history_view}
        {certs_view}
        {exit}
    }
    .into_any()
}

fn row(kind: EntityKind, id: Id, text: String, meta: String, status: String) -> AnyView {
    let st = use_app();
    let badge = (!status.is_empty()).then(|| view! { <span class={fmt::badge_class(&status)}>{status.clone()}</span> });
    view! {
        <button class="mini-row link" on:click=move |_| st.open(kind, id)>
            <span>{text}</span>
            <span class="muted">{meta}</span>
            {badge}
        </button>
    }
    .into_any()
}
