//! Dialogs: confirmations, password, payments and printable documents.

use std::sync::Arc;

use jerp_core::{totals, Command, DocLine, EntityKind, Id, PayLineKind, PaymentDirection};
use leptos::prelude::*;
use serde_json::Value;

use crate::api;
use crate::entity::{vid, vstr};
use crate::fmt;
use crate::branding::{head_class, DocLogo};
use crate::icons::Icon;
use crate::state::{use_app, Modal};

#[component]
pub fn ModalHost() -> impl IntoView {
    let st = use_app();
    move || {
        st.modal.get().map(|m| {
            let close = move |_| st.modal.set(None);
            // Printing a document leaves out the page behind it (see the print styles).
            let class = match &m {
                Modal::PrintDoc { .. } | Modal::Payslip { .. } => "modal wide print-doc",
                Modal::Email { .. } | Modal::Import { .. } | Modal::SendDocument { .. } => "modal wide",
                _ => "modal",
            };
            let (name, body) = match m {
                Modal::Confirm { title, message, confirm, cmd, base, danger, then } => {
                    let run = Arc::new(move || {
                        let then = then.clone();
                        st.run_from(Some(base), cmd.clone(), move |_| {
                            if let Some(then) = then {
                                then();
                            }
                        })
                    });
                    (title.clone(), ask_view(title, message, confirm, danger, run))
                }
                Modal::Ask { title, message, confirm, danger, action } => (title.clone(), ask_view(title, message, confirm, danger, action)),
                Modal::TypeToConfirm { title, message, expected, confirm, cmd, base } => {
                    (title.clone(), type_to_confirm_view(title, message, expected, confirm, cmd, base))
                }
                Modal::Password { user_id, name, base, refresh } => ("Set password".into(), password_view(user_id, name, base, refresh)),
                Modal::Payment { direction, doc_id, number, open, base, refresh } => {
                    ("Record a payment".into(), payment_view(direction, doc_id, number, open, base, refresh))
                }
                Modal::PrintDoc { kind, id } => ("Print preview".into(), print_doc(kind, id)),
                Modal::Payslip { id } => ("Payslip".into(), print_payslip(id)),
                Modal::Email { candidate_id, base, refresh } => ("E-mail to the candidate".into(), email_view(candidate_id, base, refresh)),
                Modal::Reject { candidate_id, name, base, refresh } => {
                    (format!("Disqualify {name}"), reject_view(candidate_id, name, base, refresh))
                }
                Modal::Feedback { interview_id, base, refresh } => ("Interview feedback".into(), feedback_view(interview_id, base, refresh)),
                Modal::Import { kind } => ("Import data".into(), crate::data_import::import_view(kind)),
                Modal::SendDocument { doc, id } => (format!("E-mail {}", doc.label().to_lowercase()), send_document_view(doc, id)),
                Modal::Notifications => ("Notifications".into(), crate::account::notifications_view()),
                Modal::Preferences => ("Preferences".into(), crate::prefs::preferences_view()),
                Modal::TwoFactor => ("Two-factor sign-in".into(), crate::account::two_factor_view()),
            };
            let dialog = NodeRef::<leptos::html::Div>::new();
            let trap = crate::focus::trap(dialog);
            view! {
                <div class="modal-backdrop" on:click=close></div>
                <div class=class role="dialog" aria-modal="true" aria-label=name tabindex="-1" node_ref=dialog on:keydown=trap>
                    <button class="icon-btn modal-close no-print" title="Close (Esc)" aria-label="Close" on:click=close><Icon name="x"/></button>
                    {body}
                </div>
            }
        })
    }
}

/// A question with Cancel and a button that does it.
fn ask_view(title: String, message: String, confirm: String, danger: bool, action: Arc<dyn Fn() + Send + Sync>) -> AnyView {
    let st = use_app();
    let go = move |_| {
        st.modal.set(None);
        action();
    };
    view! {
        <div class="modal-body">
            <div class={if danger { "modal-icon danger" } else { "modal-icon" }}><Icon name={if danger { "alert" } else { "info" }}/></div>
            <h3>{title}</h3>
            <p class="muted">{message}</p>
        </div>
        <div class="modal-foot">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
            <button class={if danger { "btn danger-solid" } else { "btn primary" }} on:click=go>{confirm}</button>
        </div>
    }
    .into_any()
}

/// A question whose button works once `expected` is typed (case does not matter).
fn type_to_confirm_view(title: String, message: String, expected: String, confirm: String, cmd: Arc<dyn Fn(String) -> Command + Send + Sync>, base: u64) -> AnyView {
    let st = use_app();
    let typed = RwSignal::new(String::new());
    let wanted = expected.trim().to_lowercase();
    let ready = move || typed.with(|t| t.trim().to_lowercase() == wanted);
    let go = move |_| {
        let text = typed.get_untracked();
        st.modal.set(None);
        st.run_from(Some(base), cmd(text), |_| {});
    };
    view! {
        <div class="modal-body">
            <div class="modal-icon danger"><Icon name="alert"/></div>
            <h3>{title}</h3>
            <p class="muted">{message}</p>
            <label class="field">
                <span class="label">{format!("Type {expected} to confirm")}</span>
                <input type="text" autocomplete="off" prop:value=move || typed.get() on:input=move |ev| typed.set(event_target_value(&ev))/>
            </label>
        </div>
        <div class="modal-foot">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
            <button class="btn danger-solid" disabled=move || !ready() on:click=go>{confirm}</button>
        </div>
    }
    .into_any()
}

fn password_view(user_id: Id, name: String, base: u64, refresh: Option<RwSignal<Option<Value>>>) -> AnyView {
    let st = use_app();
    let pw = RwSignal::new(String::new());
    let pw2 = RwSignal::new(String::new());
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let (a, b) = (pw.get_untracked(), pw2.get_untracked());
        if a != b {
            st.toast(false, "The passwords do not match");
            return;
        }
        st.run_from(Some(base), Command::SetPassword { user_id, password: a }, move |_| {
            st.modal.set(None);
            if let Some(r) = refresh {
                r.set(st.db.with_untracked(|d| d.get_value(EntityKind::User, user_id)));
            }
        });
    };
    view! {
        <form on:submit=save>
            <div class="modal-body">
                <div class="modal-icon"><Icon name="key"/></div>
                <h3>"Set password"</h3>
                <p class="muted">"For " <strong>{name}</strong></p>
                <label class="field"><span class="label">"New password"</span>
                    <input type="password" autocomplete="new-password" required on:input=move |ev| pw.set(event_target_value(&ev))/></label>
                <label class="field"><span class="label">"Repeat password"</span>
                    <input type="password" autocomplete="new-password" required on:input=move |ev| pw2.set(event_target_value(&ev))/></label>
            </div>
            <div class="modal-foot">
                <button type="button" class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
                <button type="submit" class="btn primary" disabled=move || st.busy.get()>"Save password"</button>
            </div>
        </form>
    }
    .into_any()
}

fn payment_view(
    direction: PaymentDirection,
    doc_id: u64,
    number: String,
    open: f64,
    base: u64,
    refresh: Option<RwSignal<Option<Value>>>,
) -> AnyView {
    let st = use_app();
    let amount = RwSignal::new(format!("{open:.2}"));
    let date = RwSignal::new(api::today());
    let method = RwSignal::new("Bank transfer".to_string());
    let reference = RwSignal::new(String::new());
    let incoming = direction == PaymentDirection::Incoming;
    let kind = if incoming { EntityKind::Invoice } else { EntityKind::Bill };
    // A document in another currency: its currency, and what the bank
    // booked in the company's (proposed at today's rate).
    let (doc_currency, company, foreign, proposed) = st.db.with_untracked(|d| {
        let own = if incoming {
            d.get::<jerp_core::Invoice>(doc_id).map(|i| i.currency.clone())
        } else {
            d.get::<jerp_core::Bill>(doc_id).map(|b| b.currency.clone())
        }
        .unwrap_or_default();
        let foreign = d.is_foreign(&own);
        let proposed = if foreign { d.to_company(&own, 0.0, open, &api::today()) } else { open };
        (d.currency_of(&own).to_string(), d.company_currency().to_string(), foreign, proposed)
    });
    let booked = RwSignal::new(format!("{proposed:.2}"));
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let amt = amount.get_untracked().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let cmd = if foreign {
            // What the bank booked: the exchange difference is booked with it.
            let (invoice_id, bill_id) = if incoming { (Some(doc_id), None) } else { (None, Some(doc_id)) };
            Command::Finance {
                action: jerp_core::FinanceAction::PayDocument {
                    invoice_id,
                    bill_id,
                    amount: amt,
                    date: date.get_untracked(),
                    bank_account: String::new(),
                    reference: reference.get_untracked(),
                    rest: jerp_core::ItemRest::Open,
                    amount_company: booked.get_untracked().replace(',', ".").parse::<f64>().unwrap_or(0.0),
                },
            }
        } else {
            Command::RegisterPayment {
                direction,
                doc_id,
                amount: amt,
                method: method.get_untracked(),
                date: date.get_untracked(),
                reference: reference.get_untracked(),
            }
        };
        st.run_from(Some(base), cmd, move |_| {
            st.modal.set(None);
            if let Some(r) = refresh {
                r.set(st.db.with_untracked(|d| d.get_value(kind, doc_id)));
            }
        });
    };
    let methods = ["Bank transfer", "Card", "Cash", "Direct debit", "PayPal", "Cheque"];
    view! {
        <form on:submit=submit>
            <div class="modal-body">
                <div class="modal-icon"><Icon name="wallet"/></div>
                <h3>{if incoming { "Register customer payment" } else { "Pay vendor bill" }}</h3>
                <p class="muted">{number} " · open " {fmt::money(open, &doc_currency)}</p>
                <div class="form-grid">
                    <label class="field"><span class="label">{format!("Amount ({doc_currency})")}</span>
                        <input type="number" step="0.01" class="num" prop:value=move || amount.get() on:input=move |ev| amount.set(event_target_value(&ev))/></label>
                    {foreign.then(|| view! {
                        <label class="field"><span class="label">{format!("Booked by the bank ({company})")}</span>
                            <input type="number" step="0.01" class="num" prop:value=move || booked.get() on:input=move |ev| booked.set(event_target_value(&ev))/></label>
                    })}
                    <label class="field"><span class="label">"Date"</span>
                        <input type="date" prop:value=move || date.get() on:input=move |ev| date.set(event_target_value(&ev))/></label>
                    <label class="field"><span class="label">"Method"</span>
                        <select on:change=move |ev| method.set(event_target_value(&ev))>
                            {methods.into_iter().map(|m| view! { <option value=m>{m}</option> }).collect_view()}
                        </select></label>
                    <label class="field"><span class="label">"Reference"</span>
                        <input type="text" placeholder="Bank reference" on:input=move |ev| reference.set(event_target_value(&ev))/></label>
                </div>
            </div>
            <div class="modal-foot">
                <button type="button" class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
                <button type="submit" class="btn primary" disabled=move || st.busy.get()><Icon name="check"/><span>"Record payment"</span></button>
            </div>
        </form>
    }
    .into_any()
}

