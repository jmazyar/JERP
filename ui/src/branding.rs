//! The company's look in the app: its logo where JERP's would be, its color
//! on buttons and links, and the layout of documents. See
//! `jerp_core::branding` for the settings and how the colors are made.

use jerp_core::branding::{document_css, theme_css, Branding, LogoPosition, HEADER_MAX_BYTES, LOGO_MAX_BYTES};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

use crate::icons::Logo;
use crate::state::{use_app, AppState};

/// The company's logo when it has one (and shows it in the app), else JERP's.
#[component]
pub fn CompanyMark(#[prop(optional)] size: Option<u32>) -> impl IntoView {
    let st = use_app();
    let size = size.unwrap_or(32);
    let look = Memo::new(move |_| st.db.with(|d| (d.settings.branding.logo_in_app, d.settings.branding.logo.clone(), d.settings.company_name.clone())));
    move || {
        let (shown, logo, company) = look.get();
        if shown && !logo.is_empty() {
            view! { <img class="company-logo" src=logo alt=company style=format!("height:{size}px;max-width:{}px", size * 4)/> }.into_any()
        } else {
            view! { <Logo size=size/> }.into_any()
        }
    }
}

/// Does the app show the company's logo instead of JERP's?
pub fn has_logo(st: AppState) -> bool {
    st.db.with(|d| d.settings.branding.logo_in_app && !d.settings.branding.logo.is_empty())
}

/// The logo at the head of a document: the company's, JERP's when it has
/// none, nothing when the company turned it off.
#[component]
pub fn DocLogo() -> impl IntoView {
    let st = use_app();
    let (on, logo, company) = st.db.with_untracked(|d| (d.settings.branding.logo_on_documents, d.settings.branding.logo.clone(), d.settings.company_name.clone()));
    match (on, logo.is_empty()) {
        (false, _) => ().into_any(),
        (true, true) => view! { <Logo size=40/> }.into_any(),
        (true, false) => view! { <img class="doc-logo" src=logo alt=company/> }.into_any(),
    }
}

/// The class of a document's head: where the logo goes.
pub fn doc_head_class(b: &Branding) -> &'static str {
    match b.document.logo_position {
        LogoPosition::Left => "doc-head",
        LogoPosition::Right => "doc-head logo-right",
    }
}

/// [`doc_head_class`] of the company's settings.
pub fn head_class() -> &'static str {
    use_app().db.with_untracked(|d| doc_head_class(&d.settings.branding))
}

/// Keeps the app's colors, the documents' layout and the browser tab's
/// icon in step with the settings.
pub fn apply_look(st: AppState) {
    // The style sheet and the tab's icon, not the whole branding: the
    // careers picture need not be copied on every change of the data.
    let look = Memo::new(move |_| {
        st.db.with(|d| {
            let b = &d.settings.branding;
            let icon = (b.logo_in_app && !b.logo.is_empty()).then(|| b.logo.clone());
            (format!("{}{}", theme_css(b), document_css(b, false)), icon)
        })
    });
    Effect::new(move |_| {
        let (css, logo) = look.get();
        let doc = document();
        let Some(head) = doc.head() else { return };
        let style = doc.get_element_by_id("jerp-look").or_else(|| {
            let el = doc.create_element("style").ok()?;
            el.set_id("jerp-look");
            head.append_child(&el).ok()?;
            Some(el)
        });
        if let Some(style) = style {
            style.set_text_content(Some(&css));
        }
        // The tab's icon: the logo, else JERP's (kept the first time).
        if let Ok(Some(icon)) = doc.query_selector("link[rel~='icon']") {
            if icon.get_attribute("data-jerp").is_none() {
                let _ = icon.set_attribute("data-jerp", &icon.get_attribute("href").unwrap_or_default());
            }
            let href = logo.unwrap_or_else(|| icon.get_attribute("data-jerp").unwrap_or_default());
            let _ = icon.set_attribute("href", &href);
        }
    });
}

