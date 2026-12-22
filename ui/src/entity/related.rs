//! What the drawer shows below the form: linked documents, comments and timeline.

use std::sync::Arc;

use jerp_core::money::SumExact;
use jerp_core::{totals, ActivityKind, Command, Database, EntityKind, Hooks, Id};
use leptos::prelude::*;
use serde_json::json;

use super::drawer::{Drafts, Panel};
use super::form::ref_select;
use crate::api;
use crate::components::Avatar;
use crate::fmt;
use crate::icons::Icon;
use crate::state::Modal;

/// Helpful related information under the form.
pub(super) fn extras(d: &Database, panel: Panel) -> AnyView {
    let Panel { kind, id, .. } = panel;
    let cur = d.settings.currency.clone();
    match kind {
        EntityKind::Customer => {
            let s = Some(id);
            let contacts: Vec<MiniRow> = d
                .contacts
                .iter()
                .filter(|c| c.customer_id == s)
                .map(|c| MiniRow {
                    kind: EntityKind::Contact,
                    id: c.id,
                    text: c.full_name(),
                    meta: if c.primary { format!("{} · primary", c.job_title) } else { c.job_title.clone() },
                    status: String::new(),
                })
                .collect();
            let opps: Vec<MiniRow> = d
                .opportunities
                .iter()
                .filter(|o| o.customer_id == s && !o.stage.is_closed())
                .map(|o| MiniRow {
                    kind: EntityKind::Opportunity,
                    id: o.id,
                    text: o.name.clone(),
                    meta: format!("{} · close {}", fmt::money(o.amount, &cur), fmt::date(&o.close_date)),
                    status: o.stage.to_string(),
                })
                .collect();
            let cases: Vec<MiniRow> = d
                .cases
                .iter()
                .filter(|c| c.customer_id == s && c.is_open())
                .map(|c| MiniRow {
                    kind: EntityKind::Case,
                    id: c.id,
                    text: c.title(),
                    meta: format!("due {}", fmt::date(&c.due_date)),
                    status: c.priority.to_string(),
                })
                .collect();
            let won: f64 = d
                .opportunities
                .iter()
                .filter(|o| o.customer_id == s && o.stage == jerp_core::OppStage::ClosedWon)
                .map(|o| o.value())
                .sum_exact();
            let pipeline: f64 = d.opportunities.iter().filter(|o| o.customer_id == s && !o.stage.is_closed()).map(|o| o.amount).sum_exact();
            let balance = d.partner_balance(true, id);
            let limit = d.get::<jerp_core::Customer>(id).map_or(0.0, |c| c.credit_limit);
            let credit = (limit > 0.0).then(|| (d.credit_used(id), limit));
            let summary = view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Open pipeline"</span><strong>{fmt::money(pipeline, &cur)}</strong></div>
                    <div><span class="muted small">"Won (all time)"</span><strong>{fmt::money(won, &cur)}</strong></div>
                    <div><span class="muted small">"Open balance"</span><strong>{fmt::money(balance, &cur)}</strong></div>
                    {credit.map(|(used, limit)| view! {
                        <div><span class="muted small">"Credit used, with open orders"</span><strong>{format!("{} of {}", fmt::money(used, &cur), fmt::money(limit, &cur))}</strong></div>
                    })}
                </section>
            };
            view! {
                {summary}
                {mini_list("Contacts", contacts, panel)}
                {mini_list("Open opportunities", opps, panel)}
                {mini_list("Open cases", cases, panel)}
                {partner_docs(true, d, panel)}
                {crate::pages::portal::portal_access(d, id)}
                {timeline_view(d, panel)}
                {merge_view(d, panel)}
            }
            .into_any()
        }
        EntityKind::Contact => {
            let s = Some(id);
            let mut rows: Vec<MiniRow> = d
                .opportunities
                .iter()
                .filter(|o| o.contact_id == s)
                .map(|o| MiniRow {
                    kind: EntityKind::Opportunity,
                    id: o.id,
                    text: o.name.clone(),
                    meta: fmt::money(o.amount, &cur),
                    status: o.stage.to_string(),
                })
                .collect();
            rows.extend(d.cases.iter().filter(|c| c.contact_id == s).map(|c| MiniRow {
                kind: EntityKind::Case,
                id: c.id,
                text: c.title(),
                meta: fmt::date(&c.opened_on),
                status: c.status.to_string(),
            }));
            view! {
                {mini_list("Opportunities and cases", rows, panel)}
                {timeline_view(d, panel)}
                {privacy_view(d, panel)}
                {merge_view(d, panel)}
            }
            .into_any()
        }
        EntityKind::Lead => {
            let lead = d.get::<jerp_core::Lead>(id).cloned().unwrap_or_default();
            let score = d.lead_score(&lead);
            let tone = if score >= 70 { "good" } else if score >= 40 { "mid" } else { "low" };
            let mut links: Vec<MiniRow> = Vec::new();
            if let Some(c) = lead.customer_id {
                links.push(MiniRow { kind: EntityKind::Customer, id: c, text: d.title_of(EntityKind::Customer, c), meta: "Customer".into(), status: String::new() });
            }
            if let Some(c) = lead.contact_id {
                links.push(MiniRow { kind: EntityKind::Contact, id: c, text: d.title_of(EntityKind::Contact, c), meta: "Contact".into(), status: String::new() });
            }
            if let Some(o) = lead.opportunity_id {
                links.push(MiniRow { kind: EntityKind::Opportunity, id: o, text: d.title_of(EntityKind::Opportunity, o), meta: "Opportunity".into(), status: String::new() });
            }
            view! {
                <section class="extra">
                    <h4>"Lead score " <span class={format!("score {tone}")}>{score.to_string()}</span></h4>
                    <div class="progress"><span style={format!("width:{score}%")}></span></div>
                    <p class="muted small">"Based on rating, source, contact details, estimated value and the number of activities."</p>
                </section>
                {mini_list("Converted into", links, panel)}
                {timeline_view(d, panel)}
                {privacy_view(d, panel)}
                {merge_view(d, panel)}
            }
            .into_any()
        }
        EntityKind::Opportunity => {
            let o = d.get::<jerp_core::Opportunity>(id).cloned().unwrap_or_default();
            let mut rows: Vec<MiniRow> = Vec::new();
            if let Some(q) = o.quote_id.and_then(|q| d.get::<jerp_core::SalesOrder>(q)) {
                rows.push(MiniRow {
                    kind: EntityKind::SalesOrder,
                    id: q.id,
                    text: q.number.clone(),
                    meta: format!("{} · {}", fmt::date(&q.date), fmt::money(totals(&q.lines).2, &cur)),
                    status: q.status.to_string(),
                });
            }
            view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Forecast category"</span><strong>{o.stage.forecast_category()}</strong></div>
                    {match o.won_amount {
                        Some(won) => view! { <div><span class="muted small">"Confirmed orders"</span><strong>{fmt::money(won, &cur)}</strong></div> },
                        None => view! { <div><span class="muted small">"Weighted amount"</span><strong>{fmt::money(o.weighted(), &cur)}</strong></div> },
                    }}
                    <div><span class="muted small">"Close date"</span><strong>{fmt::date(&o.close_date)}</strong></div>
                </section>
                {mini_list("Quote", rows, panel)}
                {timeline_view(d, panel)}
            }
            .into_any()
        }
        EntityKind::Case => {
            let c = d.get::<jerp_core::Case>(id).cloned().unwrap_or_default();
            let today = api::today();
            let (tone, text) = if !c.is_open() {
                let days = jerp_core::util::days_between(&c.opened_on, &c.resolved_on).max(0);
                let met = c.due_date.is_empty() || c.resolved_on <= c.due_date;
                (if met { "good" } else { "low" }, format!("Resolved in {} · {}", fmt::days(days as f64), if met { "within the service level" } else { "service level missed" }))
            } else if c.due_date.is_empty() {
                ("mid", "No deadline".to_string())
            } else {
                let left = jerp_core::util::days_between(&today, &c.due_date);
                match left {
                    l if l < 0 => ("low", format!("Overdue by {}", fmt::days(-l as f64))),
                    0 => ("mid", "Due today".to_string()),
                    l => ("good", format!("Due in {}", fmt::days(l as f64))),
                }
            };
            view! {
                <section class="extra">
                    <h4>"Service level"</h4>
                    <p><span class={format!("score {tone}")}>{text}</span></p>
                    <p class="muted small">"Deadline by priority: urgent 1 day, high 2, medium 3, low 5."</p>
                </section>
                {mini_list(
                    "Suggested articles",
                    d.article_suggestions(&format!("{} {}", c.subject, c.description), c.product_id, 4)
                        .into_iter()
                        .map(|(aid, t)| MiniRow { kind: EntityKind::Article, id: aid, text: t, meta: "Knowledge base".into(), status: String::new() })
                        .collect(),
                    panel,
                )}
                {timeline_view(d, panel)}
            }
            .into_any()
        }
        EntityKind::Campaign => {
            let r = d.campaign_results(id);
            let roi = r.roi.map(|x| format!("{x:+.0}%")).unwrap_or_else(|| "—".into());
            view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Leads"</span><strong>{format!("{} ({} converted)", r.leads, r.converted)}</strong></div>
                    <div><span class="muted small">"Opportunities"</span><strong>{r.opportunities.to_string()}</strong></div>
                    <div><span class="muted small">"Open pipeline"</span><strong>{fmt::money(r.pipeline, &cur)}</strong></div>
                    <div><span class="muted small">"Won revenue"</span><strong>{fmt::money(r.won, &cur)}</strong></div>
                    <div><span class="muted small">"ROI"</span><strong>{roi}</strong></div>
                </section>
            }
            .into_any()
        }
        EntityKind::Product => {
            let mut rows = d
                .warehouses
                .iter()
                .map(|w| (w.name.clone(), d.on_hand(id, Some(w.id))))
                .collect::<Vec<_>>();
            let transit = d.in_transit(id);
            if transit != 0.0 {
                rows.push(("In transit".to_string(), transit));
            }
            let list = rows
                .into_iter()
                .map(|(n, q)| view! { <div class="mini-row"><span>{n}</span><strong>{fmt::num(q)}</strong></div> })
                .collect_view();
            view! {
                <section class="extra"><h4>"Stock by warehouse"</h4>{list}</section>
                {availability_view(d, id)}
                {bins_view(d, id)}
            }
            .into_any()
        }
        EntityKind::PurchaseOrder => view! { {order_view(d, panel)} {crate::pages::supplier_portal::order_answer(d, panel.id, move || panel.reload(panel.id))} }.into_any(),
        EntityKind::Delivery | EntityKind::Receipt | EntityKind::StockCount => scan_view(d, panel),
        EntityKind::Vendor => view! {
            {super::rfq::scorecard_view(d, id)}
            {partner_docs(false, d, panel)}
            {crate::pages::supplier_portal::supplier_access(d, id, move || panel.reload_related())}
            {merge_view(d, panel)}
        }
        .into_any(),
        EntityKind::Rfq => super::rfq::rfq_extras(d, panel),
        EntityKind::WorkOrder => super::production::work_order_extras(d, panel),
        EntityKind::Routing => super::production::routing_extras(d, panel),
        EntityKind::Activity => meeting_view(d, panel),
        EntityKind::SalesOrder => view! { {order_view(d, panel)} {crate::pages::portal::quote_answer(d, panel.id)} {versions_view(d, panel)} }.into_any(),
        EntityKind::Employee => {
            let slips = d.payslips.iter().filter(|p| p.employee_id == Some(id)).count();
            let reports = d.employees.iter().filter(|e| e.manager_id == Some(id)).count();
            view! {
                {crate::pages::people::employee_extras(d, id)}
                <section class="extra">
                    <p class="muted">{format!("{slips} payslips · {reports} direct reports")}</p>
                </section>
            }
            .into_any()
        }
        EntityKind::Candidate => {
            let Some(c) = d.get::<jerp_core::Candidate>(id).cloned() else {
                return view! { <span></span> }.into_any();
            };
            let sc = d.scorecard(id);
            let score_view = (sc.interviews > 0).then(|| {
                let crit = sc
                    .criteria
                    .iter()
                    .map(|(name, avg)| {
                        let w = format!("width:{}%", (avg / 5.0 * 100.0).clamp(0.0, 100.0));
                        view! {
                            <div class="crit-row">
                                <span>{name.clone()}</span>
                                <div class="bar-track"><div class="bar-fill" style=w></div></div>
                                <strong>{format!("{avg:.1}")}</strong>
                            </div>
                        }
                    })
                    .collect_view();
                let recs = sc
                    .recommendations
                    .iter()
                    .map(|(r, n)| {
                        let r = r.clone();
                        let cls = if r.to_lowercase().ends_with("yes") { "badge green" } else { "badge red" };
                        view! { <span class=cls>{format!("{r} × {n}")}</span> }
                    })
                    .collect_view();
                view! {
                    <section class="extra">
                        <h4>"Scorecard"<span class="muted">{format!(" · {} interviews · avg {:.1} ★", sc.interviews, sc.avg_score)}</span></h4>
                        {crit}
                        <div class="chips">{recs}</div>
                    </section>
                }
            });
            let answers = (!c.answers.is_empty()).then(|| {
                let rows = c
                    .answers
                    .iter()
                    .map(|a| {
                        let cls = if a.passed { "answer" } else { "answer failed" };
                        let mark = if a.passed { "✓" } else { "✗ knockout" };
                        view! {
                            <div class=cls>
                                <span>{a.question.clone()}</span>
                                <strong>{a.answer.clone()}</strong>
                                <span class="muted small">{mark}</span>
                            </div>
                        }
                    })
                    .collect_view();
                view! { <section class="extra"><h4>"Screening answers"</h4>{rows}</section> }
            });
            // What the applicant said about salary and availability.
            let availability = (c.expected_salary > 0.0 || !c.notice_period.is_empty() || !c.available_from.is_empty()).then(|| {
                let salary = (c.expected_salary > 0.0).then(|| {
                    let s = format!("{} gross / year", fmt::money(c.expected_salary, &cur));
                    view! { <div class="mini-row"><span>"Expected salary"</span><strong>{s}</strong></div> }
                });
                let notice = (!c.notice_period.is_empty()).then(|| {
                    let n = c.notice_period.clone();
                    view! { <div class="mini-row"><span>"Notice period"</span><strong>{n}</strong></div> }
                });
                let start = (!c.available_from.is_empty()).then(|| {
                    let d = fmt::date(&c.available_from);
                    view! { <div class="mini-row"><span>"Earliest start"</span><strong>{d}</strong></div> }
                });
                view! { <section class="extra"><h4>"Salary and availability"</h4>{salary}{notice}{start}</section> }
            });
            let letter = (!c.cover_letter.trim().is_empty()).then(|| {
                let t = c.cover_letter.clone();
                view! { <section class="extra"><h4>"Cover letter"</h4><p class="cover-letter">{t}</p></section> }
            });
            let offers: Vec<MiniRow> = d
                .offers
                .iter()
                .filter(|o| o.candidate_id == Some(id))
                .map(|o| MiniRow {
                    kind: EntityKind::Offer,
                    id: o.id,
                    text: o.number.clone(),
                    meta: format!("{} · start {}", fmt::money(o.salary, &cur), fmt::date(&o.start_date)),
                    status: o.status.to_string(),
                })
                .collect();
            let interviews = d
                .interviews
                .iter()
                .filter(|i| i.candidate_id == Some(id))
                .map(|i| {
                    let who = i.interviewer_id.map(|e| d.title_of(EntityKind::Employee, e)).unwrap_or_default();
                    let iid = i.id;
                    view! {
                        <button class="mini-row link" on:click=move |_| panel.go_to(EntityKind::Interview, iid, None)>
                            <span>{format!("{} · {} {}", fmt::humanize(i.kind.as_str()), fmt::date(&i.date), i.time)}</span>
                            <span class="muted">{who}</span>
                            <span class={fmt::badge_class(i.status.as_str())}>{fmt::humanize(i.status.as_str())}</span>
                            <strong>{crate::components::stars(i.score)}</strong>
                        </button>
                    }
                })
                .collect_view();
            let history = (!c.history.is_empty()).then(|| {
                let n = c.history.len();
                let rows = c
                    .history
                    .iter()
                    .enumerate()
                    .map(|(k, h)| {
                        let next = c.history.get(k + 1).map(|x| x.date.clone()).unwrap_or_else(api::today);
                        let days = jerp_core::util::days_between(&h.date, &next).max(0);
                        let stay = if k + 1 == n && c.stage.as_str() != "Hired" && c.stage.as_str() != "Rejected" {
                            format!("{} so far", fmt::days(days as f64))
                        } else if k + 1 == n {
                            String::new()
                        } else {
                            fmt::days(days as f64)
                        };
                        let by = if h.by.is_empty() { String::new() } else { format!(" · {}", h.by) };
                        view! {
                            <div class="timeline-item">
                                <span class={fmt::badge_class(h.stage.as_str())}>{fmt::humanize(h.stage.as_str())}</span>
                                <span class="muted small">{format!("{}{by}", fmt::date(&h.date))}</span>
                                <span class="muted small">{stay}</span>
                            </div>
                        }
                    })
                    .collect_view();
                view! { <section class="extra"><h4>"Stage history"</h4><div class="timeline">{rows}</div></section> }
            });
            let reason = (c.stage.as_str() == "Rejected" && c.reject_reason.as_str() != "Unspecified").then(|| {
                let r = fmt::humanize(c.reject_reason.as_str());
                view! { <section class="extra"><div class="mini-row"><span>"Disqualified"</span><strong>{r}</strong></div></section> }
            });
            let referral = c.referred_by.map(|e| {
                let who = d.title_of(EntityKind::Employee, e);
                view! { <section class="extra"><div class="mini-row"><span>"Referred by"</span><strong>{who}</strong></div></section> }
            });
            let privacy = c.anonymized.then(|| {
                view! { <div class="notice">"This candidate was anonymized for privacy. Personal data has been removed."</div> }
            });
            view! {
                {privacy}
                {reason}
                {referral}
                {score_view}
                {availability}
                {answers}
                {mini_list("Offers", offers, panel)}
                <section class="extra"><h4>"Interviews"</h4>{interviews}</section>
                {history}
                {letter}
            }
            .into_any()
        }
        EntityKind::Offer => {
            let Some(o) = d.get::<jerp_core::Offer>(id).cloned() else {
                return view! { <span></span> }.into_any();
            };
            let cand = o.candidate_id;
            let name = cand.map(|c| d.title_of(EntityKind::Candidate, c)).unwrap_or_default();
            let steps = ["Draft", "PendingApproval", "Approved", "Sent", "Accepted"];
            let at = steps.iter().position(|s| *s == o.status.as_str());
            let bar = steps
                .iter()
                .enumerate()
                .map(|(k, s)| {
                    let cls = match at {
                        Some(a) if k < a => "stage done",
                        Some(a) if k == a => "stage current",
                        _ => "stage",
                    };
                    view! { <span class=cls>{fmt::humanize(s)}</span> }
                })
                .collect_view();
            let ended = matches!(o.status.as_str(), "Declined" | "Withdrawn").then(|| {
                let t = fmt::humanize(o.status.as_str());
                view! { <div class="notice">{format!("This offer was {}.", t.to_lowercase())}</div> }
            });
            let facts = view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Prepared by"</span><strong>{if o.prepared_by.is_empty() { "—".to_string() } else { o.prepared_by.clone() }}</strong></div>
                    <div><span class="muted small">"Approved by"</span><strong>{if o.approved_by.is_empty() { "—".to_string() } else { o.approved_by.clone() }}</strong></div>
                    <div><span class="muted small">"Sent"</span><strong>{if o.sent_on.is_empty() { "—".to_string() } else { fmt::date(&o.sent_on) }}</strong></div>
                    <div><span class="muted small">"Answered"</span><strong>{if o.responded_on.is_empty() { "—".to_string() } else { fmt::date(&o.responded_on) }}</strong></div>
                </section>
            };
            let open_cand = cand.map(|c| {
                view! {
                    <button class="mini-row link" on:click=move |_| panel.go_to(EntityKind::Candidate, c, None)>
                        <span>"Candidate"</span><strong>{name}</strong>
                    </button>
                }
            });
            view! {
                {ended}
                <section class="extra"><div class="offer-steps">{bar}</div></section>
                {facts}
                <section class="extra">{open_cand}</section>
            }
            .into_any()
        }
        EntityKind::Job => {
            let list = d
                .recruiting_funnel()
                .into_iter()
                .map(|(stage, _)| {
                    let n = d.candidates.iter().filter(|c| c.job_id == Some(id) && c.stage.as_str() == stage).count();
                    view! { <div class="mini-row"><span>{fmt::humanize(&stage)}</span><strong>{n}</strong></div> }
                })
                .collect_view();
            // A closed job whose candidates were not told yet.
            let closed = d.get::<jerp_core::Job>(id).is_some_and(|j| j.status == jerp_core::JobStatus::Closed);
            let waiting = if closed { d.open_candidates(id).len() } else { 0 };
            let flag = (waiting > 0).then(|| {
                let text = format!(
                    "This job is closed, but {} still in the pipeline. Disqualify them with the reason Position filled, or publish the job again.",
                    fmt::count(waiting, "candidate is", "candidates are")
                );
                view! { <div class="notice">{text}</div> }
            });
            view! { {flag}<section class="extra"><h4>"Candidates by stage"</h4>{list}</section> }.into_any()
        }
        EntityKind::Project => {
            let (hours, pct) = d.project_progress(id);
            let billing = {
                let unbilled = d.unbilled_hours(id);
                let rate = d.get::<jerp_core::Project>(id).map(|p| p.hourly_rate).unwrap_or(0.0);
                let invoices: Vec<MiniRow> = d
                    .invoices
                    .iter()
                    .filter(|i| i.project_id == Some(id))
                    .map(|i| MiniRow {
                        kind: EntityKind::Invoice,
                        id: i.id,
                        text: i.number.clone(),
                        meta: format!("{} · {}", fmt::date(&i.date), fmt::money(i.total(), &cur)),
                        status: i.status.to_string(),
                    })
                    .collect();
                view! {
                    <section class="extra stats-row">
                        <div><span class="muted small">"Unbilled hours"</span><strong>{fmt::num(unbilled)}</strong></div>
                        <div><span class="muted small">"Ready to invoice"</span><strong>{fmt::num(d.hours_to_invoice(id))}</strong></div>
                        <div><span class="muted small">"Unbilled value"</span><strong>{fmt::money(unbilled * rate, &cur)}</strong></div>
                    </section>
                    {mini_list("Invoices", invoices, panel)}
                }
            };
            let tasks = d.tasks.iter().filter(|t| t.project_id == Some(id)).count();
            view! {
                <section class="extra">
                    <h4>"Progress"</h4>
                    <div class="progress"><span style={format!("width:{pct:.0}%")}></span></div>
                    <p class="muted">{format!("{pct}% of {tasks} tasks done · {} hours logged", fmt::num(hours))}</p>
                </section>
                {billing}
            }
            .into_any()
        }
        EntityKind::BankTransaction => bank_match_view(d, panel),
        EntityKind::Contract => {
            let c = d.get::<jerp_core::Contract>(id).cloned().unwrap_or_default();
            let rows: Vec<MiniRow> = d
                .invoices
                .iter()
                .filter(|i| i.contract_id == Some(id))
                .rev()
                .map(|i| MiniRow {
                    kind: EntityKind::Invoice,
                    id: i.id,
                    text: i.number.clone(),
                    meta: format!("{} · {}", fmt::date(&i.date), fmt::money(i.total(), &cur)),
                    status: i.status.to_string(),
                })
                .collect();
            let billed = if c.billed_until.is_empty() { "Not billed yet".to_string() } else { fmt::date(&c.billed_until) };
            view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Monthly value"</span><strong>{fmt::money(c.mrr(), &cur)}</strong></div>
                    <div><span class="muted small">"Per year"</span><strong>{fmt::money(c.mrr() * 12.0, &cur)}</strong></div>
                    <div><span class="muted small">"Billed until"</span><strong>{billed}</strong></div>
                    <div><span class="muted small">"Ends"</span><strong>{if c.auto_renew { format!("{} (renews)", fmt::date(&c.end_date)) } else { fmt::date(&c.end_date) }}</strong></div>
                </section>
                {mini_list("Invoices", rows, panel)}
            }
            .into_any()
        }
        EntityKind::Equipment => {
            let rows: Vec<MiniRow> = d
                .maintenance_orders
                .iter()
                .filter(|m| m.equipment_id == Some(id))
                .rev()
                .take(10)
                .map(|m| MiniRow {
                    kind: EntityKind::MaintenanceOrder,
                    id: m.id,
                    text: format!("{} · {}", m.number, fmt::humanize(m.kind.as_str())),
                    meta: format!("{}{}", fmt::date(if m.completed_on.is_empty() { &m.planned_date } else { &m.completed_on }),
                        if m.cost > 0.0 { format!(" · {}", fmt::money(m.cost, &cur)) } else { String::new() }),
                    status: m.status.to_string(),
                })
                .collect();
            let cost: f64 = d.maintenance_orders.iter().filter(|m| m.equipment_id == Some(id)).map(|m| m.cost).sum_exact();
            view! {
                <section class="extra stats-row">
                    <div><span class="muted small">"Maintenance cost (all time)"</span><strong>{fmt::money(cost, &cur)}</strong></div>
                </section>
                {mini_list("Maintenance history", rows, panel)}
            }
            .into_any()
        }
        EntityKind::Requisition => {
            let r = d.get::<jerp_core::Requisition>(id).cloned().unwrap_or_default();
            let mut rows = Vec::new();
            if let Some(po) = r.purchase_order_id {
                rows.push(MiniRow { kind: EntityKind::PurchaseOrder, id: po, text: d.title_of(EntityKind::PurchaseOrder, po), meta: "Purchase order".into(), status: String::new() });
            }
            let decided = (!r.decided_by.is_empty()).then(|| view! { <p class="muted small">{format!("Decision by {}", r.decided_by)}</p> });
            view! { {decided} {mini_list("Ordered as", rows, panel)} }.into_any()
        }
        EntityKind::ReturnOrder => {
            let r = d.get::<jerp_core::ReturnOrder>(id).cloned().unwrap_or_default();
            let mut rows = Vec::new();
            if let Some(inv) = r.invoice_id {
                rows.push(MiniRow { kind: EntityKind::Invoice, id: inv, text: d.title_of(EntityKind::Invoice, inv), meta: "Original invoice".into(), status: String::new() });
            }
            if let Some(je) = r.journal_id {
                rows.push(MiniRow { kind: EntityKind::JournalEntry, id: je, text: d.title_of(EntityKind::JournalEntry, je), meta: "Credit note posting".into(), status: String::new() });
            }
            // How the credit was settled (read-only; shown once there is something to show).
            let amounts: Vec<(&str, f64)> = [
                ("Set against invoice", r.credit_applied),
                ("Customer credit", r.customer_credit),
                ("Refunded", r.refunded),
            ]
            .into_iter()
            .filter(|(_, x)| x.abs() > 0.005)
            .collect();
            let settled = (!amounts.is_empty()).then(|| {
                let cells = amounts
                    .into_iter()
                    .map(|(label, x)| view! { <div><span class="muted small">{label}</span><strong>{fmt::money(x, &cur)}</strong></div> })
                    .collect_view();
                view! { <section class="extra stats-row">{cells}</section> }
            });
            view! { {settled} {mini_list("Linked documents", rows, panel)} }.into_any()
        }
        EntityKind::Budget => {
            let b = d.get::<jerp_core::Budget>(id).cloned().unwrap_or_default();
            let actual = d.budget_actual(&b);
            let pct = if b.amount > 0.0 { actual / b.amount * 100.0 } else { 0.0 };
            let tone = if pct > 100.0 { "low" } else if pct > 85.0 { "mid" } else { "good" };
            view! {
                <section class="extra">
                    <h4>"Used " <span class={format!("score {tone}")}>{format!("{pct:.0}%")}</span></h4>
                    <div class="progress"><span style={format!("width:{:.0}%", pct.min(100.0))}></span></div>
                    <p class="muted">{format!("{} of {} booked in {}", fmt::money(actual, &cur), fmt::money(b.amount, &cur), b.year)}</p>
                </section>
            }
            .into_any()
        }
        _ => view! { <span></span> }.into_any(),
    }
}

