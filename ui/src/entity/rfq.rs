//! Requests for quotation in the record drawer: the vendors asked, the
//! comparison of their quotes and the award; the vendor scorecard; the
//! printed request.

use jerp_core::{Command, Database, EntityKind, Id, QuoteComparison, Rfq, RfqAward, RfqStatus};
use leptos::prelude::*;
use serde_json::{json, Value};

use super::drawer::Panel;
use crate::api;
use crate::branding::{head_class, DocLogo};
use crate::fmt;
use crate::icons::Icon;
use crate::state::use_app;

/// A new quote of `vendor` for the request: its lines to price.
fn new_quote(r: &Rfq, vendor: Id, today: &str) -> Value {
    let lines: Vec<Value> = r
        .lines
        .iter()
        .enumerate()
        .map(|(i, l)| json!({"rfq_line": i + 1, "description": l.description, "quantity": l.quantity, "unit_price": 0.0, "min_qty": 0.0, "lead_time_days": 0}))
        .collect();
    json!({
        "rfq_id": r.id,
        "vendor_id": vendor,
        "received_on": today,
        "valid_until": jerp_core::util::add_days(today, 30),
        "lines": lines,
    })
}

/// What the drawer of a request for quotation shows under the form.
pub(super) fn rfq_extras(d: &Database, panel: Panel) -> AnyView {
    let Some(r) = d.get::<Rfq>(panel.id).cloned() else {
        return view! { <span></span> }.into_any();
    };
    let today = api::today();
    let open = r.status == RfqStatus::Sent;
    let quotes: Vec<(Id, Option<Id>, jerp_core::QuoteStatus)> = d.quotes_of(r.id).iter().map(|q| (q.id, q.vendor_id, q.status)).collect();

    let vendors = r
        .vendors
        .iter()
        .filter_map(|x| x.vendor_id.map(|v| (v, x.sent_on.clone())))
        .map(|(v, sent_on)| {
            let name = d.title_of(EntityKind::Vendor, v);
            let sent = if sent_on.is_empty() { "Not sent yet".to_string() } else { format!("Sent {}", fmt::date(&sent_on)) };
            let action = match quotes.iter().find(|q| q.1 == Some(v)) {
                Some(&(qid, _, status)) => view! {
                    <button class="btn ghost sm" on:click=move |_| panel.go_to(EntityKind::VendorQuote, qid, None)>
                        <span class={fmt::badge_class(status.as_str())}>{fmt::humanize(status.as_str())}</span>
                        <span>"Open quote"</span>
                    </button>
                }
                .into_any(),
                None if open && !sent_on.is_empty() => {
                    let prefill = new_quote(&r, v, &today);
                    view! {
                        <button class="btn sm" on:click=move |_| panel.go_to(EntityKind::VendorQuote, 0, Some(prefill.clone()))>
                            <Icon name="plus"/><span>"Enter quote"</span>
                        </button>
                    }
                    .into_any()
                }
                None => view! { <span class="muted small">"No quote"</span> }.into_any(),
            };
            view! {
                <div class="mini-row">
                    <span>{name}</span>
                    <span class="muted small">{sent}</span>
                    {action}
                </div>
            }
        })
        .collect_view();
    let asked = view! {
        <section class="extra">
            <h4>"Vendors asked"</h4>
            {vendors}
        </section>
    };

    let comparison = if quotes.is_empty() {
        None
    } else {
        d.compare_quotes(r.id, &today).map(|c| comparison_view(d, &r, c, panel, open))
    };

    // What the award made.
    let awarded: Vec<(u32, String, Id, String)> = r
        .lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let po = l.purchase_order_id?;
            let vendor = d.get::<jerp_core::PurchaseOrder>(po).and_then(|p| p.vendor_id).map(|v| d.title_of(EntityKind::Vendor, v)).unwrap_or_default();
            Some((i as u32 + 1, l.description.clone(), po, format!("{} · {vendor}", d.title_of(EntityKind::PurchaseOrder, po))))
        })
        .collect();
    let orders = (!awarded.is_empty()).then(|| {
        let rows = awarded
            .into_iter()
            .map(|(line, what, po, order)| {
                view! {
                    <button class="mini-row link" on:click=move |_| panel.go_to(EntityKind::PurchaseOrder, po, None)>
                        <span>{format!("{line}. {what}")}</span>
                        <span class="muted">{order}</span>
                    </button>
                }
            })
            .collect_view();
        let by = if r.awarded_by.is_empty() { String::new() } else { format!(" · {} by {}", fmt::date(&r.awarded_on), r.awarded_by) };
        view! {
            <section class="extra">
                <h4>"Awarded"<span class="muted">{by}</span></h4>
                {rows}
            </section>
        }
    });

    view! { {asked} {comparison} {orders} }.into_any()
}

