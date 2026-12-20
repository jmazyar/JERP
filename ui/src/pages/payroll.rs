//! Monthly payroll runs and payslips, payment files and payroll rules.

use jerp_core::money::SumExact;
use jerp_core::{Command, EntityKind, PayrollRules, Payslip};
use leptos::prelude::*;

use crate::api;
use crate::components::{on_enter, Empty, Kpi, PageHeader};
use crate::entity::EntityPage;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, AppState, Modal};

/// One payslip of the table: id (0: not booked), name, gross, tax, other
/// deductions, net, employer's part.
type Row = (u64, String, f64, f64, f64, f64, f64);

#[derive(Clone, Default, PartialEq)]
struct Month {
    booked: bool,
    paid: bool,
    rows: Vec<Row>,
    notes: Vec<String>,
}

#[component]
pub fn Payroll() -> impl IntoView {
    let st = use_app();
    let period = RwSignal::new(api::today()[..7].to_string());
    let by_provider = Memo::new(move |_| st.db.with(|d| d.settings.payroll_by_provider));
    let importing = RwSignal::new(false);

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
            message: "Payslips are created for every active employee and the payroll journal is posted. You can undo it until the salaries are paid.".into(),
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

    let undo = move |_| {
        let p = period.get_untracked();
        st.modal.set(Some(Modal::Confirm {
            title: format!("Undo payroll for {}?", fmt::period(&p)),
            message: "The payslips are deleted and the journal entry is reversed, so that you can correct something and run the month again.".into(),
            confirm: "Undo payroll".into(),
            cmd: Command::UndoPayroll { period: p },
            base: api::rev(),
            danger: true,
            then: None,
        }));
    };

    // What is booked for the month, or what a payroll run would book.
    let month = Memo::new(move |_| {
        let p = period.get();
        st.db.with(|d| {
            let slips: Vec<Payslip> = d.payslips.iter().filter(|s| s.period == p).cloned().collect();
            let mut m = Month { booked: !slips.is_empty(), ..Default::default() };
            let slips = if m.booked || d.settings.payroll_by_provider {
                slips
            } else {
                match d.calculate_payroll(&p) {
                    Ok(run) => {
                        m.notes = run.notes;
                        run.slips
                    }
                    Err(e) => {
                        m.notes = vec![e];
                        Vec::new()
                    }
                }
            };
            m.paid = jerp_core::util::AccountingPeriod::parse(&p).is_some_and(|x| m.booked && d.payroll_is_paid(x));
            m.rows = slips
                .into_iter()
                .map(|s| {
                    let name = s.employee_id.map(|e| d.title_of(EntityKind::Employee, e)).unwrap_or_default();
                    (s.id, name, s.gross, s.income_tax, s.social_security + s.other_deductions, s.net, s.employer_contributions)
                })
                .collect();
            m
        })
    });
    let slips = move || month.with(|m| m.rows.clone());
    let booked = move || month.with(|m| m.booked);

    view! {
        <div class="page">
            <PageHeader title="Payroll" icon="banknote" subtitle="Run monthly payroll, post it to the ledger and print payslips.">
                <input type="month" class="month-input" aria-label="Payroll period" max=api::today()[..7].to_string() prop:value=move || period.get() on:input=move |ev| period.set(event_target_value(&ev))/>
                // Booked but not paid yet: undo, payment file and paying are what is left to do.
                {move || (booked() && !month.with(|m| m.paid)).then(|| view! {
                    <button class="btn ghost" aria-label="Undo" on:click=undo><Icon name="undo"/><span class="hide-sm">"Undo"</span></button>
                    <button class="btn ghost" aria-label="Payment file" on:click=move |_| payment_file(st, &period.get_untracked())><Icon name="download"/><span class="hide-sm">"Payment file"</span></button>
                    <button class="btn ghost" aria-label="Pay salaries" on:click=pay><Icon name="wallet"/><span class="hide-sm">"Pay salaries"</span></button>
                })}
                {move || if by_provider.get() {
                    view! {
                        <button class="btn ghost" aria-label="Export for the provider" on:click=move |_| export_inputs(st, &period.get_untracked())><Icon name="download"/><span class="hide-sm">"Export for the provider"</span></button>
                        <button class="btn primary" aria-expanded=move || importing.get().to_string() on:click=move |_| importing.update(|v| *v = !*v)><Icon name="upload"/><span>"Import results"</span></button>
                    }.into_any()
                } else if booked() {
                    // A month is run once; "Undo" makes it possible again.
                    ().into_any()
                } else {
                    view! { <button class="btn primary" on:click=run><Icon name="play"/><span>"Run payroll"</span></button> }.into_any()
                }}
            </PageHeader>
            {move || (by_provider.get() && importing.get()).then(|| view! { <ImportResults period=period open=importing/> })}
            <div class="kpi-grid">
                {move || {
                    let c = st.currency();
                    // Added up in place: the month can hold thousands of payslips.
                    let (n, gross, tax, net, employer) = month.with(|m| {
                        let s = &m.rows;
                        let gross: f64 = s.iter().map(|x| x.2).sum_exact();
                        let tax: f64 = s.iter().map(|x| x.3 + x.4).sum_exact();
                        let net: f64 = s.iter().map(|x| x.5).sum_exact();
                        let employer: f64 = s.iter().map(|x| x.6).sum_exact();
                        (s.len(), gross, tax, net, employer)
                    });
                    view! {
                        <Kpi label="Employees" value=n.to_string() icon="users" tone="blue" sub=fmt::period(&period.get())/>
                        <Kpi label="Gross pay" value=fmt::money(gross, &c) icon="banknote" tone="violet"/>
                        <Kpi label="Taxes & deductions" value=fmt::money(tax, &c) icon="shield" tone="amber"
                            sub={if employer > 0.0 { format!("plus {} paid by the employer", fmt::money(employer, &c)) } else { String::new() }}/>
                        <Kpi label="Net pay" value=fmt::money(net, &c) icon="wallet" tone="teal"/>
                    }
                }}
            </div>
            <div class="grid-2-1">
                <div class="card table-card">
                    <div class="card-head"><h3>{move || format!("{} · {}", if booked() || by_provider.get() { "Payslips" } else { "Preview" }, fmt::period(&period.get()))}</h3></div>
                    {move || month.with(|m| m.notes.clone()).into_iter().map(|n| view! { <div class="notice flush"><Icon name="alert"/>{n}</div> }).collect_view()}
                    {move || {
                        let s = slips();
                        let c = st.currency();
                        if s.is_empty() {
                            view! { <Empty icon="banknote" title="No payslips for this period" text={if by_provider.get() { "Send the month's inputs to your payroll provider, then import its results." } else { "Choose a month and press “Run payroll”." }}/> }.into_any()
                        } else {
                            let rows = s
                                .into_iter()
                                .map(|(id, name, g, t, so, n, _)| {
                                    let open = move || if id != 0 { st.modal.set(Some(Modal::Payslip { id })) };
                                    view! {
                                        <tr class:clickable={id != 0} tabindex={if id != 0 { "0" } else { "-1" }} on:click=move |_| open() on:keydown=on_enter(open)>
                                            <td><strong>{name}</strong></td>
                                            <td class="num">{fmt::money(g, &c)}</td>
                                            <td class="num">{fmt::money(t, &c)}</td>
                                            <td class="num">{fmt::money(so, &c)}</td>
                                            <td class="num strong">{fmt::money(n, &c)}</td>
                                            <td>{(id != 0).then(|| view! { <Icon name="printer"/> })}</td>
                                        </tr>
                                    }
                                })
                                .collect_view();
                            view! {
                                <div class="table-wrap">
                                    <table class="table">
                                        <thead><tr><th>"Employee"</th><th class="num">"Gross"</th><th class="num">"Income tax"</th><th class="num">"Social sec. & other"</th><th class="num">"Net"</th><th></th></tr></thead>
                                        <tbody>{rows}</tbody>
                                    </table>
                                </div>
                            }
                            .into_any()
                        }
                    }}
                </div>
                <div class="card">
                    <div class="card-head">
                        <h3>"Payroll history"</h3>
                        <button class="btn ghost small" title="All payslips of the year as a table" on:click=move |_| export_year(st, &period.get_untracked())>
                            <Icon name="download"/><span>{move || format!("Year {}", &period.get()[..4.min(period.get().len())])}</span>
                        </button>
                    </div>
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
                                            <span class="li-text">{fmt::period(&p)}<small class="muted">{format!("{} · gross {}", employees(n), fmt::money(g, &c))}</small></span>
                                            <span class="li-meta">{fmt::money(net, &c)}</span>
                                        </button>
                                    }
                                })
                                .collect_view()
                        }}
                    </div>
                    <p class="muted pad small">{move || st.db.with(|d| match d.settings.payroll_by_provider {
                        true => "Calculated by your payroll provider (change in Company settings).".to_string(),
                        false if !d.payroll_rules.is_empty() => "Calculated by your payroll rules. Bonuses and deductions are pay items.".to_string(),
                        false => format!(
                            "Flat rates: income tax {}% · social security {}%. For the rules of your country, add payroll rules or choose a payroll provider in Company settings.",
                            fmt::num(d.settings.income_tax_rate),
                            fmt::num(d.settings.social_security_rate)
                        ),
                    })}</p>
                </div>
            </div>
        </div>
    }
}

