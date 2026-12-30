//! Company settings, data & backup, audit log, fixed assets helper.

use std::sync::Arc;

use jerp_core::addons::{self, ADDONS};
use jerp_core::{ApprovalLimit, Command, CreditRule, Database, DocSeq, EntityKind, ExpensePayout, ImportKind, Module, Role, Settings};
use leptos::prelude::*;

use crate::api;
use crate::components::{Kpi, PageHeader};
use crate::entity::EntityPage;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, Modal};

#[component]
pub fn SettingsPage() -> impl IntoView {
    let st = use_app();
    let s = RwSignal::new(st.db.with_untracked(|d| d.settings.clone()));
    // What the form started from, and the data revision it was opened at.
    let saved = StoredValue::new(s.get_untracked());
    let base = StoredValue::new(api::rev());
    st.watch_unsaved(move || s.with_untracked(|s| saved.with_value(|o| s != o)));

    let text = move |label: &'static str, get: fn(&Settings) -> String, put: fn(&mut Settings, String)| {
        let initial = s.with_untracked(get);
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="text" prop:value=initial on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| put(x, v)); }/>
            </label>
        }
    };
    let number = move |label: &'static str, get: fn(&Settings) -> f64, put: fn(&mut Settings, f64)| {
        let initial = fmt::num(s.with_untracked(get)).replace(',', "");
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="number" step="0.01" class="num" prop:value=initial
                    on:input=move |ev| { let v = event_target_value(&ev).parse::<f64>().unwrap_or(0.0); s.update(|x| put(x, v)); }/>
            </label>
        }
    };

    let toggle = move |label: &'static str, hint: &'static str, get: fn(&Settings) -> bool, put: fn(&mut Settings, bool)| {
        let initial = s.with_untracked(get);
        view! {
            <label class="setting-row">
                <span class="setting-text"><strong>{label}</strong><span class="muted small">{hint}</span></span>
                <span class="switch">
                    <input type="checkbox" aria-label=label prop:checked=initial on:change=move |ev| { let v = event_target_checked(&ev); s.update(|x| put(x, v)); }/>
                    <span class="slider"></span>
                </span>
            </label>
        }
    };

    // Shown while the add-on is on in the form (see the Add-ons card).
    let shown = move |m: Module| move || if s.with(|x| x.module_on(m)) { "" } else { "none" };
    let addon_toggle = move |m: Module, label: &'static str, hint: &'static str, get: fn(&Settings) -> bool, put: fn(&mut Settings, bool)| {
        view! { <div style:display=shown(m)>{toggle(label, hint, get, put)}</div> }
    };

    let save = move |_| {
        let settings = s.get_untracked();
        st.run_from(Some(base.get_value()), Command::UpdateSettings { settings: settings.clone() }, move |_| {
            // The page may be gone by now.
            let _ = saved.try_set_value(settings);
            let _ = base.try_set_value(api::rev());
        })
    };

    view! {
        <div class="page narrow">
            <PageHeader title="Company settings" icon="settings" subtitle="Your company details, currency, taxes, logo, colors and documents.">
                <button class="btn primary" on:click=save disabled=move || st.busy.get()><Icon name="check"/><span>"Save settings"</span></button>
            </PageHeader>
            <div class="card">
                <div class="card-head"><h3>"Company"</h3></div>
                <div class="form-grid">
                    {text("Company name", |x| x.company_name.clone(), |x, v| x.company_name = v)}
                    {text("Tax / VAT ID", |x| x.tax_id.clone(), |x, v| x.tax_id = v)}
                    {text("Address", |x| x.address.clone(), |x, v| x.address = v)}
                    {text("Postcode & city", |x| x.city.clone(), |x, v| x.city = v)}
                    {text("Country", |x| x.country.clone(), |x, v| x.country = v)}
                    {text("Website", |x| x.website.clone(), |x, v| x.website = v)}
                    {text("E-mail", |x| x.email.clone(), |x, v| x.email = v)}
                    {text("Phone", |x| x.phone.clone(), |x, v| x.phone = v)}
                </div>
            </div>
            <div class="card">
                <div class="card-head"><h3>"Add-ons"</h3></div>
                <p class="muted small">"Switch on what your company uses. A switched-off add-on leaves the menu for everybody; its records are kept and come back when it is switched on again. Finance, sales, purchasing, inventory, HR and payroll are always on."</p>
                {ADDONS.map(|m| {
                    let (name, hint) = addons::describe(m);
                    let initial = s.with_untracked(|x| x.module_on(m));
                    view! {
                        <label class="setting-row">
                            <span class="setting-text"><strong>{name}</strong><span class="muted small">{hint}</span></span>
                            <span class="switch">
                                <input type="checkbox" aria-label=name prop:checked=initial on:change=move |ev| {
                                    let on = event_target_checked(&ev);
                                    s.update(|x| {
                                        x.addons_off.retain(|o| *o != m);
                                        if !on {
                                            x.addons_off.push(m);
                                            x.addons_off.sort();
                                        }
                                    });
                                }/>
                                <span class="slider"></span>
                            </span>
                        </label>
                    }
                }).collect_view()}
            </div>
            <div class="card">
                <div class="card-head"><h3>"Finance & payroll"</h3></div>
                <div class="form-grid">
                    {text("Currency (ISO code)", |x| x.currency.clone(), |x, v| x.currency = v)}
                    {number("Default sales tax / VAT %", |x| x.default_tax_rate, |x, v| x.default_tax_rate = v)}
                    {number("Payment terms (days)", |x| x.payment_terms_days as f64, |x, v| x.payment_terms_days = v.max(0.0) as u32)}
                    {number("Income tax withholding %", |x| x.income_tax_rate, |x, v| x.income_tax_rate = v)}
                    {number("Social security %", |x| x.social_security_rate, |x, v| x.social_security_rate = v)}
                    {text("Invoice footer", |x| x.invoice_footer.clone(), |x, v| x.invoice_footer = v)}
                    <label class="field">
                        <span class="label">"Orders over a customer's credit limit"</span>
                        <select on:change=move |ev| { if let Some(rule) = CreditRule::parse(&event_target_value(&ev)) { s.update(|x| x.credit_rule = rule); } }>
                            {[(CreditRule::Warn, "Confirm, with a warning"), (CreditRule::Approve, "Only managers and finance confirm"), (CreditRule::Block, "Cannot be confirmed")]
                                .map(|(rule, name)| view! { <option value=rule.as_str() prop:selected={s.with_untracked(|x| x.credit_rule == rule)}>{name}</option> })
                                .collect_view()}
                        </select>
                    </label>
                </div>
                <div class="form-grid">
                    {text("Company IBAN (for salary payment files)", |x| x.bank_iban.clone(), |x, v| x.bank_iban = v)}
                    {text("Company BIC (may be empty)", |x| x.bank_bic.clone(), |x, v| x.bank_bic = v)}
                </div>
                {toggle("Spreadsheet files with semicolons and decimal commas", "For spreadsheets set up for Germany and most of Europe. Off: commas and decimal points, for UK and US settings. Exported lists, reports and payroll files follow this.",
                    |x| x.csv_semicolon, |x, v| x.csv_semicolon = v)}
                {toggle("A payroll provider calculates the payroll", "Export each month's data for the provider and import its results. Otherwise JERP calculates it: by the payroll rules of your country, or with the two flat rates above if there are none.",
                    |x| x.payroll_by_provider, |x, v| x.payroll_by_provider = v)}
            </div>
            <super::tax_settings::TaxSettingsCard settings=s/>
            <super::tax_settings::LegalSettingsCard settings=s/>
            <super::sales_settings::SalesSettingsCard settings=s/>
            <super::finance_settings::FinanceSettingsCard settings=s/>
            <super::currency_settings::CurrencySettingsCard settings=s/>
            <div class="card">
                <div class="card-head"><h3>"Document numbers"</h3></div>
                <p class="muted pad">"Invoices, credit notes and bills get their number when they are posted (drafts show Draft), one after the other without gaps. Use {YYYY}, {YY} and {MM} for the document's year and month, and {seq} or {seq:5} (00001) for the running number. Documents that already have a number keep it."</p>
                <div class="form-grid">
                    {text("Invoices", |x| x.invoice_number_format.clone(), |x, v| x.invoice_number_format = v)}
                    {text("Credit notes", |x| x.credit_note_number_format.clone(), |x, v| x.credit_note_number_format = v)}
                    {text("Vendor bills", |x| x.bill_number_format.clone(), |x, v| x.bill_number_format = v)}
                    {text("Vendor credit notes", |x| x.vendor_credit_number_format.clone(), |x, v| x.vendor_credit_number_format = v)}
                </div>
                <p class="muted small pad">{move || {
                    // The numbers the next documents would get, with the formats as typed.
                    let settings = s.get();
                    let today = api::today();
                    let preview = st.db.with_untracked(|d| {
                        let mut p = Database::default();
                        p.settings = settings;
                        p.next_ids = d.next_ids.clone();
                        p
                    });
                    let next = |seq| preview.preview_doc_number(seq, &today);
                    format!(
                        "Next: invoice {}, credit note {}, bill {}, vendor credit note {}",
                        next(DocSeq::Invoice),
                        next(DocSeq::CreditNote),
                        next(DocSeq::Bill),
                        next(DocSeq::VendorCredit)
                    )
                }}</p>
                {toggle("Numbers start again every year", "The running number starts at 1 on the first document of each year. Off: it keeps counting.",
                    |x| x.numbers_restart_yearly, |x, v| x.numbers_restart_yearly = v)}
            </div>
            <div class="card">
                <div class="card-head"><h3>"Expenses & protection of the books"</h3></div>
                <div class="form-grid">
                    <label class="field">
                        <span class="label">"Approved expense claims are paid"</span>
                        <select on:change=move |ev| { if let Some(p) = ExpensePayout::parse(&event_target_value(&ev)) { s.update(|x| x.expense_payout = p); } }>
                            {[(ExpensePayout::Separately, "Separately (Pay out on the claim)"), (ExpensePayout::WithSalaries, "With the next salary payment")]
                                .map(|(p, name)| view! { <option value=p.as_str() prop:selected={s.with_untracked(|x| x.expense_payout == p)}>{name}</option> })
                                .collect_view()}
                        </select>
                    </label>
                </div>
                {toggle("Start fresh, demo reset and restore without typing the company name", "Off: once the books hold postings (other than the untouched demo company), Start fresh, Reset demo company and restoring a backup ask the administrator to type the company name first.",
                    |x| x.allow_start_fresh_with_postings, |x, v| x.allow_start_fresh_with_postings = v)}
                {toggle("Administrators may delete documents of posted records", "Off: files attached to posted invoices, bills, journal entries, payments and paid expense claims are kept with the books.",
                    |x| x.admins_delete_posted_documents, |x, v| x.admins_delete_posted_documents = v)}
                // Browser edition only: the documents live in this browser.
                {(!api::is_tauri() && !api::is_server()).then(|| {
                    let initial = s.with_untracked(|x| x.browser_documents_mb).to_string();
                    view! {
                        <label class="setting-row">
                            <span class="setting-text">
                                <strong>"Documents kept in this browser (MB, 0: as much as the browser allows)"</strong>
                                <span class="muted small">"This browser edition stores uploaded documents in the browser itself, so they stay after a reload. Uploads that would go above this are refused."</span>
                            </span>
                            <input type="number" min="0" max="100000" step="1" class="num" aria-label="Documents kept in this browser (MB)" prop:value=initial
                                on:input=move |ev| { let v = event_target_value(&ev).trim().parse::<u32>().unwrap_or(0); s.update(|x| x.browser_documents_mb = v); }/>
                        </label>
                    }
                })}
            </div>
            <div class="card" style:display=shown(Module::Recruiting)>
                <div class="card-head"><h3>"Recruiting & careers page"</h3></div>
                <div class="form-grid">
                    <label class="field wide">
                        <span class="label">"Introduction shown to applicants"</span>
                        <textarea rows="3" prop:value={s.with_untracked(|x| x.careers_intro.clone())}
                            on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| x.careers_intro = v); }></textarea>
                    </label>
                    {number("Keep rejected candidates (months, 0 = forever)", |x| x.candidate_retention_months as f64, |x, v| x.candidate_retention_months = v.max(0.0) as u32)}
                    <label class="field wide">
                        <span class="label">"Onboarding checklist — one task per line, added for every new hire"</span>
                        <textarea rows="6" prop:value={s.with_untracked(|x| x.onboarding_checklist.clone())}
                            on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| x.onboarding_checklist = v); }></textarea>
                    </label>
                </div>
            </div>
            <div class="card">
                <div class="card-head"><h3>"Approval rules"</h3></div>
                {addon_toggle(Module::Recruiting, "Offers need approval", "A manager or HR approves an offer before it is sent and before the candidate is hired.",
                    |x| x.require_offer_approval, |x, v| x.require_offer_approval = v)}
                {addon_toggle(Module::Recruiting, "Candidates must accept before they are hired", "Without this, an approved offer is enough.",
                    |x| x.require_candidate_acceptance, |x, v| x.require_candidate_acceptance = v)}
                {addon_toggle(Module::Recruiting, "Changed offers need approval again", "Changing an approved offer ends its approval.",
                    |x| x.require_reapproval_on_change, |x, v| x.require_reapproval_on_change = v)}
                {toggle("People may approve their own requests", "Time off, expenses, purchase requests, hours and offers. Needed when only one person can approve; the audit log points it out.",
                    |x| x.allow_self_approval, |x, v| x.allow_self_approval = v)}
                {toggle("Managers approve anyone's time off", "Off: a manager approves or rejects only the time off of the people who report to them, directly or through others. HR and administrators decide all.",
                    |x| x.managers_approve_any_leave, |x, v| x.managers_approve_any_leave = v)}
                {addon_toggle(Module::Projects, "Hours need approval", "Only hours approved by the project manager are invoiced.",
                    |x| x.require_time_approval, |x, v| x.require_time_approval = v)}
                {toggle("Salaries are paid by a second person", "Whoever runs the payroll of a month cannot pay it too.",
                    |x| x.payroll_needs_second_person, |x, v| x.payroll_needs_second_person = v)}
                {toggle("Refunds are paid by a second person", "Whoever issues a credit note cannot refund it too.",
                    |x| x.refund_needs_second_person, |x, v| x.refund_needs_second_person = v)}
                {addon_toggle(Module::Projects, "Project managers create draft invoices", "For the projects they manage. Finance checks and posts them.",
                    |x| x.project_managers_can_invoice, |x, v| x.project_managers_can_invoice = v)}
                {addon_toggle(Module::Projects, "Everyone on projects creates draft invoices", "Every role with access to projects, not only finance and the project manager.",
                    |x| x.employees_can_invoice_projects, |x, v| x.employees_can_invoice_projects = v)}
            </div>
            <ApprovalLimits settings=s/>
            <super::people::PeopleSettings settings=s/>
            <super::stock::InventorySettingsCard settings=s/>
            <super::automation::MailSettingsCard settings=s/>
            <super::automation::SecuritySettingsCard settings=s/>
            <super::automation::JobSettingsCard settings=s/>
            <super::branding_settings::BrandingSettingsCard settings=s/>
            <super::custom_fields_settings::CustomFieldsCard settings=s/>
            <super::workflows::WorkflowRulesCard settings=s/>
            <div class="card">
                <div class="card-head"><h3>"Appearance"</h3></div>
                <div class="theme-row">
                    <button class=move || if st.dark.get() { "theme-opt" } else { "theme-opt active" } on:click=move |_| crate::prefs::set_theme(st, jerp_core::Theme::Light)>
                        <Icon name="sun"/><span>"Light"</span>
                    </button>
                    <button class=move || if st.dark.get() { "theme-opt active" } else { "theme-opt" } on:click=move |_| crate::prefs::set_theme(st, jerp_core::Theme::Dark)>
                        <Icon name="moon"/><span>"Dark"</span>
                    </button>
                </div>
            </div>
        </div>
    }
}

