//! Company settings, data & backup, audit log, fixed assets helper.

use jerp_core::{Command, Database, EntityKind, Settings};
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

    let text = move |label: &'static str, get: fn(&Settings) -> String, put: fn(&mut Settings, String)| {
        let initial = s.with_untracked(get);
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="text" value=initial on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| put(x, v)); }/>
            </label>
        }
    };
    let number = move |label: &'static str, get: fn(&Settings) -> f64, put: fn(&mut Settings, f64)| {
        let initial = fmt::num(s.with_untracked(get)).replace(',', "");
        view! {
            <label class="field">
                <span class="label">{label}</span>
                <input type="number" step="0.01" class="num" value=initial
                    on:input=move |ev| { let v = event_target_value(&ev).parse::<f64>().unwrap_or(0.0); s.update(|x| put(x, v)); }/>
            </label>
        }
    };

    let save = move |_| st.run(Command::UpdateSettings { settings: s.get_untracked() }, |_| ());

    view! {
        <div class="page narrow">
            <PageHeader title="Company settings" icon="settings" subtitle="Your company details, currency, taxes and appearance.">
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
                <div class="card-head"><h3>"Finance & payroll"</h3></div>
                <div class="form-grid">
                    {text("Currency (ISO code)", |x| x.currency.clone(), |x, v| x.currency = v)}
                    {number("Default sales tax / VAT %", |x| x.default_tax_rate, |x, v| x.default_tax_rate = v)}
                    {number("Payment terms (days)", |x| x.payment_terms_days as f64, |x, v| x.payment_terms_days = v.max(0.0) as u32)}
                    {number("Income tax withholding %", |x| x.income_tax_rate, |x, v| x.income_tax_rate = v)}
                    {number("Social security %", |x| x.social_security_rate, |x, v| x.social_security_rate = v)}
                    {text("Invoice footer", |x| x.invoice_footer.clone(), |x, v| x.invoice_footer = v)}
                </div>
            </div>
            <div class="card">
                <div class="card-head"><h3>"Recruiting & careers page"</h3></div>
                <div class="form-grid">
                    <div class="field wide">
                        <span class="label">"Introduction shown to applicants"</span>
                        <textarea rows="3" prop:value={s.with_untracked(|x| x.careers_intro.clone())}
                            on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| x.careers_intro = v); }></textarea>
                    </div>
                    {number("Keep rejected candidates (months, 0 = forever)", |x| x.candidate_retention_months as f64, |x, v| x.candidate_retention_months = v.max(0.0) as u32)}
                    <div class="field wide">
                        <span class="label">"Onboarding checklist — one task per line, added for every new hire"</span>
                        <textarea rows="6" prop:value={s.with_untracked(|x| x.onboarding_checklist.clone())}
                            on:input=move |ev| { let v = event_target_value(&ev); s.update(|x| x.onboarding_checklist = v); }></textarea>
                    </div>
                </div>
            </div>
            <div class="card">
                <div class="card-head"><h3>"Appearance"</h3></div>
                <div class="theme-row">
                    <button class=move || if st.dark.get() { "theme-opt" } else { "theme-opt active" } on:click=move |_| st.dark.set(false)>
                        <Icon name="sun"/><span>"Light"</span>
                    </button>
                    <button class=move || if st.dark.get() { "theme-opt active" } else { "theme-opt" } on:click=move |_| st.dark.set(true)>
                        <Icon name="moon"/><span>"Dark"</span>
                    </button>
                </div>
            </div>
        </div>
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
            let db = st.db.get_untracked();
            let saved = match api::export_backup(&db).await {
                Ok(json) => api::save_file(&name, &json, "application/json").await,
                Err(e) => Err(e),
            };
            match saved {
                Ok(m) => st.toast(true, m),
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
                    Ok(db) => st.modal.set(Some(Modal::Confirm {
                        title: "Replace all data with this backup?".into(),
                        message: format!(
                            "The backup contains {} customers, {} invoices and {} employees. Everything currently stored will be replaced.",
                            db.customers.len(),
                            db.invoices.len(),
                            db.employees.len()
                        ),
                        confirm: "Import backup".into(),
                        cmd: Command::Import { data: Box::new(db) },
                        danger: true,
                        close: None,
                        reopen: None,
                    })),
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
            danger: true,
            close: None,
            reopen: None,
        }));
    };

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
                            <input type="url" placeholder="http://jerp.company.local:8080" prop:value=move || server.get()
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
                    <button class="tile" on:click=move |_| confirm(
                        "Reset to demo data?",
                        "All data is replaced with the Aurora Lighting demo company. Export a backup first if you need it.",
                        "Reset demo",
                        Command::ResetDemo,
                    )>
                        <Icon name="refresh"/>
                        <strong>"Reset demo company"</strong>
                        <span class="muted">"Start over with realistic sample data."</span>
                    </button>
                    <button class="tile" on:click=move |_| confirm(
                        "Start with an empty company?",
                        "All business data is deleted. Users, roles and settings are kept.",
                        "Clear data",
                        Command::ClearAll,
                    )>
                        <Icon name="trash"/>
                        <strong>"Start fresh"</strong>
                        <span class="muted">"Remove demo data and enter your own."</span>
                    </button>
                </div>
            </div>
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
                        <input type="search" placeholder="Search the log…" on:input=move |ev| query.set(event_target_value(&ev))/>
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
                <input type="month" class="month-input" aria-label="Depreciation period" prop:value=move || period.get() on:input=move |ev| period.set(event_target_value(&ev))/>
                <button class="btn ghost" on:click=run disabled=move || st.busy.get()><Icon name="play"/><span>"Run depreciation"</span></button>
                <button class="btn primary" on:click=move |_| st.open(EntityKind::Asset, 0)><Icon name="plus"/><span>"New asset"</span></button>
            </PageHeader>
            <EntityPage kind=EntityKind::Asset hide_header=true/>
        </div>
    }
}
