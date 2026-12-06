//! The one channel between the tray and the session.
//!
//! The tray does not own a socket: it calls [`ask`], which writes the
//! request into `asks.queue` and, when the agent is connected, sends it
//! through the session's own writer queue. A request made while the teacher
//! is away waits on disk and leaves on the next join, so the tray and the
//! queue cannot disagree about what was sent.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc;

use netsupp_protocol::Message;

static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static SENDER: Mutex<Option<mpsc::Sender<Message>>> = Mutex::new(None);

/// The folder the agent already owns; the tray must not guess one.
pub fn set_data_dir(dir: PathBuf) {
    let mut held = DATA_DIR
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *held = Some(dir);
}

/// Bind the session's writer queue and send everything that waited.
pub fn install(sender: mpsc::Sender<Message>) -> anyhow::Result<usize> {
    {
        let mut held = SENDER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *held = Some(sender);
    }
    send_waiting()
}

/// The session is over: a request made now waits for the next join.
pub fn clear() {
    let mut held = SENDER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *held = None;
}

/// A help request from the tray: it waits on disk first, so a request is
/// never lost between the window and the session.
pub fn ask(text: &str) -> anyhow::Result<()> {
    let dir = data_dir()?;
    netsupp_classroom::asks::enqueue(&dir, text)?;
    // With no session the request simply stays in the queue; that is the
    // offline case, not an error.
    let _ = send_waiting();
    Ok(())
}

/// Send everything that waited, oldest first. A send that fails puts the
/// rest back in the queue, so a connection that drops mid-way loses
/// nothing.
pub fn send_waiting() -> anyhow::Result<usize> {
    let dir = data_dir()?;
    let sender = {
        let held = SENDER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        held.clone()
    };
    let Some(sender) = sender else {
        anyhow::bail!("the agent is not connected");
    };
    let texts = netsupp_classroom::asks::take(&dir)?;
    for (at, text) in texts.iter().enumerate() {
        if sender
            .send(Message::AskHelp { text: text.clone() })
            .is_err()
        {
            for rest in &texts[at..] {
                let _ = netsupp_classroom::asks::enqueue(&dir, rest);
            }
            anyhow::bail!("the student is no longer connected");
        }
    }
    Ok(texts.len())
}

fn data_dir() -> anyhow::Result<PathBuf> {
    let held = DATA_DIR
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    held.clone()
        .ok_or_else(|| anyhow::anyhow!("the data folder is not known yet"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn temp_dir() -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("netsupp-requests-{}-{unique}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temp folder is writable");
        dir
    }

    #[test]
    fn a_request_waits_until_the_agent_connects_then_leaves_once() {
        let dir = temp_dir();
        set_data_dir(dir.clone());
        clear();
        ask("اول").expect("a waiting request");
        ask("دوم").expect("a second waiting request");
        assert_eq!(netsupp_classroom::asks::waiting(&dir), 2);

        let (tx, rx) = mpsc::channel();
        install(tx).expect("the queue");
        assert_eq!(netsupp_classroom::asks::waiting(&dir), 0);
        assert_eq!(
            rx.try_recv(),
            Ok(Message::AskHelp {
                text: "اول".to_string()
            })
        );
        assert_eq!(
            rx.try_recv(),
            Ok(Message::AskHelp {
                text: "دوم".to_string()
            })
        );

        ask("سوم").expect("a request while connected");
        assert_eq!(
            rx.try_recv(),
            Ok(Message::AskHelp {
                text: "سوم".to_string()
            })
        );
        assert_eq!(netsupp_classroom::asks::waiting(&dir), 0);
        clear();
    }
}