/// The quotes side by side, and (while the request is open) the award.
fn comparison_view(d: &Database, r: &Rfq, c: QuoteComparison, panel: Panel, open: bool) -> AnyView {
    let cur = d.settings.currency.clone();
    let vendor = |v: Option<Id>| v.map(|v| d.title_of(EntityKind::Vendor, v)).unwrap_or_default();
    let mark = |best: bool| if best { "best" } else { "" };

    let lines = c
        .lines
        .iter()
        .map(|l| {
            let mut needed = format!("{} {}", fmt::num(l.quantity), l.unit);
            if !l.needed_on.is_empty() {
                needed.push_str(&format!(" · needed by {}", fmt::date(&l.needed_on)));
            }
            let head = view! {
                <tr class="rfq-line">
                    <td colspan="7"><strong>{format!("{}. {}", l.line, l.description)}</strong>" "<span class="muted small">{needed}</span></td>
                </tr>
            };
            let offers = l
                .offers
                .iter()
                .map(|o| {
                    let row = if l.best_landed == Some(o.quote_id) {
                        "rfq-offer best"
                    } else if o.eligible {
                        "rfq-offer"
                    } else {
                        "rfq-offer out"
                    };
                    let state = if o.expired { " (ran out)" } else { "" };
                    let delivery = if o.in_time { fmt::date(&o.delivery_on) } else { format!("{} · late", fmt::date(&o.delivery_on)) };
                    let min = if o.min_qty > 0.0 { fmt::num(o.min_qty) } else { "–".to_string() };
                    // A quote in another currency: its own price under the converted one.
                    let quoted = (!o.currency.is_empty()).then(|| view! { <br/><span class="muted small">{fmt::money(o.quoted_unit_price, &o.currency)}</span> });
                    view! {
                        <tr class=row>
                            <td>{format!("{}{state}", vendor(o.vendor_id))}</td>
                            <td class={format!("num {}", mark(l.best_price == Some(o.quote_id)))}>{fmt::money(o.unit_price, &cur)}{quoted}</td>
                            <td class="num">{fmt::money(o.total, &cur)}</td>
                            <td class="num">{fmt::money(o.extra, &cur)}</td>
                            <td class="num">{fmt::money(o.landed_unit, &cur)}</td>
                            <td class={mark(l.fastest == Some(o.quote_id))}>
                                {delivery}
                            </td>
                            <td class={if o.min_met { "num" } else { "num warn" }}>{min}</td>
                        </tr>
                    }
                })
                .collect_view();
            view! { {head} {offers} }
        })
        .collect_view();

    let summary = c
        .quotes
        .iter()
        .map(|q| {
            let row = if q.eligible { "" } else { "out" };
            let score = q.score.map_or("–".to_string(), |s| format!("{s:.0}"));
            let pay = match (q.payment_days, q.payment_terms.is_empty()) {
                (0, true) => "–".to_string(),
                (0, false) => q.payment_terms.clone(),
                (n, _) => format!("{n} days"),
            };
            let valid = if q.valid_until.is_empty() {
                "–".to_string()
            } else if q.expired {
                format!("{} (ran out)", fmt::date(&q.valid_until))
            } else {
                fmt::date(&q.valid_until)
            };
            let quoted = (!q.currency.is_empty()).then(|| view! { <br/><span class="muted small">{fmt::money(q.quoted_landed, &q.currency)}</span> });
            view! {
                <tr class=row>
                    <td>{q.vendor.clone()}</td>
                    <td class="num">{format!("{} of {}", q.lines_quoted, c.lines.len())}</td>
                    <td class={format!("num {}", mark(c.best_total == Some(q.quote_id)))}>{fmt::money(q.landed, &cur)}{quoted}</td>
                    <td class="num">{fmt::money(q.extra, &cur)}</td>
                    <td class={format!("num {}", mark(c.fastest == Some(q.quote_id)))}>{format!("{} days", q.lead_time_days)}</td>
                    <td class={mark(c.best_payment == Some(q.quote_id))}>{pay}</td>
                    <td class={mark(c.best_validity == Some(q.quote_id))}>{valid}</td>
                    <td class={format!("num {}", mark(c.best_score == Some(q.quote_id)))}>{score}</td>
                </tr>
            }
        })
        .collect_view();

    let award = open.then(|| award_view(d, r, &c, panel));
    view! {
        <section class="extra rfq-compare">
            <h4>"Comparison"<span class="muted">{format!(" · in {cur}, quotes in other currencies at today's rate (their own amounts below); freight and other costs shared by value; the best is marked")}</span></h4>
            <div class="table-wrap">
                <table class="table rfq-table">
                    <thead>
                        <tr>
                            <th>"Vendor"</th><th class="num">"Unit price"</th><th class="num">"Total"</th><th class="num">"Freight share"</th>
                            <th class="num">"Landed / unit"</th><th>"Delivery"</th><th class="num">"Min. qty"</th>
                        </tr>
                    </thead>
                    <tbody>{lines}</tbody>
                </table>
            </div>
            <div class="table-wrap">
                <table class="table rfq-table">
                    <thead>
                        <tr>
                            <th>"Quote"</th><th class="num">"Lines"</th><th class="num">"Landed total"</th><th class="num">"Freight & other"</th>
                            <th class="num">"Lead time"</th><th>"Payment"</th><th>"Valid until"</th><th class="num">"Score"</th>
                        </tr>
                    </thead>
                    <tbody>{summary}</tbody>
                </table>
            </div>
            {award}
        </section>
    }
    .into_any()
}

