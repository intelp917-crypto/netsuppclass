//! One picture of the screen, for the teacher's live view and the wall.
//!
//! The capture is GDI, but it no longer copies the whole desktop into memory:
//! `StretchBlt` scales the screen straight into a small DIB of the size the
//! caller asked for, and only that DIB is read back. A 1280 × 720 picture is
//! 3.7 MB instead of a 8 MB full-screen read plus a per-pixel sampling loop,
//! and the graphics card does the scaling.
//!
//! The picture is plain RGB; the live share compresses it with H.264 in
//! `screen_codec`, and a thumbnail still travels as it is.

use std::io;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue, row by row, top to bottom.
    pub rgb: Vec<u8>,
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
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HALFTONE, ReleaseDC, SRCCOPY,
        SelectObject, SetStretchBltMode, StretchBlt,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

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
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "this session has no screen to capture",
        ));
    }
    let screen_width = screen_width as u32;
    let screen_height = screen_height as u32;

    let mut scale_width = u64::from(screen_width);
    let mut scale_height = u64::from(screen_height);
    if max_width < screen_width {
        scale_width = u64::from(max_width);
        scale_height = (u64::from(screen_height) * u64::from(max_width) + u64::from(screen_width) / 2)
            / u64::from(screen_width);
    }
    if max_height != u32::MAX && scale_height > u64::from(max_height) {
        scale_height = u64::from(max_height);
        scale_width = (u64::from(scale_width) * u64::from(max_height) + scale_height / 2) / scale_height;
    }
    let target_width = scale_width.max(2) as u32 & !1;
    let target_height = scale_height.max(2) as u32 & !1;

    let screen = unsafe { GetDC(0) };
    if screen == 0 {
        return Err(io::Error::last_os_error());
    }
    let memory = unsafe { CreateCompatibleDC(screen) };
    if memory == 0 {
        unsafe { ReleaseDC(0, screen) };
        return Err(io::Error::last_os_error());
    }
    let bitmap = unsafe { CreateCompatibleBitmap(screen, target_width as i32, target_height as i32) };
    if bitmap == 0 {
        unsafe {
            DeleteDC(memory);
            ReleaseDC(0, screen);
        }
        return Err(io::Error::last_os_error());
    }
    let previous = unsafe { SelectObject(memory, bitmap) };
    unsafe {
        SetStretchBltMode(memory, HALFTONE);
    }
    let copied = unsafe {
        StretchBlt(
            memory,
            0,
            0,
            target_width as i32,
            target_height as i32,
            screen,
            0,
            0,
            screen_width as i32,
            screen_height as i32,
            SRCCOPY,
        )
    };
    if copied == 0 {
        unsafe {
            SelectObject(memory, previous);
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(0, screen);
        }
        return Err(io::Error::last_os_error());
    }

    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = target_width as i32;
    // A negative height asks for top-down rows, which is the order the share
    // and the codec read them in.
    info.bmiHeader.biHeight = -(target_height as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let mut pixels = vec![0u8; (target_width as usize) * (target_height as usize) * 4];
    let lines = unsafe {
        GetDIBits(
            memory,
            bitmap,
            0,
            target_height,
            pixels.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        )
    };

    unsafe {
        SelectObject(memory, previous);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(0, screen);
    }

    if lines == 0 {
        return Err(io::Error::last_os_error());
    }

    let mut rgb = Vec::with_capacity((target_width as usize) * (target_height as usize) * 3);
    for pixel in pixels.chunks_exact(4) {
        // A 32-bit DIB stores blue, green, red, unused.
        rgb.push(pixel[2]);
        rgb.push(pixel[1]);
        rgb.push(pixel[0]);
    }

    Ok(Frame {
        width: target_width,
        height: target_height,
        rgb,
    })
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
