//! The daily jobs of a company server (Company settings → Daily jobs): each
//! switched on there, all at one time of day (`run_time`, the server's time
//! zone). A job runs once a day; when the server was not running at that
//! time it runs as soon as it starts later the same day. The changes are made
//! by the user `system` (shown so in the audit log). Every run is noted in
//! the table `job_runs`; the Server console shows the last one of each job
//! and can start a job by hand.

use std::time::Duration;

use chrono::{Local, NaiveTime, TimeDelta, Timelike};
use jerp_core::{parse_clock, DailyJob};

use crate::side::NewMail;
use crate::{commands, App};

/// Who makes the changes of the daily jobs (in the audit log).
pub const SYSTEM_USER: &str = "system";

/// When the jobs run next, as local time (`YYYY-MM-DDTHH:MM:SS`).
pub fn next_run(run_time: &str) -> Option<String> {
    let (h, m) = parse_clock(run_time)?;
    let at = NaiveTime::from_hms_opt(h, m, 0)?;
    let now = Local::now().naive_local();
    let today = now.date().and_time(at);
    let next = if today > now { today } else { today + TimeDelta::days(1) };
    Some(next.format("%Y-%m-%dT%H:%M:%S").to_string())
}

/// Looks every minute whether a job is due.
pub async fn task(app: App) {
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let (jobs, broken) = {
            let data = app.data.read().await;
            (data.db.settings.jobs.clone(), data.broken.is_some())
        };
        if broken {
            continue;
        }
        let Some((h, m)) = parse_clock(&jobs.run_time) else { continue };
        let now = Local::now();
        if (now.hour(), now.minute()) < (h, m) {
            continue;
        }
        let today = now.format("%Y-%m-%d").to_string();
        for job in DailyJob::ALL.into_iter().filter(|j| j.enabled(&jobs)) {
            match app.side.job_ran(job.as_str(), &today).await {
                Ok(true) => {}
                Ok(false) => {
                    run_job(&app, job, &today, false).await;
                }
                Err(e) => {
                    tracing::warn!("cannot read the runs of the daily jobs: {e}");
                    break;
                }
            }
        }
        date_rules(&app, &today).await;
    }
}

/// The name of the daily check of workflow rules that wait for a date, in
/// the table `job_runs`.
const DATE_RULES: &str = "workflow_date_rules";

/// Workflow rules that wait for a date (Company settings → Workflow rules):
/// checked once a day at the time of the daily jobs, when the company has
/// any. The changes are made by the user `system`.
async fn date_rules(app: &App, today: &str) {
    let due = app.data.read().await.db.date_rules_due(today);
    if !due {
        return;
    }
    match app.side.job_ran(DATE_RULES, today).await {
        Ok(false) => {}
        Ok(true) => return,
        Err(e) => {
            tracing::warn!("cannot read the runs of the daily jobs: {e}");
            return;
        }
    }
    let run = match app.side.job_start(DATE_RULES, today, false).await {
        Ok(id) => id,
        Err(e) => {
            tracing::warn!("cannot note the run of the date rules: {e}");
            return;
        }
    };
    let cmd = jerp_core::Command::RunDateRules { date: today.to_string() };
    let (ok, message) = match commands::run_system(app, cmd, SYSTEM_USER).await {
        Ok(outcome) => (true, outcome.message),
        Err(e) if e.starts_with("No ") => (true, e),
        Err(e) => (false, e),
    };
    if let Err(e) = app.side.job_finish(run, ok, &message).await {
        tracing::warn!("cannot note the end of the date rules: {e}");
    }
    if ok {
        tracing::info!("workflow date rules: {message}");
    } else {
        app.events.warn(format!("Workflow date rules failed: {message}"));
    }
}

/// Run one job now (`manual`: started in the console). Returns whether it
/// went well and what it did.
pub async fn run_job(app: &App, job: DailyJob, today: &str, manual: bool) -> (bool, String) {
    let run = match app.side.job_start(job.as_str(), today, manual).await {
        Ok(id) => Some(id),
        // Without a note of the run, the schedule would start it every minute.
        Err(e) if !manual => {
            tracing::warn!("cannot note the run of a daily job: {e}");
            return (false, e);
        }
        Err(_) => None,
    };
    let (ok, message) = match job {
        DailyJob::DunningProposals => dunning_proposals(app, today).await,
        DailyJob::Digests => digests(app, today).await,
        _ => {
            let cmd = {
                let data = app.data.read().await;
                job.command(&data.db, today)
            };
            match cmd {
                None => (true, "Nothing to do today".to_string()),
                Some(cmd) => match commands::run_system(app, cmd, SYSTEM_USER).await {
                    Ok(outcome) => (true, outcome.message),
                    // "Nothing to bill", "No contract is due" …: fine.
                    Err(e) if e.starts_with("Nothing") || e.starts_with("No ") => (true, e),
                    Err(e) => (false, e),
                },
            }
        }
    };
    if let Some(id) = run {
        if let Err(e) = app.side.job_finish(id, ok, &message).await {
            tracing::warn!("cannot note the end of a daily job: {e}");
        }
    }
    if ok {
        tracing::info!(job = job.as_str(), manual, "daily job: {message}");
    } else {
        app.events.warn(format!("Daily job '{}' failed: {message}", job.label()));
    }
    (ok, message)
}

/// The invoices due for a payment reminder. Finance sees them as
/// notifications (and in their daily e-mail); nothing is sent to customers
/// by itself.
async fn dunning_proposals(app: &App, today: &str) -> (bool, String) {
    let data = app.data.read().await;
    let due: Vec<String> = data.db.reminders_due(today).iter().map(|i| i.number.clone()).collect();
    if due.is_empty() {
        return (true, "No invoice is due for a payment reminder".into());
    }
    let mut list = due.iter().take(20).cloned().collect::<Vec<_>>().join(", ");
    if due.len() > 20 {
        list.push_str(", …");
    }
    (true, format!("{} invoice(s) due for a payment reminder, shown to finance: {list}", due.len()))
}

/// The daily e-mail of everybody who chose one (their notifications).
async fn digests(app: &App, today: &str) -> (bool, String) {
    if !app.mail_ready() {
        return (false, crate::mail::NOT_SET_UP.into());
    }
    let mails: Vec<NewMail> = {
        let data = app.data.read().await;
        let db = &data.db;
        db.users
            .iter()
            .filter(|u| u.active && !u.email.trim().is_empty() && u.notify.wants_digest())
            .filter_map(|u| {
                let (subject, body) = db.digest_for(u, today)?;
                Some(NewMail { user: Some(u.id), record: "Daily notifications".into(), to: u.email.trim().to_string(), subject, body, ..Default::default() })
            })
            .collect()
    };
    let mut queued = 0;
    for m in mails {
        match app.queue_mail(m).await {
            Ok(_) => queued += 1,
            Err(e) => return (false, format!("{queued} e-mail(s) queued, then: {e}")),
        }
    }
    (true, if queued == 0 { "Nobody has anything waiting".into() } else { format!("{queued} e-mail(s) queued") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_run_is_today_or_tomorrow() {
        let next = next_run("06:00").unwrap();
        assert!(next.ends_with("T06:00:00"), "{next}");
        assert!(next.as_str() > Local::now().format("%Y-%m-%dT%H:%M:%S").to_string().as_str());
        assert!(next_run("25:00").is_none());
        assert!(next_run("").is_none());
    }
}
