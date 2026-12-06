//! Sending to students stays out of `console.rs`: the blocking file read,
//! the class-wide lesson and the class-wide assignment are long enough that
//! keeping them there trips the 800-line guard.
//!
//! This module is a child of `console`, so it can use the console's own
//! `log_line`, `audit_event`, `lock` and `now_ms` without making them
//! public.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use netsupp_protocol::Message;
use netsupp_protocol::message::{
    MAX_ASSIGNMENT_TEXT, MAX_ASSIGNMENT_TITLE, MAX_LESSON_TEXT, MAX_LESSON_TITLE,
};

use super::{
    ConsoleHandle, NEXT_COMMAND, Outbound, OutboundSender, audit_event, lock, log_line, now_ms,
};

impl ConsoleHandle {
    pub fn send_lesson_to_online(&self, title: &str, text: &str) -> anyhow::Result<usize> {
        if title.trim().is_empty() {
            anyhow::bail!("the lesson has no title");
        }
        if title.len() > MAX_LESSON_TITLE || text.len() > MAX_LESSON_TEXT {
            anyhow::bail!("the lesson is longer than the wire allows");
        }
        let online: Vec<String> = lock(&self.state)
            .snapshot()
            .into_iter()
            .filter(|device| device.online)
            .map(|device| device.id)
            .collect();
        if online.is_empty() {
            anyhow::bail!("no student is online");
        }
        let mut sent = 0;
        for device in online {
            let Ok(sender) = self.sender(&device) else {
                continue;
            };
            let id = NEXT_COMMAND.fetch_add(1, Ordering::Relaxed);
            let lesson = Message::Lesson {
                id,
                title: title.to_string(),
                text: text.to_string(),
            };
            if sender.send(Outbound::Message(lesson)).is_err() {
                continue;
            }
            sent += 1;
            lock(&self.state).begin_lesson(&device, title, now_ms());
            log_line(
                &self.data_dir,
                &format!("lesson sent device={device} id={id} title={title}"),
            );
            audit_event(
                self.audit.as_ref(),
                "teacher",
                "lesson_sent",
                &format!("device={device} id={id} title={title}"),
            );
        }
        if sent == 0 {
            anyhow::bail!("the lesson could not be sent to anyone");
        }
        Ok(sent)
    }

    /// Give one assignment to every student that is online right now, with a
    /// deadline in epoch milliseconds. The student saves it either way and the
    /// answer says whether it arrived in time.
    pub fn send_assignment_to_online(
        &self,
        title: &str,
        text: &str,
        due_ms: u64,
    ) -> anyhow::Result<usize> {
        if title.trim().is_empty() {
            anyhow::bail!("the assignment has no title");
        }
        if title.len() > MAX_ASSIGNMENT_TITLE || text.len() > MAX_ASSIGNMENT_TEXT {
            anyhow::bail!("the assignment is longer than the wire allows");
        }
        let online: Vec<String> = lock(&self.state)
            .snapshot()
            .into_iter()
            .filter(|device| device.online)
            .map(|device| device.id)
            .collect();
        if online.is_empty() {
            anyhow::bail!("no student is online");
        }
        let mut sent = 0;
        for device in online {
            let Ok(sender) = self.sender(&device) else {
                continue;
            };
            let id = NEXT_COMMAND.fetch_add(1, Ordering::Relaxed);
            let assignment = Message::Assignment {
                id,
                title: title.to_string(),
                text: text.to_string(),
                due_ms,
            };
            if sender.send(Outbound::Message(assignment)).is_err() {
                continue;
            }
            sent += 1;
            lock(&self.state).begin_assignment(&device, title, due_ms, now_ms());
            log_line(
                &self.data_dir,
                &format!("assignment sent device={device} id={id} due_ms={due_ms} title={title}"),
            );
            audit_event(
                self.audit.as_ref(),
                "teacher",
                "assignment_sent",
                &format!("device={device} id={id} due_ms={due_ms}"),
            );
        }
        if sent == 0 {
            anyhow::bail!("the assignment could not be sent to anyone");
        }
        Ok(sent)
    }

    /// Send one file to one connected student. The read runs on a thread of
    /// its own, so a large file never freezes the window.
    pub fn send_file_to(&self, device: &str, path: &Path) -> anyhow::Result<()> {
        let sender = self.sender(device)?;
        let state = Arc::clone(&self.state);
        let audit = self.audit.clone();
        let data_dir = self.data_dir.clone();
        let device = device.to_string();
        let path = path.to_path_buf();
        std::thread::spawn(move || {
            if let Err(err) = crate::transfer::send(&device, &path, &sender, &state, &data_dir) {
                {
                    let mut state = state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    state.finish_transfer(&device, false, err.to_string());
                }
                log_line(&data_dir, &format!("file failed device={device} {err}"));
                audit_event(
                    audit.as_ref(),
                    "teacher",
                    "file_failed",
                    &format!("device={device} {err}"),
                );
            }
        });
        Ok(())
    }

    pub(crate) fn sender(&self, device: &str) -> anyhow::Result<OutboundSender> {
        let senders = self
            .senders
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        senders
            .get(device)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("this student is not connected"))
    }
}
