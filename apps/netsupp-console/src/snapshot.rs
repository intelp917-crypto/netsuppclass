//! Class snapshot: what every desk showed, at one moment, kept on disk.
//!
//! A teacher needs evidence, not a live grid: "at 10:32 this is what the class
//! had on screen". The console already holds a frame per device, but those
//! frames can be minutes old, so a snapshot asks each connected agent for a fresh
//! one, waits briefly, and writes what arrived.
//!
//! Deliberate choices:
//!
//! * **No new protocol message.** The snapshot reuses the existing watch command
//!   (`StartScreenWatch`) at one frame per second, which every agent already
//!   understands, then restores each device to the settings it had before.
//! * **A frame is only accepted if it is newer than the request.** The console
//!   compares the thumbnail version it saw before asking with the one it has
//!   when the wait ends, so an old frame is never passed off as this snapshot.
//! * **A device that does not answer is recorded, not hidden.** The index lists
//!   every target with `file: null` and a reason, so "18 of 20" is visible
//!   instead of being silently rounded up.
//! * **Everything lands in one folder**: the JPEGs plus `index.json`, under
//!   `<data_dir>/snapshots/<date>_<time>/`. Nothing is deleted, nothing is
//!   uploaded anywhere.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use netsupp_core::ids::DeviceId;
use serde::Serialize;

use crate::state::{AppState, WatchSettings};

/// Resolution and quality for a snapshot: better than the grid, one frame only.
pub const SNAPSHOT_SETTINGS: WatchSettings = WatchSettings {
    width: 1280,
    fps: 1,
    quality: 72,
};

/// How long to wait for the slowest device before writing what arrived.
pub const WAIT: Duration = Duration::from_millis(3500);
const POLL: Duration = Duration::from_millis(150);

#[derive(Debug, Serialize)]
pub struct SnapshotEntry {
    pub device: String,
    pub name: String,
    pub student: String,
    pub ip: String,
    pub os: String,
    /// The window that was in front, as the agent last reported it.
    pub foreground: String,
    /// File name inside the folder, when a frame arrived.
    pub file: Option<String>,
    pub bytes: usize,
    /// Why there is no frame, when there is none.
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SnapshotReport {
    pub folder: String,
    pub captured: usize,
    pub missing: usize,
    pub entries: Vec<SnapshotEntry>,
}

/// Ask every connected, approved device for a fresh frame and save the results.
pub async fn capture_class(state: &AppState) -> Result<SnapshotReport, String> {
    let views: Vec<_> = state
        .device_views()
        .into_iter()
        .filter(|d| d.authorized && d.connected)
        .collect();
    if views.is_empty() {
        return Err("No connected device to photograph".into());
    }

    let before = state.runtime_snapshot();
    let mut targets = Vec::new();
    for view in &views {
        let Ok(id) = DeviceId::from_hex(&view.id) else {
            continue;
        };
        let baseline = state.thumbnail(&id).map(|t| t.version).unwrap_or(0);
        let previous = before
            .get(&id)
            .map(|rt| (rt.watch, rt.watching))
            .unwrap_or((WatchSettings::GRID, false));
        state.request_watch(&id, SNAPSHOT_SETTINGS).await;
        targets.push((id, view.clone(), baseline, previous));
    }

    // Wait for every device that can still answer, not for the slowest one only.
    let deadline = Instant::now() + WAIT;
    loop {
        let pending = targets
            .iter()
            .any(|(id, _, baseline, _)| {
                state
                    .thumbnail(id)
                    .map(|t| t.version <= *baseline)
                    .unwrap_or(true)
            });
        if !pending || Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(POLL).await;
    }

    let created = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let folder = snapshot_folder(&state.config.data_dir, created);
    create_dir(&folder)?;

    let mut entries = Vec::new();
    for (index, (id, view, baseline, _)) in targets.iter().enumerate() {
        let current = state.thumbnail(id);
        let fresh = current
            .as_ref()
            .filter(|t| t.version > *baseline)
            .map(|t| t.bytes.clone());
        match fresh {
            Some(bytes) => {
                let file = format!("{:02}-{}.jpg", index + 1, safe_name(&view.name));
                let path = folder.join(&file);
                std::fs::write(&path, bytes.as_ref())
                    .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
                entries.push(SnapshotEntry {
                    device: view.id.clone(),
                    name: view.name.clone(),
                    student: view.student.clone(),
                    ip: view.ip.clone(),
                    os: view.os.clone(),
                    foreground: foreground_label(&view.foreground, &view.foreground_title),
                    file: Some(file),
                    bytes: bytes.len(),
                    note: None,
                });
            }
            None => entries.push(SnapshotEntry {
                device: view.id.clone(),
                name: view.name.clone(),
                student: view.student.clone(),
                ip: view.ip.clone(),
                os: view.os.clone(),
                foreground: foreground_label(&view.foreground, &view.foreground_title),
                file: None,
                bytes: 0,
                note: Some("no fresh frame within the wait".into()),
            }),
        }
    }

    let captured = entries.iter().filter(|e| e.file.is_some()).count();
    let report = SnapshotReport {
        folder: folder.display().to_string(),
        captured,
        missing: entries.len() - captured,
        entries,
    };

    let index = serde_json::json!({
        "created_unix": created,
        "folder": report.folder,
        "captured": report.captured,
        "missing": report.missing,
        "entries": report.entries,
    });
    std::fs::write(
        folder.join("index.json"),
        serde_json::to_vec_pretty(&index).unwrap_or_default(),
    )
    .map_err(|e| format!("Could not write the index: {e}"))?;

    // Put every device back the way it was: a device that was being watched
    // keeps its settings, anything else returns to the grid rate.
    for (id, _, _, previous) in &targets {
        let settings = if previous.1 { previous.0 } else { WatchSettings::GRID };
        state.request_watch(id, settings).await;
    }

    let summary = if report.missing == 0 {
        format!(
            "Snapshot: {} device{} saved to {}",
            report.captured,
            if report.captured == 1 { "" } else { "s" },
            report.folder
        )
    } else {
        format!(
            "Snapshot: {} saved, {} did not answer ({})",
            report.captured, report.missing, report.folder
        )
    };
    let _ = state.audit.append(
        "Console",
        netsupp_audit::AuditAction::SnapshotSaved,
        None,
        &summary,
    );
    state.toast(crate::state::ToastLevel::Success, &summary);

    Ok(report)
}

fn foreground_label(process: &str, title: &str) -> String {
    match (process.is_empty(), title.is_empty()) {
        (true, _) => String::new(),
        (false, true) => process.to_string(),
        (false, false) => format!("{process} — {title}"),
    }
}

/// `snapshots/2026-12-01_04-30-12`, in UTC so the folder name never depends on
/// the teacher's clock settings.
pub fn snapshot_folder(data_dir: &Path, unix: i64) -> PathBuf {
    let (year, month, day, hour, minute, second) = civil_from_unix(unix);
    data_dir.join("snapshots").join(format!(
        "{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}"
    ))
}

fn create_dir(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("Could not create {}: {e}", folder.display()))
}

