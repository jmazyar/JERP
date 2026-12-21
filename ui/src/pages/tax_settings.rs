//! Company settings: taxes (codes, tax positions, e-invoices) and the legal
//! details that invoices carry.

use jerp_core::tax::template;
use jerp_core::{legal_problems, EInvoiceFormat, Settings, TaxCode, TaxKind, TaxMapping, TaxPosition, TaxTemplate};
use leptos::prelude::*;

use crate::fmt;
use crate::icons::Icon;

/// A text cell of a table row.
fn text_cell(label: String, value: String, on: impl Fn(String) + 'static) -> impl IntoView {
    view! { <input type="text" aria-label=label prop:value=value on:input=move |ev| on(event_target_value(&ev))/> }
}

/// A setting that is on or off.
fn toggle(settings: RwSignal<Settings>, label: &'static str, hint: &'static str, get: fn(&Settings) -> bool, put: fn(&mut Settings, bool)) -> impl IntoView {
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

/// The setter of a text field of a tax code.
type CodeText = fn(&mut TaxCode, String);

/// Tax codes, how partners abroad are taxed, and the e-invoice format.
#[component]
pub fn TaxSettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    // Draws the rows again when their number changes, not while typing.
    let drawn = RwSignal::new(0u32);
    let redraw = move || drawn.update(|n| *n += 1);
    let chosen = RwSignal::new(settings.with_untracked(|s| s.tax.template));
    let load = move |_| {
        let t = template(chosen.get_untracked());
        settings.update(|s| {
            s.tax.template = t.template;
            s.tax.codes = t.codes;
            s.tax.mappings = t.mappings;
            s.tax.input_tax_deductible = t.input_tax_deductible;
        });
        redraw();
    };
    let change_code = move |i: usize, f: &dyn Fn(&mut TaxCode)| {
        settings.update(|s| {
            if let Some(c) = s.tax.codes.get_mut(i) {
                f(c);
            }
        })
    };
    let change_mapping = move |i: usize, f: &dyn Fn(&mut TaxMapping)| {
        settings.update(|s| {
            if let Some(m) = s.tax.mappings.get_mut(i) {
                f(m);
            }
        })
    };
    let add_code = move |_| {
        settings.update(|s| {
            let n = s.tax.codes.len() + 1;
            s.tax.codes.push(TaxCode {
                code: format!("C{n}"),
                output_account: "2100".into(),
                input_account: "1400".into(),
                active: true,
                ..Default::default()
            });
        });
        redraw();
    };
    let add_mapping = move |_| {
        settings.update(|s| s.tax.mappings.push(TaxMapping { position: TaxPosition::EuBusiness, ..Default::default() }));
        redraw();
    };

    let code_rows = move || {
        drawn.track();
        let codes = settings.with_untracked(|s| s.tax.codes.clone());
        codes
            .into_iter()
            .enumerate()
            .map(|(i, c)| {
                let name = c.code.clone();
                let kinds = TaxKind::ALL
                    .iter()
                    .map(|k| {
                        let k = *k;
                        view! { <option value=k.as_str() prop:selected={c.kind == k}>{k.label()}</option> }
                    })
                    .collect_view();
                let texts: [(&'static str, String, CodeText); 9] = [
                    ("Name", c.name.clone(), |c, v| c.name = v),
                    ("VAT account", c.output_account.clone(), |c, v| c.output_account = v),
                    ("Input VAT account", c.input_account.clone(), |c, v| c.input_account = v),
                    ("Box: sales net", c.sales_net_box.clone(), |c, v| c.sales_net_box = v),
                    ("Box: sales VAT", c.sales_tax_box.clone(), |c, v| c.sales_tax_box = v),
                    ("Box: purchases net", c.purchase_net_box.clone(), |c, v| c.purchase_net_box = v),
                    ("Box: VAT owed on purchases", c.purchase_tax_box.clone(), |c, v| c.purchase_tax_box = v),
                    ("Box: input VAT", c.input_box.clone(), |c, v| c.input_box = v),
                    ("Invoice note", c.note.clone(), |c, v| c.note = v),
                ];
                let cells = texts
                    .into_iter()
                    .map(|(label, value, put)| {
                        let label = format!("{label}, code {name}");
                        view! { <td>{text_cell(label, value, move |v| change_code(i, &|c| put(c, v.clone())))}</td> }
                    })
                    .collect_view();
                view! {
                    <tr>
                        <td>{text_cell(format!("Code {name}"), c.code.clone(), move |v| change_code(i, &|c| c.code = v.trim().to_string()))}</td>
                        <td>
                            <input type="number" step="0.01" class="num" aria-label=format!("Rate %, code {name}") prop:value=fmt::num(c.rate).replace(',', "")
                                on:input=move |ev| {
                                    let v = event_target_value(&ev).trim().replace(',', ".").parse::<f64>().unwrap_or(0.0);
                                    change_code(i, &|c| c.rate = v);
                                }/>
                        </td>
                        <td>
                            <select aria-label=format!("Kind, code {name}") on:change=move |ev| {
                                if let Some(k) = TaxKind::parse(&event_target_value(&ev)) {
                                    change_code(i, &|c| c.kind = k);
                                }
                            }>{kinds}</select>
                        </td>
                        {cells}
                        <td>
                            <input type="checkbox" aria-label=format!("Active, code {name}") prop:checked=c.active
                                on:change=move |ev| { let v = event_target_checked(&ev); change_code(i, &|c| c.active = v); }/>
                        </td>
                        <td class="row-actions">
                            <button class="icon-btn sm" title="Remove this code" aria-label=format!("Remove code {name}") on:click=move |_| {
                                settings.update(|s| {
                                    if i < s.tax.codes.len() {
                                        s.tax.codes.remove(i);
                                    }
                                });
                                redraw();
                            }><Icon name="trash"/></button>
                        </td>
                    </tr>
                }
            })
            .collect_view()
    };

    let mapping_rows = move || {
        drawn.track();
        let mappings = settings.with_untracked(|s| s.tax.mappings.clone());
        mappings
            .into_iter()
            .enumerate()
            .map(|(i, m)| {
                let positions = TaxPosition::ALL
                    .iter()
                    .map(|p| {
                        let p = *p;
                        view! { <option value=p.as_str() prop:selected={m.position == p}>{p.label()}</option> }
                    })
                    .collect_view();
                let n = i + 1;
                view! {
                    <tr>
                        <td>
                            <select aria-label=format!("Tax position, mapping {n}") on:change=move |ev| {
                                if let Some(p) = TaxPosition::parse(&event_target_value(&ev)) {
                                    change_mapping(i, &|m| m.position = p);
                                }
                            }>{positions}</select>
                        </td>
                        <td>
                            <select aria-label=format!("Sales or purchases, mapping {n}") on:change=move |ev| {
                                let purchases = event_target_value(&ev) == "purchases";
                                change_mapping(i, &|m| m.purchases = purchases);
                            }>
                                <option value="sales" prop:selected={!m.purchases}>"Sales"</option>
                                <option value="purchases" prop:selected={m.purchases}>"Purchases"</option>
                            </select>
                        </td>
                        <td>{text_cell(format!("Code, mapping {n}"), m.code.clone(), move |v| change_mapping(i, &|m| m.code = v.trim().to_string()))}</td>
                        <td>{text_cell(format!("Code for goods, mapping {n}"), m.goods.clone(), move |v| change_mapping(i, &|m| m.goods = v.trim().to_string()))}</td>
                        <td>{text_cell(format!("Code for services, mapping {n}"), m.services.clone(), move |v| change_mapping(i, &|m| m.services = v.trim().to_string()))}</td>
                        <td class="row-actions">
                            <button class="icon-btn sm" title="Remove this mapping" aria-label=format!("Remove mapping {n}") on:click=move |_| {
                                settings.update(|s| {
                                    if i < s.tax.mappings.len() {
                                        s.tax.mappings.remove(i);
                                    }
                                });
                                redraw();
                            }><Icon name="trash"/></button>
                        </td>
                    </tr>
                }
            })
            .collect_view()
    };

    let templates = TaxTemplate::ALL
        .iter()
        .map(|t| {
            let t = *t;
            view! { <option value=t.as_str() prop:selected={chosen.get_untracked() == t}>{t.label()}</option> }
        })
        .collect_view();
    let formats = EInvoiceFormat::ALL
        .iter()
        .map(|f| {
            let f = *f;
            view! { <option value=f.as_str() prop:selected={settings.with_untracked(|s| s.tax.einvoice_format == f)}>{f.label()}</option> }
        })
        .collect_view();

    view! {
        <div class="card">
            <div class="card-head"><h3>"Taxes"</h3></div>
            <p class="muted small pad">"Every invoice and bill line is taxed by a tax code. A line without one uses the domestic code of its rate. The codes decide the VAT accounts, the boxes of the VAT return and the notes on invoices (exempt, reverse charge, intra-EU supply). Customers and vendors abroad get other codes through the mappings below, by their tax position."</p>
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Template"</span>
                    <select on:change=move |ev| {
                        if let Some(t) = TaxTemplate::parse(&event_target_value(&ev)) {
                            chosen.set(t);
                        }
                    }>{templates}</select>
                </label>
                <div class="field">
                    <span class="label">"\u{a0}"</span>
                    <button class="btn ghost" on:click=load><Icon name="refresh"/><span>"Load the template's codes and mappings"</span></button>
                </div>
                <label class="field wide">
                    <span class="label">"E-invoice format (the default for downloads)"</span>
                    <select on:change=move |ev| {
                        if let Some(f) = EInvoiceFormat::parse(&event_target_value(&ev)) {
                            settings.update(|s| s.tax.einvoice_format = f);
                        }
                    }>{formats}</select>
                </label>
            </div>
            {toggle(settings, "Input VAT is reclaimed", "On: VAT on purchases goes to the input VAT account and is reclaimed on the VAT return. Off (sales tax as in the US): it is part of the cost.",
                |x| x.tax.input_tax_deductible, |x, v| x.tax.input_tax_deductible = v)}
            {toggle(settings, "EU businesses need a valid VAT ID", "Customers and vendors taxed as EU businesses are saved only with a VAT ID in the format of its country. Confirm IDs with the official EU service yourself: JERP checks the format, not the register.",
                |x| x.tax.vat_id_required_for_eu, |x, v| x.tax.vat_id_required_for_eu = v)}
            {toggle(settings, "Invoices need a delivery or service date", "Invoices are posted only with a service date or period, or a delivery of their sales order.",
                |x| x.tax.service_date_required, |x, v| x.tax.service_date_required = v)}
            <div class="card-head">
                <h3>"Tax codes"</h3>
                <button class="btn ghost sm" on:click=add_code><Icon name="plus"/><span>"Add code"</span></button>
            </div>
            <div class="table-wrap">
                <table class="table lines-table">
                    <thead>
                        <tr>
                            <th>"Code"</th><th class="num">"Rate %"</th><th>"Kind"</th><th>"Name"</th><th>"VAT account"</th><th>"Input VAT account"</th>
                            <th>"Box sales net"</th><th>"Box sales VAT"</th><th>"Box purchases net"</th><th>"Box VAT owed"</th><th>"Box input VAT"</th>
                            <th>"Invoice note"</th><th>"Active"</th><th></th>
                        </tr>
                    </thead>
                    <tbody>{code_rows}</tbody>
                </table>
            </div>
            <p class="muted small pad">"Accounts empty: the standard VAT accounts (2100 owed, 1400 input). Self-assessed codes (intra-EU acquisition, reverse charge received) post both the VAT owed and the input VAT. Import VAT: the line amount is the VAT paid at customs."</p>
            <div class="card-head">
                <h3>"Tax positions"</h3>
                <button class="btn ghost sm" on:click=add_mapping><Icon name="plus"/><span>"Add mapping"</span></button>
            </div>
            <p class="muted small pad">"Set a customer's or vendor's tax position on its record. For partners in that position a line's code becomes the code for goods, or for services when the product is a service (or the line has no product)."</p>
            <div class="table-wrap">
                <table class="table lines-table">
                    <thead><tr><th>"Tax position"</th><th>"For"</th><th>"Code"</th><th>"Becomes for goods"</th><th>"Becomes for services"</th><th></th></tr></thead>
                    <tbody>{mapping_rows}</tbody>
                </table>
            </div>
        </div>
    }
}

/// The company's legal details, printed on invoices and sent in e-invoices.
#[component]
pub fn LegalSettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let text = move |label: &'static str, get: fn(&Settings) -> String, put: fn(&mut Settings, String)| {
        let initial = settings.with_untracked(get);
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="text" prop:value=initial on:input=move |ev| { let v = event_target_value(&ev); settings.update(|x| put(x, v)); }/>
            </label>
        }
    };
    let problems = move || settings.with(legal_problems);
    view! {
        <div class="card">
            <div class="card-head"><h3>"Legal details on invoices"</h3></div>
            <div class="form-grid">
                {text("Legal form (GmbH, Ltd …)", |x| x.legal.legal_form.clone(), |x, v| x.legal.legal_form = v)}
                {text("Managing directors", |x| x.legal.managing_directors.clone(), |x, v| x.legal.managing_directors = v)}
                {text("Register court", |x| x.legal.register_court.clone(), |x, v| x.legal.register_court = v)}
                {text("Register number", |x| x.legal.register_number.clone(), |x, v| x.legal.register_number = v)}
                {text("Tax number (at the tax office)", |x| x.legal.tax_number.clone(), |x, v| x.legal.tax_number = v)}
                {text("Bank name", |x| x.legal.bank_name.clone(), |x, v| x.legal.bank_name = v)}
                {text("Contact for invoice questions", |x| x.legal.invoice_contact.clone(), |x, v| x.legal.invoice_contact = v)}
            </div>
            {toggle(settings, "Print the legal details on invoices", "Company and legal form, register, managing directors, tax number, VAT ID and bank in the footer of invoices, credit notes and quotations.",
                |x| x.legal.print_footer, |x, v| x.legal.print_footer = v)}
            {move || {
                let list = problems();
                if list.is_empty() {
                    view! { <p class="muted small pad">"Invoices carry all the company details the law asks for."</p> }.into_any()
                } else {
                    view! {
                        <div class="pad">
                            <p class="muted small">"Still missing for invoices that meet the legal requirements:"</p>
                            <ul class="muted small">{list.into_iter().map(|p| view! { <li>{p}</li> }).collect_view()}</ul>
                        </div>
                    }
                    .into_any()
                }
            }}
        </div>
    }
}