/// Match a bank statement line to a payment, or book it to an account.
fn bank_match_view(d: &Database, panel: Panel) -> AnyView {
    let Panel { st, id, .. } = panel;
    let Some(t) = d.get::<jerp_core::BankTransaction>(id).cloned() else { return view! { <span></span> }.into_any() };
    if t.status != jerp_core::BankStatus::Unmatched {
        let what = if let Some(p) = t.payment_id {
            format!("Matched to payment {}", d.title_of(EntityKind::Payment, p))
        } else {
            format!("Booked to {}", t.account_id.map(|a| d.title_of(EntityKind::Account, a)).unwrap_or_default())
        };
        return view! {
            <section class="extra">
                <h4>"Reconciled"</h4>
                <p class="muted">{what}</p>
                <button class="btn ghost sm" disabled=move || st.busy.get() on:click=move |_| panel.run(Command::UnmatchBank { id })>
                    <Icon name="rotate"/><span>"Undo"</span>
                </button>
            </section>
        }
        .into_any();
    }
    let cands = d.bank_candidates(id);
    let accounts: Vec<(Id, String)> = d.options(EntityKind::Account);
    let default_acc = d
        .accounts
        .iter()
        .find(|a| a.code == if t.amount < 0.0 { "6800" } else { "4900" })
        .map(|a| a.id);
    let account = RwSignal::new(default_acc);
    let list = if cands.is_empty() {
        view! { <p class="muted small">"No open payments in this direction. Record the payment first, or book the line to an account below."</p> }.into_any()
    } else {
        cands
            .into_iter()
            .map(|(pid, label, exact)| {
                view! {
                    <div class="mini-row">
                        <span>{label}</span>
                        {exact.then(|| view! { <span class="badge green">"Same amount"</span> })}
                        <button class="btn ghost sm" disabled=move || st.busy.get() on:click=move |_| panel.run(Command::MatchBank { id, payment_id: pid })>
                            <Icon name="link"/><span>"Match"</span>
                        </button>
                    </div>
                }
            })
            .collect_view()
            .into_any()
    };
    let book = move |_| match account.get_untracked() {
        Some(a) => panel.run(Command::BookBank { id, account_id: a }),
        None => st.toast(false, "Choose an account first"),
    };
    view! {
        <section class="extra">
            <h4>"Match to a payment"</h4>
            {list}
        </section>
        <section class="extra">
            <h4>"Or book directly"</h4>
            <p class="muted small">"For bank charges, interest or card payments that have no payment record. Posts a journal entry against the bank account."</p>
            <div class="row-inline">
                {ref_select(Some("Account".into()), accounts, default_acc, false, move |v| account.set(v.as_u64()))}
                <button class="btn primary sm" on:click=book disabled=move || st.busy.get()><Icon name="check"/><span>"Book"</span></button>
            </div>
        </section>
    }
    .into_any()
}

