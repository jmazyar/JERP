//! Finance → Cash forecast: the money expected in and out of the bank, week
//! by week for the next 13 weeks, with what makes up each week. Built by
//! [`jerp_core::Database::cash_forecast`]; the minimum, the scenarios and the
//! planned items are set in Company settings → Finance.

use jerp_core::{CashCategory, CashForecast, CashForecastOptions, CashScenario, CashWeek, Module, FORECAST_WEEKS};
use leptos::prelude::*;

use crate::api;
use crate::charts;
use crate::components::{on_enter, Kpi, PageHeader};
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, AppState, Page};

/// `2026-12-07` → `7 Dec`.
fn short(date: &str) -> String {
    let d = fmt::date(date);
    match d.rsplit_once(' ') {
        Some((day_month, _)) => day_month.to_string(),
        None => d.clone(),
    }
}

/// A line of the table: its label, the amount of each week and the total
/// (none: not added up, as for cash at a point in time).
struct Line {
    label: &'static str,
    values: Vec<f64>,
    total: Option<f64>,
    /// `subtotal`, `result` or empty.
    class: &'static str,
}

/// Opening cash, the receipts and payments by category (lines without any
/// amount are left out), their totals and the closing cash.
fn lines(f: &CashForecast) -> Vec<Line> {
    let mut out = vec![Line { label: "Opening cash", values: f.weeks.iter().map(|w| w.opening).collect(), total: None, class: "subtotal" }];
    for receipt in [true, false] {
        for c in CashCategory::ALL.into_iter().filter(|c| c.is_receipt() == receipt) {
            let values: Vec<f64> = f.weeks.iter().map(|w| w.amount(c)).collect();
            if values.iter().all(|v| v.abs() < 0.005) {
                continue;
            }
            out.push(Line { label: c.label(), total: Some(f.total(c)), values, class: "" });
        }
        out.push(if receipt {
            Line { label: "Receipts", values: f.weeks.iter().map(|w| w.receipts).collect(), total: Some(f.receipts()), class: "subtotal" }
        } else {
            Line { label: "Payments", values: f.weeks.iter().map(|w| w.payments).collect(), total: Some(f.payments()), class: "subtotal" }
        });
    }
    out.push(Line { label: "Closing cash", values: f.weeks.iter().map(|w| w.closing).collect(), total: None, class: "result" });
    out
}

/// The table as a spreadsheet: a column per week.
fn weeks_csv(f: &CashForecast, semicolon: bool) -> String {
    let mut header = vec!["Line".to_string()];
    header.extend(f.weeks.iter().map(|w| w.start.clone()));
    header.push("Total".into());
    let mut rows: Vec<Vec<String>> = lines(f)
        .into_iter()
        .map(|l| {
            let mut row = vec![fmt::csv_text(l.label)];
            row.extend(l.values.iter().map(|v| fmt::csv_num(*v)));
            row.push(l.total.map(fmt::csv_num).unwrap_or_default());
            row
        })
        .collect();
    let mut below = vec![fmt::csv_text("Below the minimum")];
    below.extend(f.weeks.iter().map(|w| if w.below_minimum { "yes".to_string() } else { String::new() }));
    below.push(String::new());
    rows.push(below);
    fmt::csv(&header, rows.into_iter(), semicolon)
}

/// Every item of the forecast as a spreadsheet: money in positive, money out negative.
fn items_csv(f: &CashForecast, semicolon: bool) -> String {
    let header = ["Week", "Expected", "Due", "Line", "Document", "Partner", "Amount", "Note"].map(String::from);
    let rows = f.weeks.iter().flat_map(|w| {
        w.items.iter().map(move |i| {
            vec![
                w.start.clone(),
                i.date.clone(),
                i.due.clone(),
                fmt::csv_text(i.category.label()),
                fmt::csv_text(&i.title),
                fmt::csv_text(&i.partner),
                fmt::csv_num(if i.category.is_receipt() { i.amount } else { -i.amount }),
                fmt::csv_text(&i.note),
            ]
        })
    });
    fmt::csv(&header, rows, semicolon)
}

