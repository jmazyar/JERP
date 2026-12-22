//! The customer portal (company server): what a contact of a customer sees
//! after signing in, instead of the staff app. The data holds only their
//! company's documents (the engine builds it, see `jerp_core::portal`), so
//! everything here simply lists what it gets. Staff invite contacts and see
//! the portal's answers from the customer's and the quotation's record
//! ([`portal_access`], [`quote_answer`]).

use std::sync::Arc;

use jerp_core::portal::awaits_answer;
use jerp_core::{totals, Command, Customer, Database, EntityKind, Id, Invoice, InvoiceStatus, Module, OrderStatus, PortalAction, ReturnStatus, SalesOrder, ShipStatus};
use leptos::prelude::*;

use crate::api;
use crate::branding::CompanyMark;
use crate::components::Empty;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, AppState, Modal};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Overview,
    Quotes,
    Orders,
    Invoices,
    Requests,
    Account,
}

const TABS: [(Tab, &str, &str); 6] = [
    (Tab::Overview, "Overview", "home"),
    (Tab::Quotes, "Quotations", "file-text"),
    (Tab::Orders, "Orders & deliveries", "truck"),
    (Tab::Invoices, "Invoices", "receipt"),
    (Tab::Requests, "Requests", "headset"),
    (Tab::Account, "Account", "user"),
];

/// A text of an overview card, read when it changes.
type Text = Box<dyn Fn() -> String + Send + Sync>;

fn print(st: AppState, kind: EntityKind, id: Id) {
    st.modal.set(Some(Modal::PrintDoc { kind, id }));
}

/// The portal: the company's name and logo, tabs, and the signed-in person.
#[component]
pub fn Portal() -> impl IntoView {
    let st = use_app();
    let tab = RwSignal::new(Tab::Overview);
    let company = Memo::new(move |_| st.db.with(|d| d.settings.company_name.clone()));
    let customer = Memo::new(move |_| st.db.with(|d| d.customers.first().map(|c| c.name.clone()).unwrap_or_default()));
    let name = Memo::new(move |_| st.user.with(|u| u.as_ref().map(|u| if u.full_name.trim().is_empty() { u.username.clone() } else { u.full_name.clone() }).unwrap_or_default()));
    let tabs = TABS
        .into_iter()
        .map(|(t, label, icon)| {
            view! {
                <button role="tab" class=move || if tab.get() == t { "portal-tab active" } else { "portal-tab" }
                    aria-selected=move || (tab.get() == t).to_string() on:click=move |_| tab.set(t)>
                    <Icon name=icon/><span>{label}</span>
                </button>
            }
        })
        .collect_view();
    view! {
        <div class="portal">
            <header class="portal-head">
                <div class="portal-brand">
                    <CompanyMark size=40/>
                    <div class="portal-brand-text">
                        <strong>{move || company.get()}</strong>
                        <span class="muted small">"Customer portal"</span>
                    </div>
                </div>
                <div class="portal-who">
                    <span class="portal-who-text">
                        <strong>{move || name.get()}</strong>
                        <span class="muted small">{move || customer.get()}</span>
                    </span>
                    <button class="icon-btn" title="Toggle dark mode" aria-label="Toggle dark mode" on:click=move |_| crate::prefs::toggle_dark(st)>
                        {move || if st.dark.get() { view! { <Icon name="sun"/> }.into_any() } else { view! { <Icon name="moon"/> }.into_any() }}
                    </button>
                    <button class="btn ghost" on:click=move |_| st.leave(move || st.logout())><Icon name="logout"/><span>"Sign out"</span></button>
                </div>
            </header>
            <nav class="portal-tabs" role="tablist" aria-label="Customer portal">{tabs}</nav>
            <main class="portal-body">{move || match tab.get() {
                Tab::Overview => overview(tab),
                Tab::Quotes => quotes(),
                Tab::Orders => orders(),
                Tab::Invoices => invoices(),
                Tab::Requests => requests(),
                Tab::Account => account(),
            }}</main>
        </div>
    }
}

// ───────────────────────────── overview ─────────────────────────────

