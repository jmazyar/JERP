//! Public holidays: templates per country and region, worked out for any
//! year (Easter-based dates included), so that nobody has to enter them
//! again each year. A company picks its region in the settings and each
//! employee may have another one; company-specific days (a half day on
//! Christmas Eve, a day that is worked after all) are [`Holiday`] records.

use chrono::{Datelike, Duration, NaiveDate, Weekday};

/// Region codes with templates, as offered in the settings and on the
/// employee. The empty code means none (company) or the company's
/// (employee).
pub const HOLIDAY_REGIONS: &[&str] = &[
    "", "AT", "CH", "DE", "DE-BW", "DE-BY", "DE-BE", "DE-BB", "DE-HB", "DE-HH", "DE-HE", "DE-MV", "DE-NI", "DE-NW", "DE-RP", "DE-SL",
    "DE-SN", "DE-ST", "DE-SH", "DE-TH", "GB-EAW", "GB-SCT", "GB-NIR", "US",
];

/// The name of a region code (`None` for anything else).
pub fn region_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "AT" => "Austria",
        "CH" => "Switzerland (most cantons)",
        "DE" => "Germany (nationwide holidays only)",
        "DE-BW" => "Germany – Baden-Württemberg",
        "DE-BY" => "Germany – Bavaria",
        "DE-BE" => "Germany – Berlin",
        "DE-BB" => "Germany – Brandenburg",
        "DE-HB" => "Germany – Bremen",
        "DE-HH" => "Germany – Hamburg",
        "DE-HE" => "Germany – Hesse",
        "DE-MV" => "Germany – Mecklenburg-Western Pomerania",
        "DE-NI" => "Germany – Lower Saxony",
        "DE-NW" => "Germany – North Rhine-Westphalia",
        "DE-RP" => "Germany – Rhineland-Palatinate",
        "DE-SL" => "Germany – Saarland",
        "DE-SN" => "Germany – Saxony",
        "DE-ST" => "Germany – Saxony-Anhalt",
        "DE-SH" => "Germany – Schleswig-Holstein",
        "DE-TH" => "Germany – Thuringia",
        "GB-EAW" => "United Kingdom – England and Wales",
        "GB-SCT" => "United Kingdom – Scotland",
        "GB-NIR" => "United Kingdom – Northern Ireland",
        "US" => "United States (federal holidays)",
        _ => return None,
    })
}

/// Easter Sunday of a year (Gregorian calendar).
pub fn easter(year: i32) -> Option<NaiveDate> {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    NaiveDate::from_ymd_opt(year, month as u32, day as u32)
}

/// The `n`th (1-based) `weekday` of a month; `n = 0`: the last one.
fn nth_weekday(year: i32, month: u32, weekday: Weekday, n: u32) -> Option<NaiveDate> {
    if n == 0 {
        let next = if month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(year, month + 1, 1)? };
        let mut d = next.pred_opt()?;
        while d.weekday() != weekday {
            d = d.pred_opt()?;
        }
        return Some(d);
    }
    let mut d = NaiveDate::from_ymd_opt(year, month, 1)?;
    while d.weekday() != weekday {
        d = d.succ_opt()?;
    }
    d.checked_add_signed(Duration::weeks(i64::from(n - 1)))
}

fn weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
}

/// The years templates are worked out for (outside: none).
const YEARS: std::ops::RangeInclusive<i32> = 1950..=2200;

/// The public holidays of a region in a year, in date order: `(date, name)`.
/// Unknown regions and years far away have none.
pub fn public_holidays(region: &str, year: i32) -> Vec<(NaiveDate, String)> {
    if !YEARS.contains(&year) {
        return Vec::new();
    }
    let mut out = match region {
        "AT" => austria(year),
        "CH" => switzerland(year),
        "US" => united_states(year),
        "GB-EAW" | "GB-SCT" | "GB-NIR" => united_kingdom(region, year),
        r if r == "DE" || r.starts_with("DE-") => germany(r, year),
        _ => Vec::new(),
    };
    out.retain(|(d, _)| d.year() == year);
    out.sort_by_key(|(d, _)| *d);
    out.dedup_by_key(|(d, _)| *d);
    out
}

type Days = Vec<(NaiveDate, String)>;

fn push(out: &mut Days, d: Option<NaiveDate>, name: &str) {
    if let Some(d) = d {
        out.push((d, name.to_string()));
    }
}

fn ymd(y: i32, m: u32, d: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(y, m, d)
}

fn after_easter(year: i32, days: i64) -> Option<NaiveDate> {
    easter(year)?.checked_add_signed(Duration::days(days))
}

