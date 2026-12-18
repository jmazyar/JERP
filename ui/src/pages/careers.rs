//! Public careers page with an application form (no sign-in needed).

use jerp_core::{Command, Id, JobQuestion, JobStatus, QuestionAnswer, QuestionKind};
use leptos::prelude::*;

use crate::components::Empty;
use crate::fmt;
use crate::icons::{Icon, Logo};
use crate::state::use_app;

#[derive(Clone, PartialEq)]
struct JobCard {
    id: Id,
    title: String,
    department: String,
    location: String,
    kind: String,
    remote: bool,
    salary: String,
    description: String,
    requirements: String,
    questions: Vec<JobQuestion>,
}

#[component]
pub fn Careers(#[prop(optional)] public: bool) -> impl IntoView {
    let st = use_app();
    let selected: RwSignal<Option<Id>> = RwSignal::new(None);
    let done: RwSignal<Option<String>> = RwSignal::new(None);
    let jobs = Memo::new(move |_| {
        st.db.with(|d| {
            let cur = d.settings.currency.clone();
            d.jobs
                .iter()
                .filter(|j| j.status == JobStatus::Published)
                .map(|j| JobCard {
                    id: j.id,
                    title: j.title.clone(),
                    department: j.department_id.map(|x| d.title_of(jerp_core::EntityKind::Department, x)).unwrap_or_default(),
                    location: j.location.clone(),
                    kind: fmt::humanize(j.employment_type.as_str()),
                    remote: j.remote,
                    salary: if j.salary_max > 0.0 {
                        format!("{} – {}", fmt::compact(j.salary_min, &cur), fmt::compact(j.salary_max, &cur))
                    } else {
                        String::new()
                    },
                    description: j.description.clone(),
                    requirements: j.requirements.clone(),
                    questions: j.questions.iter().filter(|q| !q.question.trim().is_empty()).cloned().collect(),
                })
                .collect::<Vec<_>>()
        })
    });
    let company = move || st.db.with(|d| d.settings.company_name.clone());
    let intro = move || st.db.with(|d| d.settings.careers_intro.clone());

    let list = move || {
        let js = jobs.get();
        if js.is_empty() {
            return view! { <Empty icon="briefcase" title="No open positions right now" text="Please check back soon."/> }.into_any();
        }
        js.into_iter()
            .map(|j| {
                let id = j.id;
                view! {
                    <button class="job-card" on:click=move |_| { done.set(None); selected.set(Some(id)); }>
                        <div>
                            <h3>{j.title.clone()}</h3>
                            <p class="muted">
                                // A job without a department or place shows no empty icon for it.
                                {(!j.department.is_empty()).then(|| view! { <Icon name="sitemap"/>{j.department.clone()} })}
                                {(!j.location.is_empty()).then(|| view! { <Icon name="map-pin"/>{j.location.clone()} })}
                                <Icon name="clock"/>{j.kind.clone()}
                            </p>
                        </div>
                        <div class="job-side">
                            {j.remote.then(|| view! { <span class="badge green">"Remote friendly"</span> })}
                            {(!j.salary.is_empty()).then(|| view! { <span class="salary">{j.salary.clone()}</span> })}
                            <Icon name="arrow-right"/>
                        </div>
                    </button>
                }
            })
            .collect_view()
            .into_any()
    };

    let detail = move || {
        let id = selected.get()?;
        // Untracked: a change to a job elsewhere must not empty a half-filled form.
        let j = jobs.with_untracked(|js| js.iter().find(|j| j.id == id).cloned())?;
        Some(view! { <JobDetail job=j selected=selected done=done/> })
    };

    view! {
        <div class={if public { "careers public" } else { "careers" }}>
            <div class="careers-hero">
                <Logo size=56/>
                <h1>{move || format!("Careers at {}", company())}</h1>
                <p>{intro}</p>
                {public.then(|| view! {
                    <button class="btn ghost light" on:click=move |_| st.show_careers.set(false)>
                        <Icon name="lock"/><span>"Staff sign in"</span>
                    </button>
                })}
            </div>
            {move || done.get().map(|msg| view! {
                <div class="card success-card">
                    <div class="modal-icon"><Icon name="check"/></div>
                    <h3>"Application sent"</h3>
                    <p>{msg}</p>
                    <button class="btn primary" on:click=move |_| done.set(None)>"See other positions"</button>
                </div>
            })}
            {move || if done.get().is_some() {
                view! { <span></span> }.into_any()
            } else if selected.get().is_some() {
                view! { <div>{detail}</div> }.into_any()
            } else {
                view! { <div class="job-list">{list}</div> }.into_any()
            }}
        </div>
    }
}

