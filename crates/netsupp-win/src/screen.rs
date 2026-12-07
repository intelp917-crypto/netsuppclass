//! One picture of the screen, for the teacher's live view and the wall.
//!
//! The capture is GDI. A per-thread surface keeps the screen DC, the memory
//! DC and a 32-bit DIB section alive, so a live share does not create and
//! destroy a multi-megabyte bitmap sixty times a second. `StretchBlt` scales
//! the desktop straight into that DIB, and the pixels are read from its memory
//! without a second `GetDIBits` copy.
//!
//! `COLORONCOLOR` is the fast stretch mode. `HALFTONE` spent ~60 ms of a
//! 1600 × 900 frame dithering a 2560 × 1440 desktop on the machine this was
//! measured on. The picture is plain RGB; `screen_codec` compresses it with
//! H.264 for the live share.

use std::io;
#[cfg(windows)]
use std::sync::atomic::Ordering;

#[cfg(windows)]
use std::cell::RefCell;
#[cfg(windows)]
use std::ffi::c_void;

#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, COLORONCOLOR, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY,
    SelectObject, SetStretchBltMode, StretchBlt,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue, row by row, top to bottom.
    pub rgb: Vec<u8>,
}

/// The desktop as it was read: its pixels, its size, and how many pixels one
/// row occupies in memory — the graphics card pads rows to its own alignment,
/// so a picture is not always `width` pixels wide in memory.
pub struct Desktop<'a> {
    pub pixels: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub pitch: usize,
}

/// How long one read waits for the desktop to change before the share decides
/// there is nothing new to send.
#[cfg(windows)]
const FRAME_WAIT: std::time::Duration = std::time::Duration::from_millis(20);

/// Which path the pixels came through, for the share's log line.
static BACKEND_KIND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The desktop's own pixels, at their real size, for a share that scales them
/// itself.
///
/// `StretchBlt` from the screen costs about the same whatever the destination
/// size is — ~24 ms of a 1600 × 900 capture on a 2560 × 1440 desktop — because
/// the expensive part is reading the composed desktop, not writing the smaller
/// picture. A one-to-one `BitBlt` into a reusable surface plus a fused
/// scale-and-colour conversion in this crate is what lets a lesson go out at
/// thirty pictures a second.
///
/// The closure runs while the surface is borrowed, so the pixels are read once:
/// nothing is copied out first. It runs on the calling thread, which is the
/// thread that owns the GDI objects.
#[cfg(windows)]
pub fn with_native<R>(work: impl FnOnce(&Desktop<'_>) -> R) -> io::Result<Option<R>> {
    BACKEND.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.is_none() {
            *guard = Some(match crate::dxgi::Duplicator::new() {
                Ok(duplicator) => {
                    BACKEND_KIND.store(1, Ordering::Relaxed);
                    Backend::Duplicated(duplicator)
                }
                Err(err) => {
                    // A locked session, a remote desktop connection or a driver
                    // without duplication is not a reason to stop sharing.
                    BACKEND_KIND.store(2, Ordering::Relaxed);
                    let _ = err;
                    Backend::Gdi(CaptureSurface::new()?)
                }
            });
        }
        let lost = {
            match guard.as_mut().expect("a capture backend was just made") {
                Backend::Duplicated(duplicator) => {
                    match duplicator.with_frame(FRAME_WAIT, |pixels, width, height, pitch| {
                        work(&Desktop {
                            pixels,
                            width,
                            height,
                            pitch,
                        })
                    }) {
                        Ok(result) => return Ok(result),
                        Err(err) => err,
                    }
                }
                Backend::Gdi(surface) => {
                    let (width, height) = screen_size()?;
                    surface.ensure(width, height)?;
                    surface.copy(width, height)?;
                    let len = (width as usize) * (height as usize) * 4;
                    let pixels =
                        unsafe { std::slice::from_raw_parts(surface.bits.cast::<u8>(), len) };
                    return Ok(Some(work(&Desktop {
                        pixels,
                        width: width as usize,
                        height: height as usize,
                        pitch: width as usize,
                    })));
                }
            }
        };
        // The next call makes a fresh duplication; this frame is lost, which a
        // locked screen or a plugged-in projector makes normal.
        *guard = None;
        Err(io::Error::other(lost))
    })
}

