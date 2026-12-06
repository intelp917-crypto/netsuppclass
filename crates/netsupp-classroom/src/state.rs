//! What the window draws: the devices of this class and the last picture each
//! one sent.
//!
//! The state is a pure value behind one lock. Sessions write to it and the
//! window reads a snapshot of it, so the drawing code never touches a socket
//! and a test needs no network to check what a session would show.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u16,
    pub height: u16,
    /// One JPEG picture of the student's screen.
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferState {
    Sending,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub name: String,
    pub sent: u64,
    pub total: u64,
    pub state: TransferState,
    pub detail: String,
}

/// The last command this device answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandView {
    pub ok: bool,
    pub detail: String,
    pub at_ms: i64,
}

/// What the student's machine reported, without a keystroke in it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceInfoView {
    pub hostname: String,
    pub os: String,
    pub ip: String,
    pub user: String,
    pub room: String,
    pub battery_percent: Option<u8>,
    pub wifi_ssid: Option<String>,
    pub wifi_signal: Option<u8>,
    pub usb_count: Option<u8>,
    pub updated_ms: i64,
}

/// A request for help that arrived from a student.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpView {
    pub text: String,
    pub at_ms: i64,
}

/// The last lesson this device answered, and whether it saved it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonView {
    pub title: String,
    pub ok: bool,
    pub detail: String,
    pub at_ms: i64,
}

/// The last assignment this device answered, its deadline, and whether it
/// arrived in time. `ok` is empty while the assignment is on its way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentView {
    pub title: String,
    pub due_ms: u64,
    pub ok: Option<bool>,
    pub detail: String,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub authorized: bool,
    pub last_seen_ms: i64,
    pub thumbnail: Option<Thumbnail>,
    pub transfer: Option<Transfer>,
    pub command: Option<CommandView>,
    pub help: Option<HelpView>,
    pub lesson: Option<LessonView>,
    pub assignment: Option<AssignmentView>,
    pub info: Option<DeviceInfoView>,
}

#[derive(Debug, Clone)]
struct DeviceEntry {
    name: String,
    online: bool,
    authorized: bool,
    last_seen_ms: i64,
    thumbnail: Option<Thumbnail>,
    transfer: Option<Transfer>,
    command: Option<CommandView>,
    help: Option<HelpView>,
    lesson: Option<LessonView>,
    assignment: Option<AssignmentView>,
    info: Option<DeviceInfoView>,
}

#[derive(Debug, Default)]
pub struct ClassroomState {
    devices: HashMap<String, DeviceEntry>,
}

