//! Company settings for e-mail, passwords and sign-in, and the daily jobs
//! of a company server.

use jerp_core::{DailyJob, DocMail, DocTemplate, Settings, TwoFactorRule};
use leptos::prelude::*;

use crate::api;
use crate::icons::Icon;

/// JERP's standard text of `doc` in a language (English when it has none).
fn standard(doc: DocMail, lang: &str) -> (&'static str, &'static str) {
    jerp_core::lang::default_mail_template(doc, lang).unwrap_or_else(|| doc.default_template())
}

/// Whether a template is the one of `doc` in `lang` (empty language: English).
fn is_of(t: &DocTemplate, doc: DocMail, lang: &str) -> bool {
    t.doc == doc && jerp_core::lang::code(&t.language) == lang
}

/// The template of `doc` in a language in the settings (the standard text
/// when there is none).
fn template(s: &Settings, doc: DocMail, lang: &str) -> (String, String) {
    s.mail.templates.iter().find(|t| is_of(t, doc, lang)).map(|t| (t.subject.clone(), t.body.clone())).unwrap_or_else(|| {
        let (subject, body) = standard(doc, lang);
        (subject.to_string(), body.to_string())
    })
}

/// Changes the template of `doc` in a language, adding it when missing.
fn edit_template(s: &mut Settings, doc: DocMail, lang: &str, f: impl FnOnce(&mut DocTemplate)) {
    if !s.mail.templates.iter().any(|t| is_of(t, doc, lang)) {
        let (subject, body) = standard(doc, lang);
        let language = if lang == "en" { String::new() } else { lang.to_string() };
        s.mail.templates.push(DocTemplate { doc, subject: subject.into(), body: body.into(), language });
    }
    if let Some(t) = s.mail.templates.iter_mut().find(|t| is_of(t, doc, lang)) {
        f(t);
    }
}

fn server_note() -> impl IntoView {
    (!api::is_server()).then(|| {
        view! {
            <p class="notice inline"><Icon name="info"/>"These settings take effect on a company server. This edition keeps them with the data, ready for when you move to one."</p>
        }
    })
}