/// The list of amounts above which expenses and purchase requests need a
/// certain role, or two people, to approve them.
#[component]
fn ApprovalLimits(settings: RwSignal<Settings>) -> impl IntoView {
    let st = use_app();
    // Draws the rows again when their number or kind changes, not while typing.
    let drawn = RwSignal::new(0u32);
    let redraw = move || drawn.update(|n| *n += 1);
    let change = move |i: usize, f: &dyn Fn(&mut ApprovalLimit)| {
        settings.update(|s| {
            if let Some(l) = s.approval_limits.get_mut(i) {
                f(l);
            }
        })
    };
    let add = move |_| {
        settings.update(|s| {
            let above = s.approval_limits.iter().map(|l| l.above).fold(0.0, f64::max) + 1000.0;
            s.approval_limits.push(ApprovalLimit { kind: EntityKind::ExpenseClaim, above, approver: Role::Manager, two_people: false });
        });
        redraw();
    };
    let rows = move || {
        drawn.track();
        let limits = settings.with_untracked(|s| s.approval_limits.clone());
        limits
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                let kinds = [(EntityKind::ExpenseClaim, "Expenses"), (EntityKind::Requisition, "Purchase requests")]
                    .map(|(k, name)| view! { <option value=k.as_str() prop:selected={l.kind == k}>{name}</option> })
                    .collect_view();
                let roles = Role::ALL
                    .iter()
                    .filter_map(|r| Role::parse(r))
                    .filter(|r| r.can_approve(l.kind))
                    .map(|r| view! { <option value=r.as_str() prop:selected={l.approver == r}>{fmt::humanize(r.as_str())}</option> })
                    .collect_view();
                view! {
                    <div class="limit-row">
                        <label class="field">
                            <span class="label">"For"</span>
                            <select on:change=move |ev| {
                                let kind = EntityKind::parse(&event_target_value(&ev)).unwrap_or(EntityKind::ExpenseClaim);
                                change(i, &|l| {
                                    l.kind = kind;
                                    if !l.approver.can_approve(kind) {
                                        l.approver = Role::Manager;
                                    }
                                });
                                redraw();
                            }>{kinds}</select>
                        </label>
                        <label class="field">
                            <span class="label">{move || format!("Above ({})", st.currency())}</span>
                            <input type="number" min="0" step="0.01" class="num" prop:value=l.above.to_string()
                                on:input=move |ev| { let v = event_target_value(&ev).parse::<f64>().unwrap_or(0.0); change(i, &|l| l.above = v); }/>
                        </label>
                        <label class="field">
                            <span class="label">"Approved by"</span>
                            <select on:change=move |ev| {
                                if let Some(role) = Role::parse(&event_target_value(&ev)) {
                                    change(i, &|l| l.approver = role);
                                }
                            }>{roles}</select>
                        </label>
                        <label class="check">
                            <input type="checkbox" prop:checked=l.two_people on:change=move |ev| { let v = event_target_checked(&ev); change(i, &|l| l.two_people = v); }/>
                            "and a second person"
                        </label>
                        <button class="icon-btn" title="Remove this limit" aria-label="Remove this limit" on:click=move |_| {
                            settings.update(|s| { s.approval_limits.remove(i); });
                            redraw();
                        }><Icon name="trash"/></button>
                    </div>
                }
            })
            .collect_view()
    };
    view! {
        <div class="card">
            <div class="card-head"><h3>"Approval limits"</h3>
                <button class="btn ghost sm" on:click=add><Icon name="plus"/><span>"Add limit"</span></button>
            </div>
            <p class="muted small">"Stricter rules for large expenses and purchase requests (total with tax). The highest limit below the amount counts. Administrators can always stand in. Without a limit, everyone who may approve can approve any amount."</p>
            {rows}
        </div>
    }
}

