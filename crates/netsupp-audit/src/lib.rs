//! Tamper-evident audit trail.
//!
//! Every administrative action (enrolment, monitoring, commands, policy changes,
//! authentication failures) is appended to a newline-delimited JSON file whose
//! entries are hash-chained:
//!
//! ```text
//! hash_n = SHA256(seq || ts || actor || action || device || detail || hash_{n-1})
//! ```
//!
//! Removing, reordering or editing an entry breaks the chain, which
//! [`verify_file`] reports with the first bad sequence number. This is *not* a
//! blockchain and does not stop a local administrator from deleting the whole
//! file; [`crate::AuditLog::latest_hash`] lets an external collector (or a
//! periodic export to the institution's server) anchor the head of the chain so
//! wholesale replacement is detectable too. The limitation is documented in
//! `docs/SECURITY_MODEL.md`.
//!
//! Keystrokes are never logged, and free-text details must never contain
//! passwords — the console only records command names and device ids.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("Audit log I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Audit log format error: {0}")]
    Format(String),
    #[error("The audit chain is broken (record {0})")]
    ChainBroken(u64),
}

pub type Result<T> = std::result::Result<T, AuditError>;

/// Actions recorded by the platform. Keeping this an enum (rather than free
/// strings) guarantees the UI can label every entry in Persian and makes the
/// audit trail queryable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditAction {
    ConsoleStarted,
    AgentStarted,
    AgentEnrolled,
    EnrollmentRejected,
    DeviceAuthorized,
    DeviceAutoAuthorized,
    DeviceBlocked,
    DeviceRemoved,
    AuthFailure,
    SessionOpened,
    SessionClosed,
    ScreenWatchStarted,
    ScreenWatchStopped,
    CommandIssued,
    CommandSucceeded,
    CommandFailed,
    MessageSent,
    ClassroomCreated,
    ClassroomDeleted,
    SettingChanged,
    DriverStatus,
    BroadcastStarted,
    BroadcastStopped,
    ControlStarted,
    ControlStopped,
    ControlRejected,
    ClipboardSynced,
    FileTransferStarted,
    FileTransferCompleted,
    FileTransferFailed,
    FileTransferPaused,
    PolicyViolation,
    InteractiveRequested,
    InteractiveReplied,
    TickerUpdated,
    SnapshotSaved,
    AssignmentStarted,
    AssignmentSubmitted,
    AssignmentRefused,
    AssignmentClosed,
    LessonStarted,
    LessonClosed,
    PolicyUpdated,
    PolicyRejected,
}

