//! Company server: signing in with single sign-on (OpenID Connect).
//!
//! The sign-in page shows "Sign in with <provider>" when the server has it
//! set up. The button opens `sso/start`; the provider sends the browser back
//! to `/#sso=<ticket>`, which is finished here (asking for the code of the
//! authenticator app when needed), or to `/#sso_error=<text>`.

use std::cell::Cell;

use leptos::prelude::*;
use serde::Deserialize;

use crate::api;
use crate::icons::Icon;
use crate::state::use_app;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
struct Options {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    name: String,
    /// Who still signs in with a password: everyone, admins or nobody.
    #[serde(default)]
    password: String,
}

thread_local! {
    static SEEN: Cell<bool> = const { Cell::new(false) };
}

/// What the address says after the provider sent the browser back: a ticket
/// to finish, or why it did not work. Given once per page load.
fn returned() -> Option<Result<String, String>> {
    if !api::is_server() || SEEN.with(|s| s.replace(true)) {
        return None;
    }
    let location = window().location();
    let hash = location.hash().ok()?;
    let found = hash.trim_start_matches('#').split('&').find_map(|pair| {
        if let Some(ticket) = pair.strip_prefix("sso=") {
            return Some(Ok(ticket.to_string()));
        }
        let text = pair.strip_prefix("sso_error=")?;
        Some(Err(js_sys::decode_uri_component(text).map(String::from).unwrap_or_else(|_| text.to_string())))
    });
    if found.is_some() {
        let _ = location.set_hash("");
    }
    found
}

/// The single sign-on button of the sign-in form, and finishing a sign-in
/// that came back from the provider. `error`: the form's error line.
#[component]
pub fn SsoSignIn(error: RwSignal<Option<String>>) -> impl IntoView {
    let st = use_app();
    let options = RwSignal::new(Options::default());
    let ticket = RwSignal::new(None::<String>);
    let code = RwSignal::new(String::new());
    let need_code = RwSignal::new(false);
    let working = RwSignal::new(false);
    if api::is_server() {
        leptos::task::spawn_local(async move {
            if let Ok(o) = api::admin("sso_options", &[]).await.and_then(|t| serde_json::from_str::<Options>(&t).map_err(|e| e.to_string())) {
                let _ = options.try_set(o);
            }
        });
    }
    let finish = move || {
        let Some(t) = ticket.get_untracked() else { return };
        if working.get_untracked() {
            return;
        }
        working.set(true);
        let c = code.get_untracked();
        leptos::task::spawn_local(async move {
            match api::sso_finish(&t, &c).await {
                Ok((user, db)) => {
                    // Signing in removes this form: touch none of its signals after this.
                    st.db.set(db);
                    st.login(user);
                }
                Err(e) => {
                    let _ = working.try_set(false);
                    match crate::account::two_factor_asked(&e) {
                        Some(msg) => {
                            let _ = need_code.try_set(true);
                            let _ = code.try_set(String::new());
                            let _ = error.try_set(Some(if msg.is_empty() { "Enter the code from your authenticator app.".into() } else { msg }));
                        }
                        None => {
                            let _ = ticket.try_set(None);
                            let _ = need_code.try_set(false);
                            let _ = error.try_set(Some(e));
                        }
                    }
                }
            }
        });
    };
    match returned() {
        Some(Ok(t)) => {
            ticket.set(Some(t));
            finish();
        }
        Some(Err(e)) => error.set(Some(e)),
        None => {}
    }
    let code_field = move || {
        need_code.get().then(|| {
            view! {
                <label class="field">
                    <span class="label">"Code from your authenticator app"</span>
                    <input type="text" inputmode="numeric" autocomplete="one-time-code" autofocus
                        prop:value=move || code.get()
                        on:input=move |ev| code.set(event_target_value(&ev))
                        on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                            if ev.key() == "Enter" {
                                ev.prevent_default();
                                finish();
                            }
                        }/>
                    <span class="muted small">"Lost your phone? Enter one of your recovery codes instead."</span>
                </label>
                <button type="button" class="btn primary block" disabled=move || working.get() on:click=move |_| finish()>
                    {move || if working.get() { "Signing in…" } else { "Continue" }}
                </button>
            }
        })
    };
    let button = move || {
        let o = options.get();
        (o.enabled && !need_code.get()).then(|| {
            let hint = match o.password.as_str() {
                "admins" => "Only administrators sign in with a password.",
                "nobody" => "Passwords are switched off: sign in with the button above.",
                _ => "",
            };
            view! {
                <a class="btn block" href="sso/start" rel="external"><Icon name="key"/><span>{format!("Sign in with {}", o.name)}</span></a>
                {(!hint.is_empty()).then(|| view! { <p class="muted small center">{hint}</p> })}
            }
        })
    };
    view! {
        {code_field}
        {button}
    }
}
