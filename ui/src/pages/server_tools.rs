//! Server console, continued: the e-mail queue, the daily jobs, API tokens
//! for other programs, webhooks, and two-factor sign-in of the users.

use std::sync::Arc;

use jerp_core::Id;
use leptos::prelude::*;
use serde::Deserialize;

use crate::api;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, AppState, Modal};

/// Load `cmd` into `into`; `None` again while loading. Answers that come
/// after a sign-out, or after the page is gone, are dropped.
pub(super) fn load<T>(st: AppState, cmd: &'static str, into: RwSignal<Option<Result<T, String>>>)
where
    T: for<'de> Deserialize<'de> + Send + Sync + 'static,
{
    let gen = api::session_gen();
    leptos::task::spawn_local(async move {
        let res = api::admin(cmd, &[]).await.and_then(|t| serde_json::from_str::<T>(&t).map_err(|e| format!("Bad response from the server: {e}")));
        if gen != api::session_gen() {
            return;
        }
        if let Err(e) = &res {
            if api::session_expired(e) {
                st.fail(e.clone());
                return;
            }
        }
        let _ = into.try_set(Some(res));
    });
}

/// Run an administration request; on success toast `done` (or the reply
/// when `done` is empty) and call `then`.
pub(super) fn act(st: AppState, working: RwSignal<bool>, cmd: &'static str, args: Vec<(&'static str, String)>, done: &'static str, then: impl FnOnce(String) + 'static) {
    if working.get_untracked() {
        return;
    }
    working.set(true);
    let gen = api::session_gen();
    leptos::task::spawn_local(async move {
        let res = api::admin(cmd, &args).await;
        let _ = working.try_set(false);
        if gen != api::session_gen() {
            return;
        }
        match res {
            Ok(reply) => {
                if !done.is_empty() {
                    st.toast(true, done);
                }
                then(reply);
            }
            Err(e) => st.fail(e),
        }
    });
}

pub(super) fn when(s: &Option<String>) -> String {
    match s.as_deref() {
        Some(t) if !t.is_empty() => fmt::datetime(t),
        _ => "—".into(),
    }
}

fn status_badge(status: &str) -> AnyView {
    let class = match status {
        "sent" | "delivered" | "ok" => "badge green",
        "failed" | "dead" | "error" => "badge red",
        "pending" | "retry" | "sending" => "badge amber",
        _ => "badge gray",
    };
    view! { <span class=class>{fmt::humanize(status)}</span> }.into_any()
}

pub(super) fn table_message(cols: &'static str, text: String) -> AnyView {
    view! { <tr><td colspan=cols class="table-empty">{text}</td></tr> }.into_any()
}

// ───────────────────────────── e-mail ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct MailReply {
    #[serde(default)]
    configured: bool,
    #[serde(default)]
    host: String,
    #[serde(default)]
    from: String,
    #[serde(default)]
    queue: Vec<MailItem>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct MailItem {
    id: Id,
    #[serde(default)]
    created: Option<String>,
    #[serde(default)]
    to: String,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    attempts: u32,
    #[serde(default)]
    last_error: Option<String>,
    #[serde(default)]
    sent_at: Option<String>,
    #[serde(default)]
    next_try: Option<String>,
}