/// What the administrator types to replace posted books: the company name.
fn company_or_delete(d: &Database) -> String {
    match d.settings.company_name.trim() {
        "" => "DELETE".to_string(),
        name => name.to_string(),
    }
}

#[component]
pub fn DataPage() -> impl IntoView {
    let st = use_app();
    let location = RwSignal::new(String::from("…"));
    let server = RwSignal::new(String::new());
    leptos::task::spawn_local(async move {
        location.set(api::data_location().await);
        server.set(api::server_address().await);
    });
    let connecting = RwSignal::new(false);
    let connect = move |_| {
        let address = server.get_untracked();
        connecting.set(true);
        leptos::task::spawn_local(async move {
            // On success the window switches to the server.
            if let Err(e) = api::connect_server(&address).await {
                st.toast(false, e);
            }
            connecting.set(false);
        });
    };

    let export = move |_| {
        let name = format!("jerp-backup-{}.json", api::today());
        leptos::task::spawn_local(async move {
            let here = move || st.db.with_untracked(|d| serde_json::to_string_pretty(d).map_err(|e| e.to_string()));
            match api::export_backup(here).await {
                Ok(json) => st.save_file(name, json, "application/json"),
                Err(e) => st.toast(false, e),
            }
        });
    };

    let import = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
        input.set_value("");
        leptos::task::spawn_local(async move {
            match api::read_file(file).await {
                Ok(text) => match Database::from_json(&text) {
                    Ok(db) => {
                        let message = format!(
                            "The backup contains {} customers, {} invoices and {} employees. Everything currently stored will be replaced.",
                            db.customers.len(),
                            db.invoices.len(),
                            db.employees.len()
                        );
                        let title = "Replace all data with this backup?".to_string();
                        // Posted books: the administrator types the company name.
                        match st.db.with_untracked(|d| d.replacing_needs_name().then(|| company_or_delete(d))) {
                            Some(expected) => {
                                let backup = Arc::new(db);
                                st.modal.set(Some(Modal::TypeToConfirm {
                                    title,
                                    message: format!("{message} The current books hold posted entries; a safety backup of them is made first where the edition supports it."),
                                    expected,
                                    confirm: "Import backup".into(),
                                    cmd: Arc::new(move |confirm| Command::Import { data: Box::new((*backup).clone()), confirm }),
                                    base: api::rev(),
                                }))
                            }
                            None => st.modal.set(Some(Modal::Confirm {
                                title,
                                message,
                                confirm: "Import backup".into(),
                                cmd: Command::Import { data: Box::new(db), confirm: String::new() },
                                base: api::rev(),
                                danger: true,
                                then: None,
                            })),
                        }
                    }
                    Err(e) => st.toast(false, e),
                },
                Err(e) => st.toast(false, e),
            }
        });
    };

    let confirm = move |title: &'static str, message: &'static str, label: &'static str, cmd: Command| {
        st.modal.set(Some(Modal::Confirm {
            title: title.into(),
            message: message.into(),
            confirm: label.into(),
            cmd,
            base: api::rev(),
            danger: true,
            then: None,
        }));
    };

    // What this user may import, one tile each (the dialog can switch).
    let role = st.user.with_untracked(|u| u.as_ref().map(|u| u.role));
    let import_tiles = ImportKind::ALL
        .into_iter()
        .filter(|k| role.is_some_and(|r| k.allowed(r)))
        .map(|k| {
            view! {
                <button class="tile" on:click=move |_| st.modal.set(Some(Modal::Import { kind: k }))>
                    <Icon name="upload"/>
                    <strong>{k.label()}</strong>
                    <span class="muted">{k.hint()}</span>
                </button>
            }
        })
        .collect_view();

    let stats = move || {
        st.db.with(|d| {
            [
                ("Customers", d.customers.len(), "building"),
                ("Products", d.products.len(), "box"),
                ("Invoices", d.invoices.len(), "receipt"),
                ("Journal entries", d.journal_entries.len(), "journal"),
                ("Employees", d.employees.len(), "users"),
                ("Candidates", d.candidates.len(), "user-plus"),
                ("Projects", d.projects.len(), "folder"),
                ("Audit events", d.audit_log.len(), "history"),
            ]
        })
        .into_iter()
        .map(|(l, n, i)| view! { <Kpi label=l value=n.to_string() icon=i tone="violet"/> })
        .collect_view()
    };

    view! {
        <div class="page narrow">
            <PageHeader title="Data & backup" icon="database" subtitle=if api::is_server() {
                "Your team's data is kept on the company server. Export a backup before big changes."
            } else {
                "Your data stays on your device. Export regular backups."
            }/>
            <div class="card">
                <div class="card-head"><h3>"Storage"</h3></div>
                <p class="muted pad"><Icon name="lock"/>" " {move || location.get()}</p>
                <div class="kpi-grid compact">{stats}</div>
            </div>
            <div class="card">
                <div class="card-head"><h3>"Bring your data over"</h3></div>
                <p class="muted pad">"Coming from your previous system? Fill in a template (or adjust its export) and import customers, vendors, products with their stock, employees, accounts, opening balances and open invoices and bills. Every file is checked row by row before anything changes."</p>
                <div class="action-tiles">{import_tiles}</div>
            </div>
            <div class="card">
                <div class="card-head"><h3>"Backup & restore"</h3></div>
                <div class="action-tiles">
                    <button class="tile" on:click=export>
                        <Icon name="download"/>
                        <strong>"Export backup"</strong>
                        <span class="muted">"Save everything as a single JSON file."</span>
                    </button>
                    <label class="tile">
                        <Icon name="upload"/>
                        <strong>"Import backup"</strong>
                        <span class="muted">"Restore from a JERP JSON backup."</span>
                        <input type="file" accept=".json,application/json" class="hidden" on:change=import/>
                    </label>
                </div>
            </div>
            {api::is_tauri().then(|| view! {
                <div class="card">
                    <div class="card-head"><h3>"Company server"</h3></div>
                    <div class="pad">
                        <p class="muted">"Work on your team's shared data instead of this device's: enter the address of your JERP company server. Your own data stays on this device and you can come back to it at any time."</p>
                        <div class="inline-form">
                            <input type="url" aria-label="Company server address" placeholder="http://jerp.company.local:8080" prop:value=move || server.get()
                                on:input=move |ev| server.set(event_target_value(&ev))/>
                            <button class="btn primary" disabled=move || connecting.get() on:click=connect>
                                <Icon name="globe"/>" Connect"
                            </button>
                        </div>
                    </div>
                </div>
            })}
            <div class="card danger-zone">
                <div class="card-head"><h3>"Danger zone"</h3></div>
                <div class="action-tiles">
                    <button class="tile" on:click=move |_| {
                        let title = "Reset to demo data?";
                        let message = "All data is replaced with the Aurora Lighting demo company. Export a backup first if you need it.";
                        // Posted books of a real company: the administrator types its name.
                        match st.db.with_untracked(|d| d.replacing_needs_name().then(|| company_or_delete(d))) {
                            Some(expected) => st.modal.set(Some(Modal::TypeToConfirm {
                                title: title.into(),
                                message: format!("{message} The books hold posted entries; a safety backup of them is made first where the edition supports it."),
                                expected,
                                confirm: "Reset demo".into(),
                                cmd: Arc::new(|confirm| Command::ResetDemo { confirm }),
                                base: api::rev(),
                            })),
                            None => confirm(title, message, "Reset demo", Command::ResetDemo { confirm: String::new() }),
                        }
                    }>
                        <Icon name="refresh"/>
                        <strong>"Reset demo company"</strong>
                        <span class="muted">"Start over with realistic sample data."</span>
                    </button>
                    <button class="tile" on:click=move |_| {
                        let title = "Start with an empty company?";
                        let message = "All business data, the other users and the company settings are deleted. Only your account is kept. Next, you enter your company's details and choose a new password.";
                        // Posted books: the administrator types the company name.
                        match st.db.with_untracked(|d| d.replacing_needs_name().then(|| company_or_delete(d))) {
                            Some(expected) => st.modal.set(Some(Modal::TypeToConfirm {
                                title: title.into(),
                                message: format!("{message} The books hold posted entries; a safety backup of them is made first where the edition supports it."),
                                expected,
                                confirm: "Clear data".into(),
                                cmd: Arc::new(|confirm| Command::ClearAll { confirm }),
                                base: api::rev(),
                            })),
                            None => confirm(title, message, "Clear data", Command::ClearAll { confirm: String::new() }),
                        }
                    }>
                        <Icon name="trash"/>
                        <strong>"Start fresh"</strong>
                        <span class="muted">"Remove the demo data and users, and enter your own company."</span>
                    </button>
                </div>
            </div>
        </div>
    }
}