/// Compose a candidate e-mail from a template, open it in the mail app and log it.
fn email_view(candidate_id: u64, base: u64, refresh: Option<RwSignal<Option<Value>>>) -> AnyView {
    let st = use_app();
    let me = st.username();
    let (to, name, templates, stage) = st.db.with_untracked(|d| {
        let c = d.get::<jerp_core::Candidate>(candidate_id).cloned().unwrap_or_default();
        let t: Vec<(u64, String, jerp_core::Stage)> = d.email_templates.iter().map(|t| (t.id, t.name.clone(), t.stage)).collect();
        (c.email.clone(), c.full_name(), t, c.stage)
    });
    let first = templates.iter().find(|t| t.2 == stage).or(templates.first()).map(|t| t.0);
    let initial = first.map(|t| st.db.with_untracked(|d| d.render_template(t, candidate_id, &me))).unwrap_or_default();
    let subject = RwSignal::new(initial.0);
    let body = RwSignal::new(initial.1);
    let me2 = me.clone();
    let pick = move |ev: leptos::ev::Event| {
        if let Ok(t) = event_target_value(&ev).parse::<u64>() {
            let (s, b) = st.db.with_untracked(|d| d.render_template(t, candidate_id, &me2));
            subject.set(s);
            body.set(b);
        }
    };
    let to2 = to.clone();
    let mailto = move || {
        format!(
            "mailto:{}?subject={}&body={}",
            String::from(js_sys::encode_uri_component(&to2)).replace("%40", "@"),
            String::from(js_sys::encode_uri_component(&subject.get())),
            String::from(js_sys::encode_uri_component(&body.get()))
        )
    };
    let log = move |_| {
        let cmd = Command::EmailCandidate { id: candidate_id, subject: subject.get_untracked(), body: body.get_untracked() };
        st.run_from(Some(base), cmd, move |_| {
            st.modal.set(None);
            if let Some(r) = refresh {
                r.set(st.db.with_untracked(|d| d.get_value(EntityKind::Candidate, candidate_id)));
            }
        });
    };
    view! {
        <div class="modal-body">
            <div class="modal-icon"><Icon name="mail"/></div>
            <h3>"E-mail " {name}</h3>
            <p class="muted">{to}</p>
            <label class="field">
                <span class="label">"Template"</span>
                <select on:change=pick>
                    {templates.into_iter().map(|(id, n, _)| view! { <option value=id.to_string() prop:selected={Some(id) == first}>{n}</option> }).collect_view()}
                </select>
            </label>
            <label class="field">
                <span class="label">"Subject"</span>
                <input type="text" prop:value=move || subject.get() on:input=move |ev| subject.set(event_target_value(&ev))/>
            </label>
            <label class="field">
                <span class="label">"Message"</span>
                <textarea rows="10" prop:value=move || body.get() on:input=move |ev| body.set(event_target_value(&ev))></textarea>
            </label>
            <p class="muted small">"Open in mail app starts your e-mail program with this message. Log as sent keeps a copy in the candidate's comments."</p>
        </div>
        <div class="modal-foot">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
            <a class="btn ghost" href=mailto target="_blank" rel="noopener"><Icon name="send"/><span>"Open in mail app"</span></a>
            <button class="btn primary" on:click=log disabled=move || st.busy.get()><Icon name="check"/><span>"Log as sent"</span></button>
        </div>
    }
    .into_any()
}

/// Styles of a document sent as an e-mail attachment: the page has to look
/// right on its own, without the app's style sheet.
const MAIL_DOC_CSS: &str = "body{font-family:system-ui,-apple-system,'Segoe UI',Roboto,sans-serif;color:#1f2430;margin:0;background:#fff}\
.doc{max-width:800px;margin:0 auto;padding:40px 44px 24px;display:flex;flex-direction:column;gap:22px}\
.doc-head{display:flex;justify-content:space-between;gap:20px;align-items:flex-start}\
.doc-brand{display:flex;gap:14px}.doc-brand>div,.doc-meta>div{display:flex;flex-direction:column}\
.doc-brand span{color:#5b6170;font-size:13px}.doc-title{text-align:right}.doc-title h2{font-size:28px;color:#5b4ee0;margin:0}\
.doc-number{font-weight:650;color:#5b6170}.doc-meta{display:flex;justify-content:space-between;gap:20px;padding:16px;background:#f4f5f8;border-radius:12px}\
.doc-dates{display:flex;gap:26px}.eyebrow{font-size:11px;text-transform:uppercase;letter-spacing:.06em;color:#8a90a0}\
table{width:100%;border-collapse:collapse}th,td{padding:8px 10px;border-bottom:1px solid #e6e8ee;text-align:left;font-size:14px}\
th{background:#f4f5f8;font-weight:600}.num{text-align:right;font-variant-numeric:tabular-nums}\
.doc-totals{width:320px;margin-left:auto}.grand td{font-weight:700;font-size:16px}.muted{color:#5b6170}\
.doc-notes{color:#5b6170}.doc-letter,.doc-letter-plain{white-space:pre-wrap;line-height:1.6}\
.doc-foot{text-align:center;font-size:12px;color:#8a90a0;border-top:1px solid #e6e8ee;padding-top:14px}\
svg{max-width:48px;max-height:48px}@media print{.doc{padding:0}}\
.doc-logo{max-height:56px;max-width:200px;object-fit:contain}.doc-head.logo-right{flex-direction:row-reverse}\
.doc-head.logo-right .doc-title{text-align:left}.doc-head.logo-right .doc-brand{flex-direction:row-reverse;text-align:right}\
.doc-terms{white-space:pre-wrap;font-size:13px}.doc-foot.cols{text-align:left}.doc-foot-note{text-align:center;margin-bottom:10px}\
.doc-foot-cols{display:grid;grid-template-columns:repeat(auto-fit,minmax(140px,1fr));gap:12px}.doc-foot-cols>div{display:flex;flex-direction:column}";

