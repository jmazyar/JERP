//! Backups in the backup folder (`JERP_BACKUP_DIR`).
//!
//! * **Exports** (`jerp-YYYY-MM-DDTHH-MM-SS.json.gz`): portable JERP backups
//!   written by this server, the whole company as gzip-compressed JSON
//!   (passwords included, like "Export backup"). A small `<name>.info` file
//!   next to each keeps its note and the result of the last verification.
//! * **Database dumps** (`*.dump`): written by the `backup` service with
//!   `pg_dump`; listed read-only. The service writes `<name>.ok` (or
//!   `<name>.bad`) after checking the dump with `pg_restore --list`.
//!
//! Everything here is blocking file and CPU work: call it from
//! `spawn_blocking`, never while holding the data lock.

use std::fs;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local, NaiveTime};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use jerp_core::{Database, Severity};
use serde::{Deserialize, Serialize};

use crate::now;

pub const EXPORT: &str = ".json.gz";
pub const DUMP: &str = ".dump";
const INFO: &str = ".info";
pub const AUTOMATIC: &str = "Automatic";
pub const BEFORE_RESTORE: &str = "Before restore";
pub const BEFORE_IMPORT: &str = "Before import";
pub const BEFORE_DEMO: &str = "Before demo reset";
pub const BEFORE_START_FRESH: &str = "Before start fresh";

/// Backup settings.
pub struct Config {
    pub dir: PathBuf,
    /// Time of the daily automatic export (`None`: off).
    pub export_at: Option<NaiveTime>,
    /// How many automatic exports are kept.
    pub keep: usize,
}

impl Config {
    /// From `JERP_BACKUP_DIR`, `JERP_BACKUP_EXPORT_AT` (empty or `off`: no
    /// automatic export) and `JERP_BACKUP_EXPORT_KEEP`.
    pub fn from_env() -> Config {
        let dir = std::env::var("JERP_BACKUP_DIR").ok().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| "/app/backups".into());
        let at = std::env::var("JERP_BACKUP_EXPORT_AT").unwrap_or_else(|_| "02:30".into());
        let export_at = match at.trim() {
            "" | "off" => None,
            t => match NaiveTime::parse_from_str(t, "%H:%M") {
                Ok(t) => Some(t),
                Err(_) => {
                    tracing::warn!("JERP_BACKUP_EXPORT_AT must be HH:MM (e.g. 02:30); using 02:30");
                    NaiveTime::from_hms_opt(2, 30, 0)
                }
            },
        };
        let keep = std::env::var("JERP_BACKUP_EXPORT_KEEP").ok().and_then(|k| k.trim().parse().ok()).unwrap_or(14);
        Config { dir: PathBuf::from(dir), export_at, keep }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verified {
    pub ok: bool,
    pub at: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupInfo {
    pub name: String,
    /// "export" or "database".
    pub kind: String,
    pub size: u64,
    pub at: String,
    pub note: String,
    pub verified: Option<Verified>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifyReply {
    pub ok: bool,
    pub message: String,
    pub records: u64,
    pub critical: u64,
    pub warning: u64,
}

/// What is kept next to an export.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Info {
    note: String,
    verified: Option<Verified>,
}

fn local(t: SystemTime) -> String {
    DateTime::<Local>::from(t).format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// A plain file name in the folder, of the given kind (no paths).
fn checked(name: &str, ext: &str) -> Result<(), String> {
    let plain = !name.is_empty()
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if plain && name.ends_with(ext) {
        Ok(())
    } else {
        Err("Unknown backup".into())
    }
}

fn read_info(dir: &Path, name: &str) -> Info {
    fs::read_to_string(dir.join(format!("{name}{INFO}"))).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write_info(dir: &Path, name: &str, info: &Info) -> Result<(), String> {
    let text = serde_json::to_string(info).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".{name}{INFO}.part"));
    fs::write(&tmp, text).and_then(|_| fs::rename(&tmp, dir.join(format!("{name}{INFO}")))).map_err(|e| e.to_string())
}

/// The marker the backup service writes after checking a dump.
fn dump_check(dir: &Path, name: &str) -> Option<Verified> {
    for (ext, ok) in [(".ok", true), (".bad", false)] {
        let path = dir.join(format!("{name}{ext}"));
        if let Ok(meta) = fs::metadata(&path) {
            let text = fs::read_to_string(&path).unwrap_or_default();
            let message = text.lines().next().unwrap_or("").trim().to_string();
            let message = if message.is_empty() {
                if ok { "pg_restore could read it".to_string() } else { "pg_restore could not read it".to_string() }
            } else {
                message
            };
            return Some(Verified { ok, at: meta.modified().map(local).unwrap_or_default(), message });
        }
    }
    None
}

/// All backups, newest first. A missing folder has none.
pub fn list(dir: &Path) -> Vec<BackupInfo> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(SystemTime, BackupInfo)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            if name.starts_with('.') {
                return None;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let (kind, note, verified) = if name.ends_with(EXPORT) {
                let info = read_info(dir, &name);
                ("export", info.note, info.verified)
            } else if name.ends_with(DUMP) {
                ("database", String::new(), dump_check(dir, &name))
            } else {
                return None;
            };
            let info = BackupInfo { name, kind: kind.into(), size: meta.len(), at: local(modified), note, verified };
            Some((modified, info))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.name.cmp(&a.1.name)));
    out.into_iter().map(|(_, b)| b).collect()
}

