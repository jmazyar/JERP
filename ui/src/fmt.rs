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

/// An amount with its unit: `1 day`, `0 days`, `2.5 days`.
fn units(x: f64, one: &str, many: &str) -> String {
    if (x - 1.0).abs() < 1e-9 {
        format!("1 {one}")
    } else {
        format!("{} {many}", num(x))
    }
}

/// A number of days: `1 day`, `0 days`, `2.5 days`.
pub fn days(x: f64) -> String {
    units(x, "day", "days")
}

/// A number of hours: `1 hour`, `7.5 hours`.
pub fn hours(x: f64) -> String {
    units(x, "hour", "hours")
}

/// A count with its noun: `count(1, "line", "lines")` → `1 line`, `3 lines`.
pub fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{} {many}", group(n as f64, 0))
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

thread_local! {
    /// How the signed-in person writes dates (see `crate::prefs`).
    static DATES: std::cell::Cell<jerp_core::DateFormat> = const { std::cell::Cell::new(jerp_core::DateFormat::Standard) };
}

/// Write dates from now on as `f` chooses.
pub fn set_date_format(f: jerp_core::DateFormat) {
    DATES.with(|d| d.set(f));
}

/// `2026-12-13` → `13 Dec 2026`, or as the person chose (`13.12.2026` …).
pub fn date(s: &str) -> String {
    if let Some(chosen) = DATES.with(std::cell::Cell::get).write(s) {
        return chosen;
    }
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
        "Matched" | "Booked" | "Passed" | "Operational" | "Credited" | "Preventive" | "Final" | "Selected" => "badge green",
        "Unmatched" | "Submitted" | "Return" | "Corrective" | "InProcess" | "InTransit" => "badge amber",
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

/// A CSV file from its header and rows; make the cells with [`csv_text`] and
/// [`csv_num`]. It starts with a byte order mark, so that spreadsheets read
/// it as UTF-8 (umlauts and accents stay whole). `semicolon` (the company
/// setting): cells separated by semicolons and numbers with a decimal comma,
/// as spreadsheets set up for most of Europe expect; else commas and points.
pub fn csv(header: &[String], rows: impl Iterator<Item = Vec<String>>, semicolon: bool) -> String {
    let line = |cells: &[String]| -> String {
        if semicolon {
            cells.iter().map(|c| decimal_comma(c.as_str())).collect::<Vec<_>>().join(";") + "\n"
        } else {
            cells.join(",") + "\n"
        }
    };
    let mut out = String::from("\u{feff}");
    out += &line(header);
    for r in rows {
        out += &line(&r[..]);
    }
    out
}

/// A number cell (`-1234.5`) with a decimal comma (`-1234,5`); any other
/// cell as it is.
fn decimal_comma(cell: &str) -> String {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let unsigned = cell.strip_prefix('-').unwrap_or(cell);
    let number = unsigned.split_once('.').is_some_and(|(whole, part)| digits(whole) && digits(part));
    if number {
        cell.replacen('.', ",", 1)
    } else {
        cell.to_string()
    }
}

/// A text cell. A text that a spreadsheet would run as a formula gets an
/// apostrophe in front, which makes it plain text there. Phone numbers and
/// the like ("+49 30 1234-5") can do nothing and stay as they are.
pub fn csv_text(s: &str) -> String {
    let harmless = |c: char| c.is_ascii_digit() || " +-().,/".contains(c);
    let formula = match s.trim_start().chars().next() {
        Some('=' | '@') => true,
        Some('+' | '-') => !s.trim().chars().all(harmless),
        _ => s.starts_with(['\t', '\r']),
    };
    let s = if formula { format!("'{s}") } else { s.to_string() };
    if s.contains([',', ';', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// A number cell: plain digits with a decimal point, so it can be added up.
pub fn csv_num(x: f64) -> String {
    let s = format!("{x:.6}");
    match s.trim_end_matches('0').trim_end_matches('.') {
        "-0" => "0".into(),
        s => s.into(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts() {
        assert_eq!((count(1, "line", "lines"), count(0, "line", "lines"), count(1200, "line", "lines")), ("1 line".into(), "0 lines".into(), "1,200 lines".into()));
    }

    #[test]
    fn day_counts() {
        assert_eq!((days(1.0), days(0.0), days(2.0), days(0.5), days(1.5)), ("1 day".into(), "0 days".into(), "2 days".into(), "0.5 days".into(), "1.5 days".into()));
    }

    #[test]
    fn csv_cells() {
        assert_eq!(csv_num(-1234.5), "-1234.5");
        assert_eq!(csv_num(2184.84), "2184.84");
        assert_eq!(csv_num(0.1 + 0.2), "0.3");
        assert_eq!((csv_num(100.0), csv_num(-0.0), csv_num(-1e-9)), ("100".into(), "0".into(), "0".into()));
        assert_eq!(csv_text("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(csv_text("-cmd|' /C calc'!A0"), "'-cmd|' /C calc'!A0");
        assert_eq!(csv_text("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(csv_text("+49 30 1234-5"), "+49 30 1234-5");
        assert_eq!(csv_text("Berg, Anna"), "\"Berg, Anna\"");
        assert_eq!(csv_text("a; b"), "\"a; b\"");
        assert_eq!(csv(&["A".into(), "B".into()], [vec!["1.5".into(), "x".into()]].into_iter(), false), "\u{feff}A,B\n1.5,x\n");
        let row: Vec<String> = vec!["-1234.5".into(), "2026-12-01".into(), "1.2.3".into(), "7".into(), "\"Berg, Anna\"".into()];
        assert_eq!(csv(&["A".into()], [row].into_iter(), true), "\u{feff}A\n-1234,5;2026-12-01;1.2.3;7;\"Berg, Anna\"\n");
    }
}
