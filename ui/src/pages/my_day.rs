//! My day: everybody's own work list, and the management exceptions of
//! administrators, managers and finance (see `jerp_core::workday`). The
//! items come from the engine; this page groups them by area and opens
//! their records.

use jerp_core::{EntityKind, Id, Urgency, WorkArea, WorkItem};
use leptos::prelude::*;

use crate::api;
use crate::components::{Empty, PageHeader};
use crate::fmt;
use crate::icons::Icon;
use crate::state::{opens, use_app, AppState, Page};

/// Remembered by this browser (the account keeps it too, see
/// `crate::prefs`): open My day instead of the dashboard.
const START_KEY: &str = "jerp.start";

/// Most records listed under one item (the list page shows them all).
const MAX_SHOWN: usize = 25;

/// Does this browser open My day first (see [`START_KEY`])?
pub fn starts_on_my_day() -> bool {
    api::store_get(START_KEY).as_deref() == Some("my-day")
}

/// Remember in this browser whether to open My day first.
pub fn remember_start(my_day: bool) {
    if my_day {
        api::store_set(START_KEY, "my-day");
    } else {
        api::store_remove(START_KEY);
    }
}

fn area_icon(area: WorkArea) -> &'static str {
    match area {
        WorkArea::Approvals => "check-circle",
        WorkArea::Agenda => "calendar",
        WorkArea::Sales => "cart",
        WorkArea::Service => "headset",
        WorkArea::Purchasing => "clipboard",
        WorkArea::Warehouse => "box",
        WorkArea::Finance => "landmark",
        WorkArea::People => "users",
        WorkArea::Projects => "folder",
    }
}

fn tone(urgency: Urgency) -> &'static str {
    match urgency {
        Urgency::Critical => "critical",
        Urgency::Warning => "warning",
        Urgency::Info => "info",
    }
}

fn badge(urgency: Urgency) -> &'static str {
    match urgency {
        Urgency::Critical => "badge red",
        Urgency::Warning => "badge amber",
        Urgency::Info => "badge blue",
    }
}

/// May the signed-in user open this page? Read without tracking: the lists
/// follow their memos, not every change of the data.
fn may_open(st: AppState, page: Page) -> bool {
    st.user.with_untracked(|u| u.as_ref().is_some_and(|u| st.db.with_untracked(|d| opens(u, d, page))))
}

/// The signed-in user's own work list.
fn my_items(st: AppState, today: String) -> Memo<Vec<WorkItem>> {
    Memo::new(move |_| st.user.with(|u| u.as_ref().map(|u| st.db.with(|d| d.my_day(u, &today)))).unwrap_or_default())
}

/// The management exceptions of the signed-in user (none for most roles).
fn exception_items(st: AppState, today: String) -> Memo<Vec<WorkItem>> {
    Memo::new(move |_| {
        st.user
            .with(|u| u.as_ref().filter(|u| u.role.sees_exceptions()).map(|u| st.db.with(|d| d.exceptions(u, &today))))
            .unwrap_or_default()
    })
}

fn total(items: Memo<Vec<WorkItem>>) -> usize {
    items.with(|v| v.iter().map(|i| i.count).sum())
}

/// A record of an item: kind, id, title, detail, and whether the user may open it.
type RecordRow = (EntityKind, Id, String, String, bool);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Mine,
    Exceptions,
}

#[component]
pub fn MyDayPage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let mine = my_items(st, today.clone());
    let exceptions = exception_items(st, today.clone());
    let has_exceptions = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role.sees_exceptions()));
    let tab = RwSignal::new(Tab::Mine);
    let start_here = RwSignal::new(st.user.with_untracked(|u| crate::prefs::effective(u.as_ref()).start == jerp_core::StartPage::MyDay));
    let tab_button = move |which: Tab, label: &'static str, items: Memo<Vec<WorkItem>>| {
        view! {
            <button class=move || if tab.get() == which { "tab active" } else { "tab" } on:click=move |_| tab.set(which)>
                {label}
                {move || { let n = total(items); (n > 0).then(|| view! { <span class="workday-tab-count">{n}</span> }) }}
            </button>
        }
    };
    view! {
        <div class="page workday">
            <PageHeader title="My day" icon="home" subtitle=format!("{}: what waits for you, the most pressing first in each area.", fmt::date(&today))>
                <label class="check">
                    <input type="checkbox" prop:checked=move || start_here.get() on:change=move |ev| {
                        let on = event_target_checked(&ev);
                        start_here.set(on);
                        let mut prefs = st.user.with_untracked(|u| crate::prefs::effective(u.as_ref()));
                        prefs.start = if on { jerp_core::StartPage::MyDay } else { jerp_core::StartPage::Dashboard };
                        crate::prefs::save(st, prefs, || {});
                    }/>
                    <span>"Start on My day"</span>
                </label>
            </PageHeader>
            {has_exceptions.then(|| view! {
                <div class="tabs workday-tabs">
                    {tab_button(Tab::Mine, "My day", mine)}
                    {tab_button(Tab::Exceptions, "Exceptions", exceptions)}
                </div>
            })}
            {move || match tab.get() {
                Tab::Mine => view! { <WorkList items=mine empty="Nothing waits for you today."/> }.into_any(),
                Tab::Exceptions => view! { <WorkList items=exceptions empty="No exceptions: everything is within its limits."/> }.into_any(),
            }}
        </div>
    }
}