/// After Start fresh: the company's real details and a new password for the
/// administrator, before anything else.
#[component]
pub fn CompanySetup() -> impl IntoView {
    let st = use_app();
    let s = RwSignal::new(st.db.with_untracked(|d| d.settings.clone()));
    let me = st.user.get_untracked();
    let name = RwSignal::new(me.as_ref().map(|u| u.full_name.clone()).unwrap_or_default());
    let email = RwSignal::new(me.as_ref().map(|u| u.email.clone()).unwrap_or_default());
    let pw = RwSignal::new(String::new());
    let pw2 = RwSignal::new(String::new());

    let text = move |label: &'static str, required: bool, get: fn(&Settings) -> String, put: fn(&mut Settings, String)| {
        let initial = s.with_untracked(get);
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="text" required=required prop:value=initial on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| put(x, v)); }/>
            </label>
        }
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let settings = s.get_untracked();
        let missing = [
            (settings.company_name.trim().is_empty(), "the company name"),
            (settings.address.trim().is_empty() || settings.city.trim().is_empty(), "the address"),
            (settings.currency.trim().is_empty(), "the currency"),
            (settings.bank_iban.trim().is_empty(), "the IBAN of the company's bank account"),
        ];
        if let Some((_, what)) = missing.iter().find(|(empty, _)| *empty) {
            st.toast(false, format!("Please enter {what}"));
            return;
        }
        let password = pw.get_untracked();
        if password != pw2.get_untracked() {
            st.toast(false, "The passwords do not match");
            return;
        }
        let Some(user_id) = st.my_id() else { return };
        let Some(mut user) = st.db.with_untracked(|d| d.get_value(EntityKind::User, user_id)) else { return };
        user["full_name"] = name.get_untracked().into();
        user["email"] = email.get_untracked().into();
        // Your account, then the new password, then the company: the form
        // stays until the last step is saved.
        st.run_from(Some(api::rev()), Command::Save { kind: EntityKind::User, record: user }, move |_| {
            st.run_from(Some(api::rev()), Command::SetPassword { user_id, password }, move |_| {
                st.run_from(Some(api::rev()), Command::UpdateSettings { settings }, move |_| st.toast(true, "Your company is set up"));
            });
        });
    };

    view! {
        <div class="page narrow">
            <PageHeader title="Set up your company" icon="settings"
                subtitle="The demo data is gone. Enter your company's details: they appear on invoices, payslips and payment files."/>
            <form on:submit=submit>
                <div class="card">
                    <div class="card-head"><h3>"Company"</h3></div>
                    <div class="form-grid">
                        {text("Company name", true, |x| x.company_name.clone(), |x, v| x.company_name = v)}
                        {text("VAT ID or tax number", false, |x| x.tax_id.clone(), |x, v| x.tax_id = v)}
                        {text("Address", true, |x| x.address.clone(), |x, v| x.address = v)}
                        {text("Postcode & city", true, |x| x.city.clone(), |x, v| x.city = v)}
                        {text("Country", false, |x| x.country.clone(), |x, v| x.country = v)}
                        {text("Currency (ISO code, such as EUR or USD)", true, |x| x.currency.clone(), |x, v| x.currency = v)}
                    </div>
                </div>
                <div class="card">
                    <div class="card-head"><h3>"Bank account"</h3></div>
                    <div class="form-grid">
                        {text("IBAN or account number", true, |x| x.bank_iban.clone(), |x, v| x.bank_iban = v)}
                        {text("BIC, sort code or routing number", false, |x| x.bank_bic.clone(), |x, v| x.bank_bic = v)}
                    </div>
                </div>
                <div class="card">
                    <div class="card-head"><h3>"Your account"</h3></div>
                    <p class="muted pad">"Only your account was kept. Choose a new password: the starting passwords of the demo are known to everybody."</p>
                    <div class="form-grid">
                        <label class="field">
                            <span class="label">"Your name"</span>
                            <input type="text" required prop:value=name.get_untracked() on:input=move |ev| name.set(event_target_value(&ev))/>
                        </label>
                        <label class="field">
                            <span class="label">"Your e-mail"</span>
                            <input type="email" prop:value=email.get_untracked() on:input=move |ev| email.set(event_target_value(&ev))/>
                        </label>
                        <label class="field">
                            <span class="label">"New password (at least 8 characters)"</span>
                            <input type="password" autocomplete="new-password" required minlength="8" on:input=move |ev| pw.set(event_target_value(&ev))/>
                        </label>
                        <label class="field">
                            <span class="label">"Repeat password"</span>
                            <input type="password" autocomplete="new-password" required minlength="8" on:input=move |ev| pw2.set(event_target_value(&ev))/>
                        </label>
                    </div>
                </div>
                <div class="pad">
                    <button type="submit" class="btn primary" disabled=move || st.busy.get()><Icon name="check"/><span>"Save and start"</span></button>
                </div>
            </form>
        </div>
    }
}