/// Comment feed shown under every record.
pub(super) fn comments_view(d: &Database, panel: Panel) -> AnyView {
    let Panel { st, kind, id, .. } = panel;
    let seen = api::rev(); // the revision of the comments shown here
    let items = d.comments_for(kind, id);
    let me = st.username();
    let admin = st.user.with_untracked(|u| u.as_ref().map(|u| u.role == jerp_core::Role::Admin).unwrap_or(false));
    let text = panel.drafts.comment;
    let post = move |_| {
        let body = text.get_untracked();
        if body.trim().is_empty() {
            return;
        }
        let record = json!({"record_kind": kind.as_str(), "record_id": id, "body": body});
        st.run(Command::Save { kind: EntityKind::Comment, record }, move |_| {
            text.set(String::new());
            panel.reload_related();
        });
    };
    let n = items.len();
    let rows = items
        .into_iter()
        .map(|c| {
            let name = d.user_by_name(&c.author).map(|u| u.full_name.clone()).filter(|n| !n.is_empty()).unwrap_or(c.author.clone());
            let cid = c.id;
            let mine = c.author == me || admin;
            let when = format!("{} {}", fmt::date(c.at.get(..10).unwrap_or("")), c.at.get(11..16).unwrap_or(""));
            view! {
                <div class="comment">
                    <Avatar name=name.clone()/>
                    <div class="comment-body">
                        <div class="comment-head"><strong>{name}</strong><span class="muted small">{when}</span>
                            {mine.then(|| view! {
                                <button class="icon-btn sm" title="Delete comment" aria-label="Delete comment"
                                    on:click=move |_| st.modal.set(Some(Modal::Confirm {
                                        title: "Delete this comment?".into(),
                                        message: "This cannot be undone.".into(),
                                        confirm: "Delete".into(),
                                        cmd: Command::Delete { kind: EntityKind::Comment, id: cid },
                                        base: seen,
                                        danger: true,
                                        then: Some(Arc::new(move || panel.reload_related())),
                                    }))>
                                    <Icon name="trash"/>
                                </button>
                            })}
                        </div>
                        <p>{c.body.clone()}</p>
                    </div>
                </div>
            }
        })
        .collect_view();
    view! {
        <section class="extra comments">
            <h4>"Comments"<span class="muted">{format!(" · {n}")}</span></h4>
            <div class="comment-list">{rows}</div>
            <div class="comment-new">
                <textarea rows="2" aria-label="New comment" placeholder="Write a comment for your colleagues… (use @name to mention someone)"
                    prop:value=move || text.get()
                    on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                <button class="btn primary sm" on:click=post disabled=move || st.busy.get()><Icon name="send"/><span>"Post"</span></button>
            </div>
        </section>
    }
    .into_any()
}

