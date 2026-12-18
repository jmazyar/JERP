//! Recruiting reports: funnel, sources, time to hire, offers, jobs and
//! disqualification reasons, plus the privacy clean-up.

use jerp_core::{util::add_months, Command, EntityKind};
use leptos::prelude::*;

use crate::api;
use crate::components::{on_enter, Empty, Kpi, PageHeader};
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, Modal};

#[component]
pub fn RecruitingReports() -> impl IntoView {
    let st = use_app();
    let today = api::today();
    let from = RwSignal::new(add_months(&today, -12));
    let to = RwSignal::new(today.clone());
    let today2 = today.clone();
    let report = Memo::new(move |_| {
        let (f, t) = (from.get(), to.get());
        st.db.with(|d| d.recruiting_report(&f, &t, &today2))
    });
    let purge_info = Memo::new(move |_| {
        let today = api::today();
        st.db.with(|d| {
            let months = d.settings.candidate_retention_months;
            (months, d.candidates_to_purge(&today, months).len())
        })
    });

    let set_preset = move |v: String| {
        let today = api::today();
        let start = match v.as_str() {
            "3m" => add_months(&today, -3),
            "6m" => add_months(&today, -6),
            "12m" => add_months(&today, -12),
            "24m" => add_months(&today, -24),
            _ => String::new(),
        };
        from.set(start);
        to.set(today);
    };

    let kpis = move || {
        let r = report.get();
        let days = if r.avg_days_to_hire > 0.0 { fmt::days(r.avg_days_to_hire.round()) } else { "—".into() };
        let acc = if r.offers_sent > 0 { format!("{:.0}%", r.offer_acceptance) } else { "—".into() };
        view! {
            <Kpi label="Applicants" value=r.applicants.to_string() icon="users" tone="violet" sub=format!("{} disqualified", r.rejected)/>
            <Kpi label="Hired" value=r.hired.to_string() icon="sparkles" tone="green"/>
            <Kpi label="Average time to hire" value=days icon="clock" tone="blue" sub="from application to hire"/>
            <Kpi label="Offer acceptance" value=acc icon="send" tone="amber" sub=format!("{} of {} offers sent", r.offers_accepted, r.offers_sent)/>
            <Kpi label="Open jobs" value=r.open_jobs.to_string() icon="briefcase" tone="rose"/>
        }
    };

    let funnel = move || {
        let r = report.get();
        if r.applicants == 0 {
            return view! { <Empty icon="filter" title="No applicants in this period" text="Choose a longer period."/> }.into_any();
        }
        r.funnel
            .into_iter()
            .map(|f| {
                let w = format!("width:{}%", f.pct.clamp(0.0, 100.0));
                let stay = if f.avg_days > 0.0 { format!(" · avg {} in stage", fmt::days(f.avg_days.round())) } else { String::new() };
                view! {
                    <div>
                        <div class="stage-label">
                            <span>{fmt::humanize(&f.stage)}</span>
                            <span class="muted">{format!("{} ({:.0}%){stay}", f.reached, f.pct)}</span>
                        </div>
                        <div class="bar-track"><span class="bar-fill" style=w></span></div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };

    let sources = move || {
        let rows = report.get().sources;
        if rows.is_empty() {
            return view! { <p class="muted">"No applicants in this period."</p> }.into_any();
        }
        let body = rows
            .into_iter()
            .map(|s| {
                view! {
                    <tr>
                        <td>{s.source}</td>
                        <td class="num">{s.applicants}</td>
                        <td class="num">{s.interviewed}</td>
                        <td class="num">{s.hired}</td>
                        <td class="num strong">{format!("{:.0}%", s.conversion)}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table">
                    <thead><tr>
                        <th>"Source"</th><th class="num">"Applicants"</th><th class="num">"Interviewed"</th>
                        <th class="num">"Hired"</th><th class="num">"Hire rate"</th>
                    </tr></thead>
                    <tbody>{body}</tbody>
                </table>
            </div>
        }
        .into_any()
    };

    let reasons = move || {
        let rows = report.get().reasons;
        let total: usize = rows.iter().map(|r| r.1).sum();
        if rows.is_empty() {
            return view! { <p class="muted">"Nobody was disqualified in this period."</p> }.into_any();
        }
        rows.into_iter()
            .map(|(reason, n)| {
                let pct = n as f64 * 100.0 / total.max(1) as f64;
                let w = format!("width:{pct}%");
                view! {
                    <div>
                        <div class="stage-label"><span>{reason}</span><span class="muted">{format!("{n} ({pct:.0}%)")}</span></div>
                        <div class="bar-track"><span class="bar-fill s-lost" style=w></span></div>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };

    let jobs = move || {
        let rows = report.get().jobs;
        if rows.is_empty() {
            return view! { <p class="muted">"No published jobs yet."</p> }.into_any();
        }
        let body = rows
            .into_iter()
            .map(|j| {
                let id = j.job_id;
                let filled = format!("{} / {}", j.hired, j.openings);
                view! {
                    <tr class="clickable" tabindex="0" on:click=move |_| st.open(EntityKind::Job, id)
                        on:keydown=on_enter(move || st.open(EntityKind::Job, id))>
                        <td class="strong">{j.title}</td>
                        <td><span class={fmt::badge_class(&j.status)}>{fmt::humanize(&j.status)}</span></td>
                        <td class="num">{if j.days_open > 0 { j.days_open.to_string() } else { "—".into() }}</td>
                        <td class="num">{j.applicants}</td>
                        <td class="num">{j.active}</td>
                        <td class="num">{j.offers}</td>
                        <td class="num">{filled}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <div class="table-wrap">
                <table class="table">
                    <thead><tr>
                        <th>"Job"</th><th>"Status"</th><th class="num">"Days open"</th><th class="num">"Applicants"</th>
                        <th class="num">"In pipeline"</th><th class="num">"Offers"</th><th class="num">"Hired / openings"</th>
                    </tr></thead>
                    <tbody>{body}</tbody>
                </table>
            </div>
        }
        .into_any()
    };

    let privacy = move || {
        let (months, n) = purge_info.get();
        let text = if months == 0 {
            "Rejected candidates are kept forever. Set a retention period in Company settings to clean them up.".to_string()
        } else if n == 0 {
            format!("No rejected candidates are older than {}. Nothing to clean up.", fmt::count(months as usize, "month", "months"))
        } else {
            format!(
                "{} older than {}. Anonymizing removes their personal data but keeps the statistics.",
                fmt::count(n, "rejected candidate is", "rejected candidates are"),
                fmt::count(months as usize, "month", "months")
            )
        };
        let ask = move |_| {
            st.modal.set(Some(Modal::Confirm {
                title: "Anonymize old candidates?".into(),
                message: format!(
                    "Personal data of {} older than {} is removed for good.",
                    fmt::count(n, "rejected candidate", "rejected candidates"),
                    fmt::count(months as usize, "month", "months")
                ),
                confirm: "Anonymize".into(),
                cmd: Command::PurgeCandidates { months: 0 },
                base: api::rev(),
                danger: true,
                then: None,
            }))
        };
        view! {
            <div class="row-end">
                <p class="muted">{text}</p>
                {(n > 0).then(|| view! {
                    <button class="btn ghost danger" on:click=ask><Icon name="shield"/><span>"Anonymize now"</span></button>
                })}
            </div>
        }
    };

    let presets = [("3m", "Last 3 months"), ("6m", "Last 6 months"), ("12m", "Last 12 months"), ("24m", "Last 24 months"), ("all", "All time")];

    view! {
        <div class="page">
            <PageHeader title="Recruiting reports" icon="chart" subtitle="How fast you hire, where good candidates come from and why others drop out.">
                <button class="btn ghost" aria-label="Print" on:click=move |_| api::print()><Icon name="printer"/><span class="hide-sm">"Print"</span></button>
            </PageHeader>
            <div class="card filters no-print">
                <label class="field">
                    <span class="label">"Applied in"</span>
                    <select on:change=move |ev| set_preset(event_target_value(&ev))>
                        {presets.into_iter().map(|(v, l)| view! { <option value=v prop:selected={v == "12m"}>{l}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field">
                    <span class="label">"From"</span>
                    <input type="date" prop:value=move || from.get() on:input=move |ev| from.set(event_target_value(&ev))/>
                </label>
                <label class="field">
                    <span class="label">"To"</span>
                    <input type="date" prop:value=move || to.get() on:input=move |ev| to.set(event_target_value(&ev))/>
                </label>
            </div>
            <p class="print-only">{move || {
                let start = from.get();
                let start = if start.is_empty() { "the beginning".to_string() } else { fmt::date(&start) };
                format!("Applicants from {start} to {}", fmt::date(&to.get()))
            }}</p>
            <div class="kpi-grid">{kpis}</div>
            <div class="grid-2-1">
                <div class="card">
                    <div class="card-head"><h3>"Hiring funnel"</h3><span class="muted small">"Share of applicants who reached each stage"</span></div>
                    <div class="stage-bars">{funnel}</div>
                </div>
                <div class="card">
                    <div class="card-head"><h3>"Why candidates were disqualified"</h3></div>
                    <div class="stage-bars">{reasons}</div>
                </div>
            </div>
            <div class="card">
                <div class="card-head"><h3>"Sources"</h3></div>
                {sources}
            </div>
            <div class="card">
                <div class="card-head"><h3>"Jobs"</h3><span class="muted small">"Click a job to open it"</span></div>
                {jobs}
            </div>
            <div class="card no-print">
                <div class="card-head"><h3>"Candidate privacy"</h3></div>
                {privacy}
            </div>
        </div>
    }
}