impl ClassroomState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a device or update the fields a session knows. A second call for
    /// the same id updates the row instead of adding another.
    pub fn upsert(&mut self, id: &str, name: &str, online: bool, last_seen_ms: i64) {
        self.upsert_authorized(id, name, online, true, last_seen_ms);
    }

    /// A new computer is visible before the teacher approves it, so the
    /// teacher can see which name is asking to join.
    pub fn upsert_authorized(
        &mut self,
        id: &str,
        name: &str,
        online: bool,
        authorized: bool,
        last_seen_ms: i64,
    ) {
        let entry = self.devices.entry(id.to_string()).or_insert(DeviceEntry {
            name: name.to_string(),
            online,
            authorized,
            last_seen_ms,
            thumbnail: None,
            transfer: None,
            command: None,
            help: None,
            lesson: None,
            assignment: None,
            info: None,
        });
        entry.name = name.to_string();
        entry.online = online;
        entry.authorized = authorized;
        entry.last_seen_ms = last_seen_ms;
    }

    pub fn set_authorized(&mut self, id: &str, authorized: bool) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.authorized = authorized;
        }
    }

    pub fn set_online(&mut self, id: &str, online: bool) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.online = online;
        }
    }

    pub fn touch(&mut self, id: &str, at: i64) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.last_seen_ms = at;
        }
    }

    pub fn set_thumbnail(&mut self, id: &str, thumbnail: Thumbnail) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.thumbnail = Some(thumbnail);
        }
    }

    pub fn set_transfer(&mut self, id: &str, transfer: Transfer) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.transfer = Some(transfer);
        }
    }

    /// Move the progress bar without copying the whole transfer.
    pub fn transfer_progress(&mut self, id: &str, sent: u64) {
        if let Some(entry) = self.devices.get_mut(id) {
            if let Some(transfer) = entry.transfer.as_mut() {
                transfer.sent = sent;
            }
        }
    }

    pub fn finish_transfer(&mut self, id: &str, ok: bool, detail: String) {
        if let Some(entry) = self.devices.get_mut(id) {
            if let Some(transfer) = entry.transfer.as_mut() {
                transfer.sent = transfer.total;
                transfer.state = if ok {
                    TransferState::Done
                } else {
                    TransferState::Failed
                };
                transfer.detail = detail;
            }
        }
    }

    pub fn set_command(&mut self, id: &str, command: CommandView) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.command = Some(command);
        }
    }

    pub fn set_info(&mut self, id: &str, info: DeviceInfoView) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.info = Some(info);
        }
    }

    pub fn set_help(&mut self, id: &str, help: HelpView) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.help = Some(help);
        }
    }

    /// A lesson is on its way to this device: the card shows its title
    /// before the student has answered.
    pub fn begin_lesson(&mut self, id: &str, title: &str, at_ms: i64) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.lesson = Some(LessonView {
                title: title.to_string(),
                ok: false,
                detail: "sending".to_string(),
                at_ms,
            });
        }
    }

    /// The student's answer to the lesson; the title the console sent is
    /// kept, because the answer only carries the id.
    /// An assignment is on its way: the card shows its title and deadline
    /// before the student has answered.
    pub fn begin_assignment(&mut self, id: &str, title: &str, due_ms: u64, at_ms: i64) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.assignment = Some(AssignmentView {
                title: title.to_string(),
                due_ms,
                ok: None,
                detail: "sending".to_string(),
                at_ms,
            });
        }
    }

    /// The student's answer: saved, and in time or late. The title and the
    /// deadline the console sent are kept, because the answer carries only the
    /// id and whether it was in time.
    pub fn finish_assignment(&mut self, id: &str, ok: bool, detail: String, at_ms: i64) {
        if let Some(entry) = self.devices.get_mut(id) {
            if let Some(assignment) = entry.assignment.as_mut() {
                assignment.ok = Some(ok);
                assignment.detail = detail;
                assignment.at_ms = at_ms;
            }
        }
    }

    pub fn finish_lesson(&mut self, id: &str, ok: bool, detail: String, at_ms: i64) {
        if let Some(entry) = self.devices.get_mut(id) {
            if let Some(lesson) = entry.lesson.as_mut() {
                lesson.ok = ok;
                lesson.detail = detail;
                lesson.at_ms = at_ms;
            }
        }
    }

    /// The devices, sorted the way the window draws them: by name, then id,
    /// so two refreshes never swap two cards for no reason.
    pub fn snapshot(&self) -> Vec<DeviceView> {
        let mut devices: Vec<DeviceView> = self
            .devices
            .iter()
            .map(|(id, entry)| DeviceView {
                id: id.clone(),
                name: entry.name.clone(),
                online: entry.online,
                authorized: entry.authorized,
                last_seen_ms: entry.last_seen_ms,
                thumbnail: entry.thumbnail.clone(),
                transfer: entry.transfer.clone(),
                command: entry.command.clone(),
                help: entry.help.clone(),
                lesson: entry.lesson.clone(),
                assignment: entry.assignment.clone(),
                info: entry.info.clone(),
            })
            .collect();
        devices.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.id.cmp(&right.id))
        });
        devices
    }

    pub fn len(&self) -> usize {
        self.devices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Thumbnail {
        Thumbnail {
            width: 2,
            height: 1,
            data: vec![0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9],
        }
    }

    #[test]
    fn a_second_upsert_updates_instead_of_adding() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "ب", false, 1);
        state.upsert("aa", "ب", true, 2);
        assert_eq!(state.len(), 1);
        let devices = state.snapshot();
        assert!(devices[0].online);
        assert_eq!(devices[0].last_seen_ms, 2);
    }

    #[test]
    fn devices_are_sorted_by_name_then_id() {
        let mut state = ClassroomState::new();
        state.upsert("bb", "الف", false, 1);
        state.upsert("aa", "الف", false, 1);
        state.upsert("cc", "ب", false, 1);
        let snapshot = state.snapshot();
        let ids: Vec<&str> = snapshot.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, vec!["aa", "bb", "cc"]);
    }

    #[test]
    fn a_picture_stays_with_its_device() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        state.upsert("bb", "ب", true, 1);
        state.set_thumbnail("aa", picture());
        let devices = state.snapshot();
        assert_eq!(devices[0].thumbnail, Some(picture()));
        assert_eq!(devices[1].thumbnail, None);
    }

    #[test]
    fn a_transfer_moves_from_sending_to_done() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        state.set_transfer(
            "aa",
            Transfer {
                name: "درس.pdf".to_string(),
                sent: 0,
                total: 10,
                state: TransferState::Sending,
                detail: String::new(),
            },
        );
        state.transfer_progress("aa", 4);
        assert_eq!(
            state.snapshot()[0]
                .transfer
                .as_ref()
                .expect("a transfer")
                .sent,
            4
        );
        state.finish_transfer("aa", true, "the hash matches".to_string());
        let transfer = state.snapshot()[0].transfer.clone().expect("a transfer");
        assert_eq!(transfer.state, TransferState::Done);
        assert_eq!(transfer.sent, 10);
    }

    #[test]
    fn a_command_answer_stays_with_its_device() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        state.set_command(
            "aa",
            CommandView {
                ok: true,
                detail: "uptime=3".to_string(),
                at_ms: 5,
            },
        );
        assert_eq!(
            state.snapshot()[0]
                .command
                .as_ref()
                .expect("an answer")
                .detail,
            "uptime=3"
        );
    }

    #[test]
    fn a_lesson_answer_stays_with_its_device() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        state.begin_lesson("aa", "تمرین ۳", 8);
        assert_eq!(
            state.snapshot()[0]
                .lesson
                .as_ref()
                .expect("a lesson")
                .detail,
            "sending"
        );
        state.finish_lesson("aa", true, "lessons/1-تمرین ۳.txt".to_string(), 9);
        let lesson = state.snapshot()[0].lesson.clone().expect("a lesson");
        assert_eq!(lesson.title, "تمرین ۳");
        assert!(lesson.ok);
    }

    #[test]
    fn an_assignment_answer_stays_with_its_device() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        state.begin_assignment("aa", "تکلیف ۴", 1_796_000_000_000, 8);
        let assignment = state.snapshot()[0]
            .assignment
            .clone()
            .expect("an assignment");
        assert_eq!(assignment.due_ms, 1_796_000_000_000);
        assert_eq!(assignment.ok, None);
        state.finish_assignment("aa", false, "assignments/1-late.txt".to_string(), 9);
        assert_eq!(
            state.snapshot()[0].assignment.as_ref().unwrap().ok,
            Some(false)
        );
    }

    #[test]
    fn an_inventory_stays_with_its_device() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        state.set_info(
            "aa",
            DeviceInfoView {
                hostname: "PC-01".to_string(),
                os: "Windows 11".to_string(),
                ip: "192.168.1.20".to_string(),
                user: "LAB\\student".to_string(),
                room: "آزمایشگاه ۳".to_string(),
                battery_percent: Some(80),
                wifi_ssid: Some("NMS".to_string()),
                wifi_signal: Some(70),
                usb_count: Some(2),
                updated_ms: 4,
            },
        );
        assert_eq!(
            state.snapshot()[0]
                .info
                .as_ref()
                .expect("an inventory")
                .room,
            "آزمایشگاه ۳"
        );
    }

    #[test]
    fn a_help_request_stays_with_its_device() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        state.set_help(
            "aa",
            HelpView {
                text: "پرینتر کار نمی‌کند".to_string(),
                at_ms: 7,
            },
        );
        assert_eq!(
            state.snapshot()[0].help.as_ref().expect("a request").text,
            "پرینتر کار نمی‌کند"
        );
    }

    #[test]
    fn touching_an_unknown_device_changes_nothing() {
        let mut state = ClassroomState::new();
        state.touch("nope", 9);
        state.set_online("nope", true);
        state.set_thumbnail("nope", picture());
        assert!(state.is_empty());
    }

    #[test]
    fn the_snapshot_is_a_copy() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        let mut devices = state.snapshot();
        devices[0].name = "other".to_string();
        assert_eq!(state.snapshot()[0].name, "الف");
    }
}