/// E-mail a document (company server): the text from the company's
/// template, the printable page attached. Elsewhere: how to send it by hand.
fn send_document_view(doc: jerp_core::DocMail, id: u64) -> AnyView {
    let st = use_app();
    let kind = doc.kind();
    let me = st.username();
    let draft = st.db.with_untracked(|d| d.document_mail(doc, id, &me));
    let draft = match draft {
        Ok(d) => d,
        Err(e) => return view! { <div class="modal-body"><p class="muted">{e}</p></div> }.into_any(),
    };
    let to = RwSignal::new(draft.to.clone());
    let cc = RwSignal::new(String::new());
    let subject = RwSignal::new(draft.subject.clone());
    let body = RwSignal::new(draft.body.clone());
    let file = draft.attachment_name.clone();
    let mailto = move || {
        let enc = |x: &str| String::from(js_sys::encode_uri_component(x));
        format!("mailto:{}?subject={}&body={}", enc(&to.get()).replace("%40", "@"), enc(&subject.get()), enc(&body.get()))
    };
    if !api::is_server() {
        return view! {
            <div class="modal-body">
                <div class="modal-icon"><Icon name="mail"/></div>
                <h3>{format!("E-mail {}", doc.label().to_lowercase())}</h3>
                <p class="muted">"Sending e-mail from JERP needs the company server. Print the document (or save it as PDF), then open your e-mail program with this message and attach it."</p>
                <label class="field"><span class="label">"To"</span>
                    <input type="email" prop:value=move || to.get() on:input=move |ev| to.set(event_target_value(&ev))/></label>
                <label class="field"><span class="label">"Subject"</span>
                    <input type="text" prop:value=move || subject.get() on:input=move |ev| subject.set(event_target_value(&ev))/></label>
                <label class="field"><span class="label">"Message"</span>
                    <textarea rows="8" prop:value=move || body.get() on:input=move |ev| body.set(event_target_value(&ev))></textarea></label>
            </div>
            <div class="modal-foot">
                <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Close"</button>
                <button class="btn ghost" on:click=move |_| st.modal.set(Some(Modal::PrintDoc { kind, id }))><Icon name="printer"/><span>"Print / PDF"</span></button>
                <a class="btn primary" href=mailto target="_blank" rel="noopener"><Icon name="send"/><span>"Open in mail app"</span></a>
            </div>
        }
        .into_any();
    }
    // The printable page, drawn out of sight: its HTML is the attachment.
    let page = NodeRef::<leptos::html::Div>::new();
    let send = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let html = page
            .get_untracked()
            .and_then(|el| el.query_selector(".print-area").ok().flatten())
            .map(|el| el.outer_html())
            .unwrap_or_default();
        let title = subject.get_untracked().replace(['<', '>', '&'], " ");
        let attachment = if html.is_empty() {
            String::new()
        } else {
            // The company's paper, typeface and title color, fixed for a page on its own.
            let look = st.db.with_untracked(|d| jerp_core::branding::document_css(&d.settings.branding, true));
            format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{title}</title><style>{MAIL_DOC_CSS}{look}</style></head><body>{html}</body></html>")
        };
        let cmd = Command::SendDocument {
            doc,
            id,
            to: to.get_untracked(),
            cc: cc.get_untracked(),
            subject: subject.get_untracked(),
            body: body.get_untracked(),
            attachment,
        };
        st.run(cmd, move |_| st.modal.set(None));
    };
    view! {
        <form on:submit=send>
            <div class="modal-body">
                <div class="modal-icon"><Icon name="mail"/></div>
                <h3>{format!("E-mail {}", doc.label().to_lowercase())}</h3>
                <div class="form-grid">
                    <label class="field"><span class="label">"To" <em class="req">" *"</em></span>
                        <input type="text" required placeholder="name@example.com" prop:value=move || to.get() on:input=move |ev| to.set(event_target_value(&ev))/></label>
                    <label class="field"><span class="label">"Copy to (Cc)"</span>
                        <input type="text" placeholder="Separate several with commas" prop:value=move || cc.get() on:input=move |ev| cc.set(event_target_value(&ev))/></label>
                </div>
                <label class="field"><span class="label">"Subject"</span>
                    <input type="text" required prop:value=move || subject.get() on:input=move |ev| subject.set(event_target_value(&ev))/></label>
                <label class="field"><span class="label">"Message"</span>
                    <textarea rows="10" prop:value=move || body.get() on:input=move |ev| body.set(event_target_value(&ev))></textarea></label>
                <p class="muted small"><Icon name="file"/>" Attached: " <strong>{file}</strong>" (the printable page; the recipient opens it in a browser and can print it or save it as PDF). The e-mail is noted on the record."</p>
                <div class="mail-doc" node_ref=page aria-hidden="true">{print_doc(kind, id)}</div>
            </div>
            <div class="modal-foot">
                <button type="button" class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
                <button type="submit" class="btn primary" disabled=move || st.busy.get()><Icon name="send"/><span>"Send"</span></button>
            </div>
        </form>
    }
    .into_any()
}

/// Disqualify a candidate with a reason.
fn reject_view(candidate_id: u64, name: String, base: u64, refresh: Option<RwSignal<Option<Value>>>) -> AnyView {
    let st = use_app();
    let reason = RwSignal::new("NotQualified".to_string());
    let go = move |_| {
        st.run_from(Some(base), Command::RejectCandidate { id: candidate_id, reason: reason.get_untracked() }, move |_| {
            st.modal.set(None);
            if let Some(r) = refresh {
                r.set(st.db.with_untracked(|d| d.get_value(EntityKind::Candidate, candidate_id)));
            }
        });
    };
    let reasons: Vec<&'static str> = jerp_core::RejectReason::ALL.iter().copied().filter(|r| *r != "Unspecified").collect();
    view! {
        <div class="modal-body">
            <div class="modal-icon danger"><Icon name="x"/></div>
            <h3>"Disqualify " {name}</h3>
            <p class="muted">"The candidate moves to Rejected and open offers are withdrawn. The reason appears in the recruiting reports."</p>
            <label class="field">
                <span class="label">"Reason"</span>
                <select on:change=move |ev| reason.set(event_target_value(&ev))>
                    {reasons.into_iter().map(|r| view! { <option value=r prop:selected={r == "NotQualified"}>{fmt::humanize(r)}</option> }).collect_view()}
                </select>
            </label>
        </div>
        <div class="modal-foot">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
            <button class="btn danger-solid" on:click=go disabled=move || st.busy.get()>"Disqualify"</button>
        </div>
    }
    .into_any()
}

