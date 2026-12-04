//! One small picture of the screen, for the teacher's live view.
//!
//! The capture is GDI: the desktop bitmap is copied into a 32-bit DIB and then
//! sampled down to a target width, so one frame costs a few hundred kilobytes
//! of work instead of a full screenshot. The picture is plain RGB: no JPEG
//! encoder is bundled and the frame has to fit one 64 KiB protocol body, so a
//! 160-wide picture is 160 × 90 × 3 = 43,200 bytes and travels as it is.

use std::io;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue, row by row, top to bottom.
    pub rgb: Vec<u8>,
}

/// Capture the primary screen and sample it down to `target_width`.
#[cfg(windows)]
pub fn grab(target_width: u32) -> io::Result<Frame> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    if target_width == 0 || target_width > 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the thumbnail width is out of range",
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
    let target_height = ((u64::from(screen_height) * u64::from(target_width)
        + u64::from(screen_width) / 2)
        / u64::from(screen_width))
    .max(1) as u32;

    let screen = unsafe { GetDC(0) };
    if screen == 0 {
        return Err(io::Error::last_os_error());
    }
    let memory = unsafe { CreateCompatibleDC(screen) };
    if memory == 0 {
        unsafe { ReleaseDC(0, screen) };
        return Err(io::Error::last_os_error());
    }
    let bitmap =
        unsafe { CreateCompatibleBitmap(screen, screen_width as i32, screen_height as i32) };
    if bitmap == 0 {
        unsafe {
            DeleteDC(memory);
            ReleaseDC(0, screen);
        }
        return Err(io::Error::last_os_error());
    }
    let previous = unsafe { SelectObject(memory, bitmap) };
    let copied = unsafe {
        BitBlt(
            memory,
            0,
            0,
            screen_width as i32,
            screen_height as i32,
            screen,
            0,
            0,
            SRCCOPY,
        )
    };

    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = screen_width as i32;
    // A negative height asks for top-down rows, which is the order the
    // sampling below reads them in.
    info.bmiHeader.biHeight = -(screen_height as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let mut pixels = vec![0u8; (screen_width as usize) * (screen_height as usize) * 4];
    let lines = if copied == 0 {
        0
    } else {
        unsafe {
            GetDIBits(
                memory,
                bitmap,
                0,
                screen_height,
                pixels.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            )
        }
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
    for y in 0..target_height {
        let source_y =
            (u64::from(y) * u64::from(screen_height) / u64::from(target_height)) as usize;
        for x in 0..target_width {
            let source_x =
                (u64::from(x) * u64::from(screen_width) / u64::from(target_width)) as usize;
            let at = (source_y * screen_width as usize + source_x) * 4;
            // A 32-bit DIB stores blue, green, red, unused.
            rgb.push(pixels[at + 2]);
            rgb.push(pixels[at + 1]);
            rgb.push(pixels[at]);
        }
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
    fn a_width_out_of_range_is_refused() {
        assert!(grab(0).is_err());
        assert!(grab(4096).is_err());
    }
}
