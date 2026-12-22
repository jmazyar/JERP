//! Recruiting beyond the basic pipeline (the features of an applicant
//! tracking system):
//!
//! * **Screening questions** with automatic knockout on the careers page.
//! * **Stage history** for every candidate (time in stage, time to hire).
//! * **Disqualification reasons**, referrals and structured **scorecards**.
//! * **Offers** with approval, sending, acceptance and a printable letter.
//! * **E-mail templates** with placeholders and a logged message history.
//! * **Privacy**: consent on applications and anonymization after a retention
//!   period. The audit log is kept for good, so messages of commands call a
//!   candidate by number, never by name.
//! * **Onboarding** checklist created as tasks for every new hire.
//! * **Recruiting reports**: funnel, sources, time to hire, offers, reasons.

use serde::{Deserialize, Serialize};

use crate::db::{Ctx, Database, Outcome};
use crate::files::NewFile;
use crate::model::*;
use crate::schema::humanize;
use crate::util::*;

/// A job application from the careers page ([`crate::db::Command::Apply`]).
pub(crate) struct Application {
    pub job_id: Id,
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub phone: String,
    pub linkedin: String,
    pub notes: String,
    pub cover_letter: String,
    pub answers: Vec<QuestionAnswer>,
    pub documents: Vec<NewFile>,
    pub expected_salary: f64,
    pub notice_period: String,
    pub available_from: String,
}

/// The privacy consent applicants agree to on the careers page. It states
/// the retention rule that [`Database::candidates_to_purge`] applies: a
/// rejected applicant is anonymized `months` after the last change of their
/// application (0: kept until somebody anonymizes them).
pub fn consent_text(company: &str, months: u32) -> String {
    let base = format!("I agree that {company} stores my data to process this application.");
    match months.min(MAX_RETENTION_MONTHS) {
        0 => format!("{base} If I am not hired, I can ask {company} to delete it at any time."),
        1 => format!("{base} If I am not hired, my personal data is anonymized 1 month after my application is turned down."),
        m => format!("{base} If I am not hired, my personal data is anonymized {m} months after my application is turned down."),
    }
}

