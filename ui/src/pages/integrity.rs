//! Data Integrity Center: business rules that must always hold, checked over
//! the whole company data, with what to do about each finding.

use std::cell::RefCell;
use std::time::Duration;

use jerp_core::{AreaReport, Command, Finding, IntegrityReport, Severity};
use leptos::prelude::*;

use crate::api;
use crate::components::{Empty, Kpi, PageHeader};
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, Modal};

thread_local! {
    /// The last report of this sign-in (session generation, when in ms, the
    /// report), shown again when the page is opened later on.
    static LAST: RefCell<Option<(u64, f64, IntegrityReport)>> = const { RefCell::new(None) };
}

fn severity_label(s: Severity) -> &'static str {
    match s {
        Severity::Critical => "Critical",
        Severity::Warning => "Warning",
        Severity::Info => "Note",
    }
}

fn severity_badge(s: Severity) -> &'static str {
    match s {
        Severity::Critical => "badge red",
        Severity::Warning => "badge amber",
        Severity::Info => "badge blue",
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// An area's health: CSS tone and text, e.g. ("warn", "⚠ 2 warnings").
fn area_status(a: &AreaReport) -> (&'static str, String) {
    let n = |s: Severity| a.findings.iter().filter(|f| f.severity == s).count();
    let (critical, warning, info) = (n(Severity::Critical), n(Severity::Warning), n(Severity::Info));
    if critical > 0 {
        ("bad", format!("✕ {critical} critical"))
    } else if warning > 0 {
        ("warn", format!("⚠ {}", plural(warning, "warning", "warnings")))
    } else if info > 0 {
        ("info", format!("ⓘ {}", plural(info, "note", "notes")))
    } else {
        ("ok", "✓ Healthy".into())
    }
}

/// Findings shown for a filter, most serious first.
fn filtered(r: &IntegrityReport, sev: Option<Severity>, area: &str) -> Vec<Finding> {
    let mut out: Vec<Finding> = r
        .findings()
        .filter(|f| sev.is_none_or(|s| f.severity == s) && (area.is_empty() || f.area == area))
        .cloned()
        .collect();
    out.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| a.area.cmp(&b.area)).then_with(|| a.label.cmp(&b.label)));
    out
}

fn edition() -> &'static str {
    if api::is_tauri() {
        "desktop"
    } else if api::is_server() {
        "company server"
    } else {
        "web (this browser)"
    }
}

