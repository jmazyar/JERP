//! The bank page's finance tools: statement import (CSV, CAMT.053, MT940),
//! settling a statement line against several invoices and bills, the
//! payment run (SEPA credit transfer), direct debits and the dunning run.

use jerp_core::{BankStatus, BankTransaction, Command, CsvProfile, FinanceAction, Id, ItemRest, LineRest, SettleItem, StatementFormat};
use leptos::prelude::*;

use crate::api;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, AppState};

/// The active bank, cash and card accounts: (code, label).
fn bank_choices(st: AppState) -> Vec<(String, String)> {
    st.db.with_untracked(|d| d.settings.finance.bank_accounts.iter().filter(|b| b.active).map(|b| (b.code.clone(), b.label())).collect())
}

/// A select of the bank accounts, starting on the default one.
fn bank_select(st: AppState, chosen: RwSignal<String>) -> impl IntoView {
    let list = bank_choices(st);
    if chosen.get_untracked().is_empty() {
        let default = st.db.with_untracked(|d| d.settings.finance.bank_accounts.iter().find(|b| b.default && b.active).map(|b| b.code.clone()));
        chosen.set(default.or_else(|| list.first().map(|(c, _)| c.clone())).unwrap_or_default());
    }
    let options = list
        .into_iter()
        .map(|(code, label)| {
            let selected = code == chosen.get_untracked();
            view! { <option value=code prop:selected=selected>{label}</option> }
        })
        .collect_view();
    view! {
        <label class="field">
            <span class="label">"Bank account"</span>
            <select on:change=move |ev| chosen.set(event_target_value(&ev))>{options}</select>
        </label>
    }
}

/// A date field.
fn date_field(label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! {
        <label class="field">
            <span class="label">{label}</span>
            <input type="date" prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))/>
        </label>
    }
}

/// Tick or untick `id` in a list.
fn flip(list: RwSignal<Vec<Id>>, id: Id, on: bool) {
    list.update(|l| {
        l.retain(|x| *x != id);
        if on {
            l.push(id);
        }
    });
}

// ───────────────────────────── statement import ─────────────────────────────

/// Import a statement file of one bank account.
#[component]
pub fn StatementImport(show: RwSignal<bool>) -> impl IntoView {
    let st = use_app();
    let content = RwSignal::new(String::new());
    let bank = RwSignal::new(String::new());
    let format = RwSignal::new(StatementFormat::Csv);
    let profile = RwSignal::new(String::new());
    let profiles: Vec<CsvProfile> = st.db.with_untracked(|d| d.settings.finance.csv_profiles.clone());
    let profile_options = profiles.iter().map(|p| view! { <option value=p.name.clone()>{p.name.clone()}</option> }).collect_view();

    let pick = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
        let name = file.name().to_lowercase();
        if name.ends_with(".xml") {
            format.set(StatementFormat::Camt053);
        } else if name.ends_with(".sta") || name.ends_with(".mt940") || name.ends_with(".940") {
            format.set(StatementFormat::Mt940);
        }
        input.set_value("");
        leptos::task::spawn_local(async move {
            match api::read_file(file).await {
                Ok(text) => content.set(text),
                Err(e) => st.toast(false, e),
            }
        });
    };
    let import = move |_| {
        let text = content.get_untracked();
        if text.trim().is_empty() {
            st.toast(false, "Choose a statement file or paste its lines first");
            return;
        }
        let name = profile.get_untracked();
        let chosen = profiles.iter().find(|p| p.name == name).cloned();
        let action = FinanceAction::ImportStatement { bank_account: bank.get_untracked(), format: format.get_untracked(), content: text, profile: chosen };
        st.run(Command::Finance { action }, move |_| {
            content.set(String::new());
            show.set(false);
        });
    };
    let formats = [(StatementFormat::Csv, "CSV"), (StatementFormat::Camt053, "CAMT.053 (ISO 20022 XML)"), (StatementFormat::Mt940, "MT940")]
        .map(|(f, label)| view! { <option value=f.as_str() prop:selected=move || format.get() == f>{label}</option> })
        .collect_view();

    view! {
        <div class="card import-box">
            <div class="card-head"><h3>"Import a bank statement"</h3></div>
            <p class="muted small">
                "CAMT.053 and MT940 files are read as the bank sends them; their account must be the bank account chosen. CSV files are read with a profile (Company settings → Finance) or, without one, as "
                <strong>"date, description, amount, reference"</strong>
                ". Lines imported before are skipped. Lines that a rule names, and with the setting on lines that pay one open invoice or bill exactly, are booked at once."
            </p>
            <div class="form-grid">
                {bank_select(st, bank)}
                <label class="field">
                    <span class="label">"Format"</span>
                    <select on:change=move |ev| { if let Some(f) = StatementFormat::parse(&event_target_value(&ev)) { format.set(f); } }>{formats}</select>
                </label>
                <label class="field">
                    <span class="label">"CSV profile"</span>
                    <select on:change=move |ev| profile.set(event_target_value(&ev))>
                        <option value="">"The bank account's (or the simple layout)"</option>
                        {profile_options}
                    </select>
                </label>
            </div>
            <label class="btn ghost file-btn">
                <Icon name="file"/><span>"Choose statement file"</span>
                <input type="file" accept=".csv,.txt,.xml,.sta,.940,text/csv,application/xml" on:change=pick/>
            </label>
            <textarea class="mono" rows="7"
                placeholder="2026-12-01;Transfer from Northwind Offices AG;2380.00;INV-00012\n2026-12-02;Account fee;-18.40;FEE"
                prop:value=move || content.get()
                on:input=move |ev| content.set(event_target_value(&ev))></textarea>
            <div class="row-end">
                <button class="btn ghost" on:click=move |_| show.set(false)>"Cancel"</button>
                <button class="btn primary" on:click=import disabled=move || st.busy.get()><Icon name="upload"/><span>"Import"</span></button>
            </div>
        </div>
    }
}