#[cfg(windows)]
fn screen_size() -> io::Result<(u32, u32)> {
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    if width <= 0 || height <= 0 {
        return Err(io::Error::other("this session has no screen to capture"));
    }
    Ok((width as u32, height as u32))
}

/// Let go of the graphics card and the GDI surface this thread holds. A share
/// calls this when it stops, so the duplication does not outlive the stream.
pub fn release() {
    #[cfg(windows)]
    {
        BACKEND.with(|cell| {
            *cell.borrow_mut() = None;
        });
        CAPTURE.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}

pub fn capture_backend() -> &'static str {
    match BACKEND_KIND.load(Ordering::Relaxed) {
        1 => "desktop duplication",
        2 => "GDI",
        _ => "not started",
    }
}

/// Capture the primary screen, scaled down to `target_width` and keeping the
/// screen's own shape.
#[cfg(windows)]
pub fn grab(target_width: u32) -> io::Result<Frame> {
    grab_fit(target_width, u32::MAX)
}

/// Capture the primary screen and fit it inside `max_width` × `max_height`,
/// keeping the shape and never enlarging it. Both sides are even, because the
/// H.264 encoder works on 2 × 2 chroma blocks.
#[cfg(windows)]
pub fn grab_fit(max_width: u32, max_height: u32) -> io::Result<Frame> {
    if max_width == 0
        || max_width > 2048
        || max_height == 0
        || (max_height > 4096 && max_height != u32::MAX)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the picture size is out of range",
        ));
    }
    let (screen_width, screen_height) =
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    if screen_width <= 0 || screen_height <= 0 {
        return Err(io::Error::other("this session has no screen to capture"));
    }
    let screen_width = screen_width as u32;
    let screen_height = screen_height as u32;

    let mut scale_width = u64::from(screen_width);
    let mut scale_height = u64::from(screen_height);
    if max_width < screen_width {
        scale_width = u64::from(max_width);
        scale_height = (u64::from(screen_height) * u64::from(max_width)
            + u64::from(screen_width) / 2)
            / u64::from(screen_width);
    }
    if max_height != u32::MAX && scale_height > u64::from(max_height) {
        scale_height = u64::from(max_height);
        scale_width = (scale_width * u64::from(max_height) + scale_height / 2) / scale_height;
    }
    let target_width = scale_width.max(2) as u32 & !1;
    let target_height = scale_height.max(2) as u32 & !1;

    CAPTURE.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.is_none() {
            *guard = Some(CaptureSurface::new()?);
        }
        let surface = guard.as_mut().expect("a capture surface was just made");
        surface.ensure(target_width, target_height)?;
        surface.stretch(screen_width, screen_height)?;

        let pixel_len = (target_width as usize) * (target_height as usize) * 4;
        let pixels = unsafe { std::slice::from_raw_parts(surface.bits.cast::<u8>(), pixel_len) };
        let mut rgb = vec![0u8; (target_width as usize) * (target_height as usize) * 3];
        for (destination, pixel) in rgb.chunks_exact_mut(3).zip(pixels.chunks_exact(4)) {
            // A 32-bit DIB stores blue, green, red, unused.
            destination[0] = pixel[2];
            destination[1] = pixel[1];
            destination[2] = pixel[0];
        }
        Ok(Frame {
            width: target_width,
            height: target_height,
            rgb,
        })
    })
}

#[cfg(windows)]
thread_local! {
    static CAPTURE: RefCell<Option<CaptureSurface>> = const { RefCell::new(None) };
}

#[cfg(windows)]
thread_local! {
    static BACKEND: RefCell<Option<Backend>> = const { RefCell::new(None) };
}

/// One thread's way of reading the desktop: the graphics card's own
/// duplication when it works, `BitBlt` when it does not.
#[cfg(windows)]
enum Backend {
    Duplicated(crate::dxgi::Duplicator),
    Gdi(CaptureSurface),
}

/// The GDI objects one thread reuses for every picture it captures. The
/// screen DC, memory DC and DIB section are expensive to make; the DIB is
/// also writable memory, so no `GetDIBits` readback copy is needed.
#[cfg(windows)]
struct CaptureSurface {
    screen: isize,
    memory: isize,
    bitmap: isize,
    previous: isize,
    bits: *mut c_void,
    width: u32,
    height: u32,
}