/// The interviewer's scorecard, recommendation and notes.
fn feedback_view(interview_id: u64, base: u64, refresh: Option<RwSignal<Option<Value>>>) -> AnyView {
    let st = use_app();
    let data = st.db.with_untracked(|d| {
        d.get::<jerp_core::Interview>(interview_id).cloned().map(|i| {
            let who = i.candidate_id.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default();
            // Criteria from the job when the interview has none yet.
            let ratings = if i.ratings.is_empty() { i.candidate_id.map(|c| d.scorecard_template(c)).unwrap_or_default() } else { i.ratings.clone() };
            (i, who, ratings)
        })
    });
    let Some((i, who, ratings)) = data else {
        return view! { <div class="modal-body">"Not found"</div> }.into_any();
    };
    let has_criteria = !ratings.is_empty();
    let rows: Vec<(usize, String, u32)> = ratings.iter().enumerate().map(|(k, r)| (k, r.criterion.clone(), r.score)).collect();
    let scores: RwSignal<Vec<jerp_core::CriterionScore>> = RwSignal::new(ratings);
    let current = if i.recommendation == jerp_core::Recommendation::Pending { String::new() } else { i.recommendation.as_str().to_string() };
    let rec = RwSignal::new(current.clone());
    let text = RwSignal::new(i.feedback.clone());
    let overall = RwSignal::new(i.score);
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some(recommendation) = jerp_core::Recommendation::parse(&rec.get_untracked()) else {
            st.toast(false, "Choose a recommendation");
            return;
        };
        let cmd = Command::RecordFeedback {
            id: interview_id,
            ratings: scores.get_untracked(),
            recommendation,
            feedback: text.get_untracked(),
            // With criteria, the overall score is their average.
            score: if has_criteria { 0 } else { overall.get_untracked() },
        };
        st.run_from(Some(base), cmd, move |_| {
            st.modal.set(None);
            if let Some(r) = refresh {
                r.set(st.db.with_untracked(|d| d.get_value(EntityKind::Interview, interview_id)));
            }
        });
    };
    let stars = |n: u32| if n == 0 { "Not rated".to_string() } else { "★".repeat(n as usize) };
    let criteria = rows
        .into_iter()
        .map(|(k, name, score)| {
            let pick = move |ev: leptos::ev::Event| {
                let x = event_target_value(&ev).parse::<u32>().unwrap_or(0);
                scores.update(|v| {
                    if let Some(r) = v.get_mut(k) {
                        r.score = x;
                    }
                });
            };
            view! {
                <label class="field">
                    <span class="label">{name}</span>
                    <select on:change=pick>
                        {(0..=5u32).map(|n| view! { <option value=n.to_string() prop:selected={n == score}>{stars(n)}</option> }).collect_view()}
                    </select>
                </label>
            }
        })
        .collect_view();
    let overall_view = (!has_criteria).then(|| {
        let now = i.score;
        view! {
            <label class="field">
                <span class="label">"Overall score"</span>
                <select on:change=move |ev| overall.set(event_target_value(&ev).parse::<u32>().unwrap_or(0))>
                    {(0..=5u32).map(|n| view! { <option value=n.to_string() prop:selected={n == now}>{stars(n)}</option> }).collect_view()}
                </select>
            </label>
        }
    });
    let choices = ["StrongYes", "Yes", "No", "StrongNo"];
    let when = format!("{} {} · {}", fmt::date(&i.date), i.time, fmt::humanize(i.kind.as_str()));
    let initial = i.feedback.clone();
    view! {
        <form on:submit=save>
            <div class="modal-body">
                <div class="modal-icon"><Icon name="star"/></div>
                <h3>"Feedback on " {who}</h3>
                <p class="muted">{when}</p>
                {criteria}
                {overall_view}
                <label class="field">
                    <span class="label">"Recommendation" <em class="req">" *"</em></span>
                    <select required=true on:change=move |ev| rec.set(event_target_value(&ev))>
                        <option value="">"Choose…"</option>
                        {choices.into_iter().map(|r| view! { <option value=r prop:selected={r == current}>{fmt::humanize(r)}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field">
                    <span class="label">"Feedback"</span>
                    <textarea rows="5" placeholder="What went well, what did not, and why you recommend this" prop:value=initial
                        on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                </label>
                <p class="muted small">"Saving completes the interview. Recruiting sees your feedback on the candidate."</p>
            </div>
            <div class="modal-foot">
                <button type="button" class="btn ghost" on:click=move |_| st.modal.set(None)>"Cancel"</button>
                <button type="submit" class="btn primary" disabled=move || st.busy.get()>"Save feedback"</button>
            </div>
        </form>
    }
    .into_any()
}

/// Printable offer letter.
fn print_offer(id: u64) -> AnyView {
    let st = use_app();
    let data = st.db.with_untracked(|d| {
        d.get::<jerp_core::Offer>(id).cloned().map(|o| {
            let c = o.candidate_id.and_then(|c| d.get::<jerp_core::Candidate>(c)).cloned().unwrap_or_default();
            let job = o.job_id.and_then(|j| d.get::<jerp_core::Job>(j)).cloned().unwrap_or_default();
            let dept = job.department_id.map(|x| d.title_of(EntityKind::Department, x)).unwrap_or_default();
            let manager = job.hiring_manager_id.map(|x| d.title_of(EntityKind::Employee, x)).unwrap_or_default();
            (o, c, job, dept, manager, d.settings.clone())
        })
    });
    let Some((o, c, job, dept, manager, s)) = data else {
        return view! { <div class="modal-body">"Not found"</div> }.into_any();
    };
    let cur = s.currency.clone();
    let sender = st.user.with_untracked(|u| u.as_ref().map(|u| u.full_name.clone()).unwrap_or_default());
    let terms: Vec<String> = o.terms.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect();
    view! {
        <div class="print-area doc">
            <div class={head_class()}>
                <div class="doc-brand">
                    <DocLogo/>
                    <div>
                        <strong>{s.company_name.clone()}</strong>
                        <span>{s.address.clone()}</span>
                        <span>{format!("{} · {}", s.city, s.country)}</span>
                    </div>
                </div>
                <div class="doc-title"><h2>"Offer of employment"</h2><span class="doc-number">{o.number.clone()}</span></div>
            </div>
            <div class="doc-meta">
                <div>
                    <span class="eyebrow">"For"</span>
                    <strong>{c.full_name()}</strong>
                    <span>{c.email.clone()}</span>
                </div>
                <div class="doc-dates">
                    <div><span class="eyebrow">"Date"</span><strong>{fmt::date(&if o.sent_on.is_empty() { api::today() } else { o.sent_on.clone() })}</strong></div>
                    <div><span class="eyebrow">"Valid until"</span><strong>{fmt::date(&o.expires_on)}</strong></div>
                </div>
            </div>
            <p class="doc-letter-plain">{format!("Dear {},", c.first_name)}</p>
            <p class="doc-letter-plain">{format!(
                "We are delighted to offer you the position of {} at {}. We were impressed by your experience and are confident you will be a great addition to the team.",
                if job.title.is_empty() { "our new team member".to_string() } else { job.title.clone() },
                s.company_name
            )}</p>
            <table class="table doc-lines">
                <tbody>
                    <tr><td>"Position"</td><td class="num">{job.title.clone()}</td></tr>
                    {(!dept.is_empty()).then(|| view! { <tr><td>"Department"</td><td class="num">{dept.clone()}</td></tr> })}
                    {(!manager.is_empty()).then(|| view! { <tr><td>"Reports to"</td><td class="num">{manager.clone()}</td></tr> })}
                    <tr><td>"Employment type"</td><td class="num">{fmt::humanize(o.employment_type.as_str())}</td></tr>
                    <tr><td>"Location"</td><td class="num">{job.location.clone()}</td></tr>
                    <tr><td>"Start date"</td><td class="num">{fmt::date(&o.start_date)}</td></tr>
                    <tr><td>"Yearly gross salary"</td><td class="num">{fmt::money(o.salary, &cur)}</td></tr>
                    {(o.bonus > 0.0).then(|| view! { <tr><td>"Signing bonus"</td><td class="num">{fmt::money(o.bonus, &cur)}</td></tr> })}
                    {(o.vacation_days > 0.0).then(|| view! { <tr><td>"Vacation days per year"</td><td class="num">{fmt::num(o.vacation_days)}</td></tr> })}
                </tbody>
            </table>
            {terms.into_iter().map(|t| view! { <p class="doc-letter-plain small">{t}</p> }).collect_view()}
            <p class="doc-letter-plain">"Please confirm your acceptance by signing below and returning a copy by the date above. We look forward to welcoming you."</p>
            <div class="signatures">
                <div><span class="sig-line"></span><span>{format!("{} · {}", sender, s.company_name)}</span></div>
                <div><span class="sig-line"></span><span>{format!("{} · accepted on", c.full_name())}</span></div>
            </div>
        </div>
        <div class="modal-foot no-print">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Close"</button>
            <button class="btn primary" on:click=move |_| api::print()><Icon name="printer"/><span>"Print / PDF"</span></button>
        </div>
    }
    .into_any()
}

fn print_doc(kind: EntityKind, id: u64) -> AnyView {
    let st = use_app();
    if kind == EntityKind::Offer {
        return print_offer(id);
    }
    if kind == EntityKind::Transfer {
        return print_transfer(id);
    }
    if kind == EntityKind::Rfq {
        return crate::entity::print_rfq(id);
    }
    if matches!(kind, EntityKind::Delivery | EntityKind::Receipt | EntityKind::StockCount) {
        return print_goods_note(kind, id);
    }
    let Some(v) = st.db.with_untracked(|d| d.get_value(kind, id)) else {
        return view! { <div class="modal-body">"Not found"</div> }.into_any();
    };
    // Documents to a customer are in its language (else the company's).
    let lang: &'static str = st.db.with_untracked(|d| match kind {
        EntityKind::Invoice | EntityKind::SalesOrder | EntityKind::ReturnOrder => d.document_language(vid(&v, "customer_id")),
        _ => jerp_core::lang::code(&d.settings.sales.default_language),
    });
    let en = lang == "en";
    let t = move |x: &'static str| jerp_core::lang::tr(lang, x);
    let ldate = move |iso: &str| if en { fmt::date(iso) } else { jerp_core::lang::date(lang, iso) };
    let (s, partner_label, partner_key, due_label, due_key) = (
        st.db.with_untracked(|d| d.settings.clone()),
        if matches!(kind, EntityKind::Invoice | EntityKind::SalesOrder | EntityKind::ReturnOrder) { "Bill to" } else { "Vendor" },
        if matches!(kind, EntityKind::Invoice | EntityKind::SalesOrder | EntityKind::ReturnOrder) { "customer_id" } else { "vendor_id" },
        match kind {
            EntityKind::SalesOrder => "Delivery",
            EntityKind::PurchaseOrder => "Expected",
            EntityKind::ReturnOrder => "Reason",
            _ => "Due date",
        },
        match kind {
            EntityKind::SalesOrder => "delivery_date",
            EntityKind::PurchaseOrder => "expected_date",
            EntityKind::ReturnOrder => "reason",
            _ => "due_date",
        },
    );
    // What a vendor's credit note "paid" is what of it was used: not shown.
    let paid = if v.get("credit_note").and_then(Value::as_bool).unwrap_or(false) { 0.0 } else { v.get("paid").and_then(|x| x.as_f64()).unwrap_or(0.0) };
    let reminder = if kind == EntityKind::Invoice && matches!(vstr(&v, "status").as_str(), "Posted" | "Partial") {
        v.get("reminder_level").and_then(|x| x.as_u64()).unwrap_or(0)
    } else {
        0
    };
    // A posted invoice that was cancelled prints as the credit note that cancelled it.
    let cancelled_by = (kind == EntityKind::Invoice && vstr(&v, "status") == "Cancelled").then(|| vstr(&v, "credit_note")).filter(|n| !n.is_empty());
    let vendor_credit = kind == EntityKind::Bill && v.get("credit_note").and_then(Value::as_bool).unwrap_or(false);
    let title = t(match (kind, vstr(&v, "status").as_str()) {
        (EntityKind::Invoice, _) if cancelled_by.is_some() => "Credit note",
        (EntityKind::Bill, _) if vendor_credit => "Vendor credit note",
        (EntityKind::Invoice, _) if reminder >= 3 => "Final notice",
        (EntityKind::Invoice, _) if reminder == 2 => "Second reminder",
        (EntityKind::Invoice, _) if reminder == 1 => "Payment reminder",
        (EntityKind::ReturnOrder, "Credited") => "Credit note",
        (EntityKind::ReturnOrder, _) => "Return authorisation",
        (EntityKind::SalesOrder, "Quotation") => "Quotation",
        (EntityKind::SalesOrder, _) => "Order confirmation",
        (EntityKind::PurchaseOrder, _) => "Purchase order",
        (EntityKind::Bill, _) => "Vendor bill",
        _ => "Invoice",
    });
    // The company's own dunning letters (Company settings → Finance), in English.
    let letter = (en && reminder > 0)
        .then(|| {
            st.db.with_untracked(|d| {
                if d.settings.finance.dunning_levels.is_empty() {
                    return None;
                }
                d.get::<jerp_core::Invoice>(vid(&v, "id").unwrap_or(0)).and_then(|inv| d.reminder_letter(inv, &crate::api::today()))
            })
        })
        .flatten();
    let title = match &letter {
        Some((custom, _)) if !custom.trim().is_empty() => custom.clone(),
        _ => title.to_string(),
    };
    let partner = vid(&v, partner_key).and_then(|pid| {
        st.db.with_untracked(|d| {
            if partner_key == "customer_id" {
                d.get::<jerp_core::Customer>(pid).map(|c| (c.name.clone(), c.contact_person.clone(), c.address.clone(), format!("{} {}", c.city, c.country), c.tax_id.clone()))
            } else {
                d.get::<jerp_core::Vendor>(pid).map(|c| (c.name.clone(), c.contact_person.clone(), c.address.clone(), format!("{} {}", c.city, c.country), c.tax_id.clone()))
            }
        })
    });
    let lines: Vec<DocLine> = serde_json::from_value(v.get("lines").cloned().unwrap_or(Value::Null)).unwrap_or_default();
    // A credit note shows what was booked, which can differ from its lines by a cent.
    let credited = st.db.with_untracked(|d| {
        d.get::<jerp_core::ReturnOrder>(id).filter(|r| kind == EntityKind::ReturnOrder && r.status == jerp_core::ReturnStatus::Credited).map(|r| d.credited_amounts(r))
    });
    let (sub, tax, total) = credited.unwrap_or_else(|| totals(&lines));
    // In the document's currency.
    let cur = st.db.with_untracked(|d| d.currency_of(&vstr(&v, "currency")).to_string());
    let money = |x: f64| if en { fmt::money(x, &cur) } else { jerp_core::lang::money(lang, x, &cur) };
    // The addresses as on the document (kept from when it was made), and
    // what the customer needs to find it again.
    let customer_doc = partner_key == "customer_id";
    let address_lines = |key: &str| -> Vec<String> { vstr(&v, key).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect() };
    let bill_lines = if customer_doc { address_lines("billing_address") } else { Vec::new() };
    let ship_lines = if customer_doc { address_lines("ship_address") } else { Vec::new() };
    let ship_lines = if ship_lines == bill_lines { Vec::new() } else { ship_lines };
    let customer_no = if customer_doc {
        vid(&v, "customer_id").and_then(|c| st.db.with_untracked(|d| d.get::<jerp_core::Customer>(c).map(|c| c.number.clone()))).unwrap_or_default()
    } else {
        String::new()
    };
    let reference = vstr(&v, "customer_reference");
    let person = |key: &str, of: EntityKind| vid(&v, key).map(|x| st.db.with_untracked(|d| d.title_of(of, x))).unwrap_or_default();
    let contact = person("contact_id", EntityKind::Contact);
    let salesperson = person("owner_id", EntityKind::User);
    let valid_until = if kind == EntityKind::SalesOrder && vstr(&v, "status") == "Quotation" { vstr(&v, "valid_until") } else { String::new() };
    // Without this column a discounted line would not add up for the reader.
    let discounts = lines.iter().any(|l| l.discount_pct != 0.0);
    let rows = lines
        .iter()
        .map(|l| {
            view! {
                <tr>
                    <td>{l.description.clone()}</td>
                    <td class="num">{fmt::num(l.quantity)}</td>
                    <td class="num">{money(l.unit_price)}</td>
                    {discounts.then(|| view! { <td class="num">{if l.discount_pct == 0.0 { "—".to_string() } else { format!("{}%", fmt::num(l.discount_pct)) }}</td> })}
                    <td class="num">{format!("{}%", fmt::num(l.tax_rate))}</td>
                    <td class="num">{money(l.subtotal())}</td>
                </tr>
            }
        })
        .collect_view();
    let notes = vstr(&v, "notes");
    // The number on the page: a credit note's own, "Draft" before posting.
    let credit_number = (kind == EntityKind::ReturnOrder).then(|| vstr(&v, "credit_number")).filter(|n| !n.is_empty());
    let shown_number = match (&cancelled_by, &credit_number, vstr(&v, "number")) {
        (Some(n), _, _) | (None, Some(n), _) => n.clone(),
        (None, None, n) if n.is_empty() => "Draft".to_string(),
        (None, None, n) => n,
    };
    // What a credit note refers to.
    let credits = if cancelled_by.is_some() {
        Some(if en {
            format!("Cancels invoice {} of {} in full.", vstr(&v, "number"), fmt::date(&vstr(&v, "date")))
        } else {
            jerp_core::lang::credit_reference(lang, jerp_core::lang::CreditOf::Cancels { invoice: &vstr(&v, "number"), date: &vstr(&v, "date") })
        })
    } else if credit_number.is_some() {
        let invoice = vid(&v, "invoice_id").map(|i| st.db.with_untracked(|d| d.title_of(EntityKind::Invoice, i)));
        Some(match invoice {
            _ if !en => jerp_core::lang::credit_reference(lang, jerp_core::lang::CreditOf::Return { invoice: invoice.as_deref(), ret: &vstr(&v, "number") }),
            Some(i) => format!("Credit for invoice {i} (return {}).", vstr(&v, "number")),
            None => format!("Credit for return {}.", vstr(&v, "number")),
        })
    } else if vendor_credit {
        vid(&v, "credits_bill_id").map(|b| format!("Credits bill {}.", st.db.with_untracked(|d| d.title_of(EntityKind::Bill, b))))
    } else {
        None
    };
    // What a customer needs to pay: the terms, and where to.
    let is_invoice = kind == EntityKind::Invoice && cancelled_by.is_none();
    let date = match &cancelled_by {
        Some(_) => vstr(&v, "credit_note_date"),
        None => vstr(&v, "date"),
    };
    let due = vstr(&v, "due_date");
    // A payment term with an early-payment discount (or its own text) is printed as it is.
    let term_note = (is_invoice && en)
        .then(|| st.db.with_untracked(|d| d.get::<jerp_core::Invoice>(vid(&v, "id").unwrap_or(0)).and_then(|inv| d.payment_term_note(inv))))
        .flatten();
    let terms = (is_invoice && !due.is_empty()).then(|| match jerp_core::util::days_between(&date, &due) {
        _ if term_note.is_some() => term_note.clone().unwrap_or_default(),
        days if !en => jerp_core::lang::payment_terms(lang, days, &due),
        days if days <= 0 => "Payable immediately without deduction.".to_string(),
        days => format!("Payable within {days} days without deduction, by {}.", fmt::date(&due)),
    });
    let bank = (is_invoice && !s.bank_iban.trim().is_empty()).then(|| {
        if !en {
            return jerp_core::lang::bank_details(lang, &s.bank_iban, &s.bank_bic, &vstr(&v, "number"));
        }
        let bic = if s.bank_bic.trim().is_empty() { String::new() } else { format!(" · BIC {}", s.bank_bic.trim()) };
        format!("Please transfer to IBAN {}{bic}, quoting {}.", s.bank_iban.trim(), vstr(&v, "number"))
    });
    // The service date: as entered (a day or a period), else when the
    // goods of the order went out.
    let (service_date, service_from, service_to) = (vstr(&v, "service_date"), vstr(&v, "service_from"), vstr(&v, "service_to"));
    let delivered: Option<(&'static str, String)> = if !service_from.is_empty() && !service_to.is_empty() {
        Some(("Service period", format!("{} – {}", ldate(&service_from), ldate(&service_to))))
    } else if !service_date.is_empty() {
        Some(("Delivery / service date", ldate(&service_date)))
    } else if kind == EntityKind::Invoice {
        st.db
            .with_untracked(|d| d.get::<jerp_core::Invoice>(id).and_then(|inv| d.delivery_date_of(inv)))
            .map(|d| ("Delivery date", ldate(&d)))
    } else {
        None
    };
    // A credit note has nothing due: it shows what it credits instead.
    let is_credit = cancelled_by.is_some() || credit_number.is_some() || vendor_credit;
    let buyer_reference = if kind == EntityKind::Invoice { vstr(&v, "buyer_reference") } else { String::new() };
    // VAT per code, and the notes the codes need (exempt, reverse charge …).
    let taxed = matches!(kind, EntityKind::Invoice | EntityKind::Bill | EntityKind::SalesOrder | EntityKind::ReturnOrder | EntityKind::PurchaseOrder);
    let breakdown = if taxed { st.db.with_untracked(|d| jerp_core::vat_breakdown(d, &lines)) } else { Vec::new() };
    let mut code_notes: Vec<String> = Vec::new();
    // In another currency: the rate it was booked at, and its VAT in the company's currency.
    let rate = v.get("exchange_rate").and_then(Value::as_f64).unwrap_or(0.0);
    if rate > 0.0 && cur != s.currency.trim().to_uppercase() {
        let own = s.currency.trim().to_uppercase();
        let vat = jerp_core::money::sum(lines.iter().map(|l| jerp_core::money::convert(l.tax(), rate)));
        code_notes.push(format!("Exchange rate: 1 {cur} = {rate} {own}. VAT in {own}: {}", fmt::money(vat, &own)));
    }
    for (c, _, _) in &breakdown {
        let n = c.invoice_note();
        if !n.is_empty() && !code_notes.contains(&n) {
            code_notes.push(n);
        }
    }
    let show_breakdown = breakdown.len() > 1 || breakdown.iter().any(|(c, _, _)| !c.kind.charged() || c.kind.self_assessed());
    let breakdown_rows = show_breakdown.then(|| {
        breakdown
            .iter()
            .map(|(c, net, tax)| {
                let name = if c.kind.charged() { format!("VAT {}% on {}", fmt::num(c.charged_rate()), fmt::money(*net, &cur)) } else { format!("{} on {}", c.name, fmt::money(*net, &cur)) };
                view! { <div class="muted"><span>{name}</span><span>{fmt::money(*tax, &cur)}</span></div> }
            })
            .collect_view()
    });
    // Sales documents carry the company's legal details; a document to a
    // vendor or from one (a bill) keeps the short footer.
    let sales = matches!(kind, EntityKind::Invoice | EntityKind::SalesOrder | EntityKind::ReturnOrder);
    let footer_lines: Vec<String> = if sales && s.legal.print_footer {
        let mut l = jerp_core::legal_footer(&s);
        if !s.invoice_footer.trim().is_empty() {
            l.insert(0, s.invoice_footer.trim().to_string());
        }
        l
    } else {
        vec![[s.invoice_footer.trim().to_string(), if s.tax_id.trim().is_empty() { String::new() } else { format!("VAT ID {}", s.tax_id.trim()) }]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")]
    };
    // In columns (address, contact, register, bank) when the company chose so.
    let columns = (sales && s.legal.print_footer && s.branding.document.footer_columns).then(|| jerp_core::branding::footer_columns(&s));
    let footer_class = if columns.is_some() { "doc-foot cols" } else { "doc-foot" };
    let footer = match columns {
        Some(cols) => {
            let note = s.invoice_footer.trim().to_string();
            view! {
                {(!note.is_empty()).then(|| view! { <div class="doc-foot-note">{note}</div> })}
                <div class="doc-foot-cols">
                    {cols.into_iter().map(|c| view! { <div>{c.into_iter().map(|l| view! { <span>{l}</span> }).collect_view()}</div> }).collect_view()}
                </div>
            }
            .into_any()
        }
        None => footer_lines.into_iter().map(|l| view! { <div>{l}</div> }).collect_view().into_any(),
    };
    // The company's own terms for quotations, order confirmations and invoices.
    let doc_terms = {
        let d = &s.branding.document;
        let text = match (kind, vstr(&v, "status").as_str()) {
            (EntityKind::SalesOrder, "Quotation") => d.quote_terms.trim(),
            (EntityKind::SalesOrder, _) => d.order_terms.trim(),
            (EntityKind::Invoice, _) if reminder == 0 && !is_credit => d.invoice_terms.trim(),
            _ => "",
        };
        (!text.is_empty()).then(|| text.to_string())
    };
    // What the invoice still lacks to meet the legal requirements (not printed).
    // Not for a customer looking at it in the customer portal.
    let staff = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role != jerp_core::Role::Customer));
    let problems = if sales && staff { jerp_core::legal_problems(&s) } else { Vec::new() };
    // E-invoices: posted invoices, their credit notes and credited returns.
    let einvoice = match kind {
        EntityKind::Invoice => matches!(vstr(&v, "status").as_str(), "Posted" | "Partial" | "Paid" | "Cancelled"),
        EntityKind::ReturnOrder => credit_number.is_some(),
        _ => false,
    };
    let xml_format = RwSignal::new(s.tax.einvoice_format);
    let download_einvoice = move |_| {
        let got = st.db.with_untracked(|d| d.einvoice_xml(kind, id, Some(xml_format.get_untracked())));
        match got {
            Ok((name, xml)) => st.save_file(name, xml, "application/xml"),
            Err(problems) => st.toast(false, format!("The e-invoice cannot be made yet: {}", problems.join("; "))),
        }
    };
    view! {
        <div class="print-area doc">
            <div class={head_class()}>
                <div class="doc-brand">
                    <DocLogo/>
                    <div>
                        <strong>{s.company_name.clone()}</strong>
                        <span>{s.address.clone()}</span>
                        <span>{format!("{} · {}", s.city, s.country)}</span>
                        <span>{format!("{} · {}", s.email, s.phone)}</span>
                    </div>
                </div>
                <div class="doc-title">
                    <h2>{title}</h2>
                    <span class="doc-number">{shown_number}</span>
                </div>
            </div>
            <div class="doc-meta">
                <div>
                    <span class="eyebrow">{t(partner_label)}</span>
                    {if bill_lines.is_empty() {
                        let shown = partner.map(|(n, c, a, city, tax)| view! {
                            <strong>{n}</strong>
                            <span>{c}</span>
                            <span>{a}</span>
                            <span>{city}</span>
                            <span class="muted">{tax}</span>
                        });
                        view! { {shown} }.into_any()
                    } else {
                        let tax = partner.map(|p| p.4).unwrap_or_default();
                        let mut lines = bill_lines.into_iter();
                        view! {
                            <strong>{lines.next().unwrap_or_default()}</strong>
                            {lines.map(|l| view! { <span>{l}</span> }).collect_view()}
                            <span class="muted">{tax}</span>
                        }.into_any()
                    }}
                    {(!contact.is_empty()).then(|| view! { <span>{format!("{} {contact}", t("Attention"))}</span> })}
                </div>
                {(!ship_lines.is_empty()).then(|| {
                    let mut lines = ship_lines.into_iter();
                    view! {
                        <div>
                            <span class="eyebrow">{t("Ship to")}</span>
                            <strong>{lines.next().unwrap_or_default()}</strong>
                            {lines.map(|l| view! { <span>{l}</span> }).collect_view()}
                        </div>
                    }
                })}
                <div class="doc-dates">
                    <div><span class="eyebrow">{t("Date")}</span><strong>{ldate(&date)}</strong></div>
                    {delivered.map(|(label, d)| view! { <div><span class="eyebrow">{t(label)}</span><strong>{d}</strong></div> })}
                    {(!is_credit || kind == EntityKind::ReturnOrder).then(|| view! {
                        <div><span class="eyebrow">{t(due_label)}</span><strong>{if kind == EntityKind::ReturnOrder { vstr(&v, due_key) } else { ldate(&vstr(&v, due_key)) }}</strong></div>
                    })}
                    {(!valid_until.is_empty()).then(|| view! { <div><span class="eyebrow">{t("Valid until")}</span><strong>{ldate(&valid_until)}</strong></div> })}
                    {(!customer_no.is_empty()).then(|| view! { <div><span class="eyebrow">{t("Customer no.")}</span><strong>{customer_no}</strong></div> })}
                    {(!reference.is_empty()).then(|| view! { <div><span class="eyebrow">{t("Your reference")}</span><strong>{reference}</strong></div> })}
                    {(!salesperson.is_empty()).then(|| view! { <div><span class="eyebrow">{t("Your contact")}</span><strong>{salesperson}</strong></div> })}
                    {(!buyer_reference.is_empty()).then(|| view! { <div><span class="eyebrow">{t("Buyer reference")}</span><strong>{buyer_reference}</strong></div> })}
                </div>
            </div>
            {(reminder > 0).then(|| {
                let open = total - paid;
                let text = match reminder {
                    _ if letter.is_some() => letter.clone().map(|(_, text)| text).unwrap_or_default(),
                    level if !en => jerp_core::lang::reminder_letter(lang, level, &vstr(&v, "due_date"), &money(open)),
                    1 => format!("Our records show that the amount below was due on {} and has not been paid yet. Perhaps this has been overlooked — please transfer {} within 7 days. If you have already paid, please ignore this letter.", fmt::date(&vstr(&v, "due_date")), fmt::money(open, &cur)),
                    2 => format!("Despite our earlier reminder, {} is still outstanding. Please pay within 7 days to avoid further steps.", fmt::money(open, &cur)),
                    _ => format!("This is our final notice. Unless {} is received within 5 days we will hand the matter over for collection.", fmt::money(open, &cur)),
                };
                view! { <p class="doc-letter">{text}</p> }
            })}
            <table class="table doc-lines">
                <thead><tr><th>{t("Description")}</th><th class="num">{t("Qty")}</th><th class="num">{t("Unit price")}</th>{discounts.then(|| view! { <th class="num">{t("Discount")}</th> })}<th class="num">{t("Tax")}</th><th class="num">{t("Amount")}</th></tr></thead>
                <tbody>{rows}</tbody>
            </table>
            <div class="totals doc-totals">
                <div><span>{t("Subtotal")}</span><span>{money(sub)}</span></div>
                <div><span>{t("Tax")}</span><span>{money(tax)}</span></div>
                {breakdown_rows}
                <div class="grand"><span>{t("Total")}</span><span>{money(total)}</span></div>
                {(paid > 0.0).then(|| view! {
                    <div><span>{t("Paid")}</span><span>{money(paid)}</span></div>
                    <div class="grand"><span>{t("Amount due")}</span><span>{money(total - paid)}</span></div>
                })}
            </div>
            {credits.map(|c| view! { <p class="doc-notes">{c}</p> })}
            {code_notes.into_iter().map(|n| view! { <p class="doc-notes"><strong>{n}</strong></p> }).collect_view()}
            {(!notes.is_empty()).then(|| view! { <p class="doc-notes">{notes}</p> })}
            {terms.map(|t| view! { <p class="doc-notes">{t}</p> })}
            {bank.map(|b| view! { <p class="doc-notes">{b}</p> })}
            {doc_terms.map(|t| view! { <p class="doc-notes doc-terms">{t}</p> })}
            <footer class=footer_class>{footer}</footer>
        </div>
        {(!problems.is_empty()).then(|| view! {
            <div class="modal-body no-print">
                <p class="muted">"Before sending invoices, complete in Company settings → Legal details:"</p>
                <ul class="muted">{problems.into_iter().map(|p| view! { <li>{p}</li> }).collect_view()}</ul>
            </div>
        })}
        <div class="modal-foot no-print">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Close"</button>
            {einvoice.then(|| view! {
                <select aria-label="E-invoice format" on:change=move |ev| {
                    if let Some(f) = jerp_core::EInvoiceFormat::parse(&event_target_value(&ev)) {
                        xml_format.set(f);
                    }
                }>
                    {jerp_core::EInvoiceFormat::ALL.iter().map(|f| {
                        let selected = *f == xml_format.get_untracked();
                        view! { <option value=f.as_str() prop:selected=selected>{f.label()}</option> }
                    }).collect_view()}
                </select>
                <button class="btn ghost" on:click=download_einvoice><Icon name="download"/><span>"E-invoice XML"</span></button>
            })}
            <button class="btn primary" on:click=move |_| api::print()><Icon name="printer"/><span>"Print / PDF"</span></button>
        </div>
    }
    .into_any()
}

