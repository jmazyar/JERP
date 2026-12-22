//! Company settings for sales and CRM: customer and vendor numbers,
//! quotations, the pipeline stages, the language of documents and how long
//! personal data of inactive contacts and leads is kept.

use jerp_core::{default_stages, Settings};
use leptos::prelude::*;

use crate::fmt;
use crate::icons::Icon;

/// Sales and CRM settings.
#[component]
pub fn SalesSettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let s = settings;
    // Drawn again when the stages are reset, not while typing.
    let drawn = RwSignal::new(0u32);
    let text = move |label: &'static str, get: fn(&Settings) -> String, put: fn(&mut Settings, String)| {
        let initial = s.with_untracked(get);
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="text" prop:value=initial on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| put(x, v)); }/>
            </label>
        }
    };
    let whole = move |label: &'static str, get: fn(&Settings) -> u32, put: fn(&mut Settings, u32)| {
        let initial = s.with_untracked(get).to_string();
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="number" min="0" step="1" class="num" prop:value=initial
                    on:input=move |ev| { let v = event_target_value(&ev).trim().parse::<u32>().unwrap_or(0); s.update(|x| put(x, v)); }/>
            </label>
        }
    };
    let language = s.with_untracked(|x| x.sales.default_language.clone());
    let languages = jerp_core::lang::LANGUAGES
        .iter()
        .map(|(code, name)| view! { <option value=*code prop:selected={jerp_core::lang::code(&language) == *code}>{*name}</option> })
        .collect_view();
    let stages = move || {
        drawn.track();
        let rows = s.with_untracked(|x| x.sales.stages.clone());
        rows.into_iter()
            .enumerate()
            .map(|(i, row)| {
                let name = fmt::humanize(row.stage.as_str());
                let closed = row.stage.is_closed();
                let label = format!("Label of {name}");
                let chance = format!("Probability of {name}");
                let used = format!("Use {name}");
                view! {
                    <tr>
                        <td>{name.clone()}</td>
                        <td><input type="text" aria-label=label placeholder=name.clone() prop:value=row.label.clone()
                            on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| if let Some(r) = x.sales.stages.get_mut(i) { r.label = v; }); }/></td>
                        <td class="num"><input type="number" min="0" max="100" step="1" class="num" aria-label=chance disabled=closed prop:value=fmt::num(row.probability).replace(',', "")
                            on:input=move |ev| { let v = event_target_value(&ev).parse::<f64>().unwrap_or(0.0); s.update(|x| if let Some(r) = x.sales.stages.get_mut(i) { r.probability = v; }); }/></td>
                        <td><input type="checkbox" aria-label=used disabled=closed prop:checked=row.used
                            on:change=move |ev| { let v = event_target_checked(&ev); s.update(|x| if let Some(r) = x.sales.stages.get_mut(i) { r.used = v; }); }/></td>
                    </tr>
                }
            })
            .collect_view()
    };
    view! {
        <div class="card">
            <div class="card-head"><h3>"Sales & CRM"</h3></div>
            <p class="muted pad">"Customers and vendors get a number when they are saved without one: use {seq} or {seq:5} (00001) for the running number and {YYYY} for the year. Leave a format empty to number them by hand."</p>
            <div class="form-grid">
                {text("Customer numbers", |x| x.sales.customer_number_format.clone(), |x, v| x.sales.customer_number_format = v)}
                {text("Vendor numbers", |x| x.sales.vendor_number_format.clone(), |x, v| x.sales.vendor_number_format = v)}
                {whole("Quotations are valid for (days; 0: no end)", |x| x.sales.quote_validity_days, |x, v| x.sales.quote_validity_days = v)}
                <label class="field">
                    <span class="label">"Language of documents (customers can have their own)"</span>
                    <select on:change=move |ev| { let v = event_target_value(&ev); s.update(|x| x.sales.default_language = v); }>{languages}</select>
                </label>
                {whole("Remove personal data of contacts and leads untouched for (months; 0: never)", |x| x.sales.personal_data_retention_months, |x, v| x.sales.personal_data_retention_months = v)}
                {whole("Requests and returns a customer portal account may send per day", |x| x.sales.portal_requests_per_day, |x, v| x.sales.portal_requests_per_day = v)}
            </div>
            <label class="setting-row">
                <span class="setting-text">
                    <strong>"Allow credit notes above the invoice (excess becomes customer credit)"</strong>
                    <span class="muted small">"Off: a credit note only (no goods back) credits at most what is still open to credit on its invoice, the invoice total less earlier credit notes. On: a goodwill credit can go above it; the excess is kept as the customer's credit."</span>
                </span>
                <span class="switch">
                    <input type="checkbox" aria-label="Allow credit notes above the invoice" prop:checked=s.with_untracked(|x| x.sales.credit_notes_above_invoice)
                        on:change=move |ev| { let v = event_target_checked(&ev); s.update(|x| x.sales.credit_notes_above_invoice = v); }/>
                    <span class="slider"></span>
                </span>
            </label>
            <p class="muted small pad">"Personal data is removed by the daily job \"Anonymize inactive contacts and leads\" (see Daily jobs below) or from a contact's or lead's page. Contacts with open deals or cases are kept; invoices and other accounting documents are never changed."</p>
            <h4 class="pad">"Pipeline stages"</h4>
            <p class="muted small pad">"Rename the stages of the pipeline, set the probability new deals get in each, and hide stages you do not use. Won and lost always count 100 % and 0 %."</p>
            <div class="table-wrap">
                <table class="table">
                    <thead><tr><th>"Stage"</th><th>"Label (empty: standard)"</th><th class="num">"Probability %"</th><th>"Used"</th></tr></thead>
                    <tbody>{stages}</tbody>
                </table>
            </div>
            <button type="button" class="btn ghost sm" on:click=move |_| { s.update(|x| x.sales.stages = default_stages()); drawn.update(|n| *n += 1); }>
                <Icon name="undo"/><span>"Standard stages"</span>
            </button>
        </div>
    }
}
