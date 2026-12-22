//! Documents attached to records: CVs, cover letters and certificates of
//! applicants, signed contracts, scanned bills and receipts.
//!
//! The engine keeps only what describes a file, as an [`Attachment`]: its
//! name, type, size and SHA-256 fingerprint, and the record it belongs to.
//! The contents never go into the [`Database`] (everybody downloads their
//! view of it when signing in). Each edition stores them next to the data,
//! by fingerprint, so the same file is stored once:
//!
//! * the company server in the PostgreSQL table `files`,
//! * the desktop app in its SQLite file (table `files`),
//! * the browser edition only in memory, until the page is closed.
//!
//! A file travels next to the command that names it ([`Command::Apply`],
//! [`Command::Attach`]). The backend that receives it checks it before the
//! command runs ([`receive_files`]): an allowed type, recognised by its
//! first bytes and not only by its name, the size limits and a safe name. It
//! fills in type, size and fingerprint from the contents, so nobody can name
//! a file they did not send. When the last attachment of some contents goes
//! (deleted, the candidate anonymized, the record deleted), the backend
//! deletes the contents in the same transaction ([`released_files`]).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::auth::Sight;
use crate::db::{Command, Ctx, Database};
use crate::model::*;
use crate::table::Before;

pub const MB: u64 = 1024 * 1024;

/// The file types accepted: extension and MIME type. Nothing that a browser
/// would run or show as a page (HTML, SVG, scripts).
pub const FILE_TYPES: &[(&str, &str)] = &[
    ("pdf", "application/pdf"),
    ("doc", "application/msword"),
    ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("rtf", "application/rtf"),
    ("txt", "text/plain"),
    ("jpg", "image/jpeg"),
    ("png", "image/png"),
    ("xml", "application/xml"),
];

/// For the `accept` attribute of a file picker.
pub const ACCEPT: &str = ".pdf,.doc,.docx,.odt,.rtf,.txt,.jpg,.jpeg,.png,.xml";

/// The accepted types, for people.
pub const TYPES_HINT: &str = "PDF, DOC, DOCX, ODT, RTF, TXT, JPG, PNG or e-invoice XML";

/// Is this an electronic invoice (EN 16931 as CII or UBL)? Only those XML
/// files are accepted: no other markup.
fn is_einvoice_xml(b: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(b) else { return false };
    let text = text.trim_start_matches('\u{FEFF}').trim_start();
    if !text.starts_with('<') {
        return false;
    }
    let end = (0..=text.len().min(4096)).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    let head = &text[..end];
    !head.contains("<!DOCTYPE")
        && !head.contains("<!ENTITY")
        && !head.contains("<html")
        && !head.contains("<script")
        && !head.contains("<svg")
        && (head.contains("CrossIndustryInvoice")
            || head.contains("urn:oasis:names:specification:ubl:schema:xsd:Invoice-2")
            || head.contains("urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2"))
}

/// Most files sent at once (an application with its certificates).
pub const MAX_FILES: usize = 10;

/// Longest file name kept (characters).
const MAX_NAME: usize = 120;

/// How large files may be. The company server reads them from
/// `JERP_MAX_FILE_MB` and `JERP_MAX_UPLOAD_MB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileLimits {
    /// Largest file (bytes).
    pub per_file: u64,
    /// All files of one request together, e.g. an application (bytes).
    pub per_request: u64,
}

impl Default for FileLimits {
    fn default() -> Self {
        FileLimits { per_file: 10 * MB, per_request: 25 * MB }
    }
}

impl FileLimits {
    /// What may be sent, for people.
    pub fn hint(&self) -> String {
        format!("{TYPES_HINT}, up to {} each and {} in total", size_text(self.per_file), size_text(self.per_request))
    }

    /// The largest request that carries files: their contents as base64 in
    /// JSON (a third larger), and the rest of the command.
    pub fn request_bytes(&self) -> usize {
        usize::try_from(self.per_request.saturating_mul(4) / 3 + MB).unwrap_or(usize::MAX)
    }
}

