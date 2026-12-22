//! The supplier portal (company server): what a person at a vendor sees
//! after signing in, instead of the staff app. The data holds only their
//! company's documents (the engine builds it, see `jerp_core::supplier_portal`),
//! so everything here simply lists what it gets. Staff invite people from
//! the vendor's record and see the answers on the purchase order
//! ([`supplier_access`], [`order_answer`]).

use std::sync::Arc;

use jerp_core::{
    totals, Command, Database, EntityKind, Id, InvoiceStatus, Module, NoticeLine, PoStatus, Product, PurchaseOrder, QuoteForm, QuoteLine, QuoteStatus, RfqStatus,
    ShipmentNotice, SupplierAction, Vendor,
};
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
    Requests,
    Orders,
    Deliveries,
    Invoices,
    Account,
}

const TABS: [(Tab, &str, &str); 6] = [
    (Tab::Overview, "Overview", "home"),
    (Tab::Requests, "Requests for quotation", "file-text"),
    (Tab::Orders, "Orders", "cart"),
    (Tab::Deliveries, "Deliveries", "truck"),
    (Tab::Invoices, "Invoices & payments", "receipt"),
    (Tab::Account, "Account", "user"),
];

/// A text of an overview card, read when it changes.
type Text = Box<dyn Fn() -> String + Send + Sync>;

fn print(st: AppState, kind: EntityKind, id: Id) {
    st.modal.set(Some(Modal::PrintDoc { kind, id }));
}

fn run(st: AppState, action: SupplierAction, done: impl FnOnce() + 'static) {
    st.run(Command::SupplierPortal { action }, move |_| done());
}

/// A number typed in a form (also with a decimal comma); `None`: left empty.
fn parse_num(text: &str) -> Result<Option<f64>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    t.replace(',', ".").parse::<f64>().ok().filter(|x| x.is_finite()).map(Some).ok_or_else(|| format!("\"{t}\" is not a number"))
}

/// Days typed in a form (empty: 0).
fn parse_days(text: &str) -> Result<u32, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(0);
    }
    t.parse::<u32>().map_err(|_| format!("\"{t}\" is not a number of days"))
}

/// A number to show in a form field (0: empty).
fn shown(x: f64) -> String {
    if x == 0.0 {
        String::new()
    } else {
        x.to_string()
    }
}

/// A labelled one-line field bound to `value`.
fn field(label: &'static str, ty: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! {
        <label class="field">
            <span class="label">{label}</span>
            <input type=ty prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))/>
        </label>
    }
}

/// A labelled text area bound to `value`.
fn area(label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! {
        <label class="field">
            <span class="label">{label}</span>
            <textarea rows="2" prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))></textarea>
        </label>
    }
}

/// What a line of a document asks for, with the product's name when the
/// line has no text of its own.
fn item(d: &Database, product: Option<Id>, description: &str, unit: &str) -> (String, String) {
    let p = product.and_then(|p| d.get::<Product>(p));
    let text = if description.trim().is_empty() { p.map(|p| p.name.clone()).unwrap_or_default() } else { description.to_string() };
    let unit = if unit.trim().is_empty() { p.map(|p| p.unit.clone()).unwrap_or_default() } else { unit.to_string() };
    (text, unit)
}

/// The portal: the company's name and logo, tabs, and the signed-in person.
#[component]
pub fn SupplierPortal() -> impl IntoView {
    let st = use_app();
    let tab = RwSignal::new(Tab::Overview);
    let company = Memo::new(move |_| st.db.with(|d| d.settings.company_name.clone()));
    let vendor = Memo::new(move |_| st.db.with(|d| d.vendors.first().map(|v| v.name.clone()).unwrap_or_default()));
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
                        <span class="muted small">"Supplier portal"</span>
                    </div>
                </div>
                <div class="portal-who">
                    <span class="portal-who-text">
                        <strong>{move || name.get()}</strong>
                        <span class="muted small">{move || vendor.get()}</span>
                    </span>
                    <button class="icon-btn" title="Toggle dark mode" aria-label="Toggle dark mode" on:click=move |_| crate::prefs::toggle_dark(st)>
                        {move || if st.dark.get() { view! { <Icon name="sun"/> }.into_any() } else { view! { <Icon name="moon"/> }.into_any() }}
                    </button>
                    <button class="btn ghost" on:click=move |_| st.leave(move || st.logout())><Icon name="logout"/><span>"Sign out"</span></button>
                </div>
            </header>
            <nav class="portal-tabs" role="tablist" aria-label="Supplier portal">{tabs}</nav>
            <main class="portal-body">{move || match tab.get() {
                Tab::Overview => overview(tab),
                Tab::Requests => requests(),
                Tab::Orders => orders(),
                Tab::Deliveries => deliveries(),
                Tab::Invoices => invoices(),
                Tab::Account => account(),
            }}</main>
        </div>
    }
}

// ───────────────────────────── overview ─────────────────────────────