fn germany(region: &str, y: i32) -> Days {
    let mut out = Vec::new();
    let state = region.strip_prefix("DE-").unwrap_or("");
    push(&mut out, ymd(y, 1, 1), "New Year's Day");
    if matches!(state, "BW" | "BY" | "ST") {
        push(&mut out, ymd(y, 1, 6), "Epiphany");
    }
    if (state == "BE" && y >= 2019) || (state == "MV" && y >= 2023) {
        push(&mut out, ymd(y, 3, 8), "International Women's Day");
    }
    push(&mut out, after_easter(y, -2), "Good Friday");
    if state == "BB" {
        push(&mut out, easter(y), "Easter Sunday");
    }
    push(&mut out, after_easter(y, 1), "Easter Monday");
    push(&mut out, ymd(y, 5, 1), "Labour Day");
    push(&mut out, after_easter(y, 39), "Ascension Day");
    if state == "BB" {
        push(&mut out, after_easter(y, 49), "Whit Sunday");
    }
    push(&mut out, after_easter(y, 50), "Whit Monday");
    if matches!(state, "BW" | "BY" | "HE" | "NW" | "RP" | "SL") {
        push(&mut out, after_easter(y, 60), "Corpus Christi");
    }
    if matches!(state, "BY" | "SL") {
        push(&mut out, ymd(y, 8, 15), "Assumption Day");
    }
    if state == "TH" && y >= 2019 {
        push(&mut out, ymd(y, 9, 20), "World Children's Day");
    }
    push(&mut out, ymd(y, 10, 3), "Day of German Unity");
    let reformation = matches!(state, "BB" | "MV" | "SN" | "ST" | "TH") || (matches!(state, "HB" | "HH" | "NI" | "SH") && y >= 2018) || y == 2017;
    if reformation {
        push(&mut out, ymd(y, 10, 31), "Reformation Day");
    }
    if matches!(state, "BW" | "BY" | "NW" | "RP" | "SL") {
        push(&mut out, ymd(y, 11, 1), "All Saints' Day");
    }
    if state == "SN" {
        // The Wednesday before 23 November.
        let mut d = ymd(y, 11, 22);
        while let Some(x) = d.filter(|x| x.weekday() != Weekday::Wed) {
            d = x.pred_opt();
        }
        push(&mut out, d, "Repentance and Prayer Day");
    }
    push(&mut out, ymd(y, 12, 25), "Christmas Day");
    push(&mut out, ymd(y, 12, 26), "St Stephen's Day");
    out
}

fn austria(y: i32) -> Days {
    let mut out = Vec::new();
    push(&mut out, ymd(y, 1, 1), "New Year's Day");
    push(&mut out, ymd(y, 1, 6), "Epiphany");
    push(&mut out, after_easter(y, 1), "Easter Monday");
    push(&mut out, ymd(y, 5, 1), "Labour Day");
    push(&mut out, after_easter(y, 39), "Ascension Day");
    push(&mut out, after_easter(y, 50), "Whit Monday");
    push(&mut out, after_easter(y, 60), "Corpus Christi");
    push(&mut out, ymd(y, 8, 15), "Assumption Day");
    push(&mut out, ymd(y, 10, 26), "National Day");
    push(&mut out, ymd(y, 11, 1), "All Saints' Day");
    push(&mut out, ymd(y, 12, 8), "Immaculate Conception");
    push(&mut out, ymd(y, 12, 25), "Christmas Day");
    push(&mut out, ymd(y, 12, 26), "St Stephen's Day");
    out
}

fn switzerland(y: i32) -> Days {
    let mut out = Vec::new();
    push(&mut out, ymd(y, 1, 1), "New Year's Day");
    push(&mut out, after_easter(y, -2), "Good Friday");
    push(&mut out, after_easter(y, 1), "Easter Monday");
    push(&mut out, after_easter(y, 39), "Ascension Day");
    push(&mut out, after_easter(y, 50), "Whit Monday");
    push(&mut out, ymd(y, 8, 1), "Swiss National Day");
    push(&mut out, ymd(y, 12, 25), "Christmas Day");
    push(&mut out, ymd(y, 12, 26), "St Stephen's Day");
    out
}

/// Fixed-date holidays that fall on a weekend move to the next weekday that
/// is not a holiday already (UK substitute days).
fn substitute(out: &mut Days, fixed: Vec<(Option<NaiveDate>, &str)>) {
    for (d, name) in fixed {
        let Some(mut d) = d else { continue };
        while weekend(d) || out.iter().any(|(x, _)| *x == d) {
            match d.succ_opt() {
                Some(n) => d = n,
                None => break,
            }
        }
        out.push((d, name.to_string()));
    }
}

