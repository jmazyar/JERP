//! Company settings: the other currencies the company invoices and buys in,
//! and their exchange rates.

use jerp_core::{parse_rates, ExchangeRate, Settings};
use leptos::prelude::*;

use super::finance_settings::{table, Col};
use crate::icons::Icon;
use crate::state::use_app;

fn rates(s: &Settings) -> &Vec<ExchangeRate> {
    &s.currencies.rates
}

fn rates_mut(s: &mut Settings) -> &mut Vec<ExchangeRate> {
    &mut s.currencies.rates
}

/// A new row: today's date and the first other currency.
fn new_rate(s: &Settings) -> ExchangeRate {
    ExchangeRate {
        date: crate::api::today(),
        currency: s.currencies.currencies.first().cloned().unwrap_or_default(),
        rate: 0.0,
    }
}

/// The codes typed into the list, in capitals.
fn codes(text: &str) -> Vec<String> {
    text.split([',', ';', ' ']).map(|c| c.trim().to_uppercase()).filter(|c| !c.is_empty()).collect()
}

#[component]
pub fn CurrencySettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let st = use_app();
    // Drawn again after rates were pasted (not while typing).
    let drawn = RwSignal::new(0u32);
    let pasted = RwSignal::new(String::new());
    let company = Memo::new(move |_| settings.with(|s| s.currency.trim().to_uppercase()));

    let add_pasted = move |_| {
        let text = pasted.get_untracked();
        match parse_rates(&text) {
            Ok(list) if list.is_empty() => st.toast(false, "Paste lines like 2026-12-01;USD;0.92 first"),
            Ok(list) => {
                let n = list.len();
                settings.update(|s| {
                    let own = s.currency.trim().to_uppercase();
                    for r in list {
                        if r.currency != own && !s.currencies.currencies.contains(&r.currency) {
                            s.currencies.currencies.push(r.currency.clone());
                        }
                        // A rate of the same day replaces the one there.
                        s.currencies.rates.retain(|x| !(x.currency.eq_ignore_ascii_case(&r.currency) && x.date == r.date));
                        s.currencies.rates.push(r);
                    }
                });
                pasted.set(String::new());
                drawn.update(|n| *n += 1);
                st.toast(true, format!("{n} exchange rate(s) added; save the settings to keep them"));
            }
            Err(e) => st.toast(false, e),
        }
    };

    let list = move || {
        drawn.track();
        let initial = settings.with_untracked(|s| s.currencies.currencies.join(", "));
        view! {
            <label class="field wide">
                <span class="label">"Other currencies (ISO 4217 codes, such as USD, GBP, CHF)"</span>
                <input type="text" placeholder="USD, GBP" prop:value=initial
                    on:input=move |ev| { let v = codes(&event_target_value(&ev)); settings.update(|s| s.currencies.currencies = v); }/>
            </label>
        }
    };

    let rate_cols = vec![
        Col::<ExchangeRate>::Text("Date", |r| r.date.clone(), |r, v| r.date = v.trim().to_string()),
        Col::Text("Currency", |r| r.currency.clone(), |r, v| r.currency = v.trim().to_uppercase()),
        Col::Num("Rate (company currency for 1 unit)", |r| r.rate, |r, v| r.rate = v),
    ];
    let rate_table = move || {
        drawn.track();
        table(
            settings,
            "Exchange rates",
            "A document takes the latest rate on or before its date; a rate entered on the document wins. Without a rate a document in another currency cannot be posted.",
            rates,
            rates_mut,
            rate_cols.clone(),
            new_rate,
            None,
        )
    };

    view! {
        <div class="card">
            <div class="card-head"><h3>"Currencies & exchange rates"</h3></div>
            <p class="muted small pad">
                {move || format!(
                    "The books are kept in {}. Customers, vendors, price lists, orders, invoices and bills can be in one of the currencies below: the document shows its own currency, and the ledger, the reports and the balances are in {} at the rate fixed when the document is posted. Exchange differences on payments go to the accounts of the roles \"Exchange rate gains\" and \"Exchange rate losses\" (Finance → Accounts of the roles).",
                    company.get(),
                    company.get()
                )}
            </p>
            <div class="form-grid">{list}</div>
            {rate_table}
            <div class="form-grid">
                <label class="field wide">
                    <span class="label">"Paste rates: one per line, date;currency;rate (a header line is skipped)"</span>
                    <textarea rows="4" placeholder="2026-12-01;USD;0.92\n2026-12-01;GBP;1.17" prop:value=move || pasted.get()
                        on:input=move |ev| pasted.set(event_target_value(&ev))></textarea>
                </label>
            </div>
            <div class="row-end pad">
                <button type="button" class="btn ghost" on:click=add_pasted><Icon name="upload"/><span>"Add the pasted rates"</span></button>
            </div>
        </div>
    }
}
