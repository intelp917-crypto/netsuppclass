//! The setup window: a minimal, RTL, GDI+ drawn wizard.
//!
//! One screen: choose “teacher” or “student”, type the class code, install.
//! Everything is drawn with GDI+ (correct Persian shaping, antialiasing) into a
//! plain Win32 window, so the installer stays a small native binary and never
//! opens a browser, PowerShell or a console.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use windows::core::{PCWSTR, w};
use windows::Win32::Foundation::{
    HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush, DIB_RGB_COLORS,
    DEFAULT_CHARSET, DeleteDC, DeleteObject, EndPaint, FF_DONTCARE, GetDC, HBITMAP, HDC, HGDIOBJ,
    InvalidateRect, OUT_TT_PRECIS, PAINTSTRUCT, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::Graphics::GdiPlus::{
    FillModeAlternate, FontStyleBold, FontStyleRegular, GdiplusStartup, GdiplusStartupInput, GpBrush,
    GpFont, GpFontFamily, GpGraphics, GpImage, GpPath, GpPen, GpSolidFill, GpStringFormat, GdipAddPathArc,
    GdipClosePathFigure, GdipCreateBitmapFromFile, GdipCreateFont, GdipCreateFontFamilyFromName,
    GdipCreateFromHDC, GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat,
    GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath,
    GdipDeletePen, GdipDeleteStringFormat, GdipDisposeImage, GdipDrawImageRectI, GdipDrawLine,
    GdipFillRectangle,
    GdipDrawPath, GdipDrawString, GdipFillEllipse, GdipFillPath, GdipGraphicsClear,
    GdipSetInterpolationMode, GdipSetSmoothingMode, GdipSetStringFormatAlign, GdipSetStringFormatFlags,
    GdipSetStringFormatLineAlign, GdipSetTextRenderingHint, InterpolationModeHighQualityBicubic,
    RectF, SmoothingModeAntiAlias, StringAlignmentCenter, StringAlignmentFar, StringAlignmentNear,
    TextRenderingHintAntiAliasGridFit, UnitPixel,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, ES_AUTOHSCROLL, ES_CENTER, ES_UPPERCASE, GWLP_USERDATA, GetClientRect,
    GetMessageW, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, HMENU, IDC_ARROW,
    IDC_HAND, KillTimer, LoadCursorW, MSG, PostQuitMessage, RegisterClassW, SW_HIDE, SW_SHOW,
    SendMessageW, SetCursor, SetTimer, SetWindowLongPtrW, ShowWindow, TranslateMessage, WM_CLOSE,
    WM_COMMAND, WM_CREATE, WM_DESTROY, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_SETFONT, WM_TIMER, WNDCLASSW,
    WINDOW_STYLE, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_SYSMENU, WS_VISIBLE,
};

use crate::install::{Role, VERSION};

pub const LOGICAL_W: f32 = 900.0;
pub const LOGICAL_H: f32 = 620.0;
const EDIT_ID: usize = 101;
const TIMER_ID: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Install,
    Uninstall,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Idle,
    Working,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    TeacherCard,
    StudentCard,
    Install,
    Cancel,
    Finish,
}

pub struct Job {
    pub percent: u8,
    pub label: String,
    pub result: Option<Result<(), String>>,
}

/// One off-screen frame. Every paint goes into this surface and is copied to the
/// window in a single `BitBlt`, which is what removes the flashing: GDI+ draws
/// anti-aliased text and rounded paths straight into the window otherwise, so
/// each redraw was visible as a partial frame.
struct FrameBuffer {
    hdc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    width: i32,
    height: i32,
}

impl FrameBuffer {
    fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        // The off-screen surface must be a real 32-bit colour bitmap. Asking
        // `CreateCompatibleBitmap` for one with a *memory* DC as the reference
        // returns a one-bit monochrome bitmap — every colour collapses to black
        // and white, which is exactly what the wizard used to show. A DIB
        // section with an explicit 32-bit header cannot fall into that trap.
        unsafe {
            let screen = GetDC(None);
            let hdc = CreateCompatibleDC(Some(screen));
            let _ = ReleaseDC(None, screen);
            if hdc.is_invalid() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(hdc);
                return None;
            };
            let previous = SelectObject(hdc, HGDIOBJ(bitmap.0));
            Some(Self {
                hdc,
                bitmap,
                previous,
                width,
                height,
            })
        }
    }
}

impl Drop for FrameBuffer {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.hdc, self.previous);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.hdc);
        }
    }
}

pub struct Ui {
    pub mode: Mode,
    pub role: Role,
    pub phase: Phase,
    pub percent: u8,
    pub status: String,
    pub error: Option<String>,
    pub hover: Option<Hit>,
    pub code: String,
    pub install_dir: PathBuf,
    pub payload_dir: PathBuf,
    pub icon: Option<PathBuf>,
    pub dpi: f32,
    pub edit: HWND,
    pub job: Arc<Mutex<Job>>,
    pub purge: bool,
    preview: bool,
    frame: Option<FrameBuffer>,
}

impl Ui {
    pub fn new(
        mode: Mode,
        role: Role,
        install_dir: PathBuf,
        payload_dir: PathBuf,
        purge: bool,
    ) -> Self {
        let icon = payload_dir.join("netsupp.ico");
        Self {
            mode,
            role,
            phase: Phase::Idle,
            percent: 0,
            status: String::new(),
            error: None,
            hover: None,
            code: String::new(),
            install_dir,
            payload_dir,
            icon: icon.is_file().then_some(icon),
            dpi: 96.0,
            edit: HWND::default(),
            job: Arc::new(Mutex::new(Job {
                percent: 0,
                label: String::new(),
                result: None,
            })),
            purge,
            preview: false,
            frame: None,
        }
    }

    pub fn preview(mode: Mode, role: Role, phase: Phase, percent: u8) -> Self {
        let mut ui = Ui::new(
            mode,
            role,
            PathBuf::from(r"C:\Program Files\NetSupp"),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(PathBuf::from))
                .unwrap_or_default(),
            false,
        );
        ui.phase = phase;
        ui.percent = percent;
        ui.preview = true;
        if matches!(phase, Phase::Working) {
            ui.status = "در حال نصب…".into();
        }
        ui
    }

    fn code_valid(&self) -> bool {
        self.code.len() == 6 && self.code.chars().all(|c| c.is_ascii_alphanumeric())
    }

    fn can_install(&self) -> bool {
        self.mode == Mode::Uninstall || !self.role.is_student() || self.code_valid()
    }

    /// A DC holding the previous frame, recreated only when the window resizes.
    fn frame_dc(&mut self, width: i32, height: i32) -> Option<HDC> {
        let stale = match &self.frame {
            Some(frame) => frame.width != width || frame.height != height,
            None => true,
        };
        if stale {
            self.frame = FrameBuffer::new(width, height);
        }
        self.frame.as_ref().map(|frame| frame.hdc)
    }
}