#[component]
pub fn MailQueueCard() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<Result<MailReply, String>>);
    let working = RwSignal::new(false);
    let test_to = RwSignal::new(st.user.with_untracked(|u| u.as_ref().map(|u| u.email.clone()).unwrap_or_default()));
    let refresh = move || load(st, "admin_mail", data);
    refresh();
    let retry = move |id: Id| act(st, working, "admin_mail_retry", vec![("id", id.to_string())], "Will be sent again", move |_| refresh());
    let delete = move |id: Id| {
        let action = Arc::new(move || act(st, working, "admin_mail_delete", vec![("id", id.to_string())], "Removed from the queue", move |_| refresh()));
        st.modal.set(Some(Modal::Ask {
            title: "Remove this e-mail?".into(),
            message: "It is taken out of the queue and will not be sent.".into(),
            confirm: "Remove".into(),
            danger: true,
            action,
        }));
    };
    let test = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let to = test_to.get_untracked().trim().to_string();
        act(st, working, "admin_mail_test", vec![("to", to)], "", move |reply| {
            st.toast(true, if reply.trim().is_empty() || reply.trim() == "1" { "Test e-mail queued".to_string() } else { reply });
            refresh();
        });
    };
    let head = move || match data.get() {
        Some(Ok(m)) if m.configured => view! {
            <p class="muted small">"Sends through " <span class="mono">{m.host}</span> " as " <span class="mono">{m.from}</span></p>
        }
        .into_any(),
        Some(Ok(_)) => view! {
            <div class="notice flush"><Icon name="alert"/><span>"No mail server is set up, so nothing can be sent. Set JERP_SMTP_HOST and JERP_SMTP_FROM on the company server (see the server guide) and restart it."</span></div>
        }
        .into_any(),
        _ => ().into_any(),
    };
    let rows = move || match data.get() {
        None => table_message("6", "Loading…".into()),
        Some(Err(e)) => table_message("6", e),
        Some(Ok(m)) if m.queue.is_empty() => table_message("6", "No e-mails yet.".into()),
        Some(Ok(m)) => m
            .queue
            .into_iter()
            .map(|x| {
                let id = x.id;
                let failed = x.last_error.clone().filter(|e| !e.is_empty());
                let sent = x.status == "sent";
                let detail = if sent { format!("Sent {}", when(&x.sent_at)) } else if x.next_try.as_deref().is_some_and(|t| !t.is_empty()) { format!("Next try {}", when(&x.next_try)) } else { String::new() };
                view! {
                    <tr>
                        <td class="nowrap">{when(&x.created)}</td>
                        <td>{x.to}</td>
                        <td>{x.subject}</td>
                        <td>{status_badge(&x.status)}<div class="muted small">{detail}</div>
                            {failed.map(|e| view! { <div class="small text-red">{e}</div> })}</td>
                        <td class="num">{x.attempts}</td>
                        <td class="row-actions">
                            {(!sent).then(|| view! {
                                <button class="btn ghost sm" disabled=move || working.get() on:click=move |_| retry(id)><Icon name="refresh"/><span>"Send again"</span></button>
                            })}
                            <button class="icon-btn sm" title="Remove" aria-label="Remove" disabled=move || working.get() on:click=move |_| delete(id)><Icon name="trash"/></button>
                        </td>
                    </tr>
                }
            })
            .collect_view()
            .into_any(),
    };
    view! {
        <div class="card table-card">
            <div class="card-head">
                <h3>"E-mail"</h3>
                <button class="btn ghost sm" on:click=move |_| refresh()><Icon name="refresh"/><span>"Refresh"</span></button>
            </div>
            {head}
            <form class="inline-form" on:submit=test>
                <input type="email" required placeholder="Send a test e-mail to…" aria-label="Test e-mail address"
                    prop:value=move || test_to.get() on:input=move |ev| test_to.set(event_target_value(&ev))/>
                <button type="submit" class="btn ghost" disabled=move || working.get()><Icon name="send"/><span>"Send test"</span></button>
            </form>
            <div class="table-wrap">
                <table class="table">
                    <thead><tr><th>"Queued"</th><th>"To"</th><th>"Subject"</th><th>"Status"</th><th class="num">"Tries"</th><th></th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        </div>
    }
}