/// What makes up one week, to open each record.
fn week_details(st: AppState, w: &CashWeek, cur: &str) -> AnyView {
    let summary = format!(
        "{} – {} · in {} · out {} · closing {}",
        short(&w.start),
        short(&w.end),
        fmt::money(w.receipts, cur),
        fmt::money(w.payments, cur),
        fmt::money(w.closing, cur)
    );
    let rows = w
        .items
        .iter()
        .map(|i| {
            let signed = if i.category.is_receipt() { i.amount } else { -i.amount };
            let amount_class = if signed < 0.0 { "num cf-out-text" } else { "num cf-in-text" };
            let cells = view! {
                <td>{fmt::date(&i.date)}</td>
                <td>{i.category.label()}</td>
                <td>{i.title.clone()}</td>
                <td>{i.partner.clone()}</td>
                <td class="muted small">{i.note.clone()}</td>
                <td class=amount_class>{fmt::money(signed, cur)}</td>
            };
            match (i.kind, i.id) {
                (Some(kind), Some(id)) => view! {
                    <tr class="clickable" tabindex="0" title="Open the record" on:click=move |_| st.open(kind, id) on:keydown=on_enter(move || st.open(kind, id))>{cells}</tr>
                }
                .into_any(),
                _ => view! { <tr>{cells}</tr> }.into_any(),
            }
        })
        .collect_view();
    let empty = w.items.is_empty();
    view! {
        <details class={if w.below_minimum { "cf-week cf-below" } else { "cf-week" }}>
            <summary>{summary}{w.below_minimum.then_some(" · below the minimum")}</summary>
            {if empty {
                view! { <p class="muted small pad">"Nothing expected this week."</p> }.into_any()
            } else {
                view! {
                    <div class="table-wrap">
                        <table class="table report">
                            <thead><tr><th>"Expected"</th><th>"Line"</th><th>"Document"</th><th>"Partner"</th><th>"Note"</th><th class="num">"Amount"</th></tr></thead>
                            <tbody>{rows}</tbody>
                        </table>
                    </div>
                }
                .into_any()
            }}
        </details>
    }
    .into_any()
}

