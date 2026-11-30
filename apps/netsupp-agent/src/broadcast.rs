//! Full-screen viewer for the teacher's broadcast (Phase 5).
//!
//! The agent is a background service with no UI, so the viewer is a bare Win32
//! popup: topmost, borderless, no taskbar button, covering the primary monitor.
//! It is created on the first received frame and destroyed on the final one —
//! nothing is allocated while no lesson is being broadcast.
//!
//! Why not a WebView2 window here: decoding a JPEG and blitting it with
//! `StretchDIBits` costs a few megabytes and one thread. Pulling a browser engine
//! onto every student machine to show a picture would defeat the whole point of
//! the 1.9 MB agent.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, GetStockObject, HDC, SRCCOPY,
    StretchDIBits, BLACK_BRUSH,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, GetSystemMetrics, IDC_ARROW, LoadCursorW, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW,
    SetWindowPos, ShowCursor, ShowWindow, TranslateMessage, WM_CLOSE, WM_DESTROY, WM_PAINT,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE, HWND_TOPMOST,
};
use windows::core::w;

/// Decoded frame waiting to be painted. Kept as raw RGB because that is exactly
/// what `StretchDIBits` wants — no per-paint conversion.
struct Frame {
    pixels: Vec<u8>,
    width: i32,
    height: i32,
}

static FRAME: Mutex<Option<Frame>> = Mutex::new(None);
static VIEWER: AtomicIsize = AtomicIsize::new(0);
static FRAMES_SHOWN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn viewer_handle() -> Option<HWND> {
    let raw = VIEWER.load(Ordering::SeqCst);
    if raw == 0 {
        None
    } else {
        Some(HWND(raw as *mut c_void))
    }
}

/// Show one broadcast frame. Returns false when the JPEG could not be decoded
/// (a corrupt frame must never take the agent down).
pub fn present(jpeg: &[u8]) -> bool {
    let Ok(image) = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg) else {
        return false;
    };
    let rgb = image.to_rgb8();
    let width = rgb.width() as i32;
    let height = rgb.height() as i32;
    if width <= 0 || height <= 0 {
        return false;
    }
    *FRAME.lock().expect("frame lock") = Some(Frame {
        pixels: rgb.into_raw(),
        width,
        height,
    });

    let shown = FRAMES_SHOWN.fetch_add(1, Ordering::Relaxed) + 1;
    if shown == 1 {
        tracing::info!("teacher broadcast started on this device");
    }
    if viewer_handle().is_none() {
        spawn_viewer();
        // The window paints from FRAME on its first WM_PAINT, so no explicit
        // invalidate is needed on creation.
        return true;
    }
    if let Some(hwnd) = viewer_handle() {
        // SAFETY: the handle came from CreateWindowExW on the viewer thread and is
        // cleared under WM_DESTROY; an invalid handle is ignored above.
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
        }
    }
    true
}

