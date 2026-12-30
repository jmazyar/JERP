//! Financial statements and analyses.

use jerp_core::money::SumExact;
use jerp_core::util::{add_days, add_months, month_start, year_start};
use jerp_core::{Command, EntityKind, Role, SalesGroup, Statement};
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
    Analysis,
    Vat,
    EuSales,
    Dimensions,
    Budget,
    Gl,
    Journal,
    Statements,
    CashFlow,
    Exports,
    YearEnd,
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
            Tab::Analysis => "Sales analysis",
            Tab::Vat => "VAT return",
            Tab::EuSales => "EU sales list",
            Tab::Dimensions => "Cost centers & projects",
            Tab::Budget => "Budget vs actual",
            Tab::Gl => "General ledger",
            Tab::Journal => "Journal",
            Tab::Statements => "Statements of account",
            Tab::CashFlow => "Cash flow",
            Tab::Exports => "Exports",
            Tab::YearEnd => "Year-end",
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

    let group = RwSignal::new(SalesGroup::Customer);
    let gl_account = RwSignal::new(None::<jerp_core::Id>);
    let statement_customer = RwSignal::new(true);
    let statement_partner = RwSignal::new(None::<jerp_core::Id>);
    let tabs = [Tab::Pl, Tab::Bs, Tab::Tb, Tab::Ar, Tab::Ap, Tab::Sales, Tab::Analysis, Tab::Vat, Tab::EuSales, Tab::Dimensions, Tab::Budget, Tab::Gl, Tab::Journal, Tab::Statements, Tab::CashFlow, Tab::Exports, Tab::YearEnd]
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
            Tab::Gl => view! { <super::ledger_reports::GeneralLedgerView from=f to=t account=gl_account/> }.into_any(),
            Tab::Journal => view! { <super::ledger_reports::JournalView from=f to=t/> }.into_any(),
            Tab::Statements => view! { <super::ledger_reports::PartnerStatementView from=f to=t customer=statement_customer partner=statement_partner/> }.into_any(),
            Tab::CashFlow => view! { <super::ledger_reports::CashFlowView from=f to=t/> }.into_any(),
            Tab::Exports => view! { <super::ledger_reports::ExportsView from=f to=t/> }.into_any(),
            Tab::YearEnd => view! { <super::ledger_reports::YearEndView/> }.into_any(),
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
            Tab::Analysis => {
                let by = group.get();
                let rows = st.db.with(|d| d.sales_analysis(&f, &t, by));
                let total = |x: fn(&jerp_core::SalesRow) -> f64| rows.iter().map(x).sum_exact();
                let (revenue, cost, margin, uncosted) = (total(|r| r.revenue), total(|r| r.cost), total(|r| r.margin), total(|r| r.uncosted));
                let pct = |p: Option<f64>| p.map(|p| format!("{p:.1} %")).unwrap_or_default();
                // Of the revenue whose cost is known, as on each row.
                let costed = revenue - uncosted;
                let total_pct = (costed.abs() > 0.005).then_some((costed - cost) / costed * 100.0);
                let body = rows
                    .iter()
                    .map(|r| {
                        view! {
                            <tr>
                                <td>{r.label.clone()}</td>
                                <td class="num">{fmt::num(r.quantity)}</td>
                                <td class="num">{fmt::money(r.revenue, &cur)}</td>
                                <td class="num">{fmt::money(r.cost, &cur)}</td>
                                <td class="num">{if r.uncosted.abs() > 0.005 { fmt::money(r.uncosted, &cur) } else { String::new() }}</td>
                                <td class="num">{fmt::money(r.margin, &cur)}</td>
                                <td class="num">{pct(r.margin_pct)}</td>
                                <td class="num">{r.documents.to_string()}</td>
                            </tr>
                        }
                    })
                    .collect_view();
                let empty = rows.is_empty();
                let data = StoredValue::new(rows);
                let (f2, t2) = (f.clone(), t.clone());
                let export = move |_| {
                    let header: Vec<String> =
                        [by.label(), "Quantity", "Net revenue", "Cost", "Revenue without cost", "Margin", "Margin % (where cost is known)", "Invoices"].iter().map(|x| x.to_string()).collect();
                    let rows: Vec<Vec<String>> = data.with_value(|rows| {
                        rows.iter()
                            .map(|r| {
                                vec![
                                    fmt::csv_text(&r.label),
                                    fmt::csv_num(r.quantity),
                                    fmt::csv_num(r.revenue),
                                    fmt::csv_num(r.cost),
                                    fmt::csv_num(r.uncosted),
                                    fmt::csv_num(r.margin),
                                    r.margin_pct.map(fmt::csv_num).unwrap_or_default(),
                                    r.documents.to_string(),
                                ]
                            })
                            .collect()
                    });
                    let semicolon = st.db.with_untracked(|d| d.settings.csv_semicolon);
                    st.save_file(format!("sales-analysis-{}-{f2}-{t2}.csv", by.as_str()), fmt::csv(&header, rows.into_iter(), semicolon), "text/csv");
                };
                let choices = SalesGroup::ALL
                    .into_iter()
                    .map(|g| view! { <option value=g.as_str() prop:selected={g == by}>{g.label()}</option> })
                    .collect_view();
                view! {
                    <div class="statement">
                        <div class="statement-head">
                            <h3>"Sales analysis"</h3>
                            <span class="muted">{format!("{} – {}", fmt::date(&f), fmt::date(&t))}</span>
                            <label class="field inline no-print">
                                <span class="label">"By"</span>
                                <select on:change=move |ev| { if let Some(g) = SalesGroup::parse(&event_target_value(&ev)) { group.set(g); } }>{choices}</select>
                            </label>
                            <button class="btn ghost sm no-print" on:click=export><Icon name="download"/><span>"CSV"</span></button>
                        </div>
                        {if empty {
                            view! { <p class="muted">"No posted invoices in this period."</p> }.into_any()
                        } else {
                            view! {
                                <div class="table-wrap">
                                    <table class="table report">
                                        <thead><tr><th>{by.label()}</th><th class="num">"Quantity"</th><th class="num">"Net revenue"</th><th class="num">"Cost"</th><th class="num" title="Revenue of services and of goods invoiced without a delivery: JERP does not know their cost">"Without cost"</th><th class="num">"Margin"</th><th class="num" title="Of the revenue whose cost is known">"Margin %"</th><th class="num">"Invoices"</th></tr></thead>
                                        <tbody>{body}</tbody>
                                        <tfoot><tr class="result good"><td colspan="2">"Total"</td><td class="num">{fmt::money(revenue, &cur)}</td><td class="num">{fmt::money(cost, &cur)}</td><td class="num">{fmt::money(uncosted, &cur)}</td><td class="num">{fmt::money(margin, &cur)}</td><td class="num">{pct(total_pct)}</td><td></td></tr></tfoot>
                                    </table>
                                </div>
                            }.into_any()
                        }}
                        <p class="muted small">"Posted invoices of the period minus credit notes for returns; cancelled invoices do not count. Cost is what the goods delivered for the invoiced orders cost, up to each invoice's date (from stock movements). Services and goods invoiced without a delivery have no known cost: their revenue is under Without cost, and Margin % leaves it out instead of counting it as all margin."</p>
                    </div>
                }
                .into_any()
            }
            Tab::Vat => {
                let v = st.db.with(|d| d.vat_return(&f, &t));
                let pay = v.payable >= 0.0;
                let r = st.db.with(|d| d.vat_box_report(&f, &t));
                let box_rows = r
                    .boxes
                    .iter()
                    .map(|b| {
                        view! {
                            <tr>
                                <td class="strong">{b.box_id.clone()}</td>
                                <td class="muted">{b.codes.join(", ")}</td>
                                <td class="num">{fmt::money(b.net, &cur)}</td>
                                <td class="num">{fmt::money(b.tax, &cur)}</td>
                            </tr>
                        }
                    })
                    .collect_view();
                let code_rows = r
                    .codes
                    .iter()
                    .map(|c| {
                        view! {
                            <tr>
                                <td class="strong">{c.code.clone()}</td>
                                <td>{c.name.clone()}</td>
                                <td class="num">{fmt::money(c.sales_net, &cur)}</td>
                                <td class="num">{fmt::money(c.sales_tax, &cur)}</td>
                                <td class="num">{fmt::money(c.purchases_net, &cur)}</td>
                                <td class="num">{fmt::money(c.tax_due, &cur)}</td>
                                <td class="num">{fmt::money(c.input_tax, &cur)}</td>
                            </tr>
                        }
                    })
                    .collect_view();
                let other = r.other_output != 0.0 || r.other_input != 0.0;
                let (other_out, other_in) = (r.other_output, r.other_input);
                let no_boxes = r.boxes.is_empty();
                let report = StoredValue::new(r);
                let export = move |_| {
                    let header: Vec<String> = ["Box", "Codes", "Net", "VAT"].iter().map(|x| x.to_string()).collect();
                    let (csv, name) = report.with_value(|r| {
                        let mut rows: Vec<Vec<String>> = r.boxes.iter().map(|b| vec![fmt::csv_text(&b.box_id), fmt::csv_text(&b.codes.join(" ")), fmt::csv_num(b.net), fmt::csv_num(b.tax)]).collect();
                        if r.other_output != 0.0 || r.other_input != 0.0 {
                            rows.push(vec![fmt::csv_text("VAT without code (owed)"), String::new(), String::new(), fmt::csv_num(r.other_output)]);
                            rows.push(vec![fmt::csv_text("VAT without code (input)"), String::new(), String::new(), fmt::csv_num(r.other_input)]);
                        }
                        rows.push(vec![fmt::csv_text("Output VAT"), String::new(), String::new(), fmt::csv_num(r.output_vat)]);
                        rows.push(vec![fmt::csv_text("Input VAT"), String::new(), String::new(), fmt::csv_num(r.input_vat)]);
                        rows.push(vec![fmt::csv_text("Payable"), String::new(), String::new(), fmt::csv_num(r.payable)]);
                        let semicolon = st.db.with_untracked(|d| d.settings.csv_semicolon);
                        (fmt::csv(&header, rows.into_iter(), semicolon), format!("vat-return-{}-{}.csv", r.from, r.to))
                    });
                    st.save_file(name, csv, "text/csv");
                };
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
                        <p class="muted small">"Figures come from the VAT accounts of the tax codes (by default Output VAT 2100, Input VAT 1400); VAT settlement payments are left out. Check them against your local filing rules."</p>
                        <div class="statement-head">
                            <h3>"By box of the return"</h3>
                            <button class="btn ghost sm no-print" on:click=export><Icon name="download"/><span>"CSV"</span></button>
                        </div>
                        {if no_boxes {
                            view! { <p class="muted">"No postings with tax codes in this period. Tax codes and their boxes are set in Company settings → Taxes."</p> }.into_any()
                        } else {
                            view! {
                                <div class="table-wrap">
                                    <table class="table report">
                                        <thead><tr><th>"Box"</th><th>"Codes"</th><th class="num">"Net"</th><th class="num">"VAT"</th></tr></thead>
                                        <tbody>{box_rows}</tbody>
                                    </table>
                                </div>
                            }.into_any()
                        }}
                        {other.then(|| view! {
                            <p class="muted small">{format!("VAT posted without a tax code (journal entries by hand, documents from before tax codes): owed {}, input {}. Put it in the right boxes yourself.", fmt::money(other_out, &cur), fmt::money(other_in, &cur))}</p>
                        })}
                        <div class="statement-head"><h3>"By tax code"</h3></div>
                        <div class="table-wrap">
                            <table class="table report">
                                <thead><tr><th>"Code"</th><th>"Name"</th><th class="num">"Sales net"</th><th class="num">"Output VAT"</th><th class="num">"Purchases net"</th><th class="num">"VAT due (self-assessed)"</th><th class="num">"Input VAT"</th></tr></thead>
                                <tbody>{code_rows}</tbody>
                            </table>
                        </div>
                    </div>
                }
                .into_any()
            }
            Tab::EuSales => {
                let rows = st.db.with(|d| d.eu_sales_list(&f, &t));
                let (goods, services) = (rows.iter().map(|r| r.goods).sum_exact(), rows.iter().map(|r| r.services).sum_exact());
                let body = rows
                    .iter()
                    .map(|r| {
                        view! {
                            <tr>
                                <td>{r.customer.clone()}</td>
                                <td>{r.country.clone()}</td>
                                <td>{r.vat_id.clone()}</td>
                                <td class="num">{fmt::money(r.goods, &cur)}</td>
                                <td class="num">{fmt::money(r.services, &cur)}</td>
                            </tr>
                        }
                    })
                    .collect_view();
                let empty = rows.is_empty();
                let data = StoredValue::new(rows);
                let (f2, t2) = (f.clone(), t.clone());
                let export = move |_| {
                    let header: Vec<String> = ["Country", "VAT ID", "Customer", "Goods", "Services"].iter().map(|x| x.to_string()).collect();
                    let rows: Vec<Vec<String>> = data.with_value(|rows| {
                        rows.iter()
                            .map(|r| vec![fmt::csv_text(&r.country), fmt::csv_text(&r.vat_id), fmt::csv_text(&r.customer), fmt::csv_num(r.goods), fmt::csv_num(r.services)])
                            .collect()
                    });
                    let semicolon = st.db.with_untracked(|d| d.settings.csv_semicolon);
                    st.save_file(format!("eu-sales-list-{f2}-{t2}.csv"), fmt::csv(&header, rows.into_iter(), semicolon), "text/csv");
                };
                view! {
                    <div class="statement">
                        <div class="statement-head">
                            <h3>"EU sales list"</h3>
                            <span class="muted">{format!("{} – {}", fmt::date(&f), fmt::date(&t))}</span>
                            <button class="btn ghost sm no-print" on:click=export><Icon name="download"/><span>"CSV"</span></button>
                        </div>
                        {if empty {
                            view! { <p class="muted">"No tax-free intra-EU supplies or reverse-charge services in this period."</p> }.into_any()
                        } else {
                            view! {
                                <div class="table-wrap">
                                    <table class="table report">
                                        <thead><tr><th>"Customer"</th><th>"Country"</th><th>"VAT ID"</th><th class="num">"Goods"</th><th class="num">"Services"</th></tr></thead>
                                        <tbody>{body}</tbody>
                                        <tfoot><tr class="result good"><td colspan="3">"Total"</td><td class="num">{fmt::money(goods, &cur)}</td><td class="num">{fmt::money(services, &cur)}</td></tr></tfoot>
                                    </table>
                                </div>
                            }.into_any()
                        }}
                        <p class="muted small">"Net amounts per customer VAT ID from invoices with intra-EU supply and reverse-charge codes, minus their credit notes. Confirm your customers' VAT IDs with the official EU service before filing."</p>
                    </div>
                }
                .into_any()
            }
            Tab::Dimensions => {
                let table = |title: &'static str, rows: Vec<jerp_core::DimensionRow>, open: EntityKind| {
                    let body = rows
                        .into_iter()
                        .map(|r| {
                            let id = r.id;
                            view! {
                                <tr class="clickable" tabindex="0" on:click=move |_| st.open(open, id) on:keydown=on_enter(move || st.open(open, id))>
                                    <td>{r.name.clone()}</td>
                                    <td class="num">{fmt::money(r.income, &cur)}</td>
                                    <td class="num">{fmt::money(r.expense, &cur)}</td>
                                    <td class={if r.result >= 0.0 { "num strong" } else { "num strong bad" }}>{fmt::money(r.result, &cur)}</td>
                                </tr>
                            }
                        })
                        .collect_view();
                    view! {
                        <div class="statement-head"><h3>{title}</h3></div>
                        <div class="table-wrap">
                            <table class="table report">
                                <thead><tr><th>"Name"</th><th class="num">"Income"</th><th class="num">"Expense"</th><th class="num">"Result"</th></tr></thead>
                                <tbody>{body}</tbody>
                            </table>
                        </div>
                    }
                };
                let centers = st.db.with(|d| d.dimension_report(&f, &t, false));
                // Projects is an add-on (see Add-ons).
                let projects = st.db.with(|d| d.module_on(jerp_core::Module::Projects).then(|| d.dimension_report(&f, &t, true)));
                view! {
                    <div class="statement">
                        <div class="statement-head"><h3>"Cost centers & projects"</h3><span class="muted">{format!("{} – {}", fmt::date(&f), fmt::date(&t))}</span></div>
                        {table("Cost centers", centers, EntityKind::CostCenter)}
                        {projects.map(|p| table("Projects", p, EntityKind::Project))}
                        <p class="muted small">"Income and expense accounts posted with a cost center or project: invoice and bill lines, journal entries and payroll."</p>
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