// ───────────────────────────── report types ─────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceRow {
    pub source: String,
    pub applicants: usize,
    pub interviewed: usize,
    pub hired: usize,
    /// Hired as a share of applicants.
    pub conversion: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FunnelRow {
    pub stage: String,
    pub reached: usize,
    /// Share of all applicants that reached the stage.
    pub pct: f64,
    /// Average days candidates spent in this stage.
    pub avg_days: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct JobRow {
    pub job_id: Id,
    pub title: String,
    pub status: String,
    pub days_open: i64,
    pub applicants: usize,
    pub active: usize,
    pub offers: usize,
    pub hired: usize,
    pub openings: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecruitingReport {
    pub applicants: usize,
    pub hired: usize,
    pub rejected: usize,
    pub avg_days_to_hire: f64,
    pub offers_sent: usize,
    pub offers_accepted: usize,
    pub offer_acceptance: f64,
    pub open_jobs: usize,
    pub funnel: Vec<FunnelRow>,
    pub sources: Vec<SourceRow>,
    pub jobs: Vec<JobRow>,
    pub reasons: Vec<(String, usize)>,
}

/// Interview feedback summed up for one candidate.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scorecard {
    pub interviews: usize,
    pub avg_score: f64,
    /// Average per criterion.
    pub criteria: Vec<(String, f64)>,
    /// Count per recommendation (Strong yes … Strong no).
    pub recommendations: Vec<(String, usize)>,
}

/// Longest time rejected candidates can be kept (100 years).
pub(crate) const MAX_RETENTION_MONTHS: u32 = 1200;

/// Pipeline order of the stages (Rejected is outside the order).
const ORDER: [Stage; 5] = [Stage::Applied, Stage::Screening, Stage::Interview, Stage::Offer, Stage::Hired];

fn rank(s: Stage) -> Option<usize> {
    ORDER.iter().position(|x| *x == s)
}

impl Database {
    // ───────────────────────── stage history ─────────────────────────

    /// Record the candidate's current stage in the history if it changed.
    pub(crate) fn log_stage(&mut self, ctx: &Ctx, id: Id) {
        if let Some(c) = self.get_mut::<Candidate>(id) {
            if c.history.last().map(|h| h.stage) != Some(c.stage) {
                let date = if c.history.is_empty() && !c.applied_on.is_empty() && c.stage == Stage::Applied {
                    c.applied_on.clone()
                } else {
                    ctx.today.clone()
                };
                c.history.push(StageEvent { date, stage: c.stage, by: ctx.user.clone() });
            }
            if c.stage != Stage::Rejected {
                c.reject_reason = RejectReason::Unspecified;
            }
        }
    }

    /// Move a candidate to `stage`, log it, and end open offers when the
    /// candidate leaves the pipeline (rejected or hired).
    pub(crate) fn move_candidate(&mut self, ctx: &Ctx, id: Id, stage: Stage, reason: RejectReason) {
        if let Some(c) = self.get_mut::<Candidate>(id) {
            c.stage = stage;
            if stage == Stage::Rejected {
                c.reject_reason = reason;
            }
        }
        self.log_stage(ctx, id);
        if matches!(stage, Stage::Rejected | Stage::Hired) {
            self.close_open_offers(id);
        }
    }

    /// Withdraw every offer of the candidate that is still in progress.
    pub(crate) fn close_open_offers(&mut self, candidate: Id) {
        let open = |s| matches!(s, OfferStatus::Draft | OfferStatus::PendingApproval | OfferStatus::Approved | OfferStatus::Sent);
        self.offers.update_where(|o| o.candidate_id == Some(candidate) && open(o.status), |o| o.status = OfferStatus::Withdrawn);
    }

    /// Bookkeeping after a recruiting record was saved from a form.
    pub(crate) fn after_save_hiring(&mut self, ctx: &Ctx, kind: EntityKind, id: Id, is_new: bool) {
        match kind {
            EntityKind::Candidate => {
                // The history still ends with the stage before this save.
                let newly_rejected = self
                    .get::<Candidate>(id)
                    .map(|c| c.stage == Stage::Rejected && c.history.last().map(|h| h.stage) != Some(Stage::Rejected))
                    .unwrap_or(false);
                self.log_stage(ctx, id);
                if newly_rejected {
                    self.close_open_offers(id);
                }
            }
            EntityKind::Job => {
                if let Some(j) = self.get_mut::<Job>(id) {
                    if j.status == JobStatus::Published && j.published_on.is_empty() {
                        j.published_on = ctx.today.clone();
                    }
                    if j.created.is_empty() {
                        j.created = ctx.today.clone();
                    }
                }
            }
            EntityKind::Offer => {
                if let Some(o) = self.get_mut::<Offer>(id) {
                    o.prepared_by = ctx.user.clone();
                }
                if !is_new {
                    return;
                }
                let cid = self.get::<Offer>(id).and_then(|o| o.candidate_id);
                if let Some(cid) = cid {
                    let moved = match self.get_mut::<Candidate>(cid) {
                        Some(c) if c.employee_id.is_none() && rank(c.stage).map(|r| r < 3).unwrap_or(false) => {
                            c.stage = Stage::Offer;
                            true
                        }
                        _ => false,
                    };
                    if moved {
                        self.log_stage(ctx, cid);
                    }
                }
            }
            _ => {}
        }
    }

    // ───────────────────────── applications ─────────────────────────

    /// Score screening answers against the job's questions.
    pub fn screen_answers(&self, job: &Job, answers: &[QuestionAnswer]) -> Result<(Vec<QuestionAnswer>, bool), String> {
        let mut out = Vec::new();
        let mut ok = true;
        for q in &job.questions {
            let a = answers.iter().find(|a| a.question == q.question).map(|a| a.answer.trim().to_string()).unwrap_or_default();
            if q.required && a.is_empty() {
                return Err(format!("Please answer: {}", q.question));
            }
            let passed = q.passes(&a);
            ok &= passed;
            out.push(QuestionAnswer { question: q.question.clone(), answer: a, passed });
        }
        Ok((out, ok))
    }

    // ───────────────────────── rejection ─────────────────────────

    pub(crate) fn reject_candidate(&mut self, ctx: &Ctx, id: Id, reason: &str) -> Result<Outcome, String> {
        let r = RejectReason::parse(reason).unwrap_or_default();
        let c = self.get::<Candidate>(id).ok_or("Candidate not found")?;
        if c.employee_id.is_some() {
            return Err(format!("{} has already been hired", c.full_name()));
        }
        // Open offers end with the candidate.
        self.move_candidate(ctx, id, Stage::Rejected, r);
        Ok(Outcome::new(format!("Candidate #{id} disqualified · {}", humanize(r.as_str())), Some(EntityKind::Candidate), Some(id)))
    }

    // ───────────────────────── offers ─────────────────────────

    fn offer_mut(&mut self, id: Id) -> Result<&mut Offer, String> {
        self.get_mut::<Offer>(id).ok_or_else(|| "Offer not found".to_string())
    }

    pub(crate) fn submit_offer(&mut self, id: Id) -> Result<Outcome, String> {
        let again = self.settings.require_reapproval_on_change;
        let o = self.offer_mut(id)?;
        if o.status != OfferStatus::Draft {
            return Err("Only draft offers can be submitted for approval".into());
        }
        if again {
            o.approved_by.clear();
        }
        // Approved before it was changed, and the company does not ask for a
        // new approval (see `revise_offer`).
        if !o.approved_by.is_empty() {
            o.status = OfferStatus::Approved;
            return Ok(Outcome::new(format!("{} is still approved", o.number), Some(EntityKind::Offer), Some(id)));
        }
        o.status = OfferStatus::PendingApproval;
        Ok(Outcome::new(format!("{} submitted for approval", o.number), Some(EntityKind::Offer), Some(id)))
    }

    pub(crate) fn decide_offer(&mut self, ctx: &Ctx, id: Id, approve: bool) -> Result<Outcome, String> {
        let o = self.offer_mut(id)?;
        if o.status != OfferStatus::PendingApproval {
            return Err("Only offers waiting for approval can be approved or returned".into());
        }
        if approve {
            o.status = OfferStatus::Approved;
            o.approved_by = ctx.user.clone();
            Ok(Outcome::new(format!("{} approved", o.number), Some(EntityKind::Offer), Some(id)))
        } else {
            o.status = OfferStatus::Draft;
            Ok(Outcome::new(format!("{} returned to draft", o.number), Some(EntityKind::Offer), Some(id)))
        }
    }

    /// Back to draft, to change the terms. The approval was for the old ones.
    pub(crate) fn revise_offer(&mut self, id: Id) -> Result<Outcome, String> {
        let again = self.settings.require_reapproval_on_change;
        let o = self.offer_mut(id)?;
        if !matches!(o.status, OfferStatus::Approved | OfferStatus::Sent) {
            return Err("Only approved or sent offers can be changed this way".into());
        }
        o.status = OfferStatus::Draft;
        o.sent_on.clear();
        if again {
            o.approved_by.clear();
        }
        let next = if again { " and needs approval again" } else { "" };
        Ok(Outcome::new(format!("{} can be changed{next}", o.number), Some(EntityKind::Offer), Some(id)))
    }

    pub(crate) fn send_offer(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let needs_approval = self.settings.require_offer_approval;
        let o = self.offer_mut(id)?;
        if o.status != OfferStatus::Approved && (needs_approval || o.status != OfferStatus::Draft) {
            return Err("The offer must be approved before it is sent".into());
        }
        o.status = OfferStatus::Sent;
        o.sent_on = ctx.today.clone();
        if o.expires_on.is_empty() {
            o.expires_on = add_days(&ctx.today, 7);
        }
        let (n, cid) = (o.number.clone(), o.candidate_id);
        if let Some(cid) = cid {
            let body = format!("Offer {n} sent. Print the offer letter from the offer to attach it.");
            self.note(ctx, EntityKind::Candidate, cid, body);
        }
        Ok(Outcome::new(format!("{n} marked as sent"), Some(EntityKind::Offer), Some(id)))
    }

    pub(crate) fn respond_offer(&mut self, ctx: &Ctx, id: Id, accept: bool) -> Result<Outcome, String> {
        let o = self.offer_mut(id)?;
        if o.status != OfferStatus::Sent {
            return Err("Only sent offers can be accepted or declined".into());
        }
        if accept && !o.expires_on.is_empty() && o.expires_on < ctx.today {
            return Err(format!("{} expired on {}. Make a new offer instead", o.number, o.expires_on));
        }
        o.status = if accept { OfferStatus::Accepted } else { OfferStatus::Declined };
        o.responded_on = ctx.today.clone();
        let (n, cid) = (o.number.clone(), o.candidate_id);
        if accept {
            return Ok(Outcome::new(format!("{n} accepted 🎉 Click Hire on the candidate to create the employee"), Some(EntityKind::Offer), Some(id)));
        }
        let in_pipeline = cid.and_then(|c| self.get::<Candidate>(c)).map(|c| c.employee_id.is_none()).unwrap_or(false);
        if let (Some(cid), true) = (cid, in_pipeline) {
            self.move_candidate(ctx, cid, Stage::Rejected, RejectReason::OfferDeclined);
        }
        Ok(Outcome::new(format!("{n} declined"), Some(EntityKind::Offer), Some(id)))
    }

    pub(crate) fn withdraw_offer(&mut self, id: Id) -> Result<Outcome, String> {
        let o = self.offer_mut(id)?;
        if matches!(o.status, OfferStatus::Accepted | OfferStatus::Declined | OfferStatus::Withdrawn) {
            return Err("This offer is already closed".into());
        }
        o.status = OfferStatus::Withdrawn;
        Ok(Outcome::new(format!("{} withdrawn", o.number), Some(EntityKind::Offer), Some(id)))
    }

    /// The offer a candidate would be hired on, or why they cannot be hired
    /// yet (see the approval rules in [`Settings`]).
    pub fn offer_to_hire(&self, candidate: Id) -> Result<Option<&Offer>, String> {
        let s = &self.settings;
        let offers = || self.offers.iter().rev().filter(|o| o.candidate_id == Some(candidate));
        let approved = |o: &&Offer| !s.require_offer_approval || !o.approved_by.is_empty();
        if let Some(o) = offers().find(|o| o.status == OfferStatus::Accepted && approved(o)) {
            return Ok(Some(o));
        }
        if s.require_candidate_acceptance {
            return Err(match s.require_offer_approval {
                true => "Make an offer first: it has to be approved, and accepted by the candidate, before you can hire them",
                false => "Make an offer first: the candidate has to accept it before you can hire them",
            }
            .into());
        }
        if s.require_offer_approval {
            let open = offers().find(|o| matches!(o.status, OfferStatus::Approved | OfferStatus::Sent) && approved(o));
            return open.map(Some).ok_or_else(|| "Make an offer first: it has to be approved before you can hire the candidate".into());
        }
        Ok(None)
    }

    /// The accepted offer of a candidate, if any (latest first).
    pub fn accepted_offer(&self, candidate: Id) -> Option<&Offer> {
        self.offers.iter().rev().find(|o| o.candidate_id == Some(candidate) && o.status == OfferStatus::Accepted)
    }

    // ───────────────────────── onboarding ─────────────────────────

    /// Create the onboarding checklist as tasks for a new employee.
    pub(crate) fn create_onboarding(&mut self, ctx: &Ctx, employee: Id) -> usize {
        let items: Vec<String> =
            self.settings.onboarding_checklist.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        if items.is_empty() {
            return 0;
        }
        let Some(e) = self.get::<Employee>(employee).cloned() else { return 0 };
        let project = match self.projects.iter().find(|p| p.name == "Employee onboarding").map(|p| p.id) {
            Some(p) => p,
            None => self.add(Project {
                name: "Employee onboarding".into(),
                start_date: ctx.today.clone(),
                status: ProjectStatus::Active,
                description: "Checklists for new hires, created automatically when a candidate is hired.".into(),
                ..Default::default()
            }),
        };
        let start = if e.hire_date.is_empty() { ctx.today.clone() } else { e.hire_date.clone() };
        let n = items.len();
        for (i, item) in items.into_iter().enumerate() {
            // Spread the due dates: before the first day, on it and the last item after 30 days.
            let due = if i + 1 == n && n > 2 {
                add_days(&start, 30)
            } else if i < n / 2 {
                add_days(&start, -3)
            } else {
                start.clone()
            };
            self.add(Task {
                project_id: Some(project),
                title: format!("{item} – {}", e.full_name()),
                assignee_id: e.manager_id,
                due_date: due,
                priority: Priority::Medium,
                status: TaskStatus::Todo,
                description: format!("Onboarding for {} ({})", e.full_name(), e.job_title),
                ..Default::default()
            });
        }
        n
    }

    // ───────────────────────── e-mail ─────────────────────────

    /// Add a comment to a record on behalf of the current user.
    pub(crate) fn note(&mut self, ctx: &Ctx, kind: EntityKind, id: Id, body: String) {
        self.add(Comment { record_kind: kind, record_id: id, author: ctx.user.clone(), at: ctx.now.clone(), body, ..Default::default() });
    }

    /// Fill a template's {placeholders} for a candidate: `(subject, body)`.
    pub fn render_template(&self, template: Id, candidate: Id, sender: &str) -> (String, String) {
        let Some(t) = self.get::<EmailTemplate>(template) else { return (String::new(), String::new()) };
        self.render_text(&t.subject, &t.body, candidate, sender)
    }

    pub fn render_text(&self, subject: &str, body: &str, candidate: Id, sender: &str) -> (String, String) {
        let c = self.get::<Candidate>(candidate).cloned().unwrap_or_default();
        let job = c.job_id.and_then(|j| self.get::<Job>(j));
        let next = self
            .interviews
            .iter()
            .filter(|i| i.candidate_id == Some(candidate) && i.status == InterviewStatus::Scheduled)
            .min_by(|a, b| (a.date.as_str(), a.time.as_str()).cmp(&(b.date.as_str(), b.time.as_str())));
        let offer = self.offers.iter().rev().find(|o| o.candidate_id == Some(candidate) && o.status != OfferStatus::Withdrawn);
        let sender_name = self.user_by_name(sender).map(|u| u.full_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| sender.to_string());
        let cur = self.settings.currency.clone();
        let fill = |s: &str| {
            s.replace("{first_name}", &c.first_name)
                .replace("{last_name}", &c.last_name)
                .replace("{full_name}", &c.full_name())
                .replace("{job_title}", job.map(|j| j.title.as_str()).unwrap_or("the position"))
                .replace("{company}", &self.settings.company_name)
                .replace("{interview_date}", next.map(|i| i.date.as_str()).unwrap_or("(date to be confirmed)"))
                .replace("{interview_time}", next.map(|i| i.time.as_str()).unwrap_or(""))
                .replace("{interview_type}", &next.map(|i| humanize(i.kind.as_str()).to_lowercase()).unwrap_or_default())
                .replace("{salary}", &offer.map(|o| format!("{cur} {:.2}", o.salary)).unwrap_or_default())
                .replace("{start_date}", offer.map(|o| o.start_date.as_str()).unwrap_or(""))
                .replace("{sender}", &sender_name)
        };
        (fill(subject), fill(body))
    }

    pub(crate) fn email_candidate(&mut self, ctx: &Ctx, id: Id, subject: &str, body: &str) -> Result<Outcome, String> {
        let c = self.get::<Candidate>(id).ok_or("Candidate not found")?;
        if c.anonymized {
            return Err("This candidate has been anonymized".into());
        }
        if subject.trim().is_empty() {
            return Err("Write a subject first".into());
        }
        self.note(ctx, EntityKind::Candidate, id, format!("✉ {}\n\n{}", subject.trim(), body.trim()));
        Ok(Outcome::new(format!("E-mail to candidate #{id} logged"), Some(EntityKind::Candidate), Some(id)))
    }

    // ───────────────────────── privacy ─────────────────────────

    pub(crate) fn anonymize_candidate(&mut self, id: Id) -> Result<Outcome, String> {
        let before = self.get_value(EntityKind::Candidate, id).unwrap_or_default();
        let full_name: Vec<String> = self.get::<Candidate>(id).map(|c| c.full_name()).into_iter().collect();
        let comments: Vec<Id> = self.comments.iter().filter(|m| m.record_kind == EntityKind::Candidate && m.record_id == id).map(|m| m.id).collect();
        let c = self.get_mut::<Candidate>(id).ok_or("Candidate not found")?;
        if c.employee_id.is_some() {
            return Err("Hired candidates are kept with their employee record".into());
        }
        if c.anonymized {
            return Err("This candidate is already anonymized".into());
        }
        c.first_name = "Anonymized".into();
        c.last_name = format!("candidate #{id}");
        c.email = format!("anonymized-{id}@example.invalid");
        for f in [&mut c.phone, &mut c.linkedin, &mut c.resume_url, &mut c.current_company, &mut c.notes, &mut c.cover_letter, &mut c.tags] {
            f.clear();
        }
        c.answers.clear();
        // Fields of your own may hold personal data too.
        c.custom.clear();
        c.expected_salary = 0.0;
        c.notice_period.clear();
        c.available_from.clear();
        c.anonymized = true;
        self.close_open_offers(id);
        // Terms may name personal arrangements; the amounts stay for the reports.
        self.offers.update_where(|o| o.candidate_id == Some(id), |o| o.terms.clear());
        self.interviews.update_where(|i| i.candidate_id == Some(id), |i| i.feedback.clear());
        self.comments.retain(|m| !(m.record_kind == EntityKind::Candidate && m.record_id == id));
        // The CV, certificates and other documents go (their contents with them).
        self.attachments.retain(|a| !(a.record_kind == EntityKind::Candidate && a.record_id == id));
        // The audit log keeps who changed what and when, without the values.
        use crate::automation::AuditScrub;
        let after = self.get_value(EntityKind::Candidate, id).unwrap_or_default();
        self.scrub_audit(AuditScrub::of_change(EntityKind::Candidate, id, &before, &after, &full_name));
        let offers: Vec<Id> = self.offers.iter().filter(|o| o.candidate_id == Some(id)).map(|o| o.id).collect();
        let interviews: Vec<Id> = self.interviews.iter().filter(|i| i.candidate_id == Some(id)).map(|i| i.id).collect();
        for o in offers {
            self.scrub_audit(AuditScrub::fields(EntityKind::Offer, o, ["terms"]));
        }
        for i in interviews {
            self.scrub_audit(AuditScrub::fields(EntityKind::Interview, i, ["feedback"]));
        }
        for m in comments {
            self.scrub_audit(AuditScrub::fields(EntityKind::Comment, m, ["body"]));
        }
        Ok(Outcome::new(format!("Candidate #{id} anonymized"), Some(EntityKind::Candidate), Some(id)))
    }

    /// Candidates that the retention rule would anonymize today.
    pub fn candidates_to_purge(&self, today: &str, months: u32) -> Vec<Id> {
        if months == 0 {
            return Vec::new();
        }
        let cutoff = add_months(today, -(months.min(MAX_RETENTION_MONTHS) as i32));
        self.candidates
            .iter()
            .filter(|c| !c.anonymized && c.employee_id.is_none() && c.stage == Stage::Rejected)
            .filter(|c| {
                let last = c.history.last().map(|h| h.date.as_str()).unwrap_or(c.applied_on.as_str());
                !last.is_empty() && last < cutoff.as_str()
            })
            .map(|c| c.id)
            .collect()
    }

    pub(crate) fn purge_candidates(&mut self, ctx: &Ctx, months: u32) -> Result<Outcome, String> {
        let months = if months == 0 { self.settings.candidate_retention_months } else { months };
        if months == 0 {
            return Err("Set a retention period in Company settings first".into());
        }
        if months > MAX_RETENTION_MONTHS {
            return Err(format!("Rejected candidates can be kept for at most {MAX_RETENTION_MONTHS} months"));
        }
        let ids = self.candidates_to_purge(&ctx.today, months);
        if ids.is_empty() {
            return Err(format!("No rejected candidates older than {months} months"));
        }
        for id in &ids {
            self.anonymize_candidate(*id)?;
        }
        Ok(Outcome::new(format!("{} rejected candidates older than {months} months anonymized", ids.len()), None, None))
    }

    // ───────────────────────── scorecards ─────────────────────────

    pub fn scorecard(&self, candidate: Id) -> Scorecard {
        let ivs: Vec<&Interview> =
            self.interviews.iter().filter(|i| i.candidate_id == Some(candidate) && i.status == InterviewStatus::Completed).collect();
        let scored: Vec<f64> = ivs.iter().filter(|i| i.score > 0).map(|i| i.score as f64).collect();
        let mut criteria: Vec<(String, f64, usize)> = Vec::new();
        for r in ivs.iter().flat_map(|i| i.ratings.iter()).filter(|r| r.score > 0 && !r.criterion.trim().is_empty()) {
            match criteria.iter_mut().find(|c| c.0 == r.criterion) {
                Some(c) => {
                    c.1 += r.score as f64;
                    c.2 += 1;
                }
                None => criteria.push((r.criterion.clone(), r.score as f64, 1)),
            }
        }
        let recommendations = [Recommendation::StrongYes, Recommendation::Yes, Recommendation::No, Recommendation::StrongNo]
            .iter()
            .map(|r| (humanize(r.as_str()), ivs.iter().filter(|i| i.recommendation == *r).count()))
            .filter(|x| x.1 > 0)
            .collect();
        Scorecard {
            interviews: ivs.len(),
            avg_score: if scored.is_empty() { 0.0 } else { round2(scored.iter().sum::<f64>() / scored.len() as f64) },
            criteria: criteria.into_iter().map(|(c, s, n)| (c, round2(s / n as f64))).collect(),
            recommendations,
        }
    }

    /// Scorecard criteria for a new interview of a candidate (from the job).
    pub fn scorecard_template(&self, candidate: Id) -> Vec<CriterionScore> {
        let job = self.get::<Candidate>(candidate).and_then(|c| c.job_id).and_then(|j| self.get::<Job>(j));
        job.map(|j| {
            j.scorecard
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(|l| CriterionScore { criterion: l.to_string(), score: 0 })
                .collect()
        })
        .unwrap_or_default()
    }

    // ───────────────────────── reports ─────────────────────────

    /// Recruiting KPIs for candidates who applied between `from` and `to`.
    pub fn recruiting_report(&self, from: &str, to: &str, today: &str) -> RecruitingReport {
        let inside = |d: &str| (from.is_empty() || d >= from) && (to.is_empty() || d <= to);
        let cands: Vec<&Candidate> = self.candidates.iter().filter(|c| inside(&c.applied_on)).collect();
        let n = cands.len();
        let best = |c: &Candidate| -> Option<usize> {
            c.history.iter().filter_map(|h| rank(h.stage)).chain(rank(c.stage)).max()
        };
        // funnel and time in stage
        let mut stage_days: Vec<(f64, usize)> = vec![(0.0, 0); 5];
        for c in &cands {
            for w in c.history.windows(2) {
                if let Some(r) = rank(w[0].stage) {
                    stage_days[r].0 += days_between(&w[0].date, &w[1].date).max(0) as f64;
                    stage_days[r].1 += 1;
                }
            }
        }
        let funnel = ORDER
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let reached = cands.iter().filter(|c| best(c).map(|b| b >= i).unwrap_or(i == 0)).count();
                FunnelRow {
                    stage: s.to_string(),
                    reached,
                    pct: if n > 0 { round2(reached as f64 * 100.0 / n as f64) } else { 0.0 },
                    avg_days: if stage_days[i].1 > 0 { round2(stage_days[i].0 / stage_days[i].1 as f64) } else { 0.0 },
                }
            })
            .collect();
        // sources
        let sources = CandidateSource::ALL
            .iter()
            .map(|s| {
                let of: Vec<&&Candidate> = cands.iter().filter(|c| c.source.as_str() == *s).collect();
                let hired = of.iter().filter(|c| c.stage == Stage::Hired).count();
                SourceRow {
                    source: humanize(s),
                    applicants: of.len(),
                    interviewed: of.iter().filter(|c| best(c).map(|b| b >= 2).unwrap_or(false)).count(),
                    hired,
                    conversion: if of.is_empty() { 0.0 } else { round2(hired as f64 * 100.0 / of.len() as f64) },
                }
            })
            .filter(|r| r.applicants > 0)
            .collect();
        // time to hire
        let hire_days: Vec<f64> = cands
            .iter()
            .filter(|c| c.stage == Stage::Hired)
            .filter_map(|c| c.history.iter().find(|h| h.stage == Stage::Hired).map(|h| days_between(&c.applied_on, &h.date).max(0) as f64))
            .collect();
        // offers
        let offers: Vec<&Offer> = self
            .offers
            .iter()
            .filter(|o| !o.sent_on.is_empty() && inside(&o.sent_on))
            .collect();
        let accepted = offers.iter().filter(|o| o.status == OfferStatus::Accepted).count();
        // reasons
        let reasons = RejectReason::ALL
            .iter()
            .map(|r| (humanize(r), cands.iter().filter(|c| c.stage == Stage::Rejected && c.reject_reason.as_str() == *r).count()))
            .filter(|x| x.1 > 0)
            .collect();
        // jobs
        let jobs = self
            .jobs
            .iter()
            .filter(|j| j.status != JobStatus::Draft)
            .map(|j| {
                let of: Vec<&Candidate> = self.candidates.iter().filter(|c| c.job_id == Some(j.id)).collect();
                let since = if j.published_on.is_empty() { &j.created } else { &j.published_on };
                JobRow {
                    job_id: j.id,
                    title: j.title.clone(),
                    status: j.status.to_string(),
                    days_open: if since.is_empty() || j.status == JobStatus::Closed { 0 } else { days_between(since, today).max(0) },
                    applicants: of.len(),
                    active: of.iter().filter(|c| !matches!(c.stage, Stage::Hired | Stage::Rejected)).count(),
                    offers: self.offers.iter().filter(|o| o.job_id == Some(j.id) && o.status != OfferStatus::Withdrawn).count(),
                    hired: of.iter().filter(|c| c.stage == Stage::Hired).count(),
                    openings: j.openings,
                }
            })
            .collect();
        RecruitingReport {
            applicants: n,
            hired: cands.iter().filter(|c| c.stage == Stage::Hired).count(),
            rejected: cands.iter().filter(|c| c.stage == Stage::Rejected).count(),
            avg_days_to_hire: if hire_days.is_empty() { 0.0 } else { round2(hire_days.iter().sum::<f64>() / hire_days.len() as f64) },
            offers_sent: offers.len(),
            offers_accepted: accepted,
            offer_acceptance: if offers.is_empty() { 0.0 } else { round2(accepted as f64 * 100.0 / offers.len() as f64) },
            open_jobs: self.jobs.iter().filter(|j| j.status == JobStatus::Published).count(),
            funnel,
            sources,
            jobs,
            reasons,
        }
    }
}

