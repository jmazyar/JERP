//! The company's look: its logo, its brand color, the layout of printed
//! documents and the careers page.
//!
//! Images are kept in the settings as `data:` addresses (PNG, JPEG or WebP,
//! never SVG: an SVG file can carry scripts). The app shrinks them before
//! saving; [`check_branding`] refuses anything else or anything too large,
//! so every edition (browser, desktop, company server) shows them the same
//! way, also offline and on the signed-out careers and sign-in pages.

use serde::{Deserialize, Serialize};

use crate::files::base64_decode;
use crate::model::Settings;

/// The largest logo, in bytes (after decoding).
pub const LOGO_MAX_BYTES: usize = 200 * 1024;
/// The largest careers page header image, in bytes (after decoding).
pub const HEADER_MAX_BYTES: usize = 600 * 1024;
/// The longest text of the terms printed on a document, in characters.
pub const TERMS_MAX_CHARS: usize = 4000;
/// JERP's own purple: the look when the company chose no color.
pub const DEFAULT_COLOR: &str = "#6d5dfc";
/// Colors offered with one click (name, color).
pub const PRESET_COLORS: &[(&str, &str)] = &[
    ("JERP purple", "#6d5dfc"),
    ("Blue", "#2563eb"),
    ("Navy", "#1e3a8a"),
    ("Teal", "#0d9488"),
    ("Green", "#15803d"),
    ("Orange", "#c2410c"),
    ("Red", "#b91c1c"),
    ("Pink", "#be185d"),
    ("Graphite", "#334155"),
];

/// The company's look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Branding {
    /// The logo as a `data:image/...;base64,` address (empty: none).
    pub logo: String,
    /// Show the logo in the app's sidebar, on the sign-in page and as the
    /// browser tab's icon.
    pub logo_in_app: bool,
    /// Show the logo on printed and e-mailed documents.
    pub logo_on_documents: bool,
    /// The brand color, `#rrggbb` (empty: JERP's own).
    pub color: String,
    /// How printed documents look.
    pub document: DocumentLayout,
    /// The public careers page.
    pub careers: CareersLook,
}

impl Default for Branding {
    fn default() -> Self {
        Branding {
            logo: String::new(),
            logo_in_app: true,
            logo_on_documents: true,
            color: String::new(),
            document: DocumentLayout::default(),
            careers: CareersLook::default(),
        }
    }
}

/// The paper documents are printed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Paper {
    #[default]
    A4,
    Letter,
}

/// Where the logo and the company's address go in a document's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LogoPosition {
    /// Logo and address on the left, the document's title on the right.
    #[default]
    Left,
    /// The title on the left, logo and address on the right.
    Right,
}

/// The typeface of documents. Only fonts every computer has: a document
/// must look the same when the customer opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DocFont {
    /// The app's own sans-serif.
    #[default]
    Modern,
    /// A serif, as in a letter.
    Classic,
    /// A plain, narrow sans-serif.
    Clean,
}

macro_rules! choice {
    ($name:ident { $($v:ident => $label:literal),+ $(,)? }) => {
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),+];
            pub fn as_str(&self) -> &'static str {
                match self { $($name::$v => stringify!($v)),+ }
            }
            pub fn parse(s: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|x| x.as_str() == s)
            }
            pub fn label(&self) -> &'static str {
                match self { $($name::$v => $label),+ }
            }
        }
    };
}

choice!(Paper { A4 => "A4 (210 × 297 mm)", Letter => "US Letter (8.5 × 11 in)" });
choice!(LogoPosition { Left => "Logo on the left, title on the right", Right => "Title on the left, logo on the right" });
choice!(DocFont { Modern => "Modern (sans-serif)", Classic => "Classic (serif)", Clean => "Clean (narrow sans-serif)" });

impl DocFont {
    /// The CSS font list.
    pub fn css(&self) -> &'static str {
        match self {
            DocFont::Modern => "\"Inter\", \"Segoe UI\", system-ui, -apple-system, Roboto, \"Helvetica Neue\", Arial, sans-serif",
            DocFont::Classic => "Georgia, Cambria, \"Times New Roman\", Times, serif",
            DocFont::Clean => "\"Helvetica Neue\", Helvetica, Arial, \"Liberation Sans\", sans-serif",
        }
    }
}

