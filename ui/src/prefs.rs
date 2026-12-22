//! The signed-in person's own preferences (see `jerp_core::prefs`): the
//! theme, denser tables, the date format and the start page. They are kept
//! with the account, so they follow the person to every browser; this
//! browser also remembers the last ones, for the sign-in page and for an
//! account that has never saved any (as before they were kept with it).
//! Once saved, the account's preferences win over what a browser remembers.
//! They change in the account menu (Preferences), with the dark mode button
//! and with "Start on My day".

use jerp_core::{Command, DateFormat, Role, StartPage, Theme, User, UserPrefs};
use leptos::prelude::*;

use crate::api;
use crate::icons::Icon;
use crate::state::{hash_page, use_app, AppState, Page};

const THEME_KEY: &str = "jerp.theme";
const COMPACT_KEY: &str = "jerp.compact";
const DATE_KEY: &str = "jerp.date";

fn date_key(f: DateFormat) -> &'static str {
    match f {
        DateFormat::Standard => "standard",
        DateFormat::DayMonthYear => "dmy",
        DateFormat::YearMonthDay => "ymd",
        DateFormat::MonthDayYear => "mdy",
    }
}

/// Is the device set to dark?
fn device_dark() -> bool {
    window().match_media("(prefers-color-scheme: dark)").ok().flatten().is_some_and(|m| m.matches())
}

/// Dark, with this theme?
pub fn is_dark(theme: Theme) -> bool {
    match theme {
        Theme::Device => device_dark(),
        Theme::Light => false,
        Theme::Dark => true,
    }
}

/// What this browser remembers of the last preferences.
pub fn remembered() -> UserPrefs {
    let theme = match api::store_get(THEME_KEY).as_deref() {
        Some("dark") => Theme::Dark,
        Some("light") => Theme::Light,
        _ => Theme::Device,
    };
    let date = api::store_get(DATE_KEY);
    UserPrefs {
        theme,
        compact: api::store_get(COMPACT_KEY).as_deref() == Some("1"),
        date_format: DateFormat::ALL.into_iter().find(|f| date.as_deref() == Some(date_key(*f))).unwrap_or_default(),
        start: if crate::pages::my_day::starts_on_my_day() { StartPage::MyDay } else { StartPage::Dashboard },
        saved: false,
    }
}

/// Remember `p` in this browser.
fn remember(p: &UserPrefs) {
    match p.theme {
        Theme::Device => api::store_remove(THEME_KEY),
        Theme::Light => api::store_set(THEME_KEY, "light"),
        Theme::Dark => api::store_set(THEME_KEY, "dark"),
    }
    if p.compact {
        api::store_set(COMPACT_KEY, "1");
    } else {
        api::store_remove(COMPACT_KEY);
    }
    match p.date_format {
        DateFormat::Standard => api::store_remove(DATE_KEY),
        f => api::store_set(DATE_KEY, date_key(f)),
    }
    crate::pages::my_day::remember_start(p.start == StartPage::MyDay);
}

/// The preferences that apply: the account's once the person saved them
/// (even when all are as they come), else (signed out, or never saved)
/// what this browser remembers.
pub fn effective(user: Option<&User>) -> UserPrefs {
    match user {
        Some(u) if u.prefs.saved => u.prefs.clone(),
        _ => remembered(),
    }
}

/// Follow the preferences: the theme, the date format and denser tables
/// whenever they change, and the start page when someone signs in (unless
/// the address names a page).
pub fn follow(st: AppState) {
    let prefs = Memo::new(move |_| st.user.with(|u| effective(u.as_ref())));
    Effect::new(move |_| {
        let p = prefs.get();
        st.dark.set(is_dark(p.theme));
        crate::fmt::set_date_format(p.date_format);
        remember(&p);
    });
    let signed_in = Memo::new(move |_| st.user.with(|u| u.as_ref().map(|u| (u.id, u.role))));
    Effect::new(move |before: Option<Option<(jerp_core::Id, Role)>>| {
        let now = signed_in.get();
        let arrived = now.is_some() && before.flatten().is_none();
        if arrived && now.is_some_and(|(_, role)| !role.is_portal()) && hash_page().is_none() {
            let page = if prefs.get_untracked().start == StartPage::MyDay { Page::MyDay } else { Page::Dashboard };
            if st.page.get_untracked() != page && st.allows(page) {
                st.go(page);
            }
        }
        now
    });
}

/// Denser tables (a class of the app's frame).
pub fn compact(st: AppState) -> Memo<bool> {
    Memo::new(move |_| st.user.with(|u| effective(u.as_ref()).compact))
}

