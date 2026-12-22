//! Server console: single sign-on (OpenID Connect) and provisioning (SCIM):
//! the settings in use, the last sign-in and error, SCIM tokens and the log
//! of sign-ins and provisioning changes.

use std::sync::Arc;

use jerp_core::Id;
use leptos::prelude::*;
use serde::Deserialize;

use super::server_tools::{act, load, table_message, when};
use crate::icons::Icon;
use crate::state::{use_app, Modal};

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct SsoReply {
    #[serde(default)]
    configured: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    issuer: Option<String>,
    #[serde(default)]
    client_id: Option<String>,
    #[serde(default)]
    redirect_uri: Option<String>,
    #[serde(default)]
    domains: Vec<String>,
    #[serde(default)]
    create_users: bool,
    #[serde(default)]
    default_role: Option<String>,
    #[serde(default)]
    trust_mfa: bool,
    #[serde(default)]
    password_sign_in: String,
    #[serde(default)]
    groups_claim: Option<String>,
    #[serde(default)]
    group_roles: Vec<GroupRole>,
    #[serde(default)]
    last_error: Option<LastError>,
    #[serde(default)]
    last_sign_in: Option<LastSignIn>,
    #[serde(default)]
    sign_ins: Counts,
    #[serde(default)]
    scim: Scim,
    #[serde(default)]
    log: Vec<LogEntry>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct GroupRole {
    #[serde(default)]
    group: String,
    #[serde(default)]
    role: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct LastError {
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct LastSignIn {
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    username: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
struct Counts {
    #[serde(default)]
    ok: u64,
    #[serde(default)]
    failed: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
struct Scim {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    default_role: String,
    #[serde(default)]
    manage_admins: bool,
    #[serde(default)]
    tokens: Vec<ScimToken>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct ScimToken {
    id: Id,
    #[serde(default)]
    name: String,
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
struct LogEntry {
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    address: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct NewToken {
    token: String,
}

fn yes_no(on: bool) -> &'static str {
    if on {
        "Yes"
    } else {
        "No"
    }
}

/// The settings in use, as label and value.
fn settings(s: &SsoReply) -> Vec<(&'static str, String)> {
    let text = |v: &Option<String>| v.clone().filter(|v| !v.is_empty()).unwrap_or_else(|| "—".into());
    let password = match s.password_sign_in.as_str() {
        "admins" => "Administrators only",
        "nobody" => "Nobody (single sign-on only)",
        _ => "Everyone",
    };
    let mapping = if s.group_roles.is_empty() {
        "—".to_string()
    } else {
        s.group_roles.iter().map(|g| format!("{} → {}", g.group, g.role)).collect::<Vec<_>>().join("; ")
    };
    vec![
        ("Provider", text(&s.issuer)),
        ("Client id", text(&s.client_id)),
        ("Callback address", text(&s.redirect_uri)),
        ("Allowed e-mail domains", if s.domains.is_empty() { "Any".into() } else { s.domains.join(", ") }),
        ("Accounts made on first sign-in", if s.create_users { format!("Yes (without a mapped group: {})", text(&s.default_role)) } else { "No".into() }),
        ("Second factor left to the provider", yes_no(s.trust_mfa).into()),
        ("Password sign-in", password.into()),
        ("Groups claim", text(&s.groups_claim)),
        ("Groups → roles", mapping),
    ]
}

#[component]
pub fn SsoCard() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<Result<SsoReply, String>>);
    let working = RwSignal::new(false);
    let name = RwSignal::new(String::new());
    // The new token, shown once.
    let fresh = RwSignal::new(None::<String>);
    let refresh = move || load(st, "admin_sso", data);
    refresh();
    let test = move |_: leptos::ev::MouseEvent| act(st, working, "admin_sso_test", Vec::new(), "", move |_| refresh());
    let create = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let args = vec![("name", name.get_untracked().trim().to_string())];
        act(st, working, "admin_scim_token_create", args, "SCIM token created", move |reply| {
            if let Ok(t) = serde_json::from_str::<NewToken>(&reply) {
                let _ = fresh.try_set(Some(t.token));
            }
            let _ = name.try_set(String::new());
            refresh();
        });
    };
    let revoke = move |t: ScimToken| {
        let id = t.id;
        let action = Arc::new(move || act(st, working, "admin_scim_token_revoke", vec![("id", id.to_string())], "SCIM token revoked", move |_| refresh()));
        st.modal.set(Some(Modal::Ask {
            title: "Revoke this SCIM token?".into(),
            message: format!("The identity provider using \u{201c}{}\u{201d} can no longer create or change accounts. This cannot be undone.", t.name),
            confirm: "Revoke".into(),
            danger: true,
            action,
        }));
    };
    let body = move || match data.get() {
        None => view! { <p class="muted">"Loading…"</p> }.into_any(),
        Some(Err(e)) => view! { <p class="muted">{e}</p> }.into_any(),
        Some(Ok(s)) => {
            let state = match (&s.error, s.configured) {
                (Some(e), _) => view! { <span class="badge red">"Setting wrong"</span><span class="small">{format!(" {e}")}</span> }.into_any(),
                (None, true) => view! { <span class="badge green">"On"</span><span class="small">{format!(" Sign in with {}", s.name.clone().unwrap_or_default())}</span> }.into_any(),
                (None, false) => view! { <span class="badge gray">"Off"</span><span class="muted small">" Set JERP_OIDC_ISSUER and JERP_OIDC_CLIENT_ID (Server guide)."</span> }.into_any(),
            };
            let rows = settings(&s)
                .into_iter()
                .map(|(label, value)| view! { <tr><th>{label}</th><td class="wrap-any">{value}</td></tr> })
                .collect_view();
            let last_sign_in = s.last_sign_in.clone().map(|l| format!("{} at {}", l.username, when(&l.at))).unwrap_or_else(|| "—".into());
            let last_error = s.last_error.clone().map(|e| (when(&e.at), e.message));
            let tokens = if s.scim.tokens.is_empty() {
                table_message("5", "No SCIM tokens yet.".into())
            } else {
                s.scim
                    .tokens
                    .iter()
                    .cloned()
                    .map(|t| {
                        let revoked = t.revoked;
                        let t2 = t.clone();
                        view! {
                            <tr class:muted=revoked>
                                <td><strong>{t.name.clone()}</strong><div class="muted small mono">{format!("{}…", t.prefix)}</div></td>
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
                    .into_any()
            };
            let log = if s.log.is_empty() {
                table_message("4", "Nothing yet.".into())
            } else {
                s.log
                    .iter()
                    .cloned()
                    .map(|l| {
                        let detail = if l.address.is_empty() { l.detail.clone() } else { format!("{} ({})", l.detail, l.address) };
                        view! { <tr><td class="nowrap">{when(&l.at)}</td><td>{l.kind.clone()}</td><td>{l.username.clone()}</td><td class="wrap-any">{detail}</td></tr> }
                    })
                    .collect_view()
                    .into_any()
            };
            let scim_state = if s.scim.enabled {
                format!(
                    "Address for the identity provider: {}. New accounts without a role get {}. Administrators are {}.",
                    s.scim.url,
                    s.scim.default_role,
                    if s.scim.manage_admins { "managed too" } else { "left alone" }
                )
            } else {
                "Provisioning is off until the settings are right.".to_string()
            };
            view! {
                <p>{state}</p>
                <div class="table-wrap">
                    <table class="table">
                        <tbody>
                            {rows}
                            <tr><th>"Last sign-in"</th><td>{last_sign_in}</td></tr>
                            <tr><th>"Sign-ins since the start"</th><td>{format!("{} ok, {} refused", s.sign_ins.ok, s.sign_ins.failed)}</td></tr>
                            {last_error.map(|(at, message)| view! { <tr><th>"Last error"</th><td class="wrap-any"><span class="badge red">{at}</span>" "{message}</td></tr> })}
                        </tbody>
                    </table>
                </div>
                <h4>"Provisioning (SCIM 2.0)"</h4>
                <p class="muted small">{scim_state}" The identity provider sends a SCIM token as " <span class="mono">"Authorization: Bearer <token>"</span> "; API tokens do not work there."</p>
                <div class="table-wrap">
                    <table class="table">
                        <thead><tr><th>"Token"</th><th>"Created"</th><th>"Last used"</th><th></th></tr></thead>
                        <tbody>{tokens}</tbody>
                    </table>
                </div>
                <h4>"Sign-ins and provisioning"</h4>
                <div class="table-wrap">
                    <table class="table">
                        <thead><tr><th>"When"</th><th>"What"</th><th>"Who"</th><th>"Details"</th></tr></thead>
                        <tbody>{log}</tbody>
                    </table>
                </div>
            }
            .into_any()
        }
    };
    let configured = move || data.with(|d| d.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|s| s.configured)));
    view! {
        <div class="card table-card">
            <div class="card-head">
                <h3>"Single sign-on"</h3>
                <div class="row-actions">
                    {move || configured().then(|| view! {
                        <button class="btn ghost sm" disabled=move || working.get() on:click=test><Icon name="check"/><span>"Test the provider"</span></button>
                    })}
                    <button class="btn ghost sm" on:click=move |_| refresh()><Icon name="refresh"/><span>"Refresh"</span></button>
                </div>
            </div>
            <p class="muted small">"People sign in with the company's identity provider (OpenID Connect), and the provider can create, change and switch off accounts (SCIM). The settings are in the server's environment (Server guide → Single sign-on)."</p>
            {move || fresh.get().map(|token| view! {
                <div class="token-once">
                    <strong>"Copy the new SCIM token now: it is not shown again."</strong>
                    <pre class="mono wrap-any">{token}</pre>
                    <button class="btn ghost sm" on:click=move |_| fresh.set(None)>"Done"</button>
                </div>
            })}
            <form class="inline-form" on:submit=create>
                <input type="text" required placeholder="Name, e.g. Identity provider" aria-label="SCIM token name"
                    prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                <button type="submit" class="btn primary" disabled=move || working.get()><Icon name="plus"/><span>"Create SCIM token"</span></button>
            </form>
            {body}
        </div>
    }
}
