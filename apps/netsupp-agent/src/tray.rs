//! Notification-area presence for the student agent.
//!
//! The student build has **no window at all** except this tray icon. The menu
//! deliberately has no "exit": stopping the agent is the teacher's decision, and
//! a lightweight SYSTEM watchdog (see `watchdog.rs`) relaunches it if the process
//! is killed. Every menu entry is read-only (status, about, log folder).
//!
//! Everything here is optional: if the shell refuses the icon (session 0, no
//! explorer.exe) the agent keeps working exactly as before.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, ShellExecuteW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CS_HREDRAW, CS_VREDRAW, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    HICON, IDI_APPLICATION, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE, LoadCursorW,
    LoadIconW, LoadImageW, MF_SEPARATOR, MF_STRING, MSG, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassW, SM_CXSMICON, SM_CYSMICON, SW_SHOWNORMAL, SetForegroundWindow,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP,
    WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

const TRAY_ID: u32 = 1;
const TRAY_MESSAGE: u32 = WM_APP + 1;
const MENU_STATUS: usize = 1;
const MENU_ABOUT: usize = 2;
const MENU_FOLDER: usize = 3;
const MENU_HAND: usize = 4;
const MENU_HAND_IN: usize = 5;

static SESSIONS: AtomicU32 = AtomicU32::new(0);
static BROADCASTING: AtomicBool = AtomicBool::new(false);
static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Title of the open assignment run, or `None` when the teacher has not started
/// one. Drives the «تکلیف را تمام کردم» item, which only exists while a run is open.
static ASSIGNMENT: Mutex<Option<String>> = Mutex::new(None);

pub fn set_sessions(count: u32) {
    SESSIONS.store(count, Ordering::Relaxed);
}

pub fn set_broadcast(active: bool) {
    BROADCASTING.store(active, Ordering::Relaxed);
}

pub fn set_assignment(title: Option<String>) {
    *ASSIGNMENT.lock().expect("tray assignment") = title;
}

/// Create the tray icon on its own thread. Safe to call once per process.
pub fn spawn(data_dir: PathBuf) {
    *DATA_DIR.lock().expect("tray data dir") = Some(data_dir);
    std::thread::Builder::new()
        .name("tray".into())
        .spawn(|| {
            // SAFETY: standard Win32 window + shell notification bootstrap on a
            // dedicated thread that owns both for the lifetime of the process.
            unsafe {
                let instance = match GetModuleHandleW(None) {
                    Ok(handle) => HINSTANCE(handle.0),
                    Err(_) => return,
                };
                let class_name = w!("NetSuppTrayWindow");
                let wc = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(wndproc),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: class_name,
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
                // A hidden 0×0 window receives the tray callbacks; nothing is
                // shown to the student, so there is no window to close.
                let hwnd = match CreateWindowExW(
                    Default::default(),
                    class_name,
                    w!("NetSupp Classroom"),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(instance),
                    None,
                ) {
                    Ok(hwnd) => hwnd,
                    Err(_) => return,
                };

                let mut data = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: TRAY_ID,
                    uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                    uCallbackMessage: TRAY_MESSAGE,
                    hIcon: load_icon(),
                    ..Default::default()
                };
                fill(&mut data.szTip, "نت‌ساپ کلاس — عامل دانش‌آموز");
                if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                    let _ = DestroyWindow(hwnd);
                    return;
                }
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                let _ = DestroyWindow(hwnd);
            }
        })
        .ok();
}

