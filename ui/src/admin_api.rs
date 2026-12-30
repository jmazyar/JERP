//! Company server administration: the replies of the `admin_*` requests
//! (see the server's admin API) and typed calls for the Server console.

use serde::{Deserialize, Serialize};

use crate::api;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusReply {
    /// When the server was built: "built 2026-12-31" (there are no version numbers).
    pub build: String,
    pub schema_version: u32,
    /// "production" or "development".
    pub mode: String,
    pub started_at: String,
    pub uptime_seconds: u64,
    pub revision: u64,
    pub records: u64,
    pub database: DatabaseHealth,
    pub sessions: u64,
    pub commands: CommandStats,
    pub sign_ins: SignInStats,
    pub last_backup: Option<LastBackup>,
    pub integrity: Option<IntegritySummary>,
    #[serde(default)]
    pub settings: Vec<SettingInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatabaseHealth {
    pub reachable: bool,
    pub maintenance: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandStats {
    pub ok: u64,
    pub conflict: u64,
    pub refused: u64,
    pub failed: u64,
    pub p95_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInStats {
    pub ok: u64,
    pub failed: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastBackup {
    pub name: String,
    /// "export" or "database".
    pub kind: String,
    pub at: String,
    pub age_hours: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntegritySummary {
    pub checked_at: String,
    pub critical: u64,
    pub warning: u64,
    pub info: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingInfo {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    /// A short fingerprint of the session (never the token itself).
    pub id: String,
    pub user_id: u64,
    pub username: String,
    pub full_name: String,
    pub role: String,
    pub idle_seconds: u64,
    /// The session of this browser.
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupInfo {
    pub name: String,
    /// "export" (portable JERP backup) or "database" (database dump, read-only here).
    pub kind: String,
    pub size: u64,
    pub at: String,
    pub note: String,
    pub verified: Option<Verified>,
}

impl BackupInfo {
    pub fn is_export(&self) -> bool {
        self.kind == "export"
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verified {
    pub ok: bool,
    pub at: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifyReply {
    pub ok: bool,
    pub message: String,
    pub records: u64,
    pub critical: u64,
    pub warning: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoreReply {
    pub message: String,
    /// Name of the safety export written just before the restore.
    pub checkpoint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventInfo {
    pub at: String,
    /// "INFO", "WARN" or "ERROR".
    pub level: String,
    pub message: String,
}

fn parse<T: for<'de> Deserialize<'de>>(json: &str) -> Result<T, String> {
    serde_json::from_str(json).map_err(|e| format!("Bad response from the server: {e}"))
}

/// Reads that the page repeats on its own every few seconds: they must not
/// keep an unattended session alive (idle sign-out).
fn background() -> [(&'static str, String); 1] {
    [("background", "1".into())]
}

pub async fn status() -> Result<StatusReply, String> {
    parse(&api::admin("admin_status", &background()).await?)
}

pub async fn sessions() -> Result<Vec<SessionInfo>, String> {
    parse(&api::admin("admin_sessions", &background()).await?)
}

pub async fn end_session(id: &str) -> Result<(), String> {
    api::admin("admin_end_session", &[("id", id.to_string())]).await.map(|_| ())
}

pub async fn backups() -> Result<Vec<BackupInfo>, String> {
    parse(&api::admin("admin_backups", &background()).await?)
}

pub async fn create_backup(note: &str) -> Result<BackupInfo, String> {
    parse(&api::admin("admin_backup_create", &[("note", note.to_string())]).await?)
}

pub async fn verify_backup(name: &str) -> Result<VerifyReply, String> {
    parse(&api::admin("admin_backup_verify", &[("name", name.to_string())]).await?)
}

/// The backup's data as JSON text (exports only).
pub async fn download_backup(name: &str) -> Result<String, String> {
    api::admin("admin_backup_download", &[("name", name.to_string())]).await
}

pub async fn restore_backup(name: &str) -> Result<RestoreReply, String> {
    parse(&api::admin("admin_backup_restore", &[("name", name.to_string())]).await?)
}

pub async fn events() -> Result<Vec<EventInfo>, String> {
    parse(&api::admin("admin_events", &background()).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_match_the_contract() {
        let status: StatusReply = serde_json::from_str(
            r#"{"build":"built 2026-12-31","schema_version":4,"mode":"production","started_at":"2026-12-14T10:00:00",
            "uptime_seconds":3600,"revision":1797226208228,"records":728,
            "database":{"reachable":true,"maintenance":null},"sessions":3,
            "commands":{"ok":120,"conflict":2,"refused":5,"failed":0,"p95_ms":14.0},
            "sign_ins":{"ok":10,"failed":1},
            "last_backup":{"name":"x","kind":"export","at":"2026-12-14T03:00:00","age_hours":7.5},
            "integrity":{"checked_at":"2026-12-14T10:00:00","critical":0,"warning":2,"info":1},
            "settings":[{"name":"JERP_SESSION_MINUTES","value":"30"}]}"#,
        )
        .unwrap();
        assert_eq!(status.commands.conflict, 2);
        let b: Vec<BackupInfo> = serde_json::from_str(
            r#"[{"name":"jerp.json.gz","kind":"export","size":123456,"at":"2026-12-14T03:00:00","note":"Manual",
            "verified":{"ok":true,"at":"2026-12-14T03:01:00","message":"728 records"}},
            {"name":"db.dump","kind":"database","size":1,"at":"2026-12-14T03:00:00","note":"","verified":null}]"#,
        )
        .unwrap();
        assert!(b[0].is_export() && !b[1].is_export());
        let s: Vec<SessionInfo> = serde_json::from_str(
            r#"[{"id":"a1b2c3d4","user_id":3,"username":"emma","full_name":"Emma","role":"Accountant","idle_seconds":42,"current":false}]"#,
        )
        .unwrap();
        assert_eq!(s[0].username, "emma");
    }
}