// ───────────────────────────── drawer sections ─────────────────────────────

/// Recent invoices (customers) or bills (vendors) with the open balance.
fn partner_docs(customer: bool, d: &Database, panel: Panel) -> AnyView {
    let id = panel.id;
    let cur = d.settings.currency.clone();
    let docs: Vec<(EntityKind, Id, String, String, f64, String)> = if customer {
        d.invoices
            .iter()
            .filter(|i| i.customer_id == Some(id))
            .rev()
            .take(8)
            .map(|i| (EntityKind::Invoice, i.id, i.number.clone(), i.date.clone(), i.total(), i.status.to_string()))
            .collect()
    } else {
        d.bills
            .iter()
            .filter(|b| b.vendor_id == Some(id))
            .rev()
            .take(8)
            .map(|b| (EntityKind::Bill, b.id, b.number.clone(), b.date.clone(), b.total(), b.status.to_string()))
            .collect()
    };
    let balance = d.partner_balance(customer, id);
    let list = docs
        .into_iter()
        .map(|(k, did, number, date, total, status)| {
            view! {
                <button class="mini-row link" on:click=move |_| panel.go_to(k, did, None)>
                    <span>{number}</span>
                    <span class="muted">{fmt::date(&date)}</span>
                    <span class={fmt::badge_class(&status)}>{fmt::humanize(&status)}</span>
                    <strong>{fmt::money(total, &cur)}</strong>
                </button>
            }
        })
        .collect_view();
    let title = if customer { "Recent invoices" } else { "Recent bills" };
    view! {
        <section class="extra">
            <h4>{title}<span class="muted">" · open balance " {fmt::money(balance, &d.settings.currency)}</span></h4>
            {list}
        </section>
    }
    .into_any()
}

