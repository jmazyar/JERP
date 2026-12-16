//! Small reusable view pieces.

use leptos::prelude::*;

use crate::fmt;
use crate::icons::Icon;

#[component]
pub fn PageHeader(
    #[prop(into)] title: String,
    #[prop(into)] icon: String,
    #[prop(optional, into)] subtitle: String,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    view! {
        <div class="page-header">
            <div class="page-title">
                <span class="page-icon"><Icon name=icon/></span>
                <div>
                    <h1>{title}</h1>
                    {(!subtitle.is_empty()).then(|| view! { <p class="muted">{subtitle}</p> })}
                </div>
            </div>
            <div class="page-actions">{children.map(|c| c())}</div>
        </div>
    }
}

#[component]
pub fn Kpi(
    #[prop(into)] label: String,
    #[prop(into)] value: String,
    #[prop(into)] icon: String,
    #[prop(optional)] tone: &'static str,
    #[prop(optional, into)] sub: String,
) -> impl IntoView {
    let tone = if tone.is_empty() { "violet" } else { tone };
    view! {
        <div class="kpi">
            <div class=format!("kpi-icon {tone}")><Icon name=icon/></div>
            <div class="kpi-body">
                <span class="kpi-label">{label}</span>
                <strong class="kpi-value">{value}</strong>
                {(!sub.is_empty()).then(|| view! { <span class="kpi-sub">{sub}</span> })}
            </div>
        </div>
    }
}

#[component]
pub fn Badge(#[prop(into)] status: String) -> impl IntoView {
    let cls = fmt::badge_class(&status);
    view! { <span class=cls>{fmt::humanize(&status)}</span> }
}

#[component]
pub fn Avatar(#[prop(into)] name: String, #[prop(optional)] small: bool) -> impl IntoView {
    let hue = fmt::avatar_hue(&name);
    let style = format!("--hue:{hue}");
    let cls = if small { "avatar sm" } else { "avatar" };
    view! { <span class=cls style=style title=name.clone()>{fmt::initials(&name)}</span> }
}

#[component]
pub fn Empty(#[prop(into)] icon: String, #[prop(into)] title: String, #[prop(optional, into)] text: String) -> impl IntoView {
    view! {
        <div class="empty">
            <div class="empty-icon"><Icon name=icon/></div>
            <h3>{title}</h3>
            {(!text.is_empty()).then(|| view! { <p class="muted">{text}</p> })}
        </div>
    }
}

/// Keyboard access for a clickable row or card: Enter on it (not on a button
/// inside) does what a click does. Use with `tabindex="0"`.
pub fn on_enter(open: impl Fn() + 'static) -> impl Fn(web_sys::KeyboardEvent) + 'static {
    move |ev| {
        if ev.key() == "Enter" && ev.target() == ev.current_target() {
            open();
        }
    }
}

/// Five little stars.
pub fn stars(n: u32) -> String {
    (0..5).map(|i| if i < n { '★' } else { '☆' }).collect()
}