#[component]
pub fn CashForecastPage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let cur = st.db.with_untracked(|d| d.settings.currency.clone());
    let scenario = RwSignal::new(CashScenario::Expected);
    let orders = RwSignal::new(st.db.with_untracked(|d| d.settings.finance.cash_forecast.include_orders));
    let forecast = Memo::new(move |_| {
        let options = CashForecastOptions { scenario: scenario.get(), include_orders: orders.get(), weeks: FORECAST_WEEKS };
        st.db.with(|d| d.cash_forecast(&today, &options))
    });

    let export_weeks = move |_| {
        let semicolon = st.db.with_untracked(|d| d.settings.csv_semicolon);
        let (name, csv) = forecast.with_untracked(|f| (format!("cash-forecast-{}-{}.csv", f.today, f.scenario.as_str().to_lowercase()), weeks_csv(f, semicolon)));
        st.save_file(name, csv, "text/csv");
    };
    let export_items = move |_| {
        let semicolon = st.db.with_untracked(|d| d.settings.csv_semicolon);
        let (name, csv) = forecast.with_untracked(|f| (format!("cash-forecast-items-{}-{}.csv", f.today, f.scenario.as_str().to_lowercase()), items_csv(f, semicolon)));
        st.save_file(name, csv, "text/csv");
    };

    let c1 = cur.clone();
    let kpis = move || forecast.with(|f| {
        let c = &c1;
        let lowest_tone = if f.weeks_below > 0 { "rose" } else { "teal" };
        let lowest_sub = if f.weeks_below > 0 {
            format!("{} below the minimum of {}", fmt::count(f.weeks_below, "week", "weeks"), fmt::money(f.minimum, c))
        } else {
            format!("Minimum {}", fmt::money(f.minimum, c))
        };
        let last_sub = f.weeks.last().map(|w| format!("End of {}", fmt::date(&w.end))).unwrap_or_default();
        let weeks = format!("{} weeks", f.weeks.len());
        view! {
            <Kpi label="Cash today" value=fmt::compact(f.opening, c) icon="landmark" tone="blue" sub="Bank, cash and card accounts"/>
            <Kpi label="Expected in" value=fmt::compact(f.receipts(), c) icon="trending-up" tone="teal" sub=weeks.clone()/>
            <Kpi label="Expected out" value=fmt::compact(f.payments(), c) icon="wallet" tone="amber" sub=weeks/>
            <Kpi label="Cash at the end" value=fmt::compact(f.closing, c) icon="coins" tone="violet" sub=last_sub/>
            <Kpi label="Lowest week" value=fmt::compact(f.lowest, c) icon="target" tone=lowest_tone sub=lowest_sub/>
        }
    });

    let c2 = cur.clone();
    let chart = move || {
        forecast.with(|f| {
            let data: Vec<charts::CashBar> = f.weeks.iter().map(|w| (short(&w.start), w.receipts, w.payments, w.closing)).collect();
            charts::cash_forecast(&data, f.minimum, &c2)
        })
    };

    let c3 = cur.clone();
    let table = move || forecast.with(|f| {
        let c = &c3;
        let head = f
            .weeks
            .iter()
            .map(|w| {
                let title = format!("{} – {}", fmt::date(&w.start), fmt::date(&w.end));
                view! { <th class={if w.below_minimum { "num cf-below" } else { "num" }} title=title>{short(&w.start)}</th> }
            })
            .collect_view();
        let below: Vec<bool> = f.weeks.iter().map(|w| w.below_minimum).collect();
        let body = lines(f)
            .into_iter()
            .map(|l| {
                let closing = l.class == "result";
                let cells = l
                    .values
                    .iter()
                    .zip(below.iter())
                    .map(|(v, low)| {
                        let class = if closing && *low { "num cf-below" } else { "num" };
                        view! { <td class=class>{fmt::money(*v, c)}</td> }
                    })
                    .collect_view();
                let total = l.total.map(|t| fmt::money(t, c)).unwrap_or_default();
                view! { <tr class=l.class><td>{l.label}</td>{cells}<td class="num">{total}</td></tr> }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table report cf-table">
                    <thead><tr><th>"Week of"</th>{head}<th class="num">"Total"</th></tr></thead>
                    <tbody>{body}</tbody>
                </table>
            </div>
        }
    });

    let c4 = cur;
    let details = move || forecast.with(|f| f.weeks.iter().map(|w| week_details(st, w, &c4)).collect_view());
    let notes = move || {
        forecast.with(|f| {
            let mut text = vec![f.scenario.description().to_string()];
            text.extend(f.notes.iter().cloned());
            text.into_iter().map(|n| view! { <li>{n}</li> }).collect_view()
        })
    };

    // The settings are the administrators' (Company settings).
    let admin = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role.can(Module::Admin)));
    let settings_button = admin.then(|| {
        view! { <button class="btn ghost" on:click=move |_| st.go(Page::Settings)><Icon name="settings"/><span>"Minimum, scenarios and planned items"</span></button> }
    });

    let choices = CashScenario::ALL
        .into_iter()
        .map(|s| view! { <option value=s.as_str() prop:selected=move || scenario.get() == s>{s.as_str()}</option> })
        .collect_view();

    view! {
        <div class="page">
            <PageHeader title="Cash forecast" icon="trending-up" subtitle="The money expected in and out of the bank, week by week for the next 13 weeks.">
                <button class="btn ghost" on:click=export_weeks><Icon name="download"/><span class="hide-sm">"Weeks CSV"</span></button>
                <button class="btn ghost" on:click=export_items><Icon name="download"/><span class="hide-sm">"Items CSV"</span></button>
                <button class="btn ghost" aria-label="Print" on:click=move |_| api::print()><Icon name="printer"/><span class="hide-sm">"Print"</span></button>
            </PageHeader>
            <div class="card filters no-print">
                <label class="field">
                    <span class="label">"Scenario"</span>
                    <select on:change=move |ev| {
                        if let Some(s) = CashScenario::parse(&event_target_value(&ev)) {
                            scenario.set(s);
                        }
                    }>{choices}</select>
                </label>
                <label class="field">
                    <span class="label">"Orders"</span>
                    <span class="cf-check">
                        <input type="checkbox" aria-label="Include sales orders not invoiced and purchase orders not billed" prop:checked=move || orders.get()
                            on:change=move |ev| orders.set(event_target_checked(&ev))/>
                        <span>"Sales and purchase orders not invoiced yet"</span>
                    </span>
                </label>
                {settings_button}
            </div>
            <div class="kpi-grid">{kpis}</div>
            <div class="card">
                <div class="card-head">
                    <h3>"Cash by week"</h3>
                    <div class="legend">
                        <span class="dot cf-in"></span>"In"
                        <span class="dot cf-out"></span>"Out"
                        <span class="dot cf-close"></span>"Closing cash"
                        <span class="dot cf-min"></span>"Minimum"
                    </div>
                </div>
                <div class="chart" inner_html=chart></div>
                <ul class="muted small cf-notes">{notes}</ul>
            </div>
            <div class="card table-card">
                <div class="card-head"><h3>"Week by week"</h3><span class="muted small">"Red: the week closes below the minimum cash."</span></div>
                {table}
            </div>
            <div class="card">
                <div class="card-head"><h3>"What makes up each week"</h3><span class="muted small">"Open a week to see its invoices, bills and other items; click one to open it."</span></div>
                <div class="cf-weeks">{details}</div>
            </div>
        </div>
    }
}