/// The items of a list, one card per area.
#[component]
fn WorkList(items: Memo<Vec<WorkItem>>, empty: &'static str) -> impl IntoView {
    // The key of the item whose records are shown.
    let expanded = RwSignal::new(None::<&'static str>);
    let content = move || {
        let all = items.get();
        if all.is_empty() {
            return view! { <Empty icon="check-circle" title="All caught up" text=empty/> }.into_any();
        }
        WorkArea::ALL
            .into_iter()
            .filter_map(|area| {
                let of_area: Vec<WorkItem> = all.iter().filter(|i| i.area == area).cloned().collect();
                if of_area.is_empty() {
                    return None;
                }
                let n: usize = of_area.iter().map(|i| i.count).sum();
                Some(view! {
                    <div class="card workday-area">
                        <div class="card-head">
                            <h3 class="workday-area-title"><Icon name=area_icon(area)/><span>{area.label()}</span></h3>
                            <span class="muted small">{n}</span>
                        </div>
                        <div class="workday-items">
                            {of_area.into_iter().map(|item| view! { <ItemRow item=item expanded=expanded/> }).collect_view()}
                        </div>
                    </div>
                })
            })
            .collect_view()
            .into_any()
    };
    view! { <div class="workday-list">{content}</div> }
}

/// One item: its count and label; a click shows its records (or opens its
/// page when it has none).
#[component]
fn ItemRow(item: WorkItem, expanded: RwSignal<Option<&'static str>>) -> impl IntoView {
    let st = use_app();
    let key = item.key;
    let page = Page::from_slug(item.page).filter(|p| may_open(st, *p));
    let has_records = !item.records.is_empty();
    let more = item.records.len().saturating_sub(MAX_SHOWN);
    let chevron = if has_records { "chevron-down" } else { "chevron-right" };
    // Each record with whether the user may open it.
    let records: Vec<RecordRow> = item
        .records
        .into_iter()
        .take(MAX_SHOWN)
        .map(|r| {
            let open = may_open(st, Page::for_kind(r.kind));
            (r.kind, r.id, r.title, r.detail, open)
        })
        .collect();
    let shown = move || expanded.get() == Some(key);
    let click = move |_| {
        if has_records {
            expanded.update(|e| *e = if *e == Some(key) { None } else { Some(key) });
        } else if let Some(p) = page {
            st.go(p);
        }
    };
    view! {
        <div class=format!("workday-item {}", tone(item.urgency))>
            <button class="workday-head" aria-expanded=move || shown().to_string() on:click=click>
                <span class="workday-count">{item.count}</span>
                <span class="workday-label">{item.label}</span>
                <span class=badge(item.urgency)>{item.urgency.label()}</span>
                <Icon name=chevron/>
            </button>
            {move || shown().then(|| {
                let rows = records
                    .clone()
                    .into_iter()
                    .map(|(kind, id, title, detail, open)| {
                        let text = view! { <span class="li-text">{title}<small class="muted">{detail}</small></span> };
                        if open {
                            view! {
                                <button class="list-item" on:click=move |_| st.open(kind, id)>
                                    {text}
                                    <Icon name="chevron-right"/>
                                </button>
                            }
                            .into_any()
                        } else {
                            view! { <div class="list-item static">{text}</div> }.into_any()
                        }
                    })
                    .collect_view();
                view! {
                    <div class="workday-records">
                        {rows}
                        {(more > 0).then(|| view! { <p class="muted small">{format!("and {more} more")}</p> })}
                        {page.map(|p| view! { <button class="link-btn" on:click=move |_| st.go(p)>"Open the list →"</button> })}
                    </div>
                }
            })}
        </div>
    }
}

/// On the dashboard: the most pressing items of My day and, for those who
/// have them, of the exceptions.
#[component]
pub fn MyDayCard() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let mine = my_items(st, today.clone());
    let exceptions = exception_items(st, today);
    let top = Memo::new(move |_| {
        let mut all: Vec<WorkItem> = mine.get();
        all.extend(exceptions.get());
        // The most pressing first; the order of the areas within the same urgency.
        all.sort_by_key(|i| std::cmp::Reverse(i.urgency));
        all.truncate(5);
        all
    });
    view! {
        <div class="card">
            <div class="card-head">
                <h3>"My day"</h3>
                <button class="link-btn" on:click=move |_| st.go(Page::MyDay)>"Open My day →"</button>
            </div>
            <div class="list">
                {move || {
                    let items = top.get();
                    if items.is_empty() {
                        view! { <p class="muted pad">"Nothing waits for you today."</p> }.into_any()
                    } else {
                        items
                            .into_iter()
                            .map(|i| {
                                let icon = area_icon(i.area);
                                view! {
                                    <button class=format!("list-item workday-mini {}", tone(i.urgency)) on:click=move |_| st.go(Page::MyDay)>
                                        <span class="li-icon"><Icon name=icon/></span>
                                        <span class="li-text">{i.label}</span>
                                        <span class="li-meta">{i.count}</span>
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
