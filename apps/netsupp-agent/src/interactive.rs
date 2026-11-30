//! Student side of classroom interaction (Phase 6A).
//!
//! Two small, topmost Win32 windows — no browser engine, no extra dependency:
//!
//! * **interaction panel** — shows the teacher's question with up to four
//!   answer buttons (or "Got it / Not yet" for a pulse, or "Raise hand" for
//!   a hand request). It also carries an always-available "Raise hand"
//!   button so a student can raise a hand at any time, which is also exposed in
//!   the tray menu.
//! * **ticker** — a one-line bar pinned above the taskbar for class notices.
//!
//! The panel is a *convenience*, not a security boundary; it never intercepts
//! input and can be hidden by the student. Replies travel over the existing
//! session (`InteractiveReply`), and every one is audited by the caller.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use netsupp_protocol::{InteractiveKind, InteractiveRequest};
use tokio::sync::mpsc::UnboundedSender;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, FONT_QUALITY, GetStockObject,
    HBRUSH, HFONT, OUT_TT_PRECIS, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetDlgItem,
    GetMessageW, GetSystemMetrics, HMENU, HWND_TOPMOST, IDC_ARROW, LoadCursorW, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOW, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, WM_APP, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WM_SETFONT, WNDCLASSW, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_VISIBLE, WINDOW_STYLE,
};
use windows::core::{PCWSTR, w};

/// One click from the student, waiting to be turned into `InteractiveReply` by
/// the session task (which owns the encrypted link).
#[derive(Debug, Clone)]
pub struct StudentReply {
    pub id: u64,
    pub kind: InteractiveKind,
    pub choice: Option<u8>,
}

#[derive(Clone)]
struct Panel {
    id: u64,
    kind: InteractiveKind,
    prompt: String,
    options: Vec<String>,
    answered: bool,
}

const WM_REFRESH: u32 = WM_APP + 10;

const ID_PROMPT: i32 = 1;
const ID_FOOTER: i32 = 2;
const ID_FIRST_OPTION: i32 = 100;
const ID_HAND: i32 = 110;
const ID_HIDE: i32 = 120;

const ID_TICKER_LABEL: i32 = 1;

static PANEL: Mutex<Option<Panel>> = Mutex::new(None);
static REPLY: Mutex<Option<UnboundedSender<StudentReply>>> = Mutex::new(None);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static SPAWNED: AtomicBool = AtomicBool::new(false);
static TICKER_WINDOW: AtomicIsize = AtomicIsize::new(0);
static TICKER_TEXT: Mutex<String> = Mutex::new(String::new());

fn handle(value: &AtomicIsize) -> Option<HWND> {
    let raw = value.load(Ordering::SeqCst);
    if raw == 0 {
        None
    } else {
        Some(HWND(raw as *mut c_void))
    }
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    // SAFETY: `hwnd` is our window; `GetDlgItem` returns a child control id.
    unsafe {
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}

fn show_control(hwnd: HWND, id: i32, visible: bool) {
    // SAFETY: our own child control.
    unsafe {
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let _ = ShowWindow(child, if visible { SW_SHOW } else { SW_HIDE });
        }
    }
}

/// Called when a session starts; `None` clears it when the session ends so a
/// stale window can never send on a dead link.
pub fn set_sender(sender: Option<UnboundedSender<StudentReply>>) {
    *REPLY.lock().expect("interactive reply lock") = sender;
}

/// Raise the student's hand without a pending request (`id = 0`).
pub fn raise_hand() -> bool {
    let sender = REPLY.lock().expect("interactive reply lock").clone();
    match sender {
        Some(sender) => sender
            .send(StudentReply {
                id: 0,
                kind: InteractiveKind::Hand,
                choice: None,
            })
            .is_ok(),
        None => false,
    }
}

fn option_labels(kind: InteractiveKind, options: &[String]) -> Vec<String> {
    match kind {
        InteractiveKind::Hand => vec!["Raise hand".to_string()],
        InteractiveKind::Understood => vec!["Got it".to_string(), "Not yet".to_string()],
        InteractiveKind::Poll | InteractiveKind::Quiz => options.iter().take(4).cloned().collect(),
    }
}

fn send_choice(index: u8) -> bool {
    let mut panel = PANEL.lock().expect("interactive panel lock");
    let Some(panel) = panel.as_mut() else {
        return false;
    };
    if panel.answered {
        return false;
    }
    let labels = option_labels(panel.kind, &panel.options);
    if usize::from(index) >= labels.len() {
        return false;
    }
    let sender = REPLY.lock().expect("interactive reply lock").clone();
    let Some(sender) = sender else {
        return false;
    };
    if sender
        .send(StudentReply {
            id: panel.id,
            kind: panel.kind,
            choice: Some(index),
        })
        .is_err()
    {
        return false;
    }
    panel.answered = true;
    true
}