// ───────────────────────────── settling a line ─────────────────────────────

/// What becomes of an item's rest, by name.
fn item_rest(s: &str) -> ItemRest {
    match s {
        "Discount" => ItemRest::Discount,
        "WriteOff" => ItemRest::WriteOff,
        _ => ItemRest::Open,
    }
}

/// What becomes of the line's rest, by name.
fn line_rest(s: &str) -> LineRest {
    match s {
        "Fees" => LineRest::Fees,
        "Account" => LineRest::Account,
        "Unapplied" => LineRest::Unapplied,
        "Suspense" => LineRest::Suspense,
        _ => LineRest::None,
    }
}

/// One open item ticked for a line: its document, amount and rest.
#[derive(Clone, PartialEq)]
struct Ticked {
    key: String,
    invoice_id: Option<Id>,
    bill_id: Option<Id>,
    amount: f64,
    rest: ItemRest,
}

/// Settle an open statement line: the invoices and bills it pays, and what
/// becomes of the rest.
#[component]
pub fn SettleLine(show: RwSignal<bool>) -> impl IntoView {
    let st = use_app();
    let line = RwSignal::new(None::<Id>);
    let ticked = RwSignal::new(Vec::<Ticked>::new());
    let rest = RwSignal::new(String::from("None"));
    let account = RwSignal::new(String::new());
    let tax_code = RwSignal::new(String::new());
    let customer = RwSignal::new(None::<Id>);

    let lines = Memo::new(move |_| {
        st.db.with(|d| {
            d.bank_transactions
                .iter()
                .filter(|t| t.status == BankStatus::Unmatched)
                .map(|t| {
                    // Of an account in another currency: with its currency.
                    let amount = match d.bank_currency(&t.bank_account) {
                        c if c.is_empty() => fmt::num(t.amount),
                        c => format!("{} {c}", fmt::num(t.amount)),
                    };
                    (t.id, format!("{} · {amount} · {}", t.date, if t.counterparty.is_empty() { &t.description } else { &t.counterparty }))
                })
                .collect::<Vec<_>>()
        })
    });
    let suggestions = Memo::new(move |_| match line.get() {
        Some(id) => st.db.with(|d| d.open_item_suggestions(id)),
        None => Vec::new(),
    });
    let customers: Vec<(Id, String)> = st.db.with_untracked(|d| d.customers.iter().map(|c| (c.id, c.name.clone())).collect());

    let settle = move |_| {
        let Some(id) = line.get_untracked() else {
            st.toast(false, "Choose a statement line first");
            return;
        };
        let items = ticked
            .get_untracked()
            .into_iter()
            .map(|t| SettleItem { invoice_id: t.invoice_id, bill_id: t.bill_id, amount: t.amount, rest: t.rest })
            .collect();
        let action = FinanceAction::SettleBankLine {
            id,
            items,
            rest: line_rest(&rest.get_untracked()),
            account: account.get_untracked().trim().to_string(),
            tax_code: tax_code.get_untracked().trim().to_string(),
            customer_id: customer.get_untracked(),
        };
        st.run(Command::Finance { action }, move |_| {
            ticked.set(Vec::new());
            line.set(None);
        });
    };

    let rows = move || {
        let list = suggestions.get();
        if line.get().is_none() {
            return view! { <p class="muted small pad">"Choose an open statement line."</p> }.into_any();
        }
        if list.is_empty() {
            return view! { <p class="muted small pad">"No open invoice or bill fits this line. Book its amount as fees, to an account, as customer credit or to suspense below."</p> }.into_any();
        }
        // A line of an account in another currency is in that currency, as are the documents it pays.
        let line_currency = line.get_untracked().map(|id| st.db.with_untracked(|d| d.get::<BankTransaction>(id).map(|t| d.bank_currency(&t.bank_account)).unwrap_or_default())).unwrap_or_default();
        list.into_iter()
            .map(|s| {
                let key = format!("{:?}-{:?}", s.invoice_id, s.bill_id);
                let k1 = key.clone();
                let k2 = key.clone();
                let k3 = key.clone();
                let is_on = move || ticked.with(|t| t.iter().any(|x| x.key == k1));
                // A document in another currency, from an account in the
                // company's: settled in full by what the bank booked, the
                // amount in the company's currency. From an account in the
                // document's currency: as one in the company's, in that currency.
                let same_currency = s.currency.is_empty() || s.currency.eq_ignore_ascii_case(&line_currency);
                let default_amount = if same_currency { ((s.open - s.discount) * 100.0).round() / 100.0 } else { s.open_company };
                let open_text = if s.currency.is_empty() {
                    fmt::num(s.open)
                } else if same_currency {
                    format!("{} {}", fmt::num(s.open), s.currency)
                } else {
                    format!("{} {} (≈ {} {} today)", fmt::num(s.open), s.currency, fmt::num(s.open_company), st.currency())
                };
                let (invoice_id, bill_id) = (s.invoice_id, s.bill_id);
                view! {
                    <tr>
                        <td>
                            <input type="checkbox" aria-label=format!("Settle {}", s.number) prop:checked=is_on on:change=move |ev| {
                                let on = event_target_checked(&ev);
                                let key = key.clone();
                                ticked.update(|t| {
                                    t.retain(|x| x.key != key);
                                    if on {
                                        let rest = if s.discount > 0.0 { ItemRest::Discount } else { ItemRest::Open };
                                        t.push(Ticked { key, invoice_id, bill_id, amount: default_amount, rest });
                                    }
                                });
                            }/>
                        </td>
                        <td>{s.number.clone()}</td>
                        <td>{s.partner.clone()}</td>
                        <td>{s.due_date.clone()}</td>
                        <td class="num">{open_text}</td>
                        <td class="num">{fmt::num(s.discount)}</td>
                        <td>
                            <input type="number" step="0.01" class="num" aria-label=format!("Amount for {}", s.number) prop:value=default_amount.to_string() on:input=move |ev| {
                                let v = event_target_value(&ev).trim().replace(',', ".").parse::<f64>().unwrap_or(0.0);
                                ticked.update(|t| { if let Some(x) = t.iter_mut().find(|x| x.key == k2) { x.amount = v; } });
                            }/>
                        </td>
                        <td>
                            <select aria-label=format!("Rest of {}", s.number) on:change=move |ev| {
                                let r = item_rest(&event_target_value(&ev));
                                ticked.update(|t| { if let Some(x) = t.iter_mut().find(|x| x.key == k3) { x.rest = r; } });
                            }>
                                <option value="Open" prop:selected={s.discount <= 0.0}>"Stays open"</option>
                                <option value="Discount" prop:selected={s.discount > 0.0}>"Discount"</option>
                                <option value="WriteOff">"Write off"</option>
                            </select>
                        </td>
                        <td class="muted small">{s.reason.clone()}</td>
                    </tr>
                }
            })
            .collect_view()
            .into_any()
    };
    let customer_options = customers.into_iter().map(|(id, name)| view! { <option value=id.to_string()>{name}</option> }).collect_view();

    view! {
        <div class="card import-box">
            <div class="card-head"><h3>"Settle a statement line"</h3></div>
            <p class="muted small">"Tick the invoices and bills the line pays. A rest of a document may stay open, be a discount (VAT corrected) or be written off. What the documents do not explain goes to bank fees, an account, the customer's credit (money without an invoice) or the suspense account."</p>
            <div class="form-grid">
                <label class="field wide">
                    <span class="label">"Statement line"</span>
                    <select on:change=move |ev| { line.set(event_target_value(&ev).parse::<Id>().ok()); ticked.set(Vec::new()); }>
                        <option value="">"Choose …"</option>
                        {move || lines.get().into_iter().map(|(id, label)| view! { <option value=id.to_string() prop:selected=move || line.get() == Some(id)>{label}</option> }).collect_view()}
                    </select>
                </label>
            </div>
            <div class="table-wrap">
                <table class="table lines-table">
                    <thead><tr><th></th><th>"Document"</th><th>"Partner"</th><th>"Due"</th><th class="num">"Open"</th><th class="num">"Discount"</th><th>"Amount"</th><th>"Rest"</th><th>"Why"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
            <div class="form-grid">
                <label class="field">
                    <span class="label">"What is left of the line"</span>
                    <select on:change=move |ev| rest.set(event_target_value(&ev))>
                        <option value="None">"Nothing may be left"</option>
                        <option value="Fees">"Bank fees"</option>
                        <option value="Account">"An account"</option>
                        <option value="Unapplied">"Customer credit (no invoice yet)"</option>
                        <option value="Suspense">"Suspense account"</option>
                    </select>
                </label>
                <label class="field">
                    <span class="label">"Account (fees or account)"</span>
                    <input type="text" prop:value=move || account.get() on:input=move |ev| account.set(event_target_value(&ev))/>
                </label>
                <label class="field">
                    <span class="label">"Tax code"</span>
                    <input type="text" prop:value=move || tax_code.get() on:input=move |ev| tax_code.set(event_target_value(&ev))/>
                </label>
                <label class="field">
                    <span class="label">"Customer (customer credit)"</span>
                    <select on:change=move |ev| customer.set(event_target_value(&ev).parse::<Id>().ok())>
                        <option value="">"—"</option>
                        {customer_options}
                    </select>
                </label>
            </div>
            <div class="row-end">
                <button class="btn ghost" on:click=move |_| show.set(false)>"Close"</button>
                <button class="btn primary" on:click=settle disabled=move || st.busy.get() || line.get().is_none()><Icon name="check"/><span>"Settle"</span></button>
            </div>
        </div>
    }
}

