//! Monthly payroll runs and payslips.

use jerp_core::money::SumExact;
use jerp_core::{Command, EntityKind};
use leptos::prelude::*;

use crate::api;
use crate::components::{on_enter, Empty, Kpi, PageHeader};
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, Modal};

#[component]
pub fn Payroll() -> impl IntoView {
    let st = use_app();
    let period = RwSignal::new(api::today()[..7].to_string());

    let periods = Memo::new(move |_| {
        st.db.with(|d| {
            let mut v: Vec<(String, usize, f64, f64)> = Vec::new();
            for p in &d.payslips {
                match v.iter_mut().find(|x| x.0 == p.period) {
                    Some(x) => {
                        x.1 += 1;
                        x.2 += p.gross;
                        x.3 += p.net;
                    }
                    None => v.push((p.period.clone(), 1, p.gross, p.net)),
                }
            }
            v.sort_by(|a, b| b.0.cmp(&a.0));
            v
        })
    });

    let run = move |_| {
        let p = period.get_untracked();
        st.modal.set(Some(Modal::Confirm {
            title: format!("Run payroll for {}?", fmt::period(&p)),
            message: "Payslips are created for every active employee and the payroll journal is posted.".into(),
            confirm: "Run payroll".into(),
            cmd: Command::RunPayroll { period: p },
            base: api::rev(),
            danger: false,
            then: None,
        }));
    };
    let pay = move |_| {
        let p = period.get_untracked();
        st.modal.set(Some(Modal::Confirm {
            title: format!("Pay salaries for {}?", fmt::period(&p)),
            message: "The total net pay is booked as paid from the bank account.".into(),
            confirm: "Pay salaries".into(),
            cmd: Command::PayPayroll { period: p },
            base: api::rev(),
            danger: false,
            then: None,
        }));
    };

    let slips = move || {
        let p = period.get();
        st.db.with(|d| {
            d.payslips
                .iter()
                .filter(|s| s.period == p)
                .map(|s| {
                    let name = s.employee_id.map(|e| d.title_of(EntityKind::Employee, e)).unwrap_or_default();
                    (s.id, name, s.gross, s.income_tax, s.social_security, s.net)
                })
                .collect::<Vec<_>>()
        })
    };

    view! {
        <div class="page">
            <PageHeader title="Payroll" icon="banknote" subtitle="Run monthly payroll, post it to the ledger and print payslips.">
                <input type="month" class="month-input" aria-label="Payroll period" max=api::today()[..7].to_string() prop:value=move || period.get() on:input=move |ev| period.set(event_target_value(&ev))/>
                <button class="btn ghost" aria-label="Pay salaries" on:click=pay><Icon name="wallet"/><span class="hide-sm">"Pay salaries"</span></button>
                <button class="btn primary" on:click=run><Icon name="play"/><span>"Run payroll"</span></button>
            </PageHeader>
            <div class="kpi-grid">
                {move || {
                    let s = slips();
                    let c = st.currency();
                    let gross: f64 = s.iter().map(|x| x.2).sum_exact();
                    let tax: f64 = s.iter().map(|x| x.3 + x.4).sum_exact();
                    let net: f64 = s.iter().map(|x| x.5).sum_exact();
                    view! {
                        <Kpi label="Employees paid" value=s.len().to_string() icon="users" tone="blue" sub=fmt::period(&period.get())/>
                        <Kpi label="Gross pay" value=fmt::money(gross, &c) icon="banknote" tone="violet"/>
                        <Kpi label="Taxes & social security" value=fmt::money(tax, &c) icon="shield" tone="amber"/>
                        <Kpi label="Net pay" value=fmt::money(net, &c) icon="wallet" tone="teal"/>
                    }
                }}
            </div>
            <div class="grid-2-1">
                <div class="card table-card">
                    <div class="card-head"><h3>{move || format!("Payslips · {}", fmt::period(&period.get()))}</h3></div>
                    {move || {
                        let s = slips();
                        let c = st.currency();
                        if s.is_empty() {
                            view! { <Empty icon="banknote" title="No payslips for this period" text="Choose a month and press “Run payroll”."/> }.into_any()
                        } else {
                            let rows = s
                                .into_iter()
                                .map(|(id, name, g, t, so, n)| {
                                    view! {
                                        <tr class="clickable" tabindex="0" on:click=move |_| st.modal.set(Some(Modal::Payslip { id }))
                                            on:keydown=on_enter(move || st.modal.set(Some(Modal::Payslip { id })))>
                                            <td><strong>{name}</strong></td>
                                            <td class="num">{fmt::money(g, &c)}</td>
                                            <td class="num">{fmt::money(t, &c)}</td>
                                            <td class="num">{fmt::money(so, &c)}</td>
                                            <td class="num strong">{fmt::money(n, &c)}</td>
                                            <td><Icon name="printer"/></td>
                                        </tr>
                                    }
                                })
                                .collect_view();
                            view! {
                                <div class="table-wrap">
                                    <table class="table">
                                        <thead><tr><th>"Employee"</th><th class="num">"Gross"</th><th class="num">"Income tax"</th><th class="num">"Social sec."</th><th class="num">"Net"</th><th></th></tr></thead>
                                        <tbody>{rows}</tbody>
                                    </table>
                                </div>
                            }
                            .into_any()
                        }
                    }}
                </div>
                <div class="card">
                    <div class="card-head"><h3>"Payroll history"</h3></div>
                    <div class="list">
                        {move || {
                            let c = st.currency();
                            periods
                                .get()
                                .into_iter()
                                .map(|(p, n, g, net)| {
                                    let p2 = p.clone();
                                    view! {
                                        <button class="list-item" on:click=move |_| period.set(p2.clone())>
                                            <span class="li-icon"><Icon name="calendar"/></span>
                                            <span class="li-text">{fmt::period(&p)}<small class="muted">{format!("{n} employees · gross {}", fmt::money(g, &c))}</small></span>
                                            <span class="li-meta">{fmt::money(net, &c)}</span>
                                        </button>
                                    }
                                })
                                .collect_view()
                        }}
                    </div>
                    <p class="muted pad small">{move || st.db.with(|d| format!(
                        "Rates: income tax {}% · social security {}% (change in Company settings).",
                        fmt::num(d.settings.income_tax_rate),
                        fmt::num(d.settings.social_security_rate)
                    ))}</p>
                </div>
            </div>
        </div>
    }
}