/// Choose a quote per line, and award.
fn award_view(d: &Database, r: &Rfq, c: &QuoteComparison, panel: Panel) -> AnyView {
    let rid = r.id;
    let best: Vec<Option<Id>> = c.lines.iter().map(|l| l.best_landed).collect();
    let choice = RwSignal::new(best.clone());
    let update = RwSignal::new(false);
    let vendor = |v: Option<Id>| v.map(|v| d.title_of(EntityKind::Vendor, v)).unwrap_or_default();
    let cur = d.settings.currency.clone();

    let selects = c
        .lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let options = l
                .offers
                .iter()
                .filter(|o| o.eligible)
                .map(|o| {
                    let qid = o.quote_id;
                    let label = format!("{} · {}", vendor(o.vendor_id), fmt::money(o.landed_unit, &cur));
                    view! { <option value=qid.to_string() prop:selected=move || choice.with(|c| c.get(i).copied().flatten() == Some(qid))>{label}</option> }
                })
                .collect_view();
            view! {
                <label class="field">
                    <span class="label">{format!("{}. {}", l.line, l.description)}</span>
                    <select on:change=move |ev| {
                        let q = event_target_value(&ev).parse::<Id>().ok();
                        choice.update(|c| {
                            if let Some(x) = c.get_mut(i) {
                                *x = q;
                            }
                        });
                    }>
                        <option value="" prop:selected=move || choice.with(|c| c.get(i).copied().flatten().is_none())>"Not awarded"</option>
                        {options}
                    </select>
                </label>
            }
        })
        .collect_view();

    let all_to = c
        .quotes
        .iter()
        .filter(|q| q.eligible && q.lines_quoted > 0)
        .map(|q| {
            let qid = q.quote_id;
            let lines: Vec<usize> = c.all_to(qid).iter().map(|a| a.line as usize - 1).collect();
            let label = format!("All to {}", q.vendor);
            view! {
                <button class="btn ghost sm" on:click=move |_| {
                    choice.update(|c| {
                        for (i, x) in c.iter_mut().enumerate() {
                            *x = if lines.contains(&i) { Some(qid) } else { None };
                        }
                    });
                }>{label}</button>
            }
        })
        .collect_view();

    let award = move |_| {
        let awards: Vec<RfqAward> =
            choice.get_untracked().iter().enumerate().filter_map(|(i, q)| q.map(|quote_id| RfqAward { line: i as u32 + 1, quote_id })).collect();
        if awards.is_empty() {
            panel.st.toast(false, "Choose a quote for at least one line");
            return;
        }
        panel.run(Command::AwardRfq { id: rid, awards, update_prices: update.get_untracked() });
    };
    view! {
        <div class="rfq-award">
            <h4>"Award"</h4>
            <div class="rfq-award-buttons">
                <button class="btn ghost sm" on:click=move |_| choice.set(best.clone())><Icon name="check"/><span>"Best per line"</span></button>
                {all_to}
            </div>
            <div class="rfq-award-lines">{selects}</div>
            <label class="check">
                <input type="checkbox" prop:checked=move || update.get() on:change=move |ev| update.set(event_target_checked(&ev))/>
                <span>"Update vendor prices with the quoted prices"</span>
            </label>
            <p class="muted small">"One draft purchase order per vendor at the quoted prices. The request closes; the other quotes are declined."</p>
            <button class="btn primary" on:click=award><Icon name="clipboard"/><span>"Award"</span></button>
        </div>
    }
    .into_any()
}

