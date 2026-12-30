//! Company settings: the logo, the brand color, how documents look and the
//! careers page.

use jerp_core::branding::{color_warning, palette, DocFont, LogoPosition, Paper, DEFAULT_COLOR, PRESET_COLORS};
use jerp_core::Settings;
use leptos::prelude::*;

use super::finance_settings::toggle;
use crate::icons::Icon;
use crate::state::use_app;

/// A text of several lines.
fn area(settings: RwSignal<Settings>, label: &'static str, placeholder: &'static str, get: fn(&Settings) -> String, put: fn(&mut Settings, String)) -> impl IntoView {
    let initial = settings.with_untracked(get);
    view! {
        <label class="field wide">
            <span class="label">{label}</span>
            <textarea rows="3" placeholder=placeholder prop:value=initial on:input=move |ev| { let v = event_target_value(&ev); settings.update(|x| put(x, v)); }></textarea>
        </label>
    }
}

/// The color in use: the chosen one, else JERP's.
fn shown(color: &str) -> String {
    if color.trim().is_empty() {
        DEFAULT_COLOR.to_string()
    } else {
        color.trim().to_lowercase()
    }
}

#[component]
pub fn BrandingSettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let st = use_app();
    let logo = Memo::new(move |_| settings.with(|s| s.branding.logo.clone()));
    let header = Memo::new(move |_| settings.with(|s| s.branding.careers.header_image.clone()));
    let color = Memo::new(move |_| settings.with(|s| shown(&s.branding.color)));
    let reading = RwSignal::new(false);

    // A picked picture is made small (and safe) here, then kept in the form.
    let pick = move |for_logo: bool| {
        move |ev: leptos::ev::Event| {
            let input: web_sys::HtmlInputElement = event_target(&ev);
            let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
            input.set_value("");
            reading.set(true);
            leptos::task::spawn_local(async move {
                let got = crate::branding::shrink(file, for_logo).await;
                // The page may be gone by now.
                let _ = reading.try_set(false);
                match got {
                    Ok(url) => {
                        let _ = settings.try_update(|s| {
                            if for_logo {
                                s.branding.logo = url;
                            } else {
                                s.branding.careers.header_image = url;
                            }
                        });
                    }
                    Err(e) => st.toast(false, e),
                }
            });
        }
    };
    let set_color = move |c: String| settings.update(|s| s.branding.color = if c.eq_ignore_ascii_case(DEFAULT_COLOR) { String::new() } else { c });

    let swatches = PRESET_COLORS
        .iter()
        .map(|(name, c)| {
            let (name, c) = (*name, *c);
            view! {
                <button type="button" title=name aria-label=name style=format!("background:{c}")
                    class=move || if color.get() == c { "swatch active" } else { "swatch" }
                    on:click=move |_| set_color(c.to_string())></button>
            }
        })
        .collect_view();

    let preview = move || {
        palette(&color.get()).map(|p| {
            view! {
                <div class="look-preview" aria-label="Preview of the color">
                    <span class="sample-btn" style=format!("background:linear-gradient(135deg,{},{})", p.brand, p.brand_light)>"Save"</span>
                    <span class="sample-tag" style=format!("background:{};color:{}", p.soft, p.ink)>"Active menu item"</span>
                    <span style=format!("color:{};font-weight:600", p.ink)>"A link"</span>
                    <strong style=format!("color:{};font-size:22px", p.paper_title)>"Invoice"</strong>
                </div>
            }
        })
    };

    let select_paper = move |ev: leptos::ev::Event| {
        if let Some(p) = Paper::parse(&event_target_value(&ev)) {
            settings.update(|s| s.branding.document.paper = p);
        }
    };
    let select_position = move |ev: leptos::ev::Event| {
        if let Some(p) = LogoPosition::parse(&event_target_value(&ev)) {
            settings.update(|s| s.branding.document.logo_position = p);
        }
    };
    let select_font = move |ev: leptos::ev::Event| {
        if let Some(f) = DocFont::parse(&event_target_value(&ev)) {
            settings.update(|s| s.branding.document.font = f);
        }
    };
    let (paper, position, font) = settings.with_untracked(|s| (s.branding.document.paper, s.branding.document.logo_position, s.branding.document.font));

    view! {
        <div class="card">
            <div class="card-head"><h3>"Logo & colors"</h3></div>
            <p class="muted pad">"Your logo and color replace JERP's in the app, on the sign-in and careers pages, and on the documents you print or e-mail. Pictures are made smaller before they are kept (PNG, JPEG, WebP, SVG or GIF; an SVG becomes a picture, so no script in it is kept). Save settings to apply."</p>
            <div class="look-row">
                <div class="look-logo">
                    {move || {
                        let l = logo.get();
                        if l.is_empty() {
                            view! { <span class="muted small">"No logo yet"</span> }.into_any()
                        } else {
                            view! { <img src=l alt="Your logo"/> }.into_any()
                        }
                    }}
                </div>
                <label class="btn ghost">
                    <Icon name="upload"/><span>{move || if reading.get() { "Reading…" } else { "Choose logo" }}</span>
                    <input type="file" accept="image/*" class="hidden" aria-label="Choose logo" on:change=pick(true)/>
                </label>
                {move || (!logo.get().is_empty()).then(|| view! {
                    <button type="button" class="btn ghost" on:click=move |_| settings.update(|s| s.branding.logo.clear())>
                        <Icon name="trash"/><span>"Remove logo"</span>
                    </button>
                })}
            </div>
            {toggle(settings, "Show the logo in the app", "In the menu, on the sign-in and careers pages and as the browser tab's icon.",
                |x| x.branding.logo_in_app, |x, v| x.branding.logo_in_app = v)}
            {toggle(settings, "Show the logo on documents", "Invoices, quotations, orders, payslips, delivery notes and offer letters. Off: no logo at all on them.",
                |x| x.branding.logo_on_documents, |x, v| x.branding.logo_on_documents = v)}
            <div class="pad">
                <span class="label">"Brand color"</span>
                <div class="swatches">
                    {swatches}
                    <input type="color" aria-label="Brand color" prop:value=move || color.get()
                        on:input=move |ev| set_color(event_target_value(&ev))/>
                    <span class="muted small">{move || color.get()}</span>
                </div>
                {preview}
                {move || color_warning(&color.get()).map(|w| view! { <p class="muted small"><Icon name="alert"/>" "{w}</p> })}
                <p class="muted small">"Dark mode uses a lighter shade of it, chosen so that text stays readable."</p>
            </div>
        </div>
        <div class="card">
            <div class="card-head"><h3>"Document layout"</h3></div>
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Paper"</span>
                    <select on:change=select_paper>
                        {Paper::ALL.iter().map(|p| view! { <option value=p.as_str() prop:selected={*p == paper}>{p.label()}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field">
                    <span class="label">"Header"</span>
                    <select on:change=select_position>
                        {LogoPosition::ALL.iter().map(|p| view! { <option value=p.as_str() prop:selected={*p == position}>{p.label()}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field">
                    <span class="label">"Typeface"</span>
                    <select on:change=select_font>
                        {DocFont::ALL.iter().map(|f| view! { <option value=f.as_str() prop:selected={*f == font}>{f.label()}</option> }).collect_view()}
                    </select>
                </label>
            </div>
            {toggle(settings, "Document titles in the brand color", "Off: titles such as Invoice are printed in black.",
                |x| x.branding.document.colored_title, |x, v| x.branding.document.colored_title = v)}
            {toggle(settings, "Company details in columns at the foot", "Address, contact, register and bank side by side, as on a business letter. Off: centred lines. Fill them in under Legal details.",
                |x| x.branding.document.footer_columns, |x, v| x.branding.document.footer_columns = v)}
            <div class="form-grid">
                {area(settings, "Terms on quotations", "Prices are valid for 30 days. Delivery ex works.",
                    |x| x.branding.document.quote_terms.clone(), |x, v| x.branding.document.quote_terms = v)}
                {area(settings, "Terms on order confirmations", "The goods remain our property until paid in full.",
                    |x| x.branding.document.order_terms.clone(), |x, v| x.branding.document.order_terms = v)}
                {area(settings, "Terms on invoices", "Our general terms and conditions apply.",
                    |x| x.branding.document.invoice_terms.clone(), |x, v| x.branding.document.invoice_terms = v)}
            </div>
            <p class="muted small pad">"Payment terms and bank details are printed on invoices by themselves; these texts come after them."</p>
        </div>
        // Only with recruiting (see Add-ons).
        <div class="card" style:display=move || if settings.with(|s| s.module_on(jerp_core::Module::Recruiting)) { "" } else { "none" }>
            <div class="card-head"><h3>"Careers page"</h3></div>
            <p class="muted pad">"The public page where applicants see your open positions. It shows your logo and color; the introduction is under Recruiting & careers page."</p>
            <div class="look-row">
                <div class="look-header" role="img" aria-label="Header picture"
                    style=move || { let h = header.get(); if h.is_empty() { String::new() } else { format!("background-image:url(\"{h}\")") } }>
                </div>
                <label class="btn ghost">
                    <Icon name="upload"/><span>{move || if reading.get() { "Reading…" } else { "Choose header picture" }}</span>
                    <input type="file" accept="image/*" class="hidden" aria-label="Choose header picture" on:change=pick(false)/>
                </label>
                {move || (!header.get().is_empty()).then(|| view! {
                    <button type="button" class="btn ghost" on:click=move |_| settings.update(|s| s.branding.careers.header_image.clear())>
                        <Icon name="trash"/><span>"Remove picture"</span>
                    </button>
                })}
            </div>
            <div class="form-grid">
                {area(settings, "About the company", "Who you are, what you make, how you work and what you offer.",
                    |x| x.branding.careers.about.clone(), |x, v| x.branding.careers.about = v)}
            </div>
        </div>
    }
}