/// A size for people: "2.4 MB", "830 KB", "120 bytes".
pub fn size_text(bytes: u64) -> String {
    if bytes >= MB {
        let mb = bytes as f64 / MB as f64;
        if mb >= 10.0 || (mb - mb.round()).abs() < 0.05 { format!("{mb:.0} MB") } else { format!("{mb:.1} MB") }
    } else if bytes >= 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{bytes} bytes")
    }
}

/// A file sent with a command. The sender gives the name and what the file
/// is; the backend that receives the contents fills in the rest
/// ([`receive_files`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewFile {
    pub name: String,
    pub category: DocCategory,
    pub mime: String,
    pub size: u64,
    pub sha256: String,
}

/// The contents of a received file, to be stored by its fingerprint.
#[derive(Debug, Clone, PartialEq)]
pub struct FileContent {
    pub sha256: String,
    pub bytes: Vec<u8>,
}

// ───────────────────────────── checking files ─────────────────────────────

/// A file name that is safe to store and to offer for download: without
/// folders, control and direction characters, or characters that file
/// systems refuse, and not too long (the extension is kept).
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let refused = |c: char| {
        c.is_control()
            || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
    };
    let kept: String = base.chars().filter(|c| !refused(*c)).collect();
    let kept = kept.trim().trim_matches('.').trim();
    if kept.chars().count() <= MAX_NAME {
        return kept.to_string();
    }
    match kept.rsplit_once('.') {
        Some((stem, ext)) if ext.chars().count() <= 10 => {
            let stem: String = stem.chars().take(MAX_NAME - ext.chars().count() - 1).collect();
            format!("{}.{ext}", stem.trim_end())
        }
        _ => kept.chars().take(MAX_NAME).collect(),
    }
}

/// The extension of a file name, in lower case, `jpeg` written `jpg`.
fn extension(name: &str) -> String {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if ext == "jpeg" { "jpg".into() } else { ext }
}

/// The MIME type of an accepted extension.
pub fn mime_of(ext: &str) -> Option<&'static str> {
    FILE_TYPES.iter().find(|(e, _)| *e == ext).map(|(_, m)| *m)
}

/// Does `hay` contain `needle`?
fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Plain text: UTF-8 without control characters, and not markup that a
/// browser could show as a page.
fn is_plain_text(b: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(b) else { return false };
    let text = text.trim_start_matches('\u{FEFF}');
    text.chars().all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r' | '\u{0C}')) && !text.trim_start().starts_with('<')
}

/// The type of a file by its contents (its extension, as in [`FILE_TYPES`]).
fn sniff(b: &[u8]) -> Option<&'static str> {
    const OLE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if b.starts_with(b"%PDF-") {
        Some("pdf")
    } else if b.starts_with(OLE) {
        Some("doc")
    } else if b.starts_with(b"{\\rtf") {
        Some("rtf")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if b.starts_with(PNG) {
        Some("png")
    } else if b.starts_with(b"PK\x03\x04") {
        // Both are ZIP files: an OpenDocument names its type first, a Word
        // document holds the folder `word/`.
        if contains(&b[..b.len().min(100)], b"application/vnd.oasis.opendocument.text") {
            Some("odt")
        } else if contains(b, b"word/") {
            Some("docx")
        } else {
            None
        }
    } else if is_einvoice_xml(b) {
        Some("xml")
    } else if is_plain_text(b) {
        Some("txt")
    } else {
        None
    }
}

/// The MIME type of a file, checked by its contents: it must be one of
/// [`FILE_TYPES`] and match the extension of its name.
pub fn file_type(name: &str, bytes: &[u8]) -> Result<&'static str, String> {
    let ext = extension(name);
    let Some(mime) = mime_of(&ext) else {
        return Err(format!("{name}: only {TYPES_HINT} files can be uploaded"));
    };
    match sniff(bytes) {
        Some(found) if found == ext => Ok(mime),
        Some(found) => Err(format!(
            "{name} is not a {} file: its contents are {}. Save it again with the right extension",
            ext.to_uppercase(),
            found.to_uppercase()
        )),
        None => Err(format!("{name} is not a real {} file, or it is damaged. Only {TYPES_HINT} files can be uploaded", ext.to_uppercase())),
    }
}

/// The SHA-256 fingerprint of contents, in lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The files a command carries, whose contents travel next to it.
pub fn files_of(cmd: &Command) -> Vec<&NewFile> {
    match cmd {
        Command::Apply { documents, .. } => documents.iter().collect(),
        Command::Attach { file, .. } => vec![file],
        _ => Vec::new(),
    }
}