// ───────────────────────────── daily jobs ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct JobsReply {
    #[serde(default)]
    run_time: String,
    #[serde(default)]
    next_run: Option<String>,
    #[serde(default)]
    jobs: Vec<JobInfo>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct JobInfo {
    job: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    last_run: Option<JobRun>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct JobRun {
    #[serde(default)]
    started: Option<String>,
    #[serde(default)]
    finished: Option<String>,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct JobResult {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    message: String,
}

#[component]
pub fn JobsCard() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<Result<JobsReply, String>>);
    let working = RwSignal::new(false);
    let refresh = move || load(st, "admin_jobs", data);
    refresh();
    let run = move |job: String, label: String| {
        act(st, working, "admin_job_run", vec![("job", job)], "", move |reply| {
            match serde_json::from_str::<JobResult>(&reply) {
                Ok(r) => {
                    let text = if r.message.is_empty() { format!("{label}: done") } else { format!("{label}: {}", r.message) };
                    st.toast(r.ok, text);
                }
                Err(_) => st.toast(true, format!("{label}: done")),
            }
            refresh();
        })
    };
    let head = move || match data.get() {
        Some(Ok(j)) => {
            let next = j.next_run.as_deref().filter(|t| !t.is_empty()).map(fmt::datetime).unwrap_or_else(|| "—".into());
            view! { <p class="muted small">{format!("Every day at {} · next run {next}", if j.run_time.is_empty() { "—" } else { j.run_time.as_str() })}</p> }.into_any()
        }
        _ => ().into_any(),
    };
    let rows = move || match data.get() {
        None => table_message("4", "Loading…".into()),
        Some(Err(e)) => table_message("4", e),
        Some(Ok(j)) => j
            .jobs
            .into_iter()
            .map(|x| {
                let label = if x.label.is_empty() { fmt::humanize(&x.job) } else { x.label.clone() };
                let last = match &x.last_run {
                    None => view! { <span class="muted">"Not run yet"</span> }.into_any(),
                    Some(r) => {
                        let at = when(if r.finished.is_some() { &r.finished } else { &r.started });
                        let badge = if r.ok { view! { <span class="badge green">"OK"</span> }.into_any() } else { view! { <span class="badge red">"Failed"</span> }.into_any() };
                        view! { <span>{badge}" " {at}</span><div class="muted small">{r.message.clone()}</div> }.into_any()
                    }
                };
                let (job, name) = (x.job.clone(), label.clone());
                view! {
                    <tr>
                        <td><strong>{label}</strong></td>
                        <td>{if x.enabled { view! { <span class="badge green">"On"</span> }.into_any() } else { view! { <span class="badge gray">"Off"</span> }.into_any() }}</td>
                        <td>{last}</td>
                        <td class="row-actions">
                            <button class="btn ghost sm" disabled=move || working.get() on:click=move |_| run(job.clone(), name.clone())>
                                <Icon name="play"/><span>"Run now"</span>
                            </button>
                        </td>
                    </tr>
                }
            })
            .collect_view()
            .into_any(),
    };
    view! {
        <div class="card table-card">
            <div class="card-head">
                <h3>"Daily jobs"</h3>
                <button class="btn ghost sm" on:click=move |_| refresh()><Icon name="refresh"/><span>"Refresh"</span></button>
            </div>
            {head}
            <p class="muted small">"Switch the jobs on or off and set the time in Company settings → Daily jobs."</p>
            <div class="table-wrap">
                <table class="table">
                    <thead><tr><th>"Job"</th><th>"Daily"</th><th>"Last run"</th><th></th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        </div>
    }
}

// ───────────────────────────── API tokens ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct TokenInfo {
    id: Id,
    #[serde(default)]
    name: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    created: Option<String>,
    #[serde(default)]
    created_by: String,
    #[serde(default)]
    last_used: Option<String>,
    #[serde(default)]
    revoked: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct NewToken {
    #[serde(default)]
    token: String,
}