#[cfg(windows)]
impl CaptureSurface {
    fn new() -> io::Result<Self> {
        let screen = unsafe { GetDC(0) };
        if screen == 0 {
            return Err(io::Error::last_os_error());
        }
        let memory = unsafe { CreateCompatibleDC(screen) };
        if memory == 0 {
            unsafe { ReleaseDC(0, screen) };
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            screen,
            memory,
            bitmap: 0,
            previous: 0,
            bits: std::ptr::null_mut(),
            width: 0,
            height: 0,
        })
    }

    fn ensure(&mut self, width: u32, height: u32) -> io::Result<()> {
        if self.bitmap != 0 && self.width == width && self.height == height {
            return Ok(());
        }
        if self.bitmap != 0 {
            unsafe {
                SelectObject(self.memory, self.previous);
                DeleteObject(self.bitmap);
                DeleteDC(self.memory);
            }
            self.bitmap = 0;
            self.bits = std::ptr::null_mut();
            self.memory = unsafe { CreateCompatibleDC(self.screen) };
            if self.memory == 0 {
                return Err(io::Error::last_os_error());
            }
        }

        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width as i32;
        // A negative height asks for top-down rows, which is the order the
        // share and the codec read them in.
        info.bmiHeader.biHeight = -(height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap =
            unsafe { CreateDIBSection(self.screen, &info, DIB_RGB_COLORS, &mut bits, 0, 0) };
        if bitmap == 0 || bits.is_null() {
            return Err(io::Error::last_os_error());
        }
        self.bitmap = bitmap;
        self.bits = bits;
        self.width = width;
        self.height = height;
        self.previous = unsafe { SelectObject(self.memory, bitmap) };
        unsafe {
            SetStretchBltMode(self.memory, COLORONCOLOR);
        }
        Ok(())
    }

    /// Copy the desktop one-to-one: no scaling, no palette, no dithering.
    fn copy(&mut self, screen_width: u32, screen_height: u32) -> io::Result<()> {
        let copied = unsafe {
            BitBlt(
                self.memory,
                0,
                0,
                screen_width as i32,
                screen_height as i32,
                self.screen,
                0,
                0,
                SRCCOPY,
            )
        };
        if copied == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn stretch(&mut self, screen_width: u32, screen_height: u32) -> io::Result<()> {
        let copied = unsafe {
            StretchBlt(
                self.memory,
                0,
                0,
                self.width as i32,
                self.height as i32,
                self.screen,
                0,
                0,
                screen_width as i32,
                screen_height as i32,
                SRCCOPY,
            )
        };
        if copied == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for CaptureSurface {
    fn drop(&mut self) {
        unsafe {
            if self.bitmap != 0 {
                SelectObject(self.memory, self.previous);
                DeleteObject(self.bitmap);
            }
            if self.memory != 0 {
                DeleteDC(self.memory);
            }
            if self.screen != 0 {
                ReleaseDC(0, self.screen);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn grab(_target_width: u32) -> io::Result<Frame> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "screen capture exists only on Windows",
    ))
}

#[cfg(not(windows))]
pub fn grab_fit(_max_width: u32, _max_height: u32) -> io::Result<Frame> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "screen capture exists only on Windows",
    ))
}

#[cfg(not(windows))]
pub fn with_native<R>(_work: impl FnOnce(&Desktop<'_>) -> R) -> io::Result<Option<R>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "screen capture exists only on Windows",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn a_small_picture_of_the_screen_arrives() {
        let frame = grab(160).expect("this session has a desktop");
        assert_eq!(frame.width, 160);
        assert!(frame.height >= 1);
        assert_eq!(
            frame.rgb.len(),
            (frame.width as usize) * (frame.height as usize) * 3
        );
        let first = frame.rgb[..3].to_vec();
        assert!(
            frame.rgb.chunks_exact(3).any(|pixel| pixel != first),
            "a screen of one solid colour would make the live view useless"
        );
    }

    #[test]
    #[cfg(windows)]
    fn the_live_picture_fits_its_box_and_is_even() {
        let frame = grab_fit(1280, 720).expect("this session has a desktop");
        assert!(frame.width <= 1280 && frame.height <= 720);
        assert_eq!(frame.width % 2, 0);
        assert_eq!(frame.height % 2, 0);
        assert_eq!(
            frame.rgb.len(),
            (frame.width as usize) * (frame.height as usize) * 3
        );
    }

    #[test]
    fn a_width_out_of_range_is_refused() {
        assert!(grab(0).is_err());
        assert!(grab(4096).is_err());
        assert!(grab_fit(0, 720).is_err());
    }
}
