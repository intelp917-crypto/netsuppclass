//! The bridge between the window and the classroom runtime.
//!
//! The window never owns a second console: `start_console` starts the runtime
//! from `netsupp-classroom` once, and `console_state` reads a snapshot of the
//! same state the command line would use.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use netsupp_classroom::{ConsoleHandle, start};
use netsupp_core::config::Role;
use netsupp_store::Attendance;
use serde::Serialize;

/// The window shows the last 24 hours of attendance, which needs no time
/// zone arithmetic and is honest about what it counts.
pub const ATTENDANCE_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

static CONSOLE: OnceLock<Mutex<Option<Arc<ConsoleHandle>>>> = OnceLock::new();

fn slot() -> &'static Mutex<Option<Arc<ConsoleHandle>>> {
    CONSOLE.get_or_init(|| Mutex::new(None))
}

fn lock_slot() -> Result<MutexGuard<'static, Option<Arc<ConsoleHandle>>>, String> {
    slot()
        .lock()
        .map_err(|_| "the console state is damaged".to_string())
}

#[derive(Debug, Serialize)]
pub struct TransferView {
    name: String,
    sent: u64,
    total: u64,
    state: String,
    detail: String,
}

#[derive(Debug, Serialize)]
pub struct CommandViewJson {
    ok: bool,
    detail: String,
    at_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct HelpViewJson {
    text: String,
    at_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct LessonViewJson {
    title: String,
    ok: bool,
    detail: String,
    at_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct AssignmentViewJson {
    title: String,
    due_ms: u64,
    /// Empty while the assignment is on its way.
    ok: Option<bool>,
    detail: String,
    at_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct AttendanceView {
    sessions: usize,
    minutes: i64,
}

#[derive(Debug, Serialize)]
pub struct DeviceView {
    id: String,
    name: String,
    online: bool,
    last_seen_ms: i64,
    width: u16,
    height: u16,
    /// Raw RGB, absent until the first picture arrives.
    rgb: Option<Vec<u8>>,
    transfer: Option<TransferView>,
    command: Option<CommandViewJson>,
    help: Option<HelpViewJson>,
    lesson: Option<LessonViewJson>,
    assignment: Option<AssignmentViewJson>,
    attendance: AttendanceView,
}

#[derive(Debug, Serialize)]
pub struct ConsoleView {
    class_code: String,
    devices: Vec<DeviceView>,
}

/// Start the teacher's console for this computer, or return the one already
/// running. A student's computer is refused: the console belongs to a teacher.
#[tauri::command]
pub fn start_console() -> Result<String, String> {
    let mut held = lock_slot()?;
    if let Some(handle) = held.as_ref() {
        return Ok(handle.class_code.clone());
    }
    let mut settings = crate::load();
    if settings.role != Some(Role::Teacher) {
        return Err("this computer is not set up as the teacher".to_string());
    }
    let handle = start(&mut settings).map_err(|err| err.to_string())?;
    let class_code = handle.class_code.clone();
    *held = Some(Arc::new(handle));
    Ok(class_code)
}

/// Everything the console window draws: the class code and one row per
/// device, with the last picture each device sent.
#[tauri::command]
pub fn console_state() -> Result<ConsoleView, String> {
    let held = lock_slot()?;
    let handle = held
        .as_ref()
        .ok_or_else(|| "the console is not running".to_string())?;
    let devices = handle
        .state
        .lock()
        .map_err(|_| "the classroom state is damaged".to_string())?
        .snapshot()
        .into_iter()
        .map(|device| {
            let (width, height, rgb) = match device.thumbnail {
                Some(picture) => (picture.width, picture.height, Some(picture.rgb)),
                None => (0, 0, None),
            };
            let attendance = attendance(&handle.store, &device.id);
            DeviceView {
                id: device.id,
                name: device.name,
                online: device.online,
                last_seen_ms: device.last_seen_ms,
                width,
                height,
                rgb,
                transfer: device.transfer.map(|transfer| TransferView {
                    name: transfer.name,
                    sent: transfer.sent,
                    total: transfer.total,
                    state: match transfer.state {
                        netsupp_classroom::TransferState::Sending => "sending",
                        netsupp_classroom::TransferState::Done => "done",
                        netsupp_classroom::TransferState::Failed => "failed",
                    }
                    .to_string(),
                    detail: transfer.detail,
                }),
                command: device.command.map(|command| CommandViewJson {
                    ok: command.ok,
                    detail: command.detail,
                    at_ms: command.at_ms,
                }),
                help: device.help.map(|help| HelpViewJson {
                    text: help.text,
                    at_ms: help.at_ms,
                }),
                lesson: device.lesson.map(|lesson| LessonViewJson {
                    title: lesson.title,
                    ok: lesson.ok,
                    detail: lesson.detail,
                    at_ms: lesson.at_ms,
                }),
                assignment: device.assignment.map(|assignment| AssignmentViewJson {
                    title: assignment.title,
                    due_ms: assignment.due_ms,
                    ok: assignment.ok,
                    detail: assignment.detail,
                    at_ms: assignment.at_ms,
                }),
                attendance,
            }
        })
        .collect();
    Ok(ConsoleView {
        class_code: handle.class_code.clone(),
        devices,
    })
}

fn with_console<T>(action: impl FnOnce(&ConsoleHandle) -> Result<T, String>) -> Result<T, String> {
    let held = lock_slot()?;
    let handle = held
        .as_ref()
        .ok_or_else(|| "the console is not running".to_string())?;
    action(handle)
}

/// Ask one connected student one question; the answer arrives in the state
/// and is drawn on that device's card, never in a dialog of its own.
#[tauri::command]
pub fn device_command(device: String, kind: String, text: Option<String>) -> Result<(), String> {
    with_console(|handle| {
        handle
            .send_command(&device, &kind, text.as_deref().unwrap_or(""))
            .map_err(|err| err.to_string())
    })
}

/// Sessions joined in the last 24 hours, with an open one counted up to now.
fn attendance(store: &netsupp_store::SqliteStore, device: &str) -> AttendanceView {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0);
    let sessions = store
        .sessions_since(device, now - ATTENDANCE_WINDOW_MS)
        .unwrap_or_default();
    AttendanceView {
        sessions: sessions.len(),
        minutes: sessions.iter().map(|session| session.minutes(now)).sum(),
    }
}

/// Give one assignment, with its deadline in epoch milliseconds, to every
/// student that is online right now.
#[tauri::command]
pub fn assignment_to_online(title: String, text: String, due_ms: u64) -> Result<usize, String> {
    with_console(|handle| {
        handle
            .send_assignment_to_online(&title, &text, due_ms)
            .map_err(|err| err.to_string())
    })
}

/// Give one lesson to every student that is online right now. Returns how
/// many students it reached, so the window can say it in Persian.
#[tauri::command]
pub fn lesson_to_online(title: String, text: String) -> Result<usize, String> {
    with_console(|handle| {
        handle
            .send_lesson_to_online(&title, &text)
            .map_err(|err| err.to_string())
    })
}

/// Send one file to every student that is online right now. Returns how
/// many students it went to, so the window can say it in Persian.
#[tauri::command]
pub fn send_file_to_online(path: String) -> Result<usize, String> {
    let path = std::path::PathBuf::from(path);
    let online: Vec<String> = with_console(|handle| {
        Ok(handle
            .state
            .lock()
            .map_err(|_| "the classroom state is damaged".to_string())?
            .snapshot()
            .into_iter()
            .filter(|device| device.online)
            .map(|device| device.id)
            .collect())
    })?;
    if online.is_empty() {
        return Err("no student is online".to_string());
    }
    let mut sent = 0;
    with_console(|handle| {
        for device in &online {
            if handle.send_file_to(device, &path).is_ok() {
                sent += 1;
            }
        }
        Ok(())
    })?;
    if sent == 0 {
        return Err("the file could not be sent to anyone".to_string());
    }
    Ok(sent)
}
