//! The teacher's running PDF share.
//!
//! A share is not a one-shot message: it stays on until the teacher ends it,
//! and every device that becomes ready after it started — a laptop opened five
//! minutes late, a machine that reconnected — is caught up with the same file
//! and the same page. The console window calls `catch_up` with each state poll,
//! so a late device is served within a second of appearing online.
//!
//! A file is sent once per device per share; a page or a lock change is a
//! small command and is sent to everyone still behind.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use netsupp_classroom::ConsoleHandle;

#[derive(Clone)]
struct Share {
    path: PathBuf,
    name: String,
    page: u32,
    locked: bool,
    /// Raised only when the file itself changes.
    file_generation: u64,
    /// Raised on every page or lock change.
    sync_generation: u64,
}

#[derive(Default, Clone, Copy)]
struct Delivered {
    file: u64,
    sync: u64,
}

static SHARE: OnceLock<Mutex<Option<Share>>> = OnceLock::new();
static DELIVERED: OnceLock<Mutex<HashMap<String, Delivered>>> = OnceLock::new();
/// Who was online on the last poll. A device that comes back after being
/// offline is a fresh reader and gets the share again, even if it received
/// the file earlier in the day.
static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn share_slot() -> &'static Mutex<Option<Share>> {
    SHARE.get_or_init(|| Mutex::new(None))
}

fn delivered_slot() -> &'static Mutex<HashMap<String, Delivered>> {
    DELIVERED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn seen_slot() -> &'static Mutex<HashSet<String>> {
    SEEN.get_or_init(|| Mutex::new(HashSet::new()))
}

/// `page=3;lock=1;file=درس.pdf` — the small text a `pdf` command carries.
fn command_text(share: &Share) -> String {
    format!(
        "page={};lock={};file={}",
        share.page, share.locked as u8, share.name
    )
}

fn online(handle: &ConsoleHandle) -> Result<Vec<String>, String> {
    Ok(handle
        .state
        .lock()
        .map_err(|_| "the classroom state is damaged".to_string())?
        .snapshot()
        .into_iter()
        .filter(|device| device.online)
        .map(|device| device.id)
        .collect())
}

/// Give one device whatever it is behind on. The bookkeeping is per device, so
/// a page change never re-sends the file.
fn deliver(handle: &ConsoleHandle, device: &str, share: &Share, text: &str) -> Result<(), String> {
    let mut sent = delivered_slot()
        .lock()
        .map_err(|_| "the delivery book is damaged".to_string())?;
    let entry = sent.entry(device.to_string()).or_default();
    if entry.file < share.file_generation {
        handle
            .send_file_to(device, &share.path)
            .map_err(|err| err.to_string())?;
        entry.file = share.file_generation;
    }
    if entry.sync < share.sync_generation {
        handle
            .send_command(device, "pdf", text)
            .map_err(|err| err.to_string())?;
        entry.sync = share.sync_generation;
    }
    Ok(())
}

/// Start or move the share: the file is sent to every online device once, and
/// every device is told the page and the mode.
pub fn share(
    handle: &ConsoleHandle,
    path: &Path,
    name: &str,
    page: u32,
    locked: bool,
) -> Result<usize, String> {
    let devices = online(handle)?;
    if devices.is_empty() {
        // Do not leave a share recorded with nobody to receive it: the window
        // would show a share that never reached a student.
        return Err("no student is online".to_string());
    }
    let current = {
        let mut slot = share_slot()
            .lock()
            .map_err(|_| "the share state is damaged".to_string())?;
        let same_file = slot.as_ref().map(|held| held.path == path).unwrap_or(false);
        let file_generation = slot.as_ref().map(|held| held.file_generation).unwrap_or(0)
            + if same_file { 0 } else { 1 };
        let sync_generation = slot.as_ref().map(|held| held.sync_generation).unwrap_or(0) + 1;
        let current = Share {
            path: path.to_path_buf(),
            name: name.to_string(),
            page: page.max(1),
            locked,
            file_generation,
            sync_generation,
        };
        *slot = Some(current.clone());
        current
    };
    let text = command_text(&current);
    let mut reached = 0;
    if let Ok(mut seen) = seen_slot().lock() {
        seen.clear();
        seen.extend(devices.iter().cloned());
    }
    for device in devices {
        if deliver(handle, &device, &current, &text).is_ok() {
            reached += 1;
        }
    }
    if reached == 0 {
        if let Ok(mut slot) = share_slot().lock() {
            *slot = None;
        }
        if let Ok(mut book) = delivered_slot().lock() {
            book.clear();
        }
        return Err("the pdf could not be sent to anyone".to_string());
    }
    Ok(reached)
}

/// Every poll: bring online devices up to the share they missed. A device that
/// joins after the share started is the whole point of this function.
pub fn catch_up(handle: &ConsoleHandle) {
    let Some((share, text)) = current() else {
        return;
    };
    let Ok(devices) = online(handle) else {
        return;
    };
    // A device that appeared since the last poll (a new laptop, or one that
    // was offline and came back) starts from nothing and gets the file again.
    let fresh: Vec<String> = {
        let Ok(mut seen) = seen_slot().lock() else {
            return;
        };
        let fresh = devices
            .iter()
            .filter(|device| seen.insert((*device).clone()))
            .cloned()
            .collect();
        seen.retain(|device| devices.contains(device));
        fresh
    };
    for device in &fresh {
        if let Ok(mut book) = delivered_slot().lock() {
            book.remove(device);
        }
    }
    for device in devices {
        let behind = {
            let Ok(book) = delivered_slot().lock() else {
                return;
            };
            match book.get(&device) {
                Some(entry) => {
                    entry.file < share.file_generation || entry.sync < share.sync_generation
                }
                None => true,
            }
        };
        if behind {
            let _ = deliver(handle, &device, &share, &text);
        }
    }
}

fn current() -> Option<(Share, String)> {
    let slot = share_slot().lock().ok()?;
    let share = slot.as_ref()?;
    Some((share.clone(), command_text(share)))
}

/// End the share and tell everyone still connected. New devices get nothing.
pub fn stop(handle: &ConsoleHandle) -> Result<usize, String> {
    {
        let mut slot = share_slot()
            .lock()
            .map_err(|_| "the share state is damaged".to_string())?;
        *slot = None;
    }
    if let Ok(mut book) = delivered_slot().lock() {
        book.clear();
    }
    if let Ok(mut seen) = seen_slot().lock() {
        seen.clear();
    }
    let mut told = 0;
    for device in online(handle)? {
        if handle.send_command(&device, "pdf", "stop=1").is_ok() {
            told += 1;
        }
    }
    Ok(told)
}

#[cfg(test)]
mod tests {
    use super::{Share, command_text};
    use std::path::PathBuf;

    fn share(page: u32, locked: bool) -> Share {
        Share {
            path: PathBuf::from("C:/درس.pdf"),
            name: "درس.pdf".to_string(),
            page,
            locked,
            file_generation: 1,
            sync_generation: 1,
        }
    }

    #[test]
    fn the_command_names_page_lock_and_file() {
        assert_eq!(command_text(&share(4, true)), "page=4;lock=1;file=درس.pdf");
        assert_eq!(command_text(&share(2, false)), "page=2;lock=0;file=درس.pdf");
    }
}
