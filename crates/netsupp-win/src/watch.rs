//! The teacher's screen on the student's computer.
//!
//! One borderless topmost window shows the last picture the console sent, and
//! the picture is scaled to fit while it keeps its 16:9 shape.
//!
//! The drawing is double buffered: a picture is stretched into a back buffer
//! and the whole thing is copied to the window with one `BitBlt`, so the window
//! never shows the dark background while a frame is half drawn — which is what
//! "the picture flickers black in pieces" looked like. `COLORONCOLOR` is used
//! instead of `HALFTONE`: dithering a dark interface produced black speckle, and
//! averaging costs several times more per picture.
//!
//! The window itself is not erased by Windows (`WM_ERASEBKGND` is answered),
//! and it opens once; every picture after that is drawn in place. An empty
//! frame closes it.

use std::path::Path;

/// Fit `width` × `height` inside `area` and centre it, keeping the shape.
pub fn fit(width: i32, height: i32, area_width: i32, area_height: i32) -> (i32, i32, i32, i32) {
    if width <= 0 || height <= 0 || area_width <= 0 || area_height <= 0 {
        return (0, 0, 0, 0);
    }
    let by_width = (i64::from(area_width) * 1_000) / i64::from(width);
    let by_height = (i64::from(area_height) * 1_000) / i64::from(height);
    let scale = by_width.min(by_height);
    let drawn_width = ((i64::from(width) * scale) / 1_000).max(1) as i32;
    let drawn_height = ((i64::from(height) * scale) / 1_000).max(1) as i32;
    (
        (area_width - drawn_width) / 2,
        (area_height - drawn_height) / 2,
        drawn_width,
        drawn_height,
    )
}

/// Show one picture that is already in the window's own colour order (blue,
/// green, red, unused) — the decoder writes it that way, so a picture is not
/// copied or converted a second time before it is drawn.
///
/// The buffer the previous picture used comes back, so the caller decodes the
/// next picture straight into it instead of allocating six megabytes thirty
/// times a second.
pub fn show_bgra(width: u16, height: u16, bgra: Vec<u8>) -> anyhow::Result<Option<Vec<u8>>> {
    if width == 0 || height == 0 {
        hide();
        return Ok(None);
    }
    let expected = usize::from(width) * usize::from(height) * 4;
    if bgra.len() != expected {
        anyhow::bail!("the picture is {} bytes, not {expected}", bgra.len());
    }
    imp::show_bgra(i32::from(width), i32::from(height), bgra)
}

/// Show one RGB picture; the colour order is swapped on the way in.
pub fn show(width: u16, height: u16, rgb: &[u8]) -> anyhow::Result<()> {
    let expected = usize::from(width) * usize::from(height) * 3;
    if rgb.len() != expected {
        anyhow::bail!("the picture is {} bytes, not {expected}", rgb.len());
    }
    let mut bgra = Vec::with_capacity(rgb.len() / 3 * 4);
    for pixel in rgb.chunks_exact(3) {
        bgra.push(pixel[2]);
        bgra.push(pixel[1]);
        bgra.push(pixel[0]);
        bgra.push(255);
    }
    show_bgra(width, height, bgra).map(|_| ())
}

pub fn hide() {
    imp::hide();
}

pub fn visible() -> bool {
    imp::visible()
}