#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

unsafe fn set_quality(g: *mut GpGraphics) {
    unsafe {
        let _ = GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        let _ = GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
        let _ = GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
    }
}

unsafe fn brush(color: u32) -> *mut GpBrush {
    let mut b: *mut GpSolidFill = std::ptr::null_mut();
    unsafe {
        let _ = GdipCreateSolidFill(color, &mut b);
    }
    b.cast()
}

unsafe fn delete_brush(b: *mut GpBrush) {
    if !b.is_null() {
        unsafe {
            let _ = GdipDeleteBrush(b);
        }
    }
}

unsafe fn text(
    g: *mut GpGraphics,
    value: &str,
    size: f32,
    bold: bool,
    color: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    align: Align,
    rtl: bool,
) {
    if value.is_empty() || w <= 0.0 || h <= 0.0 {
        return;
    }
    // A Persian block keeps its alignment meaning: GDI+ swaps Near and Far for a
    // right-to-left format string, which lands the text on the mirrored edge.
    // A Latin block (version, port, class code) draws forwards and so has to
    // swap its own alignment instead.
    let x = mx(x, w);
    let align = if rtl { align } else { mirrored_align(align) };
    // Persian below 12px reads as noise at Windows DPI; nothing in this window
    // may ask for it. Titles are well above the floor, so only captions move.
    let size = size.max(12.5);
    unsafe {
        let mut family: *mut GpFontFamily = std::ptr::null_mut();
        let family_name = w!("Segoe UI");
        if GdipCreateFontFamilyFromName(family_name, std::ptr::null_mut(), &mut family).0 != 0 {
            return;
        }
        let mut font: *mut GpFont = std::ptr::null_mut();
        let style = if bold { FontStyleBold.0 } else { FontStyleRegular.0 };
        if GdipCreateFont(family, size, style, UnitPixel, &mut font).0 != 0 {
            let _ = GdipDeleteFontFamily(family);
            return;
        }
        let mut format: *mut GpStringFormat = std::ptr::null_mut();
        let _ = GdipCreateStringFormat(0, 0, &mut format);
        // Wrap: a caption that does not fit should take a second line, not lose
        // its last words at the edge of the card.
        // 0x00000001 is GDI+'s StringFormatFlagsDirectionRightToLeft: the
        // paragraph runs right to left, so a mixed line (a number inside a
        // Persian sentence) keeps its place instead of jumping to the wrong end.
        let _ = GdipSetStringFormatFlags(format, if rtl { 1 } else { 0 });
        let alignment = match align {
            Align::Center => StringAlignmentCenter,
            Align::Right => StringAlignmentFar,
            Align::Left => StringAlignmentNear,
        };
        let _ = GdipSetStringFormatAlign(format, alignment);
        let _ = GdipSetStringFormatLineAlign(format, StringAlignmentNear);
        let b = brush(color);
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let rect = RectF {
            X: x,
            Y: y,
            Width: w,
            Height: h,
        };
        let _ = GdipDrawString(
            g,
            PCWSTR(utf16.as_ptr()),
            utf16.len() as i32,
            font,
            &rect,
            format,
            b,
        );
        delete_brush(b);
        let _ = GdipDeleteStringFormat(format);
        let _ = GdipDeleteFont(font);
        let _ = GdipDeleteFontFamily(family);
    }
}

unsafe fn rounded(
    g: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    fill: Option<u32>,
    stroke: Option<(u32, f32)>,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let x = mx(x, w);
    unsafe {
        let mut path: *mut GpPath = std::ptr::null_mut();
        if GdipCreatePath(FillModeAlternate, &mut path).0 != 0 {
            return;
        }
        let d = (r * 2.0).min(w).min(h);
        let _ = GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        let _ = GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        let _ = GdipClosePathFigure(path);

        if let Some(color) = fill {
            let b = brush(color);
            let _ = GdipFillPath(g, b, path);
            delete_brush(b);
        }
        if let Some((color, width)) = stroke {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color, width, UnitPixel, &mut pen).0 == 0 {
                let _ = GdipDrawPath(g, pen, path);
                let _ = GdipDeletePen(pen);
            }
        }
        let _ = GdipDeletePath(path);
    }
}

/// A filled rectangle. `rounded` with a zero radius builds an empty path, so
/// bands and hairlines need a real rectangle call instead.
unsafe fn fill_rect(g: *mut GpGraphics, x: f32, y: f32, w: f32, h: f32, color: u32) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let x = mx(x, w);
    unsafe {
        let b = brush(color);
        let _ = GdipFillRectangle(g, b, x, y, w, h);
        delete_brush(b);
    }
}

unsafe fn circle(g: *mut GpGraphics, x: f32, y: f32, d: f32, fill: u32) {
    let x = mx(x, d);
    unsafe {
        let b = brush(fill);
        let _ = GdipFillEllipse(g, b, x, y, d, d);
        delete_brush(b);
    }
}

unsafe fn line(
    g: *mut GpGraphics,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    width: f32,
    color: u32,
) {
    let x1 = mx(x1, 0.0);
    let x2 = mx(x2, 0.0);
    line_raw(g, x1, y1, x2, y2, width, color);
}

/// A line at exactly these pixel coordinates, with no mirroring applied. Used
/// by the ticks, which keep their own shape and only move to the mirrored spot.
unsafe fn line_raw(
    g: *mut GpGraphics,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    width: f32,
    color: u32,
) {
    unsafe {
        let mut pen: *mut GpPen = std::ptr::null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut pen).0 == 0 {
            let _ = GdipDrawLine(g, pen, x1, y1, x2, y2);
            let _ = GdipDeletePen(pen);
        }
    }
}


use std::os::windows::ffi::OsStrExt;

// ---------------------------------------------------------------------------
// Scene
// ---------------------------------------------------------------------------

use crate::theme::*;

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------
//
// One design, two halves: a deep indigo rail that names the product and the
// steps, and a white work area where the only accent is the selection and the
// primary button. Every rectangle below is shared by the painter and the hit
// test, so a click can never land somewhere other than what is drawn.

/// Width of the brand rail on the visual left.
const RAIL_W: f32 = 280.0;
/// Padding inside the work area.
const GUTTER: f32 = 36.0;
const CONTENT_X: f32 = RAIL_W + GUTTER;
const CONTENT_W: f32 = LOGICAL_W - CONTENT_X - GUTTER;