#[component]
pub fn IntegrityPage() -> impl IntoView {
    let st = use_app();
    let report = RwSignal::new(None::<IntegrityReport>);
    let checked_ms = RwSignal::new(0.0_f64);
    let now_ms = RwSignal::new(js_sys::Date::now());
    let running = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let sev = RwSignal::new(None::<Severity>);
    let area = RwSignal::new(String::new());

    // Keep "2 min ago" current while the page is open.
    if let Ok(h) = set_interval_with_handle(move || now_ms.set(js_sys::Date::now()), Duration::from_secs(30)) {
        on_cleanup(move || h.clear());
    }

    let run = move || {
        if running.get_untracked() {
            return;
        }
        running.set(true);
        error.set(None);
        let gen = api::session_gen();
        leptos::task::spawn_local(async move {
            let res = api::integrity(move || st.db.with_untracked(|d| d.integrity_check(&api::now()))).await;
            // The page may be gone by now: only write to its signals.
            running.set(false);
            if gen != api::session_gen() {
                return; // signed out meanwhile
            }
            match res {
                Ok(r) => {
                    let at = js_sys::Date::now();
                    LAST.with(|l| *l.borrow_mut() = Some((gen, at, r.clone())));
                    checked_ms.set(at);
                    now_ms.set(at);
                    report.set(Some(r));
                }
                Err(e) => {
                    error.set(Some(e.clone()));
                    st.fail(e);
                }
            }
        });
    };

    // Show the last report again, or check now.
    match LAST.with(|l| l.borrow().clone()).filter(|(gen, _, _)| *gen == api::session_gen()) {
        Some((_, at, r)) => {
            checked_ms.set(at);
            report.set(Some(r));
        }
        None => run(),
    }

    let export = move |_| {
        let Some(r) = report.get_untracked() else { return };
        let doc = serde_json::json!({
            "kind": "JERP diagnostic report",
            "generated_at": api::now(),
            "app_version": env!("CARGO_PKG_VERSION"),
            "edition": edition(),
            "summary": {
                "critical": r.count(Severity::Critical),
                "warning": r.count(Severity::Warning),
                "info": r.count(Severity::Info),
            },
            "report": r,
        });
        let name = format!("jerp-diagnostics-{}.json", api::now().replace(':', "-"));
        st.save_file(name, serde_json::to_string_pretty(&doc).unwrap_or_default(), "application/json");
    };

    let last_check = move || {
        if report.with(|r| r.is_none()) {
            return if running.get() { "Checking…".to_string() } else { "Not checked yet".to_string() };
        }
        format!("Last full check: {}", fmt::ago(now_ms.get() - checked_ms.get()))
    };

    let kpis = move || {
        report.with(|r| {
            r.as_ref().map(|r| {
                let (c, w, i) = (r.count(Severity::Critical), r.count(Severity::Warning), r.count(Severity::Info));
                let checked: usize = r.areas.iter().map(|a| a.checked).sum();
                view! {
                    <div class="kpi-grid">
                        <Kpi label="Critical" value=c.to_string() icon="alert" tone={if c > 0 { "rose" } else { "green" }} sub="fix before relying on reports"/>
                        <Kpi label="Warnings" value=w.to_string() icon="info" tone={if w > 0 { "amber" } else { "green" }} sub="probably wrong, fix soon"/>
                        <Kpi label="Notes" value=i.to_string() icon="list" tone="blue" sub="worth a look"/>
                        <Kpi label="Checked" value=fmt::group(checked as f64, 0) icon="shield-check" tone="violet" sub=plural(r.areas.len(), "area", "areas")/>
                    </div>
                }
            })
        })
    };

    let areas = move || {
        report.with(|r| {
            let Some(r) = r.as_ref() else {
                if !running.get() {
                    return ().into_any(); // it failed: the error card above says so
                }
                return view! {
                    <div class="card"><div class="empty small"><div class="spinner"></div><p class="muted">"Checking your data…"</p></div></div>
                }
                .into_any();
            };
            if r.areas.is_empty() {
                return view! {
                    <div class="card">
                        <div class="card-head"><h3>"Areas"</h3></div>
                        <div class="area-grid"><p class="muted">"No checks are available yet."</p></div>
                    </div>
                }
                .into_any();
            }
            let cards = r
                .areas
                .iter()
                .map(|a| {
                    let (tone, text) = area_status(a);
                    let name = a.area.clone();
                    let n2 = name.clone();
                    let checked = a.checked;
                    view! {
                        <button
                            class=move || format!("area-card {tone}{}", if area.with(|x| *x == n2) { " active" } else { "" })
                            aria-pressed={
                                let n3 = name.clone();
                                move || area.with(|x| *x == n3).to_string()
                            }
                            title="Show only this area's findings"
                            on:click={
                                let name = name.clone();
                                move |_| area.update(|x| *x = if *x == name { String::new() } else { name.clone() })
                            }
                        >
                            <strong>{name.clone()}</strong>
                            <span class=format!("health {tone}")>{text}</span>
                            <span class="muted small">{format!("{} checked", fmt::group(checked as f64, 0))}</span>
                        </button>
                    }
                })
                .collect_view();
            view! {
                <div class="card">
                    <div class="card-head"><h3>"Areas"</h3></div>
                    <div class="area-grid">{cards}</div>
                </div>
            }
            .into_any()
        })
    };

    let sev_btn = move |s: Option<Severity>, label: &'static str| {
        let count = move || report.with(|r| r.as_ref().map(|r| s.map_or(r.findings().count(), |s| r.count(s))).unwrap_or(0));
        view! {
            <button
                class=move || if sev.get() == s { "active" } else { "" }
                aria-pressed=move || (sev.get() == s).to_string()
                on:click=move |_| sev.set(s)
            >
                {label} " " <span class="muted">{count}</span>
            </button>
        }
    };

    let findings = move || {
        report.with(|r| {
            let r = r.as_ref()?;
            if r.findings().next().is_none() {
                return Some(
                    view! {
                        <div class="card">
                            <Empty icon="check-circle" title="Everything adds up" text="No findings: every check passed."/>
                        </div>
                    }
                    .into_any(),
                );
            }
            let area_names: Vec<String> = r.areas.iter().filter(|a| !a.findings.is_empty()).map(|a| a.area.clone()).collect();
            let rows = move || {
                let list = report.with(|r| r.as_ref().map(|r| area.with(|a| filtered(r, sev.get(), a))).unwrap_or_default());
                if list.is_empty() {
                    return view! { <tr><td colspan="7" class="table-empty">"No findings match the filter."</td></tr> }.into_any();
                }
                list.into_iter().map(finding_row).collect_view().into_any()
            };
            Some(
                view! {
                    <div class="card table-card">
                        <div class="toolbar">
                            <div class="segmented" role="group" aria-label="Severity">
                                {sev_btn(None, "All")}
                                {sev_btn(Some(Severity::Critical), "Critical")}
                                {sev_btn(Some(Severity::Warning), "Warnings")}
                                {sev_btn(Some(Severity::Info), "Notes")}
                            </div>
                            <select class="filter-select" aria-label="Area" prop:value=move || area.get() on:change=move |ev| area.set(event_target_value(&ev))>
                                <option value="">"All areas"</option>
                                {area_names.into_iter().map(|a| {
                                    let is = a.clone();
                                    view! { <option value=a.clone() prop:selected=move || area.with(|x| *x == is)>{a.clone()}</option> }
                                }).collect_view()}
                            </select>
                        </div>
                        <div class="table-wrap">
                            <table class="table findings">
                                <thead>
                                    <tr>
                                        <th>"Severity"</th><th>"Area"</th><th>"Record"</th><th>"Message"</th>
                                        <th>"Expected"</th><th>"Actual"</th><th>"Suggestion"</th>
                                    </tr>
                                </thead>
                                <tbody>{rows}</tbody>
                            </table>
                        </div>
                    </div>
                }
                .into_any(),
            )
        })
    };

    view! {
        <div class="page">
            <PageHeader title="Data integrity" icon="shield-check" subtitle="Checks that your figures add up and the rules between records hold. Nothing is changed by a check.">
                <span class="muted small">{last_check}</span>
                <button class="btn ghost" disabled=move || report.with(|r| r.is_none()) on:click=export>
                    <Icon name="download"/><span>"Export diagnostic report"</span>
                </button>
                <button class="btn primary" disabled=move || running.get() on:click=move |_| run()>
                    <Icon name="refresh"/><span>{move || if running.get() { "Checking…" } else { "Run full check" }}</span>
                </button>
            </PageHeader>
            {move || error.get().filter(|_| report.with(|r| r.is_none())).map(|e| view! {
                <div class="card"><Empty icon="alert" title="The check could not run" text=e/></div>
            })}
            {kpis}
            {areas}
            {findings}
        </div>
    }
}