#[component]
pub fn TokensCard() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<Result<Vec<TokenInfo>, String>>);
    let working = RwSignal::new(false);
    let name = RwSignal::new(String::new());
    let user = RwSignal::new(String::new());
    let read_only = RwSignal::new(true);
    // The new token, shown once.
    let fresh = RwSignal::new(None::<String>);
    let refresh = move || load(st, "admin_tokens", data);
    refresh();
    let users = st.db.with_untracked(|d| {
        let mut list: Vec<(Id, String)> = d
            .users
            .iter()
            .filter(|u| u.active)
            .map(|u| (u.id, if u.full_name.trim().is_empty() { u.username.clone() } else { format!("{} ({})", u.full_name, u.username) }))
            .collect();
        list.sort_by_key(|u| u.1.to_lowercase());
        list
    });
    let options = users.into_iter().map(|(id, n)| view! { <option value=id.to_string()>{n}</option> }).collect_view();
    let create = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let args = vec![
            ("name", name.get_untracked().trim().to_string()),
            ("user_id", user.get_untracked()),
            ("read_only", if read_only.get_untracked() { "1" } else { "0" }.to_string()),
        ];
        act(st, working, "admin_token_create", args, "Token created", move |reply| {
            if let Ok(t) = serde_json::from_str::<NewToken>(&reply) {
                let _ = fresh.try_set(Some(t.token));
            }
            let _ = name.try_set(String::new());
            refresh();
        });
    };
    let revoke = move |t: TokenInfo| {
        let id = t.id;
        let action = Arc::new(move || act(st, working, "admin_token_revoke", vec![("id", id.to_string())], "Token revoked", move |_| refresh()));
        st.modal.set(Some(Modal::Ask {
            title: "Revoke this token?".into(),
            message: format!("Programs using \u{201c}{}\u{201d} can no longer reach the server. This cannot be undone.", t.name),
            confirm: "Revoke".into(),
            danger: true,
            action,
        }));
    };
    let rows = move || match data.get() {
        None => table_message("6", "Loading…".into()),
        Some(Err(e)) => table_message("6", e),
        Some(Ok(list)) if list.is_empty() => table_message("6", "No tokens yet.".into()),
        Some(Ok(list)) => list
            .into_iter()
            .map(|t| {
                let revoked = t.revoked;
                let t2 = t.clone();
                view! {
                    <tr class:muted=revoked>
                        <td><strong>{t.name.clone()}</strong><div class="muted small mono">{format!("{}…", t.prefix)}</div></td>
                        <td>{t.username.clone()}</td>
                        <td>{if t.read_only { "Read only" } else { "Read and write" }}</td>
                        <td class="nowrap">{when(&t.created)}<div class="muted small">{t.created_by.clone()}</div></td>
                        <td class="nowrap">{if revoked { view! { <span class="badge red">"Revoked"</span> }.into_any() } else { view! { <span>{when(&t.last_used)}</span> }.into_any() }}</td>
                        <td class="row-actions">
                            {(!revoked).then(|| view! {
                                <button class="btn ghost sm danger" disabled=move || working.get() on:click=move |_| revoke(t2.clone())>"Revoke"</button>
                            })}
                        </td>
                    </tr>
                }
            })
            .collect_view()
            .into_any(),
    };
    view! {
        <div class="card table-card">
            <div class="card-head">
                <h3>"API tokens"</h3>
                <button class="btn ghost sm" on:click=move |_| refresh()><Icon name="refresh"/><span>"Refresh"</span></button>
            </div>
            <p class="muted small">"Let other programs (a web shop, a reporting tool) use the server's API. A token acts as the user it belongs to, with that user's role; give it a user with only the rights it needs. Send it as " <span class="mono">"Authorization: Bearer <token>"</span> "."</p>
            {move || fresh.get().map(|token| view! {
                <div class="token-once">
                    <strong>"Copy the new token now: it is not shown again."</strong>
                    <pre class="mono wrap-any">{token}</pre>
                    <button class="btn ghost sm" on:click=move |_| fresh.set(None)>"Done"</button>
                </div>
            })}
            <form class="inline-form" on:submit=create>
                <input type="text" required placeholder="Name, e.g. Web shop" aria-label="Token name"
                    prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                <select required aria-label="User" on:change=move |ev| user.set(event_target_value(&ev))>
                    <option value="" selected>"Acts as user…"</option>
                    {options}
                </select>
                <label class="check">
                    <input type="checkbox" prop:checked=move || read_only.get() on:change=move |ev| read_only.set(event_target_checked(&ev))/>
                    "Read only"
                </label>
                <button type="submit" class="btn primary" disabled=move || working.get()><Icon name="plus"/><span>"Create token"</span></button>
            </form>
            <div class="table-wrap">
                <table class="table">
                    <thead><tr><th>"Token"</th><th>"User"</th><th>"Access"</th><th>"Created"</th><th>"Last used"</th><th></th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        </div>
    }
}