/// Keep ASCII letters and digits; every run of anything else becomes one dash.
/// The result can never contain a path separator, a colon or a reserved name.
pub fn safe_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 40 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "device".to_string()
    } else {
        trimmed
    }
}

/// Unix seconds to a UTC civil date. (Howard Hinnant's `civil_from_days`, which
/// is exact for every date this product can produce and needs no dependency.)
pub fn civil_from_unix(unix: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = (yoe + era * 400) as i32;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    if month <= 2 {
        year += 1;
    }
    (
        year,
        month,
        day,
        (secs / 3600) as u32,
        ((secs % 3600) / 60) as u32,
        (secs % 60) as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_known_dates() {
        // 2026-12-01 00:00:00 UTC
        assert_eq!(civil_from_unix(1_796_083_200), (2026, 12, 1, 0, 0, 0));
        // The epoch itself.
        assert_eq!(civil_from_unix(0), (1970, 1, 1, 0, 0, 0));
        // A leap day.
        assert_eq!(civil_from_unix(1_709_164_800), (2024, 2, 29, 0, 0, 0));
    }

    #[test]
    fn folder_is_dated_and_inside_the_data_dir() {
        let folder = snapshot_folder(Path::new("C:\\data"), 1_796_083_200);
        let expected = Path::new("C:\\data")
            .join("snapshots")
            .join("2026-12-01_00-00-00");
        assert_eq!(folder, expected);
    }

    #[test]
    fn file_names_cannot_escape_the_folder() {
        assert_eq!(safe_name("Lab 1 - A/B:2"), "Lab-1-A-B-2");
        assert_eq!(safe_name("../../etc/passwd"), "etc-passwd");
        assert_eq!(safe_name("my_file (2)"), "my-file-2");
        assert_eq!(safe_name("   "), "device");
        assert_eq!(safe_name("رایانه"), "device");
        assert!(safe_name(&"x".repeat(200)).len() <= 40);
    }

    #[test]
    fn foreground_label_omits_missing_parts() {
        assert_eq!(foreground_label("", ""), "");
        assert_eq!(foreground_label("code", ""), "code");
        assert_eq!(foreground_label("code", "main.rs"), "code — main.rs");
    }
}
