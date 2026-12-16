//! Small helpers for money and ISO dates (`YYYY-MM-DD`).

use chrono::{Datelike, Days, Months, NaiveDate, NaiveTime, Weekday};
use serde_json::Value;

/// Round to cents, exactly (half away from zero). See [`crate::money`].
pub fn round2(x: f64) -> f64 {
    crate::money::round2(x)
}

/// True when two amounts are equal to the cent.
pub fn same_amount(a: f64, b: f64) -> bool {
    crate::money::same(a, b)
}

/// A real calendar date `YYYY-MM-DD`, optionally followed (after `T` or a
/// space) by a real time of day such as `12:00`, `12:00:00`, `12:00:00.5Z`
/// or `12:00+01:00`. The date is taken as written; the time is ignored.
/// `2024-02-30`, `2026-11-30xyz` and `2026-11-30T99:00` are not dates.
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    if s.len() > 10 && !(matches!(s.as_bytes()[10], b'T' | b' ') && is_time(&s[11..])) {
        return None;
    }
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

/// A time of day, with an optional `Z` or `±HH:MM` offset.
fn is_time(t: &str) -> bool {
    let t = t.trim();
    let t = t.strip_suffix('Z').unwrap_or(t);
    // An offset starts at the last + or - (the time itself has neither).
    let t = match t.rfind(['+', '-']) {
        Some(i) if is_offset(&t[i + 1..]) => &t[..i],
        Some(_) => return false,
        None => t,
    };
    ["%H:%M:%S%.f", "%H:%M"].iter().any(|f| NaiveTime::parse_from_str(t, f).is_ok())
}

fn is_offset(o: &str) -> bool {
    let digits = o.replace(':', "");
    matches!(digits.len(), 2 | 4) && digits.bytes().all(|b| b.is_ascii_digit()) && digits[..2] <= *"14"
}

/// A business date in its stored form `YYYY-MM-DD`: a time of day is
/// dropped, so `2026-11-30T12:00` is the 30th of November.
pub fn canonical_date(s: &str) -> Option<String> {
    parse_date(s).map(fmt_iso)
}

/// True when `s` is a date in its stored form `YYYY-MM-DD` exactly.
pub fn is_canonical_date(s: &str) -> bool {
    canonical_date(s).is_some_and(|c| c == s)
}

/// Fields that record when something happened (an audit trail, a comment)
/// and may keep their time of day. Every other date field holds a plain date.
pub fn is_timestamp_field(k: &str) -> bool {
    matches!(k, "at" | "created") || k.ends_with("_at")
}

/// Rewrite the business dates of a record (as JSON, its lines included) in
/// their stored form `YYYY-MM-DD`. Values that are not dates are left alone
/// for validation to report.
pub fn normalize_dates(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, x) in map.iter_mut() {
                match x {
                    Value::String(s) if crate::validation::is_date_field(k) && !is_timestamp_field(k) => {
                        if let Some(c) = canonical_date(s) {
                            *s = c;
                        }
                    }
                    _ => normalize_dates(x),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(normalize_dates),
        _ => {}
    }
}

/// A calendar month: the period of payroll, depreciation and reports.
/// Written `YYYY-MM`; ordered by time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountingPeriod {
    pub year: i32,
    pub month: u32,
}

impl AccountingPeriod {
    /// `2027-01`, or any date or timestamp in that month (`2027-01-15`,
    /// `2027-01-01T00:00`).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if let Some(d) = parse_date(s) {
            return Some(Self::of(d));
        }
        let (y, m) = s.split_once('-')?;
        if y.len() != 4 || m.len() != 2 || !(y.bytes().chain(m.bytes())).all(|b| b.is_ascii_digit()) {
            return None;
        }
        let p = AccountingPeriod { year: y.parse().ok()?, month: m.parse().ok()? };
        NaiveDate::from_ymd_opt(p.year, p.month, 1).map(|_| p)
    }

    /// The month a date falls in.
    pub fn of(d: NaiveDate) -> Self {
        AccountingPeriod { year: d.year(), month: d.month() }
    }

    /// The month of a date string, if it is a date.
    pub fn of_date(s: &str) -> Option<Self> {
        parse_date(s).map(Self::of)
    }

    /// Months from `earlier` to this one (0 for the same month).
    pub fn months_since(self, earlier: Self) -> i64 {
        (i64::from(self.year) - i64::from(earlier.year)) * 12 + i64::from(self.month) - i64::from(earlier.month)
    }

    pub fn first_day(self) -> NaiveDate {
        NaiveDate::from_ymd_opt(self.year, self.month, 1).unwrap_or_default()
    }

    pub fn last_day(self) -> NaiveDate {
        let first = self.first_day();
        first.checked_add_months(Months::new(1)).and_then(|d| d.pred_opt()).unwrap_or(first)
    }
}

impl std::fmt::Display for AccountingPeriod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}

pub fn fmt_iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// `2026-12-13` (or `2026-12-13T10:00`) → `2026-12`
pub fn period_of(date: &str) -> String {
    match AccountingPeriod::of_date(date) {
        Some(p) => p.to_string(),
        None => date.get(..7).unwrap_or("").to_string(),
    }
}

pub fn add_days(date: &str, days: i64) -> String {
    match parse_date(date) {
        Some(d) if days >= 0 => fmt_iso(d.checked_add_days(Days::new(days as u64)).unwrap_or(d)),
        Some(d) => fmt_iso(d.checked_sub_days(Days::new((-days) as u64)).unwrap_or(d)),
        None => date.to_string(),
    }
}

