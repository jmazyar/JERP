//! `GET /metrics` in the Prometheus text format, for monitoring tools.
//!
//! Counts only: no names, no amounts, no record contents. Set
//! `JERP_METRICS_TOKEN` to require `Authorization: Bearer <token>`.

use std::collections::VecDeque;
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;

/// Upper bounds (milliseconds) of the command duration histogram.
const BUCKETS_MS: [u64; 9] = [5, 10, 25, 50, 100, 250, 500, 1000, 5000];
/// How many recent command durations are kept for the 95th percentile.
const RECENT: usize = 1000;

/// How a command ended, as counted in `jerp_commands_total{result=...}`.
#[derive(Clone, Copy)]
pub enum Outcome {
    /// Saved (or answered from an earlier identical request).
    Ok,
    /// Refused because someone else changed the record first (409).
    Conflict,
    /// Refused for another reason the user can fix: not allowed, invalid,
    /// signed out (4xx).
    Refused,
    /// The server or database failed (5xx).
    Failed,
}

impl Outcome {
    pub fn of(status: u16) -> Self {
        match status {
            200..=299 => Outcome::Ok,
            409 => Outcome::Conflict,
            400..=499 => Outcome::Refused,
            _ => Outcome::Failed,
        }
    }
    const ALL: [(Outcome, &'static str); 4] =
        [(Outcome::Ok, "ok"), (Outcome::Conflict, "conflict"), (Outcome::Refused, "refused"), (Outcome::Failed, "failed")];
}

pub struct Metrics {
    started: Instant,
    commands: [AtomicU64; 4],
    duration_buckets: [AtomicU64; BUCKETS_MS.len()],
    duration_sum_ms: AtomicU64,
    duration_count: AtomicU64,
    replayed: AtomicU64,
    sign_ins: AtomicU64,
    failed_sign_ins: AtomicU64,
    maintenance_entered: AtomicU64,
    /// The latest command durations (milliseconds).
    recent: Mutex<VecDeque<u64>>,
}

impl Default for Metrics {
    fn default() -> Self {
        Metrics {
            started: Instant::now(),
            commands: Default::default(),
            duration_buckets: Default::default(),
            duration_sum_ms: AtomicU64::new(0),
            duration_count: AtomicU64::new(0),
            replayed: AtomicU64::new(0),
            sign_ins: AtomicU64::new(0),
            failed_sign_ins: AtomicU64::new(0),
            maintenance_entered: AtomicU64::new(0),
            recent: Mutex::new(VecDeque::with_capacity(RECENT)),
        }
    }
}

/// Values read from the server's state when `/metrics` is asked for.
pub struct Gauges {
    pub up: bool,
    pub database_reachable: bool,
    pub sessions: usize,
    pub records: usize,
    pub revision: u64,
    /// Findings of the latest integrity check: critical, warning, info.
    pub integrity: Option<[usize; 3]>,
    /// Seconds since the newest backup in the backup folder was written.
    pub last_backup_age: Option<u64>,
}

impl Metrics {
    pub fn command(&self, outcome: Outcome, ms: u64) {
        self.commands[outcome as usize].fetch_add(1, Relaxed);
        for (i, bound) in BUCKETS_MS.iter().enumerate() {
            if ms <= *bound {
                self.duration_buckets[i].fetch_add(1, Relaxed);
            }
        }
        self.duration_sum_ms.fetch_add(ms, Relaxed);
        self.duration_count.fetch_add(1, Relaxed);
        if let Ok(mut r) = self.recent.lock() {
            if r.len() == RECENT {
                r.pop_front();
            }
            r.push_back(ms);
        }
    }
    /// Commands that ended with `outcome`.
    pub fn count(&self, outcome: Outcome) -> u64 {
        self.commands[outcome as usize].load(Relaxed)
    }
    /// Successful and failed sign-ins.
    pub fn sign_ins(&self) -> (u64, u64) {
        (self.sign_ins.load(Relaxed), self.failed_sign_ins.load(Relaxed))
    }
    pub fn uptime_seconds(&self) -> u64 {
        self.started.elapsed().as_secs()
    }
    /// The 95th percentile of the latest command durations (milliseconds).
    pub fn p95_ms(&self) -> f64 {
        let mut v: Vec<u64> = self.recent.lock().map(|r| r.iter().copied().collect()).unwrap_or_default();
        if v.is_empty() {
            return 0.0;
        }
        v.sort_unstable();
        v[((v.len() as f64 * 0.95).ceil() as usize).clamp(1, v.len()) - 1] as f64
    }
    pub fn replayed(&self) {
        self.replayed.fetch_add(1, Relaxed);
    }
    pub fn sign_in(&self, ok: bool) {
        if ok { &self.sign_ins } else { &self.failed_sign_ins }.fetch_add(1, Relaxed);
    }
    pub fn maintenance(&self) {
        self.maintenance_entered.fetch_add(1, Relaxed);
    }

    pub fn render(&self, g: &Gauges) -> String {
        let mut o = String::new();
        let mut metric = |name: &str, kind: &str, help: &str, lines: &[(String, String)]| {
            let _ = writeln!(o, "# HELP {name} {help}\n# TYPE {name} {kind}");
            for (labels, value) in lines {
                let _ = writeln!(o, "{name}{labels} {value}");
            }
        };
        let one = |v: u64| vec![(String::new(), v.to_string())];
        metric("jerp_up", "gauge", "1 when data is served, 0 in maintenance (database unreachable).", &one(g.up as u64));
        metric("jerp_database_reachable", "gauge", "1 when PostgreSQL answers.", &one(g.database_reachable as u64));
        metric("jerp_sessions", "gauge", "Signed-in sessions.", &one(g.sessions as u64));
        metric("jerp_records", "gauge", "Stored records.", &one(g.records as u64));
        metric("jerp_revision", "gauge", "Revision of the latest saved change (unix milliseconds).", &one(g.revision));
        metric("jerp_uptime_seconds", "gauge", "Seconds since the server started.", &one(self.uptime_seconds()));
        let results: Vec<_> = Outcome::ALL
            .iter()
            .map(|(o, name)| (format!("{{result=\"{name}\"}}"), self.commands[*o as usize].load(Relaxed).to_string()))
            .collect();
        metric("jerp_commands_total", "counter", "Commands by result: ok, conflict (409), refused (4xx), failed (5xx).", &results);
        let mut hist: Vec<_> = BUCKETS_MS
            .iter()
            .zip(&self.duration_buckets)
            .map(|(b, n)| (format!("_bucket{{le=\"{}\"}}", *b as f64 / 1000.0), n.load(Relaxed).to_string()))
            .collect();
        let count = self.duration_count.load(Relaxed);
        hist.push(("_bucket{le=\"+Inf\"}".into(), count.to_string()));
        hist.push(("_sum".into(), format!("{}", self.duration_sum_ms.load(Relaxed) as f64 / 1000.0)));
        hist.push(("_count".into(), count.to_string()));
        metric("jerp_command_duration_seconds", "histogram", "Time to run and save a command, including waiting for the one before.", &hist);
        metric("jerp_replayed_requests_total", "counter", "Commands sent again (same request id) and answered from the first result.", &one(self.replayed.load(Relaxed)));
        metric("jerp_sign_ins_total", "counter", "Successful sign-ins.", &one(self.sign_ins.load(Relaxed)));
        metric("jerp_failed_sign_ins_total", "counter", "Sign-ins with a wrong username or password.", &one(self.failed_sign_ins.load(Relaxed)));
        metric("jerp_maintenance_total", "counter", "Times the server paused to read the data back (a save could not be confirmed, or the database held other data).", &one(self.maintenance_entered.load(Relaxed)));
        if let Some([critical, warning, info]) = g.integrity {
            let lines: Vec<_> = [("critical", critical), ("warning", warning), ("info", info)]
                .iter()
                .map(|(s, n)| (format!("{{severity=\"{s}\"}}"), n.to_string()))
                .collect();
            metric("jerp_integrity_findings", "gauge", "Findings of the latest data integrity check, by severity.", &lines);
        }
        if let Some(age) = g.last_backup_age {
            metric("jerp_last_backup_age_seconds", "gauge", "Seconds since the newest backup (export or database dump) was written.", &one(age));
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_prometheus_text() {
        let m = Metrics::default();
        m.command(Outcome::of(200), 7);
        m.command(Outcome::of(409), 300);
        m.sign_in(false);
        let text = m.render(&Gauges {
            up: true,
            database_reachable: true,
            sessions: 2,
            records: 10,
            revision: 5,
            integrity: Some([1, 2, 0]),
            last_backup_age: Some(3600),
        });
        assert!(text.contains("jerp_commands_total{result=\"ok\"} 1\n"));
        assert!(text.contains("jerp_commands_total{result=\"conflict\"} 1\n"));
        assert!(text.contains("jerp_command_duration_seconds_bucket{le=\"0.005\"} 0\n"));
        assert!(text.contains("jerp_command_duration_seconds_bucket{le=\"0.01\"} 1\n"));
        assert!(text.contains("jerp_command_duration_seconds_bucket{le=\"0.5\"} 2\n"));
        assert!(text.contains("jerp_command_duration_seconds_bucket{le=\"+Inf\"} 2\n"));
        assert!(text.contains("jerp_command_duration_seconds_count 2\n"));
        assert!(text.contains("jerp_failed_sign_ins_total 1\n"));
        assert!(text.contains("jerp_sessions 2\n"));
        assert!(text.contains("jerp_integrity_findings{severity=\"critical\"} 1\n"));
        assert!(text.contains("jerp_integrity_findings{severity=\"warning\"} 2\n"));
        assert!(text.contains("jerp_last_backup_age_seconds 3600\n"));
        assert_eq!(m.p95_ms(), 300.0);
        assert_eq!((m.count(Outcome::Ok), m.count(Outcome::Conflict)), (1, 1));
    }

    #[test]
    fn p95_of_recent_commands() {
        let m = Metrics::default();
        assert_eq!(m.p95_ms(), 0.0);
        for ms in 1..=100 {
            m.command(Outcome::Ok, ms);
        }
        assert_eq!(m.p95_ms(), 95.0);
    }
}