/// One line in a small related-records list.
struct MiniRow {
    kind: EntityKind,
    id: Id,
    text: String,
    meta: String,
    status: String,
}

fn mini_list(title: &'static str, rows: Vec<MiniRow>, panel: Panel) -> AnyView {
    if rows.is_empty() {
        return view! { <span></span> }.into_any();
    }
    let st = crate::state::use_app();
    let n = rows.len();
    let list = rows
        .into_iter()
        .map(|r| {
            let (k, rid) = (r.kind, r.id);
            // Deals show the company's names of the pipeline stages.
            let label = if r.kind == EntityKind::Opportunity { st.db.with_untracked(|d| d.stage_name(&r.status)) } else { fmt::humanize(&r.status) };
            let badge = (!r.status.is_empty()).then(|| view! { <span class={fmt::badge_class(&r.status)}>{label}</span> });
            view! {
                <button class="mini-row link" on:click=move |_| panel.go_to(k, rid, None)>
                    <span>{r.text}</span>
                    <span class="muted">{r.meta}</span>
                    {badge}
                </button>
            }
        })
        .collect_view();
    view! { <section class="extra"><h4>{title}<span class="muted">{format!(" · {n}")}</span></h4>{list}</section> }.into_any()
}

/// The field of an activity that links it to a record of `kind`.
fn link_key(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Customer => "customer_id",
        EntityKind::Contact => "contact_id",
        EntityKind::Lead => "lead_id",
        EntityKind::Opportunity => "opportunity_id",
        _ => "case_id",
    }
}

pub fn activity_icon(kind: ActivityKind) -> &'static str {
    use ActivityKind as K;
    match kind {
        K::Call => "phone",
        K::Email => "mail",
        K::Meeting => "video",
        K::Todo => "check-square",
        K::Note => "file",
    }
}

