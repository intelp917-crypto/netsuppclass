//! Help requests that wait on the student's own disk.
//!
//! A request is written when the teacher is not here (the tray icon is the real
//! caller) and leaves on the next join, so nothing is lost when the classroom
//! is away for a while. The file is one line per request; a request is text,
//! never a path, and a newline would split it into two, so it is removed.
//!
//! The queue is bounded: a machine that floods it would otherwise fill its
//! disk and refuse to start.

use std::path::{Path, PathBuf};

/// How many requests may wait before the oldest is dropped. A student asks for
/// help a few times, not a few thousand.
pub const MAX_WAITING: usize = 32;

pub const ASKS_FILE: &str = "asks.queue";

fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(ASKS_FILE)
}

/// Put one request in the queue. A request that is only spaces is refused:
/// the teacher would see an empty line and have nothing to act on.
pub fn enqueue(data_dir: &Path, text: &str) -> anyhow::Result<()> {
    let text = text.replace(['\n', '\r'], " ");
    let text = text.trim();
    if text.is_empty() {
        anyhow::bail!("an empty help request is not queued");
    }
    let path = path(data_dir);
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    if existing.lines().count() >= MAX_WAITING {
        anyhow::bail!("too many help requests are already waiting");
    }
    let mut text = text.to_string();
    text.push('\n');
    std::fs::create_dir_all(data_dir)?;
    std::fs::write(&path, existing + &text)?;
    Ok(())
}

/// Take every waiting request out of the queue, oldest first. The file is
/// removed after it is read, so a request is never sent twice.
pub fn take(data_dir: &Path) -> anyhow::Result<Vec<String>> {
    let path = path(data_dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    std::fs::remove_file(&path)?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

/// How many requests are waiting, for a window that wants to say so.
pub fn waiting(data_dir: &Path) -> usize {
    std::fs::read_to_string(path(data_dir))
        .map(|text| text.lines().filter(|line| !line.trim().is_empty()).count())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn temp_dir() -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("netsupp-asks-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp folder is writable");
        dir
    }

    #[test]
    fn a_request_waits_and_then_leaves_once() {
        let dir = temp_dir();
        enqueue(&dir, "پرینتر کار نمی‌کند").expect("a request");
        enqueue(&dir, "تصویر نمی‌آید").expect("a second request");
        assert_eq!(waiting(&dir), 2);
        let taken = take(&dir).expect("the queue");
        assert_eq!(taken, vec!["پرینتر کار نمی‌کند", "تصویر نمی‌آید"]);
        assert!(take(&dir).expect("an empty queue").is_empty());
        assert_eq!(waiting(&dir), 0);
    }

    #[test]
    fn an_empty_request_is_refused() {
        let dir = temp_dir();
        assert!(enqueue(&dir, "   ").is_err());
        assert_eq!(waiting(&dir), 0);
    }

    #[test]
    fn a_newline_in_a_request_cannot_split_it() {
        let dir = temp_dir();
        enqueue(&dir, "کمک\nدر تمرین").expect("a request");
        let taken = take(&dir).expect("the queue");
        assert_eq!(taken, vec!["کمک در تمرین"]);
    }

    #[test]
    fn the_queue_is_bounded() {
        let dir = temp_dir();
        for at in 1..=MAX_WAITING {
            enqueue(&dir, &format!("request {at}")).expect("a request");
        }
        assert!(enqueue(&dir, "one more").is_err());
        assert_eq!(waiting(&dir), MAX_WAITING);
        assert_eq!(take(&dir).expect("the queue").len(), MAX_WAITING);
    }
}