// ───────────────────────────── webhooks ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct HooksReply {
    #[serde(default)]
    hooks: Vec<HookInfo>,
    #[serde(default)]
    deliveries: Vec<DeliveryInfo>,
    #[serde(default)]
    events: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct HookInfo {
    id: Id,
    #[serde(default)]
    url: String,
    #[serde(default)]
    events: Vec<String>,
    #[serde(default)]
    active: bool,
    #[serde(default)]
    created: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct DeliveryInfo {
    #[serde(default)]
    hook_id: Id,
    #[serde(default)]
    event: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    attempts: u32,
    #[serde(default)]
    last_status: Option<i64>,
    #[serde(default)]
    last_error: Option<String>,
    #[serde(default)]
    created: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct SavedHook {
    #[serde(default)]
    secret: String,
}

/// The webhook being edited (`id` 0: a new one).
#[derive(Debug, Clone, PartialEq, Default)]
struct HookForm {
    id: Id,
    url: String,
    events: Vec<String>,
    secret: String,
    active: bool,
}

#[component]
pub fn WebhooksCard() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<Result<HooksReply, String>>);
    let working = RwSignal::new(false);
    let form = RwSignal::new(None::<HookForm>);
    let secret = RwSignal::new(None::<String>);
    let refresh = move || load(st, "admin_webhooks", data);
    refresh();
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some(f) = form.get_untracked() else { return };
        if f.events.is_empty() {
            st.toast(false, "Choose at least one event");
            return;
        }
        let args = vec![
            ("id", if f.id == 0 { String::new() } else { f.id.to_string() }),
            ("url", f.url.trim().to_string()),
            ("events", f.events.join(",")),
            ("secret", f.secret.trim().to_string()),
            ("active", if f.active { "1" } else { "0" }.to_string()),
        ];
        act(st, working, "admin_webhook_save", args, "Webhook saved", move |reply| {
            if let Ok(h) = serde_json::from_str::<SavedHook>(&reply) {
                if !h.secret.is_empty() {
                    let _ = secret.try_set(Some(h.secret));
                }
            }
            let _ = form.try_set(None);
            refresh();
        });
    };
    let test = move |id: Id| act(st, working, "admin_webhook_test", vec![("id", id.to_string())], "Test event sent", move |_| refresh());
    let delete = move |h: HookInfo| {
        let id = h.id;
        let action = Arc::new(move || act(st, working, "admin_webhook_delete", vec![("id", id.to_string())], "Webhook deleted", move |_| refresh()));
        st.modal.set(Some(Modal::Ask {
            title: "Delete this webhook?".into(),
            message: format!("{} gets no more events.", h.url),
            confirm: "Delete".into(),
            danger: true,
            action,
        }));
    };
    let all_events = move || match data.get() {
        Some(Ok(d)) => d.events,
        _ => Vec::new(),
    };
    let editor = move || {
        form.get().map(|f| {
            let choices = all_events()
                .into_iter()
                .map(|e| {
                    let checked = f.events.contains(&e);
                    let name = e.clone();
                    view! {
                        <label class="check">
                            <input type="checkbox" prop:checked=checked on:change=move |ev| {
                                let on = event_target_checked(&ev);
                                let name = name.clone();
                                form.update(|f| {
                                    if let Some(f) = f {
                                        f.events.retain(|x| *x != name);
                                        if on {
                                            f.events.push(name);
                                        }
                                    }
                                });
                            }/>
                            <span class="mono small">{e}</span>
                        </label>
                    }
                })
                .collect_view();
            let new = f.id == 0;
            view! {
                <form class="hook-form" on:submit=save>
                    <label class="field">
                        <span class="label">"Address (https://…)"</span>
                        <input type="url" required prop:value=f.url.clone()
                            on:input=move |ev| { let v = event_target_value(&ev); form.update(|f| if let Some(f) = f { f.url = v; }); }/>
                    </label>
                    <div class="field">
                        <span class="label">"Events"</span>
                        <div class="check-grid">{choices}</div>
                    </div>
                    <label class="field">
                        <span class="label">{if new { "Signing secret (empty: one is made for you)" } else { "Signing secret (empty: keep the current one)" }}</span>
                        <input type="text" autocomplete="off" prop:value=f.secret.clone()
                            on:input=move |ev| { let v = event_target_value(&ev); form.update(|f| if let Some(f) = f { f.secret = v; }); }/>
                    </label>
                    <label class="check">
                        <input type="checkbox" prop:checked=f.active
                            on:change=move |ev| { let v = event_target_checked(&ev); form.update(|f| if let Some(f) = f { f.active = v; }); }/>
                        "Active"
                    </label>
                    <div class="form-actions">
                        <button type="button" class="btn ghost" on:click=move |_| form.set(None)>"Cancel"</button>
                        <button type="submit" class="btn primary" disabled=move || working.get()><Icon name="check"/><span>"Save webhook"</span></button>
                    </div>
                </form>
            }
        })
    };
    let hooks = move || match data.get() {
        None => table_message("4", "Loading…".into()),
        Some(Err(e)) => table_message("4", e),
        Some(Ok(d)) if d.hooks.is_empty() => table_message("4", "No webhooks yet.".into()),
        Some(Ok(d)) => d
            .hooks
            .into_iter()
            .map(|h| {
                let id = h.id;
                let (h1, h2) = (h.clone(), h.clone());
                view! {
                    <tr>
                        <td class="mono small wrap-any">{h.url.clone()}<div class="muted small">{format!("Since {}", when(&h.created))}</div></td>
                        <td class="small">{h.events.join(", ")}</td>
                        <td>{if h.active { view! { <span class="badge green">"Active"</span> }.into_any() } else { view! { <span class="badge gray">"Paused"</span> }.into_any() }}</td>
                        <td class="row-actions">
                            <button class="btn ghost sm" disabled=move || working.get() on:click=move |_| test(id)><Icon name="send"/><span>"Test"</span></button>
                            <button class="icon-btn sm" title="Edit" aria-label="Edit" on:click=move |_| {
                                let h = h1.clone();
                                form.set(Some(HookForm { id: h.id, url: h.url, events: h.events, secret: String::new(), active: h.active }));
                            }><Icon name="sliders"/></button>
                            <button class="icon-btn sm" title="Delete" aria-label="Delete" disabled=move || working.get() on:click=move |_| delete(h2.clone())><Icon name="trash"/></button>
                        </td>
                    </tr>
                }
            })
            .collect_view()
            .into_any(),
    };
    let deliveries = move || match data.get() {
        Some(Ok(d)) if !d.deliveries.is_empty() => {
            let urls: Vec<(Id, String)> = d.hooks.iter().map(|h| (h.id, h.url.clone())).collect();
            let rows = d
                .deliveries
                .into_iter()
                .take(50)
                .map(|x| {
                    let url = urls.iter().find(|(id, _)| *id == x.hook_id).map(|(_, u)| u.clone()).unwrap_or_else(|| format!("#{}", x.hook_id));
                    let answer = match (x.last_status, x.last_error.filter(|e| !e.is_empty())) {
                        (_, Some(e)) => e,
                        (Some(code), None) => format!("HTTP {code}"),
                        (None, None) => String::new(),
                    };
                    view! {
                        <tr>
                            <td class="nowrap">{when(&x.created)}</td>
                            <td class="mono small">{x.event}</td>
                            <td class="mono small wrap-any">{url}</td>
                            <td>{status_badge(&x.status)}<div class="muted small">{answer}</div></td>
                            <td class="num">{x.attempts}</td>
                        </tr>
                    }
                })
                .collect_view();
            view! {
                <h4 class="sub-head">"Recent deliveries"</h4>
                <div class="table-wrap">
                    <table class="table">
                        <thead><tr><th>"When"</th><th>"Event"</th><th>"Address"</th><th>"Result"</th><th class="num">"Tries"</th></tr></thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
            }
            .into_any()
        }
        _ => ().into_any(),
    };
    view! {
        <div class="card table-card">
            <div class="card-head">
                <h3>"Webhooks"</h3>
                <div class="row-actions">
                    <button class="btn ghost sm" on:click=move |_| refresh()><Icon name="refresh"/><span>"Refresh"</span></button>
                    <button class="btn ghost sm" on:click=move |_| form.set(Some(HookForm { active: true, ..HookForm::default() }))><Icon name="plus"/><span>"Add webhook"</span></button>
                </div>
            </div>
            <p class="muted small">"Tell other programs when something happens (an invoice is posted, an order confirmed…). The server sends a signed POST request with the record as JSON, and tries again when the other side does not answer."</p>
            {move || secret.get().map(|s| view! {
                <div class="token-once">
                    <strong>"The signing secret of this webhook: copy it into the receiving program now."</strong>
                    <pre class="mono wrap-any">{s}</pre>
                    <button class="btn ghost sm" on:click=move |_| secret.set(None)>"Done"</button>
                </div>
            })}
            {editor}
            <div class="table-wrap">
                <table class="table">
                    <thead><tr><th>"Address"</th><th>"Events"</th><th>"State"</th><th></th></tr></thead>
                    <tbody>{hooks}</tbody>
                </table>
            </div>
            {deliveries}
        </div>
    }
}

