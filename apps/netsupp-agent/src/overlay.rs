//! Full-screen class-lock / exam notice on the student's desktop.
//!
//! The teacher can cover every classroom screen with one command. The window is
//! topmost, borderless, has no taskbar button and no buttons at all: the student
//! cannot close it, and there is no confirmation prompt. It is a *notice*, not a
//! security boundary — a determined student can still switch windows, because
//! blocking input system-wide needs the kernel driver (see `docs/ROADMAP.md`).
//!
//! Like the broadcast viewer, this is a bare Win32 window: the agent must stay a
//! ~2 MB native binary, so no browser engine is loaded to draw one paragraph.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BLACK_BRUSH, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DT_CENTER,
    DT_NOPREFIX, DT_RTLREADING, DT_WORDBREAK, DeleteObject, DrawTextW, EndPaint, FillRect,
    FONT_QUALITY, GetStockObject, HBRUSH, HDC, HFONT, HGDIOBJ, OUT_TT_PRECIS, PAINTSTRUCT,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, GetSystemMetrics, IDC_ARROW, LoadCursorW, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SetWindowPos, ShowWindow,
    TranslateMessage, WM_CLOSE, WM_DESTROY, WM_PAINT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_VISIBLE, HWND_TOPMOST, SWP_SHOWWINDOW,
};
use windows::core::w;

struct Notice {
    title: String,
    body: String,
}

static NOTICE: Mutex<Option<Notice>> = Mutex::new(None);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn window_handle() -> Option<HWND> {
    let raw = WINDOW.load(Ordering::SeqCst);
    if raw == 0 {
        None
    } else {
        Some(HWND(raw as *mut c_void))
    }
}

/// Cover the desktop with `title` / `body`. Calling it again updates the text.
pub fn show(title: &str, body: &str) {
    *NOTICE.lock().expect("notice lock") = Some(Notice {
        title: if title.trim().is_empty() {
            "The class is locked".to_string()
        } else {
            title.to_string()
        },
        body: body.to_string(),
    });
    if let Some(hwnd) = window_handle() {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, true);
        }
        return;
    }
    spawn_window();
}

/// Remove the cover (teacher ended the lock, or the session closed).
pub fn dismiss() {
    if let Some(hwnd) = window_handle() {
        // SAFETY: posting WM_CLOSE to our own window; the handler destroys it.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn spawn_window() {
    std::thread::Builder::new()
        .name("class-overlay".into())
        .spawn(|| {
            // SAFETY: standard Win32 window bootstrap on a dedicated thread; the
            // thread owns the window for its whole lifetime.
            unsafe {
                let instance = match GetModuleHandleW(None) {
                    Ok(handle) => HINSTANCE(handle.0),
                    Err(_) => return,
                };
                let class_name = w!("NetSuppClassOverlay");
                let wc = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(wndproc),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                    lpszClassName: class_name,
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);

                let width = GetSystemMetrics(SM_CXSCREEN);
                let height = GetSystemMetrics(SM_CYSCREEN);
                let hwnd = match CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    class_name,
                    w!("NetSupp Classroom — Locked"),
                    WS_POPUP | WS_VISIBLE,
                    0,
                    0,
                    width,
                    height,
                    None,
                    None,
                    Some(instance),
                    None,
                ) {
                    Ok(hwnd) => hwnd,
                    Err(_) => return,
                };
                WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, width, height, SWP_SHOWWINDOW);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                WINDOW.store(0, Ordering::SeqCst);
                *NOTICE.lock().expect("notice lock") = None;
            }
        })
        .ok();
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => {
            // SAFETY: called by the system with a valid HWND for this class.
            unsafe { paint(hwnd) };
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(hwnd) };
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

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut rect = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let brush = unsafe { HBRUSH(GetStockObject(BLACK_BRUSH).0) };
    unsafe {
        FillRect(hdc, &rect, brush);
        SetBkMode(hdc, TRANSPARENT);
    }

    let notice = NOTICE.lock().expect("notice lock");
    if let Some(notice) = notice.as_ref() {
        let title_size = (height / 11).clamp(30, 84);
        let body_size = (height / 26).clamp(18, 40);
        let title_font = make_font(title_size, true);
        let body_font = make_font(body_size, false);

        let mut title_rect = RECT {
            left: 40,
            top: (height / 3).max(40),
            right: width - 40,
            bottom: height / 2,
        };
        unsafe {
            SetTextColor(hdc, COLORREF(0x00ff_ffff));
            let previous = windows::Win32::Graphics::Gdi::SelectObject(hdc, HGDIOBJ(title_font.0));
            draw(hdc, &notice.title, &mut title_rect);
            windows::Win32::Graphics::Gdi::SelectObject(hdc, previous);
        }

        let mut body_rect = RECT {
            left: 60,
            top: (height / 2).max(80),
            right: width - 60,
            bottom: height - 90,
        };
        unsafe {
            SetTextColor(hdc, COLORREF(0x00b0_c4d8));
            let previous = windows::Win32::Graphics::Gdi::SelectObject(hdc, HGDIOBJ(body_font.0));
            draw(hdc, &notice.body, &mut body_rect);
            windows::Win32::Graphics::Gdi::SelectObject(hdc, previous);
        }

        let footer_font = make_font((height / 48).clamp(14, 22), false);
        let mut footer_rect = RECT {
            left: 0,
            top: height - 60,
            right: width,
            bottom: height - 14,
        };
        unsafe {
            SetTextColor(hdc, COLORREF(0x0060_6d78));
            let previous = windows::Win32::Graphics::Gdi::SelectObject(hdc, HGDIOBJ(footer_font.0));
            draw(hdc, "NetSupp Classroom — National University of Skills", &mut footer_rect);
            windows::Win32::Graphics::Gdi::SelectObject(hdc, previous);
            let _ = DeleteObject(HGDIOBJ(footer_font.0));
            let _ = DeleteObject(HGDIOBJ(title_font.0));
            let _ = DeleteObject(HGDIOBJ(body_font.0));
            let _ = EndPaint(hwnd, &ps);
        }
    } else {
        let _ = unsafe { EndPaint(hwnd, &ps) };
    }
}

unsafe fn draw(hdc: HDC, text: &str, rect: &mut RECT) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: `wide` outlives the call and `rect` is a valid RECT.
    unsafe {
        DrawTextW(
            hdc,
            &mut wide,
            rect,
            DT_CENTER | DT_WORDBREAK | DT_RTLREADING | DT_NOPREFIX,
        );
    }
}

fn make_font(pixels: i32, bold: bool) -> HFONT {
    // SAFETY: creates an owned GDI font; the caller deletes it after painting.
    unsafe {
        CreateFontW(
            -pixels,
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
            FONT_QUALITY(5), // CLEARTYPE_QUALITY
            0, // DEFAULT_PITCH | FF_DONTCARE
            w!("Tahoma"),
        )
    }
}
