//! One class assignment run and the student's «تکلیف را تمام کردم» hand-in (Phase 9B).
//!
//! The console owns the timer: it sends `AssignmentStart` with a run id and a
//! duration, and `AssignmentStop` when the teacher closes the run. The agent only
//! keeps the open run id so the tray item can send `AssignmentSubmit` with the
//! student's own clock. A run id of 0 means "no run open", the same convention the
//! interactive window uses for an unset id.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::mpsc::UnboundedSender;

static RUN: AtomicU64 = AtomicU64::new(0);
static SENDER: Mutex<Option<UnboundedSender<u64>>> = Mutex::new(None);

/// What the tray should say after a hand-in attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandIn {
    Sent,
    NoRun,
    NotConnected,
}

/// The session loop registers the channel that turns a press into a message.
pub fn set_sender(sender: Option<UnboundedSender<u64>>) {
    *SENDER.lock().expect("assignment sender lock") = sender;
}

pub fn start(run: u64, title: &str) {
    if run == 0 {
        return;
    }
    RUN.store(run, Ordering::Relaxed);
    crate::tray::set_assignment(Some(title.to_string()));
}

/// Close the run. A late stop for an older run never clears a newer one.
pub fn stop(run: u64) {
    if RUN.load(Ordering::Relaxed) == run {
        RUN.store(0, Ordering::Relaxed);
        crate::tray::set_assignment(None);
    }
}

pub fn is_open() -> bool {
    RUN.load(Ordering::Relaxed) != 0
}

/// Send the hand-in for the open run. The run is cleared on success so one press
/// cannot fill the console's list with duplicates; the console refuses a second
/// hand-in anyway, but the student should not see an error for their own click.
pub fn hand_in() -> HandIn {
    let run = RUN.load(Ordering::Relaxed);
    if run == 0 {
        return HandIn::NoRun;
    }
    let sender = SENDER
        .lock()
        .expect("assignment sender lock")
        .clone();
    let Some(sender) = sender else {
        return HandIn::NotConnected;
    };
    if sender.send(run).is_err() {
        return HandIn::NotConnected;
    }
    RUN.store(0, Ordering::Relaxed);
    crate::tray::set_assignment(None);
    HandIn::Sent
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The run and the sender are process-wide, so these tests take turns and
    /// clear both before they start; `cargo test` runs them on separate threads.
    static TESTS: Mutex<()> = Mutex::new(());

    fn reset() {
        set_sender(None);
        RUN.store(0, Ordering::Relaxed);
    }

    #[test]
    fn a_late_stop_does_not_clear_a_newer_run() {
        let _guard = TESTS.lock().expect("assignment test lock");
        reset();
        start(7, "درس اول");
        assert!(is_open());
        start(8, "درس دوم");
        stop(7);
        assert!(is_open(), "a stop for run 7 must leave run 8 open");
        stop(8);
        assert!(!is_open());
    }

    #[test]
    fn hand_in_needs_an_open_run_and_a_session() {
        let _guard = TESTS.lock().expect("assignment test lock");
        reset();
        assert_eq!(hand_in(), HandIn::NoRun);
        start(3, "تمرین");
        assert_eq!(hand_in(), HandIn::NotConnected);
        stop(3);
    }

    #[test]
    fn hand_in_sends_the_open_run_once() {
        let _guard = TESTS.lock().expect("assignment test lock");
        reset();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        set_sender(Some(tx));
        start(11, "تمرین حلقه");
        assert_eq!(hand_in(), HandIn::Sent);
        assert_eq!(rx.try_recv(), Ok(11));
        assert!(!is_open(), "the item disappears after the hand-in");
        assert_eq!(hand_in(), HandIn::NoRun);
        reset();
    }
}