fn files_of_mut(cmd: &mut Command) -> Vec<&mut NewFile> {
    match cmd {
        Command::Apply { documents, .. } => documents.iter_mut().collect(),
        Command::Attach { file, .. } => vec![file],
        _ => Vec::new(),
    }
}

/// Take the contents of the files a command names (in the same order), as
/// the backend received them: check each one and fill in its name, type,
/// size and fingerprint from the contents. Refused when a file is missing or
/// too large, or its contents are not of an accepted type.
pub fn receive_files(cmd: &mut Command, contents: Vec<Vec<u8>>, limits: &FileLimits) -> Result<Vec<FileContent>, String> {
    let files = files_of_mut(cmd);
    if files.len() != contents.len() {
        return Err(if contents.len() < files.len() {
            "A file did not arrive. Choose it again and send once more".into()
        } else {
            "More files arrived than the request names".into()
        });
    }
    if files.len() > MAX_FILES {
        return Err(format!("At most {MAX_FILES} files can be sent at once"));
    }
    let total: u64 = contents.iter().map(|c| c.len() as u64).sum();
    if total > limits.per_request {
        return Err(format!(
            "The files are {} together; at most {} can be sent at once",
            size_text(total),
            size_text(limits.per_request)
        ));
    }
    let mut received = Vec::with_capacity(contents.len());
    for (f, bytes) in files.into_iter().zip(contents) {
        let name = clean_name(&f.name);
        if name.is_empty() {
            return Err("A file has no name".into());
        }
        if bytes.is_empty() {
            return Err(format!("{name} is empty"));
        }
        let size = bytes.len() as u64;
        if size > limits.per_file {
            return Err(format!("{name} is {}; files can be at most {}", size_text(size), size_text(limits.per_file)));
        }
        f.mime = file_type(&name, &bytes)?.to_string();
        f.name = name;
        f.size = size;
        f.sha256 = sha256_hex(&bytes);
        received.push(FileContent { sha256: f.sha256.clone(), bytes });
    }
    Ok(received)
}

/// The engine's check of what describes a file (the contents were checked
/// by the backend that received them).
pub(crate) fn check_described(name: &str, mime: &str, size: u64, sha256: &str) -> Result<(), String> {
    if name.is_empty() || clean_name(name) != name {
        return Err("A document needs a plain file name".into());
    }
    if mime_of(&extension(name)) != Some(mime) {
        return Err(format!("{name}: only {TYPES_HINT} files can be attached"));
    }
    if size == 0 {
        return Err(format!("{name} is empty"));
    }
    if sha256.len() != 64 || !sha256.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
        return Err(format!("{name} did not arrive (no fingerprint of its contents)"));
    }
    Ok(())
}

/// The documents of an application: at most [`MAX_FILES`], with a CV when
/// the job asks for one.
pub(crate) fn check_application_files(documents: &[NewFile], resume_required: bool) -> Result<(), String> {
    if documents.len() > MAX_FILES {
        return Err(format!("Please send at most {MAX_FILES} documents"));
    }
    if resume_required && !documents.iter().any(|d| d.category == DocCategory::Resume) {
        return Err("Please attach your CV (résumé)".into());
    }
    Ok(())
}

// ───────────────────────────── who sees what ─────────────────────────────

/// Can documents be attached to records of this kind?
pub fn attachable(kind: EntityKind) -> bool {
    !matches!(kind, EntityKind::Attachment | EntityKind::Comment)
}

/// May `user` see (list and download) this document? Whoever may see its
/// record, with exceptions for what is private: documents on an employee
/// only HR, managers and the employee; on time off and expenses only HR,
/// managers (finance too for expenses) and whoever attached them; on an
/// invoice only finance and sales.
pub fn may_see_attachment(user: &User, a: &Attachment) -> bool {
    attachment_seen(user, a, user.role.sees(a.record_kind))
}

