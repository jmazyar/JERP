//! Report tabs of the books: general ledger, journal, statements of account,
//! cash flow, exports for the tax adviser and auditors, and the year-end.

use jerp_core::{Command, EntityKind, FinanceAction, Id, Role};
use leptos::prelude::*;

use crate::api;
use crate::components::on_enter;
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

/// The general ledger of one account, with its running balance; a row
/// opens its journal entry.
#[component]
pub fn GeneralLedgerView(from: String, to: String, account: RwSignal<Option<Id>>) -> impl IntoView {
    let st = use_app();
    let cur = st.currency();
    let accounts: Vec<(Id, String)> = st.db.with_untracked(|d| {
        let mut list: Vec<(String, Id, String)> = d.accounts.iter().map(|a| (a.code.clone(), a.id, format!("{} · {}", a.code, a.name))).collect();
        list.sort();
        list.into_iter().map(|(_, id, label)| (id, label)).collect()
    });
    if account.get_untracked().is_none() {
        account.set(accounts.first().map(|(id, _)| *id));
    }
    let options = accounts
        .into_iter()
        .map(|(id, label)| view! { <option value=id.to_string() prop:selected=move || account.get() == Some(id)>{label}</option> })
        .collect_view();
    let (f, t) = (from.clone(), to.clone());
    let ledger = Memo::new(move |_| account.get().map(|id| st.db.with(|d| d.general_ledger(id, &f, &t))));
    let export = move |_| {
        let Some(gl) = ledger.get_untracked() else { return };
        let header = ["Date", "Entry", "Source", "Reference", "Text", "Contra accounts", "Debit", "Credit", "Balance"].map(String::from);
        let rows = gl.rows.iter().map(|r| {
            vec![
                r.date.clone(),
                fmt::csv_text(&r.number),
                fmt::csv_text(&r.source),
                fmt::csv_text(&r.reference),
                fmt::csv_text(&r.text),
                fmt::csv_text(&r.contra),
                fmt::csv_num(r.debit),
                fmt::csv_num(r.credit),
                fmt::csv_num(r.balance),
            ]
        });
        let semicolon = st.db.with_untracked(|d| d.settings.csv_semicolon);
        st.save_file(format!("ledger-{}.csv", gl.account.split(' ').next().unwrap_or("account")), fmt::csv(&header, rows, semicolon), "text/csv");
    };
    let body = move || {
        let Some(gl) = ledger.get() else {
            return view! { <p class="muted pad">"Choose an account."</p> }.into_any();
        };
        let cur = cur.clone();
        let rows = gl
            .rows
            .iter()
            .map(|r| {
                let je = r.je_id;
                view! {
                    <tr class="clickable" tabindex="0" on:click=move |_| st.open(EntityKind::JournalEntry, je) on:keydown=on_enter(move || st.open(EntityKind::JournalEntry, je))>
                        <td>{fmt::date(&r.date)}</td>
                        <td>{r.number.clone()}</td>
                        <td>{r.source.clone()}</td>
                        <td>{r.reference.clone()}</td>
                        <td>{r.text.clone()}</td>
                        <td>{r.contra.clone()}</td>
                        <td class="num">{fmt::money(r.debit, &cur)}</td>
                        <td class="num">{fmt::money(r.credit, &cur)}</td>
                        <td class="num">{fmt::money(r.balance, &cur)}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table report">
                    <thead><tr><th>"Date"</th><th>"Entry"</th><th>"Source"</th><th>"Reference"</th><th>"Text"</th><th>"Contra"</th><th class="num">"Debit"</th><th class="num">"Credit"</th><th class="num">"Balance"</th></tr></thead>
                    <tbody>
                        <tr class="subtotal"><td colspan="8">"Opening balance"</td><td class="num">{fmt::money(gl.opening, &cur)}</td></tr>
                        {rows}
                    </tbody>
                    <tfoot><tr class="result good"><td colspan="6">"Movements and closing balance"</td><td class="num">{fmt::money(gl.debit, &cur)}</td><td class="num">{fmt::money(gl.credit, &cur)}</td><td class="num">{fmt::money(gl.closing, &cur)}</td></tr></tfoot>
                </table>
            </div>
        }
        .into_any()
    };
    view! {
        <div class="statement">
            <div class="statement-head"><h3>"General ledger"</h3><span class="muted">{format!("{} – {}", fmt::date(&from), fmt::date(&to))}</span></div>
            <div class="inline-form no-print">
                <select aria-label="Account" on:change=move |ev| account.set(event_target_value(&ev).parse::<Id>().ok())>{options}</select>
                <button class="btn ghost" on:click=export><Icon name="download"/><span>"Export CSV"</span></button>
            </div>
            {body}
        </div>
    }
}

/// Every journal entry of the period with its lines.
#[component]
pub fn JournalView(from: String, to: String) -> impl IntoView {
    let st = use_app();
    let cur = st.currency();
    let entries = st.db.with(|d| {
        d.journal_list(&from, &to)
            .into_iter()
            .map(|je| {
                let lines: Vec<(String, String, f64, f64)> = je
                    .lines
                    .iter()
                    .map(|l| {
                        let code = l.account_id.and_then(|a| d.accounts.iter().find(|x| x.id == a)).map(|a| format!("{} {}", a.code, a.name)).unwrap_or_default();
                        (code, l.description.clone(), l.debit, l.credit)
                    })
                    .collect();
                (je.id, je.number.clone(), je.date.clone(), je.source.clone(), je.memo.clone(), lines)
            })
            .collect::<Vec<_>>()
    });
    let count = entries.len();
    let body = entries
        .into_iter()
        .map(|(id, number, date, source, memo, lines)| {
            let cur = cur.clone();
            let lines = lines
                .into_iter()
                .map(|(account, text, debit, credit)| {
                    view! {
                        <tr>
                            <td></td><td></td><td>{account}</td><td>{text}</td>
                            <td class="num">{(debit != 0.0).then(|| fmt::money(debit, &cur))}</td>
                            <td class="num">{(credit != 0.0).then(|| fmt::money(credit, &cur))}</td>
                        </tr>
                    }
                })
                .collect_view();
            view! {
                <tr class="clickable subtotal" tabindex="0" on:click=move |_| st.open(EntityKind::JournalEntry, id) on:keydown=on_enter(move || st.open(EntityKind::JournalEntry, id))>
                    <td>{fmt::date(&date)}</td><td>{number}</td><td colspan="4">{format!("{source} · {memo}")}</td>
                </tr>
                {lines}
            }
        })
        .collect_view();
    view! {
        <div class="statement">
            <div class="statement-head"><h3>"Journal"</h3><span class="muted">{format!("{count} entries · {} – {}", fmt::date(&from), fmt::date(&to))}</span></div>
            <div class="table-wrap">
                <table class="table report">
                    <thead><tr><th>"Date"</th><th>"Entry"</th><th>"Account"</th><th>"Text"</th><th class="num">"Debit"</th><th class="num">"Credit"</th></tr></thead>
                    <tbody>{body}</tbody>
                </table>
            </div>
        </div>
    }
}

/// The statement of account of a customer or vendor, to print or send.
#[component]
pub fn PartnerStatementView(from: String, to: String, customer: RwSignal<bool>, partner: RwSignal<Option<Id>>) -> impl IntoView {
    let st = use_app();
    let cur = st.currency();
    let partners = move || {
        st.db.with_untracked(|d| {
            if customer.get() {
                d.customers.iter().map(|c| (c.id, c.name.clone())).collect::<Vec<_>>()
            } else {
                d.vendors.iter().map(|v| (v.id, v.name.clone())).collect::<Vec<_>>()
            }
        })
    };
    let (f, t) = (from.clone(), to.clone());
    let statement = Memo::new(move |_| partner.get().map(|id| st.db.with(|d| d.partner_statement(customer.get(), id, &f, &t))));
    let body = move || {
        let Some(s) = statement.get() else {
            return view! { <p class="muted pad">"Choose a customer or vendor."</p> }.into_any();
        };
        let cur = cur.clone();
        let lines = s
            .lines
            .iter()
            .map(|l| {
                view! {
                    <tr>
                        <td>{fmt::date(&l.date)}</td><td>{l.document.clone()}</td><td>{l.text.clone()}</td><td>{fmt::date(&l.due)}</td>
                        <td class="num">{(l.charge != 0.0).then(|| fmt::money(l.charge, &cur))}</td>
                        <td class="num">{(l.payment != 0.0).then(|| fmt::money(l.payment, &cur))}</td>
                        <td class="num">{fmt::money(l.balance, &cur)}</td>
                    </tr>
                }
            })
            .collect_view();
        let open = s
            .open_items
            .iter()
            .map(|(doc, due, amount)| view! { <tr><td>{doc.clone()}</td><td>{fmt::date(due)}</td><td class="num">{fmt::money(*amount, &cur)}</td></tr> })
            .collect_view();
        view! {
            <div class="pad">
                <p><strong>{s.partner.clone()}</strong><br/><span class="muted">{s.address.clone()}</span></p>
            </div>
            <div class="table-wrap">
                <table class="table report">
                    <thead><tr><th>"Date"</th><th>"Document"</th><th>"Text"</th><th>"Due"</th><th class="num">{if s.customer { "Invoiced" } else { "Billed" }}</th><th class="num">"Paid"</th><th class="num">"Balance"</th></tr></thead>
                    <tbody>
                        <tr class="subtotal"><td colspan="6">"Opening balance"</td><td class="num">{fmt::money(s.opening, &cur)}</td></tr>
                        {lines}
                    </tbody>
                    <tfoot><tr class="result good"><td colspan="6">"Balance"</td><td class="num">{fmt::money(s.closing, &cur)}</td></tr></tfoot>
                </table>
            </div>
            <h4 class="pad">"Open items"</h4>
            <div class="table-wrap">
                <table class="table report">
                    <thead><tr><th>"Document"</th><th>"Due"</th><th class="num">"Open"</th></tr></thead>
                    <tbody>{open}</tbody>
                </table>
            </div>
        }
        .into_any()
    };
    view! {
        <div class="statement">
            <div class="statement-head"><h3>"Statement of account"</h3><span class="muted">{format!("{} – {}", fmt::date(&from), fmt::date(&to))}</span></div>
            <div class="inline-form no-print">
                <select aria-label="Customers or vendors" on:change=move |ev| { customer.set(event_target_value(&ev) == "customers"); partner.set(None); }>
                    <option value="customers" prop:selected=move || customer.get()>"Customers"</option>
                    <option value="vendors" prop:selected=move || !customer.get()>"Vendors"</option>
                </select>
                <select aria-label="Partner" on:change=move |ev| partner.set(event_target_value(&ev).parse::<Id>().ok())>
                    <option value="">"Choose …"</option>
                    {move || partners().into_iter().map(|(id, name)| view! { <option value=id.to_string() prop:selected=move || partner.get() == Some(id)>{name}</option> }).collect_view()}
                </select>
            </div>
            {body}
        </div>
    }
}

/// The cash flow statement (indirect method).
#[component]
pub fn CashFlowView(from: String, to: String) -> impl IntoView {
    let st = use_app();
    let cur = st.currency();
    let cf = st.db.with(|d| d.cash_flow(&from, &to));
    let section = |title: &'static str, rows: &[(String, f64)], total: f64, cur: &str| {
        let lines = rows.iter().map(|(label, v)| view! { <tr><td>{label.clone()}</td><td class="num">{fmt::money(*v, cur)}</td></tr> }).collect_view();
        view! {
            <tr class="subtotal"><td colspan="2"><strong>{title}</strong></td></tr>
            {lines}
            <tr class="subtotal"><td>{format!("Total {}", title.to_lowercase())}</td><td class="num">{fmt::money(total, cur)}</td></tr>
        }
    };
    view! {
        <div class="statement">
            <div class="statement-head"><h3>"Cash flow statement"</h3><span class="muted">{format!("{} – {} · indirect method", fmt::date(&cf.from), fmt::date(&cf.to))}</span></div>
            <div class="table-wrap">
                <table class="table report">
                    <tbody>
                        <tr><td>"Profit for the period"</td><td class="num">{fmt::money(cf.profit, &cur)}</td></tr>
                        {section("Operating activities", &cf.operating, cf.operating_total, &cur)}
                        {section("Investing activities", &cf.investing, cf.investing_total, &cur)}
                        {section("Financing activities", &cf.financing, cf.financing_total, &cur)}
                    </tbody>
                    <tfoot>
                        <tr><td>"Cash at the start"</td><td class="num">{fmt::money(cf.opening_cash, &cur)}</td></tr>
                        <tr class="result good"><td>"Change in cash"</td><td class="num">{fmt::money(cf.change, &cur)}</td></tr>
                        <tr><td>"Cash at the end"</td><td class="num">{fmt::money(cf.closing_cash, &cur)}</td></tr>
                    </tfoot>
                </table>
            </div>
        </div>
    }
}

/// Files for the tax adviser and for auditors.
#[component]
pub fn ExportsView(from: String, to: String) -> impl IntoView {
    let st = use_app();
    let (f1, t1) = (from.clone(), to.clone());
    let bookings = move |_| {
        let csv = st.db.with_untracked(|d| d.bookings_export(&f1, &t1));
        st.save_file(format!("bookings-{f1}-{t1}.csv"), csv, "text/csv");
    };
    let (f2, t2) = (from.clone(), to.clone());
    let data = move |_| {
        let files = st.db.with_untracked(|d| d.data_export(&f2, &t2));
        for file in files {
            let mime = if file.name.ends_with(".xml") { "application/xml" } else { "text/csv" };
            st.save_file(file.name, file.content, mime);
        }
    };
    view! {
        <div class="statement">
            <div class="statement-head"><h3>"Exports"</h3><span class="muted">{format!("{} – {}", fmt::date(&from), fmt::date(&to))}</span></div>
            <div class="pad">
                <p><strong>"Bookings for your tax adviser"</strong></p>
                <p class="muted small">"Every posting of the period as a CSV file in the bookings layout widely used by German tax advisers' accounting software: amount, debit or credit, account and contra account, tax code, document date and number, text and cost center. Customers and vendors get account numbers of their own (Company settings → Finance). Year-end closing entries are left out."</p>
                <button class="btn primary" on:click=bookings><Icon name="download"/><span>"Download the bookings export"</span></button>
            </div>
            <div class="pad">
                <p><strong>"Data export for tax auditors"</strong></p>
                <p class="muted small">"The journal, accounts, customers, vendors, invoices, bills and payments of the period as CSV files, with an index.xml that describes them (for a data access during a tax audit). Each file is downloaded on its own; keep them in one folder."</p>
                <button class="btn ghost" on:click=data><Icon name="download"/><span>"Download the data export"</span></button>
            </div>
        </div>
    }
}

/// The year-end: closing checklist, closing and reopening the year, the
/// sub-ledgers, the VAT returns filed and the recurring entries.
#[component]
pub fn YearEndView() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let year = RwSignal::new(st.db.with_untracked(|d| d.fiscal_year_of(&today)) - 1);
    let checklist = Memo::new(move |_| {
        let y = year.get();
        st.db.with(|d| d.closing_checklist(y))
    });
    let closed = move || {
        let y = year.get();
        st.db.with(|d| d.year_end(y).map(|e| e.end.clone()))
    };
    let span = move || {
        let y = year.get();
        st.db.with_untracked(|d| d.fiscal_year(y))
    };
    let is_admin = move || st.user.with(|u| u.as_ref().is_some_and(|u| u.role == Role::Admin));
    let per_module = st.db.with_untracked(|d| d.settings.finance.lock_per_module);
    let (ar, ap, vat) = st.db.with_untracked(|d| (d.settings.finance.ar_closed_until.clone(), d.settings.finance.ap_closed_until.clone(), d.settings.finance.vat_filed_until.clone()));
    let ar_until = RwSignal::new(ar);
    let ap_until = RwSignal::new(ap);
    let vat_until = RwSignal::new(vat);
    let run_until = RwSignal::new(today.clone());
    let reval_on = RwSignal::new(today.clone());
    // Only for a company with other currencies.
    let other_currencies = st.db.with_untracked(|d| !d.settings.currencies.currencies.is_empty());

    let finance = move |action: FinanceAction| st.run(Command::Finance { action }, |_| ());
    let items = move || {
        checklist
            .get()
            .into_iter()
            .map(|c| {
                let icon = if c.done { "check-circle" } else { "alert" };
                view! { <li class:muted=c.done><Icon name=icon/>" "<strong>{c.label}</strong>" · "<span class="small">{c.detail}</span></li> }
            })
            .collect_view()
    };
    view! {
        <div class="statement">
            <div class="statement-head"><h3>"Year-end"</h3><span class="muted">{move || { let (a, b) = span(); format!("Fiscal year {}: {} – {}", year.get(), fmt::date(&a), fmt::date(&b)) }}</span></div>
            <div class="inline-form no-print">
                <label class="field">
                    <span class="label">"Fiscal year (the year it ends in)"</span>
                    <input type="number" step="1" class="num" prop:value=move || year.get().to_string() on:input=move |ev| { if let Ok(y) = event_target_value(&ev).trim().parse::<i32>() { year.set(y); } }/>
                </label>
            </div>
            <div class="pad">
                <p><strong>"Closing checklist"</strong></p>
                <ul class="checklist">{items}</ul>
                <p class="muted small">{move || match closed() {
                    Some(end) => format!("This year is closed: its result was moved to retained earnings and the books are closed up to {end}."),
                    None => "Closing posts the year's profit or loss to retained earnings and closes the books up to the year's last day. The income and expense accounts start the next year at zero.".to_string(),
                }}</p>
                <div class="row-end">
                    {move || is_admin().then(|| view! {
                        <button class="btn ghost" disabled=move || st.busy.get() on:click=move |_| finance(FinanceAction::ReopenYear { year: year.get_untracked() })>
                            <Icon name="undo"/><span>"Reopen the year"</span>
                        </button>
                    })}
                    <button class="btn primary" disabled=move || st.busy.get() on:click=move |_| finance(FinanceAction::CloseYear { year: year.get_untracked() })>
                        <Icon name="lock"/><span>"Close the year"</span>
                    </button>
                </div>
            </div>
            {per_module.then(|| view! {
                <div class="pad">
                    <p><strong>"Receivables and payables"</strong></p>
                    <p class="muted small">"Close customers (invoices and their payments) and vendors (bills and their payments) up to dates of their own, before the whole books are closed."</p>
                    <div class="inline-form">
                        <input type="date" aria-label="Receivables closed up to" prop:value=move || ar_until.get() on:input=move |ev| ar_until.set(event_target_value(&ev))/>
                        <input type="date" aria-label="Payables closed up to" prop:value=move || ap_until.get() on:input=move |ev| ap_until.set(event_target_value(&ev))/>
                        <button class="btn ghost" disabled=move || st.busy.get() on:click=move |_| finance(FinanceAction::CloseSubledgers { ar_until: ar_until.get_untracked(), ap_until: ap_until.get_untracked() })>
                            <Icon name="lock"/><span>"Close receivables and payables"</span>
                        </button>
                    </div>
                </div>
            })}
            <div class="pad">
                <p><strong>"VAT returns"</strong></p>
                <div class="inline-form">
                    <input type="date" aria-label="VAT returns filed up to" prop:value=move || vat_until.get() on:input=move |ev| vat_until.set(event_target_value(&ev))/>
                    <button class="btn ghost" disabled=move || st.busy.get() on:click=move |_| finance(FinanceAction::MarkVatFiled { until: vat_until.get_untracked() })>
                        <Icon name="check"/><span>"VAT returns filed up to this date"</span>
                    </button>
                </div>
            </div>
            <div class="pad">
                <p><strong>"Recurring entries and deferred revenue"</strong></p>
                <p class="muted small">"Posts the recurring journal entries (Company settings → Finance) due up to the date and releases deferred revenue of the months up to it. The daily job does the same each day when it is on (Automation)."</p>
                <div class="inline-form">
                    <input type="date" aria-label="Post up to" prop:value=move || run_until.get() on:input=move |ev| run_until.set(event_target_value(&ev))/>
                    <button class="btn ghost" disabled=move || st.busy.get() on:click=move |_| finance(FinanceAction::RunRecurring { date: run_until.get_untracked() })>
                        <Icon name="play"/><span>"Post what is due"</span>
                    </button>
                </div>
            </div>
            {other_currencies.then(|| view! {
                <div class="pad">
                    <p><strong>"Open items in other currencies"</strong></p>
                    <p class="muted small">"Values the open invoices and bills in other currencies at the exchange rate of the date (usually the last day of the year or month) and books the difference as unrealized exchange gains and losses. The entry is reversed on the next day, so payments still book the difference to the rate of the document."</p>
                    <div class="inline-form">
                        <input type="date" aria-label="Revalue on" prop:value=move || reval_on.get() on:input=move |ev| reval_on.set(event_target_value(&ev))/>
                        <button class="btn ghost" disabled=move || st.busy.get() on:click=move |_| finance(FinanceAction::RevalueOpenItems { date: reval_on.get_untracked() })>
                            <Icon name="refresh"/><span>"Revalue open items"</span>
                        </button>
                    </div>
                </div>
            })}
        </div>
    }
}