impl AuditAction {
    pub fn as_str(self) -> &'static str {
        match self {
            AuditAction::ConsoleStarted => "console_started",
            AuditAction::AgentStarted => "agent_started",
            AuditAction::AgentEnrolled => "agent_enrolled",
            AuditAction::EnrollmentRejected => "enrollment_rejected",
            AuditAction::DeviceAuthorized => "device_authorized",
            AuditAction::DeviceAutoAuthorized => "device_auto_authorized",
            AuditAction::DeviceBlocked => "device_blocked",
            AuditAction::DeviceRemoved => "device_removed",
            AuditAction::AuthFailure => "auth_failure",
            AuditAction::SessionOpened => "session_opened",
            AuditAction::SessionClosed => "session_closed",
            AuditAction::ScreenWatchStarted => "screen_watch_started",
            AuditAction::ScreenWatchStopped => "screen_watch_stopped",
            AuditAction::CommandIssued => "command_issued",
            AuditAction::CommandSucceeded => "command_succeeded",
            AuditAction::CommandFailed => "command_failed",
            AuditAction::MessageSent => "message_sent",
            AuditAction::ClassroomCreated => "classroom_created",
            AuditAction::ClassroomDeleted => "classroom_deleted",
            AuditAction::SettingChanged => "setting_changed",
            AuditAction::DriverStatus => "driver_status",
            AuditAction::BroadcastStarted => "broadcast_started",
            AuditAction::BroadcastStopped => "broadcast_stopped",
            AuditAction::ControlStarted => "control_started",
            AuditAction::ControlStopped => "control_stopped",
            AuditAction::ControlRejected => "control_rejected",
            AuditAction::ClipboardSynced => "clipboard_synced",
            AuditAction::FileTransferStarted => "file_transfer_started",
            AuditAction::FileTransferCompleted => "file_transfer_completed",
            AuditAction::FileTransferFailed => "file_transfer_failed",
            AuditAction::FileTransferPaused => "file_transfer_paused",
            AuditAction::PolicyViolation => "policy_violation",
            AuditAction::InteractiveRequested => "interactive_requested",
            AuditAction::InteractiveReplied => "interactive_replied",
            AuditAction::TickerUpdated => "ticker_updated",
            AuditAction::SnapshotSaved => "snapshot_saved",
            AuditAction::AssignmentStarted => "assignment_started",
            AuditAction::AssignmentSubmitted => "assignment_submitted",
            AuditAction::AssignmentRefused => "assignment_refused",
            AuditAction::AssignmentClosed => "assignment_closed",
            AuditAction::LessonStarted => "lesson_started",
            AuditAction::LessonClosed => "lesson_closed",
            AuditAction::PolicyUpdated => "policy_updated",
            AuditAction::PolicyRejected => "policy_rejected",
        }
    }

    pub fn label_fa(self) -> &'static str {
        match self {
            AuditAction::ConsoleStarted => "کنسول اجرا شد",
            AuditAction::AgentStarted => "عامل دانش‌آموز اجرا شد",
            AuditAction::AgentEnrolled => "دستگاه ثبت شد",
            AuditAction::EnrollmentRejected => "ثبت دستگاه رد شد",
            AuditAction::DeviceAuthorized => "دستگاه تأیید شد",
            AuditAction::DeviceAutoAuthorized => "دستگاه خودکار تأیید شد",
            AuditAction::DeviceBlocked => "دستگاه مسدود شد",
            AuditAction::DeviceRemoved => "دستگاه حذف شد",
            AuditAction::AuthFailure => "احراز هویت ناموفق بود",
            AuditAction::SessionOpened => "نشست باز شد",
            AuditAction::SessionClosed => "نشست بسته شد",
            AuditAction::ScreenWatchStarted => "نمایش صفحه آغاز شد",
            AuditAction::ScreenWatchStopped => "نمایش صفحه پایان یافت",
            AuditAction::CommandIssued => "فرمان صادر شد",
            AuditAction::CommandSucceeded => "فرمان به‌درستی اجرا شد",
            AuditAction::CommandFailed => "فرمان اجرا نشد",
            AuditAction::MessageSent => "پیام ارسال شد",
            AuditAction::ClassroomCreated => "کلاس ساخته شد",
            AuditAction::ClassroomDeleted => "کلاس حذف شد",
            AuditAction::SettingChanged => "تنظیم تغییر کرد",
            AuditAction::DriverStatus => "وضعیت درایور هسته",
            AuditAction::BroadcastStarted => "پخش آغاز شد",
            AuditAction::BroadcastStopped => "پخش پایان یافت",
            AuditAction::ControlStarted => "کنترل از راه دور آغاز شد",
            AuditAction::ControlStopped => "کنترل از راه دور پایان یافت",
            AuditAction::ControlRejected => "درخواست کنترل رد شد",
            AuditAction::ClipboardSynced => "کلیپ‌بورد هم‌گام شد",
            AuditAction::FileTransferStarted => "انتقال فایل آغاز شد",
            AuditAction::FileTransferCompleted => "انتقال فایل کامل شد",
            AuditAction::FileTransferFailed => "انتقال فایل ناموفق بود",
            AuditAction::FileTransferPaused => "انتقال فایل متوقف شد",
            AuditAction::PolicyViolation => "نقض سیاست دستگاه",
            AuditAction::InteractiveRequested => "تعامل کلاسی درخواست شد",
            AuditAction::InteractiveReplied => "دانش‌آموز به تعامل پاسخ داد",
            AuditAction::TickerUpdated => "نوار اطلاعیهٔ کلاس به‌روز شد",
            AuditAction::SnapshotSaved => "عکس گروهی کلاس ذخیره شد",
            AuditAction::AssignmentStarted => "تکلیف کلاسی شروع شد",
            AuditAction::AssignmentSubmitted => "دانش‌آموز تکلیف را تحویل داد",
            AuditAction::AssignmentRefused => "تحویل تکلیف رد شد",
            AuditAction::AssignmentClosed => "تکلیف کلاسی بسته شد",
            AuditAction::LessonStarted => "جلسهٔ درس شروع شد",
            AuditAction::LessonClosed => "جلسهٔ درس بسته شد",
            AuditAction::PolicyUpdated => "سیاست برنامه‌های ممنوع به‌روز شد",
            AuditAction::PolicyRejected => "سیاست امضانشده یا قدیمی رد شد",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub seq: u64,
    pub ts_unix: i64,
    pub actor: String,
    pub action: AuditAction,
    pub device_id: Option<String>,
    pub detail: String,
    pub prev_hash: String,
    pub hash: String,
}