/// [`may_see_attachment`], for a user who may open the record's kind
/// (`sees`): through their role, or self-service.
fn attachment_seen(user: &User, a: &Attachment, sees: bool) -> bool {
    use EntityKind as E;
    let role = user.role;
    if !sees {
        return false;
    }
    let attached_it = !a.uploaded_by.is_empty() && a.uploaded_by == user.username;
    match a.record_kind {
        E::Employee => attached_it || role.manages_people() || user.employee_id == Some(a.record_id),
        E::LeaveRequest => attached_it || role.manages_people(),
        E::ExpenseClaim => attached_it || role.manages_people() || role.can(Module::Finance),
        E::Invoice => role.can(Module::Finance) || role.can(Module::Sales),
        _ => true,
    }
}

/// May `user` delete this document? Whoever attached it, administrators, and
/// whoever works with its record; documents on people only HR and managers.
pub fn may_remove_attachment(user: &User, a: &Attachment) -> bool {
    attachment_removable(user, a, user.role.sees(a.record_kind))
}

/// [`may_remove_attachment`], for a user who may open the record's kind
/// (`sees`): through their role, or self-service.
fn attachment_removable(user: &User, a: &Attachment, sees: bool) -> bool {
    use EntityKind as E;
    if !attachment_seen(user, a, sees) {
        return false;
    }
    let attached_it = !a.uploaded_by.is_empty() && a.uploaded_by == user.username;
    attached_it
        || user.role == Role::Admin
        || match a.record_kind {
            E::Employee | E::LeaveRequest | E::ExpenseClaim | E::Training | E::Employment | E::Termination => user.role.manages_people(),
            _ => true,
        }
}

impl Database {
    /// Why a document stays with the books, if it does: it belongs to a
    /// posted invoice, bill or journal entry, a payment, or an expense claim
    /// that was paid. The record says what it is (in the words of the
    /// refusal).
    pub fn document_kept_because(&self, a: &Attachment) -> Option<String> {
        use EntityKind as E;
        let id = a.record_id;
        match a.record_kind {
            E::Invoice => self.get::<Invoice>(id).filter(|i| i.status != InvoiceStatus::Draft).map(|i| format!("posted invoice {}", i.number)),
            E::Bill => self.get::<Bill>(id).filter(|b| b.status != InvoiceStatus::Draft).map(|b| format!("posted bill {}", b.number)),
            E::JournalEntry => self.get::<JournalEntry>(id).filter(|j| j.status != DocStatus::Draft).map(|j| format!("posted journal entry {}", j.number)),
            E::Payment => self.get::<Payment>(id).map(|p| format!("payment {}", p.number)),
            E::ExpenseClaim => self.get::<ExpenseClaim>(id).filter(|c| !c.paid_on.is_empty()).map(|c| format!("expense claim {}, paid on {}", c.number, c.paid_on)),
            _ => None,
        }
    }

    /// May `user` delete this document (the same rules as the engine)?
    pub fn may_delete_document(&self, user: &User, a: &Attachment) -> bool {
        self.may_remove_document(user, a)
            && (self.document_kept_because(a).is_none() || (user.role == Role::Admin && self.settings.admins_delete_posted_documents))
    }

    /// May `user` delete this document, leaving aside whether it is kept
    /// with the books? As [`may_remove_attachment`] says, with self-service.
    pub(crate) fn may_remove_document(&self, user: &User, a: &Attachment) -> bool {
        attachment_removable(user, a, self.user_sees(user, a.record_kind))
    }

    /// The documents of a record, newest first.
    pub fn attachments_for(&self, kind: EntityKind, id: Id) -> Vec<&Attachment> {
        let mut v: Vec<&Attachment> = self.attachments.iter().filter(|a| a.record_kind == kind && a.record_id == id).collect();
        v.reverse();
        v
    }

    /// May `user` attach documents to this record?
    pub fn may_attach(&self, user: &User, kind: EntityKind, id: Id) -> bool {
        self.check_attach(user, kind, id).is_ok()
    }