/// How printed documents (invoices, quotes, orders, payslips, delivery
/// notes, offer letters) look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocumentLayout {
    pub paper: Paper,
    pub logo_position: LogoPosition,
    pub font: DocFont,
    /// The document's title ("Invoice") in the brand color; off: in black.
    pub colored_title: bool,
    /// The company's details in the footer of sales documents in columns
    /// (address, contact, register, bank), as German business letters have
    /// them; off: centred lines.
    pub footer_columns: bool,
    /// Printed on every quotation (validity, conditions …).
    pub quote_terms: String,
    /// Printed on every order confirmation (delivery, retention of title …).
    pub order_terms: String,
    /// Printed on every invoice, after the payment terms.
    pub invoice_terms: String,
}

impl Default for DocumentLayout {
    fn default() -> Self {
        DocumentLayout {
            paper: Paper::A4,
            logo_position: LogoPosition::Left,
            font: DocFont::Modern,
            colored_title: true,
            footer_columns: false,
            quote_terms: String::new(),
            order_terms: String::new(),
            invoice_terms: String::new(),
        }
    }
}

/// The public careers page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CareersLook {
    /// A picture behind the page's title, as a `data:image/...;base64,` address.
    pub header_image: String,
    /// About the company, shown above the open positions.
    pub about: String,
}

// ───────────────────────────── checks ─────────────────────────────

/// The kind of a picture by its first bytes: PNG, JPEG or WebP only.
fn image_kind(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("png")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpeg")
    } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(&b"WEBP"[..]) {
        Some("webp")
    } else {
        None
    }
}

/// Checks a picture kept as a `data:` address: PNG, JPEG or WebP whose
/// contents match its type, at most `max` bytes. Empty is fine (none).
pub fn check_image(what: &str, data_url: &str, max: usize) -> Result<(), String> {
    if data_url.is_empty() {
        return Ok(());
    }
    let refuse = || format!("The {what} must be a PNG, JPEG or WebP picture");
    let rest = data_url.strip_prefix("data:image/").ok_or_else(refuse)?;
    let (kind, encoded) = rest.split_once(";base64,").ok_or_else(refuse)?;
    let kind = match kind {
        "png" => "png",
        "jpeg" | "jpg" => "jpeg",
        "webp" => "webp",
        _ => return Err(refuse()),
    };
    let bytes = base64_decode(encoded).map_err(|_| refuse())?;
    if image_kind(&bytes) != Some(kind) {
        return Err(format!("The {what} is not a real {} picture, or it is damaged", kind.to_uppercase()));
    }
    if bytes.len() > max {
        return Err(format!("The {what} is too large ({} KB): at most {} KB", bytes.len().div_ceil(1024), max / 1024));
    }
    Ok(())
}

/// A color as `#rrggbb` (any case).
pub fn parse_color(c: &str) -> Option<(u8, u8, u8)> {
    let hex = c.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    let at = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some((at(0)?, at(2)?, at(4)?))
}

/// Refuses a look the app cannot show: a broken picture, an unknown color,
/// endless terms.
pub fn check_branding(b: &Branding) -> Result<(), String> {
    check_image("logo", &b.logo, LOGO_MAX_BYTES)?;
    check_image("careers page picture", &b.careers.header_image, HEADER_MAX_BYTES)?;
    if !b.color.trim().is_empty() && parse_color(&b.color).is_none() {
        return Err(format!("{} is not a color: use the form #1a2b3c", b.color.trim()));
    }
    let d = &b.document;
    for (what, text) in [("quotations", &d.quote_terms), ("order confirmations", &d.order_terms), ("invoices", &d.invoice_terms), ("the careers page", &b.careers.about)] {
        if text.chars().count() > TERMS_MAX_CHARS {
            return Err(format!("The text for {what} is too long: at most {TERMS_MAX_CHARS} characters"));
        }
    }
    Ok(())
}

// ───────────────────────────── colors ─────────────────────────────

type Rgb = (f64, f64, f64);