/// `1 employee`, `12 employees`.
fn employees(n: usize) -> String {
    fmt::count(n, "employee", "employees")
}

/// Save what the provider needs for the month as a table.
fn export_inputs(st: AppState, period: &str) {
    let inputs = match st.db.with_untracked(|d| d.payroll_inputs(period)) {
        Ok(i) if i.is_empty() => return st.toast(false, "Nobody with a salary is employed in this month"),
        Ok(i) => i,
        Err(e) => return st.toast(false, e),
    };
    let header = [
        "Employee no.", "First name", "Last name", "Birth date", "Address", "IBAN", "Hired on", "Last working day", "Employment type",
        "Annual salary", "Gross", "Vacation days", "Sick days", "Unpaid days", "Other days off", "Pay items",
    ]
    .map(String::from);
    let rows = inputs.into_iter().map(|p| {
        let e = p.employee;
        let texts = [&e.employee_no, &e.first_name, &e.last_name, &e.birth_date, &e.address, &e.iban, &e.hire_date, &e.exit_date];
        let mut row: Vec<String> = texts.into_iter().map(|t| fmt::csv_text(t)).collect();
        row.push(fmt::humanize(e.employment_type.as_str()));
        row.extend([e.salary, p.gross, p.vacation_days, p.sick_days, p.unpaid_days, p.other_days].map(fmt::csv_num));
        let items = p.items.iter().map(|(i, amount)| format!("{} ({}): {amount:.2}", i.name, fmt::humanize(i.kind.as_str())));
        row.push(fmt::csv_text(&items.collect::<Vec<_>>().join("; ")));
        row
    });
    st.save_file(format!("payroll-inputs-{period}.csv"), fmt::csv(&header, rows, st.db.with_untracked(|d| d.settings.csv_semicolon)), "text/csv");
}