fn print_payslip(id: u64) -> AnyView {
    let st = use_app();
    let data = st.db.with_untracked(|d| {
        d.get::<jerp_core::Payslip>(id).cloned().map(|p| {
            let e = p.employee_id.and_then(|e| d.get::<jerp_core::Employee>(e)).cloned().unwrap_or_default();
            let dept = e.department_id.map(|x| d.title_of(EntityKind::Department, x)).unwrap_or_default();
            (p, e, dept, d.settings.clone())
        })
    });
    let Some((p, e, dept, s)) = data else {
        return view! { <div class="modal-body">"Not found"</div> }.into_any();
    };
    let cur = s.currency.clone();
    let m = |x: f64| fmt::money(x, &cur);
    let row = |name: &str, x: f64| view! { <tr><td>{name.to_string()}</td><td class="num">{m(x)}</td></tr> };
    let of = |kinds: &[PayLineKind]| p.details.iter().filter(|l| kinds.contains(&l.kind)).collect::<Vec<_>>();
    let mut lines: Vec<_> = of(&[PayLineKind::Earning]).into_iter().map(|l| row(&l.name, l.amount)).collect();
    if lines.len() != 1 {
        lines.push(row("Gross pay", p.gross));
    }
    let deductions = of(&[PayLineKind::Deduction]);
    if p.details.is_empty() {
        lines.push(row("Income tax", -p.income_tax));
        lines.push(row("Social security", -p.social_security));
        if p.other_deductions != 0.0 {
            lines.push(row("Other deductions", -p.other_deductions));
        }
    }
    lines.extend(deductions.into_iter().map(|l| row(&l.name, -l.amount)));
    let mut employer: Vec<_> = of(&[PayLineKind::Employer]).into_iter().map(|l| row(&l.name, l.amount)).collect();
    if p.details.is_empty() && p.employer_contributions != 0.0 {
        employer.push(row("Employer contributions", p.employer_contributions));
    }
    view! {
        <div class="print-area doc">
            <div class={head_class()}>
                <div class="doc-brand">
                    <DocLogo/>
                    <div><strong>{s.company_name.clone()}</strong><span>{s.address.clone()}</span><span>{s.city.clone()}</span></div>
                </div>
                <div class="doc-title"><h2>"Payslip"</h2><span class="doc-number">{fmt::period(&p.period)}</span></div>
            </div>
            <div class="doc-meta">
                <div>
                    <span class="eyebrow">"Employee"</span>
                    <strong>{e.full_name()}</strong>
                    <span>{e.job_title.clone()}</span>
                    <span>{dept}</span>
                    <span class="muted">{format!("No. {} · Account {}", e.employee_no, e.iban)}</span>
                </div>
                <div class="doc-dates">
                    <div><span class="eyebrow">"Pay date"</span><strong>{fmt::date(&p.date)}</strong></div>
                    <div><span class="eyebrow">"Reference"</span><strong>{p.number.clone()}</strong></div>
                </div>
            </div>
            <table class="table doc-lines">
                <tbody>
                    {lines}
                </tbody>
            </table>
            <div class="totals doc-totals">
                <div class="grand"><span>"Net pay"</span><span>{m(p.net)}</span></div>
            </div>
            {(!employer.is_empty()).then(|| view! {
                <table class="table doc-lines">
                    <thead><tr><th>"Paid by the employer on top"</th><th></th></tr></thead>
                    <tbody>{employer}</tbody>
                </table>
            })}
            {(!p.rules.is_empty()).then(|| view! {
                <p class="muted small">{format!("Taxable pay {} · {}", m(p.taxable), p.rules)}</p>
            })}
            <footer class="doc-foot">{if p.by_provider {
                "A summary of the payroll provider's figures. The provider's own payslip is the official one."
            } else {
                "This payslip was generated by JERP. Please keep it for your records."
            }}</footer>
        </div>
        <div class="modal-foot no-print">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Close"</button>
            <button class="btn primary" on:click=move |_| api::print()><Icon name="printer"/><span>"Print / PDF"</span></button>
        </div>
    }
    .into_any()
}

