//! Public careers page with an application form (no sign-in needed).

use jerp_core::files::{self, size_text, FileLimits, MAX_FILES};
use jerp_core::{consent_text, Command, ContractTerm, DocCategory, Id, JobQuestion, NewFile, QuestionAnswer, QuestionKind};
use leptos::prelude::*;

use crate::api;
use crate::components::Empty;
use crate::fmt;
use crate::branding::CompanyMark;
use crate::icons::Icon;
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
    /// Contract, hours and the closing date, e.g. "Permanent · 40 hours a week".
    terms: Vec<String>,
    description: String,
    responsibilities: Vec<String>,
    requirements: Vec<String>,
    nice_to_have: Vec<String>,
    benefits: Vec<String>,
    hiring_steps: Vec<String>,
    contact_name: String,
    contact_email: String,
    questions: Vec<JobQuestion>,
    /// The job asks for no CV (e.g. student jobs).
    resume_optional: bool,
}

/// A document the applicant picked, checked and read.
#[derive(Clone, PartialEq)]
struct Picked {
    name: String,
    category: DocCategory,
    bytes: Vec<u8>,
}

/// The lines of a list in a job ad, without bullets the text may have.
fn ad_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().trim_start_matches(['•', '-', '*']).trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Contract, hours and closing date of a job, as short phrases.
fn ad_terms(j: &jerp_core::Job) -> Vec<String> {
    let mut out = Vec::new();
    out.push(match j.contract {
        ContractTerm::FixedTerm if j.contract_months > 0 => format!("Fixed term, {}", fmt::count(j.contract_months as usize, "month", "months")),
        c => fmt::humanize(c.as_str()),
    });
    if j.hours_per_week > 0.0 {
        out.push(format!("{} hours a week", fmt::num(j.hours_per_week)));
    }
    if !j.closes_on.is_empty() {
        out.push(format!("Apply by {}", fmt::date(&j.closes_on)));
    }
    out
}

/// Check and read a picked file: its type (by its contents) and its size.
async fn pick_file(file: web_sys::File, category: DocCategory, limits: FileLimits) -> Result<Picked, String> {
    let name = file.name();
    let size = file.size() as u64;
    if size == 0 {
        return Err(format!("{name} is empty"));
    }
    if size > limits.per_file {
        return Err(format!("{name} is {}: each file may be up to {}", size_text(size), size_text(limits.per_file)));
    }
    let bytes = api::read_bytes(&file).await?;
    files::file_type(&name, &bytes)?;
    Ok(Picked { name, category, bytes })
}

/// The files of a file picker.
fn picked_files(ev: &leptos::ev::Event) -> Vec<web_sys::File> {
    let input: web_sys::HtmlInputElement = event_target(ev);
    let list = input.files();
    let found: Vec<web_sys::File> = list.map(|l| (0..l.length()).filter_map(|i| l.get(i)).collect()).unwrap_or_default();
    input.set_value("");
    found
}