impl AuditEntry {
    fn compute_hash(
        seq: u64,
        ts_unix: i64,
        actor: &str,
        action: AuditAction,
        device_id: Option<&str>,
        detail: &str,
        prev_hash: &str,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(seq.to_le_bytes());
        hasher.update(ts_unix.to_le_bytes());
        for field in [
            actor.as_bytes(),
            action.as_str().as_bytes(),
            device_id.unwrap_or("").as_bytes(),
            detail.as_bytes(),
            prev_hash.as_bytes(),
        ] {
            hasher.update((field.len() as u32).to_le_bytes());
            hasher.update(field);
        }
        let digest = hasher.finalize();
        let mut out = String::with_capacity(64);
        for byte in digest {
            out.push(char::from_digit((byte >> 4) as u32, 16).unwrap_or('0'));
            out.push(char::from_digit((byte & 0x0f) as u32, 16).unwrap_or('0'));
        }
        out
    }

    pub fn is_valid_chain_link(&self, previous: Option<&AuditEntry>) -> bool {
        let expected_prev = previous.map(|p| p.hash.clone()).unwrap_or_else(|| GENESIS_HASH.into());
        if self.prev_hash != expected_prev {
            return false;
        }
        let recomputed = Self::compute_hash(
            self.seq,
            self.ts_unix,
            &self.actor,
            self.action,
            self.device_id.as_deref(),
            &self.detail,
            &self.prev_hash,
        );
        self.hash == recomputed
    }
}

pub struct AuditLog {
    path: PathBuf,
    state: Mutex<ChainState>,
}

struct ChainState {
    file: File,
    seq: u64,
    prev_hash: String,
}

impl AuditLog {
    /// Open (or create) the audit file, resuming the existing chain.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let (seq, prev_hash) = match Self::tail(&path)? {
            Some((seq, hash)) => (seq + 1, hash),
            None => (1, GENESIS_HASH.to_string()),
        };
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self {
            path,
            state: Mutex::new(ChainState {
                file,
                seq,
                prev_hash,
            }),
        })
    }

    fn tail(path: &Path) -> Result<Option<(u64, String)>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let mut last: Option<AuditEntry> = None;
        for line in BufReader::new(file).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            last = Some(serde_json::from_str(&line).map_err(|e| AuditError::Format(e.to_string()))?);
        }
        Ok(last.map(|entry| (entry.seq, entry.hash)))
    }

    pub fn append(
        &self,
        actor: &str,
        action: AuditAction,
        device_id: Option<&str>,
        detail: &str,
    ) -> Result<AuditEntry> {
        let mut state = self.state.lock().expect("audit lock poisoned");
        let ts = netsupp_core::jalali::unix_seconds_now();
        let seq = state.seq;
        let hash = AuditEntry::compute_hash(
            seq,
            ts,
            actor,
            action,
            device_id,
            detail,
            &state.prev_hash,
        );
        let entry = AuditEntry {
            seq,
            ts_unix: ts,
            actor: actor.to_string(),
            action,
            device_id: device_id.map(|s| s.to_string()),
            detail: detail.to_string(),
            prev_hash: state.prev_hash.clone(),
            hash,
        };
        let mut line = serde_json::to_vec(&entry).map_err(|e| AuditError::Format(e.to_string()))?;
        line.push(b'\n');
        state.file.write_all(&line)?;
        state.file.flush()?;
        state.seq = seq + 1;
        state.prev_hash = entry.hash.clone();
        Ok(entry)
    }

    pub fn latest_hash(&self) -> String {
        self.state
            .lock()
            .expect("audit lock poisoned")
            .prev_hash
            .clone()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Most recent `limit` entries, newest first. Reading keeps the writer lock
    /// out only briefly; the file is small (dozens of entries per class hour).
    pub fn recent(&self, limit: usize) -> Result<Vec<AuditEntry>> {
        let all = read_all(&self.path)?;
        let mut out: Vec<AuditEntry> = all.into_iter().rev().take(limit).collect();
        out.reverse();
        Ok(out)
    }
}

pub fn read_all(path: &Path) -> Result<Vec<AuditEntry>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let mut entries = Vec::new();
    for line in BufReader::new(file).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        entries.push(
            serde_json::from_str::<AuditEntry>(&line).map_err(|e| AuditError::Format(e.to_string()))?,
        );
    }
    Ok(entries)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub entries: usize,
    pub ok: bool,
    pub first_bad_seq: Option<u64>,
    pub head_hash: String,
}

