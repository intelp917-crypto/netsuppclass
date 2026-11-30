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
    BeginPaint, BitBlt, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DeleteDC, DeleteObject, EndPaint,
    FF_DONTCARE, HBITMAP, HDC, HGDIOBJ, InvalidateRect, OUT_TT_PRECIS, PAINTSTRUCT, SRCCOPY,
    SelectObject,
};
use windows::Win32::Graphics::GdiPlus::{
    FillModeAlternate, FontStyleBold, FontStyleRegular, GdiplusStartup, GdiplusStartupInput, GpBrush,
    GpFont, GpFontFamily, GpGraphics, GpImage, GpPath, GpPen, GpSolidFill, GpStringFormat, GdipAddPathArc,
    GdipClosePathFigure, GdipCreateBitmapFromFile, GdipCreateFont, GdipCreateFontFamilyFromName,
    GdipCreateFromHDC, GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat,
    GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath,
    GdipDeletePen, GdipDeleteStringFormat, GdipDisposeImage, GdipDrawImageRectI, GdipDrawLine,
    GdipDrawPath, GdipDrawString, GdipFillEllipse, GdipFillPath, GdipGraphicsClear,
    GdipSetInterpolationMode, GdipSetSmoothingMode, GdipSetStringFormatAlign, GdipSetStringFormatFlags,
    GdipSetStringFormatLineAlign, GdipSetTextRenderingHint, InterpolationModeHighQualityBicubic,
    RectF, SmoothingModeAntiAlias, StringAlignmentCenter, StringAlignmentFar, StringAlignmentNear,
    StringFormatFlagsDirectionRightToLeft, StringFormatFlagsNoWrap,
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

pub const LOGICAL_W: f32 = 780.0;
pub const LOGICAL_H: f32 = 580.0;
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
        unsafe {
            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(hdc, width, height);
            if bitmap.is_invalid() {
                let _ = DeleteDC(hdc);
                return None;
            }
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
    pub logo: Option<PathBuf>,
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
        let mut logo_candidates: Vec<PathBuf> = ["National_University_of_Skills.png", "logo.png"]
            .iter()
            .map(|name| payload_dir.join(name))
            .collect();
        if let Ok(cwd) = std::env::current_dir() {
            logo_candidates.push(cwd.join("National_University_of_Skills.png"));
        }
        logo_candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../National_University_of_Skills.png"),
        );
        let logo = logo_candidates.into_iter().find(|path| path.is_file());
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
            logo,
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
        let mut flags = StringFormatFlagsNoWrap.0;
        if rtl {
            flags |= StringFormatFlagsDirectionRightToLeft.0;
        }
        let _ = GdipSetStringFormatFlags(format, flags);
        let alignment = match align {
            Align::Center => StringAlignmentCenter,
            Align::Right => {
                if rtl {
                    StringAlignmentNear
                } else {
                    StringAlignmentFar
                }
            }
            Align::Left => {
                if rtl {
                    StringAlignmentFar
                } else {
                    StringAlignmentNear
                }
            }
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

unsafe fn circle(g: *mut GpGraphics, x: f32, y: f32, d: f32, fill: u32) {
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
    unsafe {
        let mut pen: *mut GpPen = std::ptr::null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut pen).0 == 0 {
            let _ = GdipDrawLine(g, pen, x1, y1, x2, y2);
            let _ = GdipDeletePen(pen);
        }
    }
}

unsafe fn logo_at(g: *mut GpGraphics, path: &std::path::Path, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        let wide_path: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut image = std::ptr::null_mut();
        if GdipCreateBitmapFromFile(PCWSTR(wide_path.as_ptr()), &mut image).0 != 0 {
            return;
        }
        let image: *mut GpImage = image.cast();
        let _ = GdipDrawImageRectI(g, image, x, y, w, h);
        let _ = GdipDisposeImage(image);
    }
}

use std::os::windows::ffi::OsStrExt;

// ---------------------------------------------------------------------------
// Scene
// ---------------------------------------------------------------------------