fn overview(tab: RwSignal<Tab>) -> AnyView {
    let st = use_app();
    let today = api::today();
    let summary = Memo::new(move |_| st.db.with(|d| d.customers.first().map(|c| d.portal_summary(c.id, &today)).unwrap_or_default()));
    // In the customer's currency, as the summary adds them up.
    let money = move |x: f64| summary.with(|s| fmt::money(x, &s.currency));
    // Their salesperson: name and e-mail.
    let contact = Memo::new(move |_| {
        let me = st.my_id();
        st.db.with(|d| {
            let owner = d.customers.first().and_then(|c| c.owner_id);
            d.users.iter().find(|u| Some(u.id) == owner && Some(u.id) != me).map(|u| (u.full_name.clone(), u.email.clone()))
        })
    });
    let card = move |title: &'static str, icon: &'static str, to: Tab, value: Text, note: Text| {
        view! {
            <button class="portal-card" on:click=move |_| tab.set(to)>
                <span class="portal-card-icon"><Icon name=icon/></span>
                <span class="muted small">{title}</span>
                <strong class="portal-card-value">{move || value()}</strong>
                <span class="small">{move || note()}</span>
            </button>
        }
    };
    view! {
        <div class="portal-page">
            <h2>"Overview"</h2>
            <div class="portal-cards">
                {card("Outstanding balance", "wallet", Tab::Invoices,
                    Box::new(move || money(summary.with(|s| s.balance))),
                    Box::new(move || summary.with(|s| match s.overdue_invoices {
                        0 => "Nothing overdue".to_string(),
                        n => format!("{} overdue ({n} invoice(s))", fmt::money(s.overdue, &s.currency)),
                    })))}
                {card("Quotations to answer", "file-text", Tab::Quotes,
                    Box::new(move || summary.with(|s| s.open_quotes.to_string())),
                    Box::new(|| "Accept or decline them online".to_string()))}
                {card("Orders in progress", "truck", Tab::Orders,
                    Box::new(move || summary.with(|s| s.orders_in_progress.to_string())),
                    Box::new(|| "Confirmed, not delivered and invoiced yet".to_string()))}
                {card("Open requests", "headset", Tab::Requests,
                    Box::new(move || summary.with(|s| s.open_requests.to_string())),
                    Box::new(|| "Service requests and returns".to_string()))}
            </div>
            {move || contact.get().map(|(name, email)| view! {
                <div class="card portal-contact">
                    <span class="muted small">"Your contact"</span>
                    <strong>{name}</strong>
                    {(!email.is_empty()).then(|| view! { <a href=format!("mailto:{email}")>{email.clone()}</a> })}
                </div>
            })}
        </div>
    }
    .into_any()
}

// ───────────────────────────── quotations ─────────────────────────────

#[derive(Clone, PartialEq)]
struct Quote {
    id: Id,
    number: String,
    date: String,
    valid_until: String,
    total: f64,
    currency: String,
    status: &'static str,
    detail: String,
    open: bool,
}

/// Where a quotation stands, for the customer.
fn quote_state(o: &SalesOrder, today: &str) -> (&'static str, String) {
    let late = !o.valid_until.is_empty() && o.valid_until.as_str() < today;
    match o.status {
        OrderStatus::Quotation if !o.accepted_at.is_empty() => {
            ("Accepted", format!("Signed by {} on {}. We confirm the order shortly.", o.signed_name, fmt::datetime(&o.accepted_at)))
        }
        OrderStatus::Quotation if late => ("Expired", "Ask us for a new one.".to_string()),
        OrderStatus::Quotation => ("Awaiting your answer", String::new()),
        OrderStatus::Expired => ("Expired", "Ask us for a new one.".to_string()),
        OrderStatus::Superseded => ("Replaced", "A newer version replaces this one.".to_string()),
        OrderStatus::Cancelled if !o.declined_at.is_empty() => ("Declined", o.decline_reason.clone()),
        OrderStatus::Cancelled => ("Withdrawn", String::new()),
        OrderStatus::Confirmed | OrderStatus::Delivered | OrderStatus::Invoiced => ("Ordered", String::new()),
    }
}

