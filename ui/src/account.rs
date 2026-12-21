//! The signed-in user's own things: the notification bell, which
//! notifications they get, and two-factor sign-in (company server).

use jerp_core::{Command, Notice, NoticeKind, NotifyMode};
use leptos::prelude::*;
use serde::Deserialize;

use crate::api;
use crate::icons::Icon;
use crate::state::{use_app, Modal, Page};

/// Where a user's read notifications are remembered on this device.
fn read_key(username: &str) -> String {
    format!("jerp.notices.read.{username}")
}

fn read_list(username: &str) -> Vec<String> {
    api::store_get(&read_key(username)).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn store_read(username: &str, keys: &[String]) {
    if let Ok(text) = serde_json::to_string(keys) {
        api::store_set(&read_key(username), &text);
    }
}

/// The bell in the top bar: what waits for the user, unread ones counted.
#[component]
pub fn Bell() -> impl IntoView {
    let st = use_app();
    let open = RwSignal::new(false);
    let read = RwSignal::new(read_list(&st.username()));
    // Esc closes the list.
    Effect::new(move |_| {
        st.esc.track();
        open.set(false);
    });
    let notices = Memo::new(move |_| {
        let today = api::today();
        st.user.with(|u| u.as_ref().map(|u| st.db.with(|d| d.notifications_for(u, &today))).unwrap_or_default())
    });
    let unread = move || notices.with(|list| read.with(|r| list.iter().filter(|n| !r.contains(&n.key)).count()));
    let mark_all = move |_| {
        let keys: Vec<String> = notices.with_untracked(|l| l.iter().map(|n| n.key.clone()).collect());
        store_read(&st.username(), &keys);
        read.set(keys);
    };
    let follow = move |n: Notice| {
        open.set(false);
        // Remember it as read; only keys of notices still there are kept.
        let mut keys: Vec<String> = notices.with_untracked(|l| {
            read.with_untracked(|r| l.iter().filter(|x| r.contains(&x.key)).map(|x| x.key.clone()).collect())
        });
        if !keys.contains(&n.key) {
            keys.push(n.key.clone());
        }
        store_read(&st.username(), &keys);
        read.set(keys);
        match n.record_kind {
            Some(kind) => st.open(kind, n.record_id),
            None => st.go(Page::Invoices),
        }
    };
    let list = move || {
        let items = notices.get();
        if items.is_empty() {
            return view! { <p class="muted small notice-empty">"Nothing waits for you."</p> }.into_any();
        }
        items
            .into_iter()
            .map(|n| {
                let is_new = read.with(|r| !r.contains(&n.key));
                let (title, detail, kind) = (n.title.clone(), n.detail.clone(), n.kind.label());
                let cls = if is_new { "notice-item unread" } else { "notice-item" };
                view! {
                    <button class=cls on:click=move |_| follow(n.clone())>
                        <span class="notice-title">{title}</span>
                        <span class="muted small">{if detail.is_empty() { kind.to_string() } else { format!("{detail} · {kind}") }}</span>
                    </button>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="bell">
            <button class="icon-btn" title="Notifications" aria-label="Notifications" aria-haspopup="menu"
                aria-expanded=move || open.get().to_string() on:click=move |_| open.update(|o| *o = !*o)>
                <Icon name="bell"/>
                {move || { let n = unread(); (n > 0).then(|| view! { <span class="bell-count">{if n > 99 { "99+".to_string() } else { n.to_string() }}</span> }) }}
            </button>
            {move || open.get().then(|| view! {
                <div class="menu-scrim" on:click=move |_| open.set(false)></div>
                <div class="dropdown notice-panel">
                    <div class="notice-head">
                        <strong>"Notifications"</strong>
                        <button class="link-btn" on:click=mark_all>"Mark all read"</button>
                    </div>
                    <div class="notice-list">{list}</div>
                    <button class="link-btn" on:click=move |_| { open.set(false); st.modal.set(Some(Modal::Notifications)); }>
                        <Icon name="settings"/>" Notification settings"
                    </button>
                </div>
            })}
        </div>
    }
}

/// Which notifications the user gets, and how.
pub fn notifications_view() -> AnyView {
    let st = use_app();
    let Some(user) = st.user.get_untracked() else {
        return view! { <div class="modal-body">"Please sign in again"</div> }.into_any();
    };
    let prefs = RwSignal::new(user.notify.clone());
    let server = api::is_server();
    let no_email = user.email.trim().is_empty();
    let rows = NoticeKind::ALL
        .into_iter()
        .map(|kind| {
            let now = user.notify.mode(kind);
            let modes = NotifyMode::ALL
                .into_iter()
                .filter(|m| server || *m != NotifyMode::Digest || now == NotifyMode::Digest)
                .map(|m| view! { <option value=m.as_str() prop:selected={m == now}>{m.label()}</option> })
                .collect_view();
            view! {
                <label class="field">
                    <span class="label">{kind.label()}</span>
                    <select on:change=move |ev| {
                        if let Some(m) = NotifyMode::parse(&event_target_value(&ev)) {
                            prefs.update(|p| p.set(kind, m));
                        }
                    }>{modes}</select>
                </label>
            }
        })
        .collect_view();
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let chosen = prefs.get_untracked();
        st.run(Command::SetNotifyPrefs { prefs: chosen.clone() }, move |_| {
            st.user.update(|u| {
                if let Some(u) = u {
                    u.notify = chosen;
                }
            });
            st.modal.set(None);
        });
    };
    let note = if !server {
        "The daily e-mail needs the company server."
    } else if no_email {
        "Your account has no e-mail address: ask an administrator to add one to get the daily e-mail."
    } else {
        "The daily e-mail goes out once a day, when the administrator has switched it on (Company settings → Daily jobs) and the server can send e-mail."
    };
    view! {
        <form on:submit=save>
            <div class="modal-body">
                <div class="modal-icon"><Icon name="bell"/></div>
                <h3>"Notifications"</h3>
                <p class="muted">"What the bell shows you, and what also comes by e-mail."</p>
                <div class="form-grid">{rows}</div>
                <p class="muted small">{note}</p>
            </div>
            <div class="modal-foot">
                <button type="button" class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
                <button type="submit" class="btn primary" disabled=move || st.busy.get()>"Save"</button>
            </div>
        </form>
    }
    .into_any()
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct MfaStatus {
    enabled: bool,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    recovery_left: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct MfaSetup {
    secret: String,
    uri: String,
    #[serde(default)]
    qr_svg: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct MfaCodes {
    recovery_codes: Vec<String>,
}

fn parse<T: for<'de> Deserialize<'de>>(json: &str) -> Result<T, String> {
    serde_json::from_str(json).map_err(|e| format!("Bad response from the server: {e}"))
}

/// Two-factor sign-in of the signed-in user: set up with an authenticator
/// app (QR code or the key by hand), the recovery codes, turning it off.
pub fn two_factor_view() -> AnyView {
    let st = use_app();
    if !api::is_server() {
        return view! {
            <div class="modal-body">
                <div class="modal-icon"><Icon name="shield-check"/></div>
                <h3>"Two-factor sign-in"</h3>
                <p class="muted">"Two-factor sign-in protects accounts on a company server. This edition keeps its data on this device."</p>
            </div>
            <div class="modal-foot"><button class="btn primary" on:click=move |_| st.modal.set(None)>"Close"</button></div>
        }
        .into_any();
    }
    let status = RwSignal::new(None::<MfaStatus>);
    let setup = RwSignal::new(None::<MfaSetup>);
    let codes = RwSignal::new(None::<Vec<String>>);
    let code = RwSignal::new(String::new());
    let working = RwSignal::new(false);
    let load = move || {
        leptos::task::spawn_local(async move {
            match api::admin("mfa_status", &[]).await.and_then(|t| parse::<MfaStatus>(&t)) {
                Ok(s) => {
                    let _ = status.try_set(Some(s));
                }
                Err(e) => st.fail(e),
            }
        });
    };
    load();
    let start = move |_| {
        working.set(true);
        leptos::task::spawn_local(async move {
            let res = api::admin("mfa_setup", &[]).await.and_then(|t| parse::<MfaSetup>(&t));
            let _ = working.try_set(false);
            match res {
                Ok(s) => {
                    let _ = setup.try_set(Some(s));
                }
                Err(e) => st.fail(e),
            }
        });
    };
    let enable = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let c = code.get_untracked();
        working.set(true);
        leptos::task::spawn_local(async move {
            let res = api::admin("mfa_enable", &[("code", c)]).await.and_then(|t| parse::<MfaCodes>(&t));
            let _ = working.try_set(false);
            match res {
                Ok(r) => {
                    let _ = setup.try_set(None);
                    let _ = code.try_set(String::new());
                    let _ = codes.try_set(Some(r.recovery_codes));
                    st.toast(true, "Two-factor sign-in is on");
                    load();
                }
                Err(e) => st.fail(e),
            }
        });
    };
    let disable = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let c = code.get_untracked();
        working.set(true);
        leptos::task::spawn_local(async move {
            let res = api::admin("mfa_disable", &[("code", c)]).await;
            let _ = working.try_set(false);
            match res {
                Ok(_) => {
                    let _ = code.try_set(String::new());
                    st.toast(true, "Two-factor sign-in is off");
                    load();
                }
                Err(e) => st.fail(e),
            }
        });
    };
    let code_field = move || {
        view! {
            <label class="field">
                <span class="label">"Code from the app (or a recovery code)"</span>
                <input type="text" inputmode="numeric" autocomplete="one-time-code" required
                    prop:value=move || code.get() on:input=move |ev| code.set(event_target_value(&ev))/>
            </label>
        }
    };
    let body = move || {
        if let Some(list) = codes.get() {
            let text = list.join("\n");
            let file = text.clone();
            return view! {
                <p>"Keep these recovery codes somewhere safe. Each one signs you in once if you lose your phone. They are shown only now."</p>
                <pre class="recovery-codes">{text}</pre>
                <button type="button" class="btn ghost" on:click=move |_| st.save_file("jerp-recovery-codes.txt".into(), file.clone(), "text/plain")>
                    <Icon name="download"/><span>"Download codes"</span>
                </button>
            }
            .into_any();
        }
        if let Some(s) = setup.get() {
            return view! {
                <form on:submit=enable>
                    <p>"1. Scan this code with an authenticator app on your phone, or enter the key by hand."</p>
                    <div class="qr" inner_html=s.qr_svg.clone()></div>
                    <p class="small">"Key: " <span class="mono">{s.secret.clone()}</span></p>
                    <p class="muted small mono wrap-any">{s.uri.clone()}</p>
                    <p>"2. Enter the 6-digit code the app shows."</p>
                    {code_field()}
                    <button type="submit" class="btn primary" disabled=move || working.get()><Icon name="check"/><span>"Turn on"</span></button>
                </form>
            }
            .into_any();
        }
        match status.get() {
            None => view! { <p class="muted">"Loading…"</p> }.into_any(),
            Some(s) if s.enabled => view! {
                <p><span class="badge green">"On"</span>" " {format!("{} recovery code(s) left.", s.recovery_left)}</p>
                {s.required.then(|| view! { <p class="muted small">"Your role must use two-factor sign-in: it cannot be turned off."</p> })}
                {(!s.required).then(|| view! {
                    <form on:submit=disable>
                        {code_field()}
                        <button type="submit" class="btn danger" disabled=move || working.get()>"Turn off"</button>
                    </form>
                })}
            }
            .into_any(),
            Some(s) => view! {
                <p><span class="badge gray">"Off"</span></p>
                {s.required.then(|| view! { <div class="notice"><Icon name="alert"/>"Your role must use two-factor sign-in. Set it up to keep working."</div> })}
                <p class="muted">"With two-factor sign-in, signing in needs your password and a code from an app on your phone."</p>
                <button type="button" class="btn primary" disabled=move || working.get() on:click=start><Icon name="shield-check"/><span>"Set up"</span></button>
            }
            .into_any(),
        }
    };
    view! {
        <div class="modal-body">
            <div class="modal-icon"><Icon name="shield-check"/></div>
            <h3>"Two-factor sign-in"</h3>
            {body}
        </div>
        <div class="modal-foot"><button class="btn ghost" on:click=move |_| st.modal.set(None)>"Close"</button></div>
    }
    .into_any()
}

thread_local! {
    static RESET_SEEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The token of a password-reset link this page was opened with
/// (`#reset=<token>` or `?reset=<token>`); given once per page load.
pub fn reset_token() -> Option<String> {
    if !api::is_server() || RESET_SEEN.with(|s| s.replace(true)) {
        return None;
    }
    let location = leptos::prelude::window().location();
    let from = |text: String| {
        text.trim_start_matches(['#', '?'])
            .split('&')
            .find_map(|pair| pair.strip_prefix("reset=").map(str::to_string))
            .filter(|t| !t.is_empty())
    };
    let token = location.hash().ok().and_then(from).or_else(|| location.search().ok().and_then(from))?;
    if location.hash().ok().is_some_and(|h| h.contains("reset=")) {
        let _ = location.set_hash("");
    }
    Some(token)
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
struct AuthOptions {
    #[serde(default)]
    password_reset: bool,
}

/// Company server: whether signing in offers "Forgot password?".
pub async fn password_reset_offered() -> bool {
    match api::admin("auth_options", &[]).await {
        Ok(text) => serde_json::from_str::<AuthOptions>(&text).map(|o| o.password_reset).unwrap_or(false),
        Err(_) => false,
    }
}

/// The text of a sign-in refusal that asks for a two-factor code, without
/// its marker; `None` for other refusals.
pub fn two_factor_asked(error: &str) -> Option<String> {
    error.find("TWO_FACTOR:").map(|at| error[at + "TWO_FACTOR:".len()..].trim().to_string())
}

/// Company server: ask for a password-reset link by e-mail.
#[component]
pub fn ForgotPassword(open: RwSignal<bool>, info: RwSignal<Option<String>>) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let working = RwSignal::new(false);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if working.get_untracked() {
            return;
        }
        let username = name.get_untracked().trim().to_string();
        working.set(true);
        leptos::task::spawn_local(async move {
            let res = api::admin("password_reset_request", &[("username", username)]).await;
            let _ = working.try_set(false);
            match res {
                Ok(text) => {
                    let text = if text.trim().is_empty() {
                        "If the account has an e-mail address, a link to choose a new password is on its way.".to_string()
                    } else {
                        text
                    };
                    let _ = info.try_set(Some(text));
                    let _ = open.try_set(false);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    view! {
        <form class="login-card" on:submit=submit>
            <h2>"Forgot password?"</h2>
            <p class="muted">"Enter your username. We e-mail a link to choose a new password to the address of your account."</p>
            <label class="field">
                <span class="label">"Username"</span>
                <input type="text" autocomplete="username" required prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
            </label>
            {move || error.get().map(|e| view! { <div class="form-error" role="alert"><Icon name="alert"/>{e}</div> })}
            <button type="submit" class="btn primary block" disabled=move || working.get()>
                {move || if working.get() { "Sending…" } else { "Send link" }}
            </button>
            <p class="muted small">"No e-mail address on your account? Ask an administrator to set a new password for you."</p>
            <button type="button" class="link-btn center" on:click=move |_| open.set(false)>"Back to sign in"</button>
        </form>
    }
}

/// Company server: the form of a password-reset link.
#[component]
pub fn ResetPassword(token: String, open: RwSignal<Option<String>>, info: RwSignal<Option<String>>) -> impl IntoView {
    let token = StoredValue::new(token);
    let first = RwSignal::new(String::new());
    let second = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let working = RwSignal::new(false);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if working.get_untracked() {
            return;
        }
        let password = first.get_untracked();
        if password != second.get_untracked() {
            error.set(Some("The two passwords differ".into()));
            return;
        }
        working.set(true);
        error.set(None);
        let token = token.get_value();
        leptos::task::spawn_local(async move {
            let res = api::admin("password_reset_confirm", &[("token", token), ("password", password)]).await;
            let _ = working.try_set(false);
            match res {
                Ok(text) => {
                    let text = if text.trim().is_empty() { "Your new password is set. Sign in with it.".to_string() } else { text };
                    let _ = info.try_set(Some(text));
                    let _ = open.try_set(None);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    view! {
        <form class="login-card" on:submit=submit>
            <h2>"Choose a new password"</h2>
            <label class="field">
                <span class="label">"New password"</span>
                <input type="password" autocomplete="new-password" required prop:value=move || first.get() on:input=move |ev| first.set(event_target_value(&ev))/>
            </label>
            <label class="field">
                <span class="label">"Repeat it"</span>
                <input type="password" autocomplete="new-password" required prop:value=move || second.get() on:input=move |ev| second.set(event_target_value(&ev))/>
            </label>
            {move || error.get().map(|e| view! { <div class="form-error" role="alert"><Icon name="alert"/>{e}</div> })}
            <button type="submit" class="btn primary block" disabled=move || working.get()>
                {move || if working.get() { "Saving…" } else { "Set password" }}
            </button>
            <button type="button" class="link-btn center" on:click=move |_| open.set(None)>"Back to sign in"</button>
        </form>
    }
}