unsafe fn load_icon() -> HICON {
    // Prefer the installer-provided icon next to the executable so the tray and
    // Task Manager both show the university mark.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let path = dir.join("netsupp.ico");
            if path.exists() {
                let mut wide: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
                wide.push(0);
                let (cx, cy) = unsafe {
                    (
                        GetSystemMetrics(SM_CXSMICON),
                        GetSystemMetrics(SM_CYSMICON),
                    )
                };
                if let Ok(handle) = unsafe {
                    LoadImageW(
                        None,
                        PCWSTR(wide.as_ptr()),
                        IMAGE_ICON,
                        cx,
                        cy,
                        LR_LOADFROMFILE | LR_DEFAULTSIZE,
                    )
                } {
                    if !handle.is_invalid() {
                        return HICON(handle.0);
                    }
                }
            }
        }
    }
    // The icon is also compiled into the executable, so the tray still shows the
    // product mark when only the .exe was copied (a single-file installer, a
    // portable folder, or a shortcut pointing at the original location).
    unsafe {
        if let Ok(module) = windows::Win32::System::LibraryLoader::GetModuleHandleW(None) {
            if let Ok(icon) = LoadIconW(
                Some(windows::Win32::Foundation::HINSTANCE(module.0)),
                PCWSTR(1 as *const u16),
            ) {
                if !icon.is_invalid() {
                    return icon;
                }
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

fn fill(buffer: &mut [u16], text: &str) {
    let wide: Vec<u16> = text.encode_utf16().take(buffer.len().saturating_sub(1)).collect();
    buffer[..wide.len()].copy_from_slice(&wide);
    buffer[wide.len()] = 0;
}

fn status_text() -> String {
    let sessions = SESSIONS.load(Ordering::Relaxed);
    let broadcast = BROADCASTING.load(Ordering::Relaxed);
    let mut text = if sessions > 0 {
        "این دستگاه به کلاس وصل است.".to_string()
    } else {
        "در انتظار اتصال معلم…".to_string()
    };
    if broadcast {
        text.push_str("\nصفحهٔ معلم نمایش داده می‌شود.");
    }
    text.push_str("\n\nنت‌ساپ کلاس — دانشگاه ملی مهارت");
    text
}

fn balloon(hwnd: HWND, title: &str, body: &str) {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
    fill(&mut data.szInfoTitle, title);
    fill(&mut data.szInfo, body);
    // SAFETY: `data` is fully initialised for this call.
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

fn about_text() -> String {
    let about = netsupp_core::version::AboutInfo::official();
    format!(
        "{}  version {}\nbuild: {}\n\n{}\n{}\n{}\n\n{}\n\n{}",
        about.app_name_fa,
        about.version,
        about.build_number,
        about.institute_fa,
        about.developer_fa,
        about.supervisor_fa,
        about.copyright_fa,
        "این دستگاه توسط معلم مدیریت می‌شود. برای بستن برنامه با مدیر آزمایشگاه تماس بگیرید."
    )
}

unsafe fn show_menu(hwnd: HWND) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    // SAFETY: menu is a valid HMENU created above.
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING, MENU_STATUS, w!("وضعیت اتصال"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_ABOUT, w!("درباره"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_FOLDER, w!("پوشهٔ لاگ"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_HAND, w!("دست بلند کردن"));
        // The hand-in entry exists only while a run is open, so a student never
        // presses it outside the exercise window.
        let assignment = ASSIGNMENT.lock().expect("tray assignment").clone();
        if let Some(title) = assignment {
            let mut label = format!("تکلیف را تمام کردم — {title}").encode_utf16().collect::<Vec<u16>>();
            label.push(0);
            let _ = AppendMenuW(menu, MF_STRING, MENU_HAND_IN, PCWSTR(label.as_ptr()));
        }
    }
    let mut point = POINT::default();
    // SAFETY: standard menu tracking; `point` is a stack value.
    let command = unsafe {
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(hwnd);
        let result = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        result
    };
    let _ = unsafe { DestroyMenu(menu) };

    match command.0 as usize {
        MENU_STATUS => balloon(hwnd, "وضعیت نت‌ساپ", &status_text()),
        MENU_ABOUT => {
            let text: Vec<u16> = about_text().encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: NUL-terminated UTF-16 buffer, valid for the call.
            unsafe {
                MessageBoxW(
                    Some(hwnd),
                    PCWSTR(text.as_ptr()),
                    w!("دربارهٔ نت‌ساپ کلاس"),
                    Default::default(),
                );
            }
        }
        MENU_HAND_IN => match crate::assignment::hand_in() {
            crate::assignment::HandIn::Sent => balloon(
                hwnd,
                "تکلیف تحویل شد",
                "زمان شما برای معلم ثبت شد.",
            ),
            crate::assignment::HandIn::NoRun => {
                balloon(hwnd, "تکلیفی باز نیست", "معلم هنوز تکلیفی شروع نکرده است.")
            }
            crate::assignment::HandIn::NotConnected => balloon(
                hwnd,
                "وصل نیست",
                "هنوز به کلاس وصل نیستید؛ دوباره تلاش کنید.",
            ),
        },
        MENU_HAND => {
            if crate::interactive::raise_hand() {
                balloon(hwnd, "دست بلند شد", "درخواست شما برای معلم فرستاده شد.");
            } else {
                balloon(hwnd, "وصل نیست", "هنوز به کلاس وصل نیستید.");
            }
        }
        MENU_FOLDER => {
            if let Some(dir) = DATA_DIR.lock().expect("tray data dir").clone() {
                let mut wide: Vec<u16> = dir.to_string_lossy().encode_utf16().collect();
                wide.push(0);
                // SAFETY: ShellExecuteW with a NUL-terminated path; the folder is
                // opened read-only in Explorer.
                unsafe {
                    let _ = ShellExecuteW(
                        None,
                        w!("open"),
                        PCWSTR(wide.as_ptr()),
                        None,
                        None,
                        SW_SHOWNORMAL,
                    );
                }
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        TRAY_MESSAGE => {
            let event = lparam.0 as u32;
            if event == WM_RBUTTONUP {
                // SAFETY: our own hidden window and its menu.
                unsafe { show_menu(hwnd) };
            } else if event == WM_LBUTTONDBLCLK {
                balloon(hwnd, "NetSupp status", &status_text());
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // The window is hidden; a stray close request must never remove the
            // agent's only notification-area presence.
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends the tray thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