/// The newest backup and its age in seconds.
pub fn newest(dir: &Path) -> Option<(BackupInfo, u64)> {
    let b = list(dir).into_iter().next()?;
    let modified = fs::metadata(dir.join(&b.name)).and_then(|m| m.modified()).ok()?;
    let age = SystemTime::now().duration_since(modified).map(|d| d.as_secs()).unwrap_or(0);
    Some((b, age))
}

/// Can the server write into the folder? (Creates it if needed.)
pub fn check_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(".jerp-write-test");
    fs::create_dir_all(dir)
        .and_then(|_| fs::write(&probe, b"ok"))
        .and_then(|_| fs::remove_file(&probe))
        .map_err(|e| not_writable(dir, e))
}

fn not_writable(dir: &Path, e: std::io::Error) -> String {
    format!(
        "The backup folder {} is not writable for the server ({e}). With docker compose run `sudo chown 10001 backups` next to docker-compose.yml.",
        dir.display()
    )
}

/// Write an export of `db` now.
pub fn write_export(dir: &Path, db: &Database, note: &str) -> Result<BackupInfo, String> {
    fs::create_dir_all(dir).map_err(|e| not_writable(dir, e))?;
    let stamp = Local::now().format("%Y-%m-%dT%H-%M-%S").to_string();
    let mut name = format!("jerp-{stamp}{EXPORT}");
    let mut n = 1;
    while dir.join(&name).exists() {
        n += 1;
        name = format!("jerp-{stamp}-{n}{EXPORT}");
    }
    let tmp = dir.join(format!(".{name}.part"));
    let written = (|| -> Result<(), String> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600); // passwords inside
        let file = options.open(&tmp).map_err(|e| not_writable(dir, e))?;
        // serde_json writes in tiny pieces: buffer them before compressing.
        let mut out = BufWriter::with_capacity(1 << 20, GzEncoder::new(BufWriter::new(file), Compression::default()));
        serde_json::to_writer(&mut out, db).map_err(|e| format!("Could not write the backup: {e}"))?;
        let file = out
            .into_inner()
            .map_err(|e| format!("Could not write the backup: {e}"))?
            .finish()
            .and_then(|mut w| w.flush().map(|_| w))
            .map_err(|e| format!("Could not write the backup: {e}"))?
            .into_inner()
            .map_err(|e| format!("Could not write the backup: {e}"))?;
        file.sync_all().map_err(|e| format!("Could not write the backup: {e}"))?;
        fs::rename(&tmp, dir.join(&name)).map_err(|e| format!("Could not write the backup: {e}"))
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    write_info(dir, &name, &Info { note: note.to_string(), verified: None })?;
    let meta = fs::metadata(dir.join(&name)).map_err(|e| e.to_string())?;
    Ok(BackupInfo {
        name,
        kind: "export".into(),
        size: meta.len(),
        at: meta.modified().map(local).unwrap_or_else(|_| now()),
        note: note.to_string(),
        verified: None,
    })
}

/// The JSON text of an export.
pub fn read_export(dir: &Path, name: &str) -> Result<String, String> {
    checked(name, EXPORT)?;
    let file = fs::File::open(dir.join(name)).map_err(|_| "Unknown backup".to_string())?;
    let mut text = String::new();
    GzDecoder::new(BufReader::new(file))
        .read_to_string(&mut text)
        .map_err(|e| format!("The backup file is damaged: {e}"))?;
    Ok(text)
}

/// Read an export in isolation and check its data (never touching live
/// data). Remembers the result next to the file. Returns the data when it
/// could be read.
pub fn verify(dir: &Path, name: &str) -> Result<(VerifyReply, Option<Database>), String> {
    checked(name, EXPORT)?;
    if !dir.join(name).is_file() {
        return Err("Unknown backup".into());
    }
    let at = now();
    let (reply, db) = match read_export(dir, name).and_then(|t| Database::from_json(&t)) {
        Ok(db) => {
            let report = db.integrity_check(&at);
            let (critical, warning) = (report.count(Severity::Critical) as u64, report.count(Severity::Warning) as u64);
            let records = db.record_count() as u64;
            // The same validation a restore applies: verified means restorable.
            match db.validate_changes(&Database::default()) {
                Ok(()) => {
                    let message = format!("{records} records, {critical} critical findings");
                    (VerifyReply { ok: true, message, records, critical, warning }, Some(db))
                }
                Err(e) => (VerifyReply { ok: false, message: format!("Cannot be restored: {e}"), records, critical, warning }, None),
            }
        }
        Err(e) => (VerifyReply { ok: false, message: format!("Cannot be read: {e}"), records: 0, critical: 0, warning: 0 }, None),
    };
    let mut info = read_info(dir, name);
    info.verified = Some(Verified { ok: reply.ok, at, message: reply.message.clone() });
    if let Err(e) = write_info(dir, name, &info) {
        tracing::warn!("could not remember the verification of {name}: {e}");
    }
    Ok((reply, db))
}