pub fn add_months(date: &str, months: i32) -> String {
    match parse_date(date) {
        Some(d) if months >= 0 => fmt_iso(d.checked_add_months(Months::new(months as u32)).unwrap_or(d)),
        Some(d) => fmt_iso(d.checked_sub_months(Months::new((-months) as u32)).unwrap_or(d)),
        None => date.to_string(),
    }
}

/// Days from `a` to `b` (positive when `b` is later).
pub fn days_between(a: &str, b: &str) -> i64 {
    match (parse_date(a), parse_date(b)) {
        (Some(a), Some(b)) => (b - a).num_days(),
        _ => 0,
    }
}

/// Working days (Mon–Fri) between two dates, both inclusive.
pub fn working_days(start: &str, end: &str) -> f64 {
    let (Some(mut d), Some(e)) = (parse_date(start), parse_date(end)) else {
        return 0.0;
    };
    let mut n = 0.0;
    while d <= e {
        if !matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
            n += 1.0;
        }
        d = match d.checked_add_days(Days::new(1)) {
            Some(x) => x,
            None => break,
        };
    }
    n
}

/// First day of the month of `date`.
pub fn month_start(date: &str) -> String {
    format!("{}-01", period_of(date))
}

/// First day of the year of `date`.
pub fn year_start(date: &str) -> String {
    format!("{}-01-01", date.get(..4).unwrap_or("1970"))
}

/// Last day of a `YYYY-MM` period.
pub fn period_end(period: &str) -> String {
    match AccountingPeriod::parse(period) {
        Some(p) => fmt_iso(p.last_day()),
        None => add_days(&add_months(&format!("{period}-01"), 1), -1),
    }
}

pub fn is_email(s: &str) -> bool {
    let s = s.trim();
    match s.split_once('@') {
        Some((a, b)) => !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.'),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(add_days("2026-12-30", 3), "2027-01-02");
        assert_eq!(add_months("2026-01-31", 1), "2026-02-28");
        assert_eq!(period_end("2026-02"), "2026-02-28");
        assert_eq!(working_days("2026-12-14", "2026-12-20"), 5.0);
        assert_eq!(days_between("2026-12-01", "2026-12-31"), 30);
    }

    #[test]
    fn dates_with_a_time_of_day_are_the_calendar_date() {
        let d = NaiveDate::from_ymd_opt(2026, 11, 30);
        for s in ["2026-11-30", "2026-11-30T12:00", "2026-11-30T23:59:59", "2026-11-30 08:00:00.250", "2026-11-30T12:00:00Z", "2026-11-30T12:00+01:00", "2026-11-30T12:00-0500", " 2026-11-30 "] {
            assert_eq!(parse_date(s), d, "{s}");
            assert_eq!(canonical_date(s).as_deref(), Some("2026-11-30"), "{s}");
        }
        for s in ["", "2026-11-31", "2026-11-30xyz", "2026-11-30T", "2026-11-30T99:00", "2026-11-30Tnoon", "30.11.2026", "2026-11", "2026-11-30T12:00+1:00"] {
            assert_eq!(parse_date(s), None, "{s}");
        }
        assert!(is_canonical_date("2026-11-30"));
        assert!(!is_canonical_date("2026-11-30T12:00"));
        assert!(!is_canonical_date(" 2026-11-30"));
    }

    #[test]
    fn periods_are_months() {
        let jan = AccountingPeriod { year: 2027, month: 1 };
        for s in ["2027-01", " 2027-01 ", "2027-01-01", "2027-01-31", "2027-01-01T00:00:00", "2027-01-15T09:00"] {
            assert_eq!(AccountingPeriod::parse(s), Some(jan), "{s}");
        }
        for s in ["", "2027", "2027-1", "2027-13", "2027-00", "January", "2027-01-32", "2027-01x", "27-01"] {
            assert_eq!(AccountingPeriod::parse(s), None, "{s}");
        }
        assert_eq!(jan.to_string(), "2027-01");
        assert_eq!(fmt_iso(AccountingPeriod { year: 2028, month: 2 }.last_day()), "2028-02-29");
        assert!(AccountingPeriod::parse("2026-12") < Some(jan));
        assert_eq!(period_of("2026-12-13T10:00"), "2026-12");
        assert_eq!(period_end("2026-12-05T10:00"), "2026-12-31");
    }

    #[test]
    fn records_keep_timestamps_and_store_plain_dates() {
        let mut v = serde_json::json!({
            "date": "2026-11-30T12:00", "due_date": " 2026-12-30 ", "at": "2026-11-30T12:00:00",
            "created": "2026-11-30T09:00", "notes": "2026-11-30T12:00", "end_date": "2026-02-30",
            "lines": [{"delivery_date": "2026-12-01 10:00"}]
        });
        normalize_dates(&mut v);
        assert_eq!(v["date"], "2026-11-30");
        assert_eq!(v["due_date"], "2026-12-30");
        assert_eq!(v["at"], "2026-11-30T12:00:00");
        assert_eq!(v["created"], "2026-11-30T09:00");
        assert_eq!(v["notes"], "2026-11-30T12:00");
        assert_eq!(v["end_date"], "2026-02-30", "not a date: left for validation to report");
        assert_eq!(v["lines"][0]["delivery_date"], "2026-12-01");
    }

    #[test]
    fn email() {
        assert!(is_email("a@b.co"));
        assert!(!is_email("ab.co"));
    }
}