/// Activity history of a record with a quick "log a call / note / to-do" box.
fn timeline_view(d: &Database, panel: Panel) -> AnyView {
    let Panel { st, kind, id, .. } = panel;
    let seen = api::rev(); // the revision of the activities shown here
    let today = api::today();
    let items = d.timeline(kind, id);
    let Drafts { log: text, log_kind, log_date: when, .. } = panel.drafts;

    let log = move |_| {
        let body = text.get_untracked();
        if body.trim().is_empty() {
            st.toast(false, "Write a few words first");
            return;
        }
        let k = log_kind.get_untracked();
        let planned = matches!(k.as_str(), "Todo" | "Meeting");
        let mut rec = st.blank(EntityKind::Activity);
        rec["kind"] = json!(k);
        rec["notes"] = json!(body);
        rec["date"] = json!(when.get_untracked());
        rec["status"] = json!(if planned { "Open" } else { "Done" });
        rec[link_key(kind)] = json!(id);
        st.run(Command::Save { kind: EntityKind::Activity, record: rec }, move |_| {
            text.set(String::new());
            panel.reload_related();
        });
    };

    let kind_buttons = ActivityKind::ALL
        .iter()
        .map(|k| {
            let k = *k;
            let icon = ActivityKind::parse(k).map(activity_icon).unwrap_or_default();
            view! {
                <button type="button" title=fmt::humanize(k) class=move || if log_kind.get() == k { "active" } else { "" } on:click=move |_| log_kind.set(k.to_string())>
                    <Icon name=icon/><span class="hide-sm">{fmt::humanize(k)}</span>
                </button>
            }
        })
        .collect_view();

    let n = items.len();
    let rows = items
        .into_iter()
        .map(|a| {
            let aid = a.id;
            let done = a.status == jerp_core::ActivityStatus::Done;
            let late = !done && !a.date.is_empty() && a.date < today;
            let who = a.owner_id.map(|u| d.title_of(EntityKind::User, u)).unwrap_or_default();
            let mut meta = fmt::date(&a.date);
            if !a.time.is_empty() {
                meta = format!("{meta} {}", a.time);
            }
            if !who.is_empty() {
                meta = format!("{meta} · {who}");
            }
            if late {
                meta = format!("{meta} · overdue");
            }
            let subject = a.subject.clone();
            let notes = if a.notes.trim() == a.subject.trim() { String::new() } else { a.notes.clone() };
            let cls = if late { "tl-item late" } else if done { "tl-item done" } else { "tl-item" };
            let toggle = move |ev: leptos::ev::MouseEvent| {
                ev.stop_propagation();
                let stage = if done { "Open" } else { "Done" };
                let cmd = Command::SetStage { kind: EntityKind::Activity, id: aid, stage: stage.into() };
                st.run_from(Some(seen), cmd, move |_| panel.reload_related());
            };
            view! {
                <div class=cls>
                    <button class="tl-check" title={if done { "Reopen" } else { "Mark as done" }} on:click=toggle>
                        {done.then(|| view! { <Icon name="check"/> })}
                    </button>
                    <span class="tl-icon"><Icon name=activity_icon(a.kind)/></span>
                    <button class="tl-body" on:click=move |_| panel.go_to(EntityKind::Activity, aid, None)>
                        <strong>{subject}</strong>
                        <span class="muted small">{meta}</span>
                        {(!notes.is_empty()).then(|| view! { <span class="small tl-notes">{notes}</span> })}
                    </button>
                </div>
            }
        })
        .collect_view();

    view! {
        <section class="extra activity-feed">
            <h4>"Activity"<span class="muted">{format!(" · {n}")}</span></h4>
            <div class="tl-log">
                <div class="segmented small">{kind_buttons}</div>
                <textarea rows="2" aria-label="Activity notes" placeholder="What happened, or what needs doing?"
                    prop:value=move || text.get()
                    on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                <div class="tl-log-foot">
                    <input type="date" aria-label="Date" prop:value=move || when.get() on:input=move |ev| when.set(event_target_value(&ev))/>
                    <button class="btn primary sm" on:click=log disabled=move || st.busy.get()>
                        <Icon name="plus"/><span>"Log"</span>
                    </button>
                </div>
            </div>
            <div class="tl-list">{rows}</div>
        </section>
    }
    .into_any()
}

// ───────────────────────────── sales and CRM ─────────────────────────────

/// Merge a duplicate into this record: everything of the other one moves
/// here, and the other one is removed.
fn merge_view(d: &Database, panel: Panel) -> AnyView {
    let Panel { st, kind, id, .. } = panel;
    if !jerp_core::MERGEABLE.contains(&kind) || !st.can_edit(kind) {
        return view! { <span></span> }.into_any();
    }
    let others: Vec<(Id, String)> = d.options(kind).into_iter().filter(|(o, _)| *o != id).collect();
    if others.is_empty() {
        return view! { <span></span> }.into_any();
    }
    let other = RwSignal::new(None::<Id>);
    let fill = RwSignal::new(true);
    let what = jerp_core::meta(kind).singular.to_lowercase();
    let merge = move |_| {
        let Some(o) = other.get_untracked() else {
            st.toast(false, "Choose the duplicate first");
            return;
        };
        let name = st.db.with_untracked(|d| d.title_of(kind, o));
        st.modal.set(Some(Modal::Confirm {
            title: format!("Merge {name} into this record?"),
            message: format!(
                "Everything of {name} (documents, activities, comments and files) moves to this record and {name} is removed. This is noted in the audit log and cannot be undone."
            ),
            confirm: "Merge".into(),
            cmd: Command::MergeRecords { kind, keep: id, other: o, fill_empty: fill.get_untracked() },
            base: api::rev(),
            danger: true,
            then: Some(Arc::new(move || panel.reload(id))),
        }));
    };
    view! {
        <section class="extra">
            <h4>"Merge a duplicate"</h4>
            <p class="muted small">{format!("Entered the same {what} twice? Choose the other record: it is merged into this one, which is kept.")}</p>
            <div class="row-inline">
                {ref_select(Some("Duplicate".into()), others, None, false, move |v| other.set(v.as_u64()))}
                <button class="btn ghost sm" on:click=merge disabled=move || st.busy.get()><Icon name="link"/><span>"Merge"</span></button>
            </div>
            <label class="check small">
                <input type="checkbox" prop:checked=move || fill.get() on:change=move |ev| fill.set(event_target_checked(&ev))/>
                <span>"Fill empty fields of this record from the duplicate"</span>
            </label>
        </section>
    }
    .into_any()
}