/// Read the provider's table, show what it says, and book it.
#[component]
fn ImportResults(period: RwSignal<String>, open: RwSignal<bool>) -> impl IntoView {
    let st = use_app();
    let csv = RwSignal::new(String::new());
    let partial = RwSignal::new(false);
    let pick = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
        input.set_value("");
        leptos::task::spawn_local(async move {
            match api::read_file(file).await {
                Ok(text) => csv.set(text),
                Err(e) => st.toast(false, e),
            }
        });
    };
    let file = Memo::new(move |_| {
        let (text, month) = (csv.get(), period.get());
        (!text.trim().is_empty()).then(|| st.db.with(|d| d.read_payroll(&month, &text)))
    });
    let book = move |_| {
        st.run(Command::ImportPayroll { period: period.get_untracked(), csv: csv.get_untracked(), partial: partial.get_untracked() }, move |_| {
            let _ = csv.try_set(String::new());
            let _ = open.try_set(false);
        })
    };
    view! {
        <div class="card import-box">
            <div class="card-head"><h3>{move || format!("Import payroll results · {}", fmt::period(&period.get()))}</h3></div>
            <p class="muted">
                "A CSV table with a line of column names and one line per employee: "
                <code>"Employee no; Gross; Income tax; Social security; Other deductions; Net; Employer contributions"</code>
                ". Commas, semicolons or tabs all work, and many names in other languages are recognised. Amounts are in your company currency."
            </p>
            <label class="btn ghost file-btn">
                <Icon name="file"/><span>"Choose CSV file"</span>
                <input type="file" accept=".csv,.txt,text/csv" on:change=pick/>
            </label>
            <textarea class="mono" rows="6" aria-label="Payroll results" prop:value=move || csv.get()
                on:input=move |ev| csv.set(event_target_value(&ev))></textarea>
            {move || file.get().map(|f| match f {
                Err(e) => view! { <div class="notice flush"><Icon name="alert"/>{e}</div> }.into_any(),
                Ok(f) => {
                    let c = st.currency();
                    let total = |get: fn(&jerp_core::PayrollLine) -> f64| f.lines.iter().map(get).sum_exact();
                    let sums = [
                        total(|l| l.gross), total(|l| l.income_tax), total(|l| l.social_security),
                        total(|l| l.other_deductions), total(|l| l.net), total(|l| l.employer_contributions),
                    ];
                    let cells = |amounts: [f64; 6]| amounts.map(|x| view! { <td class="num">{fmt::money(x, &c)}</td> }).collect_view();
                    let rows = f
                        .lines
                        .iter()
                        .map(|l| view! {
                            <tr><td>{l.name.clone()}</td>{cells([l.gross, l.income_tax, l.social_security, l.other_deductions, l.net, l.employer_contributions])}</tr>
                        })
                        .collect_view();
                    let missing = !f.missing.is_empty();
                    view! {
                        {missing.then(|| view! {
                            <label class="check">
                                <input type="checkbox" prop:checked=move || partial.get() on:change=move |ev| partial.set(event_target_checked(&ev))/>
                                <span>{format!("Not paid this month: {}", f.missing.join(", "))}</span>
                            </label>
                        })}
                        {f.notes.iter().map(|n| view! { <div class="notice flush"><Icon name="alert"/>{n.clone()}</div> }).collect_view()}
                        <div class="table-wrap">
                            <table class="table payroll-preview">
                                <thead><tr>
                                    <th>"Employee"</th><th class="num">"Gross"</th><th class="num">"Income tax"</th><th class="num">"Social sec."</th>
                                    <th class="num">"Other"</th><th class="num">"Net"</th><th class="num">"Employer"</th>
                                </tr></thead>
                                <tbody>{rows}</tbody>
                                <tfoot><tr class="strong"><td>{employees(f.lines.len())}</td>{cells(sums)}</tr></tfoot>
                            </table>
                        </div>
                    }
                    .into_any()
                }
            })}
            <div class="row-end">
                <button class="btn ghost" on:click=move |_| open.set(false)>"Cancel"</button>
                <button class="btn primary" on:click=book disabled=move || st.busy.get() || !matches!(file.get(), Some(Ok(f)) if f.missing.is_empty() || partial.get())>
                    <Icon name="check"/><span>"Book payroll"</span>
                </button>
            </div>
        </div>
    }
}

