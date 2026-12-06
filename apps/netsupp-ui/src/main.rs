//! The Persian right-to-left window of NetSupp Classroom.
//!
//! One window over the interface in `web/`, drawn by WebView2, which every
//! supported Windows 10/11 machine already has; the program does not bundle a
//! browser engine. The first screen writes its choice through two commands,
//! `read_setup` and `save_setup`, into the same `settings.json` the rest of
//! the program reads, so the choice is the program's, not the browser's.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod broadcast;
mod console_bridge;

use std::path::PathBuf;

use netsupp_core::config::{Settings, default_data_dir};
use serde::Serialize;

#[derive(Debug, Serialize)]
struct SetupView {
    role: String,
    room: String,
}

fn data_dir() -> PathBuf {
    std::env::var_os("NETSUPP_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(default_data_dir)
}

fn settings_path() -> PathBuf {
    Settings::path_in(&data_dir())
}

pub(crate) fn load() -> Settings {
    let path = settings_path();
    let mut settings = match Settings::load_or_default(&path) {
        Ok(settings) => settings,
        Err(err) => {
            // Do not silently pretend this is a first run: the setup screen
            // would overwrite a file the teacher may still want to recover.
            log_line(&format!(
                "settings could not be read from {}: {err}",
                path.display()
            ));
            eprintln!("settings could not be read from {}: {err}", path.display());
            Settings::at(data_dir())
        }
    };
    settings.data_dir = data_dir();
    settings
}

#[tauri::command]
fn read_setup() -> Option<SetupView> {
    let settings = load();
    settings.role.map(|role| SetupView {
        role: role.as_str().to_string(),
        room: settings.room,
    })
}

#[tauri::command]
fn save_setup(role: String, room: Option<String>) -> Result<(), String> {
    let path = settings_path();
    let mut settings = load();
    netsupp_core::setup::apply(&mut settings, &role, room.as_deref())
        .map_err(|err| err.to_string())?;
    settings.save_to(&path).map_err(|err| err.to_string())?;
    Ok(())
}

fn main() {
    let started = std::time::Instant::now();
    std::fs::create_dir_all(data_dir()).ok();
    // A script or the tray can stop exactly this window, not a guessed id.
    let _ = std::fs::write(data_dir().join("ui.pid"), std::process::id().to_string());
    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            read_setup,
            save_setup,
            console_bridge::start_console,
            console_bridge::console_state,
            console_bridge::device_command,
            console_bridge::approve_device,
            console_bridge::assignment_to_online,
            console_bridge::lesson_to_online,
            console_bridge::send_file_to_online,
            console_bridge::pick_file,
            console_bridge::file_facts,
            console_bridge::pdf_to_online,
            console_bridge::pdf_stop,
            console_bridge::screen_share
        ])
        .on_page_load(move |_webview, _payload| {
            log_line(&format!(
                "interface ready in {} ms",
                started.elapsed().as_millis()
            ));
        })
        .on_window_event(|_window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                console_bridge::note("the window was asked to close");
            }
        })
        .build(tauri::generate_context!())
        .expect("the NetSupp window did not start");
    // A share ends with the window: a student's viewer is closed by the same
    // empty frame a stop sends, not left holding a class that is gone.
    app.run(|_app, event| match event {
        tauri::RunEvent::ExitRequested { .. } => {
            console_bridge::note("the event loop was asked to exit");
        }
        tauri::RunEvent::Exit => {
            console_bridge::note("the event loop exited");
            console_bridge::shutdown();
        }
        _ => {}
    });
}

fn log_line(text: &str) {
    use std::io::Write;
    let path = data_dir().join("netsupp.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(file, "{text}");
    }
}

#[cfg(test)]
mod tests {
    use netsupp_core::config::Role;

    #[test]
    fn the_role_words_are_the_ones_the_screen_sends() {
        assert_eq!(Role::Teacher.as_str(), "teacher");
        assert_eq!(Role::Student.as_str(), "student");
    }
}