const CARD_H: f32 = 96.0;
const TEACHER_Y: f32 = 176.0;
const STUDENT_Y: f32 = 286.0;
const CODE_LABEL_Y: f32 = 396.0;
const FIELD_Y: f32 = 418.0;
const FIELD_H: f32 = 52.0;
const HINT_Y: f32 = 478.0;
const STATUS_Y: f32 = 496.0;
const BAR_Y: f32 = 516.0;
const FOOTER_LINE_Y: f32 = 540.0;
const BTN_Y: f32 = 560.0;
const BTN_H: f32 = 44.0;
const PRIMARY: (f32, f32, f32, f32) = (LOGICAL_W - GUTTER - 170.0, BTN_Y, 170.0, BTN_H);
const CANCEL: (f32, f32, f32, f32) = (PRIMARY.0 - 12.0 - 140.0, BTN_Y, 140.0, BTN_H);
/// Horizontal centre of the work area, for the success screen.
pub const WORK_CENTER: f32 = RAIL_W + (LOGICAL_W - RAIL_W) / 2.0;
/// Button row of the success screen.
const DONE_BTN: (f32, f32, f32, f32) = (WORK_CENTER - 85.0, 372.0, 170.0, BTN_H);

/// Mirror a rectangle into the right-to-left layout.
///
/// The window is written once, in left-to-right coordinates, and every shape is
/// flipped when it is painted, so the Persian wizard gets its brand rail on the
/// right without a second set of layout constants (and without the two copies
/// drifting apart). Glyphs are never mirrored: text is placed at the mirrored
/// rectangle and draws forwards.
/// Width the painter is currently drawing into. Every helper receives pixel
/// coordinates, so the mirror axis has to be the scaled width, not 900.
thread_local! {
    static FRAME_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

fn mx(x: f32, w: f32) -> f32 {
    let scale = FRAME_SCALE.with(|s| s.get());
    LOGICAL_W * scale - x - w
}

/// The alignment a Latin block needs after the mirror: a block that hugged the
/// left edge now hugs the right one.

fn mirrored_align(align: Align) -> Align {
    match align {
        Align::Left => Align::Right,
        Align::Right => Align::Left,
        Align::Center => Align::Center,
    }
}

unsafe fn paint(hdc: HDC, _width: i32, _height: i32, scale: f32, ui: &Ui) {
    let k = |v: f32| v * scale;
    unsafe {
        let mut g: *mut GpGraphics = std::ptr::null_mut();
        if GdipCreateFromHDC(hdc, &mut g).0 != 0 {
            return;
        }
        FRAME_SCALE.with(|s| s.set(scale));
        set_quality(g);
        let _ = GdipGraphicsClear(g, BG);

        draw_rail(g, k, ui);

        if ui.phase == Phase::Done {
            draw_done(g, k, ui);
            let _ = GdipDeleteGraphics(g);
            return;
        }

        // --- work area: title block -----------------------------------------
        let uninstall = ui.mode == Mode::Uninstall;
        let title = if uninstall {
            "حذف نت‌ساپ کلاس"
        } else {
            "نصب نت‌ساپ کلاس"
        };
        text(g, title, k(23.0), true, INK, k(CONTENT_X), k(52.0), k(CONTENT_W - 96.0), k(32.0), Align::Left, true);
        let subtitle = if uninstall {
            "برنامه و میان‌برهای آن از این رایانه پاک می‌شود."
        } else {
            "نقش این رایانه را انتخاب کنید، سپس «نصب» را بزنید."
        };
        text(g, subtitle, k(12.0), false, MUTED, k(CONTENT_X), k(92.0), k(CONTENT_W - 96.0), k(20.0), Align::Left, true);
        text(
            g,
            &format!("v{VERSION}"),
            k(10.5),
            false,
            FAINT,
            k(LOGICAL_W - GUTTER - 80.0),
            k(58.0),
            k(80.0),
            k(16.0),
            Align::Right,
            false,
        );

        if uninstall {
            draw_uninstall(g, k, ui);
        } else {
            text(
                g,
                "این رایانه چه کاری انجام می‌دهد؟",
                k(11.0),
                true,
                MUTED,
                k(CONTENT_X),
                k(148.0),
                k(CONTENT_W),
                k(16.0),
                Align::Left,
                true,
            );
            draw_card(g, k, ui, Role::Teacher, TEACHER_Y);
            draw_card(g, k, ui, Role::Student, STUDENT_Y);

            if ui.role.is_student() {
                draw_code_field(g, k, ui);
            } else {
                rounded(
                    g,
                    k(CONTENT_X),
                    k(CODE_LABEL_Y - 10.0),
                    k(CONTENT_W),
                    k(118.0),
                    k(12.0),
                    Some(SURFACE),
                    Some((BORDER, k(1.0))),
                );
                text(
                    g,
                    "کنسول معلم روی این رایانه اجرا می‌شود.",
                    k(12.5),
                    true,
                    INK,
                    k(CONTENT_X + 18.0),
                    k(CODE_LABEL_Y + 4.0),
                    k(CONTENT_W - 36.0),
                    k(20.0),
                    Align::Left,
                    true,
                );
                text(
                    g,
                    "رایانه‌های دانش‌آموز خودکار پیدا می‌شوند: پخش صفحه، قفل کلاس، تعامل و حضور و غیاب، همه از همین کنسول.",
                    k(11.0),
                    false,
                    MUTED,
                    k(CONTENT_X + 18.0),
                    k(CODE_LABEL_Y + 28.0),
                    k(CONTENT_W - 36.0),
                    k(56.0),
                    Align::Left,
                    true,
                );
            }
        }

        // --- status + progress ----------------------------------------------
        let status = ui.error.clone().unwrap_or_else(|| ui.status.clone());
        if !status.is_empty() {
            text(
                g,
                &status,
                k(11.0),
                false,
                if ui.error.is_some() { RED } else { MUTED },
                k(CONTENT_X),
                k(STATUS_Y),
                k(CONTENT_W - 70.0),
                k(18.0),
                Align::Left,
                true,
            );
        }
        if ui.phase == Phase::Working {
            text(
                g,
                &format!("{}%", ui.percent),
                k(11.0),
                true,
                ACCENT,
                k(CONTENT_X + CONTENT_W - 70.0),
                k(STATUS_Y),
                k(70.0),
                k(18.0),
                Align::Right,
                false,
            );
            rounded(g, k(CONTENT_X), k(BAR_Y), k(CONTENT_W), k(6.0), k(3.0), Some(TRACK), None);
            let filled = (CONTENT_W * (ui.percent as f32 / 100.0)).max(6.0);
            rounded(g, k(CONTENT_X), k(BAR_Y), k(filled), k(6.0), k(3.0), Some(ACCENT), None);
        }

        draw_actions(g, k, ui);
        let _ = GdipDeleteGraphics(g);
    }
}

/// Draw one frame into an offscreen DC (used by `--render-preview`).
pub fn paint_for_preview(hdc: HDC, width: i32, height: i32, scale: f32, ui: &Ui) {
    unsafe { paint(hdc, width, height, scale, ui) }
}

/// The indigo rail: product mark, name, and the three steps.
unsafe fn draw_rail(g: *mut GpGraphics, k: impl Fn(f32) -> f32, ui: &Ui) {
    unsafe {
        fill_rect(g, 0.0, 0.0, k(RAIL_W), k(LOGICAL_H), RAIL);

        // The product mark: a monitor glyph, drawn rather than loaded, so the
        // rail never depends on a payload file being present.
        rounded(g, k(36.0), k(36.0), k(48.0), k(48.0), k(12.0), Some(RAIL_MARK), None);
        rounded(g, k(47.0), k(48.0), k(26.0), k(18.0), k(3.0), None, Some((RAIL, k(1.8))));
        rounded(g, k(57.0), k(68.0), k(6.0), k(4.0), k(1.0), Some(RAIL), None);
        rounded(g, k(52.0), k(71.0), k(16.0), k(2.0), k(1.0), Some(RAIL), None);

        text(g, "نت‌ساپ", k(20.0), true, ON_RAIL, k(100.0), k(36.0), k(150.0), k(28.0), Align::Left, true);
        text(g, "کلاس", k(12.0), false, ON_RAIL_MUTED, k(100.0), k(64.0), k(150.0), k(18.0), Align::Left, true);

        fill_rect(g, k(36.0), k(120.0), k(RAIL_W - 72.0), k(1.0), RAIL_LINE);

        let uninstall = ui.mode == Mode::Uninstall;
        text(
            g,
            if uninstall { "حذف برنامه" } else { "مراحل نصب" },
            k(10.5),
            true,
            ON_RAIL_MUTED,
            k(36.0),
            k(148.0),
            k(RAIL_W - 72.0),
            k(16.0),
            Align::Left,
            false,
        );

        let steps: [&str; 3] = if uninstall {
            ["بازبینی", "حذف", "پایان"]
        } else {
            ["نقش رایانه", "کد کلاس", "نصب و پایان"]
        };
        let active = if uninstall {
            3
        } else if ui.role.is_student() {
            2
        } else {
            1
        };
        for (index, label) in steps.iter().enumerate() {
            let step = index as u32 + 1;
            let y = 184.0 + index as f32 * 46.0;
            let reached = step <= active;
            let current = step == active;
            if reached {
                circle(g, k(36.0), k(y), k(22.0), if current { RAIL_MARK } else { ACCENT });
            } else {
                rounded(
                    g,
                    k(36.0) + k(0.9),
                    k(y) + k(0.9),
                    k(20.2),
                    k(20.2),
                    k(10.1),
                    Some(RAIL),
                    Some((RAIL_LINE, k(1.2))),
                );
            }
            text(
                g,
                &step.to_string(),
                k(10.5),
                true,
                if reached { WHITE } else { ON_RAIL_MUTED },
                k(36.0),
                k(y + 4.0),
                k(22.0),
                k(16.0),
                Align::Center,
                false,
            );
            text(
                g,
                label,
                k(12.0),
                current,
                if reached { ON_RAIL } else { ON_RAIL_MUTED },
                k(70.0),
                k(y + 3.0),
                k(RAIL_W - 106.0),
                k(18.0),
                Align::Left,
                true,
            );
        }

        fill_rect(g, k(36.0), k(504.0), k(RAIL_W - 72.0), k(1.0), RAIL_LINE);
        text(
            g,
            "دانشگاه ملی مهارت",
            k(10.5),
            false,
            ON_RAIL,
            k(36.0),
            k(522.0),
            k(RAIL_W - 72.0),
            k(16.0),
            Align::Left,
            true,
        );
        text(
            g,
            "فقط شبکهٔ محلی",
            k(10.5),
            false,
            ON_RAIL_MUTED,
            k(36.0),
            k(544.0),
            k(RAIL_W - 72.0),
            k(16.0),
            Align::Left,
            true,
        );
        text(
            g,
            "از اینترنت استفاده نمی‌شود.",
            k(10.5),
            false,
            ON_RAIL_MUTED,
            k(36.0),
            k(562.0),
            k(RAIL_W - 72.0),
            k(16.0),
            Align::Left,
            true,
        );
    }
}

/// The class-code field: a rounded frame plus the real `EDIT` control on top.
unsafe fn draw_code_field(g: *mut GpGraphics, k: impl Fn(f32) -> f32, ui: &Ui) {
    unsafe {
        text(
            g,
            "کد کلاس",
            k(11.0),
            true,
            MUTED,
            k(CONTENT_X),
            k(CODE_LABEL_Y),
            k(CONTENT_W),
            k(16.0),
            Align::Left,
            true,
        );
        let invalid = !ui.code.is_empty() && !ui.code_valid();
        rounded(
            g,
            k(CONTENT_X),
            k(FIELD_Y),
            k(CONTENT_W),
            k(FIELD_H),
            k(12.0),
            Some(BG),
            Some((if invalid { RED } else { BORDER }, k(1.4))),
        );
        text(
            g,
            if invalid {
                "کد باید دقیقاً شش نویسهٔ انگلیسی باشد."
            } else {
                "شش نویسه، از کنسول معلم کپی کنید."
            },
            k(11.0),
            false,
            if invalid { RED } else { FAINT },
            k(CONTENT_X),
            k(HINT_Y),
            k(CONTENT_W),
            k(18.0),
            Align::Left,
            true,
        );
    }
}

/// Footer hairline, Cancel and the primary button.
unsafe fn draw_actions(g: *mut GpGraphics, k: impl Fn(f32) -> f32, ui: &Ui) {
    unsafe {
        fill_rect(g, k(RAIL_W), k(FOOTER_LINE_Y), k(LOGICAL_W - RAIL_W), k(1.0), LINE);

        let working = ui.phase == Phase::Working;
        let enabled = ui.can_install() && !working;
        let uninstall = ui.mode == Mode::Uninstall;

        let cancel_hover = ui.hover == Some(Hit::Cancel);
        rounded(
            g,
            k(CANCEL.0),
            k(CANCEL.1),
            k(CANCEL.2),
            k(CANCEL.3),
            k(11.0),
            Some(if cancel_hover { HOVER_FILL } else { BG }),
            Some((if cancel_hover { HOVER_LINE } else { BORDER }, k(1.2))),
        );
        text(
            g,
            "انصراف",
            k(12.5),
            false,
            INK,
            k(CANCEL.0),
            k(CANCEL.1 + 12.0),
            k(CANCEL.2),
            k(20.0),
            Align::Center,
            true,
        );

        let hovered = ui.hover == Some(Hit::Install);
        let fill = if working {
            ACCENT
        } else if !enabled {
            DISABLED_FILL
        } else if hovered {
            if uninstall { DANGER_HOVER } else { ACCENT_HOVER }
        } else if uninstall {
            RED
        } else {
            ACCENT
        };
        rounded(
            g,
            k(PRIMARY.0),
            k(PRIMARY.1),
            k(PRIMARY.2),
            k(PRIMARY.3),
            k(11.0),
            Some(fill),
            None,
        );
        let label = if working {
            "در حال انجام…"
        } else if uninstall {
            "حذف"
        } else {
            "نصب"
        };
        text(
            g,
            label,
            k(13.0),
            true,
            if enabled || working { WHITE } else { DISABLED_INK },
            k(PRIMARY.0),
            k(PRIMARY.1 + 12.0),
            k(PRIMARY.2),
            k(20.0),
            Align::Center,
            true,
        );
    }
}

unsafe fn draw_card(g: *mut GpGraphics, k: impl Fn(f32) -> f32, ui: &Ui, role: Role, y: f32) {
    let selected = ui.role == role;
    let hovered = ui.hover
        == Some(match role {
            Role::Teacher => Hit::TeacherCard,
            Role::Student => Hit::StudentCard,
        });
    let fill = if selected { ACCENT_SOFT } else { SURFACE };
    let stroke = if selected {
        ACCENT
    } else if hovered {
        HOVER_LINE
    } else {
        BORDER
    };
    unsafe {
        rounded(
            g,
            k(CONTENT_X),
            k(y),
            k(CONTENT_W),
            k(CARD_H),
            k(12.0),
            Some(fill),
            Some((stroke, k(if selected { 1.6 } else { 1.0 }))),
        );

        // The choice marker sits on the visual left, on the text baseline.
        let dot = 22.0;
        let dot_x = CONTENT_X + 22.0;
        let dot_y = y + CARD_H / 2.0 - dot / 2.0;
        if selected {
            circle(g, k(dot_x), k(dot_y), k(dot), ACCENT);
            // A mirrored tick reads as a chevron, so only the tick's centre
            // moves to the mirrored spot; its shape stays put.
            let tick = LOGICAL_W - (dot_x + 11.0);
            line_raw(g, k(tick - 5.0), k(dot_y + 11.0), k(tick - 1.0), k(dot_y + 15.0), k(2.0), WHITE);
            line_raw(g, k(tick - 1.0), k(dot_y + 15.0), k(tick + 5.0), k(dot_y + 7.0), k(2.0), WHITE);
        } else {
            rounded(
                g,
                k(dot_x) + k(0.8),
                k(dot_y) + k(0.8),
                k(dot - 1.6),
                k(dot - 1.6),
                k((dot - 1.6) / 2.0),
                Some(SURFACE),
                Some((RADIO_OFF, k(1.4))),
            );
        }

        let (title, desc) = match role {
            Role::Teacher => (
                "معلم",
                "کنسول کلاس را اجرا می‌کند: جدول زنده، پخش صفحه، قفل کلاس و حضور و غیاب.",
            ),
            Role::Student => (
                "دانش‌آموز",
                "عامل در سینی سیستم اجرا می‌شود؛ بدون پنجره، بدون منو و بدون اعلان بازشو.",
            ),
        };
        let text_x = CONTENT_X + 60.0;
        let text_w = CONTENT_W - 84.0;
        text(g, title, k(15.0), true, INK, k(text_x), k(y + 20.0), k(text_w), k(22.0), Align::Left, true);
        text(g, desc, k(11.5), false, MUTED, k(text_x), k(y + 48.0), k(text_w), k(34.0), Align::Left, true);
    }
}

unsafe fn draw_uninstall(g: *mut GpGraphics, k: impl Fn(f32) -> f32, ui: &Ui) {
    unsafe {
        rounded(
            g,
            k(CONTENT_X),
            k(148.0),
            k(CONTENT_W),
            k(148.0),
            k(12.0),
            Some(DANGER_SOFT),
            Some((DANGER_LINE, k(1.0))),
        );
        text(
            g,
            "این برنامه از این رایانه پاک می‌شود.",
            k(12.5),
            true,
            INK,
            k(CONTENT_X + 20.0),
            k(172.0),
            k(CONTENT_W - 40.0),
            k(22.0),
            Align::Left,
            true,
        );
        text(
            g,
            "عامل، کنسول، میان‌برها و قواعد فایروال هم با آن پاک می‌شوند.",
            k(11.5),
            false,
            MUTED,
            k(CONTENT_X + 20.0),
            k(204.0),
            k(CONTENT_W - 40.0),
            k(40.0),
            Align::Left,
            true,
        );
        text(
            g,
            if ui.purge {
                "دادهٔ کلاس‌ها، پایگاه داده و گزارش‌ها هم حذف می‌شوند."
            } else {
                "دادهٔ کلاس‌ها و گزارش‌ها در ProgramData\\NetSupp می‌مانند."
            },
            k(11.5),
            false,
            MUTED,
            k(CONTENT_X + 20.0),
            k(256.0),
            k(CONTENT_W - 40.0),
            k(24.0),
            Align::Left,
            true,
        );
    }
}

unsafe fn draw_done(g: *mut GpGraphics, k: impl Fn(f32) -> f32, ui: &Ui) {
    unsafe {
        let cx = WORK_CENTER;
        let d = 88.0;
        let uninstall = ui.mode == Mode::Uninstall;
        circle(g, k(cx - d / 2.0), k(152.0), k(d), if uninstall { RED } else { GREEN });
        let tick = LOGICAL_W - cx;
        line_raw(g, k(tick - 17.0), k(194.0), k(tick - 5.0), k(206.0), k(5.0), WHITE);
        line_raw(g, k(tick - 5.0), k(206.0), k(tick + 19.0), k(182.0), k(5.0), WHITE);

        let title = if uninstall {
            "حذف کامل شد"
        } else {
            "نصب کامل شد"
        };
        text(g, title, k(23.0), true, INK, k(RAIL_W + 24.0), k(266.0), k(LOGICAL_W - RAIL_W - 48.0), k(34.0), Align::Center, true);

        let body = match (ui.mode, ui.role) {
            (Mode::Uninstall, _) => {
                "حذف شد. داده‌هایی که انتخاب کردید بمانند، هنوز در ProgramData\\NetSupp هستند.".to_string()
            }
            (_, Role::Teacher) => {
                "کنسول معلم نصب شد. «نت‌ساپ کلاس» را از دسکتاپ اجرا کنید.".to_string()
            }
            (_, Role::Student) => {
                "عامل دانش‌آموز نصب شد و در سینی سیستم اجرا می‌شود.".to_string()
            }
        };
        text(g, &body, k(12.0), false, MUTED, k(RAIL_W + 48.0), k(310.0), k(LOGICAL_W - RAIL_W - 96.0), k(44.0), Align::Center, true);
        text(
            g,
            "برای بستن این پنجره «پایان» را بزنید.",
            k(11.0),
            false,
            FAINT,
            k(RAIL_W + 48.0),
            k(334.0),
            k(LOGICAL_W - RAIL_W - 96.0),
            k(20.0),
            Align::Center,
            true,
        );

        let hovered = ui.hover == Some(Hit::Finish);
        rounded(
            g,
            k(DONE_BTN.0),
            k(DONE_BTN.1),
            k(DONE_BTN.2),
            k(DONE_BTN.3),
            k(11.0),
            Some(if hovered { ACCENT_HOVER } else { ACCENT }),
            None,
        );
        text(g, "پایان", k(13.0), true, WHITE, k(DONE_BTN.0), k(DONE_BTN.1 + 12.0), k(DONE_BTN.2), k(20.0), Align::Center, true);

        fill_rect(g, k(RAIL_W), k(FOOTER_LINE_Y), k(LOGICAL_W - RAIL_W), k(1.0), LINE);
    }
}

// ---------------------------------------------------------------------------
// layout + hit testing
// ---------------------------------------------------------------------------

fn hit_at(ui: &Ui, x: f32, y: f32) -> Option<Hit> {
    // Clicks arrive in window coordinates; the hit rectangles are laid out in the
    // mirrored coordinate system, so the cursor is mirrored once, here.
    let x = LOGICAL_W - x;
    if ui.phase == Phase::Working {
        return None;
    }
    if ui.phase == Phase::Done {
        return if inside(x, y, DONE_BTN.0, DONE_BTN.1, DONE_BTN.2, DONE_BTN.3) {
            Some(Hit::Finish)
        } else {
            None
        };
    }
    if ui.mode == Mode::Install {
        if inside(x, y, CONTENT_X, TEACHER_Y, CONTENT_W, CARD_H) {
            return Some(Hit::TeacherCard);
        }
        if inside(x, y, CONTENT_X, STUDENT_Y, CONTENT_W, CARD_H) {
            return Some(Hit::StudentCard);
        }
    }
    if inside(x, y, PRIMARY.0, PRIMARY.1, PRIMARY.2, PRIMARY.3) {
        return Some(Hit::Install);
    }
    if inside(x, y, CANCEL.0, CANCEL.1, CANCEL.2, CANCEL.3) {
        return Some(Hit::Cancel);
    }
    None
}

fn inside(x: f32, y: f32, rx: f32, ry: f32, rw: f32, rh: f32) -> bool {
    x >= rx && x <= rx + rw && y >= ry && y <= ry + rh
}

const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_DPICHANGED_MSG: u32 = 0x02E0;
const TRACKMOUSEEVENT_TME_LEAVE: u32 = 0x0000_0002;

#[repr(C)]
struct TrackMouseEventData {
    cb_size: u32,
    flags: u32,
    hwnd: HWND,
    hover_time: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn TrackMouseEvent(event: *mut TrackMouseEventData) -> windows::core::BOOL;
}

fn ui_ptr(hwnd: HWND) -> *mut Ui {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ui }
}