/// Show an interaction request. Repeated calls with the same content just
/// refresh the labels.
pub fn present(request: InteractiveRequest) {
    {
        let mut panel = PANEL.lock().expect("interactive panel lock");
        *panel = Some(Panel {
            id: request.id,
            kind: request.kind,
            prompt: request.prompt,
            options: request.options,
            answered: false,
        });
    }
    if let Some(hwnd) = handle(&WINDOW) {
        // SAFETY: posting to our own window.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_REFRESH, WPARAM(0), LPARAM(0));
        }
    } else {
        spawn_panel();
    }
}

/// Hide the panel when the teacher closes the interaction.
pub fn dismiss(id: u64) {
    {
        let mut panel = PANEL.lock().expect("interactive panel lock");
        let matches = panel
            .as_ref()
            .map(|panel| panel.id == id)
            .unwrap_or(false);
        if !matches {
            return;
        }
        *panel = None;
    }
    if let Some(hwnd) = handle(&WINDOW) {
        // SAFETY: our own window.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Session end: hide both windows and drop the reply channel.
pub fn clear_session() {
    set_sender(None);
    *PANEL.lock().expect("interactive panel lock") = None;
    set_ticker("");
    if let Some(hwnd) = handle(&WINDOW) {
        // SAFETY: our own window.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Set (or clear, with an empty string) the class ticker bar.
pub fn set_ticker(text: &str) {
    {
        let mut current = TICKER_TEXT.lock().expect("ticker text lock");
        if *current == text {
            return;
        }
        *current = text.to_string();
    }
    if let Some(hwnd) = handle(&TICKER_WINDOW) {
        refresh_ticker(hwnd);
        // SAFETY: our own window.
        unsafe {
            let _ = ShowWindow(hwnd, if text.is_empty() { SW_HIDE } else { SW_SHOW });
        }
    } else if !text.is_empty() {
        spawn_ticker();
    }
}

fn refresh(hwnd: HWND) {
    let panel = PANEL.lock().expect("interactive panel lock").clone();
    let Some(panel) = panel else {
        // SAFETY: our own window.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        return;
    };
    set_text(hwnd, ID_PROMPT, &panel.prompt);
    let labels = option_labels(panel.kind, &panel.options);
    for index in 0..4 {
        let id = ID_FIRST_OPTION + index;
        if let Some(label) = labels.get(index as usize) {
            set_text(hwnd, id, label);
            show_control(hwnd, id, true);
        } else {
            show_control(hwnd, id, false);
        }
    }
    set_text(
        hwnd,
        ID_FOOTER,
        if panel.answered {
            "Your answer is saved ✓"
        } else {
            "Choose your answer"
        },
    );
    set_text(hwnd, ID_HAND, "Raise hand");
    set_text(hwnd, ID_HIDE, "Close");
    // SAFETY: our own window; keep it above the class-lock overlay.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let width = GetSystemMetrics(SM_CXSCREEN);
        let height = GetSystemMetrics(SM_CYSCREEN);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            (width - 580).max(10),
            (height - 380).max(10),
            560,
            320,
            SWP_SHOWWINDOW,
        );
    }
}

fn refresh_ticker(hwnd: HWND) {
    let text = TICKER_TEXT.lock().expect("ticker text lock").clone();
    set_text(hwnd, ID_TICKER_LABEL, &text);
}

fn create_child(
    parent: HWND,
    instance: HINSTANCE,
    class: PCWSTR,
    title: &str,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    id: i32,
    font: HFONT,
) -> Option<HWND> {
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: standard child-control creation on the window thread.
    unsafe {
        let child = CreateWindowExW(
            Default::default(),
            class,
            PCWSTR(wide.as_ptr()),
            WINDOW_STYLE(style),
            x,
            y,
            width,
            height,
            Some(parent),
            Some(HMENU(id as isize as *mut c_void)),
            Some(instance),
            None,
        )
        .ok()?;
        if !font.is_invalid() {
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                child,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
        Some(child)
    }
}

fn make_font(size: i32, bold: bool) -> HFONT {
    // SAFETY: creates an owned GDI font; the window thread keeps it for its life.
    unsafe {
        CreateFontW(
            -size,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            FONT_QUALITY(5),
            0,
            w!("Tahoma"),
        )
    }
}

fn spawn_panel() {
    if SPAWNED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("interaction-panel".into())
        .spawn(|| {
            // SAFETY: standard Win32 window bootstrap on a dedicated thread that
            // owns the window for the life of the process.
            unsafe {
                let instance = match GetModuleHandleW(None) {
                    Ok(instance) => HINSTANCE(instance.0),
                    Err(_) => return,
                };
                let class_name = w!("NetSuppInteractionPanel");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(panel_proc),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                    lpszClassName: class_name,
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
                let hwnd = match CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    class_name,
                    w!("NetSupp Classroom — Interaction"),
                    WS_POPUP,
                    0,
                    0,
                    560,
                    320,
                    None,
                    None,
                    Some(instance),
                    None,
                ) {
                    Ok(hwnd) => hwnd,
                    Err(_) => return,
                };
                WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
                let font = make_font(16, false);
                let bold = make_font(18, true);
                // Static prompt (SS_CENTER = 1, SS_NOPREFIX = 0x80).
                create_child(
                    hwnd,
                    instance,
                    w!("STATIC"),
                    "",
                    WS_CHILD.0 | WS_VISIBLE.0 | 0x1 | 0x80,
                    20,
                    14,
                    520,
                    90,
                    ID_PROMPT,
                    bold,
                );
                // Two rows of two option buttons (BS_PUSHBUTTON = 0).
                for index in 0..4 {
                    let column = index % 2;
                    let row = index / 2;
                    let x = if column == 0 { 288 } else { 20 };
                    let y = 112 + row * 56;
                    create_child(
                        hwnd,
                        instance,
                        w!("BUTTON"),
                        "",
                        WS_CHILD.0 | WS_VISIBLE.0,
                        x,
                        y,
                        252,
                        48,
                        ID_FIRST_OPTION + index,
                        font,
                    );
                }
                create_child(
                    hwnd,
                    instance,
                    w!("BUTTON"),
                    "Raise hand",
                    WS_CHILD.0 | WS_VISIBLE.0,
                    288,
                    224,
                    252,
                    40,
                    ID_HAND,
                    font,
                );
                create_child(
                    hwnd,
                    instance,
                    w!("BUTTON"),
                    "Close",
                    WS_CHILD.0 | WS_VISIBLE.0,
                    20,
                    224,
                    120,
                    40,
                    ID_HIDE,
                    font,
                );
                create_child(
                    hwnd,
                    instance,
                    w!("STATIC"),
                    "",
                    WS_CHILD.0 | WS_VISIBLE.0 | 0x1 | 0x80,
                    20,
                    272,
                    520,
                    30,
                    ID_FOOTER,
                    font,
                );
                refresh(hwnd);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                WINDOW.store(0, Ordering::SeqCst);
                SPAWNED.store(false, Ordering::SeqCst);
            }
        })
        .ok();
}

fn spawn_ticker() {
    std::thread::Builder::new()
        .name("class-ticker".into())
        .spawn(|| {
            // SAFETY: standard Win32 window bootstrap on its own thread.
            unsafe {
                let instance = match GetModuleHandleW(None) {
                    Ok(instance) => HINSTANCE(instance.0),
                    Err(_) => return,
                };
                let class_name = w!("NetSuppClassTicker");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(ticker_proc),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                    lpszClassName: class_name,
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
                let hwnd = match CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    class_name,
                    w!("Class ticker"),
                    WS_POPUP,
                    0,
                    0,
                    760,
                    56,
                    None,
                    None,
                    Some(instance),
                    None,
                ) {
                    Ok(hwnd) => hwnd,
                    Err(_) => return,
                };
                TICKER_WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
                let font = make_font(18, false);
                create_child(
                    hwnd,
                    instance,
                    w!("STATIC"),
                    "",
                    WS_CHILD.0 | WS_VISIBLE.0 | 0x1 | 0x80,
                    10,
                    10,
                    740,
                    36,
                    ID_TICKER_LABEL,
                    font,
                );
                refresh_ticker(hwnd);
                let width = GetSystemMetrics(SM_CXSCREEN);
                let height = GetSystemMetrics(SM_CYSCREEN);
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    (width - 760) / 2,
                    height - 96,
                    760,
                    56,
                    SWP_SHOWWINDOW,
                );

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                TICKER_WINDOW.store(0, Ordering::SeqCst);
            }
        })
        .ok();
}