/// A delivery note (with the ship-to address, carrier and tracking number),
/// a goods receipt or return to a vendor, or a count sheet to fill in.
fn print_goods_note(kind: EntityKind, id: u64) -> AnyView {
    let st = use_app();
    struct Note {
        title: &'static str,
        number: String,
        date: String,
        status: String,
        party_label: &'static str,
        party: String,
        address: String,
        order: String,
        warehouse: String,
        extra: Vec<(&'static str, String)>,
        lines: Vec<(String, String, String, String, String)>,
        notes: String,
        signatures: [&'static str; 2],
        company: String,
    }
    let product = |d: &jerp_core::Database, p: Option<Id>| {
        let p = p.and_then(|p| d.get::<jerp_core::Product>(p));
        (p.map(|p| p.sku.clone()).unwrap_or_default(), p.map(|p| p.name.clone()).unwrap_or_default(), p.map(|p| p.unit.clone()).unwrap_or_default())
    };
    let data = st.db.with_untracked(|d| -> Option<Note> {
        let wh = |w: Option<Id>| w.map(|w| d.title_of(EntityKind::Warehouse, w)).unwrap_or_default();
        let ship = |l: &jerp_core::ShipLine| {
            let (sku, name, unit) = product(d, l.product_id);
            let unit = if l.unit.is_empty() { unit } else { l.unit.clone() };
            let lot = [l.lot.as_str(), l.expiry_date.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
            (sku, if l.description.is_empty() { name } else { l.description.clone() }, format!("{} {unit}", fmt::num(l.quantity)), lot, l.bin.clone())
        };
        let company = d.settings.company_name.clone();
        Some(match kind {
            EntityKind::Delivery => {
                let x = d.get::<jerp_core::Delivery>(id)?;
                let mut extra = Vec::new();
                if !x.carrier.is_empty() {
                    extra.push(("Carrier", x.carrier.clone()));
                }
                if !x.tracking_number.is_empty() {
                    extra.push(("Tracking", x.tracking_number.clone()));
                }
                Note {
                    title: "Delivery note",
                    number: x.number.clone(),
                    date: x.date.clone(),
                    status: x.status.as_str().to_string(),
                    party_label: "Ship to",
                    party: x.customer_id.map(|c| d.title_of(EntityKind::Customer, c)).unwrap_or_default(),
                    address: x.ship_address.clone(),
                    order: x.sales_order_id.map(|o| d.title_of(EntityKind::SalesOrder, o)).unwrap_or_default(),
                    warehouse: wh(x.warehouse_id),
                    extra,
                    lines: x.lines.iter().map(ship).collect(),
                    notes: x.notes.clone(),
                    signatures: ["Packed by", "Received by (customer)"],
                    company,
                }
            }
            EntityKind::Receipt => {
                let x = d.get::<jerp_core::Receipt>(id)?;
                let mut extra = Vec::new();
                if !x.vendor_reference.is_empty() {
                    extra.push(("Vendor's delivery note", x.vendor_reference.clone()));
                }
                Note {
                    title: if x.is_return() { "Return to vendor" } else { "Goods receipt" },
                    number: x.number.clone(),
                    date: x.date.clone(),
                    status: x.status.as_str().to_string(),
                    party_label: "Vendor",
                    party: x.vendor_id.map(|v| d.title_of(EntityKind::Vendor, v)).unwrap_or_default(),
                    address: String::new(),
                    order: x.purchase_order_id.map(|o| d.title_of(EntityKind::PurchaseOrder, o)).unwrap_or_default(),
                    warehouse: wh(x.warehouse_id),
                    extra,
                    lines: x.lines.iter().map(ship).collect(),
                    notes: x.notes.clone(),
                    signatures: if x.is_return() { ["Sent by", "Received by (vendor)"] } else { ["Delivered by", "Received by"] },
                    company,
                }
            }
            _ => {
                let x = d.get::<jerp_core::StockCount>(id)?;
                let mut extra = Vec::new();
                if !x.category.is_empty() {
                    extra.push(("Category", x.category.clone()));
                }
                if !x.bin.is_empty() {
                    extra.push(("Bin", x.bin.clone()));
                }
                Note {
                    title: "Count sheet",
                    number: x.number.clone(),
                    date: x.date.clone(),
                    status: x.status.as_str().to_string(),
                    party_label: "",
                    party: String::new(),
                    address: String::new(),
                    order: String::new(),
                    warehouse: wh(x.warehouse_id),
                    extra,
                    // Counters write what they find: the expected quantity is not printed.
                    lines: x
                        .lines
                        .iter()
                        .map(|l| {
                            let (sku, name, unit) = product(d, l.product_id);
                            let counted = l.counted.map(|c| format!("{} {unit}", fmt::num(c))).unwrap_or_else(|| format!("______ {unit}"));
                            (sku, name, counted, l.lot.clone(), l.bin.clone())
                        })
                        .collect(),
                    notes: x.notes.clone(),
                    signatures: ["Counted by", "Checked by"],
                    company,
                }
            }
        })
    });
    let Some(n) = data else {
        return view! { <div class="modal-body">"Not found"</div> }.into_any();
    };
    let rows = n
        .lines
        .into_iter()
        .map(|(sku, name, qty, lot, bin)| {
            view! {
                <tr>
                    <td class="mono">{sku}</td>
                    <td>{name}</td>
                    <td>{lot}</td>
                    <td>{bin}</td>
                    <td class="num">{qty}</td>
                </tr>
            }
        })
        .collect_view();
    let extra = n.extra.into_iter().map(|(k, v)| view! { <div><span class="eyebrow">{k}</span><strong>{v}</strong></div> }).collect_view();
    let [sig1, sig2] = n.signatures;
    view! {
        <div class="print-area doc">
            <div class={head_class()}>
                <div class="doc-brand">
                    <DocLogo/>
                    <div><strong>{n.company}</strong></div>
                </div>
                <div class="doc-title"><h2>{n.title}</h2><span class="doc-number">{n.number}</span></div>
            </div>
            <div class="doc-meta">
                <div>
                    {(!n.party_label.is_empty()).then(|| view! { <span class="eyebrow">{n.party_label}</span> })}
                    <strong>{n.party}</strong>
                    <span class="pre-line">{n.address}</span>
                    <span class="eyebrow">"Warehouse"</span>
                    <strong>{n.warehouse}</strong>
                </div>
                <div class="doc-dates">
                    <div><span class="eyebrow">"Date"</span><strong>{fmt::date(&n.date)}</strong></div>
                    <div><span class="eyebrow">"Status"</span><strong>{fmt::humanize(&n.status)}</strong></div>
                    {(!n.order.is_empty()).then(|| view! { <div><span class="eyebrow">"Order"</span><strong>{n.order.clone()}</strong></div> })}
                    {extra}
                </div>
            </div>
            <table class="table doc-lines">
                <thead><tr><th>"SKU"</th><th>"Product"</th><th>"Lot / serial · expiry"</th><th>"Bin"</th><th class="num">"Quantity"</th></tr></thead>
                <tbody>{rows}</tbody>
            </table>
            {(!n.notes.is_empty()).then(|| view! { <p class="doc-notes">{n.notes.clone()}</p> })}
            <div class="signatures">
                <div><span class="sig-line"></span><span>{sig1}</span></div>
                <div><span class="sig-line"></span><span>{sig2}</span></div>
            </div>
        </div>
        <div class="modal-foot no-print">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Close"</button>
            <button class="btn primary" on:click=move |_| api::print()><Icon name="printer"/><span>"Print / PDF"</span></button>
        </div>
    }
    .into_any()
}

/// A transfer note: what goes from which warehouse to which, to sign on
/// sending and on arrival.
/// A line of a printed transfer note.
struct TransferRow {
    sku: String,
    name: String,
    quantity: String,
    lot: String,
    bin: String,
}

fn print_transfer(id: u64) -> AnyView {
    let st = use_app();
    let data = st.db.with_untracked(|d| {
        d.get::<jerp_core::Transfer>(id).cloned().map(|t| {
            let place = |w: Option<Id>| {
                w.and_then(|w| d.get::<jerp_core::Warehouse>(w)).map(|w| (w.name.clone(), w.address.clone())).unwrap_or_default()
            };
            let lines: Vec<TransferRow> = t
                .lines
                .iter()
                .map(|l| {
                    let p = l.product_id.and_then(|p| d.get::<jerp_core::Product>(p));
                    // The bins it is taken from and put into ("A-01 → B-02").
                    let bin = match (l.from_bin.trim(), l.to_bin.trim()) {
                        ("", "") => String::new(),
                        (from, "") => format!("{from} →"),
                        ("", to) => format!("→ {to}"),
                        (from, to) => format!("{from} → {to}"),
                    };
                    TransferRow {
                        sku: p.map(|p| p.sku.clone()).unwrap_or_default(),
                        name: p.map(|p| p.name.clone()).unwrap_or_default(),
                        quantity: format!("{} {}", fmt::num(l.quantity), p.map(|p| p.unit.as_str()).unwrap_or_default()),
                        lot: l.lot.trim().to_string(),
                        bin,
                    }
                })
                .collect();
            (place(t.from_warehouse_id), place(t.to_warehouse_id), lines, t, d.settings.company_name.clone())
        })
    });
    let Some(((from, from_address), (to, to_address), lines, t, company)) = data else {
        return view! { <div class="modal-body">"Not found"</div> }.into_any();
    };
    // Lot and bin columns only when a line has them: other notes print as before.
    let has_lot = lines.iter().any(|l| !l.lot.is_empty());
    let has_bin = lines.iter().any(|l| !l.bin.is_empty());
    let rows = lines
        .into_iter()
        .map(|l| {
            view! {
                <tr>
                    <td class="mono">{l.sku}</td>
                    <td>{l.name}</td>
                    {has_lot.then(|| view! { <td>{l.lot}</td> })}
                    {has_bin.then(|| view! { <td>{l.bin}</td> })}
                    <td class="num">{l.quantity}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="print-area doc">
            <div class={head_class()}>
                <div class="doc-brand">
                    <DocLogo/>
                    <div><strong>{company}</strong></div>
                </div>
                <div class="doc-title"><h2>"Transfer note"</h2><span class="doc-number">{t.number.clone()}</span></div>
            </div>
            <div class="doc-meta">
                <div>
                    <span class="eyebrow">"From"</span>
                    <strong>{from}</strong>
                    <span>{from_address}</span>
                    <span class="eyebrow">"To"</span>
                    <strong>{to}</strong>
                    <span>{to_address}</span>
                </div>
                <div class="doc-dates">
                    <div><span class="eyebrow">"Date"</span><strong>{fmt::date(&t.date)}</strong></div>
                    <div><span class="eyebrow">"Status"</span><strong>{fmt::humanize(t.status.as_str())}</strong></div>
                    {(!t.shipped_on.is_empty()).then(|| view! { <div><span class="eyebrow">"Shipped"</span><strong>{fmt::date(&t.shipped_on)}</strong></div> })}
                    {(!t.received_on.is_empty()).then(|| view! { <div><span class="eyebrow">"Received"</span><strong>{fmt::date(&t.received_on)}</strong></div> })}
                </div>
            </div>
            <table class="table doc-lines">
                <thead>
                    <tr>
                        <th>"SKU"</th>
                        <th>"Product"</th>
                        {has_lot.then(|| view! { <th>"Lot / serial"</th> })}
                        {has_bin.then(|| view! { <th>"Bin"</th> })}
                        <th class="num">"Quantity"</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
            {(!t.notes.is_empty()).then(|| view! { <p class="doc-notes">{t.notes.clone()}</p> })}
            <div class="signatures">
                <div><span class="sig-line"></span><span>"Sent by"</span></div>
                <div><span class="sig-line"></span><span>"Received by"</span></div>
            </div>
        </div>
        <div class="modal-foot no-print">
            <button class="btn ghost" on:click=move |_| st.modal.set(None)>"Close"</button>
            <button class="btn primary" on:click=move |_| api::print()><Icon name="printer"/><span>"Print / PDF"</span></button>
        </div>
    }
    .into_any()
}
