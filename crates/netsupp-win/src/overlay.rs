//! The teacher's lock and message on the student's screen.
//!
//! One borderless topmost window covers the screen and draws the teacher's
//! title and text with GDI: a click closes a message, and a lock waits for
//! the teacher's `unlock`. It is **not** a security boundary: Ctrl+Alt+Del,
//! Alt+Tab and the taskbar can still get around it, and `docs/STATUS.md`
//! says so instead of calling it a lock.
//!
//! `capture_bmp` is the measurement: it renders this window into a file
//! with `PrintWindow`, so the screenshot is of the real drawing code and
//! not of the desktop behind it.

use std::path::Path;

/// A script stops the agent with a kill, so this keeps a lesson's window off
/// the tester's screen the same way `NETSUPP_NO_TRAY` keeps the icon away.
pub const NO_OVERLAY_ENV: &str = "NETSUPP_NO_OVERLAY";

pub const LOCK_TITLE: &str = "کلاس قفل است";
pub const MESSAGE_TITLE: &str = "پیام معلم";
pub const LOCK_FOOTER: &str = "تا بازکردن معلم، کلاس قفل است";
pub const MESSAGE_FOOTER: &str = "برای بستن، کلیک کنید";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Lock,
    Message,
}

pub fn show_lock(body: &str) -> anyhow::Result<()> {
    show(Mode::Lock, body)
}

pub fn show_message(body: &str) -> anyhow::Result<()> {
    show(Mode::Message, body)
}

pub fn hide() {
    imp::hide();
}

pub fn visible() -> bool {
    imp::visible()
}

/// The window rectangle, for the measurement.
pub fn bounds() -> Option<(i32, i32, i32, i32)> {
    imp::bounds()
}

/// Render this window into a BMP file; the script turns it into the PNG the
/// docs keep. It never captures the desktop, only this window.
pub fn capture_bmp(path: &Path) -> anyhow::Result<(i32, i32)> {
    imp::capture_bmp(path)
}