/// Save `prefs` as the signed-in person's own, quietly: they apply at once
/// and this browser remembers them; `on_ok` runs once they are kept with
/// the account. Signed out, the browser only remembers them.
pub fn save(st: AppState, prefs: UserPrefs, on_ok: impl FnOnce() + 'static) {
    // From now on the account's preferences are the ones that apply.
    let prefs = UserPrefs { saved: true, ..prefs };
    remember(&prefs);
    let Some(username) = st.user.with_untracked(|u| u.as_ref().map(|u| u.username.clone())) else {
        st.dark.set(is_dark(prefs.theme));
        crate::fmt::set_date_format(prefs.date_format);
        on_ok();
        return;
    };
    st.user.update(|u| {
        if let Some(u) = u {
            u.prefs = prefs.clone();
        }
    });
    let audit_after = st.db.with_untracked(|d| d.audit_log.last().map_or(0, |a| a.id));
    leptos::task::spawn_local(async move {
        match api::exec(username, Command::SetPrefs { prefs }, None, audit_after, Vec::new()).await {
            Ok((_, delta, newest)) => {
                // A colleague's newer data may already be on screen: keep it.
                if newest {
                    st.db.update_untracked(|d| d.merge(delta));
                    st.db.notify();
                }
                on_ok();
            }
            Err(e) => st.fail(e),
        }
    });
}

/// The dark mode button: the other theme, kept with the account.
pub fn toggle_dark(st: AppState) {
    set_theme(st, if st.dark.get_untracked() { Theme::Light } else { Theme::Dark });
}

/// Light or dark (the settings' Appearance card): at once, kept with the account.
pub fn set_theme(st: AppState, theme: Theme) {
    st.dark.set(is_dark(theme));
    let mut prefs = st.user.with_untracked(|u| effective(u.as_ref()));
    prefs.theme = theme;
    save(st, prefs, || {});
}

/// The Preferences dialog (account menu). Customer portal accounts choose
/// the theme and the date format.
pub fn preferences_view() -> AnyView {
    let st = use_app();
    let Some(user) = st.user.get_untracked() else {
        return view! { <div class="modal-body">"Please sign in again"</div> }.into_any();
    };
    let staff = !user.role.is_portal();
    let chosen = RwSignal::new(effective(Some(&user)));
    let themes = Theme::ALL
        .into_iter()
        .enumerate()
        .map(|(i, t)| view! { <option value=i.to_string() prop:selected=chosen.with_untracked(|p| p.theme == t)>{t.label()}</option> })
        .collect_view();
    let dates = DateFormat::ALL
        .into_iter()
        .enumerate()
        .map(|(i, f)| view! { <option value=i.to_string() prop:selected=chosen.with_untracked(|p| p.date_format == f)>{f.label()}</option> })
        .collect_view();
    let index = |ev: &leptos::ev::Event| event_target_value(ev).parse::<usize>().unwrap_or(0);
    let save_click = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        save(st, chosen.get_untracked(), move || {
            st.toast(true, "Preferences saved");
            st.modal.set(None);
        });
    };
    view! {
        <form on:submit=save_click>
            <div class="modal-body">
                <div class="modal-icon"><Icon name="settings"/></div>
                <h3>"Preferences"</h3>
                <p class="muted">"How JERP looks for you. Kept with your account, on every device you sign in on."</p>
                <div class="form-grid">
                    <label class="field">
                        <span class="label">"Theme"</span>
                        <select on:change=move |ev| { let i = index(&ev); chosen.update(|p| p.theme = Theme::ALL.get(i).copied().unwrap_or_default()); }>{themes}</select>
                    </label>
                    <label class="field">
                        <span class="label">"Dates"</span>
                        <select on:change=move |ev| { let i = index(&ev); chosen.update(|p| p.date_format = DateFormat::ALL.get(i).copied().unwrap_or_default()); }>{dates}</select>
                    </label>
                    {staff.then(|| view! {
                        <label class="field">
                            <span class="label">"Start page"</span>
                            <select on:change=move |ev| { let my_day = event_target_value(&ev) == "my-day"; chosen.update(|p| p.start = if my_day { StartPage::MyDay } else { StartPage::Dashboard }); }>
                                <option value="dashboard" prop:selected=chosen.with_untracked(|p| p.start == StartPage::Dashboard)>"Dashboard"</option>
                                <option value="my-day" prop:selected=chosen.with_untracked(|p| p.start == StartPage::MyDay)>"My day"</option>
                            </select>
                        </label>
                    })}
                </div>
                {staff.then(|| view! {
                    <label class="setting-row">
                        <span class="setting-text">
                            <strong>"Compact rows"</strong>
                            <span class="muted small">"Denser tables: more rows on the screen."</span>
                        </span>
                        <span class="switch">
                            <input type="checkbox" aria-label="Compact rows" prop:checked=chosen.with_untracked(|p| p.compact)
                                on:change=move |ev| { let on = event_target_checked(&ev); chosen.update(|p| p.compact = on); }/>
                            <span class="slider"></span>
                        </span>
                    </label>
                })}
            </div>
            <div class="modal-foot">
                <button type="button" class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
                <button type="submit" class="btn primary">"Save"</button>
            </div>
        </form>
    }
    .into_any()
}