#[component]
fn JobDetail(job: JobCard, selected: RwSignal<Option<Id>>, done: RwSignal<Option<String>>) -> impl IntoView {
    let st = use_app();
    let first = RwSignal::new(String::new());
    let last = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let phone = RwSignal::new(String::new());
    let linkedin = RwSignal::new(String::new());
    let notes = RwSignal::new(String::new());
    let cover = RwSignal::new(String::new());
    let consent = RwSignal::new(false);
    let questions = job.questions.clone();
    let answers: RwSignal<Vec<String>> = RwSignal::new(vec![String::new(); questions.len()]);
    let qs_for_submit = questions.clone();
    let (company, months) = st.db.with_untracked(|d| (d.settings.company_name.clone(), d.settings.candidate_retention_months));
    let job_id = job.id;
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let cmd = Command::Apply {
            job_id,
            first_name: first.get_untracked(),
            last_name: last.get_untracked(),
            email: email.get_untracked(),
            phone: phone.get_untracked(),
            linkedin: linkedin.get_untracked(),
            notes: notes.get_untracked(),
            cover_letter: cover.get_untracked(),
            answers: qs_for_submit
                .iter()
                .zip(answers.get_untracked())
                .map(|(q, a)| QuestionAnswer { question: q.question.clone(), answer: a, passed: true })
                .collect(),
            consent: consent.get_untracked(),
        };
        st.run(cmd, move |out| {
            selected.set(None);
            done.set(Some(out.message));
        });
    };
    let input = |label: &'static str, ty: &'static str, sig: RwSignal<String>, required: bool| {
        view! {
            <label class="field">
                <span class="label">{label}{required.then(|| view! { <em class="req">" *"</em> })}</span>
                <input type=ty required=required on:input=move |ev| sig.set(event_target_value(&ev))/>
            </label>
        }
    };
    let paragraphs = |text: String| {
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| view! { <p>{l.to_string()}</p> })
            .collect_view()
    };
    let question_views = questions
        .into_iter()
        .enumerate()
        .map(|(i, q)| {
            let set_answer = move |v: String| answers.update(|a| a[i] = v);
            let req = q.required;
            let control = match q.kind {
                QuestionKind::YesNo => view! {
                    <select required=req on:change=move |ev| set_answer(event_target_value(&ev))>
                        <option value="">"Choose…"</option>
                        <option value="Yes">"Yes"</option>
                        <option value="No">"No"</option>
                    </select>
                }
                .into_any(),
                QuestionKind::Number => view! {
                    <input type="number" step="any" min="0" required=req on:input=move |ev| set_answer(event_target_value(&ev))/>
                }
                .into_any(),
                QuestionKind::Text => view! {
                    <input type="text" required=req on:input=move |ev| set_answer(event_target_value(&ev))/>
                }
                .into_any(),
            };
            view! {
                <label class="field">
                    <span class="label">{q.question.clone()}{req.then(|| view! { <em class="req">" *"</em> })}</span>
                    {control}
                </label>
            }
        })
        .collect_view();
    let has_questions = !job.questions.is_empty();
    let privacy = if months > 0 {
        format!(
            "I agree that {company} stores my data to process this application. It is deleted {} after the position is closed if I am not hired.",
            fmt::count(months as usize, "month", "months")
        )
    } else {
        format!("I agree that {company} stores my data to process this application.")
    };
    view! {
        <div class="job-detail">
            <button class="link-btn" on:click=move |_| selected.set(None)><Icon name="arrow-left"/>" All positions"</button>
            <div class="grid-2-1">
                <div class="card">
                    <h2>{job.title.clone()}</h2>
                    <p class="muted">{[&job.department, &job.location, &job.kind].into_iter().filter(|s| !s.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" · ")}</p>
                    {(!job.salary.is_empty()).then(|| view! { <p class="salary">{job.salary.clone()}</p> })}
                    <h4>"About the role"</h4>
                    {paragraphs(job.description.clone())}
                    <h4>"What you bring"</h4>
                    {paragraphs(job.requirements.clone())}
                </div>
                <form class="card apply" on:submit=submit>
                    <h3>"Apply now"</h3>
                    {input("First name", "text", first, true)}
                    {input("Last name", "text", last, true)}
                    {input("E-mail", "email", email, true)}
                    {input("Phone", "tel", phone, false)}
                    {input("LinkedIn or portfolio URL", "url", linkedin, false)}
                    {has_questions.then(|| view! { <h4 class="apply-section">"A few questions"</h4> })}
                    {question_views}
                    <label class="field">
                        <span class="label">"Cover letter"</span>
                        <textarea rows="5" placeholder="Tell us about yourself and why this role interests you"
                            on:input=move |ev| cover.set(event_target_value(&ev))></textarea>
                    </label>
                    <label class="field">
                        <span class="label">"Anything else? (salary expectations, notice period …)"</span>
                        <textarea rows="2" on:input=move |ev| notes.set(event_target_value(&ev))></textarea>
                    </label>
                    <label class="consent">
                        <input type="checkbox" required=true on:change=move |ev| consent.set(event_target_checked(&ev))/>
                        <span>{privacy}</span>
                    </label>
                    <button type="submit" class="btn primary block" disabled=move || st.busy.get()><Icon name="send"/><span>"Send application"</span></button>
                </form>
            </div>
        </div>
    }
}