fn show(mode: Mode, body: &str) -> anyhow::Result<()> {
    imp::show(mode, body)
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use super::Mode;

    pub fn show(_mode: Mode, _body: &str) -> anyhow::Result<()> {
        anyhow::bail!("the overlay is a Windows detail")
    }

    pub fn hide() {}

    pub fn visible() -> bool {
        false
    }

    pub fn bounds() -> Option<(i32, i32, i32, i32)> {
        None
    }

    pub fn capture_bmp(_path: &Path) -> anyhow::Result<(i32, i32)> {
        anyhow::bail!("the overlay is a Windows detail")
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::path::Path;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::{Mutex, mpsc};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{
        ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM,
    };
    use windows_sys::Win32::Globalization::{
        SCRIPT_CONTROL, SCRIPT_STATE, SSA_FALLBACK, SSA_GLYPHS, SSA_RTL, ScriptString_pSize,
        ScriptStringAnalyse, ScriptStringFree, ScriptStringOut,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CLEARTYPE_QUALITY,
        CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint, FillRect, GetDC, GetDIBits, HDC, HFONT,
        InvalidateRect, PAINTSTRUCT, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows_sys::Win32::Storage::Xps::PrintWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetMessageW, GetSystemMetrics, GetWindowRect, HWND_TOPMOST, MSG, PW_RENDERFULLCONTENT,
        PostMessageW, PostQuitMessage, RegisterClassW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOW, SetWindowPos, ShowWindow, TranslateMessage,
        WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_PAINT, WNDCLASSW, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };

    use super::Mode;

    /// The dark tokens: `bg`، `ink`، `accent`، `muted` from
    /// `resources/design-tokens.json`, as COLORREF (BGR).
    const BG: u32 = 0x0014_0F0B;
    const INK: u32 = 0x00EB_E7E5;
    const ACCENT: u32 = 0x00FC_B4A5;
    const MUTED: u32 = 0x00C9_B3A3;

    const WM_SHOW: u32 = WM_APP + 2;

    struct Content {
        mode: Mode,
        body: String,
    }

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static CONTENT: Mutex<Option<Content>> = Mutex::new(None);

    pub fn show(mode: Mode, body: &str) -> anyhow::Result<()> {
        {
            let mut content = CONTENT
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *content = Some(Content {
                mode,
                body: body.to_string(),
            });
        }
        let hwnd = WINDOW.load(Ordering::Acquire);
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd, WM_SHOW, 0, 0);
            }
            return Ok(());
        }
        let (ready_tx, ready_rx) = mpsc::channel::<Result<HWND, String>>();
        std::thread::Builder::new()
            .name("netsupp-overlay".to_string())
            .spawn(move || run(ready_tx))
            .map_err(|err| anyhow::anyhow!("the overlay thread could not start: {err}"))?;
        let hwnd = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| anyhow::anyhow!("the overlay did not answer in time"))?
            .map_err(anyhow::Error::msg)?;
        WINDOW.store(hwnd, Ordering::Release);
        Ok(())
    }

    pub fn hide() {
        // Clear the handle before the window thread destroys it. A new show
        // may then create the next window without racing the old WM_DESTROY.
        let hwnd = WINDOW.swap(0, Ordering::AcqRel);
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
    }

    pub fn visible() -> bool {
        WINDOW.load(Ordering::Acquire) != 0
    }

    pub fn bounds() -> Option<(i32, i32, i32, i32)> {
        let hwnd = WINDOW.load(Ordering::Acquire);
        if hwnd == 0 {
            return None;
        }
        unsafe {
            let mut rect: RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return None;
            }
            Some((rect.left, rect.top, rect.right, rect.bottom))
        }
    }

    pub fn capture_bmp(path: &Path) -> anyhow::Result<(i32, i32)> {
        let hwnd = WINDOW.load(Ordering::Acquire);
        if hwnd == 0 {
            anyhow::bail!("the overlay is not on screen");
        }
        unsafe {
            let mut rect: RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut rect) == 0 {
                anyhow::bail!("the overlay window has no rectangle");
            }
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width <= 0 || height <= 0 {
                anyhow::bail!("the overlay window has an empty rectangle");
            }
            let screen = GetDC(0);
            if screen == 0 {
                anyhow::bail!("the screen could not be read");
            }
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            if memory == 0 || bitmap == 0 {
                if bitmap != 0 {
                    DeleteObject(bitmap as _);
                }
                if memory != 0 {
                    DeleteDC(memory);
                }
                ReleaseDC(0, screen);
                anyhow::bail!("the capture surface could not be made");
            }
            let old = SelectObject(memory, bitmap as _);
            let drawn = PrintWindow(hwnd, memory, PW_RENDERFULLCONTENT);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
            let lines = if drawn == 0 {
                0
            } else {
                GetDIBits(
                    memory,
                    bitmap,
                    0,
                    height as u32,
                    pixels.as_mut_ptr() as *mut c_void,
                    &mut info,
                    DIB_RGB_COLORS,
                )
            };
            SelectObject(memory, old);
            DeleteObject(bitmap as _);
            DeleteDC(memory);
            ReleaseDC(0, screen);
            if drawn == 0 || lines == 0 {
                anyhow::bail!("the window could not be rendered");
            }
            let file = std::fs::File::create(path)
                .map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))?;
            let mut writer = std::io::BufWriter::new(file);
            write_bmp(&mut writer, width, height, &pixels)?;
            Ok((width, height))
        }
    }

    fn write_bmp(
        writer: &mut impl std::io::Write,
        width: i32,
        height: i32,
        pixels: &[u8],
    ) -> anyhow::Result<()> {
        let size = 54u32 + (pixels.len() as u32);
        writer.write_all(b"BM")?;
        writer.write_all(&size.to_le_bytes())?;
        writer.write_all(&[0, 0, 0, 0])?;
        writer.write_all(&54u32.to_le_bytes())?;
        writer.write_all(&40u32.to_le_bytes())?;
        writer.write_all(&width.to_le_bytes())?;
        writer.write_all(&height.to_le_bytes())?;
        writer.write_all(&1u16.to_le_bytes())?;
        writer.write_all(&32u16.to_le_bytes())?;
        writer.write_all(&0u32.to_le_bytes())?;
        writer.write_all(&(pixels.len() as u32).to_le_bytes())?;
        writer.write_all(&[0u8; 16])?;
        writer.write_all(pixels)?;
        writer.flush()?;
        Ok(())
    }

    fn run(ready: mpsc::Sender<Result<HWND, String>>) {
        unsafe {
            let instance =
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
            let class_name = wide("NetSuppOverlayWindow");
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
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                let _ = ready.send(Err("the overlay class could not be registered".into()));
                return;
            }
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_POPUP,
                x,
                y,
                width,
                height,
                0,
                0,
                instance,
                std::ptr::null(),
            );
            if hwnd == 0 {
                let _ = ready.send(Err("the overlay window could not be created".into()));
                return;
            }
            ShowWindow(hwnd, SW_SHOW);
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, width, height, 0);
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
            WM_PAINT => {
                unsafe { paint(hwnd) };
                0
            }
            WM_SHOW => {
                unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                0
            }
            WM_LBUTTONUP => {
                let is_message = {
                    let content = CONTENT
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    matches!(
                        content.as_ref().map(|content| content.mode),
                        Some(Mode::Message)
                    )
                };
                if is_message {
                    unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
                }
                0
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                let _ = WINDOW.compare_exchange(hwnd, 0, Ordering::AcqRel, Ordering::Acquire);
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    unsafe fn paint(hwnd: HWND) {
        unsafe {
            let mut paint: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut paint);
            if dc == 0 {
                return;
            }
            let mut client: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut client);
            let brush = CreateSolidBrush(BG);
            FillRect(dc, &client, brush);
            DeleteObject(brush as _);
            SetBkMode(dc, TRANSPARENT as i32);

            let content = {
                let held = CONTENT
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                held.as_ref()
                    .map(|content| (content.mode, content.body.clone()))
            };
            let Some((mode, body)) = content else {
                EndPaint(hwnd, &paint);
                return;
            };
            let width = client.right - client.left;
            let height = client.bottom - client.top;
            let fonts = fonts();
            draw(
                dc,
                "نتساپ کلاس",
                fonts.brand,
                MUTED,
                client,
                (height as f32 * 0.28) as i32,
                width,
            );
            draw(
                dc,
                match mode {
                    Mode::Lock => super::LOCK_TITLE,
                    Mode::Message => super::MESSAGE_TITLE,
                },
                fonts.title,
                INK,
                client,
                (height as f32 * 0.35) as i32,
                width,
            );
            draw_body(
                dc,
                &body,
                fonts.body,
                INK,
                client,
                (height as f32 * 0.46) as i32,
                (width as f32 * 0.7) as i32,
            );
            draw(
                dc,
                match mode {
                    Mode::Lock => super::LOCK_FOOTER,
                    Mode::Message => super::MESSAGE_FOOTER,
                },
                fonts.footer,
                ACCENT,
                client,
                (height as f32 * 0.86) as i32,
                width,
            );
            release(&fonts);
            EndPaint(hwnd, &paint);
        }
    }

    /// One line through UniScribe, which reorders a right-to-left sentence
    /// and joins the Persian letters; GDI's own `DrawText` joins but leaves
    /// the words in typing order, which is why the overlay uses this.
    unsafe fn draw(
        dc: HDC,
        text: &str,
        font: HFONT,
        colour: u32,
        client: RECT,
        top: i32,
        width: i32,
    ) {
        unsafe {
            SelectObject(dc, font as _);
            SetTextColor(dc, colour);
            if let Some(mut analysis) = analysis_for(dc, text) {
                let width_of_text = measure(analysis);
                let left = client.left + (width - width_of_text) / 2;
                // A null rectangle is "no clipping": the size UniScribe
                // reports and the size the engine draws must agree, and an
                // empty rectangle would silently clip the line away.
                let drawn = ScriptStringOut(analysis, left, top, 0, std::ptr::null(), 0, 0, 0);
                if std::env::var_os("NETSUPP_OVERLAY_DEBUG").is_some() {
                    eprintln!(
                        "overlay: text={text:?} measure={width_of_text} left={left} out={drawn:#x}"
                    );
                }
                ScriptStringFree(&mut analysis);
            }
        }
    }

    /// A paragraph: words are measured with the same engine and wrapped,
    /// so a long message does not run off the screen.
    unsafe fn draw_body(
        dc: HDC,
        body: &str,
        font: HFONT,
        colour: u32,
        client: RECT,
        top: i32,
        max_width: i32,
    ) {
        unsafe {
            SelectObject(dc, font as _);
            SetTextColor(dc, colour);
            let mut lines: Vec<String> = Vec::new();
            let mut current = String::new();
            for word in body.split_whitespace() {
                let candidate = if current.is_empty() {
                    word.to_string()
                } else {
                    format!("{current} {word}")
                };
                let width = analysis_for(dc, &candidate).map_or(0, |mut analysis| {
                    let width = measure(analysis);
                    ScriptStringFree(&mut analysis);
                    width
                });
                if !current.is_empty() && width > max_width {
                    lines.push(std::mem::take(&mut current));
                    current = word.to_string();
                } else {
                    current = candidate;
                }
            }
            if !current.is_empty() {
                lines.push(current);
            }
            let mut line_top = top;
            for line in lines {
                if let Some(mut analysis) = analysis_for(dc, &line) {
                    let width_of_text = measure(analysis);
                    let left = client.left + ((client.right - client.left) - width_of_text) / 2;
                    ScriptStringOut(analysis, left, line_top, 0, std::ptr::null(), 0, 0, 0);
                    ScriptStringFree(&mut analysis);
                }
                line_top += 38;
            }
        }
    }

    unsafe fn analysis_for(dc: HDC, text: &str) -> Option<*mut c_void> {
        unsafe {
            let wide: Vec<u16> = text.encode_utf16().collect();
            if wide.is_empty() {
                return None;
            }
            let control: SCRIPT_CONTROL = std::mem::zeroed();
            // `SSA_RTL` only flags the string as right-to-left; the base
            // direction comes from the state's own bidi-level, one for RTL.
            let mut state: SCRIPT_STATE = std::mem::zeroed();
            state._bitfield = 1;
            let mut analysis: *mut c_void = std::ptr::null_mut();
            let result = ScriptStringAnalyse(
                dc,
                wide.as_ptr() as *const c_void,
                wide.len() as i32,
                3 * wide.len() as i32 / 2 + 16,
                -1,
                SSA_GLYPHS | SSA_RTL | SSA_FALLBACK,
                0,
                &control,
                &state,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                &mut analysis,
            );
            if result < 0 || analysis.is_null() {
                if std::env::var_os("NETSUPP_OVERLAY_DEBUG").is_some() {
                    eprintln!(
                        "overlay: ScriptStringAnalyse failed: {result:#x} len={}",
                        wide.len()
                    );
                }
                None
            } else {
                Some(analysis)
            }
        }
    }

    unsafe fn measure(analysis: *const c_void) -> i32 {
        unsafe {
            let size = ScriptString_pSize(analysis);
            if size.is_null() { 0 } else { (*size).cx }
        }
    }

    struct Fonts {
        brand: HFONT,
        title: HFONT,
        body: HFONT,
        footer: HFONT,
    }

    fn fonts() -> Fonts {
        unsafe {
            let brand = CreateFontW(
                -18,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            );
            let title = CreateFontW(
                -44,
                0,
                0,
                0,
                700,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            );
            let body = CreateFontW(
                -24,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            );
            let footer = CreateFontW(
                -18,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            );
            Fonts {
                brand,
                title,
                body,
                footer,
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn release(fonts: &Fonts) {
        unsafe {
            for font in [fonts.brand, fonts.title, fonts.body, fonts.footer] {
                if font != 0 {
                    DeleteObject(font as _);
                }
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn the_teacher_message_covers_the_screen_and_closes() {
    show_message("لطفاً تمرین ۳ را دوباره بخوانید.").expect("the overlay window");
    let (left, top, right, bottom) = bounds().expect("the overlay rectangle");
    assert!(
        right > left && bottom > top,
        "the overlay hides nothing: {left},{top},{right},{bottom}"
    );
    std::thread::sleep(std::time::Duration::from_millis(150));
    hide();
    std::thread::sleep(std::time::Duration::from_millis(250));
    assert!(!visible(), "the overlay stayed after it was closed");
}