/// Close the viewer (broadcast finished or the session dropped).
pub fn dismiss() {
    let shown = FRAMES_SHOWN.swap(0, Ordering::Relaxed);
    if shown > 0 {
        tracing::info!(frames = shown, "teacher broadcast ended on this device");
    }
    if let Some(hwnd) = viewer_handle() {
        // SAFETY: posting WM_CLOSE to our own window; the handler destroys it.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn spawn_viewer() {
    std::thread::Builder::new()
        .name("broadcast-viewer".into())
        .spawn(|| {
            // SAFETY: standard Win32 window bootstrap on a dedicated thread. The
            // thread owns the window's lifetime and exits with its message loop.
            unsafe {
                let instance = match GetModuleHandleW(None) {
                    Ok(handle) => HINSTANCE(handle.0),
                    Err(_) => return,
                };
                let class_name = w!("NetSuppBroadcastViewer");
                let wc = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(wndproc),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                        GetStockObject(BLACK_BRUSH).0,
                    ),
                    lpszClassName: class_name,
                    ..Default::default()
                };
                // A duplicate registration (previous broadcast) is fine.
                let _ = RegisterClassW(&wc);

                let width = GetSystemMetrics(SM_CXSCREEN);
                let height = GetSystemMetrics(SM_CYSCREEN);
                let hwnd = match CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    class_name,
                    w!("Teacher screen — NetSupp"),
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
                VIEWER.store(hwnd.0 as isize, Ordering::SeqCst);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    width,
                    height,
                    windows::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW,
                );
                // Hide the pointer so it does not sit in the middle of the lesson.
                ShowCursor(false);

                let mut msg = MSG::default();
                // GetMessageW returns 0 on WM_QUIT and -1 on error; both end the loop.
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                ShowCursor(true);
                VIEWER.store(0, Ordering::SeqCst);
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
            VIEWER.store(0, Ordering::SeqCst);
            // SAFETY: ends the message loop of the viewer thread.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe fn paint(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};

    let mut ps = PAINTSTRUCT::default();
    let hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut rect = windows::Win32::Foundation::RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
    let (client_w, client_h) = (rect.right - rect.left, rect.bottom - rect.top);

    let guard = FRAME.lock().expect("frame lock");
    if let Some(frame) = guard.as_ref() {
        // Fill the letterbox with black by stretching into a centred rect that
        // keeps the aspect ratio (a 16:9 frame on a 4:3 projector must not look
        // squashed).
        let (draw_w, draw_h, x, y) = fit(frame.width, frame.height, client_w, client_h);
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: frame.width,
            // Negative height = top-down rows, matching image's buffer.
            biHeight: -frame.height,
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        // SAFETY: pixels holds width*height*3 bytes and lives for the call.
        unsafe {
            StretchDIBits(
                hdc,
                x,
                y,
                draw_w,
                draw_h,
                0,
                0,
                frame.width,
                frame.height,
                Some(frame.pixels.as_ptr() as *const c_void),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            let _ = EndPaint(hwnd, &ps);
        }
    } else {
        // Black screen while the first frame is on its way.
        let _ = unsafe { windows::Win32::Graphics::Gdi::FillRect(hdc, &rect, sol_black()) };
        let _ = unsafe { EndPaint(hwnd, &ps) };
    }
}

fn sol_black() -> windows::Win32::Graphics::Gdi::HBRUSH {
    unsafe { windows::Win32::Graphics::Gdi::HBRUSH(GetStockObject(BLACK_BRUSH).0) }
}

/// Centre a `sw×sh` image in a `dw×dh` area without changing its aspect ratio.
fn fit(sw: i32, sh: i32, dw: i32, dh: i32) -> (i32, i32, i32, i32) {
    if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 {
        return (dw.max(1), dh.max(1), 0, 0);
    }
    let scale = (dw as f32 / sw as f32).min(dh as f32 / sh as f32);
    let w = ((sw as f32 * scale) as i32).clamp(1, dw);
    let h = ((sh as f32 * scale) as i32).clamp(1, dh);
    ((w), (h), (dw - w) / 2, (dh - h) / 2)
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn fit_preserves_aspect_ratio_and_centres() {
        // 16:9 into 4:3: full width, letterboxed vertically.
        let (w, h, x, y) = fit(1920, 1080, 1024, 768);
        assert_eq!((w, h), (1024, 576));
        assert_eq!((x, y), (0, (768 - 576) / 2));
    }

    #[test]
    fn fit_handles_degenerate_input() {
        assert_eq!(fit(0, 0, 800, 600), (800, 600, 0, 0));
    }

    #[test]
    fn fit_pillarboxes_tall_images() {
        let (w, h, x, _) = fit(1080, 1920, 1000, 800);
        assert_eq!(h, 800);
        assert_eq!(w, 450);
        assert_eq!(x, (1000 - 450) / 2);
    }
}