fn finding_row(f: Finding) -> impl IntoView {
    let st = use_app();
    let record = match f.record {
        Some((kind, id)) => {
            let label = if f.label.is_empty() { format!("{} #{id}", jerp_core::meta(kind).singular) } else { f.label.clone() };
            let can = st.user.with_untracked(|u| u.as_ref().is_some_and(|u| u.role.sees(kind))) && st.db.with_untracked(|d| d.module_on(kind.module()));
            let sub = jerp_core::meta(kind).singular;
            if can {
                view! {
                    <button class="link-btn" title="Open this record" on:click=move |_| st.open(kind, id)>{label}</button>
                    <span class="cell-sub">{sub}</span>
                }
                .into_any()
            } else {
                view! { <span>{label}</span><span class="cell-sub">{sub}</span> }.into_any()
            }
        }
        None => view! { <span>{if f.label.is_empty() { "—".to_string() } else { f.label.clone() }}</span> }.into_any(),
    };
    let dash = |v: Option<String>| v.filter(|s| !s.is_empty()).unwrap_or_else(|| "—".into());
    // A duplicate can be merged into the earlier record right here.
    let merge = match (f.record, f.duplicate_of) {
        (Some((kind, other)), Some(keep)) if st.can_edit(kind) => Some(view! {
            <button class="btn ghost sm" title="Merge the duplicate into the earlier record" on:click=move |_| {
                let (a, b) = st.db.with_untracked(|d| (d.title_of(kind, keep), d.title_of(kind, other)));
                st.modal.set(Some(Modal::Confirm {
                    title: format!("Merge {b} into {a}?"),
                    message: format!("Everything of {b} (documents, activities, comments and files) moves to {a}, empty fields of {a} are filled from {b}, and {b} is removed. This is noted in the audit log and cannot be undone."),
                    confirm: "Merge".into(),
                    cmd: Command::MergeRecords { kind, keep, other, fill_empty: true },
                    base: api::rev(),
                    danger: true,
                    then: None,
                }));
            }><Icon name="link"/><span>"Merge"</span></button>
        }),
        _ => None,
    };
    view! {
        <tr>
            <td><span class=severity_badge(f.severity)>{severity_label(f.severity)}</span></td>
            <td>{f.area}</td>
            <td>{record}</td>
            <td>{f.message}</td>
            <td class="mono small">{dash(f.expected)}</td>
            <td class="mono small">{dash(f.actual)}</td>
            <td class="muted">{f.suggestion} {merge}</td>
        </tr>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jerp_core::EntityKind;

    fn finding(severity: Severity, area: &str, label: &str) -> Finding {
        Finding {
            severity,
            area: area.into(),
            record: Some((EntityKind::Invoice, 7)),
            label: label.into(),
            message: "Totals differ".into(),
            expected: Some("100.00".into()),
            actual: Some("90.00".into()),
            suggestion: "Post a correction".into(),
            duplicate_of: None,
        }
    }

    #[test]
    fn statuses_and_filters() {
        let r = IntegrityReport {
            checked_at: "2026-12-14T10:00:00".into(),
            areas: vec![
                AreaReport { area: "Ledger".into(), checked: 10, findings: vec![finding(Severity::Warning, "Ledger", "B"), finding(Severity::Critical, "Ledger", "A")] },
                AreaReport { area: "Stock".into(), checked: 5, findings: vec![finding(Severity::Info, "Stock", "C")] },
                AreaReport { area: "People".into(), checked: 3, findings: vec![] },
            ],
        };
        assert_eq!(area_status(&r.areas[0]), ("bad", "✕ 1 critical".to_string()));
        assert_eq!(area_status(&r.areas[1]).0, "info");
        assert_eq!(area_status(&r.areas[2]), ("ok", "✓ Healthy".to_string()));
        let all = filtered(&r, None, "");
        assert_eq!(all.iter().map(|f| f.severity).collect::<Vec<_>>(), vec![Severity::Critical, Severity::Warning, Severity::Info]);
        assert_eq!(filtered(&r, Some(Severity::Warning), "").len(), 1);
        assert_eq!(filtered(&r, None, "Stock").len(), 1);
        assert!(filtered(&r, Some(Severity::Critical), "Stock").is_empty());
        // The report round-trips as the backends send it.
        let back: IntegrityReport = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
    }
}