fn overview(tab: RwSignal<Tab>) -> AnyView {
    let st = use_app();
    let today = api::today();
    let summary = Memo::new(move |_| st.db.with(|d| d.vendors.first().map(|v| d.supplier_summary(v.id, &today)).unwrap_or_default()));
    let money = move |x: f64| summary.with(|s| fmt::money(x, &s.currency));
    // Whom to ask: the company's e-mail and phone.
    let contact = Memo::new(move |_| st.db.with(|d| (d.settings.email.trim().to_string(), d.settings.phone.trim().to_string())));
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
                {card("Requests to answer", "file-text", Tab::Requests,
                    Box::new(move || summary.with(|s| s.requests_to_answer.to_string())),
                    Box::new(|| "Send your quote before the due date".to_string()))}
                {card("Orders to confirm", "cart", Tab::Orders,
                    Box::new(move || summary.with(|s| s.orders_to_confirm.to_string())),
                    Box::new(move || summary.with(|s| format!("{} open order(s)", s.open_orders))))}
                {card("To be paid", "wallet", Tab::Invoices,
                    Box::new(move || money(summary.with(|s| s.to_be_paid))),
                    Box::new(move || summary.with(|s| match s.open_bills {
                        0 => "Nothing open".to_string(),
                        n if s.overdue > 0.0 => format!("{n} invoice(s), {} past due", fmt::money(s.overdue, &s.currency)),
                        n => format!("{n} invoice(s)"),
                    })))}
            </div>
            {move || {
                let (email, phone) = contact.get();
                (!email.is_empty() || !phone.is_empty()).then(|| view! {
                    <div class="card portal-contact">
                        <span class="muted small">"Questions? Contact us"</span>
                        {(!email.is_empty()).then(|| view! { <a href=format!("mailto:{email}")>{email.clone()}</a> })}
                        {(!phone.is_empty()).then(|| view! { <span class="small">{phone.clone()}</span> })}
                    </div>
                })
            }}
        </div>
    }
    .into_any()
}

// ───────────────────────────── requests for quotation ─────────────────────────────

#[derive(Clone, PartialEq)]
struct RfqItem {
    text: String,
    quantity: f64,
    unit: String,
    needed: String,
}

#[derive(Clone, PartialEq)]
struct RfqRow {
    id: Id,
    title: String,
    meta: String,
    status: &'static str,
    badge: &'static str,
    detail: String,
    items: Vec<RfqItem>,
    /// A quote can be sent (or the one sent updated).
    open: bool,
    /// The quote sent, to start an update from.
    quote: Option<QuoteForm>,
}

