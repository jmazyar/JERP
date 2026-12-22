//! Server console (company server, administrators only): health, activity,
//! signed-in users, backups, recent events and settings.

use std::sync::Arc;
use std::time::Duration;

use leptos::prelude::*;

use crate::admin_api::{self, BackupInfo, EventInfo, SessionInfo, StatusReply};
use crate::api;
use crate::components::{Avatar, Empty, Kpi, PageHeader};
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, Modal, Page};

/// The server's clock (start + uptime), so ages need no matching time zones.
fn server_now_ms(s: &StatusReply) -> Option<f64> {
    fmt::time_ms(&s.started_at).map(|t| t + s.uptime_seconds as f64 * 1000.0)
}

/// "Emma Stone" (or "Emma Stone (emma)" with `with_username`); the username
/// when there is no full name.
fn display_name(s: &SessionInfo, with_username: bool) -> String {
    match s.full_name.trim() {
        "" => s.username.clone(),
        full if with_username => format!("{full} ({})", s.username),
        full => full.to_string(),
    }
}

/// Store a fresh reply, notifying the page only when it changed: re-drawing
/// an unchanged table every 10 s would take the keyboard focus away.
fn put<T: PartialEq + Send + Sync + 'static>(sig: RwSignal<Option<T>>, value: T) {
    sig.maybe_update(|v| {
        let changed = v.as_ref() != Some(&value);
        if changed {
            *v = Some(value);
        }
        changed
    });
}