/// Delete an export and its `.info` file.
pub fn remove_export(dir: &Path, name: &str) -> bool {
    let removed = checked(name, EXPORT).is_ok() && fs::remove_file(dir.join(name)).is_ok();
    if removed {
        let _ = fs::remove_file(dir.join(format!("{name}{INFO}")));
    }
    removed
}

/// Delete automatic exports beyond the newest `keep` (manual ones and
/// safety exports before a restore are never deleted). Returns how many.
pub fn prune(dir: &Path, keep: usize) -> usize {
    let automatic = list(dir).into_iter().filter(|b| b.kind == "export" && b.note == AUTOMATIC);
    automatic.skip(keep).filter(|b| remove_export(dir, &b.name)).count()
}

/// When the next daily export is due after `now`.
pub fn next_run(at: NaiveTime, now: DateTime<Local>) -> DateTime<Local> {
    let mut day = now.date_naive();
    loop {
        // A time skipped by a clock change falls back to an hour later.
        let due = day
            .and_time(at)
            .and_local_timezone(Local)
            .earliest()
            .or_else(|| (day.and_time(at) + chrono::Duration::hours(1)).and_local_timezone(Local).earliest());
        if let Some(due) = due.filter(|d| *d > now) {
            return due;
        }
        day = day.succ_opt().unwrap_or(day);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("jerp-backup-test-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn export_list_verify_and_read() {
        let dir = temp_dir();
        let db = Database::demo("2026-12-14");
        let b = write_export(&dir, &db, "Manual").unwrap();
        assert!(b.name.starts_with("jerp-") && b.name.ends_with(EXPORT) && b.size > 0);
        fs::write(dir.join("jerp-2026-12-14_0230.dump"), b"x").unwrap();
        fs::write(dir.join("jerp-2026-12-14_0230.dump.ok"), b"42 entries\n").unwrap();
        let all = list(&dir);
        assert_eq!(all.len(), 2);
        let export = all.iter().find(|x| x.kind == "export").unwrap();
        assert_eq!(export.note, "Manual");
        assert!(export.verified.is_none());
        let dump = all.iter().find(|x| x.kind == "database").unwrap();
        assert_eq!(dump.verified.as_ref().map(|v| (v.ok, v.message.as_str())), Some((true, "42 entries")));

        let (reply, back) = verify(&dir, &b.name).unwrap();
        assert!(reply.ok && reply.records == db.record_count() as u64);
        assert_eq!(back.unwrap().record_count(), db.record_count());
        let export = list(&dir).into_iter().find(|x| x.name == b.name).unwrap();
        assert!(export.verified.unwrap().ok);
        assert!(Database::from_json(&read_export(&dir, &b.name).unwrap()).is_ok());

        // Names are plain file names of the right kind.
        assert!(read_export(&dir, "../etc/passwd").is_err());
        assert!(verify(&dir, "jerp-2026-12-14_0230.dump").is_err());
        assert!(verify(&dir, "missing.json.gz").is_err());

        // A damaged file is reported, not trusted.
        fs::write(dir.join("broken.json.gz"), b"not gzip").unwrap();
        let (reply, db) = verify(&dir, "broken.json.gz").unwrap();
        assert!(!reply.ok && db.is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_readable_but_invalid_backup_is_not_verified() {
        let dir = temp_dir();
        let mut db = Database::demo("2026-12-14");
        db.invoices[0].customer_id = Some(9_999_999);
        let b = write_export(&dir, &db, "Manual").unwrap();
        let (reply, back) = verify(&dir, &b.name).unwrap();
        assert!(!reply.ok && back.is_none(), "{}", reply.message);
        assert!(reply.message.contains("Cannot be restored"), "{}", reply.message);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prune_keeps_manual_exports() {
        let dir = temp_dir();
        let db = Database::fresh("2026-12-14");
        for _ in 0..3 {
            write_export(&dir, &db, AUTOMATIC).unwrap();
        }
        write_export(&dir, &db, "Manual").unwrap();
        write_export(&dir, &db, BEFORE_RESTORE).unwrap();
        assert_eq!(prune(&dir, 1), 2);
        let left = list(&dir);
        assert_eq!(left.iter().filter(|b| b.note == AUTOMATIC).count(), 1);
        assert_eq!(left.len(), 3);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn next_daily_run() {
        let at = NaiveTime::from_hms_opt(2, 30, 0).unwrap();
        let now = Local::now();
        let next = next_run(at, now);
        assert!(next > now && next - now <= chrono::Duration::hours(25));
        assert_eq!(next.format("%H:%M").to_string(), "02:30");
    }
}