/// Data protection for a contact or lead: export what is stored, or remove it.
fn privacy_view(d: &Database, panel: Panel) -> AnyView {
    let Panel { st, kind, id, .. } = panel;
    let removed = match kind {
        EntityKind::Contact => d.get::<jerp_core::Contact>(id).map(|c| c.anonymized_on.clone()),
        EntityKind::Lead => d.get::<jerp_core::Lead>(id).map(|l| l.anonymized_on.clone()),
        _ => None,
    };
    let Some(removed) = removed else { return view! { <span></span> }.into_any() };
    let export = move |csv: bool| {
        let file = st.db.with_untracked(|d| {
            let name = format!("personal-data-{}-{id}", kind.as_str().to_lowercase());
            if csv {
                d.personal_data_csv(kind, id, d.settings.csv_semicolon).map(|c| (format!("{name}.csv"), c, "text/csv"))
            } else {
                d.personal_data(kind, id).map(|v| (format!("{name}.json"), serde_json::to_string_pretty(&v).unwrap_or_default(), "application/json"))
            }
        });
        match file {
            Ok((name, content, mime)) => st.save_file(name, content, mime),
            Err(e) => st.toast(false, e),
        }
    };
    let anonymize = move |_| {
        st.modal.set(Some(Modal::Confirm {
            title: "Remove this person's personal data?".into(),
            message: "Name, e-mail, phone and notes are removed from the record and its activities; deals, cases and accounting documents stay. This is noted in the audit log and cannot be undone.".into(),
            confirm: "Anonymize".into(),
            cmd: Command::AnonymizePerson { kind, id },
            base: api::rev(),
            danger: true,
            then: Some(Arc::new(move || panel.reload(id))),
        }))
    };
    let editable = st.can_edit(kind) && removed.is_empty();
    view! {
        <section class="extra">
            <h4>"Personal data"</h4>
            {if removed.is_empty() {
                view! { <p class="muted small">"Give the person a copy of what is stored about them, or remove it when they ask or the consent ends."</p> }.into_any()
            } else {
                view! { <p class="muted small">{format!("Personal data was removed on {}.", fmt::date(&removed))}</p> }.into_any()
            }}
            <div class="row-inline">
                <button class="btn ghost sm" on:click=move |_| export(false)><Icon name="download"/><span>"Export (JSON)"</span></button>
                <button class="btn ghost sm" on:click=move |_| export(true)><Icon name="download"/><span>"Export (CSV)"</span></button>
                {editable.then(|| view! {
                    <button class="btn ghost sm danger" on:click=anonymize disabled=move || st.busy.get()><Icon name="trash"/><span>"Anonymize"</span></button>
                })}
            </div>
        </section>
    }
    .into_any()
}

/// A change of the attendees of an activity.
type AttendeeChange = Arc<dyn Fn(&mut jerp_core::Activity) + Send + Sync>;

/// A meeting's attendees and its calendar file.
fn meeting_view(d: &Database, panel: Panel) -> AnyView {
    let Panel { st, id, .. } = panel;
    let Some(a) = d.get::<jerp_core::Activity>(id).cloned() else { return view! { <span></span> }.into_any() };
    let editable = st.can_edit(EntityKind::Activity);
    // Saves the activity with other attendees.
    let change = move |f: AttendeeChange| {
        let Some(mut rec) = st.db.with_untracked(|d| d.get::<jerp_core::Activity>(id).cloned()) else { return };
        f(&mut rec);
        match serde_json::to_value(&rec) {
            Ok(record) => panel.run(Command::Save { kind: EntityKind::Activity, record }),
            Err(e) => st.toast(false, e.to_string()),
        }
    };
    let people: Vec<(String, String, AttendeeChange)> = a
        .attendee_ids
        .iter()
        .map(|&c| {
            let f: AttendeeChange = Arc::new(move |r: &mut jerp_core::Activity| r.attendee_ids.retain(|x| *x != c));
            (d.title_of(EntityKind::Contact, c), "Contact".to_string(), f)
        })
        .chain(a.attendee_user_ids.iter().map(|&u| {
            let name = d.users.iter().find(|x| x.id == u).map(|x| if x.full_name.is_empty() { x.username.clone() } else { x.full_name.clone() }).unwrap_or_default();
            let f: AttendeeChange = Arc::new(move |r: &mut jerp_core::Activity| r.attendee_user_ids.retain(|x| *x != u));
            (name, "Colleague".to_string(), f)
        }))
        .collect();
    let rows = people
        .into_iter()
        .map(|(name, what, f)| {
            view! {
                <div class="mini-row">
                    <span>{name}</span>
                    <span class="muted">{what}</span>
                    {editable.then(|| {
                        let f = f.clone();
                        view! { <button class="icon-btn sm" title="Remove" aria-label="Remove attendee" on:click=move |_| change(f.clone())><Icon name="x"/></button> }
                    })}
                </div>
            }
        })
        .collect_view();
    let contacts: Vec<(Id, String)> = d
        .contacts
        .iter()
        .filter(|c| !a.attendee_ids.contains(&c.id) && (a.customer_id.is_none() || c.customer_id == a.customer_id))
        .map(|c| (c.id, c.full_name()))
        .collect();
    let users: Vec<(Id, String)> = d
        .users
        .iter()
        .filter(|u| !a.attendee_user_ids.contains(&u.id))
        .map(|u| (u.id, if u.full_name.is_empty() { u.username.clone() } else { u.full_name.clone() }))
        .collect();
    let add_contact = move |v: serde_json::Value| {
        if let Some(c) = v.as_u64() {
            change(Arc::new(move |r: &mut jerp_core::Activity| r.attendee_ids.push(c)));
        }
    };
    let add_user = move |v: serde_json::Value| {
        if let Some(u) = v.as_u64() {
            change(Arc::new(move |r: &mut jerp_core::Activity| r.attendee_user_ids.push(u)));
        }
    };
    let download = move |_| match st.db.with_untracked(|d| d.activity_ics(id, &api::now())) {
        Ok((name, content)) => st.save_file(name, content, "text/calendar"),
        Err(e) => st.toast(false, e),
    };
    let reminder = (!a.remind_at.is_empty()).then(|| {
        let when = format!("{} {}", fmt::date(a.remind_at.get(..10).unwrap_or("")), a.remind_at.get(11..16).unwrap_or(""));
        view! { <p class="muted small"><Icon name="bell"/>{format!(" Reminder on {when}")}</p> }
    });
    view! {
        <section class="extra">
            <h4>"Attendees"</h4>
            {reminder}
            {rows}
            {editable.then(|| view! {
                <div class="row-inline">
                    {ref_select(Some("Add a contact".into()), contacts, None, false, add_contact)}
                    {ref_select(Some("Add a colleague".into()), users, None, false, add_user)}
                </div>
            })}
            <button class="btn ghost sm" on:click=download><Icon name="calendar"/><span>"Add to calendar (.ics)"</span></button>
        </section>
    }
    .into_any()
}

/// The versions of a quotation.
fn versions_view(d: &Database, panel: Panel) -> AnyView {
    let cur = d.settings.currency.clone();
    let Some(q) = d.get::<jerp_core::SalesOrder>(panel.id) else { return view! { <span></span> }.into_any() };
    let mut chain: Vec<&jerp_core::SalesOrder> = Vec::new();
    let mut back = q.supersedes_id;
    while let Some(o) = back.and_then(|b| d.get::<jerp_core::SalesOrder>(b)) {
        if chain.len() > 50 {
            break;
        }
        chain.push(o);
        back = o.supersedes_id;
    }
    let mut next = q.superseded_by_id;
    while let Some(o) = next.and_then(|n| d.get::<jerp_core::SalesOrder>(n)) {
        if chain.len() > 100 {
            break;
        }
        chain.push(o);
        next = o.superseded_by_id;
    }
    chain.sort_by_key(|o| o.version);
    let rows = chain
        .into_iter()
        .map(|o| MiniRow {
            kind: EntityKind::SalesOrder,
            id: o.id,
            text: format!("{} · version {}", o.number, o.version),
            meta: format!("{} · {}", fmt::date(&o.date), fmt::money(totals(&o.lines).2, &cur)),
            status: o.status.to_string(),
        })
        .collect();
    mini_list("Other versions", rows, panel)
}

