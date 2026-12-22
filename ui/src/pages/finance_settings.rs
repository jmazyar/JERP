//! Company settings: finance (bank accounts, payment terms, dunning, statement
//! import, fiscal year, account roles, fixed asset classes, recurring entries
//! and the bookings export for the tax adviser).

use std::sync::Arc;

use jerp_core::{
    default_dunning_levels, AssetClass, BankAccount, BankAccountKind, BillingCycle, ChartTemplate, CsvProfile, DunningLevel, MatchRule, PaymentTerm, RecurringEntry,
    PlannedCash, PlannedRepeat, RecurringLine, RoleAccount, Settings, VatFilingPeriod, ROLES,
};
use leptos::prelude::*;

use crate::icons::Icon;

/// A column of a settings table: its label, how its value is read and how it is changed.
pub(super) enum Col<T> {
    Text(&'static str, fn(&T) -> String, fn(&mut T, String)),
    Num(&'static str, fn(&T) -> f64, fn(&mut T, f64)),
    Int(&'static str, fn(&T) -> u32, fn(&mut T, u32)),
    Check(&'static str, fn(&T) -> bool, fn(&mut T, bool)),
    Pick(&'static str, &'static [&'static str], fn(&T) -> &'static str, fn(&mut T, &str)),
}

impl<T> Clone for Col<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Col<T> {}

impl<T> Col<T> {
    fn label(&self) -> &'static str {
        match self {
            Col::Text(l, ..) | Col::Num(l, ..) | Col::Int(l, ..) | Col::Check(l, ..) | Col::Pick(l, ..) => l,
        }
    }
}

/// A number typed with a decimal comma or point.
fn number(s: &str) -> f64 {
    s.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0)
}

/// One cell of row `i` of a settings table.
fn cell<T: 'static>(settings: RwSignal<Settings>, put: fn(&mut Settings) -> &mut Vec<T>, i: usize, item: &T, col: Col<T>) -> AnyView {
    let change = move |f: &dyn Fn(&mut T)| {
        settings.update(|s| {
            if let Some(x) = put(s).get_mut(i) {
                f(x);
            }
        })
    };
    let aria = format!("{}, row {}", col.label(), i + 1);
    match col {
        Col::Text(_, get, set) => view! {
            <td><input type="text" aria-label=aria prop:value=get(item) on:input=move |ev| { let v = event_target_value(&ev); change(&|x| set(x, v.clone())); }/></td>
        }
        .into_any(),
        Col::Num(_, get, set) => view! {
            <td><input type="number" step="0.01" class="num" aria-label=aria prop:value=get(item).to_string() on:input=move |ev| { let v = number(&event_target_value(&ev)); change(&|x| set(x, v)); }/></td>
        }
        .into_any(),
        Col::Int(_, get, set) => view! {
            <td><input type="number" step="1" min="0" class="num" aria-label=aria prop:value=get(item).to_string() on:input=move |ev| { let v = event_target_value(&ev).trim().parse::<u32>().unwrap_or(0); change(&|x| set(x, v)); }/></td>
        }
        .into_any(),
        Col::Check(_, get, set) => view! {
            <td><input type="checkbox" aria-label=aria prop:checked=get(item) on:change=move |ev| { let v = event_target_checked(&ev); change(&|x| set(x, v)); }/></td>
        }
        .into_any(),
        Col::Pick(_, options, get, set) => {
            let now = get(item);
            let options = options.iter().map(|o| view! { <option value=*o prop:selected={*o == now}>{*o}</option> }).collect_view();
            view! {
                <td><select aria-label=aria on:change=move |ev| { let v = event_target_value(&ev); change(&|x| set(x, &v)); }>{options}</select></td>
            }
            .into_any()
        }
    }
}

/// An extra button under a table: its label and what it does.
pub(super) type Extra = (&'static str, fn(&mut Settings));

/// A table of settings rows that can be added and removed.
#[allow(clippy::too_many_arguments)]
pub(super) fn table<T: Clone + 'static>(
    settings: RwSignal<Settings>,
    title: &'static str,
    hint: &'static str,
    get: fn(&Settings) -> &Vec<T>,
    put: fn(&mut Settings) -> &mut Vec<T>,
    cols: Vec<Col<T>>,
    new: fn(&Settings) -> T,
    extra: Option<Extra>,
) -> impl IntoView {
    // Draws the rows again when their number changes, not while typing.
    let drawn = RwSignal::new(0u32);
    let cols = Arc::new(cols);
    let head = cols.iter().map(|c| view! { <th>{c.label()}</th> }).collect_view();
    let rows = {
        let cols = cols.clone();
        move || {
            drawn.track();
            let items: Vec<T> = settings.with_untracked(|s| get(s).clone());
            items
                .into_iter()
                .enumerate()
                .map(|(i, item)| {
                    let cells = cols.iter().map(|c| cell(settings, put, i, &item, *c)).collect_view();
                    view! {
                        <tr>
                            {cells}
                            <td class="row-actions">
                                <button class="icon-btn sm" title="Remove" aria-label=format!("Remove row {}", i + 1) on:click=move |_| {
                                    settings.update(|s| {
                                        let list = put(s);
                                        if i < list.len() {
                                            list.remove(i);
                                        }
                                    });
                                    drawn.update(|n| *n += 1);
                                }><Icon name="trash"/></button>
                            </td>
                        </tr>
                    }
                })
                .collect_view()
        }
    };
    let add = move |_| {
        settings.update(|s| {
            let row = new(s);
            put(s).push(row);
        });
        drawn.update(|n| *n += 1);
    };
    let extra = extra.map(|(label, f)| {
        view! {
            <button class="btn ghost sm" on:click=move |_| { settings.update(f); drawn.update(|n| *n += 1); }>
                <Icon name="refresh"/><span>{label}</span>
            </button>
        }
    });
    view! {
        <div class="card-head">
            <h3>{title}</h3>
            <div class="row-end">
                {extra}
                <button class="btn ghost sm" on:click=add><Icon name="plus"/><span>"Add"</span></button>
            </div>
        </div>
        <p class="muted small pad">{hint}</p>
        <div class="table-wrap">
            <table class="table lines-table">
                <thead><tr>{head}<th></th></tr></thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

/// A setting that is on or off (also used by the other settings cards).
pub(super) fn toggle(settings: RwSignal<Settings>, label: &'static str, hint: &'static str, get: fn(&Settings) -> bool, put: fn(&mut Settings, bool)) -> impl IntoView {
    let initial = settings.with_untracked(get);
    view! {
        <label class="setting-row">
            <span class="setting-text"><strong>{label}</strong><span class="muted small">{hint}</span></span>
            <span class="switch">
                <input type="checkbox" aria-label=label prop:checked=initial on:change=move |ev| { let v = event_target_checked(&ev); settings.update(|x| put(x, v)); }/>
                <span class="slider"></span>
            </span>
        </label>
    }
}

/// A text setting.
fn text(settings: RwSignal<Settings>, label: &'static str, get: fn(&Settings) -> String, put: fn(&mut Settings, String)) -> impl IntoView {
    let initial = settings.with_untracked(get);
    view! {
        <label class="field">
            <span class="label">{label}</span>
            <input type="text" prop:value=initial on:input=move |ev| { let v = event_target_value(&ev); settings.update(|x| put(x, v)); }/>
        </label>
    }
}

/// A number setting.
fn amount(settings: RwSignal<Settings>, label: &'static str, get: fn(&Settings) -> f64, put: fn(&mut Settings, f64)) -> impl IntoView {
    let initial = settings.with_untracked(get).to_string();
    view! {
        <label class="field">
            <span class="label">{label}</span>
            <input type="number" step="0.01" class="num" prop:value=initial on:input=move |ev| { let v = number(&event_target_value(&ev)); settings.update(|x| put(x, v)); }/>
        </label>
    }
}

/// A whole-number setting.
fn whole(settings: RwSignal<Settings>, label: &'static str, get: fn(&Settings) -> u32, put: fn(&mut Settings, u32)) -> impl IntoView {
    let initial = settings.with_untracked(get).to_string();
    view! {
        <label class="field">
            <span class="label">{label}</span>
            <input type="number" step="1" min="0" class="num" prop:value=initial on:input=move |ev| {
                let v = event_target_value(&ev).trim().parse::<u32>().unwrap_or(0);
                settings.update(|x| put(x, v));
            }/>
        </label>
    }
}

macro_rules! lists {
    ($($get:ident, $put:ident, $field:ident, $t:ty;)*) => {
        $(
            fn $get(s: &Settings) -> &Vec<$t> {
                &s.finance.$field
            }
            fn $put(s: &mut Settings) -> &mut Vec<$t> {
                &mut s.finance.$field
            }
        )*
    };
}

lists! {
    banks, banks_mut, bank_accounts, BankAccount;
    terms, terms_mut, payment_terms, PaymentTerm;
    levels, levels_mut, dunning_levels, DunningLevel;
    rules, rules_mut, match_rules, MatchRule;
    profiles, profiles_mut, csv_profiles, CsvProfile;
    classes, classes_mut, asset_classes, AssetClass;
    recurring, recurring_mut, recurring, RecurringEntry;
}

/// The planned items of the cash forecast.
fn planned(s: &Settings) -> &Vec<PlannedCash> {
    &s.finance.cash_forecast.planned
}

fn planned_mut(s: &mut Settings) -> &mut Vec<PlannedCash> {
    &mut s.finance.cash_forecast.planned
}

/// The standard dunning levels, to change from there.
fn standard_levels(s: &mut Settings) {
    s.finance.dunning_levels = default_dunning_levels();
}

/// The lines of a recurring entry as text: `account debit credit text; …`.
fn lines_text(e: &RecurringEntry) -> String {
    e.lines
        .iter()
        .map(|l| format!("{} {} {} {}", l.account, l.debit, l.credit, l.description).trim_end().to_string())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Read the lines of a recurring entry from text.
fn parse_lines(e: &mut RecurringEntry, v: String) {
    e.lines = v
        .split(';')
        .filter_map(|part| {
            let mut words = part.split_whitespace();
            let account = words.next()?.to_string();
            let debit = words.next().map(number).unwrap_or(0.0);
            let credit = words.next().map(number).unwrap_or(0.0);
            let description = words.collect::<Vec<_>>().join(" ");
            Some(RecurringLine { account, description, debit, credit })
        })
        .collect();
}

/// Finance: banks, payment terms, dunning, bank statements, fiscal year and
/// closing, account roles, fixed assets, recurring entries and exports.
#[component]
pub fn FinanceSettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let bank_cols = vec![
        Col::<BankAccount>::Text("Code", |b| b.code.clone(), |b, v| b.code = v.trim().to_uppercase()),
        Col::Text("Name", |b| b.name.clone(), |b, v| b.name = v),
        Col::Pick("Kind", BankAccountKind::ALL, |b| b.kind.as_str(), |b, v| b.kind = BankAccountKind::parse(v).unwrap_or_default()),
        // Empty: the company's; else one of its other currencies.
        Col::Text("Currency", |b| b.currency.clone(), |b, v| b.currency = v.trim().to_uppercase()),
        Col::Text("Ledger account", |b| b.account.clone(), |b, v| b.account = v.trim().to_string()),
        Col::Text("IBAN", |b| b.iban.clone(), |b, v| b.iban = v),
        Col::Text("BIC", |b| b.bic.clone(), |b, v| b.bic = v),
        Col::Text("CSV profile", |b| b.csv_profile.clone(), |b, v| b.csv_profile = v),
        Col::Check("Default", |b| b.default, |b, v| b.default = v),
        Col::Check("Active", |b| b.active, |b, v| b.active = v),
    ];
    let term_cols = vec![
        Col::<PaymentTerm>::Text("Code", |t| t.code.clone(), |t, v| t.code = v.trim().to_string()),
        Col::Text("Name", |t| t.name.clone(), |t, v| t.name = v),
        Col::Int("Net days", |t| t.net_days, |t, v| t.net_days = v),
        Col::Num("Discount %", |t| t.discount_pct, |t, v| t.discount_pct = v),
        Col::Int("within days", |t| t.discount_days, |t, v| t.discount_days = v),
        Col::Num("2nd discount %", |t| t.discount2_pct, |t, v| t.discount2_pct = v),
        Col::Int("within days", |t| t.discount2_days, |t, v| t.discount2_days = v),
        Col::Text("Text on invoices (empty: written from the term)", |t| t.text.clone(), |t, v| t.text = v),
    ];
    let level_cols = vec![
        Col::<DunningLevel>::Int("Days overdue", |l| l.days, |l, v| l.days = v),
        Col::Num("Fee", |l| l.fee, |l, v| l.fee = v),
        Col::Num("Interest % a year", |l| l.interest_pct, |l, v| l.interest_pct = v),
        Col::Text("Title", |l| l.title.clone(), |l, v| l.title = v),
        Col::Text("Letter", |l| l.text.clone(), |l, v| l.text = v),
    ];
    let rule_cols = vec![
        Col::<MatchRule>::Text("Text found in the line", |r| r.text.clone(), |r, v| r.text = v),
        Col::Pick("Direction", &["", "In", "Out"], |r| match r.direction.as_str() {
            "In" => "In",
            "Out" => "Out",
            _ => "",
        }, |r, v| r.direction = v.to_string()),
        Col::Text("Account", |r| r.account.clone(), |r, v| r.account = v.trim().to_string()),
        Col::Text("Tax code", |r| r.tax_code.clone(), |r, v| r.tax_code = v.trim().to_string()),
        Col::Check("Book on import", |r| r.auto, |r, v| r.auto = v),
    ];
    let profile_cols = vec![
        Col::<CsvProfile>::Text("Name", |p| p.name.clone(), |p, v| p.name = v),
        Col::Pick("Separator", &["", ";", ",", "tab"], |p| match p.separator.as_str() {
            ";" => ";",
            "," => ",",
            "tab" => "tab",
            _ => "",
        }, |p, v| p.separator = v.to_string()),
        Col::Int("Header lines", |p| p.skip_lines, |p, v| p.skip_lines = v),
        Col::Int("Date", |p| p.date_col, |p, v| p.date_col = v),
        Col::Int("Value date", |p| p.value_date_col, |p, v| p.value_date_col = v),
        Col::Int("Amount", |p| p.amount_col, |p, v| p.amount_col = v),
        Col::Int("Debit", |p| p.debit_col, |p, v| p.debit_col = v),
        Col::Int("Credit", |p| p.credit_col, |p, v| p.credit_col = v),
        Col::Int("Name", |p| p.name_col, |p, v| p.name_col = v),
        Col::Int("IBAN", |p| p.iban_col, |p, v| p.iban_col = v),
        Col::Int("Purpose", |p| p.purpose_col, |p, v| p.purpose_col = v),
        Col::Int("Reference", |p| p.reference_col, |p, v| p.reference_col = v),
        Col::Check("Decimal comma", |p| p.decimal_comma, |p, v| p.decimal_comma = v),
        Col::Check("Day first", |p| p.day_first, |p, v| p.day_first = v),
    ];
    let class_cols = vec![
        Col::<AssetClass>::Text("Code", |c| c.code.clone(), |c, v| c.code = v.trim().to_uppercase()),
        Col::Text("Name", |c| c.name.clone(), |c, v| c.name = v),
        Col::Int("Useful life (months)", |c| c.useful_life_months, |c, v| c.useful_life_months = v),
        Col::Text("Asset account", |c| c.asset_account.clone(), |c, v| c.asset_account = v.trim().to_string()),
        Col::Text("Accumulated depreciation", |c| c.depreciation_account.clone(), |c, v| c.depreciation_account = v.trim().to_string()),
        Col::Text("Depreciation expense", |c| c.expense_account.clone(), |c, v| c.expense_account = v.trim().to_string()),
    ];
    let recurring_cols = vec![
        Col::<RecurringEntry>::Text("Name", |e| e.name.clone(), |e, v| e.name = v),
        Col::Pick("Every", BillingCycle::ALL, |e| e.cycle.as_str(), |e, v| e.cycle = BillingCycle::parse(v).unwrap_or_default()),
        Col::Text("Next date", |e| e.next_date.clone(), |e, v| e.next_date = v.trim().to_string()),
        Col::Text("Until", |e| e.end_date.clone(), |e, v| e.end_date = v.trim().to_string()),
        Col::Text("Lines: account debit credit text; …", lines_text, parse_lines),
        Col::Check("Reversed next month", |e| e.reverse_next_period, |e, v| e.reverse_next_period = v),
        Col::Check("Active", |e| e.active, |e, v| e.active = v),
    ];

    let planned_cols = vec![
        Col::<PlannedCash>::Text("Date", |p| p.date.clone(), |p, v| p.date = v.trim().to_string()),
        Col::Text("Description", |p| p.description.clone(), |p, v| p.description = v),
        Col::Num("Amount (negative: money out)", |p| p.amount, |p, v| p.amount = v),
        Col::Pick("Repeat", PlannedRepeat::ALL, |p| p.repeat.as_str(), |p, v| p.repeat = PlannedRepeat::parse(v).unwrap_or_default()),
        Col::Text("Until (empty: no end)", |p| p.until.clone(), |p, v| p.until = v.trim().to_string()),
    ];
    let vat_period = settings.with_untracked(|s| s.finance.cash_forecast.vat_period);
    let vat_periods = VatFilingPeriod::ALL
        .iter()
        .map(|p| view! { <option value=*p prop:selected={*p == vat_period.as_str()}>{*p}</option> })
        .collect_view();

    // Account roles: the chart template, and each role's account.
    let roles_drawn = RwSignal::new(0u32);
    let chosen = RwSignal::new(settings.with_untracked(|s| s.finance.chart_template));
    let templates = ChartTemplate::ALL
        .iter()
        .map(|t| {
            let t = *t;
            view! { <option value=t.as_str() prop:selected={chosen.get_untracked() == t}>{t.label()}</option> }
        })
        .collect_view();
    let apply_template = move |_| {
        let t = chosen.get_untracked();
        settings.update(|s| {
            s.finance.chart_template = t;
            s.finance.account_roles = t.mapping();
        });
        roles_drawn.update(|n| *n += 1);
    };
    let role_rows = move || {
        roles_drawn.track();
        let mapped = settings.with_untracked(|s| s.finance.account_roles.clone());
        ROLES
            .iter()
            .map(|info| {
                let role = info.role;
                let standard = info.standard;
                let code = mapped.iter().find(|r| r.role == role).map(|r| r.code.clone()).unwrap_or_else(|| standard.to_string());
                view! {
                    <tr>
                        <td>{info.label}</td>
                        <td class="muted">{standard}</td>
                        <td>
                            <input type="text" aria-label=format!("Account of {}", info.label) prop:value=code on:input=move |ev| {
                                let v = event_target_value(&ev).trim().to_string();
                                settings.update(|s| {
                                    s.finance.account_roles.retain(|r| r.role != role);
                                    if !v.is_empty() && v != standard {
                                        s.finance.account_roles.push(RoleAccount { role, code: v.clone() });
                                    }
                                });
                            }/>
                        </td>
                    </tr>
                }
            })
            .collect_view()
    };
    let year_ends = move || {
        let list = settings.with(|s| s.finance.year_ends.clone());
        if list.is_empty() {
            return view! { <p class="muted small pad">"No fiscal year has been closed yet. Close a year under Reports → Year-end."</p> }.into_any();
        }
        let items = list.into_iter().map(|y| view! { <li>{format!("{}: closed up to {}", y.year, y.end)}</li> }).collect_view();
        view! { <ul class="muted small pad">{items}</ul> }.into_any()
    };

    view! {
        <div class="card">
            <div class="card-head"><h3>"Finance"</h3></div>
            <p class="muted small pad">"Bank, cash and card accounts, payment terms, dunning, bank statements, the fiscal year and the accounts JERP posts to. Changes apply once the settings are saved."</p>

            {table(settings, "Bank, cash and card accounts",
                "Payments and statement lines name one of these accounts (by its code); the default takes payments that name none. The ledger account is the account of the chart it posts to (1000 for the standard bank account). Kinds: Bank, Cash, Card and Transit (money on its way between two accounts).",
                banks, banks_mut, bank_cols,
                |s| BankAccount { code: format!("BANK{}", s.finance.bank_accounts.len() + 1), name: String::new(), default: false, ..Default::default() },
                None)}
            {toggle(settings, "Bank and card ledgers only through payments", "Manual journal entries may not post to bank and card accounts: their postings come from payments and statement lines, so the books agree with the bank. Cash accounts stay open.",
                |x| x.finance.lock_bank_ledgers, |x, v| x.finance.lock_bank_ledgers = v)}

            {table(settings, "Payment terms",
                "Customers, vendors, invoices and bills name a term (by its code). It sets the due date and the discount for early payment; invoices print its text.",
                terms, terms_mut, term_cols,
                |s| PaymentTerm { code: format!("T{}", s.finance.payment_terms.len() + 1), net_days: 30, ..Default::default() },
                None)}
            <div class="form-grid">
                {text(settings, "Default payment term (its code; empty: the payment days above)", |x| x.finance.default_payment_term.clone(), |x, v| x.finance.default_payment_term = v.trim().to_string())}
                {amount(settings, "Write off remainders up to (finance staff)", |x| x.finance.max_write_off, |x, v| x.finance.max_write_off = v)}
            </div>
            {toggle(settings, "Book the early-payment discount by itself", "A payment that leaves exactly the discount open settles the rest as discount, with the VAT corrected.",
                |x| x.finance.auto_discount, |x, v| x.finance.auto_discount = v)}

            {table(settings, "Dunning levels",
                "Each reminder goes out once an invoice is this many days overdue. In the letter {number}, {amount}, {due}, {days}, {fee}, {interest} and {total} are filled in. No levels: the standard three.",
                levels, levels_mut, level_cols,
                |s| DunningLevel { days: s.finance.dunning_levels.last().map(|l| l.days + 14).unwrap_or(1), title: "Payment reminder".into(), ..Default::default() },
                Some(("Load the standard levels", standard_levels as fn(&mut Settings))))}
            {toggle(settings, "Invoice reminder fees and interest", "Fees and interest of a reminder become a posted invoice to the customer (without VAT). Off: they are only printed in the letter.",
                |x| x.finance.dunning_fees_post, |x, v| x.finance.dunning_fees_post = v)}

            {table(settings, "Bank statement rules",
                "A statement line whose text, purpose, reference or counterparty contains the text is booked to the account (bank fees, rent, card settlements). Direction: In, Out or both.",
                rules, rules_mut, rule_cols,
                |_| MatchRule::default(),
                None)}
            {toggle(settings, "Settle open items on import", "A statement line that names one open invoice or bill and pays it exactly (or less its discount) settles it as soon as the statement is imported.",
                |x| x.finance.auto_match_open_items, |x, v| x.finance.auto_match_open_items = v)}
            {table(settings, "CSV statement profiles",
                "How the columns of a bank's CSV export are read: column numbers from 1, 0 when the file does not have it. One signed amount column, or a debit and a credit column. A bank account names its profile.",
                profiles, profiles_mut, profile_cols,
                |s| CsvProfile { name: format!("Profile {}", s.finance.csv_profiles.len() + 1), ..Default::default() },
                None)}

            <div class="card-head"><h3>"Payment files"</h3></div>
            <div class="form-grid">
                {text(settings, "SEPA creditor identifier (direct debits)", |x| x.finance.creditor_id.clone(), |x, v| x.finance.creditor_id = v.trim().to_string())}
            </div>
            {toggle(settings, "Payment runs book the payments at once", "Bills in a SEPA credit transfer file are paid when the file is made. Off: they are paid when the bank statement shows the money going out.",
                |x| x.finance.payment_run_marks_paid, |x, v| x.finance.payment_run_marks_paid = v)}
            {toggle(settings, "Direct debits book the payments at once", "Invoices in a SEPA direct debit file are paid when the file is made. Off: they are paid when the bank statement shows the money coming in.",
                |x| x.finance.direct_debit_marks_paid, |x, v| x.finance.direct_debit_marks_paid = v)}

            <div class="card-head"><h3>"Fiscal year and closing"</h3></div>
            <div class="form-grid">
                {whole(settings, "Fiscal year starts in month (1 = January)", |x| x.finance.fiscal_year_start, |x, v| x.finance.fiscal_year_start = v)}
            </div>
            {toggle(settings, "Close receivables and payables on their own dates", "Reports → Year-end closes customers (invoices, their payments) and vendors (bills, their payments) up to dates of their own, before the whole books are closed.",
                |x| x.finance.lock_per_module, |x, v| x.finance.lock_per_module = v)}
            {toggle(settings, "Spread revenue over service periods", "An invoice with a service period longer than a month posts its revenue as deferred revenue, released month by month by the recurring entries job.",
                |x| x.finance.defer_service_periods, |x, v| x.finance.defer_service_periods = v)}
            {year_ends}

            {table(settings, "Recurring journal entries",
                "Posted on their next date by the daily job (Automation) or by hand under Reports → Year-end. Lines: account, debit, credit and a text, separated by semicolons, for example 6300 500 0 Rent; 1000 0 500. Reversed next month: an accrual, taken back on the first day of the next month.",
                recurring, recurring_mut, recurring_cols,
                |_| RecurringEntry { active: true, ..Default::default() },
                None)}

            <div class="card-head"><h3>"Cash forecast"</h3></div>
            <p class="muted small pad">"Finance → Cash forecast shows the money expected in and out week by week and flags the weeks that close below the minimum cash. Expected: customers pay as late as they did on average. Optimistic: on the due date. Pessimistic: later by the days below, and part of what is overdue never comes in."</p>
            <div class="form-grid">
                {amount(settings, "Minimum cash", |x| x.finance.cash_forecast.minimum_cash, |x, v| x.finance.cash_forecast.minimum_cash = v)}
                {whole(settings, "Count a customer's average delay up to (days)", |x| x.finance.cash_forecast.max_delay_days, |x, v| x.finance.cash_forecast.max_delay_days = v)}
                {whole(settings, "Pessimistic: customers pay later by (days)", |x| x.finance.cash_forecast.pessimistic_delay_days, |x, v| x.finance.cash_forecast.pessimistic_delay_days = v)}
                {amount(settings, "Pessimistic: overdue never collected (%)", |x| x.finance.cash_forecast.pessimistic_uncollected_pct, |x, v| x.finance.cash_forecast.pessimistic_uncollected_pct = v)}
                {whole(settings, "Salaries paid on day (0: the last day of the month)", |x| x.finance.cash_forecast.payroll_day, |x, v| x.finance.cash_forecast.payroll_day = v)}
                {whole(settings, "Payroll taxes paid on day … of the next month", |x| x.finance.cash_forecast.payroll_tax_day, |x, v| x.finance.cash_forecast.payroll_tax_day = v)}
                <label class="field">
                    <span class="label">"VAT returns filed"</span>
                    <select on:change=move |ev| {
                        if let Some(p) = VatFilingPeriod::parse(&event_target_value(&ev)) {
                            settings.update(|s| s.finance.cash_forecast.vat_period = p);
                        }
                    }>{vat_periods}</select>
                </label>
                {whole(settings, "VAT paid … days after the period", |x| x.finance.cash_forecast.vat_due_days, |x, v| x.finance.cash_forecast.vat_due_days = v)}
            </div>
            {toggle(settings, "Pay bills within their discount", "The forecast pays a bill with an early-payment discount on the discount's last day, less the discount, as payment runs propose. Off: on the due date.",
                |x| x.finance.cash_forecast.take_discounts, |x, v| x.finance.cash_forecast.take_discounts = v)}
            {toggle(settings, "Count orders", "The forecast starts with confirmed sales orders not invoiced yet and purchase orders not billed yet (the page can switch them on and off).",
                |x| x.finance.cash_forecast.include_orders, |x, v| x.finance.cash_forecast.include_orders = v)}
            {table(settings, "Planned cash items",
                "Money no document holds yet: loan repayments, investments, tax prepayments, an expected one-off receipt. Date like 2027-01-31; amount positive for money in, negative for money out; repeat once, monthly or quarterly until the date given.",
                planned, planned_mut, planned_cols,
                |_| PlannedCash::default(),
                None)}

            {table(settings, "Fixed asset classes",
                "A fixed asset names its class: the class gives its useful life and accounts (empty: the accounts of the roles below).",
                classes, classes_mut, class_cols,
                |_| AssetClass { useful_life_months: 60, ..Default::default() },
                None)}

            <div class="card-head"><h3>"Accounts of the roles"</h3></div>
            <p class="muted small pad">"JERP posts each role to the account named here. Load a template to map all roles to a chart in another numbering, or type the codes. A code that is not in the chart yet is added when it is first used."</p>
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Chart template"</span>
                    <select on:change=move |ev| {
                        if let Some(t) = ChartTemplate::parse(&event_target_value(&ev)) {
                            chosen.set(t);
                        }
                    }>{templates}</select>
                </label>
                <div class="field">
                    <span class="label">"\u{a0}"</span>
                    <button class="btn ghost" on:click=apply_template><Icon name="refresh"/><span>"Use the template's accounts"</span></button>
                </div>
            </div>
            <div class="table-wrap">
                <table class="table lines-table">
                    <thead><tr><th>"Role"</th><th>"Standard"</th><th>"Account"</th></tr></thead>
                    <tbody>{role_rows}</tbody>
                </table>
            </div>

            <div class="card-head"><h3>"Bookings export for the tax adviser"</h3></div>
            <p class="muted small pad">"The export (Reports → Exports) gives customers and vendors account numbers of their own, from these starting numbers on, and carries the adviser's and the company's numbers in its header."</p>
            <div class="form-grid">
                {whole(settings, "Customer accounts start at", |x| x.finance.customer_account_start, |x, v| x.finance.customer_account_start = v)}
                {whole(settings, "Vendor accounts start at", |x| x.finance.vendor_account_start, |x, v| x.finance.vendor_account_start = v)}
                {text(settings, "Tax adviser number", |x| x.finance.adviser_number.clone(), |x, v| x.finance.adviser_number = v.trim().to_string())}
                {text(settings, "Client number", |x| x.finance.client_number.clone(), |x, v| x.finance.client_number = v.trim().to_string())}
            </div>
        </div>
    }
}