fn united_kingdom(region: &str, y: i32) -> Days {
    let mut out = Vec::new();
    push(&mut out, after_easter(y, -2), "Good Friday");
    if region != "GB-SCT" {
        push(&mut out, after_easter(y, 1), "Easter Monday");
    }
    push(&mut out, nth_weekday(y, 5, Weekday::Mon, 1), "Early May bank holiday");
    push(&mut out, nth_weekday(y, 5, Weekday::Mon, 0), "Spring bank holiday");
    if region == "GB-SCT" {
        push(&mut out, nth_weekday(y, 8, Weekday::Mon, 1), "Summer bank holiday");
    } else {
        push(&mut out, nth_weekday(y, 8, Weekday::Mon, 0), "Summer bank holiday");
    }
    let mut fixed = vec![(ymd(y, 1, 1), "New Year's Day")];
    if region == "GB-SCT" {
        fixed.push((ymd(y, 1, 2), "2nd January"));
    }
    if region == "GB-NIR" {
        fixed.push((ymd(y, 3, 17), "St Patrick's Day"));
        fixed.push((ymd(y, 7, 12), "Battle of the Boyne"));
    }
    if region == "GB-SCT" {
        fixed.push((ymd(y, 11, 30), "St Andrew's Day"));
    }
    fixed.push((ymd(y, 12, 25), "Christmas Day"));
    fixed.push((ymd(y, 12, 26), "Boxing Day"));
    substitute(&mut out, fixed);
    out
}

/// A federal holiday on a Saturday is observed on the Friday before, on a
/// Sunday on the Monday after.
fn observed(d: Option<NaiveDate>) -> Option<NaiveDate> {
    let d = d?;
    match d.weekday() {
        Weekday::Sat => d.pred_opt(),
        Weekday::Sun => d.succ_opt(),
        _ => Some(d),
    }
}

fn united_states(y: i32) -> Days {
    let mut out = Vec::new();
    push(&mut out, observed(ymd(y, 1, 1)), "New Year's Day");
    // Next year's New Year's Day may be observed on 31 December.
    push(&mut out, observed(ymd(y + 1, 1, 1)), "New Year's Day (observed)");
    push(&mut out, nth_weekday(y, 1, Weekday::Mon, 3), "Martin Luther King Jr. Day");
    push(&mut out, nth_weekday(y, 2, Weekday::Mon, 3), "Washington's Birthday");
    push(&mut out, nth_weekday(y, 5, Weekday::Mon, 0), "Memorial Day");
    if y >= 2021 {
        push(&mut out, observed(ymd(y, 6, 19)), "Juneteenth National Independence Day");
    }
    push(&mut out, observed(ymd(y, 7, 4)), "Independence Day");
    push(&mut out, nth_weekday(y, 9, Weekday::Mon, 1), "Labor Day");
    push(&mut out, nth_weekday(y, 10, Weekday::Mon, 2), "Columbus Day");
    push(&mut out, observed(ymd(y, 11, 11)), "Veterans Day");
    push(&mut out, nth_weekday(y, 11, Weekday::Thu, 4), "Thanksgiving Day");
    push(&mut out, observed(ymd(y, 12, 25)), "Christmas Day");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dates(region: &str, year: i32) -> Vec<String> {
        public_holidays(region, year).into_iter().map(|(d, _)| d.format("%Y-%m-%d").to_string()).collect()
    }

    #[test]
    fn easter_dates() {
        assert_eq!(easter(2024), ymd(2024, 3, 31));
        assert_eq!(easter(2025), ymd(2025, 4, 20));
        assert_eq!(easter(2026), ymd(2026, 4, 5));
        assert_eq!(easter(2027), ymd(2027, 3, 28));
    }

    #[test]
    fn german_states_differ() {
        let berlin = dates("DE-BE", 2026);
        assert!(berlin.contains(&"2026-03-08".to_string()) && berlin.contains(&"2026-04-03".to_string()));
        assert!(!berlin.contains(&"2026-06-04".to_string()), "no Corpus Christi in Berlin");
        assert!(dates("DE-BY", 2026).contains(&"2026-06-04".to_string()));
        assert!(dates("DE-SN", 2026).contains(&"2026-11-18".to_string()), "Repentance Day");
        assert_eq!(dates("DE", 2026).len(), 9);
    }

    #[test]
    fn uk_substitute_days() {
        // 2027: Christmas on a Saturday, Boxing Day on a Sunday.
        let eaw = dates("GB-EAW", 2027);
        assert!(eaw.contains(&"2027-12-27".to_string()) && eaw.contains(&"2027-12-28".to_string()));
        assert_eq!(eaw.len(), 8);
        assert!(dates("GB-SCT", 2027).contains(&"2027-11-30".to_string()));
    }

    #[test]
    fn us_observed_days() {
        let us = dates("US", 2027);
        assert!(us.contains(&"2027-07-05".to_string()), "4 July 2027 is a Sunday");
        assert!(us.contains(&"2027-12-24".to_string()), "Christmas 2027 is a Saturday");
        assert!(us.contains(&"2027-12-31".to_string()), "New Year 2028 is a Saturday");
        assert!(us.contains(&"2027-11-25".to_string()), "Thanksgiving");
        assert!(public_holidays("US", 9999).is_empty());
        assert!(public_holidays("XX", 2026).is_empty());
    }
}