/// On hand, reserved by confirmed orders, in quarantine and available.
fn availability_view(d: &Database, product: Id) -> AnyView {
    if !d.is_stocked(Some(product)) {
        return view! { <span></span> }.into_any();
    }
    let unit = d.get::<jerp_core::Product>(product).map(|p| p.unit.clone()).unwrap_or_default();
    let on = d.on_hand(product, None);
    let reserved = d.reserved(product, None);
    let quarantine = d.quarantined(product, None);
    let available = d.available(product, None);
    view! {
        <section class="extra stats-row">
            <div><span class="muted small">"On hand"</span><strong>{format!("{} {unit}", fmt::num(on))}</strong></div>
            <div><span class="muted small">"Reserved"</span><strong>{fmt::num(reserved)}</strong></div>
            {(quarantine != 0.0).then(|| view! { <div><span class="muted small">"In quarantine"</span><strong>{fmt::num(quarantine)}</strong></div> })}
            <div><span class="muted small">"Available"</span><strong class={if available < 0.0 { "neg" } else { "" }}>{fmt::num(available)}</strong></div>
        </section>
    }
    .into_any()
}

/// Stock of a product by bin and by lot or serial number.
fn bins_view(d: &Database, product: Id) -> AnyView {
    let lots: Vec<jerp_core::LotRow> = d.lots(Some(product), None).into_iter().filter(|r| !r.lot.is_empty() || !r.bin.is_empty()).collect();
    if lots.is_empty() {
        return view! { <span></span> }.into_any();
    }
    let list = lots
        .into_iter()
        .map(|r| {
            let wh = r.warehouse_id.map(|w| d.title_of(EntityKind::Warehouse, w)).unwrap_or_default();
            let place = [wh.as_str(), r.bin.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
            let lot = if r.expiry_date.is_empty() { r.lot.clone() } else { format!("{} (expires {})", r.lot, fmt::date(&r.expiry_date)) };
            view! { <div class="mini-row"><span>{place}</span><span class="muted">{lot}</span><strong>{fmt::num(r.quantity)}</strong></div> }
        })
        .collect_view();
    view! { <section class="extra"><h4>"By bin and lot"</h4>{list}</section> }.into_any()
}

/// What each line of an order delivered (received) and invoiced (billed),
/// with its deliveries (goods receipts) and invoices (bills).
fn order_view(d: &Database, panel: Panel) -> AnyView {
    let Panel { kind, id, .. } = panel;
    let sales = kind == EntityKind::SalesOrder;
    let (lines, progress) = if sales {
        match d.get::<jerp_core::SalesOrder>(id) {
            Some(o) if !matches!(o.status, jerp_core::OrderStatus::Quotation | jerp_core::OrderStatus::Expired | jerp_core::OrderStatus::Superseded) => (o.lines.clone(), d.so_progress(o)),
            _ => return view! { <span></span> }.into_any(),
        }
    } else {
        match d.get::<jerp_core::PurchaseOrder>(id) {
            Some(o) if o.status != jerp_core::PoStatus::Draft => (o.lines.clone(), d.po_progress(o)),
            _ => return view! { <span></span> }.into_any(),
        }
    };
    let rows = lines
        .iter()
        .zip(&progress)
        .map(|(l, p)| {
            let unit = l.unit.clone();
            view! {
                <tr>
                    <td>{l.description.clone()}</td>
                    <td class="num">{format!("{} {unit}", fmt::num(p.ordered))}</td>
                    <td class="num">{fmt::num(p.done)}</td>
                    <td class="num">{fmt::num(p.invoiced)}</td>
                    <td class="num">{fmt::num(p.open())}</td>
                </tr>
            }
        })
        .collect_view();
    let docs: Vec<MiniRow> = if sales {
        d.deliveries
            .iter()
            .filter(|x| x.sales_order_id == Some(id))
            .map(|x| MiniRow { kind: EntityKind::Delivery, id: x.id, text: x.number.clone(), meta: fmt::date(&x.date), status: x.status.to_string() })
            .chain(d.invoices.iter().filter(|i| i.sales_order_id == Some(id)).map(|i| MiniRow {
                kind: EntityKind::Invoice,
                id: i.id,
                text: i.title(),
                meta: fmt::date(&i.date),
                status: i.status.to_string(),
            }))
            .collect()
    } else {
        d.receipts
            .iter()
            .filter(|x| x.purchase_order_id == Some(id))
            .map(|x| MiniRow { kind: EntityKind::Receipt, id: x.id, text: x.number.clone(), meta: fmt::date(&x.date), status: x.status.to_string() })
            .chain(d.bills.iter().filter(|b| b.purchase_order_id == Some(id) || (b.credit_note && x_credits(d, b, id))).map(|b| MiniRow {
                kind: EntityKind::Bill,
                id: b.id,
                text: b.title(),
                meta: if b.credit_note { "Credit note".to_string() } else { fmt::date(&b.date) },
                status: b.status.to_string(),
            }))
            .collect()
    };
    let (done, invoiced) = if sales { ("Delivered", "Invoiced") } else { ("Received", "Billed") };
    view! {
        <section class="extra">
            <h4>{if sales { "Delivery and invoicing" } else { "Receipts and billing" }}</h4>
            <div class="table-wrap">
                <table class="table compact">
                    <thead><tr><th>"Line"</th><th class="num">"Ordered"</th><th class="num">{done}</th><th class="num">{invoiced}</th><th class="num">"Back order"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        </section>
        {mini_list(if sales { "Deliveries and invoices" } else { "Goods receipts and bills" }, docs, panel)}
    }
    .into_any()
}

/// Does vendor credit note `b` credit a bill of purchase order `po`?
fn x_credits(d: &Database, b: &jerp_core::Bill, po: Id) -> bool {
    b.credits_bill_id.and_then(|c| d.get::<jerp_core::Bill>(c)).is_some_and(|c| c.purchase_order_id == Some(po))
}

/// A scan box for a delivery, goods receipt or stock count being prepared:
/// each scanned barcode (or typed SKU) adds the quantity to its line.
fn scan_view(d: &Database, panel: Panel) -> AnyView {
    let Panel { st, kind, id, .. } = panel;
    let open = match kind {
        EntityKind::Delivery => d.get::<jerp_core::Delivery>(id).is_some_and(|x| x.status == jerp_core::ShipStatus::Draft),
        EntityKind::Receipt => d.get::<jerp_core::Receipt>(id).is_some_and(|x| x.status == jerp_core::ShipStatus::Draft),
        _ => d.get::<jerp_core::StockCount>(id).is_some_and(|x| x.status == jerp_core::CountStatus::Counting),
    };
    if !open {
        return view! { <span></span> }.into_any();
    }
    let code = RwSignal::new(String::new());
    let qty = RwSignal::new(1.0f64);
    let scan = move || {
        let c = code.get_untracked();
        if c.trim().is_empty() {
            return;
        }
        panel.run(Command::ScanItem { kind, id, code: c, quantity: qty.get_untracked() });
        code.set(String::new());
    };
    view! {
        <section class="extra">
            <h4>"Scan"</h4>
            <p class="muted small">"Scan a barcode (or type a SKU) and press Enter: the quantity is added to its line. A barcode of a package unit counts the whole package."</p>
            <div class="row-inline">
                <input type="search" class="grow" aria-label="Barcode or SKU" placeholder="Barcode or SKU…" autocomplete="off"
                    prop:value=move || code.get()
                    on:input=move |ev| code.set(event_target_value(&ev))
                    on:keydown=move |ev| if ev.key() == "Enter" { ev.prevent_default(); scan() }/>
                <input type="number" step="any" min="0" class="narrow" aria-label="Quantity" prop:value=move || qty.get().to_string()
                    on:input=move |ev| qty.set(event_target_value(&ev).parse().unwrap_or(1.0))/>
                <button class="btn primary sm" disabled=move || st.busy.get() on:click=move |_| scan()><Icon name="plus"/><span>"Add"</span></button>
            </div>
        </section>
    }
    .into_any()
}