fn quotes() -> AnyView {
    let st = use_app();
    let today = api::today();
    let list = Memo::new(move |_| {
        st.db.with(|d| {
            let mut v: Vec<Quote> = d
                .sales_orders
                .iter()
                .filter(|o| !matches!(o.status, OrderStatus::Confirmed | OrderStatus::Delivered | OrderStatus::Invoiced))
                .map(|o| {
                    let (status, detail) = quote_state(o, &today);
                    let late = !o.valid_until.is_empty() && o.valid_until.as_str() < today.as_str();
                    Quote {
                        id: o.id,
                        number: o.number.clone(),
                        date: o.date.clone(),
                        valid_until: o.valid_until.clone(),
                        total: totals(&o.lines).2,
                        currency: d.currency_of(&o.currency).to_string(),
                        status,
                        detail,
                        open: awaits_answer(o) && !late,
                    }
                })
                .collect();
            v.reverse();
            v
        })
    });
    // The quotation being answered: its id, number and whether it is accepted.
    let answering = RwSignal::new(None::<(Id, String, bool)>);
    let signed = RwSignal::new(String::new());
    let po = RwSignal::new(String::new());
    let reason = RwSignal::new(String::new());
    let rows = move || {
        let items = list.get();
        if items.is_empty() {
            return view! { <Empty icon="file-text" title="No quotations" text="Quotations we prepare for you appear here."/> }.into_any();
        }
        items
            .into_iter()
            .map(|q| {
                let Quote { id, number, date, valid_until, total, currency, status, detail, open } = q;
                let (accept_no, decline_no) = (number.clone(), number.clone());
                let until = if valid_until.is_empty() { String::new() } else { format!(" · valid until {}", fmt::date(&valid_until)) };
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main">
                            <strong>{number}</strong>
                            <span class="muted small">{format!("{}{until}", fmt::date(&date))}</span>
                            {(!detail.is_empty()).then(|| view! { <span class="small">{detail}</span> })}
                        </div>
                        <span class="portal-amount">{fmt::money(total, &currency)}</span>
                        <span class={fmt::badge_class(status)}>{status}</span>
                        <div class="portal-row-actions">
                            <button class="btn ghost sm" on:click=move |_| print(st, EntityKind::SalesOrder, id)><Icon name="printer"/><span>"View"</span></button>
                            {open.then(|| view! {
                                <button class="btn primary sm" on:click=move |_| answering.set(Some((id, accept_no.clone(), true)))><Icon name="check"/><span>"Accept"</span></button>
                                <button class="btn ghost sm" on:click=move |_| answering.set(Some((id, decline_no.clone(), false)))><Icon name="x"/><span>"Decline"</span></button>
                            })}
                        </div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    let form = move || {
        answering.get().map(|(id, number, accept)| {
            let submit = move |ev: leptos::ev::SubmitEvent| {
                ev.prevent_default();
                let action = if accept {
                    PortalAction::AcceptQuote { id, signed_name: signed.get_untracked(), po_reference: po.get_untracked() }
                } else {
                    PortalAction::DeclineQuote { id, reason: reason.get_untracked() }
                };
                st.run(Command::Portal { action }, move |_| {
                    let _ = answering.try_set(None);
                    let _ = signed.try_set(String::new());
                    let _ = po.try_set(String::new());
                    let _ = reason.try_set(String::new());
                });
            };
            let fields = if accept {
                view! {
                    <label class="field">
                        <span class="label">"Your full name (your signature)"</span>
                        <input type="text" required autocomplete="name" prop:value=move || signed.get() on:input=move |ev| signed.set(event_target_value(&ev))/>
                    </label>
                    <label class="field">
                        <span class="label">"Your order number (optional)"</span>
                        <input type="text" prop:value=move || po.get() on:input=move |ev| po.set(event_target_value(&ev))/>
                    </label>
                    <p class="muted small">"By typing your name you accept this quotation as shown, on behalf of your company. We then confirm the order."</p>
                }
                .into_any()
            } else {
                view! {
                    <label class="field">
                        <span class="label">"Why do you decline?"</span>
                        <textarea rows="3" required prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))></textarea>
                    </label>
                }
                .into_any()
            };
            view! {
                <form class="card portal-form" on:submit=submit>
                    <h3>{if accept { format!("Accept quotation {number}") } else { format!("Decline quotation {number}") }}</h3>
                    {fields}
                    <div class="portal-form-foot">
                        <button type="button" class="btn ghost" on:click=move |_| answering.set(None)>"Cancel"</button>
                        <button type="submit" class="btn primary">{if accept { "Accept and sign" } else { "Decline quotation" }}</button>
                    </div>
                </form>
            }
        })
    };
    view! {
        <div class="portal-page">
            <h2>"Quotations"</h2>
            {form}
            <div class="card portal-list">{rows}</div>
        </div>
    }
    .into_any()
}

// ───────────────────────────── orders and deliveries ─────────────────────────────

#[derive(Clone, PartialEq)]
struct OrderRow {
    id: Id,
    number: String,
    date: String,
    delivery: String,
    reference: String,
    total: f64,
    currency: String,
    status: &'static str,
}

#[derive(Clone, PartialEq)]
struct DeliveryRow {
    id: Id,
    number: String,
    date: String,
    order: String,
    status: &'static str,
    tracking: String,
}

fn orders() -> AnyView {
    let st = use_app();
    let data = Memo::new(move |_| {
        st.db.with(|d| {
            let mut orders: Vec<OrderRow> = d
                .sales_orders
                .iter()
                .filter(|o| matches!(o.status, OrderStatus::Confirmed | OrderStatus::Delivered | OrderStatus::Invoiced))
                .map(|o| OrderRow {
                    id: o.id,
                    number: o.number.clone(),
                    date: o.date.clone(),
                    delivery: o.delivery_date.clone(),
                    reference: o.customer_reference.clone(),
                    total: totals(&o.lines).2,
                    currency: d.currency_of(&o.currency).to_string(),
                    status: match o.status {
                        OrderStatus::Delivered => "Delivered",
                        OrderStatus::Invoiced => "Invoiced",
                        _ => "In progress",
                    },
                })
                .collect();
            orders.reverse();
            let mut deliveries: Vec<DeliveryRow> = d
                .deliveries
                .iter()
                .map(|x| DeliveryRow {
                    id: x.id,
                    number: x.number.clone(),
                    date: x.date.clone(),
                    order: x.sales_order_id.map(|o| d.title_of(EntityKind::SalesOrder, o)).unwrap_or_default(),
                    status: match x.status {
                        ShipStatus::Done => "Shipped",
                        ShipStatus::Draft => "Being prepared",
                        ShipStatus::Cancelled => "Cancelled",
                    },
                    tracking: [x.carrier.trim(), x.tracking_number.trim()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · "),
                })
                .collect();
            deliveries.reverse();
            (orders, deliveries)
        })
    });
    let order_rows = move || {
        let list = data.with(|(o, _)| o.clone());
        if list.is_empty() {
            return view! { <Empty icon="cart" title="No orders yet" text="Your confirmed orders appear here."/> }.into_any();
        }
        list.into_iter()
            .map(|o| {
                let OrderRow { id, number, date, delivery, reference, total, currency, status } = o;
                let mut meta = fmt::date(&date);
                if !delivery.is_empty() {
                    meta.push_str(&format!(" · delivery {}", fmt::date(&delivery)));
                }
                if !reference.is_empty() {
                    meta.push_str(&format!(" · your reference {reference}"));
                }
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main"><strong>{number}</strong><span class="muted small">{meta}</span></div>
                        <span class="portal-amount">{fmt::money(total, &currency)}</span>
                        <span class={fmt::badge_class(status)}>{status}</span>
                        <div class="portal-row-actions">
                            <button class="btn ghost sm" on:click=move |_| print(st, EntityKind::SalesOrder, id)><Icon name="printer"/><span>"Confirmation"</span></button>
                        </div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    let delivery_rows = move || {
        let list = data.with(|(_, x)| x.clone());
        if list.is_empty() {
            return view! { <p class="muted pad">"No deliveries yet."</p> }.into_any();
        }
        list.into_iter()
            .map(|x| {
                let DeliveryRow { id, number, date, order, status, tracking } = x;
                let meta = [fmt::date(&date), order, tracking].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main"><strong>{number}</strong><span class="muted small">{meta}</span></div>
                        <span class={fmt::badge_class(status)}>{status}</span>
                        <div class="portal-row-actions">
                            <button class="btn ghost sm" on:click=move |_| print(st, EntityKind::Delivery, id)><Icon name="printer"/><span>"Delivery note"</span></button>
                        </div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="portal-page">
            <h2>"Orders"</h2>
            <div class="card portal-list">{order_rows}</div>
            <h2>"Deliveries"</h2>
            <div class="card portal-list">{delivery_rows}</div>
        </div>
    }
    .into_any()
}

// ───────────────────────────── invoices ─────────────────────────────

#[derive(Clone, PartialEq)]
struct InvoiceRow {
    id: Id,
    number: String,
    date: String,
    due: String,
    total: f64,
    open: f64,
    /// Its currency.
    currency: String,
    status: &'static str,
    /// Lines with goods that can be sent back: position, text, quantity.
    goods: Vec<(u32, String, f64)>,
}

#[derive(Clone, PartialEq)]
struct CreditRow {
    id: Id,
    number: String,
    date: String,
    total: f64,
    currency: String,
}

#[derive(Clone, PartialEq)]
struct PaymentRow {
    date: String,
    invoice: String,
    amount: f64,
    currency: String,
}

fn invoices() -> AnyView {
    let st = use_app();
    let today = api::today();
    let data = Memo::new(move |_| {
        st.db.with(|d| {
            let mut list: Vec<InvoiceRow> = d
                .invoices
                .iter()
                .map(|i| {
                    let open = i.open_amount();
                    let status = match i.status {
                        InvoiceStatus::Cancelled => "Credited",
                        _ if open <= 0.0 => "Paid",
                        _ if !i.due_date.is_empty() && i.due_date.as_str() < today.as_str() => "Overdue",
                        InvoiceStatus::Partial => "Partly paid",
                        _ => "Open",
                    };
                    let goods = match i.status {
                        InvoiceStatus::Cancelled => Vec::new(),
                        _ => i
                            .lines
                            .iter()
                            .enumerate()
                            .filter(|(_, l)| l.product_id.is_some() && l.quantity > 0.0)
                            .map(|(n, l)| (n as u32, l.description.clone(), l.quantity))
                            .collect(),
                    };
                    InvoiceRow {
                        id: i.id,
                        number: i.number.clone(),
                        date: i.date.clone(),
                        due: i.due_date.clone(),
                        total: i.total(),
                        open,
                        currency: d.currency_of(&i.currency).to_string(),
                        status,
                        goods,
                    }
                })
                .collect();
            list.reverse();
            let mut credits: Vec<CreditRow> = d
                .return_orders
                .iter()
                .filter(|r| r.status == ReturnStatus::Credited)
                .map(|r| {
                    // In the currency of the invoice it credits.
                    let currency = match r.invoice_id.and_then(|i| d.get::<Invoice>(i)) {
                        Some(i) => d.currency_of(&i.currency).to_string(),
                        None => d.currency_of(&d.customer_currency(r.customer_id)).to_string(),
                    };
                    CreditRow { id: r.id, number: r.credit_number.clone(), date: r.date.clone(), total: d.credited_amounts(r).2, currency }
                })
                .collect();
            credits.reverse();
            let mut payments: Vec<PaymentRow> = d
                .payments
                .iter()
                .map(|p| PaymentRow {
                    date: p.date.clone(),
                    invoice: p.invoice_id.map(|i| d.title_of(EntityKind::Invoice, i)).unwrap_or_default(),
                    amount: p.amount,
                    currency: d.currency_of(&p.currency).to_string(),
                })
                .collect();
            payments.reverse();
            (list, credits, payments)
        })
    });
    let bank = Memo::new(move |_| st.db.with(|d| (d.settings.bank_iban.trim().to_string(), d.settings.bank_bic.trim().to_string())));
    // Sending goods back: the invoice, the line, how many and why.
    let returning = RwSignal::new(None::<Id>);
    let line = RwSignal::new(0u32);
    let quantity = RwSignal::new(String::from("1"));
    let why = RwSignal::new(String::new());
    let rows = move || {
        let list = data.with(|(l, _, _)| l.clone());
        if list.is_empty() {
            return view! { <Empty icon="receipt" title="No invoices yet" text="Your invoices appear here once they are issued."/> }.into_any();
        }
        list.into_iter()
            .map(|i| {
                let InvoiceRow { id, number, date, due, total, open, currency, status, goods } = i;
                let first = goods.first().map(|g| g.0);
                let meta = if due.is_empty() { fmt::date(&date) } else { format!("{} · due {}", fmt::date(&date), fmt::date(&due)) };
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main">
                            <strong>{number}</strong>
                            <span class="muted small">{meta}</span>
                            {(open > 0.0 && open < total).then(|| view! { <span class="small">{format!("Still open: {}", fmt::money(open, &currency))}</span> })}
                        </div>
                        <span class="portal-amount">{fmt::money(total, &currency)}</span>
                        <span class={fmt::badge_class(status)}>{status}</span>
                        <div class="portal-row-actions">
                            <button class="btn ghost sm" on:click=move |_| print(st, EntityKind::Invoice, id)><Icon name="printer"/><span>"View / PDF"</span></button>
                            {first.map(|n| view! {
                                <button class="btn ghost sm" on:click=move |_| { line.set(n); quantity.set("1".into()); why.set(String::new()); returning.set(Some(id)); }>
                                    <Icon name="rotate"/><span>"Return goods"</span>
                                </button>
                            })}
                        </div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    let return_form = move || {
        returning.get().map(|invoice_id| {
            let (number, goods) = data.with_untracked(|(l, _, _)| {
                l.iter().find(|i| i.id == invoice_id).map(|i| (i.number.clone(), i.goods.clone())).unwrap_or_default()
            });
            let options = goods
                .iter()
                .map(|(n, text, qty)| {
                    let n = *n;
                    view! { <option value=n.to_string() prop:selected=move || line.get() == n>{format!("{text} ({} invoiced)", fmt::num(*qty))}</option> }
                })
                .collect_view();
            let submit = move |ev: leptos::ev::SubmitEvent| {
                ev.prevent_default();
                let Ok(q) = quantity.get_untracked().trim().replace(',', ".").parse::<f64>() else {
                    st.toast(false, "Enter how many you send back");
                    return;
                };
                let action = PortalAction::RequestReturn { invoice_id, line: line.get_untracked(), quantity: q, reason: why.get_untracked() };
                st.run(Command::Portal { action }, move |_| {
                    let _ = returning.try_set(None);
                });
            };
            view! {
                <form class="card portal-form" on:submit=submit>
                    <h3>{format!("Return goods of invoice {number}")}</h3>
                    <label class="field">
                        <span class="label">"What"</span>
                        <select on:change=move |ev| line.set(event_target_value(&ev).parse::<u32>().unwrap_or(0))>{options}</select>
                    </label>
                    <label class="field">
                        <span class="label">"How many"</span>
                        <input type="number" min="0" step="any" inputmode="decimal" required prop:value=move || quantity.get() on:input=move |ev| quantity.set(event_target_value(&ev))/>
                    </label>
                    <label class="field">
                        <span class="label">"Why (optional)"</span>
                        <textarea rows="2" prop:value=move || why.get() on:input=move |ev| why.set(event_target_value(&ev))></textarea>
                    </label>
                    <p class="muted small">"We check your request and tell you where to send the goods. The credit follows once they are back."</p>
                    <div class="portal-form-foot">
                        <button type="button" class="btn ghost" on:click=move |_| returning.set(None)>"Cancel"</button>
                        <button type="submit" class="btn primary">"Request return"</button>
                    </div>
                </form>
            }
        })
    };
    let credits = move || {
        let list = data.with(|(_, c, _)| c.clone());
        (!list.is_empty()).then(|| {
            let items = list
                .into_iter()
                .map(|c| {
                    let CreditRow { id, number, date, total, currency } = c;
                    view! {
                        <div class="portal-row">
                            <div class="portal-row-main"><strong>{number}</strong><span class="muted small">{fmt::date(&date)}</span></div>
                            <span class="portal-amount">{fmt::money(total, &currency)}</span>
                            <div class="portal-row-actions">
                                <button class="btn ghost sm" on:click=move |_| print(st, EntityKind::ReturnOrder, id)><Icon name="printer"/><span>"View / PDF"</span></button>
                            </div>
                        </div>
                    }
                })
                .collect_view();
            view! { <h2>"Credit notes"</h2><div class="card portal-list">{items}</div> }
        })
    };
    let payments = move || {
        let list = data.with(|(_, _, p)| p.clone());
        (!list.is_empty()).then(|| {
            let items = list
                .into_iter()
                .map(|p| {
                    let PaymentRow { date, invoice, amount, currency } = p;
                    view! {
                        <div class="portal-row">
                            <div class="portal-row-main"><strong>{fmt::date(&date)}</strong><span class="muted small">{invoice}</span></div>
                            <span class="portal-amount">{fmt::money(amount, &currency)}</span>
                        </div>
                    }
                })
                .collect_view();
            view! { <h2>"Payments received"</h2><div class="card portal-list">{items}</div> }
        })
    };
    let pay_to = move || {
        let (iban, bic) = bank.get();
        (!iban.is_empty()).then(|| {
            let bic = if bic.is_empty() { String::new() } else { format!(" · BIC {bic}") };
            view! {
                <div class="card portal-bank">
                    <Icon name="landmark"/>
                    <span>"Please pay by bank transfer to IBAN " <strong>{iban}</strong>{bic}", quoting the invoice number."</span>
                </div>
            }
        })
    };
    view! {
        <div class="portal-page">
            <h2>"Invoices"</h2>
            {pay_to}
            {return_form}
            <div class="card portal-list">{rows}</div>
            {credits}
            {payments}
        </div>
    }
    .into_any()
}

// ───────────────────────────── requests ─────────────────────────────

#[derive(Clone, PartialEq)]
struct RequestRow {
    number: String,
    subject: String,
    date: String,
    status: String,
    badge: &'static str,
    answer: String,
}

fn requests() -> AnyView {
    let st = use_app();
    let list = Memo::new(move |_| {
        st.db.with(|d| {
            let mut v: Vec<RequestRow> = d
                .cases
                .iter()
                .map(|c| RequestRow {
                    number: c.number.clone(),
                    subject: c.subject.clone(),
                    date: c.opened_on.clone(),
                    status: fmt::humanize(c.status.as_str()),
                    badge: fmt::badge_class(c.status.as_str()),
                    answer: if c.is_open() { String::new() } else { c.resolution.clone() },
                })
                .collect();
            v.extend(d.return_orders.iter().map(|r| RequestRow {
                number: r.number.clone(),
                subject: format!("Return of goods{}", r.invoice_id.map(|i| format!(" of invoice {}", d.title_of(EntityKind::Invoice, i))).unwrap_or_default()),
                date: r.date.clone(),
                status: match r.status {
                    ReturnStatus::Draft => "Requested",
                    ReturnStatus::Received => "Goods received",
                    ReturnStatus::Credited => "Credited",
                    ReturnStatus::Cancelled => "Declined",
                }
                .to_string(),
                badge: fmt::badge_class(r.status.as_str()),
                answer: String::new(),
            }));
            v.sort_by_key(|r| std::cmp::Reverse(r.date.clone()));
            v
        })
    });
    let subject = RwSignal::new(String::new());
    let text = RwSignal::new(String::new());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let action = PortalAction::OpenCase { subject: subject.get_untracked(), description: text.get_untracked() };
        st.run(Command::Portal { action }, move |_| {
            let _ = subject.try_set(String::new());
            let _ = text.try_set(String::new());
        });
    };
    let rows = move || {
        let items = list.get();
        if items.is_empty() {
            return view! { <p class="muted pad">"No requests yet."</p> }.into_any();
        }
        items
            .into_iter()
            .map(|r| {
                let RequestRow { number, subject, date, status, badge, answer } = r;
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main">
                            <strong>{subject}</strong>
                            <span class="muted small">{format!("{number} · {}", fmt::date(&date))}</span>
                            {(!answer.is_empty()).then(|| view! { <span class="small">{answer}</span> })}
                        </div>
                        <span class=badge>{status}</span>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="portal-page">
            <h2>"Requests"</h2>
            <form class="card portal-form" on:submit=submit>
                <h3>"New request"</h3>
                <label class="field">
                    <span class="label">"Subject"</span>
                    <input type="text" required prop:value=move || subject.get() on:input=move |ev| subject.set(event_target_value(&ev))/>
                </label>
                <label class="field">
                    <span class="label">"Description"</span>
                    <textarea rows="4" prop:value=move || text.get() on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                </label>
                <div class="portal-form-foot">
                    <button type="submit" class="btn primary"><Icon name="send"/><span>"Send request"</span></button>
                </div>
            </form>
            <div class="card portal-list">{rows}</div>
        </div>
    }
    .into_any()
}

// ───────────────────────────── account ─────────────────────────────

fn account() -> AnyView {
    let st = use_app();
    let me = st.user.get_untracked();
    let (user_id, username, full_name, email) = me.map(|u| (u.id, u.username, u.full_name, u.email)).unwrap_or_default();
    let company = st.db.with_untracked(|d| {
        d.customers.first().map(|c| {
            let place = format!("{} {}", c.city, c.country).trim().to_string();
            let mut lines = vec![c.name.clone()];
            lines.extend([c.address.clone(), place, c.email.clone(), c.phone.clone()].into_iter().filter(|x| !x.trim().is_empty()));
            if !c.number.is_empty() {
                lines.push(format!("Customer number {}", c.number));
            }
            lines
        })
    });
    let change_password = {
        let name = username.clone();
        move |_: leptos::ev::MouseEvent| st.modal.set(Some(Modal::Password { user_id, name: name.clone(), base: api::rev(), refresh: None }))
    };
    let phone = RwSignal::new(String::new());
    let mail = RwSignal::new(String::new());
    let address = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let action = PortalAction::ChangeDetails { phone: phone.get_untracked(), email: mail.get_untracked(), address: address.get_untracked(), note: note.get_untracked() };
        st.run(Command::Portal { action }, move |_| {
            for s in [phone, mail, address, note] {
                let _ = s.try_set(String::new());
            }
        });
    };
    view! {
        <div class="portal-page">
            <h2>"Account"</h2>
            <div class="portal-cards">
                <div class="card portal-contact">
                    <span class="muted small">"You"</span>
                    <strong>{if full_name.trim().is_empty() { username.clone() } else { full_name }}</strong>
                    <span class="small">{email}</span>
                    <span class="muted small">{format!("Username: {username}")}</span>
                    <div class="portal-row-actions">
                        <button class="btn ghost sm" on:click=change_password><Icon name="key"/><span>"Change password"</span></button>
                        <button class="btn ghost sm" on:click=move |_| st.modal.set(Some(Modal::Preferences))><Icon name="settings"/><span>"Preferences"</span></button>
                        {api::is_server().then(|| view! {
                            <button class="btn ghost sm" on:click=move |_| st.modal.set(Some(Modal::TwoFactor))><Icon name="shield-check"/><span>"Two-factor sign-in"</span></button>
                        })}
                    </div>
                </div>
                {company.map(|lines| view! {
                    <div class="card portal-contact">
                        <span class="muted small">"Your company"</span>
                        {lines.into_iter().map(|l| view! { <span class="small">{l}</span> }).collect_view()}
                    </div>
                })}
            </div>
            <form class="card portal-form" on:submit=submit>
                <h3>"Our details changed"</h3>
                <p class="muted small">"Tell us your new phone number, e-mail address or delivery address. We update our records and confirm it."</p>
                <label class="field"><span class="label">"Phone"</span>
                    <input type="tel" prop:value=move || phone.get() on:input=move |ev| phone.set(event_target_value(&ev))/></label>
                <label class="field"><span class="label">"E-mail"</span>
                    <input type="email" prop:value=move || mail.get() on:input=move |ev| mail.set(event_target_value(&ev))/></label>
                <label class="field"><span class="label">"Delivery address"</span>
                    <textarea rows="3" prop:value=move || address.get() on:input=move |ev| address.set(event_target_value(&ev))></textarea></label>
                <label class="field"><span class="label">"Anything else"</span>
                    <textarea rows="2" prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))></textarea></label>
                <div class="portal-form-foot">
                    <button type="submit" class="btn primary"><Icon name="send"/><span>"Send"</span></button>
                </div>
            </form>
        </div>
    }
    .into_any()
}

// ───────────────────────────── staff side ─────────────────────────────

/// Ask the company server for a portal account's link to choose a password:
/// e-mailed to them, or (without e-mail) shown to pass on.
fn send_link(st: AppState, user_id: Id, name: String) {
    leptos::task::spawn_local(async move {
        match api::admin("portal_link", &[("user_id", user_id.to_string())]).await {
            Ok(text) => {
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                if v["mailed"].as_bool().unwrap_or(false) {
                    st.toast(true, format!("The invitation is on its way to {}", v["email"].as_str().unwrap_or("")));
                    return;
                }
                let link = v["link"].as_str().unwrap_or("").to_string();
                // Without a public address the server sends only the path.
                let link = if link.starts_with('/') { format!("{}{link}", window().location().origin().unwrap_or_default()) } else { link };
                st.modal.set(Some(Modal::Ask {
                    title: "Pass on this link".into(),
                    message: format!(
                        "E-mail is not set up on the server, so send {name} this link yourself. It works once, for 7 days; with it they choose their password and sign in. Nobody else should get it.\n\n{link}"
                    ),
                    confirm: "Done".into(),
                    danger: false,
                    action: Arc::new(|| ()),
                }));
            }
            Err(e) => st.fail(e),
        }
    });
}

/// Staff: the customer's portal accounts, and inviting a contact. Only on a
/// company server, where customers can sign in.
pub fn portal_access(d: &Database, customer: Id) -> AnyView {
    let st = use_app();
    let staff = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role.can(Module::Sales)));
    if !staff || d.get::<Customer>(customer).is_none() {
        return view! { <span></span> }.into_any();
    }
    if !api::is_server() {
        return view! {
            <section class="extra">
                <h4>"Customer portal"</h4>
                <p class="muted small">"Customers sign in to the customer portal on a company server. Run JERP on your company server to invite their contacts."</p>
                <button class="btn ghost sm" disabled=true><Icon name="globe"/><span>"Invite to portal"</span></button>
            </section>
        }
        .into_any();
    }
    // The accounts follow the data, so switching one on or off (here or by a
    // colleague) shows at once.
    let accounts = Memo::new(move |_| {
        st.db.with(|d| {
            d.portal_accounts(customer)
                .into_iter()
                .map(|u| (u.id, if u.full_name.is_empty() { u.username.clone() } else { u.full_name.clone() }, u.username.clone(), u.active))
                .collect::<Vec<_>>()
        })
    });
    let contacts: Vec<(Id, String, String)> = d.contacts.iter().filter(|c| c.customer_id == Some(customer)).map(|c| (c.id, c.full_name(), c.email.clone())).collect();
    let inviting = RwSignal::new(false);
    let contact = RwSignal::new(None::<Id>);
    let name = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let rows = move || {
        accounts
            .get()
            .into_iter()
            .map(|(id, full, username, active)| {
                let again = full.clone();
                let badge = if active { "badge green" } else { "badge gray" };
                view! {
                    <div class="mini-row">
                        <span>{full}</span>
                        <span class="muted">{username}</span>
                        <span class=badge>{if active { "Active" } else { "Switched off" }}</span>
                        <span class="portal-row-actions">
                            {active.then(|| view! {
                                <button class="btn ghost sm" title="A new link to choose a password" on:click=move |_| send_link(st, id, again.clone())><Icon name="send"/><span>"New link"</span></button>
                            })}
                            <button class="btn ghost sm" on:click=move |_| st.run(Command::Portal { action: PortalAction::SetAccess { user_id: id, active: !active } }, |_| ())>
                                {if active { "Switch off" } else { "Switch on" }}
                            </button>
                        </span>
                    </div>
                }
            })
            .collect_view()
    };
    let options = contacts.iter().map(|(id, n, _)| view! { <option value=id.to_string()>{n.clone()}</option> }).collect_view();
    let invite = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let who = name.get_untracked();
        let action = PortalAction::Invite { customer_id: customer, contact_id: contact.get_untracked(), name: who.clone(), email: email.get_untracked() };
        st.run(Command::Portal { action }, move |out| {
            if let Some(id) = out.id {
                send_link(st, id, who);
            }
        });
    };
    view! {
        <section class="extra">
            <h4>"Customer portal"<span class="muted">" · their contacts see this customer's documents and answer quotations"</span></h4>
            {rows}
            <button class="btn ghost sm" style:display=move || if inviting.get() { "none" } else { "inline-flex" } on:click=move |_| inviting.set(true)>
                <Icon name="globe"/><span>"Invite to portal"</span>
            </button>
            <form class="portal-invite" style:display=move || if inviting.get() { "grid" } else { "none" } on:submit=invite>
                <label class="field">
                    <span class="label">"Contact"</span>
                    <select on:change=move |ev| {
                        let picked = event_target_value(&ev).parse::<Id>().ok().and_then(|id| contacts.iter().find(|c| c.0 == id).cloned());
                        match picked {
                            Some((id, n, e)) => {
                                contact.set(Some(id));
                                name.set(n);
                                email.set(e);
                            }
                            None => contact.set(None),
                        }
                    }>
                        <option value="">"Someone else"</option>
                        {options}
                    </select>
                </label>
                <label class="field">
                    <span class="label">"Name"</span>
                    <input type="text" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                </label>
                <label class="field">
                    <span class="label">"E-mail (their username)"</span>
                    <input type="email" required prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev))/>
                </label>
                <div class="portal-form-foot">
                    <button type="button" class="btn ghost sm" on:click=move |_| inviting.set(false)>"Cancel"</button>
                    <button type="submit" class="btn primary sm"><Icon name="send"/><span>"Invite"</span></button>
                </div>
            </form>
        </section>
    }
    .into_any()
}

/// Staff: a quotation shown in the customer portal, and the customer's answer.
pub fn quote_answer(d: &Database, id: Id) -> AnyView {
    let Some(o) = d.get::<SalesOrder>(id) else { return view! { <span></span> }.into_any() };
    let who = |username: &str| d.user_by_name(username).map(|u| u.full_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| username.to_string());
    let mut lines: Vec<String> = Vec::new();
    if !o.portal_shared_on.is_empty() {
        lines.push(format!("Shown in the customer portal since {}.", fmt::date(&o.portal_shared_on)));
    }
    if !o.accepted_at.is_empty() {
        let next = if o.status == OrderStatus::Quotation { " Confirm the order to go ahead." } else { "" };
        lines.push(format!("Accepted by {} on {}, signed \"{}\".{next}", who(&o.answered_by), fmt::datetime(&o.accepted_at), o.signed_name));
    }
    if !o.declined_at.is_empty() {
        lines.push(format!("Declined by {} on {}: {}", who(&o.answered_by), fmt::datetime(&o.declined_at), o.decline_reason));
    }
    if lines.is_empty() {
        return view! { <span></span> }.into_any();
    }
    view! {
        <section class="extra">
            <h4>"Customer portal"</h4>
            {lines.into_iter().map(|l| view! { <p class="small">{l}</p> }).collect_view()}
        </section>
    }
    .into_any()
}
