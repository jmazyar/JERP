//! The list page: search, filters, sorting, paging and CSV export.

use jerp_core::{meta, schema, EntityKind, Field, FieldKind, Id, ImportKind};
use leptos::prelude::*;
use serde_json::Value;

use super::cells::{cell, cell_view, vid, vstr, Cell, Row, Sums};
use super::RecordDrawer;
use crate::api;
use crate::components::PageHeader;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, Modal};

const PAGE: usize = 25;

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
pub fn EntityPage(
    kind: EntityKind,
    /// The page around this list has its own header.
    #[prop(optional)]
    hide_header: bool,
    /// Show only records whose field has this value, e.g. `("job_id", 7)`.
    #[prop(optional)]
    only: Option<Signal<Option<(&'static str, Id)>>>,
) -> impl IntoView {
    let st = use_app();
    let m = meta(kind);
    let fields = schema(kind);
    let mut cols: Vec<Field> = fields.iter().filter(|f| f.list).cloned().collect();
    // Fields of your own marked as list columns.
    cols.extend(super::custom::custom_columns(st, kind, false));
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
    // Filters by fields of your own: (key, value).
    let custom_filter = RwSignal::new(Vec::<(String, String)>::new());

    focus_effect(kind, open);

    // All rows with their cells: rebuilt only when the data changes.
    let cols_m = cols.clone();
    let base = Memo::new(move |_| {
        st.db.with(|d| {
            let sums = Sums::new(d, kind);
            d.list_values(kind)
                .into_iter()
                .map(|v| {
                    // Fields of your own are read as `custom.<key>`.
                    let flat = jerp_core::custom_fields::flatten(d, kind, &v);
                    let shown = flat.as_ref().unwrap_or(&v);
                    let cells: Vec<Cell> = cols_m.iter().map(|f| cell(d, &sums, kind, f, shown)).collect();
                    let mut search = cells.iter().map(|c| c.text.to_lowercase()).collect::<Vec<_>>().join("\n");
                    search.push('\n');
                    search.push_str(&jerp_core::custom_fields::search_text(d, kind, &v));
                    Row { id: vid(&v, "id").unwrap_or(0), value: v, cells, search }
                })
                .collect::<Vec<Row>>()
        })
    });

    // Search, chip, "mine" and sorting pick from the prepared rows (positions in `base`).
    let cols_s = cols.clone();
    let sf = status_field.clone();
    let rows = Memo::new(move |_| {
        let q = query.get().trim().to_lowercase();
        let ch = chip.get();
        let (skey, asc) = sort.get();
        let only_me = if mine.get() { st.my_id() } else { None };
        let only = only.and_then(|o| o.get());
        base.with(|b| {
            let mut out: Vec<usize> = b
                .iter()
                .enumerate()
                .filter(|(_, r)| only.is_none_or(|(key, id)| vid(&r.value, key) == Some(id)))
                .filter(|(_, r)| only_me.is_none() || vid(&r.value, "owner_id") == only_me)
                .filter(|(_, r)| match &sf {
                    Some(f) if !ch.is_empty() => vstr(&r.value, f.key) == ch,
                    _ => true,
                })
                .filter(|(_, r)| q.is_empty() || r.search.contains(&q))
                .filter(|(_, r)| custom_filter.with(|cf| super::custom::passes(&r.value, cf)))
                .map(|(i, _)| i)
                .collect();
            match cols_s.iter().position(|f| f.key == skey) {
                Some(ci) => out.sort_by(|x, y| {
                    let o = b[*x].cells[ci].sort.cmp_key(&b[*y].cells[ci].sort);
                    if asc { o } else { o.reverse() }
                }),
                None => out.sort_by_key(|i| std::cmp::Reverse(b[*i].id)),
            }
            out
        })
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

    let creatable = m.creatable && st.can_edit(kind);

    let new_click = move |_| open.set(Some(st.blank(kind)));

    // Bringing records over from a previous system (see data_import.rs).
    let role = st.user.with_untracked(|u| u.as_ref().map(|u| u.role));
    let importable = ImportKind::for_entity(kind).iter().copied().find(|k| st.can_edit(kind) && role.is_some_and(|r| k.allowed(r)));

    let cols_csv = cols.clone();
    let plural = m.plural;
    let export = move |_| {
        let header: Vec<String> = cols_csv.iter().map(|f| fmt::csv_text(f.label)).collect();
        let semicolon = st.db.with_untracked(|d| d.settings.csv_semicolon);
        let csv = base.with_untracked(|b| {
            rows.with_untracked(|rs| {
                // The fields of your own that are not columns come last.
                let values: Vec<&Value> = rs.iter().map(|i| &b[*i].value).collect();
                let (more, extra) = super::custom::csv_extra(st, kind, &cols_csv, &values);
                let header: Vec<String> = header.iter().cloned().chain(more).collect();
                let lines = rs.iter().zip(extra).map(|(i, more)| b[*i].cells.iter().zip(&cols_csv).map(|(c, f)| c.csv(f)).chain(more).collect());
                fmt::csv(&header, lines, semicolon)
            })
        });
        let name = format!("{}-{}.csv", plural.to_lowercase().replace(' ', "-"), api::today());
        st.save_file(name, csv, "text/csv");
    };
    let export2 = export.clone();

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
        base.with(|b| rows.with(|rs| {
            rs.iter()
                .skip(start)
                .take(PAGE)
                .filter_map(|i| b.get(*i))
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
        }))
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
                <button class="btn ghost" aria-label="Export" on:click=export title="Export the current list as CSV">
                    <Icon name="download"/>
                    <span class="hide-sm">"Export"</span>
                </button>
                {importable.map(|k| view! {
                    <button class="btn ghost" aria-label="Import" title="Import from a CSV file, for example from your previous system" on:click=move |_| st.modal.set(Some(Modal::Import { kind: k }))>
                        <Icon name="upload"/>
                        <span class="hide-sm">"Import"</span>
                    </button>
                })}
                {(kind == EntityKind::Bill && creatable).then(|| crate::einvoice::import_button(st))}
                {(kind == EntityKind::ExpenseClaim).then(|| crate::pages::ops::pay_claims_button(st))}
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
                                        aria-pressed=move || if chip.get().is_empty() { "true" } else { "false" }
                                        on:click=move |_| { chip.set(String::new()); page_no.set(0); }
                                    >"All"</button>
                                };
                                let rest = list
                                    .into_iter()
                                    .map(|s| {
                                        let s2 = s.clone();
                                        let s3 = s.clone();
                                        let s4 = s.clone();
                                        // Deals: the company's names of the pipeline stages.
                                        let label = if kind == EntityKind::Opportunity { st.db.with_untracked(|d| d.stage_name(&s)) } else { fmt::humanize(&s) };
                                        view! {
                                            <button
                                                class=move || if chip.with(|c| *c == s2) { "chip active" } else { "chip" }
                                                aria-pressed=move || if chip.with(|c| *c == s4) { "true" } else { "false" }
                                                on:click=move |_| { chip.set(s3.clone()); page_no.set(0); }
                                            >{label}</button>
                                        }
                                    })
                                    .collect_view();
                                view! { {all}{rest} }
                            })
                        }}
                    </div>
                    {super::custom::filter_view(st, kind, custom_filter, page_no)}
                    {has_owner.then(|| view! {
                        <button
                            class=move || if mine.get() { "chip mine active" } else { "chip mine" }
                            aria-pressed=move || if mine.get() { "true" } else { "false" }
                            title="Show only records you own"
                            on:click=move |_| { mine.update(|m| *m = !*m); page_no.set(0); }
                        ><Icon name="user"/>"Mine"</button>
                    })}
                    <span class="muted count">{move || fmt::count(count(), "record", "records")}</span>
                    {hide_header.then(move || view! {
                        <button class="btn ghost sm" aria-label="Export" on:click=export2 title="Export the current list as CSV">
                            <Icon name="download"/><span class="hide-sm">"Export"</span>
                        </button>
                    })}
                </div>
                <div class="table-wrap">
                    <table class="table">
                        <thead><tr>{head}</tr></thead>
                        <tbody>{body}</tbody>
                    </table>
                    {move || (count() == 0).then(|| {
                        // Tell an empty list apart from a search or filter that hides everything.
                        let filtered = query.with(|q| !q.trim().is_empty()) || chip.with(|c| !c.is_empty()) || mine.get() || custom_filter.with(|f| !f.is_empty());
                        let clear = move |_| {
                            query.set(String::new());
                            chip.set(String::new());
                            mine.set(false);
                            custom_filter.set(Vec::new());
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
