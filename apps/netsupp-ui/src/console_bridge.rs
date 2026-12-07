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
pub struct InventoryView {
    hostname: String,
    os: String,
    ip: String,
    user: String,
    room: String,
    battery_percent: Option<u8>,
    wifi_ssid: Option<String>,
    wifi_signal: Option<u8>,
    usb_count: Option<u8>,
    updated_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct DeviceView {
    id: String,
    name: String,
    online: bool,
    authorized: bool,
    last_seen_ms: i64,
    width: u16,
    height: u16,
    /// A JPEG data URI, absent until the first picture arrives.
    jpeg: Option<String>,
    transfer: Option<TransferView>,
    command: Option<CommandViewJson>,
    help: Option<HelpViewJson>,
    lesson: Option<LessonViewJson>,
    assignment: Option<AssignmentViewJson>,
    attendance: AttendanceView,
    info: Option<InventoryView>,
}

#[derive(Debug, Serialize)]
pub struct ConsoleView {
    devices: Vec<DeviceView>,
    /// The teacher's screen share, as the button and the status line show it.
    screen: ScreenView,
}

#[derive(Debug, Serialize)]
pub struct ScreenView {
    sharing: bool,
    frames: u64,
    devices: u64,
    /// Pictures a second the share is sending right now.
    fps: u64,
}

/// Start the teacher's console for this computer, or return the one already
/// running. A student's computer is refused: the console belongs to a teacher.
#[tauri::command]
pub fn start_console() -> Result<String, String> {
    let mut held = lock_slot()?;
    if held.is_some() {
        return Ok("the console is already running".to_string());
    }
    let mut settings = crate::load();
    if settings.role != Some(Role::Teacher) {
        return Err("this computer is not set up as the teacher".to_string());
    }
    let handle = start(&mut settings).map_err(|err| err.to_string())?;
    *held = Some(Arc::new(handle));
    Ok("the class is open".to_string())
}

/// Everything the console window draws: one row per device, with the last
/// picture each device sent.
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
            let (width, height, jpeg) = match device.thumbnail {
                Some(picture) => {
                    use base64::Engine;
                    let encoded = base64::engine::general_purpose::STANDARD.encode(picture.data);
                    (
                        picture.width,
                        picture.height,
                        Some(format!("data:image/jpeg;base64,{encoded}")),
                    )
                }
                None => (0, 0, None),
            };
            let attendance = attendance(&handle.store, &device.id);
            DeviceView {
                id: device.id,
                name: device.name,
                online: device.online,
                authorized: device.authorized,
                last_seen_ms: device.last_seen_ms,
                width,
                height,
                jpeg,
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
                info: device.info.map(|info| InventoryView {
                    hostname: info.hostname,
                    os: info.os,
                    ip: info.ip,
                    user: info.user,
                    room: info.room,
                    battery_percent: info.battery_percent,
                    wifi_ssid: info.wifi_ssid,
                    wifi_signal: info.wifi_signal,
                    usb_count: info.usb_count,
                    updated_ms: info.updated_ms,
                }),
            }
        })
        .collect();
    // A device that came online after the share started is caught up here, on
    // the same poll that draws the wall; the share lasts until it is stopped.
    crate::broadcast::catch_up(handle);
    let screen = netsupp_classroom::screen::stats();
    Ok(ConsoleView {
        devices,
        screen: ScreenView {
            sharing: screen.sharing,
            frames: screen.frames,
            devices: screen.devices,
            fps: screen.fps,
        },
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

/// The teacher's one click that lets a new computer into the class. It is a
/// deliberate action on the card, separate from the automatic discovery.
#[tauri::command]
pub fn approve_device(device: String) -> Result<(), String> {
    with_console(|handle| {
        handle
            .approve_device(&device)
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

/// One file the teacher chose in the console: the window shows its name and
/// size instead of the path it came from.
#[derive(Debug, Serialize)]
pub struct FileFacts {
    name: String,
    size: u64,
    pdf: bool,
}

/// Open the Windows file dialog and return what the teacher picked. `None`
/// means the dialog was closed without a choice.
#[tauri::command]
pub fn pick_file() -> Option<String> {
    netsupp_win::picker::pick_file("انتخاب فایل برای ارسال")
        .map(|path| path.to_string_lossy().to_string())
}

/// The name, size and kind of one file, so the drop zone can say what it is
/// holding without trusting what a browser handed it.
#[tauri::command]
pub fn file_facts(path: String) -> Result<FileFacts, String> {
    let path = std::path::PathBuf::from(&path);
    let meta = std::fs::metadata(&path).map_err(|err| format!("این فایل خوانده نشد: {err}"))?;
    if !meta.is_file() {
        return Err("این مسیر یک فایل نیست.".to_string());
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let pdf = name.to_lowercase().ends_with(".pdf");
    Ok(FileFacts {
        name,
        size: meta.len(),
        pdf,
    })
}

/// Give every online student the same page of a PDF they already received,
/// and say whether their reader follows the teacher or scrolls freely.
#[tauri::command]
pub fn pdf_to_online(path: String, page: u32, locked: bool) -> Result<usize, String> {
    let name = std::path::Path::new(&path)
        .file_name()
        .and_then(|name| netsupp_classroom::files::safe_name(&name.to_string_lossy()))
        .ok_or_else(|| "نام این فایل برای اشتراک درست نیست.".to_string())?;
    let text = format!(
        "page={};lock={};file={name}",
        page.max(1),
        if locked { 1 } else { 0 }
    );
    if text.len() > 255 {
        return Err("نام این فایل برای اشتراک بلند است.".to_string());
    }
    let path = std::path::Path::new(&path);
    with_console(|handle| crate::broadcast::share(handle, path, &name, page, locked))
}

/// End the running PDF share; a device that joins afterwards gets nothing.
#[tauri::command]
pub fn pdf_stop() -> Result<usize, String> {
    with_console(crate::broadcast::stop)
}

/// Share this computer's screen with the whole class. A device that joins
/// after the share started is in the queue table, so the next frame (about a
/// second later) is already on its way. `on = false` ends the share and
/// closes the students' viewers.
#[tauri::command]
pub fn screen_share(on: bool) -> Result<ScreenView, String> {
    with_console(|handle| {
        if on {
            netsupp_classroom::screen::start(handle)?;
        } else {
            netsupp_classroom::screen::stop(handle)?;
        }
        let stats = netsupp_classroom::screen::stats();
        Ok(ScreenView {
            sharing: stats.sharing,
            frames: stats.frames,
            devices: stats.devices,
            fps: stats.fps,
        })
    })
}

/// One line in the console's own log, for the few events that are worth
/// knowing when the window is being closed.
pub(crate) fn note(text: &str) {
    let dir = std::env::var("NETSUPP_DATA_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|_| std::env::current_dir().map(|cwd| cwd.join("netsupp-data")));
    if let Ok(dir) = dir {
        netsupp_classroom::console::log_line(&dir, text);
    }
}

/// Close the class's views and files when the console quits, so a student's
/// screen is not left holding a share that ended with the window.
pub(crate) fn shutdown() {
    let Ok(held) = lock_slot() else {
        return;
    };
    let Some(handle) = held.as_ref() else {
        return;
    };
    // A lock that outlives the class would hide a student's desktop after
    // the teacher closed the window. Send the explicit unlock first; the
    // connection also closes right after this, which is a second signal.
    let _ = handle.send_all(netsupp_protocol::Message::Command {
        id: 0,
        kind: "unlock".to_string(),
        text: String::new(),
    });
    let _ = netsupp_classroom::screen::stop(handle);
    let _ = crate::broadcast::stop(handle);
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