/// E-mail of documents: the texts per document, signature, copies, answers.
#[component]
pub fn MailSettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let s = settings;
    let chosen = RwSignal::new(DocMail::Invoice);
    let language = RwSignal::new("en");
    // Drawn again when another document is chosen or the text is reset, not while typing.
    let drawn = RwSignal::new(0u32);
    let docs = DocMail::ALL
        .into_iter()
        .map(|d| view! { <option value=d.label() prop:selected={d == DocMail::Invoice}>{d.label()}</option> })
        .collect_view();
    let editor = move || {
        drawn.track();
        let doc = chosen.get();
        let lang = language.get();
        let (subject, body) = s.with_untracked(|x| template(x, doc, lang));
        view! {
            <label class="field">
                <span class="label">"Subject"</span>
                <input type="text" prop:value=subject
                    on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| edit_template(x, doc, lang, |t| t.subject = v)); }/>
            </label>
            <label class="field">
                <span class="label">"Text"</span>
                <textarea rows="8" prop:value=body
                    on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| edit_template(x, doc, lang, |t| t.body = v)); }></textarea>
            </label>
            <button type="button" class="btn ghost sm" on:click=move |_| {
                let (subject, body) = standard(doc, lang);
                s.update(|x| edit_template(x, doc, lang, |t| { t.subject = subject.into(); t.body = body.into(); }));
                drawn.update(|n| *n += 1);
            }><Icon name="undo"/><span>"Use the standard text"</span></button>
        }
    };
    view! {
        <div class="card">
            <div class="card-head"><h3>"E-mail"</h3></div>
            <p class="muted small">"The texts proposed when a quote, order, invoice, reminder or purchase order is sent by e-mail; the sender can still change them. The document goes along as an attachment. The mail server itself is set up on the company server."</p>
            {server_note()}
            <label class="field">
                <span class="label">"Document"</span>
                <select on:change=move |ev| {
                    let label = event_target_value(&ev);
                    if let Some(d) = DocMail::ALL.into_iter().find(|d| d.label() == label) {
                        chosen.set(d);
                    }
                }>{docs}</select>
            </label>
            <label class="field">
                <span class="label">"Language (customers get the text in their language; without one, English)"</span>
                <select on:change=move |ev| language.set(jerp_core::lang::code(&event_target_value(&ev)))>
                    {jerp_core::lang::LANGUAGES.iter().map(|(code, name)| view! { <option value=*code prop:selected={*code == "en"}>{*name}</option> }).collect_view()}
                </select>
            </label>
            <div class="stack">{editor}</div>
            <p class="muted small">"Placeholders: {number} {date} {due_date} {delivery_date} {valid_until} {reference} {total} {open_amount} {credit_note} {reminder_level} {name} {contact} {company} {sender} {currency}"</p>
            <label class="field">
                <span class="label">"Signature (below every e-mail)"</span>
                <textarea rows="4" prop:value=s.with_untracked(|x| x.mail.signature.clone())
                    on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| x.mail.signature = v); }></textarea>
            </label>
            <label class="field">
                <span class="label">"Answers go to (empty: the company e-mail address)"</span>
                <input type="email" prop:value=s.with_untracked(|x| x.mail.reply_address.clone())
                    on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| x.mail.reply_address = v.trim().to_string()); }/>
            </label>
            <label class="setting-row">
                <span class="setting-text"><strong>"Copy to the sender"</strong><span class="muted small">"Whoever sends a document gets a copy of the e-mail."</span></span>
                <span class="switch">
                    <input type="checkbox" aria-label="Copy to the sender" prop:checked=s.with_untracked(|x| x.mail.copy_to_sender)
                        on:change=move |ev| { let v = event_target_checked(&ev); s.update(|x| x.mail.copy_to_sender = v); }/>
                    <span class="slider"></span>
                </span>
            </label>
        </div>
    }
}

/// Passwords and sign-in.
#[component]
pub fn SecuritySettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let s = settings;
    let now = s.with_untracked(|x| x.security.clone());
    let rules = TwoFactorRule::ALL
        .into_iter()
        .map(|r| view! { <option value=r.as_str() prop:selected={r == now.two_factor}>{r.label()}</option> })
        .collect_view();
    let whole = |text: String| text.trim().parse::<u32>().unwrap_or(0);
    view! {
        <div class="card">
            <div class="card-head"><h3>"Passwords and sign-in"</h3></div>
            {server_note()}
            <div class="form-grid">
                <label class="field">
                    <span class="label">"Two-factor sign-in"</span>
                    <select on:change=move |ev| {
                        if let Some(r) = TwoFactorRule::parse(&event_target_value(&ev)) {
                            s.update(|x| x.security.two_factor = r);
                        }
                    }>{rules}</select>
                    <span class="muted small">"Who must confirm signing in with a code from an app on their phone. Everyone else may switch it on in their account menu."</span>
                </label>
                <label class="field">
                    <span class="label">"Shortest password (characters, at least 8)"</span>
                    <input type="number" min="8" max="128" step="1" class="num" prop:value=now.password_min_length.to_string()
                        on:input=move |ev| { let v = whole(event_target_value(&ev)); s.update(|x| x.security.password_min_length = v); }/>
                </label>
                <label class="field">
                    <span class="label">"Change passwords after (days, 0: never)"</span>
                    <input type="number" min="0" step="1" class="num" prop:value=now.password_max_age_days.to_string()
                        on:input=move |ev| { let v = whole(event_target_value(&ev)); s.update(|x| x.security.password_max_age_days = v); }/>
                </label>
                <label class="field">
                    <span class="label">"Reset links work for (minutes)"</span>
                    <input type="number" min="5" step="1" class="num" prop:value=now.reset_link_minutes.to_string()
                        on:input=move |ev| { let v = whole(event_target_value(&ev)); s.update(|x| x.security.reset_link_minutes = v); }/>
                </label>
            </div>
            <label class="setting-row">
                <span class="setting-text"><strong>"Strong passwords"</strong><span class="muted small">"Passwords need upper- and lower-case letters and digits."</span></span>
                <span class="switch">
                    <input type="checkbox" aria-label="Strong passwords" prop:checked=now.password_mixed
                        on:change=move |ev| { let v = event_target_checked(&ev); s.update(|x| x.security.password_mixed = v); }/>
                    <span class="slider"></span>
                </span>
            </label>
            <label class="setting-row">
                <span class="setting-text"><strong>"Forgotten passwords by e-mail"</strong><span class="muted small">"The sign-in page offers \u{201c}Forgot password?\u{201d}: a link to choose a new password goes to the address of the account. Needs e-mail and the public address of the server to be set up."</span></span>
                <span class="switch">
                    <input type="checkbox" aria-label="Forgotten passwords by e-mail" prop:checked=now.password_reset_by_email
                        on:change=move |ev| { let v = event_target_checked(&ev); s.update(|x| x.security.password_reset_by_email = v); }/>
                    <span class="slider"></span>
                </span>
            </label>
        </div>
    }
}

