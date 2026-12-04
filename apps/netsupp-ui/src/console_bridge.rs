//! The bridge between the window and the classroom runtime.
//!
//! The window never owns a second console: `start_console` starts the runtime
//! from `netsupp-classroom` once, and `console_state` reads a snapshot of the
//! same state the command line would use.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use netsupp_classroom::{ConsoleHandle, start};
use netsupp_core::config::Role;
use serde::Serialize;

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
pub struct DeviceView {
    id: String,
    name: String,
    online: bool,
    last_seen_ms: i64,
    width: u16,
    height: u16,
    /// Raw RGB, absent until the first picture arrives.
    rgb: Option<Vec<u8>>,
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
            DeviceView {
                id: device.id,
                name: device.name,
                online: device.online,
                last_seen_ms: device.last_seen_ms,
                width,
                height,
                rgb,
            }
        })
        .collect();
    Ok(ConsoleView {
        class_code: handle.class_code.clone(),
        devices,
    })
}
