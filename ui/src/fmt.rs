//! Display formatting.

pub use jerp_core::humanize;

fn symbol(currency: &str) -> &'static str {
    match currency {
        "EUR" => "€",
        "USD" | "CAD" | "AUD" => "$",
        "GBP" => "£",
        "JPY" | "CNY" => "¥",
        "INR" => "₹",
        "TRY" => "₺",
        "IRR" => "﷼",
        _ => "",
    }
}

/// `1234567.8` → `1,234,567.80`
pub fn group(x: f64, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, x.abs());
    let (int, frac) = match s.split_once('.') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (s.clone(), None),
    };
    let mut out = String::new();
    let n = int.len();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(&f);
    }
    if x < 0.0 && (x.abs() * 10f64.powi(decimals as i32)).round() > 0.0 {
        format!("-{out}")
    } else {
        out
    }
}

pub fn money(x: f64, currency: &str) -> String {
    let sym = symbol(currency);
    let neg = x < -0.004;
    let body = group(x.abs(), 2);
    let sign = if neg { "−" } else { "" };
    if sym.is_empty() {
        format!("{sign}{body} {currency}")
    } else {
        format!("{sign}{sym}{body}")
    }
}

/// Short money: `€1.2M`, `€84.3k`.
pub fn compact(x: f64, currency: &str) -> String {
    let sym = symbol(currency);
    let a = x.abs();
    let sign = if x < -0.004 { "−" } else { "" };
    let body = if a >= 1_000_000.0 {
        format!("{:.1}M", a / 1_000_000.0)
    } else if a >= 10_000.0 {
        format!("{:.0}k", a / 1_000.0)
    } else if a >= 1_000.0 {
        format!("{:.1}k", a / 1_000.0)
    } else {
        format!("{a:.0}")
    };
    if sym.is_empty() {
        format!("{sign}{body} {currency}")
    } else {
        format!("{sign}{sym}{body}")
    }
}

/// Number without needless decimals: `3`, `2.5`, `0.125`.
pub fn num(x: f64) -> String {
    if (x - x.round()).abs() < 1e-9 {
        group(x, 0)
    } else {
        let s = format!("{x:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `2026-12-13` → `13 Dec 2026`
pub fn date(s: &str) -> String {
    let parts: Vec<&str> = s.get(..10).unwrap_or(s).split('-').collect();
    if parts.len() != 3 {
        return s.to_string();
    }
    let m: usize = parts[1].parse().unwrap_or(0);
    let d: u32 = parts[2].parse().unwrap_or(0);
    if m == 0 || m > 12 {
        return s.to_string();
    }
    format!("{d} {} {}", MONTHS[m - 1], parts[0])
}

/// `2026-12` → `Dec 2026`
pub fn period(p: &str) -> String {
    let m: usize = p.get(5..7).and_then(|x| x.parse().ok()).unwrap_or(0);
    if m == 0 || m > 12 {
        return p.to_string();
    }
    format!("{} {}", MONTHS[m - 1], p.get(..4).unwrap_or(""))
}

/// `2026-12` → `Dec`
pub fn month_short(p: &str) -> &'static str {
    let m: usize = p.get(5..7).and_then(|x| x.parse().ok()).unwrap_or(0);
    if m == 0 || m > 12 {
        ""
    } else {
        MONTHS[m - 1]
    }
}

pub fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .flat_map(|c| c.to_uppercase())
        .collect()
}

/// Colour class for status badges.
pub fn badge_class(status: &str) -> &'static str {
    match status {
        // CRM & service
        "Converted" | "ClosedWon" | "Resolved" => "badge green",
        "Working" | "Nurturing" | "NeedsAnalysis" | "Negotiation" | "Waiting" | "Warm" => "badge amber",
        "Unqualified" | "ClosedLost" | "Hot" | "Aborted" => "badge red",
        "Prospecting" | "Qualification" | "Open" | "Cold" => "badge blue",
        "Closed" => "badge gray",
        "Posted" | "Paid" | "Done" | "Hired" | "Won" | "Approved" | "Active" | "Published" | "Received"
        | "Delivered" | "Completed" | "Invoiced" | "Billed" | "Incoming" | "Production" | "Receipt" => "badge green",
        "Draft" | "Pending" | "Partial" | "Quotation" | "Planned" | "Screening" | "Interview" | "InProgress"
        | "Review" | "Scheduled" | "Proposal" | "Qualified" | "Contacted" | "OnLeave" | "OnHold" | "Ordered"
        | "Confirmed" | "Offer" | "High" | "Adjustment" | "Transfer" => "badge amber",
        "Cancelled" | "Rejected" | "Lost" | "Terminated" | "Disposed" | "Urgent" | "Outgoing" | "Delivery"
        | "Consumption" | "Overdue" => "badge red",
        "New" | "Applied" | "Todo" | "Medium" => "badge blue",
        // operations
        "Matched" | "Booked" | "Passed" | "Operational" | "Credited" | "Preventive" | "Final" => "badge green",
        "Unmatched" | "Submitted" | "Return" | "Corrective" | "InProcess" => "badge amber",
        "Failed" | "Down" | "Expired" => "badge red",
        "Retired" | "Archived" => "badge gray",
        "Service" | "Subscription" | "Maintenance" | "Support" | "Inspection" | "Monthly" | "Quarterly" | "Yearly" => "badge blue",
        // recruiting
        "Accepted" | "StrongYes" | "Yes" => "badge green",
        "PendingApproval" => "badge amber",
        "Sent" => "badge blue",
        "Declined" | "No" | "StrongNo" => "badge red",
        "Withdrawn" => "badge gray",
        _ => "badge gray",
    }
}

/// Deterministic avatar colour for a name.
pub fn avatar_hue(name: &str) -> u32 {
    name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 360
}

pub fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// `2026-12-14T10:05:00` → `14 Dec 2026, 10:05`
pub fn datetime(s: &str) -> String {
    match s.get(11..16) {
        Some(hm) if s.len() >= 16 => format!("{}, {hm}", date(s)),
        _ => date(s),
    }
}

/// Milliseconds since 1970 of a `YYYY-MM-DDTHH:MM:SS` time (read as local time).
pub fn time_ms(s: &str) -> Option<f64> {
    let ms = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(s)).get_time();
    (!ms.is_nan()).then_some(ms)
}

/// How long ago, from an age in milliseconds: "just now", "5 min ago", "3 h ago".
pub fn ago(age_ms: f64) -> String {
    let s = (age_ms / 1000.0).max(0.0) as u64;
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        _ => {
            let d = s / 86_400;
            if d == 1 { "yesterday".into() } else { format!("{d} days ago") }
        }
    }
}

/// `3725` seconds → `1 h 2 min`
pub fn duration(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else if m > 0 {
        format!("{m} min")
    } else {
        format!("{secs} s")
    }
}

/// `123456` bytes → `120.6 KB`
pub fn bytes(n: u64) -> String {
    let x = n as f64;
    if x >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", x / 1024.0 / 1024.0 / 1024.0)
    } else if x >= 1024.0 * 1024.0 {
        format!("{:.1} MB", x / 1024.0 / 1024.0)
    } else if x >= 1024.0 {
        format!("{:.1} KB", x / 1024.0)
    } else {
        format!("{n} B")
    }
}
