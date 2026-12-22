//! The history of a record: who changed what and when, with the fields a
//! save changed (old → new). Loaded on demand.

use jerp_core::{AuditEntry, EntityKind, Id};
use leptos::prelude::*;

use crate::api;
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

/// Most entries shown at first.
const SHOWN: usize = 20;

#[component]
pub fn History(kind: EntityKind, id: Id) -> impl IntoView {
    let st = use_app();
    let entries = RwSignal::new(None::<Result<Vec<AuditEntry>, String>>);
    let all = RwSignal::new(false);
    let loading = RwSignal::new(false);
    let load = move |_| {
        loading.set(true);
        let gen = api::session_gen();
        leptos::task::spawn_local(async move {
            let here = move || {
                let user = st.user.get_untracked();
                st.db.with_untracked(|d| user.map(|u| d.history_for(&u, kind, id, &d.audit_log)).unwrap_or_default())
            };
            let res = api::history(kind, id, here).await;
            if gen == api::session_gen() {
                // The drawer may be closed by now.
                let _ = entries.try_set(Some(res));
            }
            let _ = loading.try_set(false);
        });
    };
    let list = move || {
        entries.with(|e| match e {
            None if loading.get() => view! { <p class="muted small">"Loading…"</p> }.into_any(),
            None => view! {
                <button class="btn ghost sm" on:click=load><Icon name="history"/><span>"Show history"</span></button>
            }
            .into_any(),
            Some(Err(e)) => view! { <p class="muted small">{e.clone()}</p> }.into_any(),
            Some(Ok(list)) if list.is_empty() => view! { <p class="muted small">"No changes recorded yet (or none you may see)."</p> }.into_any(),
            Some(Ok(list)) => {
                let more = list.len() > SHOWN && !all.get();
                let rows = list
                    .iter()
                    .take(if all.get() { usize::MAX } else { SHOWN })
                    .map(|a| {
                        let changes = a
                            .changes
                            .iter()
                            .map(|c| {
                                let old = if c.old.is_empty() { "—".to_string() } else { c.old.clone() };
                                let new = if c.new.is_empty() { "—".to_string() } else { c.new.clone() };
                                view! {
                                    <li><span class="hist-field">{super::custom::field_label(st, kind, &c.field)}</span>": "
                                        <span class="hist-old">{old}</span>" → "<span class="hist-new">{new}</span></li>
                                }
                            })
                            .collect_view();
                        view! {
                            <div class="hist-entry">
                                <div class="hist-head">
                                    <strong>{a.action.clone()}</strong>
                                    <span class="muted small">{format!("{} · {}", a.user, fmt::datetime(&a.at))}</span>
                                </div>
                                {(!a.details.is_empty()).then(|| view! { <p class="muted small">{a.details.clone()}</p> })}
                                {(!a.changes.is_empty()).then(|| view! { <ul class="hist-changes">{changes}</ul> })}
                            </div>
                        }
                    })
                    .collect_view();
                view! {
                    <div class="hist-list">{rows}</div>
                    {more.then(|| view! { <button class="link-btn" on:click=move |_| all.set(true)>"Show all"</button> })}
                }
                .into_any()
            }
        })
    };
    view! {
        <section class="extra history">
            <h4>"History"</h4>
            {list}
        </section>
    }
}