// ───────────────────────────── payment run ─────────────────────────────

/// Pay the bills due by a date with a SEPA credit transfer file.
#[component]
pub fn PaymentRun(show: RwSignal<bool>) -> impl IntoView {
    let st = use_app();
    let pay_date = RwSignal::new(api::today());
    let until = RwSignal::new(api::today());
    let bank = RwSignal::new(String::new());
    let chosen = RwSignal::new(Vec::<Id>::new());
    let proposal = Memo::new(move |_| {
        let (p, u) = (pay_date.get(), until.get());
        st.db.with(|d| d.payment_proposal(&p, &u))
    });
    let make = move |_| {
        let ids = chosen.get_untracked();
        if ids.is_empty() {
            st.toast(false, "Tick the bills to pay first");
            return;
        }
        let (date, account) = (pay_date.get_untracked(), bank.get_untracked());
        match st.db.with_untracked(|d| d.sepa_vendor_payments(&ids, &date, &account, &api::now())) {
            Ok(xml) => {
                st.save_file(format!("payments-{date}.xml"), xml, "application/xml");
                let action = FinanceAction::RecordPaymentRun { bill_ids: ids, date, bank_account: account };
                st.run(Command::Finance { action }, move |_| chosen.set(Vec::new()));
            }
            Err(e) => st.toast(false, e),
        }
    };
    let rows = move || {
        let list = proposal.get();
        if list.is_empty() {
            return view! { <tr><td colspan="8" class="muted">"No bill is due by then."</td></tr> }.into_any();
        }
        list.into_iter()
            .map(|p| {
                let id = p.bill_id;
                let ok = p.problem.is_empty();
                view! {
                    <tr>
                        <td><input type="checkbox" disabled=!ok aria-label=format!("Pay {}", p.number) prop:checked=move || chosen.with(|c| c.contains(&id)) on:change=move |ev| flip(chosen, id, event_target_checked(&ev))/></td>
                        <td>{p.number.clone()}</td>
                        <td>{p.vendor.clone()}</td>
                        <td>{p.due_date.clone()}</td>
                        <td>{p.discount_until.clone()}</td>
                        <td class="num">{fmt::num(p.open)}</td>
                        <td class="num">{fmt::num(p.pay)}</td>
                        <td class="muted small">{p.problem.clone()}</td>
                    </tr>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="card import-box">
            <div class="card-head"><h3>"Payment run"</h3></div>
            <p class="muted small">"Bills due (or with a discount ending) by the date, less their early-payment discount where it is still open. The file is a SEPA credit transfer (pain.001) for your online banking; vendors need an IBAN. Whether the bills are paid at once or when the statement shows the money is a setting (Company settings → Finance)."</p>
            <div class="form-grid">
                {date_field("Pay on", pay_date)}
                {date_field("Bills due by", until)}
                {bank_select(st, bank)}
            </div>
            <div class="table-wrap">
                <table class="table lines-table">
                    <thead><tr><th></th><th>"Bill"</th><th>"Vendor"</th><th>"Due"</th><th>"Discount until"</th><th class="num">"Open"</th><th class="num">"Pay"</th><th></th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
            <div class="row-end">
                <button class="btn ghost" on:click=move |_| show.set(false)>"Close"</button>
                <button class="btn primary" on:click=make disabled=move || st.busy.get()><Icon name="download"/><span>"Make the payment file"</span></button>
            </div>
        </div>
    }
}

// ───────────────────────────── direct debits ─────────────────────────────

/// Collect invoices under the customers' SEPA mandates.
#[component]
pub fn DirectDebits(show: RwSignal<bool>) -> impl IntoView {
    let st = use_app();
    let collect = RwSignal::new(api::today());
    let until = RwSignal::new(api::today());
    let bank = RwSignal::new(String::new());
    let chosen = RwSignal::new(Vec::<Id>::new());
    let proposal = Memo::new(move |_| {
        let u = until.get();
        st.db.with(|d| d.direct_debit_proposal(&u))
    });
    let make = move |_| {
        let ids = chosen.get_untracked();
        if ids.is_empty() {
            st.toast(false, "Tick the invoices to collect first");
            return;
        }
        let (date, account) = (collect.get_untracked(), bank.get_untracked());
        match st.db.with_untracked(|d| d.sepa_direct_debits(&ids, &date, &account, &api::now())) {
            Ok(xml) => {
                st.save_file(format!("direct-debits-{date}.xml"), xml, "application/xml");
                let action = FinanceAction::RecordDirectDebits { invoice_ids: ids, date, bank_account: account };
                st.run(Command::Finance { action }, move |_| chosen.set(Vec::new()));
            }
            Err(e) => st.toast(false, e),
        }
    };
    let rows = move || {
        let list = proposal.get();
        if list.is_empty() {
            return view! { <tr><td colspan="7" class="muted">"No invoice of a customer with an active mandate is due by then."</td></tr> }.into_any();
        }
        list.into_iter()
            .map(|p| {
                let id = p.invoice_id;
                let ok = p.problem.is_empty();
                view! {
                    <tr>
                        <td><input type="checkbox" disabled=!ok aria-label=format!("Collect {}", p.number) prop:checked=move || chosen.with(|c| c.contains(&id)) on:change=move |ev| flip(chosen, id, event_target_checked(&ev))/></td>
                        <td>{p.number.clone()}</td>
                        <td>{p.customer.clone()}</td>
                        <td>{p.due_date.clone()}</td>
                        <td class="num">{fmt::num(p.open)}</td>
                        <td>{format!("{} · {} · {}", p.mandate, p.scheme.as_str(), p.sequence.as_str())}</td>
                        <td class="muted small">{p.problem.clone()}</td>
                    </tr>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="card import-box">
            <div class="card-head"><h3>"Direct debits"</h3></div>
            <p class="muted small">"Invoices of customers with an active SEPA mandate (on the customer). The file is a SEPA direct debit (pain.008) for your online banking and needs the company's creditor identifier (Company settings → Finance)."</p>
            <div class="form-grid">
                {date_field("Collect on", collect)}
                {date_field("Invoices due by", until)}
                {bank_select(st, bank)}
            </div>
            <div class="table-wrap">
                <table class="table lines-table">
                    <thead><tr><th></th><th>"Invoice"</th><th>"Customer"</th><th>"Due"</th><th class="num">"Open"</th><th>"Mandate"</th><th></th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
            <div class="row-end">
                <button class="btn ghost" on:click=move |_| show.set(false)>"Close"</button>
                <button class="btn primary" on:click=make disabled=move || st.busy.get()><Icon name="download"/><span>"Make the direct debit file"</span></button>
            </div>
        </div>
    }
}

// ───────────────────────────── dunning ─────────────────────────────

/// Send the next reminder for overdue invoices.
#[component]
pub fn DunningRun(show: RwSignal<bool>) -> impl IntoView {
    let st = use_app();
    let chosen = RwSignal::new(Vec::<Id>::new());
    let today = api::today();
    let proposal = Memo::new(move |_| st.db.with(|d| d.dunning_proposal(&today)));
    let send = move |_| {
        let ids = chosen.get_untracked();
        if ids.is_empty() {
            st.toast(false, "Tick the invoices to remind first");
            return;
        }
        st.run(Command::Finance { action: FinanceAction::RunDunning { invoice_ids: ids } }, move |_| chosen.set(Vec::new()));
    };
    let rows = move || {
        let list = proposal.get();
        if list.is_empty() {
            return view! { <tr><td colspan="9" class="muted">"No invoice is due for a reminder."</td></tr> }.into_any();
        }
        list.into_iter()
            .map(|r| {
                let id = r.invoice_id;
                view! {
                    <tr>
                        <td><input type="checkbox" aria-label=format!("Remind {}", r.number) prop:checked=move || chosen.with(|c| c.contains(&id)) on:change=move |ev| flip(chosen, id, event_target_checked(&ev))/></td>
                        <td>{r.number.clone()}</td>
                        <td>{r.customer.clone()}</td>
                        <td>{r.due_date.clone()}</td>
                        <td class="num">{r.days_overdue}</td>
                        <td class="num">{if r.currency.is_empty() { fmt::num(r.open) } else { format!("{} {}", fmt::num(r.open), r.currency) }}</td>
                        <td>{format!("{} · {}", r.level, r.title)}</td>
                        <td class="num">{fmt::num(r.fee)}</td>
                        <td class="num">{fmt::num(r.interest)}</td>
                    </tr>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="card import-box">
            <div class="card-head"><h3>"Dunning run"</h3></div>
            <p class="muted small">"Overdue invoices and the reminder each gets next, by the dunning levels (Company settings → Finance). Sending raises each invoice's reminder level; print or email the letter from the invoice."</p>
            <div class="table-wrap">
                <table class="table lines-table">
                    <thead><tr><th></th><th>"Invoice"</th><th>"Customer"</th><th>"Due"</th><th class="num">"Days overdue"</th><th class="num">"Open"</th><th>"Reminder"</th><th class="num">"Fee"</th><th class="num">"Interest"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
            <div class="row-end">
                <button class="btn ghost" on:click=move |_| show.set(false)>"Close"</button>
                <button class="btn primary" on:click=send disabled=move || st.busy.get()><Icon name="send"/><span>"Send the reminders"</span></button>
            </div>
        </div>
    }
}