// ───────────────────────── hire & apply ─────────────────────────

impl Database {
    pub(crate) fn hire_candidate(&mut self, ctx: &Ctx, id: Id) -> Result<Outcome, String> {
        let c = self.get::<Candidate>(id).cloned().ok_or("Candidate not found")?;
        if c.employee_id.is_some() {
            return Err(format!("{} has already been hired", c.full_name()));
        }
        if c.anonymized {
            return Err("This candidate has been anonymized".into());
        }
        if c.stage == Stage::Rejected {
            return Err(format!("{} was disqualified. Move them back into the pipeline first", c.full_name()));
        }
        let offer = self.offer_to_hire(id)?.cloned();
        let job = offer.as_ref().and_then(|o| o.job_id).or(c.job_id).and_then(|j| self.get::<Job>(j)).cloned();
        let emp = Employee {
            first_name: c.first_name.clone(),
            last_name: c.last_name.clone(),
            email: c.email.clone(),
            phone: c.phone.clone(),
            job_title: job.as_ref().map(|j| j.title.clone()).unwrap_or_else(|| "New hire".into()),
            department_id: job.as_ref().and_then(|j| j.department_id),
            manager_id: job.as_ref().and_then(|j| j.hiring_manager_id),
            employment_type: offer
                .as_ref()
                .map(|o| o.employment_type)
                .or(job.as_ref().map(|j| j.employment_type))
                .unwrap_or_default(),
            status: EmployeeStatus::Active,
            hire_date: offer
                .as_ref()
                .map(|o| o.start_date.clone())
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| add_days(&ctx.today, 14)),
            salary: if let Some(o) = offer.as_ref() {
                o.salary
            } else if c.expected_salary > 0.0 {
                c.expected_salary
            } else {
                job.as_ref().map(|j| j.salary_min).unwrap_or(0.0)
            },
            // 0 takes the usual allowance (see the employee's check).
            annual_leave_days: offer.as_ref().map(|o| o.vacation_days).unwrap_or(0.0),
            notes: format!("Hired through recruiting (candidate #{id})"),
            ..Default::default()
        };
        let eid = self.insert(emp)?;
        // The signing bonus is paid once, with the first salary.
        if let Some(o) = offer.as_ref().filter(|o| o.bonus > 0.0) {
            let start = self.get::<Employee>(eid).map(|e| e.hire_date.clone()).unwrap_or_else(|| ctx.today.clone());
            self.insert(PayItem {
                employee_id: Some(eid),
                name: "Signing bonus".into(),
                kind: PayItemKind::Pay,
                amount: o.bonus,
                monthly: false,
                start_date: start,
                ..Default::default()
            })?;
        }
        if let Some(cm) = self.get_mut::<Candidate>(id) {
            cm.employee_id = Some(eid);
        }
        self.move_candidate(ctx, id, Stage::Hired, RejectReason::Unspecified);
        let tasks = self.create_onboarding(ctx, eid);
        // The application documents go into the personnel file too (the
        // contents are stored once, by fingerprint).
        let documents: Vec<Attachment> =
            self.attachments.iter().filter(|a| a.record_kind == EntityKind::Candidate && a.record_id == id).cloned().collect();
        for a in documents {
            self.add(Attachment { id: 0, record_kind: EntityKind::Employee, record_id: eid, ..a });
        }
        let mut filled = None;
        if let Some(j) = job.as_ref().and_then(|j| self.get_mut::<Job>(j.id)) {
            j.openings = j.openings.saturating_sub(1);
            if j.openings == 0 {
                j.status = JobStatus::Closed;
                filled = Some(j.id);
            }
        }
        // The last opening is filled: the others still waiting hear so.
        let closed = filled.map(|j| self.reject_remaining(ctx, j)).unwrap_or(0);
        let no = self.get::<Employee>(eid).map(|e| e.employee_no.clone()).unwrap_or_default();
        let mut message = if tasks > 0 {
            format!("Candidate #{id} hired 🎉 Employee record {no} and {tasks} onboarding tasks created")
        } else {
            format!("Candidate #{id} hired 🎉 Employee record {no} created")
        };
        if closed > 0 {
            let who = if closed == 1 { "1 other candidate".to_string() } else { format!("{closed} other candidates") };
            message.push_str(&format!(". The job is filled: {who} moved to Rejected (Position filled)"));
        }
        Ok(Outcome::new(message, Some(EntityKind::Employee), Some(eid)))
    }

    /// Candidates of a job who are still in the pipeline. Those with an
    /// accepted offer are not counted: somebody has to talk to them.
    pub fn open_candidates(&self, job: Id) -> Vec<Id> {
        self.candidates
            .iter()
            .filter(|c| c.job_id == Some(job) && c.employee_id.is_none() && !c.anonymized)
            .filter(|c| !matches!(c.stage, Stage::Hired | Stage::Rejected))
            .filter(|c| self.accepted_offer(c.id).is_none())
            .map(|c| c.id)
            .collect()
    }

    /// Move the candidates still waiting for a filled job to Rejected with
    /// the reason *Position filled* (their open offers are withdrawn).
    pub(crate) fn reject_remaining(&mut self, ctx: &Ctx, job: Id) -> usize {
        let ids = self.open_candidates(job);
        for c in &ids {
            self.move_candidate(ctx, *c, Stage::Rejected, RejectReason::PositionFilled);
        }
        ids.len()
    }

    /// May `user` record feedback on an interview? Recruiting, and the
    /// interviewer (the employee linked to the user).
    pub fn may_give_feedback(&self, user: &User, interview: Id) -> bool {
        if user.role.can(Module::Recruiting) {
            return true;
        }
        let Some(i) = self.get::<Interview>(interview) else { return false };
        i.interviewer_id.is_some() && i.interviewer_id == user.employee_id
    }

    /// The interviewer's feedback: completes the interview with the
    /// scorecard, a recommendation and notes. Who may is checked before.
    pub(crate) fn record_feedback(
        &mut self,
        ctx: &Ctx,
        id: Id,
        ratings: Vec<CriterionScore>,
        recommendation: Recommendation,
        feedback: String,
        score: u32,
    ) -> Result<Outcome, String> {
        let mut i = self.get::<Interview>(id).cloned().ok_or("Interview not found")?;
        if i.status == InterviewStatus::Cancelled {
            return Err("This interview was cancelled".into());
        }
        let c = i.candidate_id.and_then(|c| self.get::<Candidate>(c)).ok_or("Candidate not found")?;
        if c.anonymized {
            return Err("This candidate has been anonymized".into());
        }
        if recommendation == Recommendation::Pending {
            return Err("Choose a recommendation: Strong yes, Yes, No or Strong no".into());
        }
        if ratings.iter().any(|r| r.score > 5) || score > 5 {
            return Err("Scores go from 1 to 5".into());
        }
        // The criteria stay those of the interview; the interviewer only scores them.
        for r in i.ratings.iter_mut() {
            r.score = ratings.iter().find(|x| x.criterion == r.criterion).map(|x| x.score).unwrap_or(r.score);
        }
        if i.ratings.is_empty() {
            i.ratings = ratings.into_iter().filter(|r| !r.criterion.trim().is_empty()).collect();
        }
        i.recommendation = recommendation;
        i.feedback = feedback.trim().to_string();
        i.score = score;
        i.status = InterviewStatus::Completed;
        crate::records::Hooks::check(&mut i, self)?;
        i.feedback_by = ctx.user.clone();
        i.feedback_on = ctx.today.clone();
        let when = i.date.clone();
        if let Some(x) = self.get_mut::<Interview>(id) {
            *x = i;
        }
        Ok(Outcome::new(format!("Feedback on the interview of {when} recorded"), Some(EntityKind::Interview), Some(id)))
    }

    pub(crate) fn apply_for_job(&mut self, ctx: &Ctx, a: Application) -> Result<Outcome, String> {
        let Application {
            job_id,
            first_name,
            last_name,
            email,
            phone,
            linkedin,
            notes,
            cover_letter,
            answers,
            documents,
            expected_salary,
            notice_period,
            available_from,
        } = a;
        let job = self.get::<Job>(job_id).cloned().ok_or("Position not found")?;
        if job.status != JobStatus::Published {
            return Err("This position is no longer open".into());
        }
        if !job.accepts_applications(&ctx.today) {
            return Err(format!("Applications for this position closed on {}", job.closes_on));
        }
        if !expected_salary.is_finite() || expected_salary < 0.0 {
            return Err("Please enter your expected salary as a positive amount, or leave it empty".into());
        }
        let available_from = match available_from.trim() {
            "" => String::new(),
            d => canonical_date(d).ok_or("Please enter the earliest start date as a date")?,
        };
        let (answers, passed) = self.screen_answers(&job, &answers)?;
        if self
            .candidates
            .iter()
            .any(|c| c.job_id == Some(job_id) && c.email.eq_ignore_ascii_case(email.trim()))
        {
            return Err("You have already applied for this position".into());
        }
        crate::files::check_application_files(&documents, !job.resume_optional)?;
        let first = first_name.trim().to_string();
        let id = self.insert(Candidate {
            first_name: first.clone(),
            last_name: last_name.trim().to_string(),
            email: email.trim().to_string(),
            phone,
            linkedin,
            notes,
            job_id: Some(job_id),
            stage: Stage::Applied,
            source: CandidateSource::CareersPage,
            applied_on: ctx.today.clone(),
            cover_letter: cover_letter.trim().to_string(),
            answers,
            consent_on: ctx.today.clone(),
            expected_salary: round2(expected_salary),
            notice_period: notice_period.trim().to_string(),
            available_from,
            ..Default::default()
        })?;
        self.log_stage(ctx, id);
        for file in documents {
            self.attach(ctx, EntityKind::Candidate, id, file)?;
        }
        if !passed {
            // Knockout question failed: disqualify quietly, the applicant sees the usual thanks.
            self.move_candidate(ctx, id, Stage::Rejected, RejectReason::NotQualified);
        }
        Ok(Outcome::new(
            format!("Thank you! Your application for {} has been received.", job.title),
            Some(EntityKind::Candidate),
            Some(id),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Command, Envelope};
    use serde_json::json;

    const NOW: &str = "2026-12-13T10:00:00";
    const TODAY: &str = "2026-12-13";

    fn env(cmd: Command) -> Envelope {
        Envelope { user: "admin".into(), now: NOW.into(), cmd }
    }

    fn published_job(db: &Database) -> Job {
        db.jobs.iter().find(|j| j.status == JobStatus::Published && !j.questions.is_empty()).cloned().expect("demo job with questions")
    }

    fn apply(job: Id, email: &str, answers: Vec<(&str, &str)>) -> Command {
        Command::Apply {
            job_id: job,
            first_name: "Test".into(),
            last_name: "Applicant".into(),
            email: email.into(),
            phone: String::new(),
            linkedin: String::new(),
            notes: String::new(),
            cover_letter: "Hello".into(),
            answers: answers.into_iter().map(|(q, a)| QuestionAnswer { question: q.into(), answer: a.into(), passed: false }).collect(),
            consent: true,
            documents: vec![cv(email)],
            expected_salary: 0.0,
            notice_period: String::new(),
            available_from: String::new(),
        }
    }

    /// A CV as the backend describes it after receiving it.
    fn cv(email: &str) -> NewFile {
        let contents = format!("%PDF-1.4 CV of {email}");
        NewFile {
            name: "cv.pdf".into(),
            category: DocCategory::Resume,
            mime: "application/pdf".into(),
            size: contents.len() as u64,
            sha256: crate::files::sha256_hex(contents.as_bytes()),
        }
    }

    #[test]
    fn knockout_questions_disqualify() {
        let mut db = Database::demo(TODAY);
        let job = published_job(&db);
        let good: Vec<(String, String)> = job
            .questions
            .iter()
            .map(|q| {
                let a = match q.kind {
                    QuestionKind::YesNo => if q.must_be.is_empty() { "Yes".to_string() } else { q.must_be.clone() },
                    QuestionKind::Number => "99".to_string(),
                    QuestionKind::Text => "Because".to_string(),
                };
                (q.question.clone(), a)
            })
            .collect();
        let refs: Vec<(&str, &str)> = good.iter().map(|(q, a)| (q.as_str(), a.as_str())).collect();
        let out = db.execute(env(apply(job.id, "good@example.com", refs))).unwrap();
        let c = db.get::<Candidate>(out.id.unwrap()).unwrap();
        assert_eq!(c.stage, Stage::Applied);
        assert!(c.answers.iter().all(|a| a.passed));
        assert_eq!(c.consent_on, TODAY);
        assert_eq!(c.history.len(), 1);

        // fail the first knockout question
        let ko = job.questions.iter().find(|q| !q.must_be.is_empty()).unwrap();
        let bad = match ko.kind {
            QuestionKind::YesNo => if ko.must_be.eq_ignore_ascii_case("yes") { "No" } else { "Yes" },
            _ => "0",
        };
        let mut answers: Vec<(&str, &str)> = good.iter().map(|(q, a)| (q.as_str(), a.as_str())).collect();
        for a in answers.iter_mut() {
            if a.0 == ko.question {
                a.1 = bad;
            }
        }
        let out = db.execute(env(apply(job.id, "bad@example.com", answers))).unwrap();
        let c = db.get::<Candidate>(out.id.unwrap()).unwrap();
        assert_eq!(c.stage, Stage::Rejected);
        assert_eq!(c.reject_reason, RejectReason::NotQualified);
        // the applicant still sees a friendly message
        assert!(out.message.contains("received"));

        // consent is required
        let mut cmd = apply(job.id, "noconsent@example.com", vec![]);
        if let Command::Apply { consent, .. } = &mut cmd {
            *consent = false;
        }
        assert!(db.execute(env(cmd)).is_err());
    }

    #[test]
    fn offer_flow_and_hire_with_onboarding() {
        let mut db = Database::demo(TODAY);
        db.settings.allow_self_approval = true;
        let cand = db
            .candidates
            .iter()
            .find(|c| matches!(c.stage, Stage::Interview | Stage::Screening) && c.employee_id.is_none())
            .unwrap()
            .clone();
        let id = db
            .execute(env(Command::Save {
                kind: EntityKind::Offer,
                record: json!({"candidate_id": cand.id, "salary": 61000.0, "start_date": "2027-01-15"}),
            }))
            .unwrap()
            .id
            .unwrap();
        assert_eq!(db.get::<Candidate>(cand.id).unwrap().stage, Stage::Offer);
        assert_eq!(db.get::<Offer>(id).unwrap().job_id, cand.job_id);
        assert!(db.execute(env(Command::SendOffer { id })).is_err(), "needs approval first");
        db.execute(env(Command::SubmitOffer { id })).unwrap();
        assert!(db.pending_approvals() > 0);
        db.execute(env(Command::DecideOffer { id, approve: true })).unwrap();
        db.execute(env(Command::SendOffer { id })).unwrap();
        db.execute(env(Command::RespondOffer { id, accept: true })).unwrap();
        let tasks_before = db.tasks.len();
        let out = db.execute(env(Command::HireCandidate { id: cand.id })).unwrap();
        let emp = db.get::<Employee>(out.id.unwrap()).unwrap();
        assert_eq!(emp.salary, 61000.0);
        assert_eq!(emp.hire_date, "2027-01-15");
        let checklist = db.settings.onboarding_checklist.lines().filter(|l| !l.trim().is_empty()).count();
        assert_eq!(db.tasks.len(), tasks_before + checklist);
        let c = db.get::<Candidate>(cand.id).unwrap();
        assert_eq!(c.history.last().unwrap().stage, Stage::Hired);
    }

    #[test]
    fn declined_offer_rejects_candidate() {
        let mut db = Database::demo(TODAY);
        db.settings.allow_self_approval = true;
        let cand = db.candidates.iter().find(|c| c.stage == Stage::Screening).unwrap().clone();
        let id = db
            .execute(env(Command::Save { kind: EntityKind::Offer, record: json!({"candidate_id": cand.id, "salary": 50000.0}) }))
            .unwrap()
            .id
            .unwrap();
        db.execute(env(Command::SubmitOffer { id })).unwrap();
        db.execute(env(Command::DecideOffer { id, approve: true })).unwrap();
        db.execute(env(Command::SendOffer { id })).unwrap();
        db.execute(env(Command::RespondOffer { id, accept: false })).unwrap();
        let c = db.get::<Candidate>(cand.id).unwrap();
        assert_eq!(c.stage, Stage::Rejected);
        assert_eq!(c.reject_reason, RejectReason::OfferDeclined);
    }

    #[test]
    fn reject_with_reason_and_privacy() {
        let mut db = Database::demo(TODAY);
        let cand = db.candidates.iter().find(|c| c.stage == Stage::Applied).unwrap().clone();
        db.execute(env(Command::RejectCandidate { id: cand.id, reason: "SalaryExpectations".into() })).unwrap();
        let c = db.get::<Candidate>(cand.id).unwrap();
        assert_eq!(c.stage, Stage::Rejected);
        assert_eq!(c.reject_reason, RejectReason::SalaryExpectations);
        db.execute(env(Command::EmailCandidate { id: cand.id, subject: "Thanks".into(), body: "Hi".into() })).unwrap();
        assert!(db.comments_for(EntityKind::Candidate, cand.id).iter().any(|m| m.body.starts_with("✉ Thanks")));
        db.execute(env(Command::AnonymizeCandidate { id: cand.id })).unwrap();
        let c = db.get::<Candidate>(cand.id).unwrap();
        assert!(c.anonymized && c.phone.is_empty() && !c.email.contains(&cand.email));
        assert!(db.comments_for(EntityKind::Candidate, cand.id).is_empty());
        assert!(db.execute(env(Command::EmailCandidate { id: cand.id, subject: "x".into(), body: String::new() })).is_err());
    }

    #[test]
    fn purge_old_rejected_candidates() {
        let mut db = Database::demo(TODAY);
        let due = db.candidates_to_purge(TODAY, 1);
        if due.is_empty() {
            assert!(db.execute(env(Command::PurgeCandidates { months: 1 })).is_err());
        } else {
            db.execute(env(Command::PurgeCandidates { months: 1 })).unwrap();
            assert!(due.iter().all(|id| db.get::<Candidate>(*id).unwrap().anonymized));
        }
    }

    #[test]
    fn templates_fill_placeholders() {
        let db = Database::demo(TODAY);
        let t = db.email_templates.iter().find(|t| t.body.contains("{first_name}")).unwrap();
        let c = db.candidates.iter().find(|c| c.job_id.is_some()).unwrap();
        let (subject, body) = db.render_template(t.id, c.id, "admin");
        assert!(body.contains(&c.first_name));
        assert!(!body.contains("{first_name}") && !subject.contains("{company}"));
    }

    #[test]
    fn report_is_consistent() {
        let db = Database::demo(TODAY);
        let r = db.recruiting_report("", "", TODAY);
        assert_eq!(r.applicants, db.candidates.len());
        assert_eq!(r.funnel[0].reached, r.applicants);
        assert!(r.funnel.windows(2).all(|w| w[0].reached >= w[1].reached));
        assert_eq!(r.sources.iter().map(|s| s.applicants).sum::<usize>(), r.applicants);
        assert!(r.hired > 0 && r.avg_days_to_hire > 0.0);
        let sc = db.candidates.iter().map(|c| db.scorecard(c.id)).find(|s| s.interviews > 0).unwrap();
        assert!(sc.avg_score > 0.0);
    }
}