/// What the company server does by itself each day.
#[component]
pub fn JobSettingsCard(settings: RwSignal<Settings>) -> impl IntoView {
    let s = settings;
    let jobs = DailyJob::ALL
        .into_iter()
        .map(|job| {
            let on = s.with_untracked(|x| job.enabled(&x.jobs));
            let hint = match job {
                DailyJob::BillContracts => "Creates the invoices of the contracts that are due (as drafts or posted, as each contract says).",
                DailyJob::Depreciation => "On the first day of a month, posts the depreciation of fixed assets up to the month before.",
                DailyJob::DunningProposals => "Tells finance which invoices are due for a payment reminder. Nothing is sent by itself.",
                DailyJob::PurgeCandidates => "Anonymizes rejected candidates after the retention period of the company settings.",
                DailyJob::Mrp => "Suggests purchases and production for what will be short.",
                DailyJob::Maintenance => "Plans the preventive maintenance of the next two weeks.",
                DailyJob::Digests => "Sends the daily e-mail of notifications to everyone who chose it.",
                DailyJob::ExpireQuotes => "Marks quotations whose validity date has passed as expired.",
                DailyJob::PurgePersonalData => "Anonymizes contacts and leads untouched for the retention period of the sales settings (privacy).",
                DailyJob::RecurringEntries => "Posts the recurring journal entries that are due, with the reversal of accruals, and releases deferred revenue month by month (Company settings → Finance).",
            };
            // The jobs of a switched-off add-on rest (see Add-ons).
            let shown = move || if s.with(|x| job.addon().is_none_or(|m| x.module_on(m))) { "" } else { "none" };
            view! {
                <label class="setting-row" style:display=shown>
                    <span class="setting-text"><strong>{job.label()}</strong><span class="muted small">{hint}</span></span>
                    <span class="switch">
                        <input type="checkbox" aria-label=job.label() prop:checked=on
                            on:change=move |ev| { let v = event_target_checked(&ev); s.update(|x| job.set(&mut x.jobs, v)); }/>
                        <span class="slider"></span>
                    </span>
                </label>
            }
        })
        .collect_view();
    view! {
        <div class="card">
            <div class="card-head"><h3>"Daily jobs"</h3></div>
            <p class="muted small">"Work the company server does by itself once a day. Each result is in the audit log; the server console shows the last run and can start a job now. Backups have their own schedule."</p>
            {server_note()}
            <label class="field narrow-field">
                <span class="label">"Run at (server time)"</span>
                <input type="time" prop:value=s.with_untracked(|x| x.jobs.run_time.clone())
                    on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| x.jobs.run_time = v); }/>
            </label>
            {jobs}
        </div>
    }
}