#[component]
pub fn Careers(#[prop(optional)] public: bool) -> impl IntoView {
    let st = use_app();
    let selected: RwSignal<Option<Id>> = RwSignal::new(None);
    let done: RwSignal<Option<String>> = RwSignal::new(None);
    let jobs = Memo::new(move |_| {
        let today = api::today();
        st.db.with(|d| {
            let cur = d.settings.currency.clone();
            d.jobs
                .iter()
                // Closed ads, and those past their closing date, are not shown.
                .filter(|j| j.accepts_applications(&today))
                .map(|j| JobCard {
                    id: j.id,
                    title: j.title.clone(),
                    department: j.department_id.map(|x| d.title_of(jerp_core::EntityKind::Department, x)).unwrap_or_default(),
                    location: j.location.clone(),
                    kind: fmt::humanize(j.employment_type.as_str()),
                    remote: j.remote,
                    salary: if j.salary_max > 0.0 {
                        format!("{} – {} gross per year", fmt::compact(j.salary_min, &cur), fmt::compact(j.salary_max, &cur))
                    } else {
                        String::new()
                    },
                    terms: ad_terms(j),
                    description: j.description.clone(),
                    responsibilities: ad_lines(&j.responsibilities),
                    requirements: ad_lines(&j.requirements),
                    nice_to_have: ad_lines(&j.nice_to_have),
                    benefits: ad_lines(&j.benefits),
                    hiring_steps: ad_lines(&j.hiring_steps),
                    contact_name: j.contact_name.clone(),
                    contact_email: j.contact_email.clone(),
                    questions: j.questions.iter().filter(|q| !q.question.trim().is_empty()).cloned().collect(),
                    resume_optional: j.resume_optional,
                })
                .collect::<Vec<_>>()
        })
    });
    let company = move || st.db.with(|d| d.settings.company_name.clone());
    let intro = move || st.db.with(|d| d.settings.careers_intro.clone());
    let about = Memo::new(move |_| st.db.with(|d| d.settings.branding.careers.about.clone()));
    // The company's picture behind the title, darkened so the text stays readable.
    let hero_style = Memo::new(move |_| {
        st.db.with(|d| {
            let img = &d.settings.branding.careers.header_image;
            if img.is_empty() {
                String::new()
            } else {
                format!("background:linear-gradient(rgba(12,14,30,.55),rgba(12,14,30,.55)),url(\"{img}\") center/cover no-repeat")
            }
        })
    });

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
                            {(!j.terms.is_empty()).then(|| view! { <p class="muted small">{j.terms.join(" · ")}</p> })}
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
            <div class="careers-hero" style=move || hero_style.get()>
                <CompanyMark size=56/>
                <h1>{move || format!("Careers at {}", company())}</h1>
                <p>{intro}</p>
                {public.then(|| view! {
                    <button class="btn ghost light" on:click=move |_| st.show_careers.set(false)>
                        <Icon name="lock"/><span>"Staff sign in"</span>
                    </button>
                })}
            </div>
            {move || {
                let text = about.get();
                (!text.trim().is_empty()).then(|| view! {
                    <section class="card careers-about">
                        <h2>{move || format!("About {}", company())}</h2>
                        <p>{text}</p>
                    </section>
                })
            }}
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
    let expected = RwSignal::new(String::new());
    let notice = RwSignal::new(String::new());
    let start = RwSignal::new(String::new());
    let cover = RwSignal::new(String::new());
    let consent = RwSignal::new(false);
    // The documents: a CV, a cover letter as a file, certificates and others.
    let cv: RwSignal<Option<Picked>> = RwSignal::new(None);
    let letter: RwSignal<Option<Picked>> = RwSignal::new(None);
    let others: RwSignal<Vec<Picked>> = RwSignal::new(Vec::new());
    let file_error: RwSignal<Option<String>> = RwSignal::new(None);
    let limits = RwSignal::new(FileLimits::default());
    leptos::task::spawn_local(async move {
        let found = api::upload_limits().await;
        let _ = limits.try_set(found);
    });
    let cv_required = !job.resume_optional;
    let questions = job.questions.clone();
    let answers: RwSignal<Vec<String>> = RwSignal::new(vec![String::new(); questions.len()]);
    let qs_for_submit = questions.clone();
    let (company, months) = st.db.with_untracked(|d| (d.settings.company_name.clone(), d.settings.candidate_retention_months));
    let job_id = job.id;
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let mut picked: Vec<Picked> = cv.get_untracked().into_iter().chain(letter.get_untracked()).collect();
        picked.extend(others.get_untracked());
        let total: u64 = picked.iter().map(|p| p.bytes.len() as u64).sum();
        let limit = limits.get_untracked().per_request;
        let problem = if cv_required && cv.with_untracked(Option::is_none) {
            Some("Please attach your CV (résumé).".to_string())
        } else if picked.len() > MAX_FILES {
            Some(format!("Please send at most {MAX_FILES} documents."))
        } else if total > limit {
            Some(format!("Your documents are {} together; at most {} can be sent with one application.", size_text(total), size_text(limit)))
        } else {
            None
        };
        if let Some(problem) = problem {
            file_error.set(Some(problem.clone()));
            st.toast(false, problem);
            return;
        }
        let salary = expected.get_untracked().trim().replace(',', ".");
        let expected_salary = if salary.is_empty() { Ok(0.0) } else { salary.parse::<f64>() };
        let Ok(expected_salary) = expected_salary.map(|x| x.max(0.0)) else {
            st.toast(false, "Please enter your expected salary as a number, or leave it empty.");
            return;
        };
        file_error.set(None);
        let (documents, contents): (Vec<NewFile>, Vec<Vec<u8>>) =
            picked.into_iter().map(|p| (NewFile { name: p.name, category: p.category, ..NewFile::default() }, p.bytes)).unzip();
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
            documents,
            expected_salary,
            notice_period: notice.get_untracked(),
            available_from: start.get_untracked(),
        };
        st.run_files(None, cmd, contents, move |out| {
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
    // Pick one file into `slot`, or add files to the others.
    let pick_one = move |ev: leptos::ev::Event, slot: RwSignal<Option<Picked>>, category: DocCategory| {
        let Some(file) = picked_files(&ev).into_iter().next() else { return };
        leptos::task::spawn_local(async move {
            match pick_file(file, category, limits.get_untracked()).await {
                Ok(p) => {
                    let _ = slot.try_set(Some(p));
                    let _ = file_error.try_set(None);
                }
                Err(e) => {
                    let _ = file_error.try_set(Some(e));
                }
            }
        });
    };
    let pick_more = move |ev: leptos::ev::Event| {
        let chosen = picked_files(&ev);
        leptos::task::spawn_local(async move {
            let mut problems = Vec::new();
            for file in chosen {
                match pick_file(file, DocCategory::Certificate, limits.get_untracked()).await {
                    Ok(p) => {
                        let _ = others.try_update(|o| o.push(p));
                    }
                    Err(e) => problems.push(e),
                }
            }
            let _ = file_error.try_set((!problems.is_empty()).then(|| problems.join(". ")));
        });
    };
    let row = |p: &Picked| (p.name.clone(), size_text(p.bytes.len() as u64));
    let one_file = move |slot: RwSignal<Option<Picked>>| {
        move || {
            slot.with(|s| s.as_ref().map(row)).map(|(name, size)| {
                view! {
                    <ul class="file-list">
                        <li>
                            <Icon name="file-text"/><span>{name.clone()}</span><span class="muted small">{size}</span>
                            <button type="button" class="icon-btn sm" title="Remove" aria-label=format!("Remove {name}") on:click=move |_| slot.set(None)>
                                <Icon name="x"/>
                            </button>
                        </li>
                    </ul>
                }
            })
        }
    };
    let other_files = move || {
        let rows = others.with(|o| o.iter().map(row).collect::<Vec<_>>());
        (!rows.is_empty()).then(|| {
            let items = rows
                .into_iter()
                .enumerate()
                .map(|(i, (name, size))| {
                    view! {
                        <li>
                            <Icon name="file-text"/><span>{name.clone()}</span><span class="muted small">{size}</span>
                            <button type="button" class="icon-btn sm" title="Remove" aria-label=format!("Remove {name}")
                                on:click=move |_| others.update(|o| if i < o.len() { o.remove(i); })>
                                <Icon name="x"/>
                            </button>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="file-list">{items}</ul> }
        })
    };
    let cv_label = if cv_required { "CV (résumé)" } else { "CV (résumé), optional for this position" };
    let has_questions = !job.questions.is_empty();
    // The same retention rule that the privacy clean-up applies.
    let privacy = consent_text(&company, months);
    let bullets = |title: &'static str, items: Vec<String>| {
        (!items.is_empty()).then(|| {
            view! {
                <h4>{title}</h4>
                <ul class="ad-list">{items.into_iter().map(|t| view! { <li>{t}</li> }).collect_view()}</ul>
            }
        })
    };
    let steps = (!job.hiring_steps.is_empty()).then(|| {
        let items = job.hiring_steps.clone().into_iter().map(|t| view! { <li>{t}</li> }).collect_view();
        view! { <h4>"How we hire"</h4><ol class="ad-list">{items}</ol> }
    });
    let contact = (!job.contact_name.is_empty() || !job.contact_email.is_empty()).then(|| {
        let name = if job.contact_name.is_empty() { job.contact_email.clone() } else { job.contact_name.clone() };
        let mail = (!job.contact_email.is_empty()).then(|| {
            let href = format!("mailto:{}", job.contact_email);
            view! { " · " <a href=href>{job.contact_email.clone()}</a> }
        });
        view! { <p class="muted small ad-contact">"Questions about this job? " {name} {mail}</p> }
    });
    view! {
        <div class="job-detail">
            <button class="link-btn" on:click=move |_| selected.set(None)><Icon name="arrow-left"/>" All positions"</button>
            <div class="grid-2-1">
                <div class="card">
                    <h2>{job.title.clone()}</h2>
                    <p class="muted">{[&job.department, &job.location, &job.kind].into_iter().filter(|s| !s.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" · ")}</p>
                    {(!job.salary.is_empty()).then(|| view! { <p class="salary">{job.salary.clone()}</p> })}
                    {(!job.terms.is_empty()).then(|| view! { <p class="muted">{job.terms.join(" · ")}</p> })}
                    <h4>"About the role"</h4>
                    {paragraphs(job.description.clone())}
                    {bullets("Your tasks", job.responsibilities.clone())}
                    {bullets("What you bring", job.requirements.clone())}
                    {bullets("Nice to have", job.nice_to_have.clone())}
                    {bullets("What we offer", job.benefits.clone())}
                    {steps}
                    {contact}
                </div>
                <form class="card apply" on:submit=submit>
                    <h3>"Apply now"</h3>
                    {input("First name", "text", first, true)}
                    {input("Last name", "text", last, true)}
                    {input("E-mail", "email", email, true)}
                    {input("Phone", "tel", phone, false)}
                    {input("LinkedIn or portfolio URL", "url", linkedin, false)}
                    <h4 class="apply-section">"Your documents"</h4>
                    <p class="muted small">{move || limits.with(FileLimits::hint)}</p>
                    <div class="field">
                        <span class="label">{cv_label}{cv_required.then(|| view! { <em class="req">" *"</em> })}</span>
                        <label class="btn ghost sm file-btn">
                            <Icon name="upload"/><span>{move || if cv.with(Option::is_some) { "Choose another file" } else { "Choose file" }}</span>
                            <input type="file" accept=files::ACCEPT aria-label="CV (résumé)" on:change=move |ev| pick_one(ev, cv, DocCategory::Resume)/>
                        </label>
                        {one_file(cv)}
                    </div>
                    <div class="field">
                        <span class="label">"Cover letter as a file (optional; or type it below)"</span>
                        <label class="btn ghost sm file-btn">
                            <Icon name="upload"/><span>{move || if letter.with(Option::is_some) { "Choose another file" } else { "Choose file" }}</span>
                            <input type="file" accept=files::ACCEPT aria-label="Cover letter file" on:change=move |ev| pick_one(ev, letter, DocCategory::CoverLetter)/>
                        </label>
                        {one_file(letter)}
                    </div>
                    <div class="field">
                        <span class="label">"Certificates, references and other documents (optional)"</span>
                        <label class="btn ghost sm file-btn">
                            <Icon name="upload"/><span>"Add files"</span>
                            <input type="file" multiple=true accept=files::ACCEPT aria-label="Certificates and other documents" on:change=pick_more/>
                        </label>
                        {other_files}
                    </div>
                    {move || file_error.get().map(|e| view! { <p class="field-error" role="alert">{e}</p> })}
                    {has_questions.then(|| view! { <h4 class="apply-section">"A few questions"</h4> })}
                    {question_views}
                    <label class="field">
                        <span class="label">"Cover letter"</span>
                        <textarea rows="5" placeholder="Tell us about yourself and why this role interests you"
                            on:input=move |ev| cover.set(event_target_value(&ev))></textarea>
                    </label>
                    <h4 class="apply-section">"Salary and availability"</h4>
                    <label class="field">
                        <span class="label">"Expected salary (gross per year, optional)"</span>
                        <input type="number" min="0" step="any" inputmode="decimal" on:input=move |ev| expected.set(event_target_value(&ev))/>
                    </label>
                    <label class="field">
                        <span class="label">"Notice period (optional)"</span>
                        <input type="text" placeholder="e.g. 3 months" on:input=move |ev| notice.set(event_target_value(&ev))/>
                    </label>
                    <label class="field">
                        <span class="label">"Earliest start date (optional)"</span>
                        <input type="date" on:input=move |ev| start.set(event_target_value(&ev))/>
                    </label>
                    <label class="field">
                        <span class="label">"Anything else?"</span>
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
