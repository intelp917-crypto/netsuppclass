//! The student's tray icon: the status, the menu and «درخواست کمک».
//!
//! The icon is the one place a student can reach while the agent runs: the
//! menu asks for help through the same queue the window uses, and the status
//! says whether the class is reachable. `NETSUPP_NO_TRAY=1` keeps it away
//! from scripts, which stop the agent with a kill and would otherwise leave
//! a dead icon in the notification area.
//!
//! Windows-only: the icon is `Shell_NotifyIconW`. [`Tray::rect`] is the
//! measurement, because the shell answers where it really put the icon.

pub const NO_TRAY_ENV: &str = "NETSUPP_NO_TRAY";
pub const ASK_HELP: &str = "درخواست کمک";
pub const STATUS: &str = "وضعیت";
pub const QUIT: &str = "خروج";

pub type Help = Box<dyn Fn() + Send + Sync>;

/// The tip a student sees before the first join has anything to say.
pub fn waiting() -> String {
    "نتساپ کلاس — معلم در دسترس نیست".to_string()
}

#[cfg(windows)]
pub use windows::{Tray, set_status};

#[cfg(not(windows))]
pub struct Tray;

#[cfg(not(windows))]
pub fn start(_on_help: Help) -> anyhow::Result<Tray> {
    anyhow::bail!("the tray icon is a Windows detail")
}

#[cfg(not(windows))]
pub fn set_status(_online: bool, _text: &str) {}

#[cfg(windows)]
pub fn start(on_help: Help) -> anyhow::Result<Tray> {
    windows::Tray::start(on_help)
}