/// The scorecard of a vendor (nothing while there is nothing to go by).
pub(super) fn scorecard_view(d: &Database, vendor: Id) -> AnyView {
    let c = d.vendor_scorecard(vendor);
    if c.orders == 0 && c.rfqs == 0 {
        return view! { <span></span> }.into_any();
    }
    let pct = |x: Option<f64>| x.map_or("–".to_string(), |x| format!("{x:.0} %"));
    let trend = c.price_trend_pct.map_or("–".to_string(), |x| format!("{x:+.1} %"));
    let response = match c.response_days {
        Some(days) => format!("{} of {} answered · {days:.1} days", c.quotes, c.rfqs),
        None if c.rfqs > 0 => format!("0 of {} answered", c.rfqs),
        None => "–".to_string(),
    };
    let rows: Vec<(&'static str, String)> = vec![
        ("On time", format!("{} ({} of {} receipts)", pct(c.on_time_rate), c.on_time, c.receipts)),
        ("Quantity accuracy", pct(c.quantity_accuracy)),
        ("Quality", format!("{} ({} of {} inspections failed)", pct(c.quality), c.failed_inspections, c.inspections)),
        ("Price trend", trend),
        ("Requests for quotation", response),
        ("Orders", format!("{} · {}", c.orders, fmt::money(c.spend, &d.settings.currency))),
    ];
    let list = rows
        .into_iter()
        .map(|(label, value)| view! { <div class="mini-row"><span>{label}</span><strong>{value}</strong></div> })
        .collect_view();
    let score = c.score.map_or("–".to_string(), |s| format!("{s:.0}"));
    view! {
        <section class="extra scorecard">
            <h4>"Scorecard"<span class="muted">{format!(" · score {score} of 100")}</span></h4>
            {list}
        </section>
    }
    .into_any()
}