    pub(crate) fn check_attach(&self, user: &User, kind: EntityKind, id: Id) -> Result<(), String> {
        use EntityKind as E;
        if !attachable(kind) {
            return Err("Documents cannot be attached here".into());
        }
        if !with_record(self, kind, id) {
            return Err("The record for this document no longer exists".into());
        }
        let role = user.role;
        let own = |employee: Option<Id>| employee.is_some() && employee == user.employee_id;
        // Managers: only for the people of their team.
        let sight = self.sight(user);
        let people = |employee: Option<Id>| own(employee) || (role.manages_people() && sight.private(employee));
        let allowed = self.user_sees(user, kind)
            && match kind {
                E::Employee => people(Some(id)),
                E::LeaveRequest => self.get::<LeaveRequest>(id).is_some_and(|l| people(l.employee_id)),
                E::Training => self.get::<Training>(id).is_some_and(|t| people(t.employee_id)),
                E::Employment => self.get::<Employment>(id).is_some_and(|x| role.manages_people() && sight.private(x.employee_id)),
                E::Termination => self.get::<Termination>(id).is_some_and(|x| role.manages_people() && sight.private(x.employee_id)),
                E::ExpenseClaim => self.get::<ExpenseClaim>(id).is_some_and(|c| own(c.employee_id) || (role.manages_people() && sight.expense(c.employee_id))),
                E::Invoice => role.can(Module::Finance) || role.can(Module::Sales),
                _ => true,
            };
        if allowed {
            Ok(())
        } else {
            Err(format!("Your role ({}) cannot attach documents to this record", user.role))
        }
    }

    /// Record a received file as a document of a record.
    pub(crate) fn attach(&mut self, ctx: &Ctx, kind: EntityKind, id: Id, f: NewFile) -> Result<Id, String> {
        self.insert(Attachment {
            record_kind: kind,
            record_id: id,
            name: f.name,
            mime: f.mime,
            size: f.size,
            sha256: f.sha256,
            category: f.category,
            uploaded_on: ctx.today.clone(),
            uploaded_by: ctx.user.clone(),
            ..Default::default()
        })
    }

    /// The document `id` for `user` to download, if they may.
    pub fn attachment_for(&self, user: &User, id: Id) -> Result<&Attachment, String> {
        let a = self.get::<Attachment>(id).ok_or("This document no longer exists")?;
        if self.may_see_document(user, a) {
            Ok(a)
        } else {
            Err(format!("Your role ({}) cannot open this document", user.role))
        }
    }

    /// May `user` see (list and download) this document? As
    /// [`may_see_attachment`] says, and documents of people only for whom
    /// may see the person's private details or expense claims: a manager
    /// those of their team.
    pub fn may_see_document(&self, user: &User, a: &Attachment) -> bool {
        self.sees_document(user, &self.sight(user), a)
    }

    pub(crate) fn sees_document(&self, user: &User, sight: &Sight, a: &Attachment) -> bool {
        use EntityKind as E;
        // Customer portal accounts: documents attached to records are internal.
        if user.role == Role::Customer || !attachment_seen(user, a, self.user_sees(user, a.record_kind)) {
            return false;
        }
        let attached_it = !a.uploaded_by.is_empty() && a.uploaded_by == user.username;
        attached_it
            || match a.record_kind {
                E::Employee => sight.private(Some(a.record_id)),
                E::LeaveRequest => self.get::<LeaveRequest>(a.record_id).is_none_or(|l| sight.private(l.employee_id)),
                E::Training => self.get::<Training>(a.record_id).is_none_or(|t| sight.private(t.employee_id)),
                E::Employment => self.get::<Employment>(a.record_id).is_none_or(|x| sight.private(x.employee_id)),
                E::Termination => self.get::<Termination>(a.record_id).is_none_or(|x| sight.private(x.employee_id)),
                E::ExpenseClaim => self.get::<ExpenseClaim>(a.record_id).is_none_or(|c| sight.expense(c.employee_id)),
                // Self-service: of payslips, only one's own.
                E::Payslip => sight.sees_pay() || self.get::<Payslip>(a.record_id).is_some_and(|p| p.employee_id.is_some() && p.employee_id == user.employee_id),
                _ => true,
            }
    }
}

fn with_record(db: &Database, kind: EntityKind, id: Id) -> bool {
    crate::records::with_type!(kind, T => db.get::<T>(id).is_some())
}