/// The salaries as a file for the bank: SEPA where the company has an IBAN,
/// otherwise a table.
fn payment_file(st: AppState, period: &str) {
    let sepa = st.db.with_untracked(|d| d.settings.currency == "EUR" && !d.settings.bank_iban.trim().is_empty());
    if sepa {
        return match st.db.with_untracked(|d| d.sepa_salaries(period, &api::now())) {
            Ok(xml) => st.save_file(format!("salaries-{period}.xml"), xml, "application/xml"),
            Err(e) => st.toast(false, e),
        };
    }
    let (list, currency) = st.db.with_untracked(|d| (d.salary_transfers(period), d.settings.currency.clone()));
    let list = match list {
        Ok(l) => l,
        Err(e) => return st.toast(false, e),
    };
    let header = ["Name", "Account", "Bank code", "Amount", "Currency", "Reference"].map(String::from);
    let rows = list.into_iter().map(|t| {
        let mut row = [&t.name, &t.account, &t.bank_code].map(|x| fmt::csv_text(x)).to_vec();
        row.extend([fmt::csv_num(t.amount), currency.clone(), fmt::csv_text(&format!("Salary {period} {}", t.payslip))]);
        row
    });
    st.save_file(format!("salaries-{period}.csv"), fmt::csv(&header, rows, st.db.with_untracked(|d| d.settings.csv_semicolon)), "text/csv");
}