// ───────────────────────────── two-factor sign-in ─────────────────────────────

#[component]
pub fn TwoFactorUsersCard() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<Result<Vec<Id>, String>>);
    let working = RwSignal::new(false);
    let refresh = move || load(st, "admin_mfa_users", data);
    refresh();
    let rule = move || st.db.with(|d| d.settings.security.two_factor.label());
    let reset = move |id: Id, who: String| {
        let action = Arc::new(move || act(st, working, "admin_mfa_reset", vec![("user_id", id.to_string())], "Two-factor sign-in reset", move |_| refresh()));
        st.modal.set(Some(Modal::Ask {
            title: "Reset two-factor sign-in?".into(),
            message: format!("{who} signs in with the password alone until they set it up again (at once, if the company requires it). Do this only when you have made sure it is really them, e.g. after a lost phone."),
            confirm: "Reset".into(),
            danger: true,
            action,
        }));
    };
    let rows = move || match data.get() {
        None => table_message("2", "Loading…".into()),
        Some(Err(e)) => table_message("2", e),
        Some(Ok(ids)) if ids.is_empty() => table_message("2", "Nobody uses two-factor sign-in yet.".into()),
        Some(Ok(ids)) => {
            let names: Vec<(Id, String)> = st.db.with_untracked(|d| {
                ids.iter()
                    .map(|id| {
                        let name = d
                            .users
                            .iter()
                            .find(|u| u.id == *id)
                            .map(|u| if u.full_name.trim().is_empty() { u.username.clone() } else { format!("{} ({})", u.full_name, u.username) })
                            .unwrap_or_else(|| format!("User #{id}"));
                        (*id, name)
                    })
                    .collect()
            });
            names
                .into_iter()
                .map(|(id, name)| {
                    let who = name.clone();
                    view! {
                        <tr>
                            <td>{name}</td>
                            <td class="row-actions">
                                <button class="btn ghost sm danger" disabled=move || working.get() on:click=move |_| reset(id, who.clone())>"Reset"</button>
                            </td>
                        </tr>
                    }
                })
                .collect_view()
                .into_any()
        }
    };
    view! {
        <div class="card table-card">
            <div class="card-head">
                <h3>"Two-factor sign-in"</h3>
                <button class="btn ghost sm" on:click=move |_| refresh()><Icon name="refresh"/><span>"Refresh"</span></button>
            </div>
            <p class="muted small">"Company rule: " {rule} ". Change it in Company settings → Passwords and sign-in. Who has lost their phone and their recovery codes can be reset here."</p>
            <div class="table-wrap">
                <table class="table">
                    <thead><tr><th>"User"</th><th></th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        </div>
    }
}