fn fa_digits(input: &str) -> String {
    input
        .chars()
        .map(|ch| match ch {
            '0'..='9' => char::from_u32(0x06F0 + (ch as u32 - '0' as u32)).unwrap_or(ch),
            '.' => '٫',
            other => other,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Palette — the same blue/neutral system as the console window, so the two
// programs read as one product.
// ---------------------------------------------------------------------------

const BG: u32 = 0xFFFF_FFFF;
const BAND: u32 = 0xFFF7_F9FC;
const INK: u32 = 0xFF0F_2238;
const MUTED: u32 = 0xFF5A_6B80;
const FAINT: u32 = 0xFF85_93A6;
const LINE: u32 = 0xFFE3_EAF3;
const BORDER: u32 = 0xFFD8_E2EF;
const BLUE: u32 = 0xFF1E_5FB4;
const BLUE_DARK: u32 = 0xFF15_4A8C;
const BLUE_SOFT: u32 = 0xFFED_F4FD;
const TRACK: u32 = 0xFFE9_EFF7;
const GREEN: u32 = 0xFF14_946B;
const RED: u32 = 0xFFC9_483F;
const RADIO_OFF: u32 = 0xFFC3_CFDE;

// One layout, shared by painting and hit testing, so a click can never land on
// something other than what is drawn there.
const HEADER_H: f32 = 88.0;
const RAIL_X: f32 = 552.0;
const RAIL_W: f32 = 204.0;
const CONTENT_X: f32 = 24.0;
const CONTENT_W: f32 = 500.0;
const CARD_H: f32 = 86.0;
const TEACHER_Y: f32 = 144.0;
const STUDENT_Y: f32 = 242.0;
const FIELD_Y: f32 = 360.0;
const FIELD_H: f32 = 50.0;
const FOOTER_Y: f32 = 500.0;
const BTN_Y: f32 = 518.0;
const PRIMARY: (f32, f32, f32, f32) = (588.0, BTN_Y, 168.0, 42.0);
const CANCEL: (f32, f32, f32, f32) = (412.0, BTN_Y, 160.0, 42.0);

/// Draw the product icon in the header, straight from the `.ico` file. It is the
/// same image Explorer shows for the shortcut, so the window and the item on the
/// desktop visibly belong together.
unsafe fn app_icon(hdc: HDC, path: &std::path::Path, x: i32, y: i32, size: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        DI_NORMAL, DrawIconEx, DestroyIcon, IMAGE_ICON, LR_LOADFROMFILE, LoadImageW,
    };
    unsafe {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let Ok(icon) = LoadImageW(
            None,
            PCWSTR(wide.as_ptr()),
            IMAGE_ICON,
            size,
            size,
            LR_LOADFROMFILE,
        ) else {
            return;
        };
        let icon = windows::Win32::UI::WindowsAndMessaging::HICON(icon.0);
        let _ = DrawIconEx(hdc, x, y, icon, size, size, 0, None, DI_NORMAL);
        let _ = DestroyIcon(icon);
    }
}

unsafe fn paint(hdc: HDC, _width: i32, _height: i32, scale: f32, ui: &Ui) {
    let k = |v: f32| v * scale;
    unsafe {
        let mut g: *mut GpGraphics = std::ptr::null_mut();
        if GdipCreateFromHDC(hdc, &mut g).0 != 0 {
            return;
        }
        set_quality(g);
        let _ = GdipGraphicsClear(g, BG);

        // --- header ---------------------------------------------------------
        rounded(g, 0.0, 0.0, k(LOGICAL_W), k(HEADER_H), 0.0, Some(BAND), None);
        rounded(g, 0.0, k(HEADER_H), k(LOGICAL_W), k(1.0), 0.0, Some(LINE), None);

        if let Some(icon) = &ui.icon {
            app_icon(hdc, icon, k(712.0) as i32, k(22.0) as i32, k(44.0) as i32);
        } else if let Some(logo) = &ui.logo {
            logo_at(g, logo, k(712.0) as i32, k(24.0) as i32, k(44.0) as i32, k(48.0) as i32);
        }

        let title = if ui.mode == Mode::Uninstall {
            "حذف نت‌ساپ کلاس"
        } else {
            "نصب نت‌ساپ کلاس"
        };
        text(g, title, k(20.0), true, INK, k(236.0), k(22.0), k(456.0), k(30.0), Align::Right, true);
        text(
            g,
            "دانشگاه ملی مهارت — سامانه مدیریت کلاس درس",
            k(11.0),
            false,
            MUTED,
            k(236.0),
            k(54.0),
            k(456.0),
            k(20.0),
            Align::Right,
            true,
        );
        rounded(g, k(24.0), k(31.0), k(128.0), k(26.0), k(13.0), Some(BG), Some((BORDER, k(1.0))));
        text(
            g,
            &fa_digits(&format!("نسخه {VERSION}")),
            k(10.0),
            false,
            FAINT,
            k(24.0),
            k(38.0),
            k(128.0),
            k(16.0),
            Align::Center,
            true,
        );

        if ui.phase == Phase::Done {
            draw_done(g, k, ui);
            let _ = GdipDeleteGraphics(g);
            return;
        }

        // --- step rail ------------------------------------------------------
        if ui.mode == Mode::Install {
            text(
                g,
                "مراحل نصب",
                k(10.5),
                false,
                FAINT,
                k(RAIL_X),
                k(114.0),
                k(RAIL_W),
                k(18.0),
                Align::Right,
                true,
            );
            let active = if ui.role.is_student() { 2 } else { 1 };
            for (index, label) in ["نقش رایانه", "کد ثبت", "نصب و پایان"].iter().enumerate() {
                let step = index as u32 + 1;
                let y = 140.0 + index as f32 * 46.0;
                let current = step <= active;
                let dot_x = RAIL_X + RAIL_W - 24.0;
                if current {
                    circle(g, k(dot_x), k(y), k(22.0), BLUE);
                } else {
                    rounded(
                        g,
                        k(dot_x),
                        k(y),
                        k(22.0),
                        k(22.0),
                        k(11.0),
                        Some(BG),
                        Some((BORDER, k(1.2))),
                    );
                }
                text(
                    g,
                    &fa_digits(&step.to_string()),
                    k(10.5),
                    true,
                    if current { 0xFFFF_FFFF } else { FAINT },
                    k(dot_x),
                    k(y + 4.0),
                    k(22.0),
                    k(16.0),
                    Align::Center,
                    false,
                );
                text(
                    g,
                    label,
                    k(11.5),
                    current,
                    if current { INK } else { MUTED },
                    k(RAIL_X),
                    k(y + 3.0),
                    k(RAIL_W - 34.0),
                    k(18.0),
                    Align::Right,
                    true,
                );
            }
        }

        // --- content --------------------------------------------------------
        if ui.mode == Mode::Uninstall {
            draw_uninstall(g, k, ui);
        } else {
            text(
                g,
                "این رایانه چه نقشی دارد؟",
                k(11.5),
                false,
                MUTED,
                k(CONTENT_X),
                k(116.0),
                k(CONTENT_W),
                k(18.0),
                Align::Right,
                true,
            );
            draw_card(g, k, ui, Role::Teacher, TEACHER_Y);
            draw_card(g, k, ui, Role::Student, STUDENT_Y);

            if ui.role.is_student() {
                text(
                    g,
                    "کد ثبت کلاس",
                    k(11.5),
                    false,
                    MUTED,
                    k(CONTENT_X),
                    k(338.0),
                    k(CONTENT_W),
                    k(18.0),
                    Align::Right,
                    true,
                );
                let invalid = !ui.code.is_empty() && !ui.code_valid();
                rounded(
                    g,
                    k(CONTENT_X),
                    k(FIELD_Y),
                    k(CONTENT_W),
                    k(FIELD_H),
                    k(10.0),
                    Some(BG),
                    Some((if invalid { RED } else { BORDER }, k(1.0))),
                );
                text(
                    g,
                    if invalid {
                        "کد باید دقیقاً شش نویسه انگلیسی باشد."
                    } else {
                        "شش نویسه؛ آن را از کنسول استاد بگیرید."
                    },
                    k(10.5),
                    false,
                    if invalid { RED } else { FAINT },
                    k(CONTENT_X),
                    k(416.0),
                    k(CONTENT_W),
                    k(18.0),
                    Align::Right,
                    true,
                );
            } else {
                rounded(
                    g,
                    k(CONTENT_X),
                    k(338.0),
                    k(CONTENT_W),
                    k(104.0),
                    k(12.0),
                    Some(BLUE_SOFT),
                    None,
                );
                text(
                    g,
                    "کنسول مدیریت کلاس روی این رایانه نصب می‌شود.",
                    k(12.5),
                    true,
                    INK,
                    k(CONTENT_X + 18.0),
                    k(356.0),
                    k(CONTENT_W - 36.0),
                    k(22.0),
                    Align::Right,
                    true,
                );
                text(
                    g,
                    "دستگاه‌های دانش‌آموز خودکار پیدا می‌شوند؛ پخش صفحه، قفل کلاس، تعامل و گزارش حضور در دسترس است.",
                    k(11.0),
                    false,
                    MUTED,
                    k(CONTENT_X + 18.0),
                    k(382.0),
                    k(CONTENT_W - 36.0),
                    k(44.0),
                    Align::Right,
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
                k(10.5),
                false,
                if ui.error.is_some() { RED } else { MUTED },
                k(CONTENT_X),
                k(454.0),
                k(CONTENT_W - 90.0),
                k(18.0),
                Align::Right,
                true,
            );
        }
        if ui.phase == Phase::Working {
            text(
                g,
                &fa_digits(&format!("{}٪", ui.percent)),
                k(10.5),
                true,
                BLUE,
                k(CONTENT_X + CONTENT_W - 76.0),
                k(454.0),
                k(76.0),
                k(18.0),
                Align::Left,
                true,
            );
            rounded(g, k(CONTENT_X), k(478.0), k(CONTENT_W), k(8.0), k(4.0), Some(TRACK), None);
            let filled = (CONTENT_W * (ui.percent as f32 / 100.0)).max(8.0);
            rounded(g, k(CONTENT_X), k(478.0), k(filled), k(8.0), k(4.0), Some(BLUE), None);
        }

        draw_footer(g, k, ui);
        let _ = GdipDeleteGraphics(g);
    }
}

/// Draw one frame into an offscreen DC (used by `--render-preview`).
pub fn paint_for_preview(hdc: HDC, width: i32, height: i32, scale: f32, ui: &Ui) {
    unsafe { paint(hdc, width, height, scale, ui) }
}

unsafe fn draw_footer(g: *mut GpGraphics, k: impl Fn(f32) -> f32, ui: &Ui) {
    unsafe {
        rounded(g, 0.0, k(FOOTER_Y), k(LOGICAL_W), k(1.0), 0.0, Some(LINE), None);
        rounded(g, 0.0, k(FOOTER_Y + 1.0), k(LOGICAL_W), k(LOGICAL_H - FOOTER_Y), 0.0, Some(BAND), None);

        let working = ui.phase == Phase::Working;
        let enabled = ui.can_install() && !working;
        let hovered = ui.hover == Some(Hit::Install);

        // Secondary action first, then the primary one at the outer edge — the
        // order every Windows installer uses.
        let cancel_hover = ui.hover == Some(Hit::Cancel);
        rounded(
            g,
            k(CANCEL.0),
            k(CANCEL.1),
            k(CANCEL.2),
            k(CANCEL.3),
            k(10.0),
            Some(if cancel_hover { 0xFFF1_F6FC } else { BG }),
            Some((BORDER, k(1.0))),
        );
        text(
            g,
            "انصراف",
            k(12.5),
            false,
            MUTED,
            k(CANCEL.0),
            k(CANCEL.1 + 11.0),
            k(CANCEL.2),
            k(20.0),
            Align::Center,
            true,
        );

        let uninstall = ui.mode == Mode::Uninstall;
        let fill = if !enabled {
            0xFFE4_EAF2
        } else if hovered {
            if uninstall { 0xFFA9_342C } else { BLUE_DARK }
        } else if uninstall {
            RED
        } else {
            BLUE
        };
        rounded(
            g,
            k(PRIMARY.0),
            k(PRIMARY.1),
            k(PRIMARY.2),
            k(PRIMARY.3),
            k(10.0),
            Some(fill),
            None,
        );
        let label = if working {
            "در حال انجام…"
        } else if uninstall {
            "حذف برنامه"
        } else {
            "نصب"
        };
        text(
            g,
            label,
            k(13.0),
            true,
            if enabled || working { 0xFFFF_FFFF } else { 0xFF93_A0B2 },
            k(PRIMARY.0),
            k(PRIMARY.1 + 11.0),
            k(PRIMARY.2),
            k(20.0),
            Align::Center,
            true,
        );

        text(
            g,
            "دانشگاه ملی مهارت",
            k(10.0),
            false,
            FAINT,
            k(CONTENT_X),
            k(520.0),
            k(260.0),
            k(16.0),
            Align::Left,
            true,
        );
        text(
            g,
            "این برنامه فقط در شبکه محلی کار می‌کند و به اینترنت نیاز ندارد.",
            k(10.0),
            false,
            FAINT,
            k(CONTENT_X),
            k(538.0),
            k(300.0),
            k(16.0),
            Align::Left,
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
    let fill = if selected {
        BLUE_SOFT
    } else if hovered {
        0xFFFB_FCFE
    } else {
        BG
    };
    let stroke = if selected { BLUE } else { BORDER };
    unsafe {
        rounded(
            g,
            k(CONTENT_X),
            k(y),
            k(CONTENT_W),
            k(CARD_H),
            k(12.0),
            Some(fill),
            Some((stroke, k(if selected { 1.8 } else { 1.0 }))),
        );

        // Selection indicator on the visual right, where an RTL reader looks first.
        let dot = 20.0;
        let dot_x = CONTENT_X + CONTENT_W - 22.0 - dot;
        let dot_y = y + 20.0;
        if selected {
            circle(g, k(dot_x), k(dot_y), k(dot), BLUE);
            line(g, k(dot_x + 5.0), k(dot_y + 10.0), k(dot_x + 9.0), k(dot_y + 14.0), k(2.0), 0xFFFF_FFFF);
            line(g, k(dot_x + 9.0), k(dot_y + 14.0), k(dot_x + 15.0), k(dot_y + 7.0), k(2.0), 0xFFFF_FFFF);
        } else {
            rounded(
                g,
                k(dot_x),
                k(dot_y),
                k(dot),
                k(dot),
                k(dot / 2.0),
                Some(BG),
                Some((RADIO_OFF, k(1.4))),
            );
        }

        let (title, desc) = match role {
            Role::Teacher => ("استاد", "کنسول مدیریت، پایش دستگاه‌ها و پخش صفحه"),
            Role::Student => ("دانش‌آموز", "عامل پس‌زمینه در سینی سیستم، بدون پنجره"),
        };
        text(
            g,
            title,
            k(14.0),
            true,
            INK,
            k(CONTENT_X + 18.0),
            k(y + 16.0),
            k(CONTENT_W - 76.0),
            k(24.0),
            Align::Right,
            true,
        );
        text(
            g,
            desc,
            k(11.0),
            false,
            MUTED,
            k(CONTENT_X + 18.0),
            k(y + 46.0),
            k(CONTENT_W - 76.0),
            k(20.0),
            Align::Right,
            true,
        );
    }
}

unsafe fn draw_uninstall(g: *mut GpGraphics, k: impl Fn(f32) -> f32, ui: &Ui) {
    unsafe {
        text(
            g,
            "این برنامه از این رایانه حذف می‌شود.",
            k(11.5),
            false,
            MUTED,
            k(CONTENT_X),
            k(116.0),
            k(CONTENT_W),
            k(18.0),
            Align::Right,
            true,
        );
        rounded(
            g,
            k(CONTENT_X),
            k(144.0),
            k(CONTENT_W),
            k(150.0),
            k(12.0),
            Some(0xFFFD_F4F3),
            Some((0xFFF3_D4D1, k(1.0))),
        );
        text(
            g,
            "نگهبان سامانه‌ای، میان‌برهای میزکار و منوی شروع، و قواعد فایروال حذف می‌شوند.",
            k(12.0),
            false,
            INK,
            k(CONTENT_X + 18.0),
            k(164.0),
            k(CONTENT_W - 36.0),
            k(40.0),
            Align::Right,
            true,
        );
        text(
            g,
            if ui.purge {
                "داده‌های ثبت، پایگاه داده و گزارش‌ها هم پاک می‌شوند."
            } else {
                "داده‌های ثبت و گزارش‌ها در ProgramData\\NetSupp نگه داشته می‌شوند."
            },
            k(11.0),
            false,
            MUTED,
            k(CONTENT_X + 18.0),
            k(208.0),
            k(CONTENT_W - 36.0),
            k(40.0),
            Align::Right,
            true,
        );
    }
}

unsafe fn draw_done(g: *mut GpGraphics, k: impl Fn(f32) -> f32, ui: &Ui) {
    unsafe {
        let cx = LOGICAL_W / 2.0;
        let d = 84.0;
        let uninstall = ui.mode == Mode::Uninstall;
        circle(g, k(cx - d / 2.0), k(150.0), k(d), if uninstall { RED } else { GREEN });
        line(g, k(cx - 16.0), k(190.0), k(cx - 4.0), k(202.0), k(5.0), 0xFFFF_FFFF);
        line(g, k(cx - 4.0), k(202.0), k(cx + 18.0), k(178.0), k(5.0), 0xFFFF_FFFF);

        let title = if uninstall { "حذف کامل شد" } else { "نصب کامل شد" };
        text(g, title, k(22.0), true, INK, k(60.0), k(252.0), k(LOGICAL_W - 120.0), k(34.0), Align::Center, true);

        let body = match (ui.mode, ui.role) {
            (Mode::Uninstall, _) => {
                "برنامه حذف شد. اگر داده‌ها را نگه داشته‌اید، در ProgramData\\NetSupp باقی مانده‌اند.".to_string()
            }
            (_, Role::Teacher) => {
                "کنسول استاد نصب شد. از میان‌بر «نت‌ساپ کلاس» روی میزکار اجرا کنید.".to_string()
            }
            (_, Role::Student) => {
                "عامل دانش‌آموز نصب و اجرا شد؛ فقط در سینی سیستم دیده می‌شود.".to_string()
            }
        };
        text(g, &body, k(12.0), false, MUTED, k(70.0), k(296.0), k(LOGICAL_W - 140.0), k(44.0), Align::Center, true);
        text(
            g,
            "برای بستن این پنجره «پایان» را بزنید.",
            k(10.5),
            false,
            FAINT,
            k(70.0),
            k(344.0),
            k(LOGICAL_W - 140.0),
            k(20.0),
            Align::Center,
            true,
        );

        let hovered = ui.hover == Some(Hit::Finish);
        let bx = cx - PRIMARY.2 / 2.0;
        rounded(g, k(bx), k(PRIMARY.1), k(PRIMARY.2), k(PRIMARY.3), k(10.0), Some(if hovered { BLUE_DARK } else { BLUE }), None);
        text(g, "پایان", k(13.0), true, 0xFFFF_FFFF, k(bx), k(PRIMARY.1 + 11.0), k(PRIMARY.2), k(20.0), Align::Center, true);
        draw_footer_bare(g, k);
    }
}

/// The success screen has its own button row, so only the brand line is kept.
unsafe fn draw_footer_bare(g: *mut GpGraphics, k: impl Fn(f32) -> f32) {
    unsafe {
        rounded(g, 0.0, k(FOOTER_Y), k(LOGICAL_W), k(1.0), 0.0, Some(LINE), None);
        text(
            g,
            "دانشگاه ملی مهارت — سامانه مدیریت کلاس درس",
            k(10.0),
            false,
            FAINT,
            k(CONTENT_X),
            k(524.0),
            k(400.0),
            k(16.0),
            Align::Left,
            true,
        );
    }
}

// ---------------------------------------------------------------------------
// layout + hit testing
// ---------------------------------------------------------------------------

fn hit_at(ui: &Ui, x: f32, y: f32) -> Option<Hit> {
    if ui.phase == Phase::Working {
        return None;
    }
    if ui.phase == Phase::Done {
        let bx = LOGICAL_W / 2.0 - PRIMARY.2 / 2.0;
        return if inside(x, y, bx, PRIMARY.1, PRIMARY.2, PRIMARY.3) {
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
                (26.0 * scale) as i32,
                (362.0 * scale) as i32,
                (504.0 * scale) as i32,
                (46.0 * scale) as i32,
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
                    -((21.0 * scale) as i32),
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
        .map_err(|err| format!("ساخت پنجره نصب ممکن نشد: {err}"))?;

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
