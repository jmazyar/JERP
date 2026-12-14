//! Small helpers for money and ISO dates (`YYYY-MM-DD`).

use chrono::{Datelike, Days, Months, NaiveDate, Weekday};

/// Round to cents, exactly (half away from zero). See [`crate::money`].
pub fn round2(x: f64) -> f64 {
    crate::money::round2(x)
}

/// True when two amounts are equal to the cent.
pub fn same_amount(a: f64, b: f64) -> bool {
    crate::money::same(a, b)
}

/// A real calendar date `YYYY-MM-DD` (a time may follow after `T` or a space).
/// `2024-02-30` and `2026-11-30xyz` are not dates.
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    if s.len() > 10 && !matches!(s.as_bytes()[10], b'T' | b' ') {
        return None;
    }
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

pub fn fmt_iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// `2026-12-13` → `2026-12`
pub fn period_of(date: &str) -> String {
    date.get(..7).unwrap_or("").to_string()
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
    let first = format!("{period}-01");
    add_days(&add_months(&first, 1), -1)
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
    fn email() {
        assert!(is_email("a@b.co"));
        assert!(!is_email("ab.co"));
    }
}