/// Every payslip of the calendar year, for the accountant or a yearly report.
fn export_year(st: AppState, period: &str) {
    let year = period.get(..4).unwrap_or_default().to_string();
    let rows: Vec<Vec<String>> = st.db.with_untracked(|d| {
        let mut slips: Vec<&Payslip> = d.payslips.iter().filter(|p| p.period.starts_with(&year)).collect();
        slips.sort_by(|a, b| (a.employee_id, &a.period).cmp(&(b.employee_id, &b.period)));
        slips
            .into_iter()
            .map(|p| {
                let e = p.employee_id.and_then(|e| d.get::<jerp_core::Employee>(e)).cloned().unwrap_or_default();
                let mut row = [&e.employee_no, &e.full_name(), &p.period, &p.number].map(|x| fmt::csv_text(x)).to_vec();
                row.extend([p.gross, p.taxable, p.income_tax, p.social_security, p.other_deductions, p.net, p.employer_contributions].map(fmt::csv_num));
                row
            })
            .collect()
    });
    if rows.is_empty() {
        return st.toast(false, format!("There are no payslips in {year}"));
    }
    let header = [
        "Employee no.", "Name", "Month", "Payslip", "Gross", "Taxable", "Income tax", "Social security", "Other deductions", "Net",
        "Employer contributions",
    ]
    .map(String::from);
    st.save_file(format!("payroll-{year}.csv"), fmt::csv(&header, rows.into_iter(), st.db.with_untracked(|d| d.settings.csv_semicolon)), "text/csv");
}

/// The payroll rules, with templates to start from.
#[component]
pub fn PayrollRulesPage() -> impl IntoView {
    let st = use_app();
    let templates = StoredValue::new(jerp_core::payroll_templates());
    let month = |d: &str| fmt::period(d.get(..7).unwrap_or(d));
    let name = move |r: &PayrollRules| format!("{} · {} to {}", r.name, month(r.valid_from.as_str()), month(r.valid_to.as_str()));
    let add = move |ev: leptos::ev::Event| {
        let select: web_sys::HtmlSelectElement = event_target(&ev);
        let Some(t) = select.value().parse::<usize>().ok().and_then(|i| templates.with_value(|t| t.get(i).cloned())) else { return };
        select.set_value("");
        let first = st.db.with_untracked(|d| d.payroll_rules.is_empty());
        match serde_json::to_value(PayrollRules { is_default: first, ..t }) {
            Ok(v) => st.open_new(EntityKind::PayrollRules, v),
            Err(e) => st.toast(false, e.to_string()),
        }
    };
    let options = templates.with_value(|t| t.iter().enumerate().map(|(i, r)| view! { <option value=i.to_string()>{name(r)}</option> }).collect_view());
    view! {
        <div class="page">
            <PageHeader title="Payroll rules" icon="sliders" subtitle="Tax brackets, allowances and contributions of your country, for each tax year.">
                <button class="btn primary" on:click=move |_| st.open_new(EntityKind::PayrollRules, serde_json::json!({}))>
                    <Icon name="plus"/><span>"New payroll rules"</span>
                </button>
            </PageHeader>
            <div class="card import-box">
                <div class="card-head"><h3>"Start from a template"</h3></div>
                <p class="muted">
                    "Choose your country, compare every rate with its source, add what is missing, then save. Add a new version with the same name for every tax year: "
                    "payroll is refused for months without rates. JERP does not send anything to the authorities. Have somebody who knows the payroll of your country check the first payslips."
                </p>
                <select aria-label="Template" on:change=add>
                    <option value="">"Choose a template …"</option>
                    {options}
                </select>
            </div>
            <EntityPage kind=EntityKind::PayrollRules hide_header=true/>
        </div>
    }
}