unsafe extern "system" fn panel_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_REFRESH => {
            refresh(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as i32;
            if (ID_FIRST_OPTION..ID_FIRST_OPTION + 4).contains(&id) {
                let index = (id - ID_FIRST_OPTION) as u8;
                if send_choice(index) {
                    refresh(hwnd);
                }
            } else if id == ID_HAND {
                if raise_hand() {
                    set_text(hwnd, ID_FOOTER, "Your hand is raised ✓");
                } else {
                    set_text(hwnd, ID_FOOTER, "Not connected to the class");
                }
            } else if id == ID_HIDE {
                // SAFETY: our own window.
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: our own window; hide instead of destroying so the next
            // request reuses the controls.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            WINDOW.store(0, Ordering::SeqCst);
            // SAFETY: ends this window thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe extern "system" fn ticker_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_CLOSE => {
            // SAFETY: our own window.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            TICKER_WINDOW.store(0, Ordering::SeqCst);
            // SAFETY: ends this window thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Trimmed labels are used by the ticker and the panel; keep the text colour
/// helpers referenced so a future dark theme can reuse them.
#[allow(dead_code)]
fn theme_text(hdc: windows::Win32::Graphics::Gdi::HDC, dark: bool) {
    // SAFETY: caller owns `hdc` for the duration of the paint.
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(if dark { 0x00ff_ffff } else { 0x0000_0000 }));
    }
}
