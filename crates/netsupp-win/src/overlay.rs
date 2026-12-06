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

#[cfg(windows)]
mod shot;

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
        BeginPaint, CLEARTYPE_QUALITY, CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET,
        DeleteObject, EndPaint, FillRect, HDC, HFONT, InvalidateRect, PAINTSTRUCT, PS_SOLID,
        RoundRect, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetMessageW, GetSystemMetrics, GetWindowRect, HWND_TOPMOST, MSG, PostMessageW,
        PostQuitMessage, RegisterClassW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN, SW_SHOW, SetWindowPos, ShowWindow, TranslateMessage, WM_APP, WM_CLOSE,
        WM_DESTROY, WM_LBUTTONUP, WM_PAINT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    use super::Mode;

    /// The dark tokens from `resources/design-tokens.json`, as COLORREF
    /// (0x00BBGGRR). The overlay is the student's whole screen, so it uses the
    /// same canvas, surface, ink, muted and teal as the console instead of a
    /// separate black palette.
    const BG: u32 = 0x000B_0D07;
    const CARD: u32 = 0x0014_170F;
    const CARD_EDGE: u32 = 0x0026_2A1E;
    const INK: u32 = 0x00EC_F1E9;
    const ACCENT: u32 = 0x00C4_E06F;
    const MUTED: u32 = 0x00AA_B39F;
    const GLOW: u32 = 0x0010_1814;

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
        super::shot::capture(hwnd, path)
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
            let card_width = ((width as f32 * 0.66) as i32)
                .clamp(560, 920)
                .min(width - 40);
            let card_height = ((height as f32 * 0.54) as i32)
                .clamp(360, 460)
                .min(height - 40);
            let card_left = (width - card_width) / 2;
            let card_top = (height - card_height) / 2;
            let card = RECT {
                left: card_left,
                top: card_top,
                right: card_left + card_width,
                bottom: card_top + card_height,
            };

            // The card is one quiet surface, with a single teal edge and one
            // copper-free accent: the same hierarchy as the console. A shadow
            // is deliberately a second rounded rectangle, because GDI has no
            // alpha; it reads as depth without a blurred halo.
            let shadow = CreateSolidBrush(0x0007_0A08);
            let shadow_pen = CreatePen(PS_SOLID, 1, 0x0007_0A08);
            let old_brush = SelectObject(dc, shadow as _);
            let old_pen = SelectObject(dc, shadow_pen as _);
            RoundRect(
                dc,
                card.left - 2,
                card.top + 5,
                card.right + 2,
                card.bottom + 5,
                28,
                28,
            );
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            DeleteObject(shadow_pen as _);
            DeleteObject(shadow as _);

            let card_brush = CreateSolidBrush(CARD);
            let card_pen = CreatePen(PS_SOLID, 1, CARD_EDGE);
            let old_brush = SelectObject(dc, card_brush as _);
            let old_pen = SelectObject(dc, card_pen as _);
            RoundRect(dc, card.left, card.top, card.right, card.bottom, 28, 28);
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            DeleteObject(card_pen as _);
            DeleteObject(card_brush as _);

            // A slim accent at the reading edge, kept inside the rounded card.
            let accent = RECT {
                left: card.right - 5,
                top: card.top + 30,
                right: card.right - 2,
                bottom: card.bottom - 30,
            };
            let accent_brush = CreateSolidBrush(ACCENT);
            FillRect(dc, &accent, accent_brush);
            DeleteObject(accent_brush as _);

            let fonts = fonts();
            let badge = 52;
            let badge_left = card.left + (card_width - badge) / 2;
            let badge_top = card.top + 32;
            let badge_brush = CreateSolidBrush(GLOW);
            let badge_pen = CreatePen(PS_SOLID, 1, ACCENT);
            let old_brush = SelectObject(dc, badge_brush as _);
            let old_pen = SelectObject(dc, badge_pen as _);
            RoundRect(
                dc,
                badge_left,
                badge_top,
                badge_left + badge,
                badge_top + badge,
                16,
                16,
            );
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            DeleteObject(badge_pen as _);
            DeleteObject(badge_brush as _);

            let badge_text = RECT {
                left: badge_left,
                top: badge_top + 10,
                right: badge_left + badge,
                bottom: badge_top + badge,
            };
            draw(
                dc,
                "N",
                fonts.body,
                ACCENT,
                badge_text,
                badge_top + 10,
                badge,
            );
            draw(
                dc,
                "نتساپ کلاس",
                fonts.brand,
                MUTED,
                card,
                card.top + 98,
                card_width,
            );
            draw(
                dc,
                match mode {
                    Mode::Lock => super::LOCK_TITLE,
                    Mode::Message => super::MESSAGE_TITLE,
                },
                fonts.title,
                INK,
                card,
                card.top + 128,
                card_width,
            );

            let rule = RECT {
                left: card.left + (card_width - 76) / 2,
                top: card.top + 194,
                right: card.left + (card_width + 76) / 2,
                bottom: card.top + 197,
            };
            let rule_brush = CreateSolidBrush(0x0030_3A2F);
            FillRect(dc, &rule, rule_brush);
            DeleteObject(rule_brush as _);

            draw_body(
                dc,
                &body,
                fonts.body,
                INK,
                card,
                card.top + 218,
                (card_width - 120).max(320),
            );

            let pill_width = 300.min(card_width - 48);
            let pill_left = card.left + (card_width - pill_width) / 2;
            let pill_top = card.bottom - 58;
            let pill_brush = CreateSolidBrush(GLOW);
            let pill_pen = CreatePen(PS_SOLID, 1, CARD_EDGE);
            let old_brush = SelectObject(dc, pill_brush as _);
            let old_pen = SelectObject(dc, pill_pen as _);
            RoundRect(
                dc,
                pill_left,
                pill_top,
                pill_left + pill_width,
                pill_top + 34,
                17,
                17,
            );
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            DeleteObject(pill_pen as _);
            DeleteObject(pill_brush as _);
            let pill = RECT {
                left: pill_left,
                top: pill_top,
                right: pill_left + pill_width,
                bottom: pill_top + 34,
            };
            draw(
                dc,
                match mode {
                    Mode::Lock => super::LOCK_FOOTER,
                    Mode::Message => super::MESSAGE_FOOTER,
                },
                fonts.footer,
                ACCENT,
                pill,
                pill_top + 7,
                pill_width,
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
                line_top += 36;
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