fn rgb(c: (u8, u8, u8)) -> Rgb {
    (c.0 as f64, c.1 as f64, c.2 as f64)
}

fn hex(c: Rgb) -> String {
    let b = |x: f64| x.round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.0), b(c.1), b(c.2))
}

/// `a` moved towards `b` by `t` (0: a, 1: b).
fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

/// Relative luminance (WCAG 2).
fn luminance(c: Rgb) -> f64 {
    let ch = |x: f64| {
        let s = x / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c.0) + 0.7152 * ch(c.1) + 0.0722 * ch(c.2)
}

/// The WCAG contrast ratio of two colors (1 to 21).
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The contrast ratio of two `#rrggbb` colors (1 when either is no color).
pub fn contrast_ratio(a: &str, b: &str) -> f64 {
    match (parse_color(a), parse_color(b)) {
        (Some(a), Some(b)) => contrast(rgb(a), rgb(b)),
        _ => 1.0,
    }
}

const WHITE: Rgb = (255.0, 255.0, 255.0);
const BLACK: Rgb = (0.0, 0.0, 0.0);
/// The dark theme's cards (`--surface` in the style sheet).
const DARK_SURFACE: Rgb = (23.0, 26.0, 46.0);

/// `c` moved towards `to` in small steps until it reaches `ratio` against `on`.
fn until_readable(c: Rgb, to: Rgb, on: Rgb, ratio: f64) -> Rgb {
    let mut t: f64 = 0.0;
    let mut out = c;
    while contrast(out, on) < ratio && t < 1.0 {
        t += 0.04;
        out = mix(c, to, t.min(1.0));
    }
    out
}

/// The shades the app needs of one brand color.
#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    /// Buttons, links and highlights.
    pub brand: String,
    /// The lighter end of buttons' gradient.
    pub brand_light: String,
    /// Pale backgrounds (the active menu item, icons' tiles).
    pub soft: String,
    /// Small text on `soft` and on white, readable (4.5:1).
    pub ink: String,
    /// The dark theme: the color, light enough to read on dark cards.
    pub dark_brand: String,
    pub dark_soft: String,
    pub dark_ink: String,
    /// The deep background of the sign-in and careers pages.
    pub deep: String,
    /// The second, paler glow on those backgrounds.
    pub accent: String,
    /// The color as `r, g, b`, for shadows.
    pub rgb: String,
    /// The color of a document's title on paper: the brand color, or a
    /// darker shade where it is too light to read.
    pub paper_title: String,
}

/// The shades of `color` (`#rrggbb`), or `None` when it is no color.
pub fn palette(color: &str) -> Option<Palette> {
    let c = rgb(parse_color(color)?);
    let soft = mix(c, WHITE, 0.88);
    let dark_brand = until_readable(c, WHITE, DARK_SURFACE, 4.5);
    let dark_soft = mix(c, DARK_SURFACE, 0.78);
    Some(Palette {
        brand: hex(c),
        brand_light: hex(mix(c, WHITE, 0.22)),
        soft: hex(soft),
        ink: hex(until_readable(c, BLACK, soft, 4.5)),
        dark_brand: hex(dark_brand),
        dark_soft: hex(dark_soft),
        dark_ink: hex(until_readable(dark_brand, WHITE, dark_soft, 4.5)),
        deep: hex(mix(c, BLACK, 0.62)),
        accent: hex(mix(c, WHITE, 0.45)),
        rgb: format!("{}, {}, {}", c.0 as u8, c.1 as u8, c.2 as u8),
        // Large text: 3:1 is enough.
        paper_title: hex(until_readable(c, BLACK, WHITE, 3.0)),
    })
}

/// What makes the color hard to use, if anything (shown under the color picker).
pub fn color_warning(color: &str) -> Option<String> {
    let c = rgb(parse_color(color)?);
    let on_white = contrast(c, WHITE);
    if on_white < 3.0 {
        Some(format!(
            "This color is light: white text on buttons is hard to read (contrast {on_white:.1}:1, 4.5:1 is recommended). Links and titles use a darker shade of it."
        ))
    } else if on_white < 4.5 {
        Some(format!("White text on buttons in this color is a little hard to read (contrast {on_white:.1}:1, 4.5:1 is recommended)."))
    } else {
        None
    }
}

