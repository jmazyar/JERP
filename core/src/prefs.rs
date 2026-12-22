//! A person's own preferences: the theme, denser tables, how dates are
//! written and the page the app opens on. They are kept with the account
//! ([`User::prefs`]), so they follow the person from browser to browser and
//! device to device; before signing in the browser remembers the last ones.
//! Once the person saved them ([`UserPrefs::saved`]) the account's are the
//! ones that apply, also when they are all as they come; an account that
//! never saved any follows what the browser remembers.
//!
//! Only [`crate::db::Command::SetPrefs`] changes them, and only the signed-in person's
//! own; saving a user with the users form keeps them as they are stored.
//! Portal accounts (customers, suppliers) choose the theme and the date format (the portal
//! has no tables to make denser and one start page).

use serde::{Deserialize, Serialize};

use crate::db::{Ctx, Database, Outcome};
use crate::model::*;

/// Light or dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    /// As the device is set (light or dark).
    #[default]
    Device,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Device, Theme::Light, Theme::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Theme::Device => "Follow the device",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }
}

/// How dates are written on screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateFormat {
    /// The app's own: `13 Dec 2026`.
    #[default]
    Standard,
    /// `13.12.2026`
    DayMonthYear,
    /// `2026-12-13`
    YearMonthDay,
    /// `12/13/2026`
    MonthDayYear,
}

impl DateFormat {
    pub const ALL: [DateFormat; 4] = [DateFormat::Standard, DateFormat::DayMonthYear, DateFormat::YearMonthDay, DateFormat::MonthDayYear];

    pub fn label(self) -> &'static str {
        match self {
            DateFormat::Standard => "13 Dec 2026 (standard)",
            DateFormat::DayMonthYear => "DD.MM.YYYY (13.12.2026)",
            DateFormat::YearMonthDay => "YYYY-MM-DD (2026-12-13)",
            DateFormat::MonthDayYear => "MM/DD/YYYY (12/13/2026)",
        }
    }

    /// A date (`YYYY-MM-DD`, anything after it is left out) in this format;
    /// `None` for [`DateFormat::Standard`] or what is no date.
    pub fn write(self, date: &str) -> Option<String> {
        let d = date.get(..10)?;
        let mut parts = d.split('-');
        let (y, m, day) = (parts.next()?, parts.next()?, parts.next()?);
        let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(y, 4) || !digits(m, 2) || !digits(day, 2) {
            return None;
        }
        match self {
            DateFormat::Standard => None,
            DateFormat::DayMonthYear => Some(format!("{day}.{m}.{y}")),
            DateFormat::YearMonthDay => Some(d.to_string()),
            DateFormat::MonthDayYear => Some(format!("{m}/{day}/{y}")),
        }
    }
}

/// The page the app opens on after signing in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartPage {
    #[default]
    Dashboard,
    MyDay,
}

/// A person's own preferences (see the module).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPrefs {
    pub theme: Theme,
    /// Denser tables: more rows on the screen.
    pub compact: bool,
    pub date_format: DateFormat,
    pub start: StartPage,
    /// Saved by the person at least once: from then on these are their
    /// preferences on every device, even when they are all as they come
    /// (before that, each browser keeps the last ones it was given).
    pub saved: bool,
}

impl UserPrefs {
    /// Nothing chosen: everything as it comes.
    pub fn is_default(&self) -> bool {
        *self == UserPrefs::default()
    }
}

impl Database {
    /// [`crate::db::Command::SetPrefs`]: the signed-in person's own preferences.
    pub(crate) fn set_prefs(&mut self, ctx: &Ctx, prefs: UserPrefs) -> Result<Outcome, String> {
        let me = self.user_by_name(&ctx.user).map(|u| u.id).ok_or("Please sign in again")?;
        let u = self.get_mut::<User>(me).ok_or("Please sign in again")?;
        u.prefs = if u.role.is_portal() {
            // The portals: the theme and the date format only.
            UserPrefs { theme: prefs.theme, date_format: prefs.date_format, saved: true, ..u.prefs.clone() }
        } else {
            UserPrefs { saved: true, ..prefs }
        };
        Ok(Outcome::new("Preferences saved", Some(EntityKind::User), Some(me)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_written_as_chosen() {
        assert_eq!(DateFormat::DayMonthYear.write("2026-12-03"), Some("03.12.2026".into()));
        assert_eq!(DateFormat::YearMonthDay.write("2026-12-03T10:05:00"), Some("2026-12-03".into()));
        assert_eq!(DateFormat::MonthDayYear.write("2026-12-03"), Some("12/03/2026".into()));
        assert_eq!(DateFormat::Standard.write("2026-12-03"), None);
        assert_eq!(DateFormat::DayMonthYear.write("not a date"), None);
        assert_eq!(DateFormat::DayMonthYear.write("2026-1-3"), None);
        assert!(UserPrefs::default().is_default());
        let json = serde_json::to_value(UserPrefs { theme: Theme::Dark, ..Default::default() }).unwrap();
        assert_eq!(json["theme"], "Dark");
        let read: UserPrefs = serde_json::from_value(serde_json::json!({"compact": true})).unwrap();
        assert!(read.compact && read.theme == Theme::Device && !read.saved);
        // Saved as they come: still kept with the account.
        assert!(!UserPrefs { saved: true, ..Default::default() }.is_default());
    }
}