#[component]
pub fn AuditPage() -> impl IntoView {
    let st = use_app();
    let query = RwSignal::new(String::new());
    let rows = move || {
        let q = query.get().to_lowercase();
        st.db.with(|d| {
            d.audit_log
                .iter()
                .rev()
                .filter(|a| {
                    q.is_empty()
                        || a.action.to_lowercase().contains(&q)
                        || a.user.to_lowercase().contains(&q)
                        || a.details.to_lowercase().contains(&q)
                })
                .take(300)
                .map(|a| {
                    view! {
                        <tr>
                            <td class="mono small">{a.at.replace('T', " ")}</td>
                            <td><strong>{a.user.clone()}</strong></td>
                            <td>{a.action.clone()}</td>
                            <td>{a.details.clone()}</td>
                        </tr>
                    }
                })
                .collect_view()
        })
    };
    view! {
        <div class="page">
            <PageHeader title="Audit log" icon="history" subtitle="Every change, who made it and when."/>
            <div class="card table-card">
                <div class="toolbar">
                    <div class="search"><Icon name="search"/>
                        <input type="search" aria-label="Search the audit log" placeholder="Search the log…" on:input=move |ev| query.set(event_target_value(&ev))/>
                    </div>
                </div>
                <div class="table-wrap">
                    <table class="table">
                        <thead><tr><th>"When"</th><th>"User"</th><th>"Action"</th><th>"Details"</th></tr></thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
            </div>
        </div>
    }
}

#[component]
pub fn AssetsPage() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let period = RwSignal::new(jerp_core::util::period_of(&jerp_core::util::add_months(&today, -1)));
    let run = move |_| {
        let p = period.get_untracked();
        st.run(Command::RunDepreciation { period: p }, |_| ());
    };
    view! {
        <div class="page">
            <PageHeader title="Fixed assets" icon="monitor" subtitle="Equipment, machinery and vehicles with straight-line depreciation.">
                <input type="month" class="month-input" aria-label="Depreciation period" max=api::today()[..7].to_string() prop:value=move || period.get() on:input=move |ev| period.set(event_target_value(&ev))/>
                <button class="btn ghost" on:click=run disabled=move || st.busy.get()><Icon name="play"/><span>"Run depreciation"</span></button>
                <button class="btn primary" on:click=move |_| st.open(EntityKind::Asset, 0)><Icon name="plus"/><span>"New asset"</span></button>
            </PageHeader>
            <EntityPage kind=EntityKind::Asset hide_header=true/>
        </div>
    }
}