/// The style sheet that gives the app the company's color: empty for
/// JERP's own. It goes after the app's style sheet and wins over it.
pub fn theme_css(b: &Branding) -> String {
    let color = b.color.trim();
    if color.is_empty() || color.eq_ignore_ascii_case(DEFAULT_COLOR) {
        return String::new();
    }
    let Some(p) = palette(color) else { return String::new() };
    format!(
        ":root{{--brand:{b};--brand-soft:{s};--brand-ink:{i};--brand-light:{l};--brand-rgb:{rgb};--brand-deep:{d};--brand-accent:{a}}}\
@media screen{{[data-theme=\"dark\"]{{--brand:{db};--brand-soft:{ds};--brand-ink:{di}}}}}",
        b = p.brand,
        s = p.soft,
        i = p.ink,
        l = p.brand_light,
        rgb = p.rgb,
        d = p.deep,
        a = p.accent,
        db = p.dark_brand,
        ds = p.dark_soft,
        di = p.dark_ink,
    )
}

/// The style sheet of documents: paper size, typeface and title color.
/// `paper`: for a document that stands on its own (an e-mail attachment),
/// with fixed colors; else for the app, where the theme's colors apply.
pub fn document_css(b: &Branding, paper: bool) -> String {
    let d = &b.document;
    let size = match d.paper {
        Paper::A4 => "A4",
        Paper::Letter => "letter",
    };
    let mut css = format!("@page{{size:{size};margin:14mm}}.doc{{font-family:{}}}", d.font.css());
    if !d.colored_title {
        css.push_str(".doc-title h2{color:inherit}");
    } else if paper {
        let title = palette(b.color.trim()).map(|p| p.paper_title).unwrap_or_else(|| "#5b4ee0".into());
        css.push_str(&format!(".doc-title h2{{color:{title}}}"));
    }
    css
}