unsafe fn sync_edit(ui: &mut Ui, hwnd: HWND) {
    let scale = ui.dpi / 96.0;
    let visible = ui.phase == Phase::Idle && ui.mode == Mode::Install && ui.role.is_student();
    unsafe {
        let _ = ShowWindow(ui.edit, if visible { SW_SHOW } else { SW_HIDE });
        if visible {
            let rect = (
                (mx(CONTENT_X + 14.0, CONTENT_W - 28.0) * scale) as i32,
                ((FIELD_Y + 12.0) * scale) as i32,
                ((CONTENT_W - 28.0) * scale) as i32,
                ((FIELD_H - 22.0) * scale) as i32,
            );
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                ui.edit,
                None,
                rect.0,
                rect.1,
                rect.2,
                rect.3,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
            );
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

unsafe fn start_job(ui: &mut Ui, hwnd: HWND) {
    ui.phase = Phase::Working;
    ui.percent = 0;
    ui.error = None;
    ui.status = if ui.mode == Mode::Uninstall {
        "در حال حذف…".into()
    } else {
        "در حال نصب…".into()
    };
    if let Ok(mut job) = ui.job.lock() {
        *job = Job {
            percent: 0,
            label: String::new(),
            result: None,
        };
    }
    unsafe {
        sync_edit(ui, hwnd);
        SetTimer(Some(hwnd), TIMER_ID, 60, None);
    }

    let job = ui.job.clone();
    let mode = ui.mode;
    let role = ui.role;
    let code = ui.code.clone();
    let install_dir = ui.install_dir.clone();
    let payload_dir = ui.payload_dir.clone();
    let purge = ui.purge;

    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let report = |percent: u8, label: &str| {
            if let Ok(mut job) = job.lock() {
                job.percent = percent;
                job.label = label.to_string();
            }
        };
        let result = if mode == Mode::Uninstall {
            crate::install::uninstall(
                &crate::install::UninstallRequest {
                    install_dir: install_dir.clone(),
                    purge_data: purge,
                },
                &report,
            )
        } else {
            crate::install::install(
                &crate::install::InstallRequest {
                    role,
                    code,
                    install_dir: install_dir.clone(),
                    payload_dir,
                },
                &report,
            )
        };
        if let Ok(mut job) = job.lock() {
            job.percent = 100;
            job.result = Some(result);
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                let create = &*(lparam.0 as *const CREATESTRUCTW);
                let ui = create.lpCreateParams as *mut Ui;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, ui as isize);
                let app = &mut *ui;
                app.dpi = GetDpiForWindow(hwnd) as f32;
                let scale = app.dpi / 96.0;
                let instance = GetModuleHandleW(None).unwrap();
                let font = CreateFontW(
                    -((19.0 * scale) as i32),
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_TT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    windows::Win32::Graphics::Gdi::CLEARTYPE_QUALITY,
                    FF_DONTCARE.0 as u32,
                    w!("Consolas"),
                );
                let edit = CreateWindowExW(
                    windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    PCWSTR::null(),
                    WINDOW_STYLE(
                        WS_CHILD.0
                            | WS_VISIBLE.0
                            | ES_CENTER as u32
                            | ES_UPPERCASE as u32
                            | ES_AUTOHSCROLL as u32,
                    ),
                    0,
                    0,
                    0,
                    0,
                    Some(hwnd),
                    Some(HMENU(EDIT_ID as *mut core::ffi::c_void)),
                    Some(windows::Win32::Foundation::HINSTANCE(instance.0)),
                    None,
                );
                if let Ok(edit) = edit {
                    app.edit = edit;
                    let _ = SendMessageW(
                        edit,
                        WM_SETFONT,
                        Some(WPARAM(font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                    // EM_SETLIMITTEXT keeps the class code at six characters.
                    let _ = SendMessageW(edit, 0x00C5, Some(WPARAM(6)), Some(LPARAM(0)));
                    let cue = crate::sys::wide("ABC123");
                    let _ = SendMessageW(
                        edit,
                        0x1501,
                        Some(WPARAM(1)),
                        Some(LPARAM(cue.as_ptr() as isize)),
                    );
                    if app.role.is_student() {
                        let _ = SetFocus(Some(edit));
                    }
                }
                sync_edit(app, hwnd);
                LRESULT(0)
            }
            WM_PAINT => {
                let ui = ui_ptr(hwnd);
                if ui.is_null() {
                    return DefWindowProcW(hwnd, msg, wparam, lparam);
                }
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &mut rect);
                let scale = (*ui).dpi / 96.0;
                match (*ui).frame_dc(rect.right, rect.bottom) {
                    Some(target) => {
                        paint(target, rect.right, rect.bottom, scale, &*ui);
                        let _ = BitBlt(
                            hdc,
                            0,
                            0,
                            rect.right,
                            rect.bottom,
                            Some(target),
                            0,
                            0,
                            SRCCOPY,
                        );
                    }
                    None => paint(hdc, rect.right, rect.bottom, scale, &*ui),
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_MOUSEMOVE => {
                let ui = ui_ptr(hwnd);
                if ui.is_null() {
                    return LRESULT(0);
                }
                let scale = (*ui).dpi / 96.0;
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                let hit = hit_at(&*ui, x, y);
                if (*ui).hover != hit {
                    (*ui).hover = hit;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                let mut track = TrackMouseEventData {
                    cb_size: std::mem::size_of::<TrackMouseEventData>() as u32,
                    flags: TRACKMOUSEEVENT_TME_LEAVE,
                    hwnd,
                    hover_time: 0,
                };
                let _ = TrackMouseEvent(&mut track);
                LRESULT(0)
            }
            WM_MOUSELEAVE_MSG => {
                let ui = ui_ptr(hwnd);
                if !ui.is_null() && (*ui).hover.is_some() {
                    (*ui).hover = None;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let ui = ui_ptr(hwnd);
                if !ui.is_null() {
                    let mut point = POINT::default();
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point);
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut point);
                    let scale = (*ui).dpi / 96.0;
                    if hit_at(&*ui, point.x as f32 / scale, point.y as f32 / scale).is_some() {
                        if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                            SetCursor(Some(cursor));
                            return LRESULT(1);
                        }
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_LBUTTONDOWN => {
                let ui = ui_ptr(hwnd);
                if ui.is_null() {
                    return LRESULT(0);
                }
                let scale = (*ui).dpi / 96.0;
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                match hit_at(&*ui, x, y) {
                    Some(Hit::TeacherCard) => {
                        let app = &mut *ui;
                        app.role = Role::Teacher;
                        sync_edit(app, hwnd);
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    Some(Hit::StudentCard) => {
                        let app = &mut *ui;
                        app.role = Role::Student;
                        sync_edit(app, hwnd);
                        if !app.edit.is_invalid() {
                            let _ = SetFocus(Some(app.edit));
                        }
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    Some(Hit::Install) => {
                        if (*ui).can_install() {
                            start_job(&mut *ui, hwnd);
                        }
                    }
                    Some(Hit::Cancel) => {
                        let _ = DestroyWindow(hwnd);
                    }
                    Some(Hit::Finish) => {
                        let _ = DestroyWindow(hwnd);
                    }
                    None => {}
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as usize;
                let notification = ((wparam.0 >> 16) & 0xFFFF) as u32;
                let ui = ui_ptr(hwnd);
                if id == EDIT_ID && notification == 0x0300 && !ui.is_null() {
                    let len = GetWindowTextLengthW((*ui).edit);
                    let mut buf = vec![0u16; len as usize + 1];
                    let read = GetWindowTextW((*ui).edit, &mut buf);
                    (*ui).code = String::from_utf16_lossy(&buf[..read.max(0) as usize])
                        .trim()
                        .to_ascii_uppercase();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let key = wparam.0 as u16;
                if key == 0x1B {
                    let ui = ui_ptr(hwnd);
                    if !ui.is_null() && (*ui).phase == Phase::Working {
                        return LRESULT(0);
                    }
                    let _ = DestroyWindow(hwnd);
                } else if key == 0x0D {
                    let ui = ui_ptr(hwnd);
                    if !ui.is_null() && (*ui).phase == Phase::Idle && (*ui).can_install() {
                        start_job(&mut *ui, hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_TIMER => {
                let ui = ui_ptr(hwnd);
                if !ui.is_null() && wparam.0 == TIMER_ID {
                    let app = &mut *ui;
                    let (percent, label, result) = match app.job.lock() {
                        Ok(job) => (job.percent, job.label.clone(), job.result.clone()),
                        Err(_) => (0, String::new(), None),
                    };
                    let mut changed = app.percent != percent;
                    app.percent = percent;
                    if !label.is_empty() && label != app.status {
                        app.status = label;
                        changed = true;
                    }
                    if let Some(result) = result {
                        changed = true;
                        let _ = KillTimer(Some(hwnd), TIMER_ID);
                        match result {
                            Ok(()) => {
                                app.phase = Phase::Done;
                                app.percent = 100;
                                app.status.clear();
                                app.error = None;
                                // The code field must disappear behind the success screen.
                                sync_edit(app, hwnd);
                            }
                            Err(err) => {
                                app.phase = Phase::Idle;
                                app.error = Some(err);
                                app.status.clear();
                                sync_edit(app, hwnd);
                            }
                        }
                    }
                    // Only the frames that actually changed are repainted.
                    if changed {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(lparam.0 as *mut windows::Win32::UI::WindowsAndMessaging::MINMAXINFO);
                let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
                info.ptMinTrackSize.x = (LOGICAL_W * scale) as i32;
                info.ptMinTrackSize.y = (LOGICAL_H * scale) as i32;
                info.ptMaxTrackSize = info.ptMinTrackSize;
                LRESULT(0)
            }
            WM_DPICHANGED_MSG => {
                let ui = ui_ptr(hwnd);
                if !ui.is_null() {
                    (*ui).dpi = GetDpiForWindow(hwnd) as f32;
                    sync_edit(&mut *ui, hwnd);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CLOSE => {
                let ui = ui_ptr(hwnd);
                if !ui.is_null() && (*ui).phase == Phase::Working {
                    return LRESULT(0);
                }
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                let ui = ui_ptr(hwnd);
                if !ui.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ui));
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Create the window and run the message loop. Does not return until closed.
pub fn run(mut ui: Ui) -> Result<(), String> {
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|err| format!("GetModuleHandle: {err}"))?;
        let class_name = w!("NetSuppSetupWindow");
        let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
        let cursor = LoadCursorW(None, IDC_ARROW).map_err(|err| format!("LoadCursor: {err}"))?;
        let class = WNDCLASSW {
            // No CS_HREDRAW/CS_VREDRAW: resizing must not invalidate the whole
            // window (that is one of the two sources of the flashing).
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: cursor,
            hbrBackground: brush,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&class);

        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem() as f32;
        ui.dpi = dpi;
        let icon_path = ui.icon.clone();
        let scale = dpi / 96.0;
        let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: (LOGICAL_W * scale) as i32,
            bottom: (LOGICAL_H * scale) as i32,
        };
        let _ = windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi(
            &mut rect,
            style,
            false,
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            dpi as u32,
        );
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let screen_w = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
        );
        let screen_h = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
        );
        let x = ((screen_w - width) / 2).max(0);
        let y = ((screen_h - height) / 2).max(0);

        let title = if ui.mode == Mode::Uninstall {
            "حذف نت‌ساپ کلاس"
        } else {
            "نصب نت‌ساپ کلاس"
        };
        let title_w = crate::sys::wide(title);
        let pointer = Box::into_raw(Box::new(ui));
        let hwnd = CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            class_name,
            PCWSTR(title_w.as_ptr()),
            style,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(windows::Win32::Foundation::HINSTANCE(instance.0)),
            Some(pointer as *const core::ffi::c_void),
        )
        .map_err(|err| format!("ساخت پنجرهٔ نصب ممکن نشد: {err}"))?;

        let mut titled = false;
        if let Some(path) = icon_path {
            if let Ok(icon) = windows::Win32::UI::WindowsAndMessaging::LoadImageW(
                None,
                PCWSTR(crate::sys::wide_path(&path).as_ptr()),
                windows::Win32::UI::WindowsAndMessaging::IMAGE_ICON,
                0,
                0,
                windows::Win32::UI::WindowsAndMessaging::LR_LOADFROMFILE,
            ) {
                let _ = SendMessageW(
                    hwnd,
                    windows::Win32::UI::WindowsAndMessaging::WM_SETICON,
                    Some(WPARAM(windows::Win32::UI::WindowsAndMessaging::ICON_BIG as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
                titled = true;
            }
        }
        if !titled {
            // No .ico beside the executable: use the copy compiled into it, so the
            // title bar and taskbar never fall back to the blank default icon.
            for kind in [
                windows::Win32::UI::WindowsAndMessaging::ICON_BIG,
                windows::Win32::UI::WindowsAndMessaging::ICON_SMALL,
            ] {
                if let Ok(icon) = windows::Win32::UI::WindowsAndMessaging::LoadIconW(
                    Some(windows::Win32::Foundation::HINSTANCE(instance.0)),
                    PCWSTR(1 as *const u16),
                ) {
                    let _ = SendMessageW(
                        hwnd,
                        windows::Win32::UI::WindowsAndMessaging::WM_SETICON,
                        Some(WPARAM(kind as usize)),
                        Some(LPARAM(icon.0 as isize)),
                    );
                }
            }
        }

        let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_SHOW);
        let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);

        let _ = brush;
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}

// Keep the GDI+ lifetime explicit for the caller.
pub fn gdiplus_start() -> Option<usize> {
    unsafe {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let mut token = 0usize;
        if GdiplusStartup(&mut token, &input, std::ptr::null_mut()).0 == 0 {
            Some(token)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::GetPixel;
    use windows::Win32::Graphics::GdiPlus::GdiplusShutdown;

    /// The window used to draw every frame into a one-bit bitmap, so the whole
    /// wizard came out black and white with dithered text. This renders a real
    /// frame into the off-screen surface and reads pixels back: a monochrome
    /// surface can only return black or white and would fail both assertions.
    #[test]
    fn the_frame_surface_is_a_colour_bitmap() {
        unsafe {
            let token = gdiplus_start();
            let ui = Ui::preview(Mode::Install, Role::Student, Phase::Idle, 0);
            let frame = FrameBuffer::new(LOGICAL_W as i32, LOGICAL_H as i32)
                .expect("an off-screen frame buffer");
            paint(frame.hdc, LOGICAL_W as i32, LOGICAL_H as i32, 1.0, &ui);
            // COLORREF is 0x00BBGGRR.
            // The frame is mirrored, so the probes sit on the opposite side.
            let rail = GetPixel(frame.hdc, (LOGICAL_W as i32) - 130, 300).0;
            let sheet = GetPixel(frame.hdc, (LOGICAL_W as i32) - 700, 460).0;
            let accent = GetPixel(frame.hdc, (LOGICAL_W as i32) - (CONTENT_X as i32 + 33), 332).0;
            assert_eq!(rail, 0x004B_1B1E, "rail pixel came back {rail:06X}");
            assert_eq!(sheet, 0x00FF_FFFF, "sheet pixel came back {sheet:06X}");
            assert_eq!(accent, 0x00CA_3843, "accent pixel came back {accent:06X}");
            drop(frame);
            if let Some(token) = token {
                GdiplusShutdown(token);
            }
        }
    }
}