fn requests() -> AnyView {
    let st = use_app();
    let today = api::today();
    let list = Memo::new(move |_| {
        st.db.with(|d| {
            let mut v: Vec<RfqRow> = d
                .rfqs
                .iter()
                .map(|r| {
                    // The data holds the vendor's own quotes only.
                    let mine = d.vendor_quotes.iter().find(|q| q.rfq_id == Some(r.id));
                    let late = !r.due_date.is_empty() && r.due_date.as_str() < today.as_str();
                    let (status, badge) = match (r.status, mine.map(|q| q.status)) {
                        (RfqStatus::Closed, Some(QuoteStatus::Selected)) => ("Awarded to you", "badge green"),
                        (RfqStatus::Closed, _) => ("Closed", "badge gray"),
                        (RfqStatus::Cancelled, _) => ("Cancelled", "badge gray"),
                        (_, Some(_)) => ("Quoted", "badge green"),
                        (_, None) if late => ("Closed for quotes", "badge gray"),
                        (_, None) => ("Awaiting your quote", "badge amber"),
                    };
                    let mut meta = fmt::date(&r.date);
                    if !r.due_date.is_empty() {
                        meta.push_str(&format!(" · answer by {}", fmt::date(&r.due_date)));
                    }
                    let detail = mine
                        .map(|q| {
                            let until = if q.valid_until.is_empty() { String::new() } else { format!(", valid until {}", fmt::date(&q.valid_until)) };
                            format!("Your quote {} of {}{until}", q.number, fmt::date(&q.received_on))
                        })
                        .unwrap_or_default();
                    let items = r
                        .lines
                        .iter()
                        .map(|l| {
                            let (text, unit) = item(d, l.product_id, &l.description, &l.unit);
                            RfqItem { text, quantity: l.quantity, unit, needed: l.needed_on.clone() }
                        })
                        .collect();
                    RfqRow {
                        id: r.id,
                        title: if r.number.trim().is_empty() { format!("Request #{}", r.id) } else { r.number.clone() },
                        meta,
                        status,
                        badge,
                        detail,
                        items,
                        open: r.status == RfqStatus::Sent && !late && mine.is_none_or(|q| q.status == QuoteStatus::Received),
                        quote: mine.map(|q| QuoteForm {
                            vendor_reference: q.vendor_reference.clone(),
                            valid_until: q.valid_until.clone(),
                            lines: q.lines.clone(),
                            freight: q.freight,
                            other_costs: q.other_costs,
                            payment_days: q.payment_days,
                            payment_terms: q.payment_terms.clone(),
                            notes: String::new(),
                        }),
                    }
                })
                .collect();
            v.reverse();
            v
        })
    });
    let answering = RwSignal::new(None::<Id>);
    let rows = move || {
        let items = list.get();
        if items.is_empty() {
            return view! { <Empty icon="file-text" title="No requests for quotation" text="Requests we send you appear here."/> }.into_any();
        }
        items
            .into_iter()
            .map(|r| {
                let RfqRow { id, title, meta, status, badge, detail, items, open, quote } = r;
                let what = items
                    .iter()
                    .map(|i| {
                        let needed = if i.needed.is_empty() { String::new() } else { format!(", needed by {}", fmt::date(&i.needed)) };
                        format!("{} {} {}{needed}", fmt::num(i.quantity), i.unit, i.text).trim().to_string()
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main">
                            <strong>{title}</strong>
                            <span class="muted small">{meta}</span>
                            <span class="small">{what}</span>
                            {(!detail.is_empty()).then(|| view! { <span class="small">{detail}</span> })}
                        </div>
                        <span class=badge>{status}</span>
                        <div class="portal-row-actions">
                            <button class="btn ghost sm" on:click=move |_| print(st, EntityKind::Rfq, id)><Icon name="printer"/><span>"View"</span></button>
                            {open.then(|| view! {
                                <button class="btn primary sm" on:click=move |_| answering.set(Some(id))>
                                    <Icon name="send"/><span>{if quote.is_some() { "Update quote" } else { "Quote" }}</span>
                                </button>
                            })}
                        </div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    // Only the request being answered: the form keeps what is typed while the data changes.
    let form = move || answering.get().and_then(|id| list.with_untracked(|l| l.iter().find(|r| r.id == id).cloned())).map(|r| quote_form(st, r, answering));
    view! {
        <div class="portal-page">
            <h2>"Requests for quotation"</h2>
            {form}
            <div class="card portal-list">{rows}</div>
        </div>
    }
    .into_any()
}

fn quote_form(st: AppState, r: RfqRow, answering: RwSignal<Option<Id>>) -> AnyView {
    let old = r.quote.clone().unwrap_or_default();
    let reference = RwSignal::new(old.vendor_reference.clone());
    let until = RwSignal::new(old.valid_until.clone());
    let freight = RwSignal::new(shown(old.freight));
    let other = RwSignal::new(shown(old.other_costs));
    let days = RwSignal::new(if old.payment_days == 0 { String::new() } else { old.payment_days.to_string() });
    let terms = RwSignal::new(old.payment_terms.clone());
    let notes = RwSignal::new(String::new());
    // Per line of the request: the price, the quantity offered and the lead time.
    let prices: Vec<(RwSignal<String>, RwSignal<String>, RwSignal<String>)> = (1..=r.items.len() as u32)
        .map(|n| {
            let q = old.lines.iter().find(|l| l.rfq_line == n);
            (
                RwSignal::new(q.map(|l| l.unit_price.to_string()).unwrap_or_default()),
                RwSignal::new(q.map(|l| shown(l.quantity)).unwrap_or_default()),
                RwSignal::new(q.map(|l| if l.lead_time_days == 0 { String::new() } else { l.lead_time_days.to_string() }).unwrap_or_default()),
            )
        })
        .collect();
    let lines = r
        .items
        .iter()
        .zip(prices.iter().copied())
        .map(|(i, (price, qty, lead))| {
            view! {
                <div class="supplier-line">
                    <span class="small">{format!("{} {} {}", fmt::num(i.quantity), i.unit, i.text)}</span>
                    <input type="text" inputmode="decimal" placeholder="Unit price" aria-label="Unit price"
                        prop:value=move || price.get() on:input=move |ev| price.set(event_target_value(&ev))/>
                    <input type="text" inputmode="decimal" placeholder="Quantity (as asked)" aria-label="Quantity offered"
                        prop:value=move || qty.get() on:input=move |ev| qty.set(event_target_value(&ev))/>
                    <input type="text" inputmode="numeric" placeholder="Lead time (days)" aria-label="Lead time in days"
                        prop:value=move || lead.get() on:input=move |ev| lead.set(event_target_value(&ev))/>
                </div>
            }
        })
        .collect_view();
    let read = move || -> Result<QuoteForm, String> {
        let mut lines = Vec::new();
        for (n, (price, qty, lead)) in prices.iter().enumerate() {
            let Some(unit_price) = parse_num(&price.get_untracked())? else { continue };
            let quantity = parse_num(&qty.get_untracked())?.unwrap_or(0.0);
            let lead_time_days = parse_days(&lead.get_untracked())?;
            lines.push(QuoteLine { rfq_line: n as u32 + 1, quantity, unit_price, lead_time_days, ..Default::default() });
        }
        if lines.is_empty() {
            return Err("Enter a price for at least one line".into());
        }
        Ok(QuoteForm {
            vendor_reference: reference.get_untracked(),
            valid_until: until.get_untracked(),
            lines,
            freight: parse_num(&freight.get_untracked())?.unwrap_or(0.0),
            other_costs: parse_num(&other.get_untracked())?.unwrap_or(0.0),
            payment_days: parse_days(&days.get_untracked())?,
            payment_terms: terms.get_untracked(),
            notes: notes.get_untracked(),
        })
    };
    let rfq_id = r.id;
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        match read() {
            Ok(quote) => run(st, SupplierAction::SubmitQuote { rfq_id, quote }, move || {
                let _ = answering.try_set(None);
            }),
            Err(e) => st.toast(false, e),
        }
    };
    view! {
        <form class="card portal-form" on:submit=submit>
            <h3>{format!("Your quote for {}", r.title)}</h3>
            <p class="muted small">"Per line your net price of one unit. Leave the price empty for what you do not offer."</p>
            <div class="supplier-lines">{lines}</div>
            {field("Your quote number", "text", reference)}
            {field("Prices valid until", "date", until)}
            {field("Freight", "text", freight)}
            {field("Other costs", "text", other)}
            {field("Days to pay", "text", days)}
            {field("Payment terms", "text", terms)}
            {area("Note", notes)}
            <div class="portal-form-foot">
                <button type="button" class="btn ghost" on:click=move |_| answering.set(None)>"Cancel"</button>
                <button type="submit" class="btn primary"><Icon name="send"/><span>"Send quote"</span></button>
            </div>
        </form>
    }
    .into_any()
}

// ───────────────────────────── orders ─────────────────────────────

#[derive(Clone, PartialEq)]
struct OrderRow {
    id: Id,
    number: String,
    meta: String,
    expected: String,
    total: f64,
    currency: String,
    status: &'static str,
    badge: &'static str,
    answer: String,
    /// Still to be delivered: it can be confirmed and shipped.
    open: bool,
    confirmed: bool,
    /// Its lines: text, quantity and unit.
    items: Vec<(String, f64, String)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Confirm,
    Ship,
}

fn order_row(d: &Database, o: &PurchaseOrder) -> OrderRow {
    let a = &o.supplier;
    let (status, badge) = match o.status {
        PoStatus::Ordered if a.acknowledged_at.is_empty() => ("To confirm", "badge amber"),
        PoStatus::Ordered if !a.proposed_on.is_empty() => ("Date proposed", "badge amber"),
        PoStatus::Ordered => ("Confirmed", "badge green"),
        PoStatus::Received => ("Received", "badge green"),
        PoStatus::Billed => ("Billed", "badge green"),
        PoStatus::Cancelled | PoStatus::Draft => ("Cancelled", "badge gray"),
    };
    let mut meta = fmt::date(&o.date);
    if let Some(w) = o.warehouse_id.map(|w| d.title_of(EntityKind::Warehouse, w)).filter(|w| !w.is_empty()) {
        meta.push_str(&format!(" · deliver to {w}"));
    }
    if !o.expected_date.is_empty() {
        meta.push_str(&format!(" · by {}", fmt::date(&o.expected_date)));
    }
    let mut answer = Vec::new();
    if !a.proposed_on.is_empty() {
        answer.push(format!("You proposed delivery on {}: we answer shortly.", fmt::date(&a.proposed_on)));
    } else if !a.declined_proposal.is_empty() {
        answer.push(format!("We cannot take delivery on {}: please deliver by {}.", fmt::date(&a.declined_proposal), fmt::date(&o.expected_date)));
    } else if !a.confirmed_on.is_empty() {
        answer.push(format!("Delivery agreed for {}.", fmt::date(&a.confirmed_on)));
    }
    if !a.shipments.is_empty() {
        answer.push(format!("{} shipment(s) announced.", a.shipments.len()));
    }
    OrderRow {
        id: o.id,
        number: o.number.clone(),
        meta,
        expected: o.expected_date.clone(),
        total: totals(&o.lines).2,
        currency: d.currency_of(&o.currency).to_string(),
        status,
        badge,
        answer: answer.join(" "),
        open: o.status == PoStatus::Ordered,
        confirmed: !a.acknowledged_at.is_empty(),
        items: o
            .lines
            .iter()
            .map(|l| {
                let (text, unit) = item(d, l.product_id, &l.description, &l.unit);
                (text, l.quantity, unit)
            })
            .collect(),
    }
}

fn orders() -> AnyView {
    let st = use_app();
    let list = Memo::new(move |_| {
        st.db.with(|d| {
            let mut v: Vec<OrderRow> = d.purchase_orders.iter().map(|o| order_row(d, o)).collect();
            v.reverse();
            v
        })
    });
    let acting = RwSignal::new(None::<(Id, Act)>);
    let rows = move || {
        let items = list.get();
        if items.is_empty() {
            return view! { <Empty icon="cart" title="No orders yet" text="Purchase orders we send you appear here."/> }.into_any();
        }
        items
            .into_iter()
            .map(|o| {
                let OrderRow { id, number, meta, total, currency, status, badge, answer, open, confirmed, .. } = o;
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main">
                            <strong>{number}</strong>
                            <span class="muted small">{meta}</span>
                            {(!answer.is_empty()).then(|| view! { <span class="small">{answer}</span> })}
                        </div>
                        <span class="portal-amount">{fmt::money(total, &currency)}</span>
                        <span class=badge>{status}</span>
                        <div class="portal-row-actions">
                            <button class="btn ghost sm" on:click=move |_| print(st, EntityKind::PurchaseOrder, id)><Icon name="printer"/><span>"View"</span></button>
                            {open.then(|| view! {
                                <button class={if confirmed { "btn ghost sm" } else { "btn primary sm" }} on:click=move |_| acting.set(Some((id, Act::Confirm)))>
                                    <Icon name="check"/><span>{if confirmed { "Change date" } else { "Confirm" }}</span>
                                </button>
                                <button class="btn ghost sm" on:click=move |_| acting.set(Some((id, Act::Ship)))><Icon name="truck"/><span>"Announce shipment"</span></button>
                            })}
                        </div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    let form = move || {
        let (id, act) = acting.get()?;
        let row = list.with_untracked(|l| l.iter().find(|o| o.id == id).cloned())?;
        Some(match act {
            Act::Confirm => confirm_form(st, row, acting),
            Act::Ship => ship_form(st, row, acting),
        })
    };
    view! {
        <div class="portal-page">
            <h2>"Orders"</h2>
            {form}
            <div class="card portal-list">{rows}</div>
        </div>
    }
    .into_any()
}

fn confirm_form(st: AppState, o: OrderRow, acting: RwSignal<Option<(Id, Act)>>) -> AnyView {
    let delivery = RwSignal::new(o.expected.clone());
    let note = RwSignal::new(String::new());
    let id = o.id;
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let action = SupplierAction::AcknowledgeOrder { id, delivery_on: delivery.get_untracked(), note: note.get_untracked() };
        run(st, action, move || {
            let _ = acting.try_set(None);
        });
    };
    let asked = if o.expected.is_empty() { "We asked for no particular date.".to_string() } else { format!("We asked for delivery by {}.", fmt::date(&o.expected)) };
    view! {
        <form class="card portal-form" on:submit=submit>
            <h3>{format!("Confirm order {}", o.number)}</h3>
            <p class="muted small">{format!("{asked} Keep the date to confirm it; another date is a proposal we answer.")}</p>
            {field("Delivery date", "date", delivery)}
            {area("Note", note)}
            <div class="portal-form-foot">
                <button type="button" class="btn ghost" on:click=move |_| acting.set(None)>"Cancel"</button>
                <button type="submit" class="btn primary"><Icon name="check"/><span>"Confirm order"</span></button>
            </div>
        </form>
    }
    .into_any()
}

fn ship_form(st: AppState, o: OrderRow, acting: RwSignal<Option<(Id, Act)>>) -> AnyView {
    let today = api::today();
    let shipped = RwSignal::new(today.clone());
    let arrives = RwSignal::new(if o.expected.as_str() >= today.as_str() { o.expected.clone() } else { today });
    let carrier = RwSignal::new(String::new());
    let tracking = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let quantities: Vec<RwSignal<String>> = o.items.iter().map(|_| RwSignal::new(String::new())).collect();
    let lines = o
        .items
        .iter()
        .zip(quantities.iter().copied())
        .map(|((text, qty, unit), q)| {
            view! {
                <div class="supplier-line">
                    <span class="small">{format!("{} {unit} {text} ordered", fmt::num(*qty))}</span>
                    <input type="text" inputmode="decimal" placeholder="Quantity shipped" aria-label="Quantity shipped"
                        prop:value=move || q.get() on:input=move |ev| q.set(event_target_value(&ev))/>
                </div>
            }
        })
        .collect_view();
    let id = o.id;
    let read = move || -> Result<ShipmentNotice, String> {
        let mut lines = Vec::new();
        for (n, q) in quantities.iter().enumerate() {
            if let Some(quantity) = parse_num(&q.get_untracked())? {
                lines.push(NoticeLine { order_line: n as u32, quantity });
            }
        }
        if lines.is_empty() {
            return Err("Enter the quantity you ship of at least one line".into());
        }
        Ok(ShipmentNotice {
            shipped_on: shipped.get_untracked(),
            expected_on: arrives.get_untracked(),
            carrier: carrier.get_untracked(),
            tracking: tracking.get_untracked(),
            note: note.get_untracked(),
            lines,
            ..Default::default()
        })
    };
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        match read() {
            Ok(notice) => run(st, SupplierAction::ShipmentNotice { id, notice }, move || {
                let _ = acting.try_set(None);
            }),
            Err(e) => st.toast(false, e),
        }
    };
    view! {
        <form class="card portal-form" on:submit=submit>
            <h3>{format!("Announce a shipment of order {}", o.number)}</h3>
            <div class="supplier-lines">{lines}</div>
            {field("Shipped on", "date", shipped)}
            {field("Arrives on", "date", arrives)}
            {field("Carrier", "text", carrier)}
            {field("Tracking number", "text", tracking)}
            {area("Note", note)}
            <div class="portal-form-foot">
                <button type="button" class="btn ghost" on:click=move |_| acting.set(None)>"Cancel"</button>
                <button type="submit" class="btn primary"><Icon name="truck"/><span>"Send notice"</span></button>
            </div>
        </form>
    }
    .into_any()
}

// ───────────────────────────── deliveries ─────────────────────────────

#[derive(Clone, PartialEq)]
struct ReceiptRow {
    id: Id,
    number: String,
    meta: String,
    returned: bool,
}

#[derive(Clone, PartialEq)]
struct NoticeRow {
    title: String,
    meta: String,
    what: String,
}

fn deliveries() -> AnyView {
    let st = use_app();
    let data = Memo::new(move |_| {
        st.db.with(|d| {
            let mut receipts: Vec<ReceiptRow> = d
                .receipts
                .iter()
                .map(|r| {
                    let order = r.purchase_order_id.map(|o| d.title_of(EntityKind::PurchaseOrder, o)).unwrap_or_default();
                    let reference = if r.vendor_reference.is_empty() { String::new() } else { format!("your delivery note {}", r.vendor_reference) };
                    let meta = [fmt::date(&r.date), order, reference].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
                    ReceiptRow { id: r.id, number: r.number.clone(), meta, returned: r.is_return() }
                })
                .collect();
            receipts.reverse();
            let mut notices: Vec<(String, NoticeRow)> = d
                .purchase_orders
                .iter()
                .flat_map(|o| {
                    o.supplier.shipments.iter().map(move |s| {
                        let what = s
                            .lines
                            .iter()
                            .filter_map(|l| o.lines.get(l.order_line as usize).map(|x| format!("{} × {}", fmt::num(l.quantity), x.description)))
                            .collect::<Vec<_>>()
                            .join(", ");
                        let mut meta = format!("arrives {}", fmt::date(&s.expected_on));
                        if !s.shipped_on.is_empty() {
                            meta = format!("shipped {} · {meta}", fmt::date(&s.shipped_on));
                        }
                        for t in [s.carrier.trim(), s.tracking.trim()].into_iter().filter(|t| !t.is_empty()) {
                            meta.push_str(&format!(" · {t}"));
                        }
                        (s.sent_at.clone(), NoticeRow { title: format!("{}, sent {}", o.number, fmt::datetime(&s.sent_at)), meta, what })
                    })
                })
                .collect();
            notices.sort_by_key(|n| std::cmp::Reverse(n.0.clone()));
            (receipts, notices.into_iter().map(|(_, n)| n).collect::<Vec<_>>())
        })
    });
    let receipt_rows = move || {
        let list = data.with(|(r, _)| r.clone());
        if list.is_empty() {
            return view! { <Empty icon="truck" title="No goods received yet" text="What we receive of your deliveries appears here."/> }.into_any();
        }
        list.into_iter()
            .map(|r| {
                let ReceiptRow { id, number, meta, returned } = r;
                let (status, badge) = if returned { ("Sent back to you", "badge amber") } else { ("Received", "badge green") };
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main"><strong>{number}</strong><span class="muted small">{meta}</span></div>
                        <span class=badge>{status}</span>
                        <div class="portal-row-actions">
                            <button class="btn ghost sm" on:click=move |_| print(st, EntityKind::Receipt, id)><Icon name="printer"/><span>"View"</span></button>
                        </div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    let notice_rows = move || {
        let list = data.with(|(_, n)| n.clone());
        if list.is_empty() {
            return view! { <p class="muted pad">"No shipments announced yet. Announce one from the order."</p> }.into_any();
        }
        list.into_iter()
            .map(|n| {
                let NoticeRow { title, meta, what } = n;
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main">
                            <strong>{title}</strong>
                            <span class="muted small">{meta}</span>
                            <span class="small">{what}</span>
                        </div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="portal-page">
            <h2>"Goods received"</h2>
            <div class="card portal-list">{receipt_rows}</div>
            <h2>"Shipments you announced"</h2>
            <div class="card portal-list">{notice_rows}</div>
        </div>
    }
    .into_any()
}

// ───────────────────────────── invoices and payments ─────────────────────────────

#[derive(Clone, PartialEq)]
struct BillRow {
    title: String,
    meta: String,
    total: f64,
    open: f64,
    currency: String,
    status: &'static str,
    badge: &'static str,
}

#[derive(Clone, PartialEq)]
struct PaymentRow {
    date: String,
    bill: String,
    amount: f64,
    currency: String,
}

fn invoices() -> AnyView {
    let st = use_app();
    let today = api::today();
    let data = Memo::new(move |_| {
        st.db.with(|d| {
            let mut bills: Vec<BillRow> = d
                .bills
                .iter()
                .map(|b| {
                    let open = b.open_amount();
                    let (status, badge) = match b.status {
                        InvoiceStatus::Draft => ("Being checked", "badge amber"),
                        InvoiceStatus::Cancelled => ("Not accepted", "badge red"),
                        _ if b.credit_note => ("Credit note", "badge blue"),
                        _ if open <= 0.0 => ("Paid", "badge green"),
                        _ if !b.due_date.is_empty() && b.due_date.as_str() < today.as_str() => ("Overdue", "badge red"),
                        InvoiceStatus::Partial => ("Partly paid", "badge amber"),
                        _ => ("Open", "badge blue"),
                    };
                    let title = if b.vendor_reference.is_empty() { b.number.clone() } else { format!("Your invoice {}", b.vendor_reference) };
                    let date = if b.vendor_invoice_date.is_empty() { &b.date } else { &b.vendor_invoice_date };
                    let mut meta = fmt::date(date);
                    if !b.due_date.is_empty() {
                        meta.push_str(&format!(" · due {}", fmt::date(&b.due_date)));
                    }
                    if let Some(o) = b.purchase_order_id {
                        meta.push_str(&format!(" · order {}", d.title_of(EntityKind::PurchaseOrder, o)));
                    }
                    BillRow { title, meta, total: b.total(), open, currency: d.currency_of(&b.currency).to_string(), status, badge }
                })
                .collect();
            bills.reverse();
            let mut payments: Vec<PaymentRow> = d
                .payments
                .iter()
                .map(|p| PaymentRow {
                    date: p.date.clone(),
                    bill: p.bill_id.and_then(|b| d.bills.iter().find(|x| x.id == b)).map(|b| if b.vendor_reference.is_empty() { b.number.clone() } else { b.vendor_reference.clone() }).unwrap_or_default(),
                    amount: p.amount,
                    currency: d.currency_of(&p.currency).to_string(),
                })
                .collect();
            payments.reverse();
            (bills, payments)
        })
    });
    // The orders an invoice can be for.
    let orders = Memo::new(move |_| {
        let mut v: Vec<(Id, String)> = st.db.with(|d| d.purchase_orders.iter().filter(|o| o.status != PoStatus::Cancelled).map(|o| (o.id, o.number.clone())).collect());
        v.reverse();
        v
    });
    let order = RwSignal::new(None::<Id>);
    let number = RwSignal::new(String::new());
    let date = RwSignal::new(api::today());
    let amount = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let total = match parse_num(&amount.get_untracked()) {
            Ok(Some(x)) => x,
            Ok(None) => return st.toast(false, "Enter the invoice total"),
            Err(e) => return st.toast(false, e),
        };
        let action = SupplierAction::BillNotice {
            purchase_order_id: order.get_untracked(),
            invoice_number: number.get_untracked(),
            invoice_date: date.get_untracked(),
            amount: total,
            note: note.get_untracked(),
        };
        run(st, action, move || {
            for s in [number, amount, note] {
                let _ = s.try_set(String::new());
            }
        });
    };
    let bill_rows = move || {
        let list = data.with(|(b, _)| b.clone());
        if list.is_empty() {
            return view! { <Empty icon="receipt" title="No invoices yet" text="Your invoices appear here once we book them, and those you send here while we check them."/> }.into_any();
        }
        list.into_iter()
            .map(|b| {
                let BillRow { title, meta, total, open, currency, status, badge } = b;
                view! {
                    <div class="portal-row">
                        <div class="portal-row-main">
                            <strong>{title}</strong>
                            <span class="muted small">{meta}</span>
                            {(open > 0.0 && open < total).then(|| view! { <span class="small">{format!("Still open: {}", fmt::money(open, &currency))}</span> })}
                        </div>
                        <span class="portal-amount">{fmt::money(total, &currency)}</span>
                        <span class=badge>{status}</span>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    let payment_rows = move || {
        let list = data.with(|(_, p)| p.clone());
        (!list.is_empty()).then(|| {
            let items = list
                .into_iter()
                .map(|p| {
                    let PaymentRow { date, bill, amount, currency } = p;
                    view! {
                        <div class="portal-row">
                            <div class="portal-row-main"><strong>{fmt::date(&date)}</strong><span class="muted small">{bill}</span></div>
                            <span class="portal-amount">{fmt::money(amount, &currency)}</span>
                        </div>
                    }
                })
                .collect_view();
            view! { <h2>"Payments"</h2><div class="card portal-list">{items}</div> }
        })
    };
    let options = move || orders.get().into_iter().map(|(id, n)| view! { <option value=id.to_string()>{n}</option> }).collect_view();
    view! {
        <div class="portal-page">
            <h2>"Invoices"</h2>
            <form class="card portal-form" on:submit=submit>
                <h3>"Send an invoice"</h3>
                <p class="muted small">"We check it against the order and the goods received, then book it. Until then it shows as being checked."</p>
                <label class="field">
                    <span class="label">"For order"</span>
                    <select on:change=move |ev| order.set(event_target_value(&ev).parse::<Id>().ok())>
                        <option value="">"No order"</option>
                        {options}
                    </select>
                </label>
                {field("Invoice number", "text", number)}
                {field("Invoice date", "date", date)}
                {field("Total with tax", "text", amount)}
                {area("Note", note)}
                <div class="portal-form-foot">
                    <button type="submit" class="btn primary"><Icon name="send"/><span>"Send invoice"</span></button>
                </div>
            </form>
            <div class="card portal-list">{bill_rows}</div>
            {payment_rows}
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
        d.vendors.first().map(|v| {
            let place = format!("{} {}", v.city, v.country).trim().to_string();
            let mut lines = vec![v.name.clone()];
            lines.extend([v.contact_person.clone(), v.address.clone(), place, v.email.clone(), v.phone.clone()].into_iter().filter(|x| !x.trim().is_empty()));
            if !v.number.is_empty() {
                lines.push(format!("Vendor number {}", v.number));
            }
            lines
        })
    });
    let change_password = {
        let name = username.clone();
        move |_: leptos::ev::MouseEvent| st.modal.set(Some(Modal::Password { user_id, name: name.clone(), base: api::rev(), refresh: None }))
    };
    let person = RwSignal::new(String::new());
    let phone = RwSignal::new(String::new());
    let mail = RwSignal::new(String::new());
    let address = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let action = SupplierAction::ChangeDetails {
            contact_person: person.get_untracked(),
            phone: phone.get_untracked(),
            email: mail.get_untracked(),
            address: address.get_untracked(),
            note: note.get_untracked(),
        };
        run(st, action, move || {
            for s in [person, phone, mail, address, note] {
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
                        <span class="muted small">"Your company, as we have it"</span>
                        {lines.into_iter().map(|l| view! { <span class="small">{l}</span> }).collect_view()}
                    </div>
                })}
            </div>
            <form class="card portal-form" on:submit=submit>
                <h3>"Our details changed"</h3>
                <p class="muted small">"Tell us a new contact person, phone number, e-mail or address. We update our records and confirm it. Bank details change only in writing, never here."</p>
                {field("Contact person", "text", person)}
                {field("Phone", "tel", phone)}
                {field("E-mail", "email", mail)}
                {area("Address", address)}
                {area("Anything else", note)}
                <div class="portal-form-foot">
                    <button type="submit" class="btn primary"><Icon name="send"/><span>"Send"</span></button>
                </div>
            </form>
        </div>
    }
    .into_any()
}

// ───────────────────────────── staff side ─────────────────────────────

/// Ask the company server for a supplier portal account's link to choose a
/// password: e-mailed to them, or (without e-mail) shown to pass on.
fn send_link(st: AppState, user_id: Id, name: String) {
    leptos::task::spawn_local(async move {
        match api::admin("supplier_portal_link", &[("user_id", user_id.to_string())]).await {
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

/// Staff in purchasing: the vendor's supplier portal accounts, and inviting
/// a person. Only on a company server, where vendors can sign in.
/// `redraw`: shows the panel again after a change (the drawer passes it).
pub fn supplier_access(d: &Database, vendor: Id, redraw: impl Fn() + Copy + Send + Sync + 'static) -> AnyView {
    let st = use_app();
    let staff = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role.can(Module::Purchasing)));
    let Some(v) = d.get::<Vendor>(vendor).filter(|_| staff) else {
        return view! { <span></span> }.into_any();
    };
    if !api::is_server() {
        return view! {
            <section class="extra">
                <h4>"Supplier portal"</h4>
                <p class="muted small">"Vendors sign in to the supplier portal on a company server. Run JERP on your company server to invite them."</p>
                <button class="btn ghost sm" disabled=true><Icon name="globe"/><span>"Invite to the supplier portal"</span></button>
            </section>
        }
        .into_any();
    }
    // The accounts follow the data, so switching one on or off (here or by a
    // colleague) shows at once.
    let accounts = Memo::new(move |_| {
        st.db.with(|d| {
            d.supplier_accounts(vendor)
                .into_iter()
                .map(|u| (u.id, if u.full_name.is_empty() { u.username.clone() } else { u.full_name.clone() }, u.username.clone(), u.active))
                .collect::<Vec<_>>()
        })
    });
    let rows = move || {
        accounts
            .get()
            .into_iter()
            .map(|(id, full, username, active)| {
                let again = full.clone();
                view! {
                    <div class="mini-row">
                        <span>{full}</span>
                        <span class="muted">{username}</span>
                        <span class={if active { "badge green" } else { "badge gray" }}>{if active { "Active" } else { "Switched off" }}</span>
                        <span class="portal-row-actions">
                            {active.then(|| view! {
                                <button class="btn ghost sm" title="A new link to choose a password" on:click=move |_| send_link(st, id, again.clone())><Icon name="send"/><span>"New link"</span></button>
                            })}
                            <button class="btn ghost sm" on:click=move |_| run(st, SupplierAction::SetAccess { user_id: id, active: !active }, redraw)>
                                {if active { "Switch off" } else { "Switch on" }}
                            </button>
                        </span>
                    </div>
                }
            })
            .collect_view()
    };
    let inviting = RwSignal::new(false);
    let name = RwSignal::new(v.contact_person.clone());
    let email = RwSignal::new(v.email.clone());
    let invite = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let who = name.get_untracked();
        let action = SupplierAction::Invite { vendor_id: vendor, name: who.clone(), email: email.get_untracked() };
        st.run(Command::SupplierPortal { action }, move |out| {
            if let Some(id) = out.id {
                send_link(st, id, who);
            }
            redraw();
        });
    };
    view! {
        <section class="extra">
            <h4>"Supplier portal"<span class="muted">" · they quote, confirm orders, announce deliveries and send invoices"</span></h4>
            {rows}
            <button class="btn ghost sm" style:display=move || if inviting.get() { "none" } else { "inline-flex" } on:click=move |_| inviting.set(true)>
                <Icon name="globe"/><span>"Invite to the supplier portal"</span>
            </button>
            <form class="portal-invite" style:display=move || if inviting.get() { "grid" } else { "none" } on:submit=invite>
                {field("Name", "text", name)}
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

/// Staff: what the vendor answered about a purchase order in the supplier
/// portal, and accepting or declining a delivery date it proposed.
/// `redraw`: shows the order again after a decision (the drawer passes it).
pub fn order_answer(d: &Database, id: Id, redraw: impl Fn() + Copy + Send + Sync + 'static) -> AnyView {
    let st = use_app();
    let Some(o) = d.get::<PurchaseOrder>(id).filter(|o| !o.supplier.is_empty()) else {
        return view! { <span></span> }.into_any();
    };
    let a = &o.supplier;
    let who = |username: &str| d.user_by_name(username).map(|u| u.full_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| username.to_string());
    let mut lines: Vec<String> = Vec::new();
    if !a.acknowledged_at.is_empty() {
        lines.push(format!("Confirmed by {} on {}.", who(&a.acknowledged_by), fmt::datetime(&a.acknowledged_at)));
    }
    if !a.confirmed_on.is_empty() {
        lines.push(format!("Delivery agreed for {}.", fmt::date(&a.confirmed_on)));
    }
    if !a.declined_proposal.is_empty() {
        lines.push(format!("Their proposal to deliver on {} was declined.", fmt::date(&a.declined_proposal)));
    }
    if !a.note.is_empty() {
        lines.push(format!("Their note: {}", a.note));
    }
    for s in &a.shipments {
        let what = s
            .lines
            .iter()
            .filter_map(|l| o.lines.get(l.order_line as usize).map(|x| format!("{} × {}", fmt::num(l.quantity), x.description)))
            .collect::<Vec<_>>()
            .join(", ");
        let via = [s.carrier.trim(), s.tracking.trim()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
        let via = if via.is_empty() { String::new() } else { format!(" ({via})") };
        lines.push(format!("Shipment announced by {} on {}: arrives {}{via}: {what}", who(&s.sent_by), fmt::datetime(&s.sent_at), fmt::date(&s.expected_on)));
    }
    let can = o.status == PoStatus::Ordered && st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role.can(Module::Purchasing)));
    let proposal = (!a.proposed_on.is_empty()).then(|| {
        let expected = if o.expected_date.is_empty() { "none".to_string() } else { fmt::date(&o.expected_date) };
        let text = format!("They propose delivery on {} (expected now: {expected}).", fmt::date(&a.proposed_on));
        view! {
            <div class="mini-row">
                <span>{text}</span>
                {can.then(|| view! {
                    <span class="portal-row-actions">
                        <button class="btn primary sm" on:click=move |_| run(st, SupplierAction::DecideDate { id, accept: true }, redraw)><Icon name="check"/><span>"Accept date"</span></button>
                        <button class="btn ghost sm" on:click=move |_| run(st, SupplierAction::DecideDate { id, accept: false }, redraw)><Icon name="x"/><span>"Decline"</span></button>
                    </span>
                })}
            </div>
        }
    });
    view! {
        <section class="extra">
            <h4>"Supplier portal"</h4>
            {proposal}
            {lines.into_iter().map(|l| view! { <p class="small">{l}</p> }).collect_view()}
        </section>
    }
    .into_any()
}