fn js_err(e: wasm_bindgen::JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

/// Loads a picture the browser can show.
async fn load_image(src: &str) -> Result<HtmlImageElement, String> {
    let img = HtmlImageElement::new().map_err(js_err)?;
    let done = js_sys::Promise::new(&mut |resolve, reject| {
        img.set_onload(Some(&resolve));
        img.set_onerror(Some(&reject));
    });
    img.set_src(src);
    wasm_bindgen_futures::JsFuture::from(done).await.map_err(|_| "This picture cannot be read. Choose a PNG, JPEG, WebP or SVG file.".to_string())?;
    Ok(img)
}

/// The picture drawn at most `max` pixels wide and high, as a `data:` address
/// of `kind` (`image/png`, `image/webp` or `image/jpeg`). JPEG has no
/// transparency: it is drawn on white.
fn draw(img: &HtmlImageElement, max: f64, kind: &str, quality: f64) -> Result<String, String> {
    let (w, h) = (img.natural_width() as f64, img.natural_height() as f64);
    if w < 1.0 || h < 1.0 {
        return Err("This picture has no size. Save it as PNG and try again.".into());
    }
    let scale = (max / w).min(max / h).min(1.0);
    let (w, h) = ((w * scale).round().max(1.0), (h * scale).round().max(1.0));
    let canvas: HtmlCanvasElement = document().create_element("canvas").map_err(js_err)?.unchecked_into();
    canvas.set_width(w as u32);
    canvas.set_height(h as u32);
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d").map_err(js_err)?.ok_or("No drawing in this browser")?.unchecked_into();
    if kind == "image/jpeg" {
        ctx.set_fill_style_str("#ffffff");
        ctx.fill_rect(0.0, 0.0, w, h);
    }
    ctx.draw_image_with_html_image_element_and_dw_and_dh(img, 0.0, 0.0, w, h).map_err(js_err)?;
    canvas.to_data_url_with_type_and_encoder_options(kind, &wasm_bindgen::JsValue::from_f64(quality)).map_err(js_err)
}

/// The decoded size of a `data:` address.
fn bytes_of(data_url: &str) -> usize {
    data_url.split_once(',').map(|(_, b)| b.len() / 4 * 3).unwrap_or(usize::MAX)
}

/// A picked picture made small enough to keep in the settings: a logo
/// (transparency kept) or a wide header photo. Any picture the browser can
/// show (also SVG and GIF) becomes PNG, WebP or JPEG here, so no script
/// in a file ever reaches the settings.
pub async fn shrink(file: web_sys::File, logo: bool) -> Result<String, String> {
    if !file.type_().starts_with("image/") {
        return Err(format!("{} is not a picture. Choose a PNG, JPEG, WebP or SVG file.", file.name()));
    }
    let bytes = crate::api::read_bytes(&file).await?;
    let kind = if file.type_() == "image/svg+xml" { "image/svg+xml" } else { "image/png" };
    // The browser reads the picture by its contents, whatever the type says.
    let src = format!("data:{kind};base64,{}", jerp_core::files::base64_encode(&bytes));
    let img = load_image(&src).await?;
    let (max_bytes, tries): (usize, &[(f64, &str, f64)]) = if logo {
        (LOGO_MAX_BYTES, &[(600.0, "image/png", 1.0), (600.0, "image/webp", 0.92), (400.0, "image/png", 1.0), (400.0, "image/webp", 0.85), (260.0, "image/webp", 0.8)])
    } else {
        (HEADER_MAX_BYTES, &[(1600.0, "image/jpeg", 0.82), (1200.0, "image/jpeg", 0.78), (900.0, "image/jpeg", 0.72)])
    };
    for (max, kind, quality) in tries {
        let url = draw(&img, *max, kind, *quality)?;
        // A browser that cannot write WebP gives PNG: that is fine too.
        if url.starts_with("data:image/") && bytes_of(&url) <= max_bytes {
            return Ok(url);
        }
    }
    Err("This picture is too detailed to keep, even made smaller. Try a simpler version of it.".into())
}
