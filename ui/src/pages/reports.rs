//! Financial statements and analyses.

use jerp_core::money::SumExact;
use jerp_core::util::{add_days, add_months, month_start, year_start};
use jerp_core::{Command, EntityKind, Role, Statement};
use leptos::prelude::*;

use crate::api;
use crate::components::{on_enter, PageHeader};
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Pl,
    Bs,
    Tb,
    Ar,
    Ap,
    Sales,
    Vat,
    Budget,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Pl => "Profit & loss",
            Tab::Bs => "Balance sheet",
            Tab::Tb => "Trial balance",
            Tab::Ar => "Receivables aging",
            Tab::Ap => "Payables aging",
            Tab::Sales => "Sales by customer",
            Tab::Vat => "VAT return",
            Tab::Budget => "Budget vs actual",
        }
    }
}

fn range(preset: &str, today: &str) -> (String, String) {
    match preset {
        "month" => (month_start(today), today.to_string()),
        "last-month" => {
            let start = add_months(&month_start(today), -1);
            (start.clone(), add_days(&month_start(today), -1))
        }
        "quarter" => (add_months(&month_start(today), -2), today.to_string()),
        "last-year" => {
            let ys = year_start(today);
            (add_months(&ys, -12), add_days(&ys, -1))
        }
        "12m" => (add_months(&month_start(today), -11), today.to_string()),
        "all" => ("1900-01-01".into(), today.to_string()),
        _ => (year_start(today), today.to_string()),
    }
}

fn statement_view(s: Statement, cur: String) -> impl IntoView {
    let sections = s
        .sections
        .into_iter()
        .map(|sec| {
            let c = cur.clone();
            let rows = sec
                .rows
                .into_iter()
                .map(|(name, v)| view! { <tr><td class="indent">{name}</td><td class="num">{fmt::money(v, &c)}</td></tr> })
                .collect_view();
            view! {
                <tbody>
                    <tr class="section"><td colspan="2">{sec.title.clone()}</td></tr>
                    {rows}
                    <tr class="subtotal"><td>{format!("Total {}", sec.title.to_lowercase())}</td><td class="num">{fmt::money(sec.total, &cur)}</td></tr>
                </tbody>
            }
        })
        .collect_view();
    let good = s.result >= 0.0 || s.title == "Balance sheet";
    view! {
        <div class="statement">
            <div class="statement-head"><h3>{s.title}</h3><span class="muted">{s.subtitle}</span></div>
            <table class="table report">
                {sections}
                <tfoot>
                    <tr class={if good { "result good" } else { "result bad" }}>
                        <td>{s.result_label}</td>
                        <td class="num">{fmt::money(s.result, &cur)}</td>
                    </tr>
                </tfoot>
            </table>
        </div>
    }
}