/// The fingerprints of contents that no document uses any more after the
/// command that returned `before`: their contents are deleted with it.
pub fn released_files(before: &Before, now: &Database) -> Vec<String> {
    let view = before.view(now);
    let diff = view.diff::<Attachment>();
    let mut gone: HashSet<&str> = HashSet::new();
    for (i, old) in &diff.changed {
        if let Some(old) = old {
            if now.attachments.get(*i).is_none_or(|a| a.sha256 != old.sha256) {
                gone.insert(old.sha256.as_str());
            }
        }
    }
    for id in &diff.removed {
        if let Some(old) = view.get::<Attachment>(*id) {
            gone.insert(old.sha256.as_str());
        }
    }
    if gone.is_empty() {
        return Vec::new();
    }
    let used: HashSet<&str> = now.attachments.iter().map(|a| a.sha256.as_str()).collect();
    let mut out: Vec<String> = gone.into_iter().filter(|s| !s.is_empty() && !used.contains(s)).map(str::to_string).collect();
    out.sort();
    out
}

// ───────────────────────────── base64 ─────────────────────────────

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Contents as base64 text (how they travel inside JSON).
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let at = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (at(0) << 16) | (at(1) << 8) | at(2);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(B64[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Contents from base64 text (also the URL-safe alphabet; spaces and line
/// breaks are ignored).
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err("A file did not arrive intact. Choose it again and send once more".into()),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PDF: &[u8] = b"%PDF-1.4\n1 0 obj << >> endobj\n%%EOF\n";

    fn upload(name: &str, category: DocCategory) -> NewFile {
        NewFile { name: name.into(), category, ..Default::default() }
    }

    #[test]
    fn base64_round_trips() {
        for n in 0..70usize {
            let bytes: Vec<u8> = (0..n).map(|i| (i * 37 % 256) as u8).collect();
            let text = base64_encode(&bytes);
            assert_eq!(text.len() % 4, 0);
            assert_eq!(base64_decode(&text).unwrap(), bytes, "{n} bytes");
        }
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
        assert_eq!(base64_decode("TW\nE=").unwrap(), b"Ma");
        assert!(base64_decode("TW*=").is_err());
    }

    #[test]
    fn types_are_recognised_by_their_contents() {
        assert_eq!(file_type("cv.pdf", PDF).unwrap(), "application/pdf");
        assert_eq!(file_type("CV.PDF", PDF).unwrap(), "application/pdf");
        assert_eq!(file_type("photo.jpeg", &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]).unwrap(), "image/jpeg");
        assert_eq!(file_type("scan.png", &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]).unwrap(), "image/png");
        assert_eq!(file_type("letter.txt", "Dear team,\nI apply.\n".as_bytes()).unwrap(), "text/plain");
        assert_eq!(file_type("letter.rtf", b"{\\rtf1\\ansi Hello}").unwrap(), "application/rtf");
        let mut odt = b"PK\x03\x04".to_vec();
        odt.extend_from_slice(&[0; 26]);
        odt.extend_from_slice(b"mimetypeapplication/vnd.oasis.opendocument.text");
        assert_eq!(file_type("cv.odt", &odt).unwrap(), "application/vnd.oasis.opendocument.text");
        let docx = b"PK\x03\x04....[Content_Types].xml....word/document.xml".to_vec();
        assert!(file_type("cv.docx", &docx).is_ok());
        // A name is not enough: the contents decide.
        assert!(file_type("cv.pdf", b"<html><script>alert(1)</script></html>").is_err());
        assert!(file_type("cv.txt", b"<svg onload=alert(1)>").is_err(), "markup is no plain text");
        assert!(file_type("cv.pdf", &[0xFF, 0xD8, 0xFF, 0xE0]).is_err(), "a picture called PDF");
        assert!(file_type("page.html", b"Hello").is_err());
        assert!(file_type("logo.svg", b"<svg/>").is_err());
        assert!(file_type("run.exe", b"MZ\x90\x00").is_err());
        assert!(file_type("cv", PDF).is_err(), "no extension");
        assert!(file_type("data.txt", &[0, 1, 2, 3]).is_err(), "binary is no text");
        let cii = b"<?xml version=\"1.0\"?><rsm:CrossIndustryInvoice xmlns:rsm=\"urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100\"/>";
        assert_eq!(file_type("invoice.xml", cii).unwrap(), "application/xml");
        assert!(file_type("page.xml", b"<?xml version=\"1.0\"?><html><script>alert(1)</script></html>").is_err(), "only e-invoices");
        assert!(file_type("bomb.xml", b"<!DOCTYPE x [<!ENTITY a \"b\">]><CrossIndustryInvoice/>").is_err());
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("C:\\Users\\anna\\My CV.pdf"), "My CV.pdf");
        assert_eq!(clean_name("cv\u{202E}fdp.exe"), "cvfdp.exe");
        assert_eq!(clean_name("  ..hidden.pdf. "), "hidden.pdf");
        assert_eq!(clean_name("a<b>c:d\"e|f?g*h\n.pdf"), "abcdefgh.pdf");
        let long = format!("{}.pdf", "x".repeat(500));
        let short = clean_name(&long);
        assert_eq!(short.chars().count(), MAX_NAME);
        assert!(short.ends_with(".pdf"));
        assert_eq!(clean_name("/"), "");
    }

    #[test]
    fn received_files_are_checked_and_described_from_their_contents() {
        let limits = FileLimits { per_file: 100, per_request: 150 };
        let mut cmd = Command::Attach { kind: EntityKind::Customer, id: 1, file: upload("../offer.pdf", DocCategory::Contract) };
        // What the sender claims is replaced by what the contents show.
        if let Command::Attach { file, .. } = &mut cmd {
            file.size = 1;
            file.mime = "text/html".into();
            file.sha256 = "0".repeat(64);
        }
        let got = receive_files(&mut cmd, vec![PDF.to_vec()], &limits).unwrap();
        let Command::Attach { file, .. } = &cmd else { unreachable!() };
        assert_eq!((file.name.as_str(), file.mime.as_str(), file.size), ("offer.pdf", "application/pdf", PDF.len() as u64));
        assert_eq!(file.sha256, sha256_hex(PDF));
        assert_eq!(got, vec![FileContent { sha256: sha256_hex(PDF), bytes: PDF.to_vec() }]);

        let attach = |name: &str| Command::Attach { kind: EntityKind::Customer, id: 1, file: upload(name, DocCategory::Other) };
        assert!(receive_files(&mut attach("a.pdf"), vec![], &limits).is_err(), "the contents are missing");
        assert!(receive_files(&mut attach("a.pdf"), vec![PDF.to_vec(), PDF.to_vec()], &limits).is_err(), "more contents than files");
        assert!(receive_files(&mut attach("a.pdf"), vec![Vec::new()], &limits).is_err(), "empty");
        let big = [PDF, &[b' '; 100][..]].concat();
        let e = receive_files(&mut attach("a.pdf"), vec![big], &limits).unwrap_err();
        assert!(e.contains("at most"), "{e}");
        assert!(receive_files(&mut attach("a.html"), vec![PDF.to_vec()], &limits).is_err());
        let mut apply = Command::Apply {
            job_id: 1,
            first_name: String::new(),
            last_name: String::new(),
            email: String::new(),
            phone: String::new(),
            linkedin: String::new(),
            notes: String::new(),
            cover_letter: String::new(),
            answers: Vec::new(),
            consent: true,
            documents: vec![upload("cv.pdf", DocCategory::Resume), upload("b.pdf", DocCategory::Certificate), upload("c.pdf", DocCategory::Other)],
            expected_salary: 0.0,
            notice_period: String::new(),
            available_from: String::new(),
        };
        let e = receive_files(&mut apply, vec![PDF.to_vec(), PDF.to_vec(), [PDF, &[b' '; 60][..]].concat()], &limits).unwrap_err();
        assert!(e.contains("together"), "{e}");
        // Commands without files take none.
        assert!(receive_files(&mut Command::RunMrp, vec![PDF.to_vec()], &limits).is_err());
        assert!(receive_files(&mut Command::RunMrp, vec![], &limits).unwrap().is_empty());
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(size_text(10 * MB), "10 MB");
        assert_eq!(size_text(2 * MB + MB / 2), "2.5 MB");
        assert_eq!(size_text(1500), "2 KB");
        assert_eq!(size_text(12), "12 bytes");
        assert_eq!(FileLimits::default().hint(), "PDF, DOC, DOCX, ODT, RTF, TXT, JPG, PNG or e-invoice XML, up to 10 MB each and 25 MB in total");
    }
}
