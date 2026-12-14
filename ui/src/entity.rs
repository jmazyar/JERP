//! Generic list + form screens, driven by `jerp_core::schema`.
//!
//! Every entity gets: search, status filter chips, sortable columns,
//! paging, CSV export and a slide-in editor with workflow actions.

use jerp_core::money::SumExact;
use jerp_core::{
    meta, schema, totals, Bill, Command, Database, DocLine, EntityKind, Field, FieldKind, Hooks, Id, Invoice,
};
use leptos::prelude::*;
use serde_json::{json, Value};

use crate::actions::{self, ActKind};
use crate::api;
use crate::components::{Avatar, Badge, PageHeader};
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, AppState, Modal};

const PAGE: usize = 25;

// ───────────────────────────── cells ─────────────────────────────

#[derive(Clone, PartialEq, Debug)]
pub enum SortKey {
    Num(f64),
    Text(String),
}

impl SortKey {
    fn cmp_key(&self, other: &SortKey) -> std::cmp::Ordering {
        match (self, other) {
            (SortKey::Num(a), SortKey::Num(b)) => a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal),
            (SortKey::Text(a), SortKey::Text(b)) => a.cmp(b),
            (SortKey::Num(_), SortKey::Text(_)) => std::cmp::Ordering::Less,
            (SortKey::Text(_), SortKey::Num(_)) => std::cmp::Ordering::Greater,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Cell {
    pub text: String,
    pub raw: String,
    pub sort: SortKey,
    pub numeric: bool,
}

impl Cell {
    fn text(t: String) -> Cell {
        Cell { raw: t.clone(), sort: SortKey::Text(t.to_lowercase()), text: t, numeric: false }
    }
    fn num(t: String, x: f64) -> Cell {
        Cell { raw: t.clone(), text: t, sort: SortKey::Num(x), numeric: true }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub id: Id,
    pub value: Value,
    pub cells: Vec<Cell>,
}

pub fn vstr(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

pub fn vnum(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

pub fn vid(v: &Value, key: &str) -> Option<Id> {
    v.get(key).and_then(|x| x.as_u64())
}

fn doc_total(v: &Value) -> f64 {
    let lines: Vec<DocLine> = serde_json::from_value(v.get("lines").cloned().unwrap_or(Value::Null)).unwrap_or_default();
    totals(&lines).2
}

/// Display text and sort key of one cell.
pub fn cell(d: &Database, kind: EntityKind, f: &Field, v: &Value) -> Cell {
    let cur = d.settings.currency.as_str();
    let id = vid(v, "id").unwrap_or(0);
    match &f.kind {
        FieldKind::Money => {
            let x = vnum(v, f.key);
            Cell::num(fmt::money(x, cur), x)
        }
        FieldKind::Number | FieldKind::Integer => {
            let x = vnum(v, f.key);
            Cell::num(fmt::num(x), x)
        }
        FieldKind::Percent => {
            let x = vnum(v, f.key);
            Cell::num(format!("{}%", fmt::num(x)), x)
        }
        FieldKind::Date => {
            let s = vstr(v, f.key);
            Cell { text: if s.is_empty() { "—".into() } else { fmt::date(&s) }, raw: s.clone(), sort: SortKey::Text(s), numeric: false }
        }
        FieldKind::Bool => {
            let b = v.get(f.key).and_then(|x| x.as_bool()).unwrap_or(false);
            Cell::text(if b { "Yes".into() } else { "No".into() })
        }
        FieldKind::Ref(k) => match vid(v, f.key) {
            Some(rid) => Cell::text(d.title_of(*k, rid)),
            None => Cell::text(String::new()),
        },
        FieldKind::Select(_) | FieldKind::Status => {
            let raw = vstr(v, f.key);
            Cell { text: fmt::humanize(&raw), sort: SortKey::Text(raw.clone()), raw, numeric: false }
        }
        FieldKind::Computed => computed(d, kind, f.key, v, id),
        FieldKind::Lines(_) => Cell::text(format!("{} lines", v.get(f.key).and_then(|a| a.as_array()).map(|a| a.len()).unwrap_or(0))),
        _ => Cell::text(vstr(v, f.key)),
    }
}

fn computed(d: &Database, kind: EntityKind, key: &str, v: &Value, id: Id) -> Cell {
    let cur = d.settings.currency.as_str();
    let money = |x: f64| Cell::num(fmt::money(x, cur), x);
    use EntityKind as E;
    match (kind, key) {
        (E::JournalEntry, "total") => {
            let x: f64 = v.get("lines").and_then(|l| l.as_array()).map(|a| a.iter().map(|l| vnum(l, "debit")).sum_exact()).unwrap_or(0.0);
            money(x)
        }
        (_, "total") => money(doc_total(v)),
        (E::Invoice, "open") => money(serde_json::from_value::<Invoice>(v.clone()).map(|i| i.open_amount()).unwrap_or(0.0)),
        (E::Bill, "open") => money(serde_json::from_value::<Bill>(v.clone()).map(|b| b.open_amount()).unwrap_or(0.0)),
        (E::Customer, "balance") => money(d.partner_balance(true, id)),
        (E::Vendor, "balance") => money(d.partner_balance(false, id)),
        (E::Account, "balance") => money(d.account_balance(id, None)),
        (E::Product, "on_hand") => {
            if vstr(v, "kind") == "Service" {
                Cell::num("—".into(), -1.0)
            } else {
                let q = d.on_hand(id, None);
                Cell::num(format!("{} {}", fmt::num(q), vstr(v, "unit")), q)
            }
        }
        (E::Asset, "book_value") => money(vnum(v, "cost") - vnum(v, "accumulated_depreciation")),
        (E::Department, "headcount") => {
            let n = d.employees.iter().filter(|e| e.department_id == Some(id) && e.status != jerp_core::EmployeeStatus::Terminated).count();
            Cell::num(n.to_string(), n as f64)
        }
        (E::Job, "applicants") => {
            let n = d.candidates.iter().filter(|c| c.job_id == Some(id)).count();
            Cell::num(n.to_string(), n as f64)
        }
        (E::Lead, "score") => {
            let score = serde_json::from_value::<jerp_core::Lead>(v.clone()).map(|l| d.lead_score(&l)).unwrap_or(0);
            Cell::num(score.to_string(), score as f64)
        }
        (E::Opportunity, "weighted") => money(vnum(v, "amount") * vnum(v, "probability") / 100.0),
        (E::Campaign, "leads") => {
            let r = d.campaign_results(id);
            Cell::num(format!("{} · {} converted", r.leads, r.converted), r.leads as f64)
        }
        (E::Campaign, "won") => money(d.campaign_results(id).won),
        (E::Campaign, "roi") => match d.campaign_results(id).roi {
            Some(r) => Cell::num(format!("{r:+.0}%"), r),
            None => Cell::num("—".into(), f64::MIN),
        },
        (E::Project, "progress") => {
            let (hours, pct) = d.project_progress(id);
            Cell::num(format!("{pct}% · {} h", fmt::num(hours)), pct)
        }
        (E::Project, "unbilled") => {
            let h = d.unbilled_hours(id);
            Cell::num(format!("{} h · {}", fmt::num(h), fmt::money(h * vnum(v, "hourly_rate"), cur)), h)
        }
        (E::TimeEntry, "billed") => Cell::text(match vid(v, "invoice_id") {
            Some(inv) => d.title_of(E::Invoice, inv),
            None => String::new(),
        }),
        (E::BankTransaction, "matched") => {
            if let Some(p) = vid(v, "payment_id") {
                Cell::text(d.title_of(E::Payment, p))
            } else if let Some(a) = vid(v, "account_id") {
                Cell::text(d.title_of(E::Account, a))
            } else {
                Cell::text(String::new())
            }
        }
        (E::Budget, "actual") => {
            let b: jerp_core::Budget = serde_json::from_value(v.clone()).unwrap_or_default();
            money(d.budget_actual(&b))
        }
        (E::Budget, "used") => {
            let b: jerp_core::Budget = serde_json::from_value(v.clone()).unwrap_or_default();
            let pct = if b.amount > 0.0 { d.budget_actual(&b) / b.amount * 100.0 } else { 0.0 };
            Cell::num(format!("{pct:.0}%"), pct)
        }
        (E::PriceList, "customers") => {
            let n = d.customers.iter().filter(|c| c.price_list_id == Some(id)).count();
            Cell::num(n.to_string(), n as f64)
        }
        (E::Contract, "mrr") => money(serde_json::from_value::<jerp_core::Contract>(v.clone()).map(|c| c.mrr()).unwrap_or(0.0)),
        (E::Quota, "won") | (E::Quota, "attainment") => {
            let year = vstr(v, "year");
            let row = d.quota_rows(&year).into_iter().find(|r| r.quota_id == id).unwrap_or_default();
            if key == "won" {
                money(row.won)
            } else {
                Cell::num(format!("{:.0}%", row.pct), row.pct)
            }
        }
        (E::Candidate, "interview_score") => {
            let sc = d.scorecard(id);
            if sc.interviews == 0 || sc.avg_score == 0.0 {
                Cell::num("—".into(), -1.0)
            } else {
                Cell::num(format!("{:.1} ★ · {}", sc.avg_score, sc.interviews), sc.avg_score)
            }
        }
        (E::Inspection, "defect_rate") => {
            let r = serde_json::from_value::<jerp_core::Inspection>(v.clone()).map(|i| i.defect_rate()).unwrap_or(0.0);
            Cell::num(format!("{r:.1}%"), r)
        }
        _ => Cell::text(String::new()),
    }
}

fn cell_view(c: Cell, f: &Field) -> AnyView {
    let badge = matches!(f.kind, FieldKind::Status | FieldKind::Select(_))
        && matches!(f.key, "status" | "stage" | "kind" | "priority" | "direction" | "role" | "rating");
    if badge {
        let cls = fmt::badge_class(&c.raw);
        return view! { <td><span class=cls>{c.text}</span></td> }.into_any();
    }
    if matches!(f.kind, FieldKind::Bool) {
        let yes = c.raw == "Yes";
        return view! { <td class="center">{if yes { "✓" } else { "" }}</td> }.into_any();
    }
    if c.numeric {
        view! { <td class="num">{c.text}</td> }.into_any()
    } else {
        view! { <td>{c.text}</td> }.into_any()
    }
}

// ───────────────────────────── list page ─────────────────────────────

/// Open a record requested from elsewhere (search, dashboard, links) in
/// this page's drawer. `id == 0` opens a new record with `st.prefill`.
pub fn focus_effect(kind: EntityKind, open: RwSignal<Option<Value>>) {
    let st = use_app();
    Effect::new(move |_| {
        if let Some((k, id)) = st.focus.get() {
            if k == kind {
                st.focus.set(None);
                let v = if id == 0 {
                    let mut v = st.blank(kind);
                    if let Some(Value::Object(pre)) = st.prefill.get_untracked() {
                        for (k, val) in pre {
                            v[k.as_str()] = val;
                        }
                    }
                    Some(v)
                } else {
                    st.db.with_untracked(|d| d.get_value(kind, id))
                };
                st.prefill.set(None);
                open.set(v);
            }
        }
    });
}

#[component]
pub fn EntityPage(kind: EntityKind, #[prop(optional)] hide_header: bool) -> impl IntoView {
    let st = use_app();
    let m = meta(kind);
    let fields = schema(kind);
    let cols: Vec<Field> = fields.iter().filter(|f| f.list).cloned().collect();
    let status_field: Option<Field> = cols.iter().find(|f| matches!(f.key, "status" | "stage")).cloned();
    let has_number = fields.iter().any(|f| matches!(f.key, "number" | "date"));
    let default_sort = if has_number || cols.is_empty() { String::new() } else { cols[0].key.to_string() };

    let query = RwSignal::new(String::new());
    let chip = RwSignal::new(String::new());
    let has_owner = fields.iter().any(|f| f.key == "owner_id");
    let mine = RwSignal::new(false);
    let sort = RwSignal::new((default_sort, true));
    let page_no = RwSignal::new(0usize);
    let open: RwSignal<Option<Value>> = RwSignal::new(None);

    focus_effect(kind, open);

    // All rows with their cells: rebuilt only when the data changes.
    let cols_m = cols.clone();
    let base = Memo::new(move |_| {
        st.db.with(|d| {
            d.list_values(kind)
                .into_iter()
                .map(|v| {
                    let cells: Vec<Cell> = cols_m.iter().map(|f| cell(d, kind, f, &v)).collect();
                    Row { id: vid(&v, "id").unwrap_or(0), value: v, cells }
                })
                .collect::<Vec<Row>>()
        })
    });

    // Search, chip, "mine" and sorting work on the prepared rows.
    let cols_s = cols.clone();
    let sf = status_field.clone();
    let rows = Memo::new(move |_| {
        let q = query.get().trim().to_lowercase();
        let ch = chip.get();
        let (skey, asc) = sort.get();
        let only_me = if mine.get() { st.my_id() } else { None };
        let mut out: Vec<Row> = base.with(|b| {
            b.iter()
                .filter(|r| only_me.is_none() || vid(&r.value, "owner_id") == only_me)
                .filter(|r| match &sf {
                    Some(f) if !ch.is_empty() => vstr(&r.value, f.key) == ch,
                    _ => true,
                })
                .filter(|r| q.is_empty() || r.cells.iter().any(|x| x.text.to_lowercase().contains(&q)))
                .cloned()
                .collect()
        });
        match cols_s.iter().position(|f| f.key == skey) {
            Some(ci) => out.sort_by(|a, b| {
                let o = a.cells[ci].sort.cmp_key(&b.cells[ci].sort);
                if asc { o } else { o.reverse() }
            }),
            None => out.sort_by_key(|r| std::cmp::Reverse(r.id)),
        }
        out
    });

    let sf2 = status_field.clone();
    let chips = Memo::new(move |_| {
        let Some(f) = &sf2 else { return Vec::<String>::new() };
        let mut seen: Vec<String> = base.with(|b| {
            let mut seen: Vec<String> = Vec::new();
            for r in b {
                let s = vstr(&r.value, f.key);
                if !s.is_empty() && !seen.contains(&s) {
                    seen.push(s);
                }
            }
            seen
        });
        if let FieldKind::Select(opts) = &f.kind {
            seen.sort_by_key(|s| opts.iter().position(|o| *o == s.as_str()).unwrap_or(99));
        }
        seen
    });

    let can_edit = st.user.with_untracked(|u| u.as_ref().map(|u| u.role.can(kind.module())).unwrap_or(false));
    let creatable = m.creatable && can_edit;

    let new_click = move |_| open.set(Some(st.blank(kind)));

    let cols_csv = cols.clone();
    let plural = m.plural;
    let export = move |_| {
        let header: Vec<String> = cols_csv.iter().map(|f| fmt::csv_escape(f.label)).collect();
        let mut csv = header.join(",") + "\n";
        rows.with_untracked(|rs| {
            for r in rs {
                let line: Vec<String> = r.cells.iter().map(|c| fmt::csv_escape(&c.text)).collect();
                csv.push_str(&line.join(","));
                csv.push('\n');
            }
        });
        let name = format!("{}-{}.csv", plural.to_lowercase().replace(' ', "-"), api::today());
        leptos::task::spawn_local(async move {
            match api::save_file(&name, &csv, "text/csv").await {
                Ok(msg) => st.toast(true, msg),
                Err(e) => st.toast(false, e),
            }
        });
    };

    let header_cols = cols.clone();
    let head = move || {
        header_cols
            .iter()
            .map(|f| {
                let key = f.key.to_string();
                let key2 = key.clone();
                let key3 = key.clone();
                let numeric = matches!(f.kind, FieldKind::Money | FieldKind::Number | FieldKind::Integer | FieldKind::Percent);
                let arrow = move || {
                    let (k, asc) = sort.get();
                    if k == key2 { if asc { " ↑" } else { " ↓" } } else { "" }
                };
                let aria_sort = move || {
                    let (k, asc) = sort.get();
                    if k != key3 { "none" } else if asc { "ascending" } else { "descending" }
                };
                let label = f.label;
                // The button gives keyboard access (Enter/Space click it);
                // its click bubbles to the th, which also takes mouse clicks
                // on the cell padding.
                view! {
                    <th
                        class={if numeric { "num sortable" } else { "sortable" }}
                        aria-sort=aria_sort
                        on:click=move |_| {
                            let k = key.clone();
                            sort.update(|s| {
                                if s.0 == k { s.1 = !s.1 } else { *s = (k, true) }
                            });
                        }
                    >
                        <button type="button" class="th-sort">
                            {label}
                            <span class="arrow" aria-hidden="true">{arrow}</span>
                        </button>
                    </th>
                }
            })
            .collect_view()
    };

    let body_cols = cols.clone();
    let body = move || {
        let start = page_no.get() * PAGE;
        rows.with(|rs| {
            rs.iter()
                .skip(start)
                .take(PAGE)
                .map(|r| {
                    let v = r.value.clone();
                    let v2 = v.clone();
                    let cells = r.cells.iter().cloned().zip(body_cols.iter()).map(|(c, f)| cell_view(c, f)).collect_view();
                    // Rows open with Enter too, so the list works from the keyboard.
                    view! {
                        <tr class="clickable" tabindex="0"
                            on:click=move |_| open.set(Some(v.clone()))
                            on:keydown=move |ev| if ev.key() == "Enter" { open.set(Some(v2.clone())) }
                        >{cells}</tr>
                    }
                })
                .collect_view()
        })
    };

    let count = move || rows.with(|r| r.len());
    let pages = move || count().div_ceil(PAGE).max(1);
    // Stay on a real page when rows disappear (deleted, filtered by a data change).
    Effect::new(move |_| {
        let last = pages() - 1;
        if page_no.get() > last {
            page_no.set(last);
        }
    });

    let header = (!hide_header).then(move || {
        view! {
            <PageHeader title=m.plural icon=m.icon subtitle=m.description>
                <button class="btn ghost" on:click=export title="Export the current list as CSV">
                    <Icon name="download"/>
                    <span class="hide-sm">"Export"</span>
                </button>
                {creatable.then(|| view! {
                    <button class="btn primary" on:click=new_click>
                        <Icon name="plus"/>
                        <span>"New " {m.singular.to_lowercase()}</span>
                    </button>
                })}
            </PageHeader>
        }
    });

    view! {
        <div class="page">
            {header}
            <div class="card table-card">
                <div class="toolbar">
                    <div class="search">
                        <Icon name="search"/>
                        <input
                            type="search"
                            aria-label={format!("Search {}", m.plural.to_lowercase())}
                            placeholder={format!("Search {}…", m.plural.to_lowercase())}
                            prop:value=move || query.get()
                            on:input=move |ev| {
                                query.set(event_target_value(&ev));
                                page_no.set(0);
                            }
                        />
                    </div>
                    <div class="chips">
                        {move || {
                            let list = chips.get();
                            (!list.is_empty()).then(|| {
                                let all = view! {
                                    <button
                                        class=move || if chip.get().is_empty() { "chip active" } else { "chip" }
                                        on:click=move |_| { chip.set(String::new()); page_no.set(0); }
                                    >"All"</button>
                                };
                                let rest = list
                                    .into_iter()
                                    .map(|s| {
                                        let s2 = s.clone();
                                        let s3 = s.clone();
                                        view! {
                                            <button
                                                class=move || if chip.get() == s2 { "chip active" } else { "chip" }
                                                on:click=move |_| { chip.set(s3.clone()); page_no.set(0); }
                                            >{fmt::humanize(&s)}</button>
                                        }
                                    })
                                    .collect_view();
                                view! { {all}{rest} }
                            })
                        }}
                    </div>
                    {has_owner.then(|| view! {
                        <button
                            class=move || if mine.get() { "chip mine active" } else { "chip mine" }
                            title="Show only records you own"
                            on:click=move |_| { mine.update(|m| *m = !*m); page_no.set(0); }
                        ><Icon name="user"/>"Mine"</button>
                    })}
                    <span class="muted count">{move || match count() { 1 => "1 record".to_string(), n => format!("{n} records") }}</span>
                </div>
                <div class="table-wrap">
                    <table class="table">
                        <thead><tr>{head}</tr></thead>
                        <tbody>{body}</tbody>
                    </table>
                    {move || (count() == 0).then(|| {
                        // Tell an empty list apart from a search or filter that hides everything.
                        let filtered = query.with(|q| !q.trim().is_empty()) || chip.with(|c| !c.is_empty()) || mine.get();
                        let clear = move |_| {
                            query.set(String::new());
                            chip.set(String::new());
                            mine.set(false);
                            page_no.set(0);
                        };
                        view! {
                            <div class="empty small">
                                <div class="empty-icon"><Icon name=m.icon/></div>
                                {if filtered {
                                    view! {
                                        <p class="muted">"No records match your search or filters."</p>
                                        <button class="btn ghost sm" on:click=clear>"Clear filters"</button>
                                    }.into_any()
                                } else if creatable {
                                    view! {
                                        <p class="muted">{format!("No {} yet.", m.plural.to_lowercase())}</p>
                                        <button class="btn primary sm" on:click=new_click><Icon name="plus"/><span>"New " {m.singular.to_lowercase()}</span></button>
                                    }.into_any()
                                } else {
                                    view! { <p class="muted">{format!("No {} yet.", m.plural.to_lowercase())}</p> }.into_any()
                                }}
                            </div>
                        }
                    })}
                </div>
                {move || (pages() > 1).then(|| view! {
                    <div class="pager">
                        <button class="btn ghost sm" aria-label="Previous page" disabled=move || page_no.get() == 0 on:click=move |_| page_no.update(|p| *p = p.saturating_sub(1))>
                            <Icon name="chevron-left"/>
                        </button>
                        <span class="muted">{move || format!("Page {} of {}", page_no.get() + 1, pages())}</span>
                        <button class="btn ghost sm" aria-label="Next page" disabled=move || page_no.get() + 1 >= pages() on:click=move |_| page_no.update(|p| *p += 1)>
                            <Icon name="chevron-right"/>
                        </button>
                    </div>
                })}
            </div>
            <RecordDrawer kind=kind open=open/>
        </div>
    }
}

// ───────────────────────────── drawer ─────────────────────────────

/// Slide-in editor. Shows whenever `open` holds a record.
#[component]
pub fn RecordDrawer(kind: EntityKind, open: RwSignal<Option<Value>>) -> impl IntoView {
    move || open.get().map(|v| view! { <DrawerBody kind=kind v=v open=open/> })
}

fn refresh(st: AppState, open: RwSignal<Option<Value>>, kind: EntityKind, id: Id) {
    open.set(st.db.with_untracked(|d| d.get_value(kind, id)));
}

#[component]
fn DrawerBody(kind: EntityKind, v: Value, open: RwSignal<Option<Value>>) -> impl IntoView {
    let st = use_app();
    let m = meta(kind);
    let id = vid(&v, "id").unwrap_or(0);
    let is_new = id == 0;
    let can_edit = st.user.with_untracked(|u| {
        u.as_ref()
            .map(|u| {
                let people = matches!(kind, EntityKind::Employee | EntityKind::Department | EntityKind::Review);
                u.role.can(kind.module()) && (!people || u.role.manages_people())
            })
            .unwrap_or(false)
    });
    let locked = !is_new && st.db.with_untracked(|d| d.is_locked(kind, id));
    let read_only = locked || !can_edit || !m.creatable;
    let rec = RwSignal::new(v.clone());
    let dialog = NodeRef::<leptos::html::Aside>::new();
    let trap = crate::focus::trap(dialog);
    // The data revision this form was opened at (company server only).
    let base = api::rev();

    // close on Escape
    Effect::new(move |prev: Option<u32>| {
        let n = st.esc.get();
        if prev.is_some() {
            open.set(None);
        }
        n
    });

    let title = if is_new {
        format!("New {}", m.singular.to_lowercase())
    } else {
        let t = st.db.with_untracked(|d| d.title_of(kind, id));
        if t.trim().is_empty() { m.singular.to_string() } else { t }
    };
    let status = ["status", "stage"].iter().find_map(|k| v.get(*k).and_then(|s| s.as_str()).map(|s| s.to_string()));
    let role = st.user.with_untracked(|u| u.as_ref().map(|u| u.role).unwrap_or_default());
    let acts = if is_new || !can_edit { Vec::new() } else { st.db.with_untracked(|d| actions::for_record(kind, &v, d, role)) };
    let deletable = !is_new && !locked && can_edit && m.creatable;

    let save = move |_| {
        let record = rec.get_untracked();
        st.run_from(Some(base), Command::Save { kind, record }, move |out| {
            if let Some(nid) = out.id {
                refresh(st, open, kind, nid);
            }
        });
    };
    let delete = move |_| {
        st.modal.set(Some(Modal::Confirm {
            title: format!("Delete this {}?", m.singular.to_lowercase()),
            message: "This cannot be undone.".into(),
            confirm: "Delete".into(),
            cmd: Command::Delete { kind, id },
            danger: true,
            close: Some(open),
            reopen: None,
        }));
    };

    let form = schema(kind)
        .into_iter()
        .filter(|f| !(is_new && matches!(f.kind, FieldKind::Status | FieldKind::Computed)))
        .map(|f| field_view(f, rec, st, kind, read_only))
        .collect_view();

    let extra = (!is_new).then(|| {
        st.db.with_untracked(|d| {
            let main = extras(kind, id, d, st, open);
            let feed = (kind != EntityKind::Comment).then(|| comments_view(kind, id, d, st, open));
            view! { {main} {feed} }.into_any()
        })
    });

    // Workflow actions reload the record, so unsaved edits would be lost.
    let original = StoredValue::new(v.clone());
    let act_buttons = acts
        .into_iter()
        .map(|a| {
            let cls = if a.primary { "btn primary" } else { "btn ghost" };
            let label = a.label;
            let icon = a.icon;
            let kind_act = a.kind;
            view! {
                <button class=cls disabled=move || st.busy.get() on:click=move |_| {
                    let changes_data = matches!(kind_act, ActKind::Run(_) | ActKind::Confirm { .. } | ActKind::Payment { .. });
                    if changes_data && !read_only && original.with_value(|o| rec.with_untracked(|r| r != o)) {
                        st.toast(false, "Save your changes first".to_string());
                        return;
                    }
                    do_act(st, kind_act.clone(), open, kind, id, base)
                }>
                    <Icon name=icon/>
                    <span>{label}</span>
                </button>
            }
        })
        .collect_view();

    view! {
        <div class="drawer-backdrop" on:click=move |_| open.set(None)></div>
        <aside class="drawer" role="dialog" aria-modal="true" aria-label=title.clone() tabindex="-1" node_ref=dialog on:keydown=trap>
            <header class="drawer-head">
                <span class="drawer-icon"><Icon name=m.icon/></span>
                <div class="drawer-title">
                    <span class="eyebrow">{m.singular}</span>
                    <h2>{title.clone()}</h2>
                </div>
                {status.map(|s| view! { <Badge status=s/> })}
                <button class="icon-btn" title="Close (Esc)" aria-label="Close" on:click=move |_| open.set(None)><Icon name="x"/></button>
            </header>
            {locked.then(|| view! {
                <div class="notice"><Icon name="lock"/>"This record has been processed and is read-only. Use the actions below to continue."</div>
            })}
            <div class="drawer-body">
                <div class="form-grid">{form}</div>
                {extra}
            </div>
            <footer class="drawer-foot">
                <div class="foot-left">{act_buttons}</div>
                <div class="foot-right">
                    {deletable.then(|| view! {
                        <button class="btn ghost danger" on:click=delete><Icon name="trash"/><span class="hide-sm">"Delete"</span></button>
                    })}
                    {(!read_only).then(|| view! {
                        <button class="btn primary" on:click=save disabled=move || st.busy.get()>
                            <Icon name="check"/><span>{if is_new { "Create" } else { "Save" }}</span>
                        </button>
                    })}
                </div>
            </footer>
        </aside>
    }
}

fn do_act(st: AppState, act: ActKind, open: RwSignal<Option<Value>>, kind: EntityKind, id: Id, base: u64) {
    match act {
        // `base`: the panel's data revision (company server refuses stale actions).
        ActKind::Run(cmd) => st.run_from(Some(base), cmd, move |_| refresh(st, open, kind, id)),
        ActKind::Confirm { cmd, title, message, confirm } => st.modal.set(Some(Modal::Confirm {
            title,
            message,
            confirm,
            cmd,
            danger: false,
            close: Some(open),
            reopen: Some((kind, id)),
        })),
        ActKind::Payment { direction, doc_id, number, amount } => st.modal.set(Some(Modal::Payment {
            direction,
            doc_id,
            number,
            open: amount,
            refresh: Some(open),
        })),
        ActKind::Password { user_id, name } => st.modal.set(Some(Modal::Password { user_id, name })),
        ActKind::Print { kind, id } => st.modal.set(Some(Modal::PrintDoc { kind, id })),
        ActKind::Payslip(id) => st.modal.set(Some(Modal::Payslip { id })),
        ActKind::Open { kind, id } => {
            open.set(None);
            st.open(kind, id);
        }
        ActKind::New { kind, prefill } => {
            open.set(None);
            st.open_new(kind, prefill);
        }
        ActKind::Email { candidate } => st.modal.set(Some(Modal::Email { candidate_id: candidate, refresh: Some(open) })),
        ActKind::Reject { candidate, name } => st.modal.set(Some(Modal::Reject { candidate_id: candidate, name, refresh: Some(open) })),
    }
}

// ───────────────────────────── form fields ─────────────────────────────

fn set(rec: RwSignal<Value>, key: &'static str, val: Value) {
    rec.update(|r| r[key] = val);
}

fn parse_num(s: &str) -> f64 {
    s.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0)
}

fn field_view(f: Field, rec: RwSignal<Value>, st: AppState, kind: EntityKind, read_only: bool) -> AnyView {
    let key = f.key;
    let label = f.label;
    let initial = rec.with_untracked(|r| r.get(key).cloned().unwrap_or(Value::Null));
    let disabled = read_only || !f.editable();
    let wide = f.wide || matches!(f.kind, FieldKind::Lines(_) | FieldKind::TextArea);
    let class = if wide { "field wide" } else { "field" };
    let required = f.required && !disabled;

    let input: AnyView = match f.kind.clone() {
        FieldKind::Text | FieldKind::Email | FieldKind::Phone | FieldKind::Url => {
            let ty = match f.kind {
                FieldKind::Email => "email",
                FieldKind::Phone => "tel",
                FieldKind::Url => "url",
                _ => "text",
            };
            let value = initial.as_str().unwrap_or("").to_string();
            view! {
                <input type=ty value=value disabled=disabled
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
                <input type="number" step="1" min="0" value=value disabled=disabled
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
                <input type="number" step=step value=value disabled=disabled class="num"
                    on:input=move |ev| set(rec, key, json!(parse_num(&event_target_value(&ev))))/>
            }
            .into_any()
        }
        FieldKind::Date => {
            let value = initial.as_str().unwrap_or("").to_string();
            view! {
                <input type="date" value=value disabled=disabled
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
            // values set by workflows (e.g. a converted lead) are shown even if not selectable
            let extra = (!cur.is_empty() && !opts.contains(&cur.as_str())).then(|| {
                let c = cur.clone();
                view! { <option value={c.clone()} selected=true>{fmt::humanize(&c)}</option> }
            });
            let options = opts
                .iter()
                .map(|o| view! { <option value={*o} selected={cur == *o}>{fmt::humanize(o)}</option> })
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
            ref_select(opts, cur, disabled, move |val| set(rec, key, val))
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
            view! {
                <div class="readonly">
                    {move || {
                        let v = rec.get();
                        st.db.with(|d| cell(d, kind, &f2, &v).text)
                    }}
                </div>
            }
            .into_any()
        }
        FieldKind::Lines(sub) => lines_editor(key, sub, rec, st, kind, disabled),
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

/// A dropdown for a reference to another record.
fn ref_select(opts: Vec<(Id, String)>, cur: Option<Id>, disabled: bool, on_set: impl Fn(Value) + 'static) -> AnyView {
    let options = opts
        .into_iter()
        .map(|(oid, title)| view! { <option value={oid.to_string()} selected={cur == Some(oid)}>{title}</option> })
        .collect_view();
    view! {
        <select disabled=disabled on:change=move |ev| {
            let s = event_target_value(&ev);
            on_set(s.parse::<u64>().map(|x| json!(x)).unwrap_or(Value::Null));
        }>
            <option value="" selected={cur.is_none()}>"—"</option>
            {options}
        </select>
    }
    .into_any()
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

    let header = sub
        .iter()
        .map(|f| {
            let numeric = matches!(f.kind, FieldKind::Number | FieldKind::Money | FieldKind::Percent);
            view! { <th class={if numeric { "num" } else { "" }}>{f.label}</th> }
        })
        .collect_view();

    let sub_rows = sub.clone();
    let rows = move || {
        let _ = rev.get();
        let n = count.get();
        (0..n)
            .map(|i| line_row(i, key, sub_rows.clone(), rec, st, disabled, purchase, is_doc, rev))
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
    rev: RwSignal<u32>,
) -> impl IntoView {
    let cells = sub
        .into_iter()
        .map(|f| {
            let k = f.key;
            let init = rec.with_untracked(|r| r.get(key).and_then(|a| a.get(i)).and_then(|l| l.get(k)).cloned().unwrap_or(Value::Null));
            let integer = matches!(f.kind, FieldKind::Integer);
            let cell: AnyView = match f.kind {
                FieldKind::Ref(rk) => {
                    let opts = st.db.with_untracked(|d| d.options(rk));
                    let autofill = rk == EntityKind::Product && k == "product_id";
                    ref_select(opts, init.as_u64(), disabled, move |val| {
                        let pid = val.as_u64();
                        rec.update(|r| {
                            r[key][i][k] = val;
                        });
                        if autofill {
                            if let Some(p) = pid.and_then(|p| st.db.with_untracked(|d| d.get::<jerp_core::Product>(p).cloned())) {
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
                                });
                                // Customer price list (sales documents only).
                                if !purchase {
                                    let (cust, date, qty) = rec.with_untracked(|r| {
                                        (vid(r, "customer_id"), vstr(r, "date"), vnum(&r[key][i], "quantity"))
                                    });
                                    let date = if date.is_empty() { api::today() } else { date };
                                    if let Some((price, disc)) = st.db.with_untracked(|d| d.price_for(cust, p.id, qty.max(1.0), &date)) {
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
                                rev.update(|x| *x += 1);
                            }
                        }
                    })
                }
                FieldKind::Select(opts) => {
                    let cur = init.as_str().unwrap_or("").to_string();
                    view! {
                        <select disabled=disabled on:change=move |ev| {
                            let v = event_target_value(&ev);
                            rec.update(|r| r[key][i][k] = Value::String(v));
                        }>
                            {opts.iter().map(|o| {
                                let o = *o;
                                view! { <option value=o selected={o == cur}>{fmt::humanize(o)}</option> }
                            }).collect_view()}
                        </select>
                    }
                    .into_any()
                }
                FieldKind::Bool => {
                    let checked = init.as_bool().unwrap_or(false);
                    view! {
                        <input type="checkbox" class="line-check" checked=checked disabled=disabled
                            on:change=move |ev| {
                                let on = event_target_checked(&ev);
                                rec.update(|r| r[key][i][k] = json!(on));
                            }/>
                    }
                    .into_any()
                }
                FieldKind::Number | FieldKind::Money | FieldKind::Percent | FieldKind::Integer => {
                    let value = init.as_f64().map(fmt::num).map(|s| s.replace(',', "")).unwrap_or_default();
                    view! {
                        <input type="number" step="any" class="num" value=value disabled=disabled
                            on:input=move |ev| {
                                let x = parse_num(&event_target_value(&ev));
                                if integer {
                                    rec.update(|r| r[key][i][k] = json!(x.max(0.0).round() as u64));
                                } else {
                                    rec.update(|r| r[key][i][k] = json!(x));
                                }
                            }/>
                    }
                    .into_any()
                }
                _ => {
                    let value = init.as_str().unwrap_or("").to_string();
                    view! {
                        <input type="text" value=value disabled=disabled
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
            {is_doc.then(|| view! { <td class="num amount">{amount}</td> })}
            <td class="row-actions">
                {(!disabled).then(|| view! {
                    <button class="icon-btn sm" title="Remove line" on:click=remove><Icon name="x"/></button>
                })}
            </td>
        </tr>
    }
}

// ───────────────────────────── extras ─────────────────────────────

/// Helpful related information under the form.
fn extras(kind: EntityKind, id: Id, d: &Database, st: AppState, open: RwSignal<Option<Value>>) -> AnyView {
    let cur = d.settings.currency.clone();
    match kind {
        EntityKind::Customer => {
            let s = Some(id);
            let contacts: Vec<MiniRow> = d
                .contacts
                .iter()
                .filter(|c| c.customer_id == s)
                .map(|c| MiniRow {
                    kind: EntityKind::Contact,
                    id: c.id,
                    text: c.full_name(),
                    meta: if c.primary { format!("{} · primary", c.job_title) } else { c.job_title.clone() },
                    status: String::new(),
                })
                .collect();
            let opps: Vec<MiniRow> = d
                .opportunities
                .iter()
                .filter(|o| o.customer_id == s && !o.stage.is_closed())
                .map(|o| MiniRow {
                    kind: EntityKind::Opportunity,
                    id: o.id,
                    text: o.name.clone(),
                    meta: format!("{} · close {}", fmt::money(o.amount, &cur), fmt::date(&o.close_date)),
                    status: o.stage.to_string(),
                })
                .collect();
            let cases: Vec<MiniRow> = d
                .cases
                .iter()
                .filter(|c| c.customer_id == s && c.is_open())
                .map(|c| MiniRow {
                    kind: EntityKind::Case,
                    id: c.id,
                    text: c.title(),
                    meta: format!("due {}", fmt::date(&c.due_date)),
                    status: c.priority.to_string(),
                })
                .collect();
            let won: f64 = d
                .opportunities
                .iter()
                .filter(|o| o.customer_id == s && o.stage == jerp_core::OppStage::ClosedWon)
                .map(|o| o.amount)
                .sum_exact();
            let pipeline: f64 = d.opportunities.iter().filter(|o| o.customer_id == s && !o.stage.is_closed()).map(|o| o.amount).sum_exact();
            let balance = d.partner_balance(true, id);
            let summary = view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Open pipeline"</span><strong>{fmt::money(pipeline, &cur)}</strong></div>
                    <div><span class="muted small">"Won (all time)"</span><strong>{fmt::money(won, &cur)}</strong></div>
                    <div><span class="muted small">"Open balance"</span><strong>{fmt::money(balance, &cur)}</strong></div>
                </section>
            };
            view! {
                {summary}
                {mini_list("Contacts", contacts, st, open)}
                {mini_list("Open opportunities", opps, st, open)}
                {mini_list("Open cases", cases, st, open)}
                {partner_docs(true, id, d, st)}
                {timeline_view(kind, id, d, st, open)}
            }
            .into_any()
        }
        EntityKind::Contact => {
            let s = Some(id);
            let mut rows: Vec<MiniRow> = d
                .opportunities
                .iter()
                .filter(|o| o.contact_id == s)
                .map(|o| MiniRow {
                    kind: EntityKind::Opportunity,
                    id: o.id,
                    text: o.name.clone(),
                    meta: fmt::money(o.amount, &cur),
                    status: o.stage.to_string(),
                })
                .collect();
            rows.extend(d.cases.iter().filter(|c| c.contact_id == s).map(|c| MiniRow {
                kind: EntityKind::Case,
                id: c.id,
                text: c.title(),
                meta: fmt::date(&c.opened_on),
                status: c.status.to_string(),
            }));
            view! {
                {mini_list("Opportunities and cases", rows, st, open)}
                {timeline_view(kind, id, d, st, open)}
            }
            .into_any()
        }
        EntityKind::Lead => {
            let lead = d.get::<jerp_core::Lead>(id).cloned().unwrap_or_default();
            let score = d.lead_score(&lead);
            let tone = if score >= 70 { "good" } else if score >= 40 { "mid" } else { "low" };
            let mut links: Vec<MiniRow> = Vec::new();
            if let Some(c) = lead.customer_id {
                links.push(MiniRow { kind: EntityKind::Customer, id: c, text: d.title_of(EntityKind::Customer, c), meta: "Account".into(), status: String::new() });
            }
            if let Some(c) = lead.contact_id {
                links.push(MiniRow { kind: EntityKind::Contact, id: c, text: d.title_of(EntityKind::Contact, c), meta: "Contact".into(), status: String::new() });
            }
            if let Some(o) = lead.opportunity_id {
                links.push(MiniRow { kind: EntityKind::Opportunity, id: o, text: d.title_of(EntityKind::Opportunity, o), meta: "Opportunity".into(), status: String::new() });
            }
            view! {
                <section class="extra">
                    <h4>"Lead score " <span class={format!("score {tone}")}>{score.to_string()}</span></h4>
                    <div class="progress"><span style={format!("width:{score}%")}></span></div>
                    <p class="muted small">"Based on rating, source, contact details, estimated value and the number of activities."</p>
                </section>
                {mini_list("Converted into", links, st, open)}
                {timeline_view(kind, id, d, st, open)}
            }
            .into_any()
        }
        EntityKind::Opportunity => {
            let o = d.get::<jerp_core::Opportunity>(id).cloned().unwrap_or_default();
            let mut rows: Vec<MiniRow> = Vec::new();
            if let Some(q) = o.quote_id.and_then(|q| d.get::<jerp_core::SalesOrder>(q)) {
                rows.push(MiniRow {
                    kind: EntityKind::SalesOrder,
                    id: q.id,
                    text: q.number.clone(),
                    meta: format!("{} · {}", fmt::date(&q.date), fmt::money(totals(&q.lines).2, &cur)),
                    status: q.status.to_string(),
                });
            }
            view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Forecast category"</span><strong>{o.stage.forecast_category()}</strong></div>
                    <div><span class="muted small">"Weighted amount"</span><strong>{fmt::money(o.weighted(), &cur)}</strong></div>
                    <div><span class="muted small">"Close date"</span><strong>{fmt::date(&o.close_date)}</strong></div>
                </section>
                {mini_list("Quote", rows, st, open)}
                {timeline_view(kind, id, d, st, open)}
            }
            .into_any()
        }
        EntityKind::Case => {
            let c = d.get::<jerp_core::Case>(id).cloned().unwrap_or_default();
            let today = api::today();
            let (tone, text) = if !c.is_open() {
                let days = jerp_core::util::days_between(&c.opened_on, &c.resolved_on).max(0);
                let met = c.due_date.is_empty() || c.resolved_on <= c.due_date;
                (if met { "good" } else { "low" }, format!("Resolved in {days} days · {}", if met { "within the service level" } else { "service level missed" }))
            } else if c.due_date.is_empty() {
                ("mid", "No deadline".to_string())
            } else {
                let left = jerp_core::util::days_between(&today, &c.due_date);
                match left {
                    l if l < 0 => ("low", format!("Overdue by {} day(s)", -l)),
                    0 => ("mid", "Due today".to_string()),
                    l => ("good", format!("Due in {l} day(s)")),
                }
            };
            view! {
                <section class="extra">
                    <h4>"Service level"</h4>
                    <p><span class={format!("score {tone}")}>{text}</span></p>
                    <p class="muted small">"Deadline by priority: urgent 1 day, high 2, medium 3, low 5."</p>
                </section>
                {mini_list(
                    "Suggested articles",
                    d.article_suggestions(&format!("{} {}", c.subject, c.description), c.product_id, 4)
                        .into_iter()
                        .map(|(aid, t)| MiniRow { kind: EntityKind::Article, id: aid, text: t, meta: "Knowledge base".into(), status: String::new() })
                        .collect(),
                    st,
                    open,
                )}
                {timeline_view(kind, id, d, st, open)}
            }
            .into_any()
        }
        EntityKind::Campaign => {
            let r = d.campaign_results(id);
            let roi = r.roi.map(|x| format!("{x:+.0}%")).unwrap_or_else(|| "—".into());
            view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Leads"</span><strong>{format!("{} ({} converted)", r.leads, r.converted)}</strong></div>
                    <div><span class="muted small">"Opportunities"</span><strong>{r.opportunities.to_string()}</strong></div>
                    <div><span class="muted small">"Open pipeline"</span><strong>{fmt::money(r.pipeline, &cur)}</strong></div>
                    <div><span class="muted small">"Won revenue"</span><strong>{fmt::money(r.won, &cur)}</strong></div>
                    <div><span class="muted small">"ROI"</span><strong>{roi}</strong></div>
                </section>
            }
            .into_any()
        }
        EntityKind::Product => {
            let rows = d
                .warehouses
                .iter()
                .map(|w| (w.name.clone(), d.on_hand(id, Some(w.id))))
                .collect::<Vec<_>>();
            let list = rows
                .into_iter()
                .map(|(n, q)| view! { <div class="mini-row"><span>{n}</span><strong>{fmt::num(q)}</strong></div> })
                .collect_view();
            view! { <section class="extra"><h4>"Stock by warehouse"</h4>{list}</section> }.into_any()
        }
        EntityKind::Vendor => partner_docs(false, id, d, st),
        EntityKind::Employee => {
            let year = api::today()[..4].to_string();
            let entitled = d.get::<jerp_core::Employee>(id).map(|e| e.annual_leave_days).unwrap_or(0.0);
            let taken = d.leave_taken(id, &year);
            let pct = if entitled > 0.0 { (taken / entitled * 100.0).min(100.0) } else { 0.0 };
            let slips = d.payslips.iter().filter(|p| p.employee_id == Some(id)).count();
            let reports = d.employees.iter().filter(|e| e.manager_id == Some(id)).count();
            view! {
                <section class="extra">
                    <h4>"Time off " {year}</h4>
                    <div class="progress"><span style={format!("width:{pct:.0}%")}></span></div>
                    <p class="muted">{format!("{} of {} vacation days used · {} left", fmt::num(taken), fmt::num(entitled), fmt::num(entitled - taken))}</p>
                    <p class="muted">{format!("{slips} payslips · {reports} direct reports")}</p>
                </section>
            }
            .into_any()
        }
        EntityKind::Candidate => {
            let Some(c) = d.get::<jerp_core::Candidate>(id).cloned() else {
                return view! { <span></span> }.into_any();
            };
            let sc = d.scorecard(id);
            let score_view = (sc.interviews > 0).then(|| {
                let crit = sc
                    .criteria
                    .iter()
                    .map(|(name, avg)| {
                        let w = format!("width:{}%", (avg / 5.0 * 100.0).clamp(0.0, 100.0));
                        view! {
                            <div class="crit-row">
                                <span>{name.clone()}</span>
                                <div class="bar-track"><div class="bar-fill" style=w></div></div>
                                <strong>{format!("{avg:.1}")}</strong>
                            </div>
                        }
                    })
                    .collect_view();
                let recs = sc
                    .recommendations
                    .iter()
                    .map(|(r, n)| {
                        let r = r.clone();
                        let cls = if r.to_lowercase().ends_with("yes") { "badge green" } else { "badge red" };
                        view! { <span class=cls>{format!("{r} × {n}")}</span> }
                    })
                    .collect_view();
                view! {
                    <section class="extra">
                        <h4>"Scorecard"<span class="muted">{format!(" · {} interviews · avg {:.1} ★", sc.interviews, sc.avg_score)}</span></h4>
                        {crit}
                        <div class="chips">{recs}</div>
                    </section>
                }
            });
            let answers = (!c.answers.is_empty()).then(|| {
                let rows = c
                    .answers
                    .iter()
                    .map(|a| {
                        let cls = if a.passed { "answer" } else { "answer failed" };
                        let mark = if a.passed { "✓" } else { "✗ knockout" };
                        view! {
                            <div class=cls>
                                <span>{a.question.clone()}</span>
                                <strong>{a.answer.clone()}</strong>
                                <span class="muted small">{mark}</span>
                            </div>
                        }
                    })
                    .collect_view();
                view! { <section class="extra"><h4>"Screening answers"</h4>{rows}</section> }
            });
            let letter = (!c.cover_letter.trim().is_empty()).then(|| {
                let t = c.cover_letter.clone();
                view! { <section class="extra"><h4>"Cover letter"</h4><p class="cover-letter">{t}</p></section> }
            });
            let offers: Vec<MiniRow> = d
                .offers
                .iter()
                .filter(|o| o.candidate_id == Some(id))
                .map(|o| MiniRow {
                    kind: EntityKind::Offer,
                    id: o.id,
                    text: o.number.clone(),
                    meta: format!("{} · start {}", fmt::money(o.salary, &cur), fmt::date(&o.start_date)),
                    status: o.status.to_string(),
                })
                .collect();
            let interviews = d
                .interviews
                .iter()
                .filter(|i| i.candidate_id == Some(id))
                .map(|i| {
                    let who = i.interviewer_id.map(|e| d.title_of(EntityKind::Employee, e)).unwrap_or_default();
                    let iid = i.id;
                    view! {
                        <button class="mini-row link" on:click=move |_| { open.set(None); st.open(EntityKind::Interview, iid); }>
                            <span>{format!("{} · {} {}", fmt::humanize(i.kind.as_str()), fmt::date(&i.date), i.time)}</span>
                            <span class="muted">{who}</span>
                            <span class={fmt::badge_class(i.status.as_str())}>{fmt::humanize(i.status.as_str())}</span>
                            <strong>{crate::components::stars(i.score)}</strong>
                        </button>
                    }
                })
                .collect_view();
            let history = (!c.history.is_empty()).then(|| {
                let n = c.history.len();
                let rows = c
                    .history
                    .iter()
                    .enumerate()
                    .map(|(k, h)| {
                        let next = c.history.get(k + 1).map(|x| x.date.clone()).unwrap_or_else(api::today);
                        let days = jerp_core::util::days_between(&h.date, &next).max(0);
                        let stay = if k + 1 == n && c.stage.as_str() != "Hired" && c.stage.as_str() != "Rejected" {
                            format!("{days} days so far")
                        } else if k + 1 == n {
                            String::new()
                        } else {
                            format!("{days} days")
                        };
                        let by = if h.by.is_empty() { String::new() } else { format!(" · {}", h.by) };
                        view! {
                            <div class="timeline-item">
                                <span class={fmt::badge_class(h.stage.as_str())}>{fmt::humanize(h.stage.as_str())}</span>
                                <span class="muted small">{format!("{}{by}", fmt::date(&h.date))}</span>
                                <span class="muted small">{stay}</span>
                            </div>
                        }
                    })
                    .collect_view();
                view! { <section class="extra"><h4>"Stage history"</h4><div class="timeline">{rows}</div></section> }
            });
            let reason = (c.stage.as_str() == "Rejected" && c.reject_reason.as_str() != "Unspecified").then(|| {
                let r = fmt::humanize(c.reject_reason.as_str());
                view! { <section class="extra"><div class="mini-row"><span>"Disqualified"</span><strong>{r}</strong></div></section> }
            });
            let referral = c.referred_by.map(|e| {
                let who = d.title_of(EntityKind::Employee, e);
                view! { <section class="extra"><div class="mini-row"><span>"Referred by"</span><strong>{who}</strong></div></section> }
            });
            let privacy = c.anonymized.then(|| {
                view! { <div class="notice">"This candidate was anonymized for privacy. Personal data has been removed."</div> }
            });
            view! {
                {privacy}
                {reason}
                {referral}
                {score_view}
                {answers}
                {mini_list("Offers", offers, st, open)}
                <section class="extra"><h4>"Interviews"</h4>{interviews}</section>
                {history}
                {letter}
            }
            .into_any()
        }
        EntityKind::Offer => {
            let Some(o) = d.get::<jerp_core::Offer>(id).cloned() else {
                return view! { <span></span> }.into_any();
            };
            let cand = o.candidate_id;
            let name = cand.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default();
            let steps = ["Draft", "PendingApproval", "Approved", "Sent", "Accepted"];
            let at = steps.iter().position(|s| *s == o.status.as_str());
            let bar = steps
                .iter()
                .enumerate()
                .map(|(k, s)| {
                    let cls = match at {
                        Some(a) if k < a => "stage done",
                        Some(a) if k == a => "stage current",
                        _ => "stage",
                    };
                    view! { <span class=cls>{fmt::humanize(s)}</span> }
                })
                .collect_view();
            let ended = matches!(o.status.as_str(), "Declined" | "Withdrawn").then(|| {
                let t = fmt::humanize(o.status.as_str());
                view! { <div class="notice">{format!("This offer was {}.", t.to_lowercase())}</div> }
            });
            let facts = view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Approved by"</span><strong>{if o.approved_by.is_empty() { "—".to_string() } else { o.approved_by.clone() }}</strong></div>
                    <div><span class="muted small">"Sent"</span><strong>{if o.sent_on.is_empty() { "—".to_string() } else { fmt::date(&o.sent_on) }}</strong></div>
                    <div><span class="muted small">"Answered"</span><strong>{if o.responded_on.is_empty() { "—".to_string() } else { fmt::date(&o.responded_on) }}</strong></div>
                </section>
            };
            let open_cand = cand.map(|c| {
                view! {
                    <button class="mini-row link" on:click=move |_| { open.set(None); st.open(EntityKind::Candidate, c); }>
                        <span>"Candidate"</span><strong>{name}</strong>
                    </button>
                }
            });
            view! {
                {ended}
                <section class="extra"><div class="offer-steps">{bar}</div></section>
                {facts}
                <section class="extra">{open_cand}</section>
            }
            .into_any()
        }
        EntityKind::Job => {
            let list = d
                .recruiting_funnel()
                .into_iter()
                .map(|(stage, _)| {
                    let n = d.candidates.iter().filter(|c| c.job_id == Some(id) && c.stage.as_str() == stage).count();
                    view! { <div class="mini-row"><span>{fmt::humanize(&stage)}</span><strong>{n}</strong></div> }
                })
                .collect_view();
            view! { <section class="extra"><h4>"Candidates by stage"</h4>{list}</section> }.into_any()
        }
        EntityKind::Project => {
            let (hours, pct) = d.project_progress(id);
            let billing = {
                    let unbilled = d.unbilled_hours(id);
                    let rate = d.get::<jerp_core::Project>(id).map(|p| p.hourly_rate).unwrap_or(0.0);
                    let invoices: Vec<MiniRow> = d
                        .invoices
                        .iter()
                        .filter(|i| i.project_id == Some(id))
                        .map(|i| MiniRow {
                            kind: EntityKind::Invoice,
                            id: i.id,
                            text: i.number.clone(),
                            meta: format!("{} · {}", fmt::date(&i.date), fmt::money(i.total(), &cur)),
                            status: i.status.to_string(),
                        })
                        .collect();
                    view! {
                        <section class="extra stats-row">
                            <div><span class="muted small">"Unbilled hours"</span><strong>{fmt::num(unbilled)}</strong></div>
                            <div><span class="muted small">"Unbilled value"</span><strong>{fmt::money(unbilled * rate, &cur)}</strong></div>
                        </section>
                        {mini_list("Invoices", invoices, st, open)}
                    }
                };
            let tasks = d.tasks.iter().filter(|t| t.project_id == Some(id)).count();
            view! {
                <section class="extra">
                    <h4>"Progress"</h4>
                    <div class="progress"><span style={format!("width:{pct:.0}%")}></span></div>
                    <p class="muted">{format!("{pct}% of {tasks} tasks done · {} hours logged", fmt::num(hours))}</p>
                </section>
                {billing}
            }
            .into_any()
        }
        EntityKind::BankTransaction => bank_match_view(id, d, st, open),
        EntityKind::Contract => {
            let c = d.get::<jerp_core::Contract>(id).cloned().unwrap_or_default();
            let rows: Vec<MiniRow> = d
                .invoices
                .iter()
                .filter(|i| i.contract_id == Some(id))
                .rev()
                .map(|i| MiniRow {
                    kind: EntityKind::Invoice,
                    id: i.id,
                    text: i.number.clone(),
                    meta: format!("{} · {}", fmt::date(&i.date), fmt::money(i.total(), &cur)),
                    status: i.status.to_string(),
                })
                .collect();
            let billed = if c.billed_until.is_empty() { "Not billed yet".to_string() } else { fmt::date(&c.billed_until) };
            view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Monthly value"</span><strong>{fmt::money(c.mrr(), &cur)}</strong></div>
                    <div><span class="muted small">"Per year"</span><strong>{fmt::money(c.mrr() * 12.0, &cur)}</strong></div>
                    <div><span class="muted small">"Billed until"</span><strong>{billed}</strong></div>
                    <div><span class="muted small">"Ends"</span><strong>{if c.auto_renew { format!("{} (renews)", fmt::date(&c.end_date)) } else { fmt::date(&c.end_date) }}</strong></div>
                </section>
                {mini_list("Invoices", rows, st, open)}
            }
            .into_any()
        }
        EntityKind::Equipment => {
            let rows: Vec<MiniRow> = d
                .maintenance_orders
                .iter()
                .filter(|m| m.equipment_id == Some(id))
                .rev()
                .take(10)
                .map(|m| MiniRow {
                    kind: EntityKind::MaintenanceOrder,
                    id: m.id,
                    text: format!("{} · {}", m.number, fmt::humanize(m.kind.as_str())),
                    meta: format!("{}{}", fmt::date(if m.completed_on.is_empty() { &m.planned_date } else { &m.completed_on }),
                        if m.cost > 0.0 { format!(" · {}", fmt::money(m.cost, &cur)) } else { String::new() }),
                    status: m.status.to_string(),
                })
                .collect();
            let cost: f64 = d.maintenance_orders.iter().filter(|m| m.equipment_id == Some(id)).map(|m| m.cost).sum_exact();
            view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Maintenance cost (all time)"</span><strong>{fmt::money(cost, &cur)}</strong></div>
                </section>
                {mini_list("Maintenance history", rows, st, open)}
            }
            .into_any()
        }
        EntityKind::Requisition => {
            let r = d.get::<jerp_core::Requisition>(id).cloned().unwrap_or_default();
            let mut rows = Vec::new();
            if let Some(po) = r.purchase_order_id {
                rows.push(MiniRow { kind: EntityKind::PurchaseOrder, id: po, text: d.title_of(EntityKind::PurchaseOrder, po), meta: "Purchase order".into(), status: String::new() });
            }
            let decided = (!r.decided_by.is_empty()).then(|| view! { <p class="muted small">{format!("Decision by {}", r.decided_by)}</p> });
            view! { {decided} {mini_list("Ordered as", rows, st, open)} }.into_any()
        }
        EntityKind::ReturnOrder => {
            let r = d.get::<jerp_core::ReturnOrder>(id).cloned().unwrap_or_default();
            let mut rows = Vec::new();
            if let Some(inv) = r.invoice_id {
                rows.push(MiniRow { kind: EntityKind::Invoice, id: inv, text: d.title_of(EntityKind::Invoice, inv), meta: "Original invoice".into(), status: String::new() });
            }
            if let Some(je) = r.journal_id {
                rows.push(MiniRow { kind: EntityKind::JournalEntry, id: je, text: d.title_of(EntityKind::JournalEntry, je), meta: "Credit note posting".into(), status: String::new() });
            }
            // How the credit was settled (read-only; shown once there is something to show).
            let amounts: Vec<(&str, f64)> = [
                ("Set against invoice", r.credit_applied),
                ("Customer credit", r.customer_credit),
                ("Refunded", r.refunded),
            ]
            .into_iter()
            .filter(|(_, x)| x.abs() > 0.005)
            .collect();
            let settled = (!amounts.is_empty()).then(|| {
                let cells = amounts
                    .into_iter()
                    .map(|(label, x)| view! { <div><span class="muted small">{label}</span><strong>{fmt::money(x, &cur)}</strong></div> })
                    .collect_view();
                view! { <section class="extra stats-row">{cells}</section> }
            });
            view! { {settled} {mini_list("Linked documents", rows, st, open)} }.into_any()
        }
        EntityKind::Budget => {
            let b = d.get::<jerp_core::Budget>(id).cloned().unwrap_or_default();
            let actual = d.budget_actual(&b);
            let pct = if b.amount > 0.0 { actual / b.amount * 100.0 } else { 0.0 };
            let tone = if pct > 100.0 { "low" } else if pct > 85.0 { "mid" } else { "good" };
            view! {
                <section class="extra">
                    <h4>"Used " <span class={format!("score {tone}")}>{format!("{pct:.0}%")}</span></h4>
                    <div class="progress"><span style={format!("width:{:.0}%", pct.min(100.0))}></span></div>
                    <p class="muted">{format!("{} of {} booked in {}", fmt::money(actual, &cur), fmt::money(b.amount, &cur), b.year)}</p>
                </section>
            }
            .into_any()
        }
        _ => view! { <span></span> }.into_any(),
    }
}

/// Match a bank statement line to a payment, or book it to an account.
fn bank_match_view(id: Id, d: &Database, st: AppState, open: RwSignal<Option<Value>>) -> AnyView {
    let Some(t) = d.get::<jerp_core::BankTransaction>(id).cloned() else { return view! { <span></span> }.into_any() };
    if t.status != jerp_core::BankStatus::Unmatched {
        let what = if let Some(p) = t.payment_id {
            format!("Matched to payment {}", d.title_of(EntityKind::Payment, p))
        } else {
            format!("Booked to {}", t.account_id.map(|a| d.title_of(EntityKind::Account, a)).unwrap_or_default())
        };
        return view! {
            <section class="extra">
                <h4>"Reconciled"</h4>
                <p class="muted">{what}</p>
                <button class="btn ghost sm" disabled=move || st.busy.get() on:click=move |_| st.run(Command::UnmatchBank { id }, move |_| refresh(st, open, EntityKind::BankTransaction, id))>
                    <Icon name="rotate"/><span>"Undo"</span>
                </button>
            </section>
        }
        .into_any();
    }
    let cands = d.bank_candidates(id);
    let accounts: Vec<(Id, String)> = d.options(EntityKind::Account);
    let default_acc = d
        .accounts
        .iter()
        .find(|a| a.code == if t.amount < 0.0 { "6800" } else { "4900" })
        .map(|a| a.id);
    let account = RwSignal::new(default_acc);
    let list = if cands.is_empty() {
        view! { <p class="muted small">"No open payments in this direction. Record the payment first, or book the line to an account below."</p> }.into_any()
    } else {
        cands
            .into_iter()
            .map(|(pid, label, exact)| {
                view! {
                    <div class="mini-row">
                        <span>{label}</span>
                        {exact.then(|| view! { <span class="badge green">"Same amount"</span> })}
                        <button class="btn ghost sm" disabled=move || st.busy.get() on:click=move |_| st.run(Command::MatchBank { id, payment_id: pid }, move |_| refresh(st, open, EntityKind::BankTransaction, id))>
                            <Icon name="link"/><span>"Match"</span>
                        </button>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    let book = move |_| match account.get_untracked() {
        Some(a) => st.run(Command::BookBank { id, account_id: a }, move |_| refresh(st, open, EntityKind::BankTransaction, id)),
        None => st.toast(false, "Choose an account first"),
    };
    view! {
        <section class="extra">
            <h4>"Match to a payment"</h4>
            {list}
        </section>
        <section class="extra">
            <h4>"Or book directly"</h4>
            <p class="muted small">"For bank charges, interest or card payments that have no payment record. Posts a journal entry against the bank account."</p>
            <div class="row-inline">
                {ref_select(accounts, default_acc, false, move |v| account.set(v.as_u64()))}
                <button class="btn primary sm" on:click=book disabled=move || st.busy.get()><Icon name="check"/><span>"Book"</span></button>
            </div>
        </section>
    }
    .into_any()
}

/// Comment feed shown under every record.
fn comments_view(kind: EntityKind, id: Id, d: &Database, st: AppState, open: RwSignal<Option<Value>>) -> AnyView {
    let items = d.comments_for(kind, id);
    let me = st.username();
    let admin = st.user.with_untracked(|u| u.as_ref().map(|u| u.role == jerp_core::Role::Admin).unwrap_or(false));
    let text = RwSignal::new(String::new());
    let post = move |_| {
        let body = text.get_untracked();
        if body.trim().is_empty() {
            return;
        }
        let record = json!({"record_kind": kind.as_str(), "record_id": id, "body": body});
        st.run(Command::Save { kind: EntityKind::Comment, record }, move |_| refresh(st, open, kind, id));
    };
    let n = items.len();
    let rows = items
        .into_iter()
        .map(|c| {
            let name = d.user_by_name(&c.author).map(|u| u.full_name.clone()).filter(|n| !n.is_empty()).unwrap_or(c.author.clone());
            let cid = c.id;
            let mine = c.author == me || admin;
            let when = format!("{} {}", fmt::date(c.at.get(..10).unwrap_or("")), c.at.get(11..16).unwrap_or(""));
            view! {
                <div class="comment">
                    <Avatar name=name.clone()/>
                    <div class="comment-body">
                        <div class="comment-head"><strong>{name}</strong><span class="muted small">{when}</span>
                            {mine.then(|| view! {
                                <button class="icon-btn sm" title="Delete comment" aria-label="Delete comment"
                                    on:click=move |_| st.modal.set(Some(Modal::Confirm {
                                        title: "Delete this comment?".into(),
                                        message: "This cannot be undone.".into(),
                                        confirm: "Delete".into(),
                                        cmd: Command::Delete { kind: EntityKind::Comment, id: cid },
                                        danger: true,
                                        // Afterwards show the record the comment was on.
                                        close: Some(open),
                                        reopen: Some((kind, id)),
                                    }))>
                                    <Icon name="trash"/>
                                </button>
                            })}
                        </div>
                        <p>{c.body.clone()}</p>
                    </div>
                </div>
            }
        })
        .collect_view();
    view! {
        <section class="extra comments">
            <h4>"Comments"<span class="muted">{format!(" · {n}")}</span></h4>
            <div class="comment-list">{rows}</div>
            <div class="comment-new">
                <textarea rows="2" aria-label="New comment" placeholder="Write a comment for your colleagues… (use @name to mention someone)"
                    prop:value=move || text.get()
                    on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                <button class="btn primary sm" on:click=post disabled=move || st.busy.get()><Icon name="send"/><span>"Post"</span></button>
            </div>
        </section>
    }
    .into_any()
}

// ───────────────────────────── drawer sections ─────────────────────────────

/// Recent invoices (customers) or bills (vendors) with the open balance.
fn partner_docs(customer: bool, id: Id, d: &Database, st: AppState) -> AnyView {
    let cur = d.settings.currency.clone();
            let docs: Vec<(EntityKind, Id, String, String, f64, String)> = if customer {
                d.invoices
                    .iter()
                    .filter(|i| i.customer_id == Some(id))
                    .rev()
                    .take(8)
                    .map(|i| (EntityKind::Invoice, i.id, i.number.clone(), i.date.clone(), i.total(), i.status.to_string()))
                    .collect()
            } else {
                d.bills
                    .iter()
                    .filter(|b| b.vendor_id == Some(id))
                    .rev()
                    .take(8)
                    .map(|b| (EntityKind::Bill, b.id, b.number.clone(), b.date.clone(), b.total(), b.status.to_string()))
                    .collect()
            };
            let balance = d.partner_balance(customer, id);
            let list = docs
                .into_iter()
                .map(|(k, did, number, date, total, status)| {
                    view! {
                        <button class="mini-row link" on:click=move |_| st.open(k, did)>
                            <span>{number}</span>
                            <span class="muted">{fmt::date(&date)}</span>
                            <span class={fmt::badge_class(&status)}>{fmt::humanize(&status)}</span>
                            <strong>{fmt::money(total, &cur)}</strong>
                        </button>
                    }
                })
                .collect_view();
            let title = if customer { "Recent invoices" } else { "Recent bills" };
            view! {
                <section class="extra">
                    <h4>{title}<span class="muted">" · open balance " {fmt::money(balance, &d.settings.currency)}</span></h4>
                    {list}
                </section>
            }
            .into_any()
}

/// One line in a small related-records list.
struct MiniRow {
    kind: EntityKind,
    id: Id,
    text: String,
    meta: String,
    status: String,
}

fn mini_list(title: &'static str, rows: Vec<MiniRow>, st: AppState, open: RwSignal<Option<Value>>) -> AnyView {
    if rows.is_empty() {
        return view! { <span></span> }.into_any();
    }
    let n = rows.len();
    let list = rows
        .into_iter()
        .map(|r| {
            let (k, rid) = (r.kind, r.id);
            let badge = (!r.status.is_empty()).then(|| view! { <span class={fmt::badge_class(&r.status)}>{fmt::humanize(&r.status)}</span> });
            view! {
                <button class="mini-row link" on:click=move |_| { open.set(None); st.open(k, rid); }>
                    <span>{r.text}</span>
                    <span class="muted">{r.meta}</span>
                    {badge}
                </button>
            }
        })
        .collect_view();
    view! { <section class="extra"><h4>{title}<span class="muted">{format!(" · {n}")}</span></h4>{list}</section> }.into_any()
}

/// The field of an activity that links it to a record of `kind`.
fn link_key(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Customer => "customer_id",
        EntityKind::Contact => "contact_id",
        EntityKind::Lead => "lead_id",
        EntityKind::Opportunity => "opportunity_id",
        _ => "case_id",
    }
}

pub fn activity_icon(kind: jerp_core::ActivityKind) -> &'static str {
    use jerp_core::ActivityKind as K;
    match kind {
        K::Call => "phone",
        K::Email => "mail",
        K::Meeting => "video",
        K::Todo => "check-square",
        K::Note => "file",
    }
}

/// Activity history of a record with a quick "log a call / note / to-do" box.
fn timeline_view(kind: EntityKind, id: Id, d: &Database, st: AppState, open: RwSignal<Option<Value>>) -> AnyView {
    let today = api::today();
    let items = d.timeline(kind, id);
    let log_kind = RwSignal::new("Call".to_string());
    let text = RwSignal::new(String::new());
    let when = RwSignal::new(today.clone());

    let log = move |_| {
        let body = text.get_untracked();
        if body.trim().is_empty() {
            st.toast(false, "Write a few words first");
            return;
        }
        let k = log_kind.get_untracked();
        let planned = matches!(k.as_str(), "Todo" | "Meeting");
        let mut rec = st.blank(EntityKind::Activity);
        rec["kind"] = json!(k);
        rec["notes"] = json!(body);
        rec["date"] = json!(when.get_untracked());
        rec["status"] = json!(if planned { "Open" } else { "Done" });
        rec[link_key(kind)] = json!(id);
        st.run(Command::Save { kind: EntityKind::Activity, record: rec }, move |_| refresh(st, open, kind, id));
    };

    let kinds: [(&'static str, &'static str); 5] =
        [("Call", "phone"), ("Email", "mail"), ("Meeting", "video"), ("Todo", "check-square"), ("Note", "file")];
    let kind_buttons = kinds
        .into_iter()
        .map(|(k, icon)| {
            view! {
                <button type="button" class=move || if log_kind.get() == k { "active" } else { "" } on:click=move |_| log_kind.set(k.to_string())>
                    <Icon name=icon/><span class="hide-sm">{fmt::humanize(k)}</span>
                </button>
            }
        })
        .collect_view();

    let n = items.len();
    let rows = items
        .into_iter()
        .map(|a| {
            let aid = a.id;
            let done = a.status == jerp_core::ActivityStatus::Done;
            let late = !done && !a.date.is_empty() && a.date < today;
            let who = a.owner_id.map(|u| d.title_of(EntityKind::User, u)).unwrap_or_default();
            let mut meta = fmt::date(&a.date);
            if !a.time.is_empty() {
                meta = format!("{meta} {}", a.time);
            }
            if !who.is_empty() {
                meta = format!("{meta} · {who}");
            }
            if late {
                meta = format!("{meta} · overdue");
            }
            let subject = a.subject.clone();
            let notes = if a.notes.trim() == a.subject.trim() { String::new() } else { a.notes.clone() };
            let cls = if late { "tl-item late" } else if done { "tl-item done" } else { "tl-item" };
            let toggle = move |ev: leptos::ev::MouseEvent| {
                ev.stop_propagation();
                let stage = if done { "Open" } else { "Done" };
                st.run(Command::SetStage { kind: EntityKind::Activity, id: aid, stage: stage.into() }, move |_| {
                    refresh(st, open, kind, id)
                });
            };
            view! {
                <div class=cls>
                    <button class="tl-check" title={if done { "Reopen" } else { "Mark as done" }} on:click=toggle>
                        {done.then(|| view! { <Icon name="check"/> })}
                    </button>
                    <span class="tl-icon"><Icon name=activity_icon(a.kind)/></span>
                    <button class="tl-body" on:click=move |_| { open.set(None); st.open(EntityKind::Activity, aid); }>
                        <strong>{subject}</strong>
                        <span class="muted small">{meta}</span>
                        {(!notes.is_empty()).then(|| view! { <span class="small tl-notes">{notes}</span> })}
                    </button>
                </div>
            }
        })
        .collect_view();

    view! {
        <section class="extra activity-feed">
            <h4>"Activity"<span class="muted">{format!(" · {n}")}</span></h4>
            <div class="tl-log">
                <div class="segmented small">{kind_buttons}</div>
                <textarea rows="2" aria-label="Activity notes" placeholder="What happened, or what needs doing?"
                    prop:value=move || text.get()
                    on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                <div class="tl-log-foot">
                    <input type="date" aria-label="Date" prop:value=move || when.get() on:input=move |ev| when.set(event_target_value(&ev))/>
                    <button class="btn primary sm" on:click=log disabled=move || st.busy.get()>
                        <Icon name="plus"/><span>"Log"</span>
                    </button>
                </div>
            </div>
            <div class="tl-list">{rows}</div>
        </section>
    }
    .into_any()
}
