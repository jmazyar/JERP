//! Add-ons: areas a company switches on only when it needs them.
//!
//! Every company gets the core: the dashboard, administration, finance,
//! sales & CRM, purchasing, inventory, HR and payroll. The add-ons below are
//! for some companies only; an administrator switches them on or off under
//! **Company settings → Add-ons**.
//!
//! A switched-off add-on is gone for everybody, administrators too: its
//! pages, its records in every list, search, calendar and report, and its
//! commands, which the engine refuses. Its data is kept, unchanged, and is
//! back when the add-on is switched on again.

use crate::db::Database;
use crate::model::{EntityKind, Module, Settings};
use crate::records::{with_type, Record};

/// The areas a company may switch off. All are on in a new company and in
/// data from before add-ons existed.
pub const ADDONS: [Module; 5] = [Module::Service, Module::Manufacturing, Module::Assets, Module::Recruiting, Module::Projects];

/// The add-on's name and what it holds, for the settings page.
pub fn describe(m: Module) -> (&'static str, &'static str) {
    match m {
        Module::Service => ("Customer service", "Support cases with service levels, and the knowledge base."),
        Module::Manufacturing => (
            "Manufacturing",
            "Bills of materials, work orders, routings and work centers, material planning, quality inspections and plant maintenance.",
        ),
        Module::Assets => ("Fixed assets", "The asset register with monthly depreciation."),
        Module::Recruiting => ("Recruiting", "Jobs, the careers page, candidates, interviews and offers."),
        Module::Projects => ("Projects", "Projects, tasks, timesheets and invoicing project hours."),
        _ => ("", ""),
    }
}

impl Settings {
    /// Is this area switched on? The core always is.
    pub fn module_on(&self, m: Module) -> bool {
        !self.addons_off.contains(&m)
    }
}

impl Database {
    /// Is this area switched on for the company?
    pub fn module_on(&self, m: Module) -> bool {
        self.settings.module_on(m)
    }

    /// Refuse what belongs to a switched-off add-on.
    pub fn check_module_on(&self, m: Module) -> Result<(), String> {
        if self.module_on(m) {
            return Ok(());
        }
        Err(format!(
            "{} is switched off for this company. An administrator can switch it on under Company settings → Add-ons.",
            describe(m).0
        ))
    }
}

/// Only add-ons can be switched off, each once.
pub fn check_addons(off: &mut Vec<Module>) -> Result<(), String> {
    if let Some(m) = off.iter().find(|m| !ADDONS.contains(m)) {
        return Err(format!("{m} is part of every company and cannot be switched off"));
    }
    off.sort();
    off.dedup();
    Ok(())
}

/// Leave out the records of switched-off add-ons (`settings` are the
/// company's, which a part of the data may not carry).
pub(crate) fn strip(d: &mut Database, settings: &Settings) {
    if settings.addons_off.is_empty() {
        return;
    }
    for kind in EntityKind::ALL.iter().filter_map(|k| EntityKind::parse(k)) {
        if !settings.module_on(kind.module()) {
            with_type!(kind, T => *T::coll_mut(d) = Default::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Command, Envelope};

    fn run(db: &mut Database, user: &str, cmd: Command) -> Result<String, String> {
        db.execute(Envelope { user: user.into(), now: "2026-12-30T10:00:00".into(), cmd }).map(|o| o.message)
    }

    fn switch_off(db: &mut Database, off: Vec<Module>) -> Result<String, String> {
        let mut settings = db.settings.clone();
        settings.addons_off = off;
        run(db, "admin", Command::UpdateSettings { settings })
    }

    #[test]
    fn a_switched_off_add_on_is_gone_for_everybody_and_back_when_switched_on() {
        let mut db = Database::demo("2026-12-30");
        let projects = db.projects.len();
        assert!(projects > 0 && !db.jobs.is_empty() && !db.cases.is_empty());
        switch_off(&mut db, vec![Module::Projects, Module::Recruiting, Module::Recruiting]).unwrap();
        assert_eq!(db.settings.addons_off, [Module::Recruiting, Module::Projects], "kept once each, in order");

        // Not even administrators see the records, nor the careers page its jobs.
        let admin = db.user_by_name("admin").cloned().unwrap();
        let view = db.view_for(Some(&admin));
        assert!(view.projects.is_empty() && view.tasks.is_empty() && view.time_entries.is_empty());
        assert!(view.jobs.is_empty() && view.candidates.is_empty() && view.interviews.is_empty());
        assert!(!view.cases.is_empty() && !view.customers.is_empty(), "the rest is all there");
        assert!(!view.module_on(Module::Projects), "the screen knows what is off");
        assert!(db.view_for(None).jobs.is_empty());

        // Their commands are refused, with where to switch them on.
        let p = db.projects.iter().next().unwrap().clone();
        let mut record = serde_json::to_value(&p).unwrap();
        record["name"] = "Renamed".into();
        let e = run(&mut db, "admin", Command::Save { kind: EntityKind::Project, record }).unwrap_err();
        assert!(e.contains("Projects is switched off") && e.contains("Add-ons"), "{e}");

        // Nor the bell, nor the daily e-mail.
        assert!(db.notifications_for(&admin, "2026-12-30").iter().all(|n| n.record_kind.is_none_or(|k| db.module_on(k.module()))));

        // The data was kept: switched on again, everything is back.
        switch_off(&mut db, Vec::new()).unwrap();
        assert_eq!(db.view_for(Some(&admin)).projects.len(), projects);
    }

    #[test]
    fn daily_jobs_of_a_switched_off_add_on_rest() {
        use crate::automation::DailyJob;
        let mut db = Database::demo("2026-12-30");
        assert!(DailyJob::Mrp.command(&db, "2026-12-30").is_some());
        switch_off(&mut db, vec![Module::Manufacturing]).unwrap();
        assert!(DailyJob::Mrp.command(&db, "2026-12-30").is_none());
        assert!(DailyJob::Maintenance.command(&db, "2026-12-30").is_none());
        assert!(DailyJob::ExpireQuotes.command(&db, "2026-12-30").is_some(), "the core keeps running");
        // Nor does the server run them by itself.
        let env = Envelope { user: "system".into(), now: "2026-12-30T03:00:00".into(), cmd: Command::RunMrp };
        assert!(db.execute_system(env).unwrap_err().contains("Manufacturing is switched off"));
    }

    #[test]
    fn the_core_cannot_be_switched_off() {
        let mut db = Database::demo("2026-12-30");
        for m in [Module::Finance, Module::Sales, Module::Inventory, Module::Payroll, Module::Hr, Module::Admin, Module::Dashboard, Module::Purchasing] {
            let e = switch_off(&mut db, vec![m]).unwrap_err();
            assert!(e.contains("cannot be switched off"), "{m}: {e}");
        }
        assert!(db.settings.addons_off.is_empty());
        for m in ADDONS {
            assert!(!describe(m).0.is_empty());
        }
    }
}