#[component]
pub fn ServerConsole() -> impl IntoView {
    let st = use_app();
    let status = RwSignal::new(None::<StatusReply>);
    let sessions = RwSignal::new(None::<Vec<SessionInfo>>);
    let backups = RwSignal::new(None::<Vec<BackupInfo>>);
    let events = RwSignal::new(None::<Vec<EventInfo>>);
    // The last refresh failed: why (the figures shown are older).
    let error = RwSignal::new(None::<String>);
    let all_events = RwSignal::new(false);
    // The action in progress ("create", "verify:<name>", …), to disable buttons.
    let working = RwSignal::new(None::<String>);
    let refreshing = RwSignal::new(false);

    // After an await the page may be gone: only write to its signals (never
    // read them), and drop replies that arrived after a sign-out.
    let refresh = move || {
        if refreshing.try_get_untracked() != Some(false) {
            return;
        }
        refreshing.set(true);
        let gen = api::session_gen();
        leptos::task::spawn_local(async move {
            let (a, b, c, d) = (admin_api::status().await, admin_api::sessions().await, admin_api::backups().await, admin_api::events().await);
            refreshing.set(false);
            if gen != api::session_gen() {
                return;
            }
            // Store every reply that came; remember the first error.
            let failure = a.map(|v| put(status, v)).err()
                .or(b.map(|v| put(sessions, v)).err())
                .or(c.map(|v| put(backups, v)).err())
                .or(d.map(|v| put(events, v)).err());
            match failure {
                Some(e) if api::session_expired(&e) => st.fail(e),
                f => error.set(f),
            }
        });
    };
    refresh();
    // Every 10 s while the page is open.
    if let Ok(h) = set_interval_with_handle(refresh, Duration::from_secs(10)) {
        on_cleanup(move || h.clear());
    }

    let is_working = move |key: &str| working.with(|w| w.as_deref() == Some(key));
    let busy = move || working.with(|w| w.is_some());
    // One action at a time: marks the action's button and returns the
    // session generation to check once the reply is in (None: busy).
    let begin = move |key: String| -> Option<u64> {
        if working.try_get_untracked().flatten().is_some() {
            return None;
        }
        working.set(Some(key));
        Some(api::session_gen())
    };
    let finish = move |gen: u64| {
        working.set(None);
        gen == api::session_gen()
    };

    // ── actions ──
    let create_backup = move |_| {
        let Some(gen) = begin("create".into()) else { return };
        leptos::task::spawn_local(async move {
            let res = admin_api::create_backup("Manual").await;
            if !finish(gen) {
                return;
            }
            match res {
                Ok(b) => {
                    st.toast(true, format!("Backup created: {}", b.name));
                    backups.update(|list| {
                        if let Some(list) = list {
                            list.retain(|x| x.name != b.name);
                            list.insert(0, b);
                        }
                    });
                    refresh();
                }
                Err(e) => st.fail(e),
            }
        });
    };
    let verify = move |name: String| {
        let Some(gen) = begin(format!("verify:{name}")) else { return };
        leptos::task::spawn_local(async move {
            let res = admin_api::verify_backup(&name).await;
            if !finish(gen) {
                return;
            }
            match res {
                Ok(v) => {
                    let msg = if v.message.is_empty() { format!("{} checked", fmt::count(v.records as usize, "record", "records")) } else { v.message };
                    st.toast(v.ok, if v.ok { format!("Backup is readable: {msg}") } else { format!("Backup check failed: {msg}") });
                    refresh();
                }
                Err(e) => st.fail(e),
            }
        });
    };
    let download = move |name: String| {
        let Some(gen) = begin(format!("download:{name}")) else { return };
        leptos::task::spawn_local(async move {
            let file = name.trim_end_matches(".gz");
            let file = if file.ends_with(".json") { file.to_string() } else { format!("{file}.json") };
            let saved = match admin_api::download_backup(&name).await {
                Ok(text) if gen == api::session_gen() => api::save_file(&file, &text, "application/json").await,
                other => other,
            };
            if !finish(gen) {
                return;
            }
            match saved {
                Ok(m) => st.toast(true, m),
                Err(e) => st.fail(e),
            }
        });
    };
    let restore = move |b: BackupInfo| {
        let name = b.name.clone();
        let action = Arc::new(move || {
            let name = name.clone();
            let Some(gen) = begin(format!("restore:{name}")) else { return };
            leptos::task::spawn_local(async move {
                let res = admin_api::restore_backup(&name).await;
                if !finish(gen) {
                    return;
                }
                match res {
                    Ok(r) => {
                        let safety = if r.checkpoint.is_empty() { String::new() } else { format!(" A safety copy was saved as {}.", r.checkpoint) };
                        st.toast(true, format!("{}{safety}", r.message));
                        // A restore ends every session, this one too.
                        st.session_ended("The backup was restored. Please sign in again.");
                    }
                    Err(e) => st.fail(e),
                }
            });
        });
        st.modal.set(Some(Modal::Ask {
            title: "Restore this backup?".into(),
            message: format!(
                "All company data is replaced with the backup from {} ({}). A safety copy of the current data is written first, \
                 so you can go back. Everyone, you included, is signed out and needs to sign in again.",
                fmt::datetime(&b.at),
                b.name
            ),
            confirm: "Restore backup".into(),
            danger: true,
            action,
        }));
    };
    let end_session = move |s: SessionInfo| {
        let id = s.id.clone();
        let action = Arc::new(move || {
            let id = id.clone();
            let Some(gen) = begin(format!("end:{id}")) else { return };
            leptos::task::spawn_local(async move {
                let res = admin_api::end_session(&id).await;
                if !finish(gen) {
                    return;
                }
                match res {
                    Ok(()) => {
                        st.toast(true, "Signed out");
                        sessions.update(|l| {
                            if let Some(l) = l {
                                l.retain(|x| x.id != id);
                            }
                        });
                    }
                    Err(e) => st.fail(e),
                }
            });
        });
        st.modal.set(Some(Modal::Ask {
            title: "Sign this user out?".into(),
            message: format!(
                "{} is signed out on that device straight away. Changes not yet saved there are lost; they can sign in again.",
                display_name(&s, true)
            ),
            confirm: "Sign out".into(),
            danger: true,
            action,
        }));
    };

    // ── sections ──
    let not_loaded = move || if error.with(|e| e.is_some()) { "Not available right now." } else { "Loading…" };
    let health = move || {
        status.with(|s| {
            let Some(s) = s.as_ref() else {
                return match error.get() {
                    Some(e) => view! { <div class="card"><Empty icon="alert" title="Status not available" text=e/></div> }.into_any(),
                    None => view! { <div class="card"><div class="empty small"><div class="spinner"></div></div></div> }.into_any(),
                };
            };
            let reachable = s.database.reachable;
            let maintenance = s.database.maintenance.clone().filter(|m| !m.is_empty());
            view! {
                <div class="card">
                    <div class="card-head">
                        <h3>"Health"</h3>
                        {move || error.get().is_some().then(|| view! { <span class="badge red">"Not updating"</span> })}
                    </div>
                    {move || error.get().map(|e| view! { <div class="notice flush"><Icon name="alert"/><span>{e}</span></div> })}
                    {maintenance.clone().map(|m| view! { <div class="notice flush"><Icon name="tool"/><span>"Maintenance: " {m}</span></div> })}
                    <div class="health-grid">
                        <div class="health-item">
                            <span class="muted small">"Database"</span>
                            {if reachable {
                                view! { <span class="badge green">"Reachable"</span> }.into_any()
                            } else {
                                view! { <span class="badge red">"Not reachable"</span> }.into_any()
                            }}
                        </div>
                        <div class="health-item">
                            <span class="muted small">"Maintenance"</span>
                            {if maintenance.is_some() {
                                view! { <span class="badge amber">"On"</span> }.into_any()
                            } else {
                                view! { <span class="badge green">"Off"</span> }.into_any()
                            }}
                        </div>
                        <div class="health-item"><span class="muted small">"Version"</span><strong>{format!("{} · schema {}", s.version, s.schema_version)}</strong></div>
                        <div class="health-item"><span class="muted small">"Mode"</span><strong>{fmt::humanize(&s.mode)}</strong></div>
                        <div class="health-item"><span class="muted small">"Uptime"</span><strong title=fmt::datetime(&s.started_at)>{fmt::duration(s.uptime_seconds)}</strong></div>
                        <div class="health-item"><span class="muted small">"Data revision"</span><strong class="mono">{s.revision.to_string()}</strong></div>
                        <div class="health-item"><span class="muted small">"Records"</span><strong>{fmt::group(s.records as f64, 0)}</strong></div>
                        <div class="health-item">
                            <span class="muted small">"Last backup"</span>
                            {match &s.last_backup {
                                Some(b) => {
                                    let cls = if b.age_hours > 26.0 { "badge amber" } else { "badge green" };
                                    view! { <span class=cls title=b.name.clone()>{fmt::ago(b.age_hours * 3_600_000.0)}</span> }.into_any()
                                }
                                None => view! { <span class="badge amber">"None yet"</span> }.into_any(),
                            }}
                        </div>
                    </div>
                </div>
            }
            .into_any()
        })
    };

    let kpis = move || {
        status.with(|s| {
            s.as_ref().map(|s| {
                let c = &s.commands;
                view! {
                    <div class="kpi-grid compact">
                        <Kpi label="Signed-in users" value=s.sessions.to_string() icon="users" tone="violet"/>
                        <Kpi label="Commands OK" value=fmt::group(c.ok as f64, 0) icon="check-circle" tone="green" sub="since start"/>
                        <Kpi label="Conflicts" value=c.conflict.to_string() icon="arrows" tone={if c.conflict > 0 { "amber" } else { "teal" }} sub="changed by a colleague first"/>
                        <Kpi label="Refused" value=c.refused.to_string() icon="ban" tone={if c.refused > 0 { "amber" } else { "teal" }} sub="rules or permissions"/>
                        <Kpi label="Failed" value=c.failed.to_string() icon="alert" tone={if c.failed > 0 { "rose" } else { "green" }} sub="server errors"/>
                        <Kpi label="Response time (p95)" value=format!("{:.0} ms", c.p95_ms) icon="activity" tone="blue"/>
                        <Kpi label="Failed sign-ins" value=s.sign_ins.failed.to_string() icon="lock" tone={if s.sign_ins.failed > 0 { "amber" } else { "teal" }} sub=format!("{} successful", s.sign_ins.ok)/>
                    </div>
                }
            })
        })
    };

    let integrity_summary = move || {
        status.with(|s| {
            let Some(s) = s.as_ref() else {
                return view! { <p class="muted">"Loading…"</p> }.into_any();
            };
            let Some(i) = &s.integrity else {
                return view! { <p class="muted">"Not checked yet. The server checks every 30 minutes."</p> }.into_any();
            };
            let ago = match (fmt::time_ms(&i.checked_at), server_now_ms(s)) {
                (Some(at), Some(now)) => fmt::ago(now - at),
                _ => fmt::datetime(&i.checked_at),
            };
            let (tone, text) = if i.critical > 0 {
                ("bad", format!("✕ {} critical", i.critical))
            } else if i.warning > 0 {
                ("warn", format!("⚠ {} warning{}", i.warning, if i.warning == 1 { "" } else { "s" }))
            } else {
                ("ok", "✓ Healthy".to_string())
            };
            view! {
                <div class="integrity-summary">
                    <span class=format!("health {tone}")>{text}</span>
                    <span class="muted small">{format!("{} critical · {} warnings · {} notes · checked {ago}", i.critical, i.warning, i.info)}</span>
                </div>
            }
            .into_any()
        })
    };
    let integrity = view! {
        <div class="card">
            <div class="card-head">
                <h3>"Data integrity"</h3>
                <button class="btn ghost sm" on:click=move |_| st.go(Page::Integrity)>
                    <span>"Open Data integrity"</span><Icon name="arrow-right"/>
                </button>
            </div>
            {integrity_summary}
        </div>
    };

    let sessions_card = move || {
        let rows = move || match sessions.get() {
            None => view! { <tr><td colspan="5" class="table-empty">{not_loaded}</td></tr> }.into_any(),
            Some(list) if list.is_empty() => view! { <tr><td colspan="5" class="table-empty">"Nobody is signed in."</td></tr> }.into_any(),
            Some(list) => list
                .into_iter()
                .map(|s| {
                    let name = display_name(&s, false);
                    let action = if s.current {
                        view! { <span class="badge violet">"This session"</span> }.into_any()
                    } else {
                        let (s2, label) = (s.clone(), format!("Sign out {name}"));
                        view! {
                            <button class="btn ghost sm" disabled=busy aria-label=label on:click=move |_| end_session(s2.clone())>
                                <Icon name="logout"/><span>"Sign out"</span>
                            </button>
                        }
                        .into_any()
                    };
                    view! {
                        <tr>
                            <td>
                                <div class="row-inline">
                                    <Avatar name=name.clone() small=true/>
                                    <div><strong>{name}</strong><span class="cell-sub">{s.username.clone()}</span></div>
                                </div>
                            </td>
                            <td>{fmt::humanize(&s.role)}</td>
                            <td>{if s.idle_seconds < 60 { "Active now".to_string() } else { format!("Idle {}", fmt::duration(s.idle_seconds)) }}</td>
                            <td class="mono small muted">{s.id.clone()}</td>
                            <td><div class="cell-actions">{action}</div></td>
                        </tr>
                    }
                })
                .collect_view()
                .into_any(),
        };
        view! {
            <div class="card table-card">
                <div class="card-head">
                    <h3>"Signed-in users"</h3>
                    <span class="muted small">{move || sessions.with(|s| s.as_ref().map(|s| format!("{} session{}", s.len(), if s.len() == 1 { "" } else { "s" })).unwrap_or_default())}</span>
                </div>
                <div class="table-wrap">
                    <table class="table sessions">
                        <thead><tr><th>"User"</th><th>"Role"</th><th>"Activity"</th><th>"Session"</th><th></th></tr></thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
            </div>
        }
    };

    let backups_card = move || {
        let rows = move || match backups.get() {
            None => view! { <tr><td colspan="7" class="table-empty">{not_loaded}</td></tr> }.into_any(),
            Some(list) if list.is_empty() => {
                view! { <tr><td colspan="7" class="table-empty">"No backups yet. Create one now."</td></tr> }.into_any()
            }
            Some(list) => list
                .into_iter()
                .map(|b| {
                    let export = b.is_export();
                    let verified = match &b.verified {
                        None if export => view! { <span class="badge gray">"Not verified"</span> }.into_any(),
                        None => view! { <span class="muted">"—"</span> }.into_any(),
                        Some(v) if v.ok => view! { <span class="badge green" title=format!("{} · {}", fmt::datetime(&v.at), v.message)>"Verified"</span> }.into_any(),
                        Some(v) => view! { <span class="badge red" title=format!("{} · {}", fmt::datetime(&v.at), v.message)>"Failed"</span> }.into_any(),
                    };
                    let actions = if export {
                        let (n1, n2, n3, b2) = (b.name.clone(), b.name.clone(), b.name.clone(), b.clone());
                        let (k1, k2) = (format!("verify:{}", b.name), format!("download:{}", b.name));
                        view! {
                            <div class="cell-actions">
                                <button class="btn ghost sm" disabled=busy title="Read the backup in isolation and check it" on:click=move |_| verify(n1.clone())>
                                    <Icon name="badge-check"/><span>{move || if is_working(&k1) { "Verifying…" } else { "Verify" }}</span>
                                </button>
                                <button class="btn ghost sm" disabled=busy on:click=move |_| download(n2.clone())>
                                    <Icon name="download"/><span>{move || if is_working(&k2) { "Downloading…" } else { "Download" }}</span>
                                </button>
                                <button class="btn danger sm" disabled=busy title=format!("Restore {n3}") on:click=move |_| restore(b2.clone())>
                                    <Icon name="rotate"/><span>"Restore"</span>
                                </button>
                            </div>
                        }
                        .into_any()
                    } else {
                        view! { <span class="muted small" title="Database dumps are restored with the documented manual procedure">"Manual restore"</span> }.into_any()
                    };
                    view! {
                        <tr>
                            <td class="mono small">{b.name.clone()}</td>
                            <td><span class={if export { "badge blue" } else { "badge violet" }}>{if export { "Export" } else { "Database" }}</span></td>
                            <td class="num">{fmt::bytes(b.size)}</td>
                            <td>{fmt::datetime(&b.at)}</td>
                            <td>{if b.note.is_empty() { "—".to_string() } else { b.note.clone() }}</td>
                            <td>{verified}</td>
                            <td>{actions}</td>
                        </tr>
                    }
                })
                .collect_view()
                .into_any(),
        };
        view! {
            <div class="card table-card">
                <div class="card-head">
                    <h3>"Backups"</h3>
                    <button class="btn primary sm" disabled=busy on:click=create_backup>
                        <Icon name="plus"/><span>{move || if is_working("create") { "Creating…" } else { "Create backup now" }}</span>
                    </button>
                </div>
                <div class="table-wrap">
                    <table class="table backups">
                        <thead><tr><th>"Name"</th><th>"Kind"</th><th class="num">"Size"</th><th>"Date"</th><th>"Note"</th><th>"Verified"</th><th></th></tr></thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
            </div>
        }
    };

    let events_card = move || {
        let items = move || match events.get() {
            None => view! { <p class="muted">{not_loaded}</p> }.into_any(),
            Some(list) if list.is_empty() => view! { <p class="muted">"Nothing notable yet."</p> }.into_any(),
            Some(list) => {
                let more = list.len() > 12;
                let shown: Vec<EventInfo> = if all_events.get() { list } else { list.into_iter().take(12).collect() };
                view! {
                    <ul class="event-list">
                        {shown.into_iter().map(|e| {
                            let cls = match e.level.as_str() { "ERROR" => "badge red", "WARN" => "badge amber", _ => "badge blue" };
                            let level = match e.level.as_str() { "ERROR" => "Error", "WARN" => "Warning", _ => "Info" };
                            view! {
                                <li>
                                    <span class=cls>{level}</span>
                                    <span class="event-msg">{e.message}</span>
                                    <span class="muted small nowrap">{fmt::datetime(&e.at)}</span>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                    {(more && !all_events.get()).then(|| view! {
                        <button class="link-btn" on:click=move |_| all_events.set(true)>"Show all"</button>
                    })}
                }
                .into_any()
            }
        };
        view! {
            <div class="card">
                <div class="card-head"><h3>"Recent events"</h3></div>
                {items}
            </div>
        }
    };

    let settings_card = move || {
        status.with(|s| {
            let s = s.as_ref()?;
            let rows = s
                .settings
                .iter()
                .map(|x| view! { <dt class="mono small">{x.name.clone()}</dt><dd class="mono small">{if x.value.is_empty() { "—".to_string() } else { x.value.clone() }}</dd> })
                .collect_view();
            Some(view! {
                <div class="card">
                    <div class="card-head"><h3>"Settings"</h3><span class="muted small">"Read-only · set on the server"</span></div>
                    {if s.settings.is_empty() {
                        view! { <p class="muted">"No settings reported."</p> }.into_any()
                    } else {
                        view! { <dl class="kv-list">{rows}</dl> }.into_any()
                    }}
                </div>
            })
        })
    };

    view! {
        <div class="page">
            <PageHeader title="Server console" icon="server" subtitle="Health, activity, signed-in users and backups of your company server. Updates every 10 seconds.">
                <button class="btn ghost" disabled=move || refreshing.get() on:click=move |_| refresh()>
                    <Icon name="refresh"/><span>"Refresh"</span>
                </button>
            </PageHeader>
            {health}
            {kpis}
            {integrity}
            {sessions_card}
            {backups_card}
            <super::server_tools::MailQueueCard/>
            <super::server_tools::JobsCard/>
            <super::server_tools::TokensCard/>
            <super::server_tools::WebhooksCard/>
            <super::server_tools::TwoFactorUsersCard/>
            <super::server_sso::SsoCard/>
            <div class="grid-2-1">
                {events_card}
                {settings_card}
            </div>
        </div>
    }
}