/// The printed request for quotation, for one vendor at a time (with an
/// e-mail to that vendor).
pub fn print_rfq(id: Id) -> AnyView {
    let st = use_app();
    type Vendor = (Id, String, String, String);
    let data = st.db.with_untracked(|d| {
        d.get::<Rfq>(id).cloned().map(|r| {
            let vendors: Vec<Vendor> = r
                .vendors
                .iter()
                .filter_map(|x| x.vendor_id)
                .filter_map(|v| d.get::<jerp_core::Vendor>(v))
                .map(|v| (v.id, v.name.clone(), [v.address.as_str(), v.city.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(", "), v.email.clone()))
                .collect();
            let lines: Vec<(String, String, f64, String, String)> = r
                .lines
                .iter()
                .map(|l| {
                    let p = l.product_id.and_then(|p| d.get::<jerp_core::Product>(p));
                    let unit = if l.unit.is_empty() { p.map(|p| p.unit.clone()).unwrap_or_default() } else { l.unit.clone() };
                    (p.map(|p| p.sku.clone()).unwrap_or_default(), l.description.clone(), l.quantity, unit, l.needed_on.clone())
                })
                .collect();
            let s = &d.settings;
            (r, vendors, lines, (s.company_name.clone(), s.address.clone(), s.email.clone(), s.phone.clone()))
        })
    });
    let Some((r, vendors, lines, (company, address, email, phone))) = data else {
        return view! { <div class="modal-body">"Not found"</div> }.into_any();
    };
    let chosen = RwSignal::new(vendors.first().map(|v| v.0));
    let vendors = StoredValue::new(vendors);
    let current = move || vendors.with_value(|l| chosen.with(|c| l.iter().find(|v| Some(v.0) == *c).cloned()));
    let number = if r.number.is_empty() { format!("Draft RFQ #{}", r.id) } else { r.number.clone() };

    let options = vendors.with_value(|l| {
        l.iter()
            .map(|(vid, name, _, _)| {
                let vid = *vid;
                view! { <option value=vid.to_string() prop:selected=move || chosen.get() == Some(vid)>{name.clone()}</option> }
            })
            .collect_view()
    });
    let rows = lines
        .into_iter()
        .enumerate()
        .map(|(i, (sku, what, qty, unit, needed))| {
            view! {
                <tr>
                    <td>{i + 1}</td>
                    <td class="mono">{sku}</td>
                    <td>{what}</td>
                    <td class="num">{format!("{} {unit}", fmt::num(qty))}</td>
                    <td>{if needed.is_empty() { String::new() } else { fmt::date(&needed) }}</td>
                    <td class="num rfq-blank"></td>
                    <td class="num rfq-blank"></td>
                </tr>
            }
        })
        .collect_view();

    let subject = format!("Request for quotation {number} from {company}");
    let mail_number = number.clone();
    let due = r.due_date.clone();
    let company_mail = company.clone();
    let mailto = move || {
        let Some((_, name, _, to)) = current() else { return String::new() };
        let mut body = format!("Dear {name},\n\nplease quote your prices, lead times and terms for request for quotation {mail_number}");
        if !due.is_empty() {
            body.push_str(&format!(" by {}", fmt::date(&due)));
        }
        body.push_str(&format!(". The request is attached.\n\nKind regards\n{company_mail}"));
        let enc = |x: &str| String::from(js_sys::encode_uri_component(x));
        format!("mailto:{}?subject={}&body={}", enc(&to).replace("%40", "@"), enc(&subject), enc(&body))
    };
    let has_mail = move || current().is_some_and(|v| !v.3.is_empty());

    view! {
        <div class="modal-foot no-print rfq-print-choose">
            <label class="field">
                <span class="label">"For vendor"</span>
                <select on:change=move |ev| chosen.set(event_target_value(&ev).parse::<Id>().ok())>{options}</select>
            </label>
        </div>
        <div class="print-area doc">
            <div class={head_class()}>
                <div class="doc-brand">
                    <DocLogo/>
                    <div>
                        <strong>{company}</strong>
                        <span>{address}</span>
                        <span>{[email, phone].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")}</span>
                    </div>
                </div>
                <div class="doc-title"><h2>"Request for quotation"</h2><span class="doc-number">{number.clone()}</span></div>
            </div>
            <div class="doc-meta">
                <div>
                    <span class="eyebrow">"Vendor"</span>
                    <strong>{move || current().map(|v| v.1).unwrap_or_default()}</strong>
                    <span>{move || current().map(|v| v.2).unwrap_or_default()}</span>
                </div>
                <div class="doc-dates">
                    <div><span class="eyebrow">"Date"</span><strong>{fmt::date(&r.date)}</strong></div>
                    {(!r.due_date.is_empty()).then(|| view! { <div><span class="eyebrow">"Please answer by"</span><strong>{fmt::date(&r.due_date)}</strong></div> })}
                </div>
            </div>
            <p>"Please quote for the items below: your net price per unit, the lead time, the smallest quantity you sell at that price, freight and other costs, your payment terms and how long the quote is valid."</p>
            <table class="table doc-lines">
                <thead>
                    <tr>
                        <th>"#"</th><th>"SKU"</th><th>"Item"</th><th class="num">"Quantity"</th><th>"Needed by"</th>
                        <th class="num">"Unit price"</th><th class="num">"Lead time"</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
            {(!r.notes.is_empty()).then(|| view! { <p class="doc-notes">{r.notes.clone()}</p> })}
        </div>
        <div class="modal-foot no-print">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Close"</button>
            {move || {
                let href = mailto.clone();
                has_mail().then(move || view! {
                    <a class="btn ghost" href=href target="_blank" rel="noopener"><Icon name="send"/><span>"E-mail"</span></a>
                })
            }}
            <button class="btn primary" on:click=move |_| api::print()><Icon name="printer"/><span>"Print / PDF"</span></button>
        </div>
    }
    .into_any()
}
