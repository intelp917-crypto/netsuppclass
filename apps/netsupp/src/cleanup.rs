//! Remove what this program wrote about one computer, when the person
//! uninstalling it asked for that (`REMOVEDATA=1`).
//!
//! An uninstall keeps the data by default: `settings.json`, the audit trail and
//! the database are the record of a class, and an installer has no right to
//! throw them away. This module is the one deliberate exception. It removes
//! only the files and folders this program makes, only inside the folder it was
//! given, and it leaves everything else — the folder itself stays when
//! something the program did not write is still in it.

use std::fs;
use std::path::Path;

/// The files the program writes into its data folder.
const FILES: &[&str] = &[
    "settings.json",
    "console.db",
    "console.db-wal",
    "console.db-shm",
    "audit.jsonl",
    "identity.dpapi",
    "asks.queue",
    "netsupp.log",
    "console.log",
    "agent.log",
    "netsupp.pid",
    "ui.pid",
    "reader.port",
];

/// The folders the program writes into its data folder.
const FOLDERS: &[&str] = &["received", "lessons", "assignments"];

/// What one cleanup removed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Removed {
    pub files: usize,
    pub folders: usize,
    /// True when nothing the program did not write was left behind.
    pub folder_gone: bool,
}

/// Remove the program's own files from `data_dir`.
pub fn remove(data_dir: &Path) -> std::io::Result<Removed> {
    // The console and the agent keep their database, WAL and audit file open.
    // Deleting them underneath a running class corrupts the very data a
    // cleanup is supposed to remove safely.
    for name in ["netsupp.pid", "ui.pid"] {
        let path = data_dir.join(name);
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(pid) = text.trim().parse::<u32>() else {
            continue;
        };
        if netsupp_win::process_is_running(pid) {
            return Err(std::io::Error::other(format!(
                "NetSupp is still running (pid {pid}); close it before cleanup"
            )));
        }
    }
    let mut removed = Removed::default();
    for name in FILES {
        let path = data_dir.join(name);
        if path.is_file() {
            fs::remove_file(&path)?;
            removed.files += 1;
        }
    }
    for name in FOLDERS {
        let path = data_dir.join(name);
        if path.is_dir() {
            fs::remove_dir_all(&path)?;
            removed.folders += 1;
        }
    }
    if data_dir.is_dir() && fs::read_dir(data_dir)?.next().is_none() {
        fs::remove_dir(data_dir)?;
        removed.folder_gone = true;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("netsupp-cleanup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    #[test]
    fn it_removes_the_program_files_and_folders() {
        let dir = scratch("own");
        fs::write(dir.join("settings.json"), "{}").unwrap();
        fs::write(dir.join("audit.jsonl"), "").unwrap();
        fs::create_dir_all(dir.join("lessons")).unwrap();
        fs::write(dir.join("lessons/1.txt"), "درس").unwrap();

        let removed = remove(&dir).expect("a cleanup");

        assert_eq!(removed.files, 2);
        assert_eq!(removed.folders, 1);
        assert!(removed.folder_gone, "nothing else was in it");
        assert!(!dir.exists());
    }

    #[test]
    fn it_leaves_a_file_it_did_not_write() {
        let dir = scratch("other");
        fs::write(dir.join("settings.json"), "{}").unwrap();
        fs::write(dir.join("notes-for-the-teacher.txt"), "نگه دار").unwrap();

        let removed = remove(&dir).expect("a cleanup");

        assert_eq!(removed.files, 1);
        assert!(!removed.folder_gone);
        assert!(dir.join("notes-for-the-teacher.txt").exists());
        assert!(!dir.join("settings.json").exists(), "its own file is gone");
    }

    #[test]
    fn a_folder_that_is_not_there_is_not_an_error() {
        let dir = std::env::temp_dir().join("netsupp-cleanup-missing-none");
        let _ = fs::remove_dir_all(&dir);
        let removed = remove(&dir).expect("a cleanup");
        assert_eq!(removed, Removed::default());
    }

    #[cfg(windows)]
    #[test]
    fn a_running_process_blocks_cleanup() {
        let dir = scratch("running");
        fs::write(dir.join("netsupp.pid"), std::process::id().to_string()).unwrap();
        fs::write(dir.join("settings.json"), "{}").unwrap();
        let error = remove(&dir).expect_err("a live pid must be refused");
        assert!(error.to_string().contains("still running"));
        assert!(dir.join("settings.json").exists());
    }
}
