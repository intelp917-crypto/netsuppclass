//! NetSupp Classroom — native setup.
//!
//! One executable for both roles. It never starts PowerShell or cmd and never
//! shows a console window: UAC is requested directly by this process, the wizard
//! is a plain Win32 window drawn with GDI+, and Windows tools (`schtasks`,
//! `netsh`, `icacls`) run hidden only for the two jobs that have no simple API.
//!
//!     netsupp-setup.exe                      # wizard
//!     netsupp-setup.exe --role student --code ABC123 [--silent]
//!     netsupp-setup.exe --role teacher [--silent]
//!     netsupp-setup.exe --uninstall [--purge] [--silent]
//!     netsupp-setup.exe --render-preview ui.png --scene student

#![windows_subsystem = "windows"]

mod install;
mod sys;
mod theme;
mod ui;

use std::path::{Path, PathBuf};

use install::Role;
use ui::{Mode, Phase};

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == key)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn parse_role(value: &str) -> Option<Role> {
    match value.trim().to_ascii_lowercase().as_str() {
        "teacher" => Some(Role::Teacher),
        "student" | "student-agent" => Some(Role::Student),
        _ => None,
    }
}

fn payload_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn default_install_dir() -> PathBuf {
    if sys::is_elevated() {
        sys::program_files().join("NetSupp")
    } else {
        // A standard user cannot write under Program Files; installing into
        // their own profile keeps the product usable on a locked-down machine.
        sys::user_programs()
    }
}

fn log_failure(message: &str) {
    let path = install::data_dir().join("setup.log");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("[{stamp}] {message}\n");
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

fn ensure_elevated(args: &[String], silent: bool) -> bool {
    if sys::is_elevated()
        || args.iter().any(|arg| arg == "--elevated" || arg == "--per-user")
    {
        return true;
    }
    match stage_and_elevate(args) {
        Ok(code) => {
            std::process::exit(code);
        }
        Err(err) => {
            // The administrator prompt was declined (or the shell refused it).
            // A per-user install still delivers a working program, so the
            // installer continues instead of ending with a dead-end error.
            log_failure(&format!("{err} — continuing with a per-user install"));
            if !silent {
                sys::message_box(
                    "Administrator rights were not granted, so the program installs for this user only.

Firewall rules and the system watchdog are not registered in that case; the teacher has to set them up by hand before running the console.",
                    "Installing without administrator rights",
                    sys::MB_OK | sys::MB_ICONINFORMATION,
                );
            }
            true
        }
    }
}

/// Copy the payload out of the self-extracting folder first: IExpress deletes its
/// temporary directory as soon as this (unelevated) process exits, while the
/// elevated process still needs the files.
fn stage_and_elevate(args: &[String]) -> Result<i32, String> {
    let source = payload_dir();
    let name = format!("stage-{}", std::process::id());
    let mut stage = sys::program_data().join("NetSuppSetup").join(&name);
    if std::fs::create_dir_all(&stage).is_err() {
        // A locked-down ProgramData still lets the user write to their own TEMP.
        stage = std::env::temp_dir().join("NetSuppSetup").join(&name);
        std::fs::create_dir_all(&stage)
            .map_err(|err| format!("Could not create the temporary install folder: {err}"))?;
    }
    for name in [
        "netsupp-setup.exe",
        "netsupp-agent.exe",
        "netsupp-console.exe",
        "netsupp.ico",
        "National_University_of_Skills.png",
        "logo.png",
    ] {
        let from = source.join(name);
        if from.is_file() {
            std::fs::copy(&from, stage.join(name))
                .map_err(|err| format!("Could not prepare the install files: {err}"))?;
        }
    }

    let mut child_args: Vec<String> = args
        .iter()
        .filter(|arg| arg.as_str() != "--elevated")
        .cloned()
        .collect();
    child_args.push("--elevated".into());
    let staged_exe = stage.join("netsupp-setup.exe");
    let result = sys::relaunch_elevated(&staged_exe, &child_args);
    let _ = std::fs::remove_dir_all(&stage);
    result
}

fn run_silent(args: &[String]) -> i32 {
    let role = arg_value(args, "--role").and_then(|value| parse_role(&value));
    let install_dir = arg_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(default_install_dir);

    if args.iter().any(|arg| arg == "--uninstall") {
        let purge = args.iter().any(|arg| arg == "--purge");
        return match install::uninstall(
            &install::UninstallRequest {
                install_dir: install_dir.clone(),
                purge_data: purge,
            },
            &|_, _| {},
        ) {
            Ok(()) => {
                install::spawn_self_cleanup(&install_dir);
                0
            }
            Err(err) => {
                log_failure(&err);
                1
            }
        };
    }

    if let Some(role) = role {
        let code = arg_value(args, "--code").unwrap_or_default();
        return match install::install(
            &install::InstallRequest {
                role,
                code,
                install_dir,
                payload_dir: payload_dir(),
            },
            &|_, _| {},
        ) {
            Ok(()) => 0,
            Err(err) => {
                log_failure(&err);
                1
            }
        };
    }

    log_failure("silent mode ran without --role.");
    1
}

fn run_wizard(args: &[String]) -> i32 {
    let uninstall = args.iter().any(|arg| arg == "--uninstall");
    let install_dir = arg_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(default_install_dir);

    let (mode, purge) = if uninstall {
        match sys::ask_uninstall() {
            Some(purge) => (Mode::Uninstall, purge),
            None => return 0,
        }
    } else {
        (Mode::Install, false)
    };

    let role = arg_value(args, "--role")
        .and_then(|value| parse_role(&value))
        .unwrap_or(Role::Student);
    let mut app = ui::Ui::new(mode, role, install_dir.clone(), payload_dir(), purge);
    if let Some(code) = arg_value(args, "--code") {
        app.code = code.trim().to_ascii_uppercase();
    }
    let job = app.job.clone();
    // GDI+ has to be running for the window exactly as for --render-preview.
    let _gdiplus = ui::gdiplus_start();
    let result = ui::run(app);
    if let Err(err) = result {
        log_failure(&err);
        sys::message_box(&err, "Installation stopped", sys::MB_OK | sys::MB_ICONERROR);
        return 1;
    }
    let completed = job
        .lock()
        .ok()
        .and_then(|job| job.result.clone())
        .is_some_and(|result| result.is_ok());
    if uninstall && completed {
        install::spawn_self_cleanup(&install_dir);
    }
    0
}

// ---------------------------------------------------------------------------
// offscreen preview (used to review the layout without opening a window)
// ---------------------------------------------------------------------------

const PNG_CLSID: windows::core::GUID =
    windows::core::GUID::from_u128(0x557c_f406_1a04_11d3_9a73_0000_f81e_f32e);

fn render_preview(path: &Path, scene: &str, scale: f32) -> Result<(), String> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    };
    use windows::Win32::Graphics::Gdi::HPALETTE;
    use windows::Win32::Graphics::GdiPlus::{
        GdipCreateBitmapFromHBITMAP, GdipDisposeImage, GdipSaveImageToFile,
    };

    let (mode, role, phase, percent) = match scene {
        "teacher" => (Mode::Install, Role::Teacher, Phase::Idle, 0),
        "success" => (Mode::Install, Role::Student, Phase::Done, 100),
        "progress" => (Mode::Install, Role::Student, Phase::Working, 58),
        "uninstall" => (Mode::Uninstall, Role::Student, Phase::Idle, 0),
        _ => (Mode::Install, Role::Student, Phase::Idle, 0),
    };
    let mut app = ui::Ui::preview(mode, role, phase, percent);
    if matches!(scene, "student" | "progress" | "success") {
        app.code = String::new();
    }

    unsafe {
        let _token = ui::gdiplus_start();
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: (ui::LOGICAL_W * scale) as i32,
                biHeight: -((ui::LOGICAL_H * scale) as i32),
                biPlanes: 1,
                biBitCount: 24,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|err| format!("Could not build the preview image: {err}"))?;
        let old = SelectObject(memory, dib.into());
        ui::paint_for_preview(
            memory,
            (ui::LOGICAL_W * scale) as i32,
            (ui::LOGICAL_H * scale) as i32,
            scale,
            &app,
        );
        let mut bitmap = std::ptr::null_mut();
        if GdipCreateBitmapFromHBITMAP(dib, HPALETTE::default(), &mut bitmap).0 == 0 {
            let bitmap: *mut windows::Win32::Graphics::GdiPlus::GpImage = bitmap.cast();
            let wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let status = GdipSaveImageToFile(
                bitmap,
                windows::core::PCWSTR(wide.as_ptr()),
                &PNG_CLSID,
                std::ptr::null(),
            );
            let _ = GdipDisposeImage(bitmap);
            if status.0 != 0 {
                return Err("Could not save the preview image.".to_string());
            }
        } else {
            return Err("Could not convert the window to an image.".to_string());
        }
        let _ = SelectObject(memory, old);
        let _ = DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(dib.0));
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
    }
    Ok(())
}