/// Render this window into a BMP, so the measurement is of the real drawing
/// code and not of the desktop behind it.
pub fn capture_bmp(path: &Path) -> anyhow::Result<(i32, i32)> {
    imp::capture_bmp(path)
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub fn show_bgra(_width: i32, _height: i32, _bgra: Vec<u8>) -> anyhow::Result<Option<Vec<u8>>> {
        anyhow::bail!("the shared screen is a Windows window")
    }

    pub fn hide() {}

    pub fn visible() -> bool {
        false
    }

    pub fn capture_bmp(_path: &Path) -> anyhow::Result<(i32, i32)> {
        anyhow::bail!("the shared screen is a Windows window")
    }
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::path::Path;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::{Mutex, mpsc};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{
        ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, COLORONCOLOR,
        CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint, FillRect, GetDC, GetDIBits as ReadBits,
        PAINTSTRUCT, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchDIBits,
    };
    use windows_sys::Win32::Storage::Xps::PrintWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetMessageW, GetSystemMetrics, HWND_TOPMOST, MSG, PostMessageW, PostQuitMessage,
        RegisterClassW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN, SW_SHOW, SetWindowPos, ShowWindow, TranslateMessage, WM_APP, WM_CLOSE,
        WM_DESTROY, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_PAINT, WNDCLASSW, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };

    /// The dark token `bg` from `resources/design-tokens.json`, as COLORREF.
    const BG: u32 = 0x0014_0F0B;
    const WM_SHOW: u32 = WM_APP + 3;

    struct Picture {
        width: i32,
        height: i32,
        /// Blue, green, red, unused: the order a 32-bit DIB wants.
        bgra: Vec<u8>,
    }

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static PICTURE: Mutex<Option<Picture>> = Mutex::new(None);

    thread_local! {
        /// The window thread's back buffer: the picture is drawn here and then
        /// copied to the window in one go.
        static BACK: RefCell<Option<BackBuffer>> = const { RefCell::new(None) };
    }

    pub fn show_bgra(width: i32, height: i32, bgra: Vec<u8>) -> anyhow::Result<Option<Vec<u8>>> {
        let previous = {
            let mut held = PICTURE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let previous = held.take().map(|picture| picture.bgra);
            *held = Some(Picture {
                width,
                height,
                bgra,
            });
            previous
        };
        let hwnd = WINDOW.load(Ordering::Acquire);
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd, WM_SHOW, 0, 0);
            }
            return Ok(previous);
        }
        let (ready_tx, ready_rx) = mpsc::channel::<Result<HWND, String>>();
        std::thread::Builder::new()
            .name("netsupp-watch".to_string())
            .spawn(move || run(width, height, ready_tx))
            .map_err(|err| anyhow::anyhow!("the viewer thread could not start: {err}"))?;
        let hwnd = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| anyhow::anyhow!("the viewer did not answer in time"))?
            .map_err(anyhow::Error::msg)?;
        WINDOW.store(hwnd, Ordering::Release);
        Ok(previous)
    }

    pub fn hide() {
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

    pub fn capture_bmp(path: &Path) -> anyhow::Result<(i32, i32)> {
        let hwnd = WINDOW.load(Ordering::Acquire);
        if hwnd == 0 {
            anyhow::bail!("the shared screen is not on screen");
        }
        unsafe {
            let mut rect: RECT = std::mem::zeroed();
            if windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rect) == 0 {
                anyhow::bail!("the viewer window has no rectangle");
            }
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width <= 0 || height <= 0 {
                anyhow::bail!("the viewer window has an empty rectangle");
            }
            let screen = GetDC(0);
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(memory, bitmap as _);
            let drawn = PrintWindow(hwnd, memory, 2);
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
                ReadBits(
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
                anyhow::bail!("the viewer could not be rendered");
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

    fn run(width: i32, height: i32, ready: mpsc::Sender<Result<HWND, String>>) {
        unsafe {
            let instance =
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
            let class_name = wide("NetSuppWatchWindow");
            let window_name = wide("اشتراک صفحهٔ معلم");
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
            // The window is closed when the share ends and opened again when
            // the next share starts; Windows refuses a second registration of
            // the same class with 1410, which is success here.
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                let _ = ready.send(Err("the viewer class could not be registered".into()));
                return;
            }
            // All but a small margin of the desktop, centred, and the picture
            // keeps its shape inside it: a 1080p picture on a 1080p screen is
            // then drawn almost pixel for pixel instead of three quarters of
            // the size, which softened small text.
            let screen_width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let screen_height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            let (_, _, drawn_width, drawn_height) = super::fit(
                width,
                height,
                (screen_width as f32 * 0.96) as i32,
                (screen_height as f32 * 0.96) as i32,
            );
            let window_width = drawn_width.max(480);
            let window_height = drawn_height.max(320);
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN) + (screen_width - window_width) / 2;
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN) + (screen_height - window_height) / 2;
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_POPUP,
                x,
                y,
                window_width,
                window_height,
                0,
                0,
                instance,
                std::ptr::null(),
            );
            if hwnd == 0 {
                let _ = ready.send(Err("the viewer window could not be created".into()));
                return;
            }
            ShowWindow(hwnd, SW_SHOW);
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, window_width, window_height, 0);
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
            // Windows must not erase the window before a picture is drawn:
            // that erase is the black flash between two frames.
            WM_ERASEBKGND => 1,
            WM_SHOW => {
                unsafe {
                    windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd, std::ptr::null(), 0)
                };
                0
            }
            WM_LBUTTONDBLCLK => {
                // A double click is the student's own way out if the teacher's
                // window never sends the end of the share.
                unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
                0
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                // A slow old window must not clear the handle of a new one.
                if WINDOW
                    .compare_exchange(hwnd, 0, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    if let Ok(mut held) = PICTURE.lock() {
                        *held = None;
                    }
                }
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
            let width = client.right - client.left;
            let height = client.bottom - client.top;
            if width <= 0 || height <= 0 {
                EndPaint(hwnd, &paint);
                return;
            }
            BACK.with(|cell| {
                let mut held = cell.borrow_mut();
                if held.as_ref().map(|back| (back.width, back.height)) != Some((width, height)) {
                    *held = BackBuffer::new(dc, width, height).ok();
                }
                match held.as_mut() {
                    Some(back) => {
                        draw(back.dc, width, height);
                        // One copy for the whole picture: the window shows the
                        // previous frame until this lands, never half of both.
                        BitBlt(dc, 0, 0, width, height, back.dc, 0, 0, SRCCOPY);
                    }
                    None => draw(dc, width, height),
                }
            });
            EndPaint(hwnd, &paint);
        }
    }

    /// Fill the target with the window's colour and stretch the picture into
    /// it. `COLORONCOLOR` drops pixels rather than averaging them: on a dark
    /// interface the averaging dither was itself the speckle, and it costs
    /// several times more per picture.
    unsafe fn draw(target: isize, width: i32, height: i32) {
        unsafe {
            let brush = CreateSolidBrush(BG);
            let rect = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            FillRect(target, &rect, brush);
            DeleteObject(brush as _);

            let held = PICTURE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(picture) = held.as_ref() else {
                return;
            };
            let (left, top, drawn_width, drawn_height) =
                super::fit(picture.width, picture.height, width, height);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: picture.width,
                // A negative height is a top-down DIB, the order the pictures
                // arrive in.
                biHeight: -picture.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            SetStretchBltMode(target, COLORONCOLOR);
            StretchDIBits(
                target,
                left,
                top,
                drawn_width,
                drawn_height,
                0,
                0,
                picture.width,
                picture.height,
                picture.bgra.as_ptr() as *const c_void,
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }

    /// The window-sized surface a picture is drawn into before it is shown.
    struct BackBuffer {
        dc: isize,
        bitmap: isize,
        previous: isize,
        width: i32,
        height: i32,
    }

    impl BackBuffer {
        fn new(reference: isize, width: i32, height: i32) -> anyhow::Result<Self> {
            unsafe {
                let dc = CreateCompatibleDC(reference);
                if dc == 0 {
                    anyhow::bail!("the back buffer could not be made");
                }
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..std::mem::zeroed()
                };
                let mut bits: *mut c_void = std::ptr::null_mut();
                let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, 0, 0);
                if bitmap == 0 || bits.is_null() {
                    DeleteDC(dc);
                    anyhow::bail!("the back buffer bitmap could not be made");
                }
                let previous = SelectObject(dc, bitmap as _);
                Ok(Self {
                    dc,
                    bitmap,
                    previous,
                    width,
                    height,
                })
            }
        }
    }

    impl Drop for BackBuffer {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.dc, self.previous);
                DeleteObject(self.bitmap as _);
                DeleteDC(self.dc);
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn a_picture_keeps_its_shape_in_a_wider_window() {
        let (left, top, width, height) = fit(160, 90, 1600, 1000);
        assert_eq!((width, height), (1600, 900));
        assert_eq!((left, top), (0, 50));
    }

    #[test]
    fn a_picture_keeps_its_shape_in_a_taller_window() {
        let (left, top, width, height) = fit(160, 90, 800, 900);
        assert_eq!((width, height), (800, 450));
        assert_eq!((left, top), (0, 225));
    }

    #[test]
    fn an_empty_frame_fits_nothing() {
        assert_eq!(fit(0, 0, 800, 600), (0, 0, 0, 0));
        assert_eq!(fit(160, 90, 0, 600), (0, 0, 0, 0));
    }

    /// The real window, drawn by the real paint path: a red picture must come
    /// back red from the window itself, not the dark background and not a
    /// half-drawn frame. This opens a window on the desktop for a moment, the
    /// way the overlay and tray tests already do.
    #[test]
    #[cfg(windows)]
    fn the_window_draws_the_whole_picture() {
        use std::time::Duration;

        let (width, height) = (160u16, 90u16);
        let mut bgra = Vec::with_capacity(usize::from(width) * usize::from(height) * 4);
        for _ in 0..(width as usize * height as usize) {
            bgra.extend_from_slice(&[0, 0, 220, 255]);
        }
        super::show_bgra(width, height, bgra).expect("the viewer opens");
        assert!(super::visible());
        std::thread::sleep(Duration::from_millis(400));
        let path = std::env::temp_dir().join("netsupp-watch-test.bmp");
        let (window_width, window_height) = super::capture_bmp(&path).expect("the window renders");
        let bytes = std::fs::read(&path).expect("the capture is in the tree");
        let _ = std::fs::remove_file(&path);
        super::hide();
        assert!(window_width > 0 && window_height > 0);
        // A 32-bit BMP: header, then the pixels, bottom row first.
        let stride = (window_width as usize) * 4;
        let middle = 54 + (window_height as usize / 2) * stride + (window_width as usize / 2) * 4;
        assert!(bytes.len() > middle + 4, "the BMP holds its pixels");
        let pixel = &bytes[middle..middle + 4];
        assert!(
            pixel[2] > 150,
            "the middle of the window is the red picture"
        );
        assert!(pixel[0] < 90, "and it is not the dark background");
    }
}