#[component]
pub fn Reports() -> impl IntoView {
    let st = use_app();
    let tab = RwSignal::new(Tab::Pl);
    let today = api::today();
    let t = today.clone();
    let from = RwSignal::new(year_start(&today));
    let to = RwSignal::new(today.clone());

    let set_preset = move |p: String| {
        let (a, b) = range(&p, &t);
        from.set(a);
        to.set(b);
    };

    let tabs = [Tab::Pl, Tab::Bs, Tab::Tb, Tab::Ar, Tab::Ap, Tab::Sales, Tab::Vat, Tab::Budget]
        .into_iter()
        .map(|x| {
            view! {
                <button class=move || if tab.get() == x { "tab active" } else { "tab" } on:click=move |_| tab.set(x)>
                    {x.label()}
                </button>
            }
        })
        .collect_view();

    let today2 = today.clone();
    let content = move || {
        let cur = st.currency();
        let (f, t) = (from.get(), to.get());
        match tab.get() {
            Tab::Pl => statement_view(st.db.with(|d| d.profit_and_loss(&f, &t)), cur).into_any(),
            Tab::Bs => statement_view(st.db.with(|d| d.balance_sheet(&t)), cur).into_any(),
            Tab::Tb => {
                let rows = st.db.with(|d| d.trial_balance(Some(&f), Some(&t)));
                let (dr, cr) = (rows.iter().map(|r| r.debit).sum_exact(), rows.iter().map(|r| r.credit).sum_exact());
                let body = rows
                    .into_iter()
                    .map(|r| {
                        view! {
                            <tr>
                                <td>{r.code.clone()}</td>
                                <td>{r.name.clone()}</td>
                                <td>{fmt::humanize(r.kind.as_str())}</td>
                                <td class="num">{fmt::money(r.debit, &cur)}</td>
                                <td class="num">{fmt::money(r.credit, &cur)}</td>
                                <td class="num">{fmt::money(r.balance(), &cur)}</td>
                            </tr>
                        }
                    })
                    .collect_view();
                view! {
                    <div class="statement">
                        <div class="statement-head"><h3>"Trial balance"</h3><span class="muted">{format!("{} – {}", fmt::date(&f), fmt::date(&t))}</span></div>
                        <div class="table-wrap">
                            <table class="table report">
                                <thead><tr><th>"Code"</th><th>"Account"</th><th>"Type"</th><th class="num">"Debit"</th><th class="num">"Credit"</th><th class="num">"Balance"</th></tr></thead>
                                <tbody>{body}</tbody>
                                <tfoot><tr class="result good"><td colspan="3">"Totals"</td><td class="num">{fmt::money(dr, &cur)}</td><td class="num">{fmt::money(cr, &cur)}</td><td></td></tr></tfoot>
                            </table>
                        </div>
                    </div>
                }
                .into_any()
            }
            Tab::Ar | Tab::Ap => {
                let receivable = tab.get() == Tab::Ar;
                let rows = st.db.with(|d| d.aging(receivable, &today2));
                let tot = |f: fn(&jerp_core::AgingRow) -> f64| rows.iter().map(f).sum_exact();
                let totals = [tot(|r| r.current), tot(|r| r.d30), tot(|r| r.d60), tot(|r| r.d90), tot(|r| r.older), tot(|r| r.total)];
                let body = rows
                    .iter()
                    .map(|r| {
                        view! {
                            <tr>
                                <td>{r.partner.clone()}</td>
                                <td class="num">{fmt::money(r.current, &cur)}</td>
                                <td class="num">{fmt::money(r.d30, &cur)}</td>
                                <td class="num">{fmt::money(r.d60, &cur)}</td>
                                <td class="num">{fmt::money(r.d90, &cur)}</td>
                                <td class="num">{fmt::money(r.older, &cur)}</td>
                                <td class="num strong">{fmt::money(r.total, &cur)}</td>
                            </tr>
                        }
                    })
                    .collect_view();
                let foot = totals.iter().map(|x| view! { <td class="num">{fmt::money(*x, &cur)}</td> }).collect_view();
                view! {
                    <div class="statement">
                        <div class="statement-head">
                            <h3>{if receivable { "Receivables aging" } else { "Payables aging" }}</h3>
                            <span class="muted">{format!("Open items as of {}", fmt::date(&today2))}</span>
                        </div>
                        <div class="table-wrap">
                            <table class="table report">
                                <thead><tr><th>{if receivable { "Customer" } else { "Vendor" }}</th><th class="num">"Not due"</th><th class="num">"1–30"</th><th class="num">"31–60"</th><th class="num">"61–90"</th><th class="num">"90+"</th><th class="num">"Total"</th></tr></thead>
                                <tbody>{body}</tbody>
                                <tfoot><tr class="result good"><td>"Total"</td>{foot}</tr></tfoot>
                            </table>
                        </div>
                    </div>
                }
                .into_any()
            }
            Tab::Sales => {
                let rows = st.db.with(|d| d.sales_by_customer(&f, &t));
                let max = rows.iter().map(|r| r.1).fold(1.0_f64, f64::max);
                let total: f64 = rows.iter().map(|r| r.1).sum_exact();
                let body = rows
                    .into_iter()
                    .map(|(name, v)| {
                        let pct = v / max * 100.0;
                        view! {
                            <div class="stage-bar">
                                <div class="stage-label"><span>{name}</span><strong>{fmt::money(v, &cur)}</strong></div>
                                <div class="bar-track"><span class="bar-fill" style={format!("width:{pct:.1}%")}></span></div>
                            </div>
                        }
                    })
                    .collect_view();
                view! {
                    <div class="statement">
                        <div class="statement-head"><h3>"Sales by customer"</h3><span class="muted">{format!("Net sales {} · {} – {}", fmt::money(total, &cur), fmt::date(&f), fmt::date(&t))}</span></div>
                        <div class="stage-bars">{body}</div>
                    </div>
                }
                .into_any()
            }
            Tab::Vat => {
                let v = st.db.with(|d| d.vat_return(&f, &t));
                let pay = v.payable >= 0.0;
                view! {
                    <div class="statement">
                        <div class="statement-head"><h3>"VAT return"</h3><span class="muted">{format!("{} – {}", fmt::date(&f), fmt::date(&t))}</span></div>
                        <table class="table report">
                            <tbody>
                                <tr class="section"><td colspan="2">"Sales"</td></tr>
                                <tr><td class="indent">"Net sales"</td><td class="num">{fmt::money(v.sales_net, &cur)}</td></tr>
                                <tr><td class="indent">"Output VAT charged to customers"</td><td class="num">{fmt::money(v.output_vat, &cur)}</td></tr>
                                <tr class="section"><td colspan="2">"Purchases"</td></tr>
                                <tr><td class="indent">"Net purchases (vendor bills)"</td><td class="num">{fmt::money(v.purchases_net, &cur)}</td></tr>
                                <tr><td class="indent">"Input VAT you can reclaim"</td><td class="num">{fmt::money(v.input_vat, &cur)}</td></tr>
                            </tbody>
                            <tfoot>
                                <tr class={if pay { "result bad" } else { "result good" }}>
                                    <td>{if pay { "VAT to pay" } else { "VAT refund due" }}</td>
                                    <td class="num">{fmt::money(v.payable.abs(), &cur)}</td>
                                </tr>
                            </tfoot>
                        </table>
                        <p class="muted small">"Figures come from the VAT accounts (Output VAT 2100, Input VAT 1400). Check them against your local filing rules."</p>
                    </div>
                }
                .into_any()
            }
            Tab::Budget => {
                let year = t.get(..4).unwrap_or("").to_string();
                let rows = st.db.with(|d| d.budget_report(&year, &today2));
                let body = rows
                    .iter()
                    .map(|r| {
                        let pct = r.used_pct.min(100.0);
                        let tone = if r.used_pct > 100.0 { "low" } else if r.variance < 0.0 { "mid" } else { "good" };
                        let bid = r.id;
                        view! {
                            <tr class="clickable" tabindex="0" on:click=move |_| st.open(EntityKind::Budget, bid)
                                on:keydown=on_enter(move || st.open(EntityKind::Budget, bid))>
                                <td>{r.account.clone()}</td>
                                <td>{r.cost_center.clone()}</td>
                                <td class="num">{fmt::money(r.budget, &cur)}</td>
                                <td class="num">{fmt::money(r.budget_to_date, &cur)}</td>
                                <td class="num">{fmt::money(r.actual, &cur)}</td>
                                <td class="num">{fmt::money(r.variance, &cur)}</td>
                                <td>
                                    <div class="progress small"><span style={format!("width:{pct:.0}%")}></span></div>
                                    <span class={format!("score {tone}")}>{format!("{:.0}%", r.used_pct)}</span>
                                </td>
                            </tr>
                        }
                    })
                    .collect_view();
                let empty = rows.is_empty();
                view! {
                    <div class="statement">
                        <div class="statement-head"><h3>{format!("Budget vs actual {year}")}</h3><span class="muted">"Budget to date = annual budget × months elapsed ÷ 12. Positive variance = under budget."</span></div>
                        {if empty {
                            view! { <p class="muted">"No budgets for this year yet. Add them under Finance → Budgets."</p> }.into_any()
                        } else {
                            view! {
                                <div class="table-wrap">
                                    <table class="table report">
                                        <thead><tr><th>"Account"</th><th>"Cost center"</th><th class="num">"Budget"</th><th class="num">"Budget to date"</th><th class="num">"Actual"</th><th class="num">"Variance"</th><th>"Used"</th></tr></thead>
                                        <tbody>{body}</tbody>
                                    </table>
                                </div>
                            }.into_any()
                        }}
                    </div>
                }
                .into_any()
            }
        }
    };

    let presets = [
        ("month", "This month"),
        ("last-month", "Last month"),
        ("quarter", "Last 3 months"),
        ("year", "This year"),
        ("12m", "Last 12 months"),
        ("last-year", "Last year"),
        ("all", "All time"),
    ];

    // Period closing: by default up to the end of last month.
    let close_until = RwSignal::new(add_days(&month_start(&today), -1));
    let closed = move || st.db.with(|d| d.settings.books_closed_until.clone());
    let is_admin = move || st.user.with(|u| u.as_ref().is_some_and(|u| u.role == Role::Admin));
    let close = move |_| st.run(Command::CloseBooks { until: close_until.get_untracked() }, |_| {});

    view! {
        <div class="page">
            <PageHeader title="Financial reports" icon="chart" subtitle="Live statements built from posted journal entries.">
                <button class="btn ghost" aria-label="Print" on:click=move |_| api::print()><Icon name="printer"/><span class="hide-sm">"Print"</span></button>
            </PageHeader>
            <div class="tabs no-print">{tabs}</div>
            <div class="card filters no-print">
                <label class="field">
                    <span class="label">"Period"</span>
                    <select on:change=move |ev| set_preset(event_target_value(&ev))>
                        {presets.into_iter().map(|(v, l)| view! { <option value=v prop:selected={v == "year"}>{l}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field">
                    <span class="label">"From"</span>
                    <input type="date" prop:value=move || from.get() on:input=move |ev| from.set(event_target_value(&ev))/>
                </label>
                <label class="field">
                    <span class="label">"To / as of"</span>
                    <input type="date" prop:value=move || to.get() on:input=move |ev| to.set(event_target_value(&ev))/>
                </label>
            </div>
            <div class="card">{content}</div>
            <div class="card no-print">
                <div class="card-head"><h3>"Period closing"</h3></div>
                <div class="pad">
                    <p class="muted">
                        {move || match closed() {
                            c if c.is_empty() => "All periods are open. Close the books after the month-end work, so nothing can be posted into finished months.".to_string(),
                            c => format!("The books are closed up to {c}. Nothing can be posted on or before that date."),
                        }}
                        {move || is_admin().then_some(" To reopen, close up to an earlier date (or clear the date).")}
                    </p>
                    <div class="inline-form">
                        <input type="date" aria-label="Close books up to" prop:value=move || close_until.get() on:input=move |ev| close_until.set(event_target_value(&ev))/>
                        <button class="btn primary" disabled=move || st.busy.get() on:click=close><Icon name="lock"/>" Close books up to this date"</button>
                    </div>
                </div>
            </div>
        </div>
    }
}