use std::os::windows::ffi::OsStrExt;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if let Some(index) = args.iter().position(|arg| arg == "--cleanup") {
        let dir = args.get(index + 1).map(PathBuf::from);
        let pid = args.get(index + 2).and_then(|value| value.parse::<u32>().ok());
        if let (Some(dir), Some(pid)) = (dir, pid) {
            sys::cleanup_after_exit(&dir, pid);
        }
        return;
    }

    if let Some(index) = args.iter().position(|arg| arg == "--self-test") {
        let dir = args
            .get(index + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("netsupp-self-test"));
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let code = match install::self_test(&dir) {
            Ok(report) => {
                let _ = std::fs::write(dir.join("report.txt"), &report);
                0
            }
            Err(err) => {
                let _ = std::fs::write(dir.join("report.txt"), &err);
                1
            }
        };
        std::process::exit(code);
    }

    if let Some(index) = args.iter().position(|arg| arg == "--render-preview") {
        let path = args
            .get(index + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("setup-preview.png"));
        let scene = arg_value(&args, "--scene").unwrap_or_else(|| "student".into());
        let scale = arg_value(&args, "--scale")
            .and_then(|value| value.parse::<f32>().ok())
            .unwrap_or(1.0);
        if let Err(err) = render_preview(&path, &scene, scale) {
            log_failure(&err);
        }
        return;
    }

    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }

    let silent = args.iter().any(|arg| arg == "--silent")
        || args.iter().any(|arg| arg == "--role")
        || args.iter().any(|arg| arg == "--uninstall");
    if !ensure_elevated(&args, silent) {
        return;
    }

    let code = if args.iter().any(|arg| arg == "--silent")
        || args.iter().any(|arg| arg == "--role")
    {
        run_silent(&args)
    } else {
        run_wizard(&args)
    };
    std::process::exit(code);
}
