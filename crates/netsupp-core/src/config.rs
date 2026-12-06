//! What one computer remembers about itself: its role, its room and the
//! ports every computer in the room must agree on.
//!
//! The file is `settings.json` in the data folder. Writing it is the only thing
//! that survives a restart, and the room is a plain label: a report can count
//! the machines of one lab without keeping anything secret here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The two computers in the room have opposite jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Teacher,
    Student,
}

impl Role {
    pub const fn as_str(self) -> &'static str {
        match self {
            Role::Teacher => "teacher",
            Role::Student => "student",
        }
    }

    /// The Persian word the interface shows for this role.
    pub const fn fa(self) -> &'static str {
        match self {
            Role::Teacher => "معلم",
            Role::Student => "دانش‌آموز",
        }
    }
}

pub const DEFAULT_DISCOVERY_PORT: u16 = 47821;
pub const DEFAULT_CONTROL_PORT: u16 = 47822;
pub const DEFAULT_HTTP_PORT: u16 = 47830;
pub const SETTINGS_FILE: &str = "settings.json";

/// The folder the program writes into when nothing else is asked for.
///
/// A per-user folder needs no administrator, which is how a normal Windows
/// program is installed and run by a student account.
pub fn default_data_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("NetSupp");
    }
    std::env::temp_dir().join("NetSupp")
}

fn host_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "NetSupp".to_string())
}

/// Everything the program remembers about this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub data_dir: PathBuf,
    /// `None` until this computer chooses a role on its first run.
    pub role: Option<Role>,
    /// True once a student was accepted into a class, so it reconnects
    /// without the code on the next start.
    pub enrolled: bool,
    /// The teacher's key this student pinned on first contact. A different
    /// key is refused instead of silently becoming a new teacher.
    pub teacher_public_key: Option<String>,
    pub discovery_port: u16,
    pub control_port: u16,
    pub http_port: u16,
    pub display_name: String,
    /// The room or lab this computer belongs to; a plain label, optional.
    pub room: String,
    /// The address the teacher's console listens on. `None` is loopback, which
    /// is what one computer running both programs needs; a classroom sets the
    /// machine's own address so students on the network can reach it.
    pub listen_address: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            data_dir: default_data_dir(),
            role: None,
            enrolled: false,
            teacher_public_key: None,
            discovery_port: DEFAULT_DISCOVERY_PORT,
            control_port: DEFAULT_CONTROL_PORT,
            http_port: DEFAULT_HTTP_PORT,
            display_name: host_name(),
            room: String::new(),
            listen_address: None,
        }
    }
}

impl Settings {
    /// Settings placed in an explicit data folder (`--data-dir` or the installer).
    pub fn at(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            ..Self::default()
        }
    }

    pub fn path_in(data_dir: &Path) -> PathBuf {
        data_dir.join(SETTINGS_FILE)
    }

    /// Read the file; a missing file is a normal first run, not an error.
    pub fn load_or_default(path: &Path) -> Result<Self, SettingsError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(SettingsError::Io(err)),
        };
        Ok(serde_json::from_str(&text)?)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), SettingsError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        // A crash must leave either the old file or the new one, never a
        // half-written JSON document that the next start reads as defaults.
        let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
        std::fs::write(&temporary, text)?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&temporary)?;
        file.sync_all()?;
        drop(file);
        if let Err(err) = std::fs::rename(&temporary, path) {
            // Windows does not replace an existing file with rename. Removing
            // the old file after the new one is complete keeps the normal
            // crash window to "old or new", and this fallback only runs for
            // that platform rule.
            if matches!(
                err.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::AlreadyExists
            ) && path.exists()
            {
                std::fs::remove_file(path)?;
                std::fs::rename(&temporary, path)?;
            } else {
                let _ = std::fs::remove_file(&temporary);
                return Err(SettingsError::Io(err));
            }
        }
        Ok(())
    }

    pub fn save(&self) -> Result<(), SettingsError> {
        self.save_to(&Self::path_in(&self.data_dir))
    }
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("the settings file could not be read or written: {0}")]
    Io(#[from] std::io::Error),
    #[error("the settings file is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn temp_dir() -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("netsupp-settings-{}-{unique}", std::process::id()));
        // Windows reuses a process id, and a folder from an older run would
        // otherwise make this test read that run's file.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temp folder is writable");
        dir
    }

    #[test]
    fn a_missing_file_is_a_first_run() {
        let dir = temp_dir();
        let settings = Settings::load_or_default(&Settings::path_in(&dir)).expect("a first run");
        assert_eq!(settings.role, None);
        assert_eq!(settings.discovery_port, DEFAULT_DISCOVERY_PORT);
    }

    #[test]
    fn settings_round_trip_through_the_file() {
        let dir = temp_dir();
        let path = Settings::path_in(&dir);
        let mut settings = Settings::at(dir.clone());
        settings.role = Some(Role::Teacher);
        settings.save_to(&path).expect("a writable folder");
        let loaded = Settings::load_or_default(&path).expect("a saved file");
        assert_eq!(loaded, settings);
    }

    #[test]
    fn a_broken_file_is_reported_not_ignored() {
        let dir = temp_dir();
        let path = Settings::path_in(&dir);
        std::fs::write(&path, "{ not json").expect("a temp file is writable");
        assert!(matches!(
            Settings::load_or_default(&path),
            Err(SettingsError::Json(_))
        ));
    }

    #[test]
    fn the_role_has_one_english_and_one_persian_word() {
        assert_eq!(Role::Teacher.as_str(), "teacher");
        assert_eq!(Role::Teacher.fa(), "معلم");
        assert_eq!(Role::Student.as_str(), "student");
        assert_eq!(Role::Student.fa(), "دانش‌آموز");
    }
}