#[cfg(windows)]
mod windows {
    use std::sync::{Mutex, mpsc};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        ExtractIconExW, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect,
        Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
        DestroyWindow,
        DispatchMessageW, GetCursorPos, GetMessageW, IDI_APPLICATION, LoadIconW, MF_SEPARATOR,
        MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE,
        WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
    };

    const ICON_ID: u32 = 1;
    const WM_TRAY: u32 = WM_APP + 1;

    struct Icon {
        hwnd: HWND,
        id: u32,
    }

    static ICON: Mutex<Option<Icon>> = Mutex::new(None);
    static STATUS_TEXT: Mutex<String> = Mutex::new(String::new());
    static ON_HELP: Mutex<Option<super::Help>> = Mutex::new(None);

    /// The icon the student sees. [`Tray::stop`] closes the window, and the
    /// window's own `WM_DESTROY` removes the icon from the notification
    /// area.
    pub struct Tray {
        hwnd: HWND,
    }

    impl Tray {
        /// Start the icon on a thread of its own and return once the shell
        /// has accepted it, so a test can ask the shell where it went.
        pub fn start(on_help: super::Help) -> anyhow::Result<Self> {
            {
                let mut help = ON_HELP
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *help = Some(on_help);
            }
            let (ready_tx, ready_rx) = mpsc::channel::<Result<HWND, String>>();
            std::thread::Builder::new()
                .name("netsupp-tray".to_string())
                .spawn(move || run(ready_tx))
                .map_err(|err| anyhow::anyhow!("the tray thread could not start: {err}"))?;
            let hwnd = ready_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .map_err(|_| anyhow::anyhow!("the tray did not answer in time"))?
                .map_err(anyhow::Error::msg)?;
            Ok(Tray { hwnd })
        }

        /// Where the shell put the icon. `None` when the shell does not have
        /// it (for example on a machine where the notification area is not
        /// running), which is a real failure and never a pass.
        pub fn rect(&self) -> Option<(i32, i32, i32, i32)> {
            unsafe {
                let mut identifier: NOTIFYICONIDENTIFIER = std::mem::zeroed();
                identifier.cbSize = std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32;
                identifier.hWnd = self.hwnd;
                identifier.uID = ICON_ID;
                let mut rect: RECT = std::mem::zeroed();
                let result = Shell_NotifyIconGetRect(&identifier, &mut rect);
                if result < 0 {
                    return None;
                }
                Some((rect.left, rect.top, rect.right, rect.bottom))
            }
        }

        /// Ask the window to close; its `WM_DESTROY` removes the icon.
        pub fn stop(&self) {
            unsafe {
                PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
            }
        }
    }

    fn run(ready: mpsc::Sender<Result<HWND, String>>) {
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class_name = wide("NetSuppTrayWindow");
            let window_name = wide("NetSupp");
            let class = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: 0,
                hCursor: 0,
                hbrBackground: 0,
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            if RegisterClassW(&class) == 0 {
                let _ = ready.send(Err("the tray window class could not be registered".into()));
                return;
            }
            // A normal window that is never shown: the tray needs an owner
            // for its callbacks and its popup menu, not a window on screen.
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                instance,
                std::ptr::null(),
            );
            if hwnd == 0 {
                let _ = ready.send(Err("the tray window could not be created".into()));
                return;
            }
            let mut data = base(hwnd);
            data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            data.uCallbackMessage = WM_TRAY;
            // The product's own icon, taken from this executable's resource
            // table (the same .ico the Start Menu and Properties show). Only an
            // executable built without a resource compiler falls back to the
            // generic application icon.
            data.hIcon = load_app_icon().unwrap_or_else(|| LoadIconW(0, IDI_APPLICATION));
            fill(&mut data.szTip, &super::waiting());
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                let _ = DestroyWindow(hwnd);
                let _ = ready.send(Err("the notification area refused the icon".into()));
                return;
            }
            {
                let mut icon = ICON.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                *icon = Some(Icon { hwnd, id: ICON_ID });
            }
            let _ = ready.send(Ok(hwnd));

            let mut message: MSG = std::mem::zeroed();
            loop {
                let got = GetMessageW(&mut message, 0, 0, 0);
                if got <= 0 {
                    break;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_TRAY => {
                let event = (lparam as u32) & 0xffff;
                if event == WM_LBUTTONUP {
                    show_balloon(&status_text());
                } else if event == WM_RBUTTONUP {
                    open_menu(hwnd);
                }
                0
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                {
                    let mut icon = ICON.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    *icon = None;
                }
                unsafe {
                    let data = base(hwnd);
                    let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    /// The icon the programs already wear: extracted from this executable, so
    /// the tray, Explorer, the Start Menu and the Properties tab show one
    /// picture. Only a build without an icon resource falls back to the
    /// generic application icon.
    fn load_app_icon() -> Option<isize> {
        use std::os::windows::ffi::OsStrExt;
        let exe = std::env::current_exe().ok()?;
        let mut wide: Vec<u16> = exe.as_os_str().encode_wide().collect();
        wide.push(0);
        let mut large: isize = 0;
        let count = unsafe {
            ExtractIconExW(wide.as_ptr(), 0, &mut large, std::ptr::null_mut(), 1)
        };
        (count > 0 && large != 0).then_some(large)
    }

    fn open_menu(hwnd: HWND) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu == 0 {
                return;
            }
            let ask = wide(super::ASK_HELP);
            let status = wide(super::STATUS);
            let quit = wide(super::QUIT);
            let _ = AppendMenuW(menu, MF_STRING, 1, ask.as_ptr());
            let _ = AppendMenuW(menu, MF_STRING, 2, status.as_ptr());
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            let _ = AppendMenuW(menu, MF_STRING, 3, quit.as_ptr());
            let mut point: POINT = std::mem::zeroed();
            let _ = GetCursorPos(&mut point);
            let _ = SetForegroundWindow(hwnd);
            // `TPM_RETURNCMD` makes the answer the menu item's id, not a
            // message; the binding types the result as `BOOL` (an `i32`), so
            // the cast is here, once, with the reason.
            let answer = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                hwnd,
                std::ptr::null(),
            );
            let _ = DestroyMenu(menu);
            match answer as u32 {
                1 => ask_for_help(),
                2 => show_balloon(&status_text()),
                3 => std::process::exit(0),
                _ => {}
            }
        }
    }

    fn ask_for_help() {
        let help = ON_HELP
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(callback) = help.as_ref() {
            callback();
        }
        show_balloon("درخواست کمک فرستاده شد.");
    }

    pub fn set_status(online: bool, text: &str) {
        {
            let mut status = STATUS_TEXT
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *status = if online {
                format!("نتساپ کلاس — {text}")
            } else {
                text.to_string()
            };
        }
        let Some(icon) = icon() else {
            return;
        };
        let tip = status_text();
        unsafe {
            let mut data = base(icon.hwnd);
            data.uFlags = NIF_TIP;
            fill(&mut data.szTip, &tip);
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn status_text() -> String {
        let status = STATUS_TEXT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if status.is_empty() {
            super::waiting()
        } else {
            status.clone()
        }
    }

    fn icon() -> Option<Icon> {
        let icon = ICON.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        icon.as_ref().map(|icon| Icon {
            hwnd: icon.hwnd,
            id: icon.id,
        })
    }

    fn show_balloon(text: &str) {
        let Some(icon) = icon() else {
            return;
        };
        unsafe {
            let mut data = base(icon.hwnd);
            data.uFlags = NIF_INFO;
            fill(&mut data.szInfo, text);
            fill(&mut data.szInfoTitle, "نتساپ کلاس");
            data.dwInfoFlags = NIIF_INFO;
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn base(hwnd: HWND) -> NOTIFYICONDATAW {
        unsafe {
            let mut data: NOTIFYICONDATAW = std::mem::zeroed();
            data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = hwnd;
            data.uID = ICON_ID;
            data
        }
    }

    fn fill(buf: &mut [u16], text: &str) {
        let wide: Vec<u16> = text
            .encode_utf16()
            .take(buf.len().saturating_sub(1))
            .collect();
        buf[..wide.len()].copy_from_slice(&wide);
        if wide.len() < buf.len() {
            buf[wide.len()] = 0;
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

/// `rect` and `stop` live on the Windows type; this test measures the icon
/// where it really is, and fails on a machine whose notification area has no
/// room for it instead of pretending the icon is there.
#[cfg(windows)]
#[test]
fn the_notification_area_accepts_the_icon() {
    let tray = start(Box::new(|| {})).expect("the notification area refused the icon");
    let rect = tray
        .rect()
        .expect("the shell does not report where the icon is");
    assert!(
        rect.2 > rect.0 && rect.3 > rect.1,
        "the shell reports an empty rectangle {rect:?}"
    );
    tray.stop();
    std::thread::sleep(std::time::Duration::from_millis(200));
}
