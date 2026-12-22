//! Tiny dependency-free SVG charts. Colours come from CSS classes so they
//! follow the light/dark theme automatically.

use jerp_core::ForecastRow;

use crate::fmt;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Grouped bars: `(label, a, b)` — e.g. income vs expenses per month.
pub fn bars(data: &[(String, f64, f64)], currency: &str) -> String {
    let (w, h, pad_l, pad_b, pad_t) = (640.0, 240.0, 56.0, 28.0, 12.0);
    let max = data.iter().map(|d| d.1.max(d.2)).fold(0.0_f64, f64::max).max(1.0);
    let nice = nice_max(max);
    let plot_w = w - pad_l - 8.0;
    let plot_h = h - pad_b - pad_t;
    let n = data.len().max(1) as f64;
    let group = plot_w / n;
    let bw = (group * 0.32).min(26.0);
    let mut s = format!(r#"<svg viewBox="0 0 {w} {h}" class="chart-svg" role="img" preserveAspectRatio="xMidYMid meet">"#);
    for i in 0..=4 {
        let v = nice * i as f64 / 4.0;
        let y = pad_t + plot_h - plot_h * (v / nice);
        s += &format!(
            r#"<line x1="{pad_l}" x2="{}" y1="{y:.1}" y2="{y:.1}" class="grid"/><text x="{}" y="{:.1}" class="axis" text-anchor="end">{}</text>"#,
            w - 8.0,
            pad_l - 8.0,
            y + 4.0,
            esc(&fmt::compact(v, currency))
        );
    }
    for (i, (label, a, b)) in data.iter().enumerate() {
        let x0 = pad_l + group * i as f64 + group / 2.0;
        let ha = plot_h * (a.max(0.0) / nice);
        let hb = plot_h * (b.max(0.0) / nice);
        s += &format!(
            r#"<rect x="{:.1}" y="{:.1}" width="{bw:.1}" height="{ha:.1}" rx="4" class="bar-a"><title>{}: {}</title></rect>"#,
            x0 - bw - 2.0,
            pad_t + plot_h - ha,
            esc(label),
            esc(&fmt::money(*a, currency))
        );
        s += &format!(
            r#"<rect x="{:.1}" y="{:.1}" width="{bw:.1}" height="{hb:.1}" rx="4" class="bar-b"><title>{}: {}</title></rect>"#,
            x0 + 2.0,
            pad_t + plot_h - hb,
            esc(label),
            esc(&fmt::money(*b, currency))
        );
        s += &format!(
            r#"<text x="{x0:.1}" y="{}" class="axis" text-anchor="middle">{}</text>"#,
            h - 8.0,
            esc(fmt::month_short(label))
        );
    }
    s += "</svg>";
    s
}

/// Stacked bars per month (closed, commit, best case, pipeline) with the
/// weighted pipeline as dots.
pub fn forecast(rows: &[ForecastRow], currency: &str) -> String {
    let (w, h, pad_l, pad_b, pad_t) = (680.0, 250.0, 60.0, 28.0, 12.0);
    let max = rows.iter().map(|r| r.closed + r.commit + r.best_case + r.pipeline).fold(0.0_f64, f64::max);
    let top = nice_max(max);
    let plot_w = w - pad_l - 8.0;
    let plot_h = h - pad_b - pad_t;
    let group = plot_w / rows.len().max(1) as f64;
    let bw = (group * 0.5).min(46.0);
    let y = |v: f64| pad_t + plot_h - plot_h * (v / top);
    let mut s = format!(r#"<svg viewBox="0 0 {w} {h}" class="chart-svg" role="img" preserveAspectRatio="xMidYMid meet">"#);
    for i in 0..=4 {
        let v = top * i as f64 / 4.0;
        s += &format!(
            r#"<line x1="{pad_l}" x2="{}" y1="{:.1}" y2="{:.1}" class="grid"/><text x="{}" y="{:.1}" class="axis" text-anchor="end">{}</text>"#,
            w - 8.0,
            y(v),
            y(v),
            pad_l - 8.0,
            y(v) + 4.0,
            esc(&fmt::compact(v, currency))
        );
    }
    for (i, r) in rows.iter().enumerate() {
        let x = pad_l + group * i as f64 + (group - bw) / 2.0;
        let mut base = 0.0;
        for (val, cls, label) in [
            (r.closed, "fc-closed", "Closed"),
            (r.commit, "fc-commit", "Commit"),
            (r.best_case, "fc-best", "Best case"),
            (r.pipeline, "fc-pipe", "Pipeline"),
        ] {
            if val > 0.0 {
                let y1 = y(base + val);
                let hgt = y(base) - y1;
                s += &format!(
                    r#"<rect x="{x:.1}" y="{y1:.1}" width="{bw:.1}" height="{hgt:.1}" class="{cls}"><title>{} · {label}: {}</title></rect>"#,
                    esc(&fmt::period(&r.period)),
                    esc(&fmt::money(val, currency))
                );
                base += val;
            }
        }
        if r.weighted > 0.0 {
            s += &format!(
                r#"<circle cx="{:.1}" cy="{:.1}" r="5" class="fc-weighted"><title>Weighted: {}</title></circle>"#,
                x + bw / 2.0,
                y(r.weighted),
                esc(&fmt::money(r.weighted, currency))
            );
        }
        s += &format!(
            r#"<text x="{:.1}" y="{}" class="axis" text-anchor="middle">{}</text>"#,
            x + bw / 2.0,
            h - 8.0,
            esc(&fmt::period(&r.period))
        );
    }
    s + "</svg>"
}

fn nice_max(x: f64) -> f64 {
    if x <= 0.0 || !x.is_finite() {
        return 1.0;
    }
    let p = 10f64.powf(x.log10().floor());
    for m in [1.0, 2.0, 2.5, 5.0, 10.0] {
        if m * p >= x {
            return m * p;
        }
    }
    10.0 * p
}

pub const PALETTE: [&str; 8] = ["#6d5dfc", "#22c3a6", "#f59e0b", "#ef4444", "#3b82f6", "#ec4899", "#14b8a6", "#8b5cf6"];

/// Donut chart for shares.
pub fn donut(data: &[(String, f64)], center: &str, caption: &str) -> String {
    let total: f64 = data.iter().map(|d| d.1).sum::<f64>().max(0.0001);
    let (cx, cy, r) = (90.0, 90.0, 70.0);
    let circ = 2.0 * std::f64::consts::PI * r;
    let mut s = String::from(r#"<svg viewBox="0 0 180 180" class="donut-svg" role="img">"#);
    s += &format!(r#"<circle cx="{cx}" cy="{cy}" r="{r}" class="donut-track"/>"#);
    let mut offset = 0.0;
    for (i, (label, v)) in data.iter().enumerate() {
        let len = circ * v / total;
        s += &format!(
            r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="none" stroke="{}" stroke-width="22" stroke-dasharray="{len:.2} {:.2}" stroke-dashoffset="{:.2}" transform="rotate(-90 {cx} {cy})"><title>{}: {}</title></circle>"#,
            PALETTE[i % PALETTE.len()],
            circ - len,
            -offset,
            esc(label),
            fmt::num(*v)
        );
        offset += len;
    }
    s += &format!(
        r#"<text x="{cx}" y="{}" text-anchor="middle" class="donut-num">{}</text><text x="{cx}" y="{}" text-anchor="middle" class="donut-cap">{}</text></svg>"#,
        cy + 4.0,
        esc(center),
        cy + 24.0,
        esc(caption)
    );
    s
}

/// One week of the cash forecast: its label, receipts, payments and closing cash.
pub type CashBar = (String, f64, f64, f64);

/// The cash forecast: receipts and payments of each week as bars, the
/// closing cash as a line whose points turn red below `minimum`, and the
/// minimum as a dashed line.
pub fn cash_forecast(weeks: &[CashBar], minimum: f64, currency: &str) -> String {
    let (w, h, pad_l, pad_b, pad_t) = (680.0, 260.0, 64.0, 28.0, 12.0);
    let high = weeks.iter().map(|x| x.1.max(x.2).max(x.3)).fold(minimum.max(0.0), f64::max);
    let low = weeks.iter().map(|x| x.3).fold(minimum.min(0.0), f64::min);
    let top = nice_max(high);
    let bottom = if low < 0.0 { -nice_max(-low) } else { 0.0 };
    let span = (top - bottom).max(1.0);
    let plot_w = w - pad_l - 8.0;
    let plot_h = h - pad_b - pad_t;
    let y = |v: f64| pad_t + plot_h - plot_h * ((v - bottom) / span);
    let mut s = format!(r#"<svg viewBox="0 0 {w} {h}" class="chart-svg" role="img" preserveAspectRatio="xMidYMid meet">"#);
    for i in 0..=4 {
        let v = bottom + span * i as f64 / 4.0;
        s += &format!(
            r#"<line x1="{pad_l}" x2="{}" y1="{:.1}" y2="{:.1}" class="grid"/><text x="{}" y="{:.1}" class="axis" text-anchor="end">{}</text>"#,
            w - 8.0,
            y(v),
            y(v),
            pad_l - 8.0,
            y(v) + 4.0,
            esc(&compact_or_zero(v, currency))
        );
    }
    let group = plot_w / weeks.len().max(1) as f64;
    let bw = (group * 0.3).min(16.0);
    let zero = y(0.0);
    let mut line = String::new();
    let mut dots = String::new();
    for (i, (label, receipts, payments, closing)) in weeks.iter().enumerate() {
        let cx = pad_l + group * i as f64 + group / 2.0;
        for (v, x, cls, what) in [(*receipts, cx - bw - 1.0, "cf-in", "Receipts"), (*payments, cx + 1.0, "cf-out", "Payments")] {
            let top_y = y(v.max(0.0));
            s += &format!(
                r#"<rect x="{x:.1}" y="{top_y:.1}" width="{bw:.1}" height="{:.1}" rx="3" class="{cls}"><title>{} · {what}: {}</title></rect>"#,
                (zero - top_y).max(0.0),
                esc(label),
                esc(&fmt::money(v, currency))
            );
        }
        let cy = y(*closing);
        line += &format!("{}{cx:.1},{cy:.1}", if i == 0 { "" } else { " " });
        let cls = if *closing < minimum { "cf-dot cf-low" } else { "cf-dot" };
        dots += &format!(
            r#"<circle cx="{cx:.1}" cy="{cy:.1}" r="4" class="{cls}"><title>{} · Closing cash: {}</title></circle>"#,
            esc(label),
            esc(&fmt::money(*closing, currency))
        );
        s += &format!(r#"<text x="{cx:.1}" y="{}" class="axis" text-anchor="middle">{}</text>"#, h - 8.0, esc(label));
    }
    s += &format!(
        r#"<line x1="{pad_l}" x2="{}" y1="{:.1}" y2="{:.1}" class="cf-min"><title>Minimum cash: {}</title></line>"#,
        w - 8.0,
        y(minimum),
        y(minimum),
        esc(&fmt::money(minimum, currency))
    );
    s += &format!(r#"<polyline points="{line}" class="cf-line"/>{dots}</svg>"#);
    s
}

/// An axis label: `0` without a currency sign.
fn compact_or_zero(v: f64, currency: &str) -> String {
    if v.abs() < 0.005 {
        "0".into()
    } else {
        fmt::compact(v, currency)
    }
}