/// The company's details for the footer of sales documents, in columns:
/// who (name, address), contact, register and management, bank and tax.
/// Empty columns are left out.
pub fn footer_columns(s: &Settings) -> Vec<Vec<String>> {
    let l = &s.legal;
    let some = |v: &str| (!v.trim().is_empty()).then(|| v.trim().to_string());
    let labelled = |label: &str, v: &str| some(v).map(|v| format!("{label} {v}"));
    let name = if l.legal_form.trim().is_empty() || s.company_name.contains(l.legal_form.trim()) {
        s.company_name.clone()
    } else {
        format!("{} {}", s.company_name, l.legal_form.trim())
    };
    let columns: [Vec<String>; 4] = [
        [some(&name), some(&s.address), some(&s.city), some(&s.country)].into_iter().flatten().collect(),
        [some(&s.phone), some(&s.email), some(&s.website)].into_iter().flatten().collect(),
        [
            some(&l.register_court),
            some(&l.register_number),
            some(&l.managing_directors).map(|d| format!("Managing directors: {d}")),
            labelled("Tax number", &l.tax_number),
            labelled("VAT ID", &s.tax_id),
        ]
        .into_iter()
        .flatten()
        .collect(),
        [some(&l.bank_name), labelled("IBAN", &s.bank_iban), labelled("BIC", &s.bank_bic)].into_iter().flatten().collect(),
    ];
    columns.into_iter().filter(|c| !c.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::base64_encode;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];

    fn data(kind: &str, bytes: &[u8]) -> String {
        format!("data:image/{kind};base64,{}", base64_encode(bytes))
    }

    #[test]
    fn only_real_png_jpeg_and_webp_pictures_are_taken() {
        assert!(check_image("logo", "", 10).is_ok());
        assert!(check_image("logo", &data("png", PNG), 1000).is_ok());
        assert!(check_image("logo", &data("jpeg", &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2]), 1000).is_ok());
        assert!(check_image("logo", &data("webp", b"RIFF\x10\0\0\0WEBPVP8 "), 1000).is_ok());
        // Scripts in pictures, pages and other types are refused.
        assert!(check_image("logo", &data("svg+xml", b"<svg onload=\"alert(1)\"/>"), 1000).is_err());
        assert!(check_image("logo", "data:text/html;base64,PGgxPg==", 1000).is_err());
        assert!(check_image("logo", "https://example.com/logo.png", 1000).is_err());
        // A type that does not match the contents.
        assert!(check_image("logo", &data("jpeg", PNG), 1000).is_err());
        assert!(check_image("logo", "data:image/png;base64,!!!", 1000).is_err());
        let big = [PNG, &[0u8; 2048][..]].concat();
        let err = check_image("logo", &data("png", &big), 1024).unwrap_err();
        assert!(err.contains("too large"), "{err}");
    }

    #[test]
    fn colors_are_checked_and_long_texts_refused() {
        let mut b = Branding { color: "#1A2b3C".into(), ..Default::default() };
        assert!(check_branding(&b).is_ok());
        b.color = "blue".into();
        assert!(check_branding(&b).is_err());
        b.color = String::new();
        b.document.invoice_terms = "x".repeat(TERMS_MAX_CHARS + 1);
        assert!(check_branding(&b).unwrap_err().contains("invoices"));
    }

    #[test]
    fn the_shades_of_a_color_stay_readable() {
        for (_, c) in PRESET_COLORS.iter().chain(&[("yellow", "#ffd400"), ("near white", "#f0f0f0"), ("black", "#000000")]) {
            let p = palette(c).unwrap();
            assert!(contrast_ratio(&p.ink, &p.soft) >= 4.5, "{c}: ink {} on {}", p.ink, p.soft);
            assert!(contrast_ratio(&p.dark_ink, &p.dark_soft) >= 4.5, "{c}: dark ink {} on {}", p.dark_ink, p.dark_soft);
            assert!(contrast_ratio(&p.dark_brand, "#171a2e") >= 4.5, "{c}: dark {}", p.dark_brand);
            assert!(contrast_ratio(&p.paper_title, "#ffffff") >= 3.0, "{c}: title {}", p.paper_title);
        }
        assert!(color_warning("#ffd400").is_some());
        assert!(color_warning("#1e3a8a").is_none());
        assert!(palette("nope").is_none());
    }

    #[test]
    fn the_default_look_adds_no_styles() {
        assert_eq!(theme_css(&Branding::default()), "");
        assert_eq!(theme_css(&Branding { color: DEFAULT_COLOR.to_uppercase(), ..Default::default() }), "");
        let css = theme_css(&Branding { color: "#0d9488".into(), ..Default::default() });
        assert!(css.contains("--brand:#0d9488") && css.contains("data-theme"), "{css}");
    }

    #[test]
    fn documents_get_their_paper_font_and_title_color() {
        let mut b = Branding::default();
        let css = document_css(&b, true);
        assert!(css.contains("size:A4") && css.contains("#5b4ee0"), "{css}");
        b.document.paper = Paper::Letter;
        b.document.font = DocFont::Classic;
        b.color = "#ffd400".into();
        let css = document_css(&b, true);
        assert!(css.contains("size:letter") && css.contains("Georgia"), "{css}");
        // Yellow is too light for a title on paper: a darker shade of it.
        assert!(!css.contains("#ffd400"), "{css}");
        b.document.colored_title = false;
        assert!(document_css(&b, false).contains("color:inherit"));
        // Choices go by name.
        assert_eq!(Paper::parse("Letter"), Some(Paper::Letter));
        assert_eq!(LogoPosition::parse(LogoPosition::Right.as_str()), Some(LogoPosition::Right));
    }

    #[test]
    fn the_footer_columns_leave_out_what_is_empty() {
        let mut s = Settings { company_name: "Acme".into(), address: "Main St 1".into(), city: "Berlin".into(), ..Default::default() };
        s.country = String::new();
        s.phone = String::new();
        s.email = String::new();
        s.website = String::new();
        s.tax_id = "DE123".into();
        s.bank_iban = String::new();
        s.bank_bic = String::new();
        s.legal = Default::default();
        let cols = footer_columns(&s);
        assert_eq!(cols, vec![vec!["Acme".to_string(), "Main St 1".into(), "Berlin".into()], vec!["VAT ID DE123".to_string()]]);
    }
}