/// Recompute the whole chain and report the first inconsistency.
pub fn verify_file(path: &Path) -> Result<VerifyReport> {
    let entries = read_all(path)?;
    let mut previous: Option<AuditEntry> = None;
    for entry in &entries {
        if !entry.is_valid_chain_link(previous.as_ref()) {
            return Ok(VerifyReport {
                entries: entries.len(),
                ok: false,
                first_bad_seq: Some(entry.seq),
                head_hash: previous.map(|p| p.hash).unwrap_or_else(|| GENESIS_HASH.into()),
            });
        }
        previous = Some(entry.clone());
    }
    Ok(VerifyReport {
        entries: entries.len(),
        ok: true,
        first_bad_seq: None,
        head_hash: previous.map(|p| p.hash).unwrap_or_else(|| GENESIS_HASH.into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-audit-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("audit.jsonl")
    }

    #[test]
    fn appends_and_verifies_chain() {
        let path = temp_file("basic");
        let log = AuditLog::open(&path).unwrap();
        log.append("Teacher", AuditAction::ConsoleStarted, None, "startup")
            .unwrap();
        log.append(
            "Teacher",
            AuditAction::DeviceAuthorized,
            Some("aabbccdd00112233aabbccdd00112233"),
            "approved",
        )
        .unwrap();
        log.append("Teacher", AuditAction::CommandIssued, None, "Shutdown")
            .unwrap();

        let report = verify_file(&path).unwrap();
        assert!(report.ok);
        assert_eq!(report.entries, 3);
        assert_eq!(log.latest_hash(), report.head_hash);
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn resumes_chain_after_reopen() {
        let path = temp_file("resume");
        {
            let log = AuditLog::open(&path).unwrap();
            log.append("Teacher", AuditAction::ConsoleStarted, None, "")
                .unwrap();
        }
        let log = AuditLog::open(&path).unwrap();
        let entry = log
            .append("Teacher", AuditAction::SessionOpened, None, "")
            .unwrap();
        assert_eq!(entry.seq, 2);
        assert!(verify_file(&path).unwrap().ok);
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn detects_edited_entry() {
        let path = temp_file("tamper");
        let log = AuditLog::open(&path).unwrap();
        log.append("Teacher", AuditAction::DeviceAuthorized, None, "yes")
            .unwrap();
        log.append("Teacher", AuditAction::CommandIssued, None, "Shutdown")
            .unwrap();
        drop(log);

        let text = std::fs::read_to_string(&path).unwrap();
        let tampered = text.replacen("\"detail\":\"yes\"", "\"detail\":\"no\"", 1);
        std::fs::write(&path, tampered).unwrap();

        let report = verify_file(&path).unwrap();
        assert!(!report.ok);
        assert_eq!(report.first_bad_seq, Some(1));
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn detects_deleted_entry() {
        let path = temp_file("delete");
        let log = AuditLog::open(&path).unwrap();
        for i in 0..4 {
            log.append("Teacher", AuditAction::CommandIssued, None, &format!("cmd{i}"))
                .unwrap();
        }
        drop(log);
        let text = std::fs::read_to_string(&path).unwrap();
        let second = text.lines().nth(1).unwrap().to_string();
        std::fs::write(&path, text.replacen(&format!("{second}\n"), "", 1)).unwrap();
        let report = verify_file(&path).unwrap();
        assert!(!report.ok);
        assert_eq!(report.first_bad_seq, Some(3));
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn missing_file_is_empty_and_valid() {
        let path = temp_file("missing").with_file_name("nope.jsonl");
        let report = verify_file(&path).unwrap();
        assert!(report.ok);
        assert_eq!(report.entries, 0);
        assert_eq!(report.head_hash, GENESIS_HASH);
    }

    #[test]
    fn actions_have_persian_labels() {
        for action in [
            AuditAction::ConsoleStarted,
            AuditAction::CommandFailed,
            AuditAction::EnrollmentRejected,
            AuditAction::ControlStarted,
            AuditAction::ControlStopped,
            AuditAction::ClipboardSynced,
            AuditAction::PolicyViolation,
        ] {
            assert!(!action.label_fa().is_empty());
            assert!(!action.as_str().is_empty());
        }
    }

    #[test]
    fn control_entries_join_and_verify_the_existing_chain() {
        let path = temp_file("control");
        let log = AuditLog::open(&path).unwrap();
        log.append("Teacher", AuditAction::ControlStarted, Some("aabb"), "full control")
            .unwrap();
        log.append("Teacher", AuditAction::ControlStopped, Some("aabb"), "23 s")
            .unwrap();
        let report = verify_file(&path).unwrap();
        assert!(report.ok);
        assert_eq!(report.entries, 2);
        let back: AuditEntry = serde_json::from_str(
            &std::fs::read_to_string(&path)
                .unwrap()
                .lines()
                .next()
                .unwrap()
                .to_string(),
        )
        .unwrap();
        assert_eq!(back.action, AuditAction::ControlStarted);
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }
}
