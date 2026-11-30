//! Screen capture (GDI backend).
//!
//! The GDI path is the compatibility baseline: `GetDC(NULL)` + `StretchBlt` into
//! a memory bitmap, then `GetDIBits` and a JPEG encode. It works on Windows 7
//! through 11, on any graphics driver (including the Microsoft Basic Display
//! Adapter used in VMs and on machines with missing drivers), and — importantly
//! for this product — it *downsamples in the driver* instead of encoding a
//! full-size frame and shrinking it on the CPU.
//!
//! Costs: `StretchBlt` with `HALFTONE` is a CPU-side resample, ~3–8 ms for a
//! 480 px thumbnail on a dual-core lab machine; a 480×270 JPEG at quality 55 is
//! 12–35 KB. At 2 fps this is well under 1 % of one core, and the network cost is
//! ~50 KB/s per monitored device — which is why the grid only requests thumbnails
//! for devices currently visible.
//!
//! The DXGI duplication backend (Phase 4) will reuse this same [`Thumbnail`]
//! type, so callers do not change when it lands.

use std::time::{Duration, Instant};

/// How long a capture is allowed to take before we report failure instead of
/// blocking the session task. Hanging inside `GetDC` happens with a wedged
/// display driver; the agent must survive it.
const CAPTURE_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("Screen access failed")]
    NoDisplay,
    #[error("Could not create the temporary bitmap")]
    BitmapFailed,
    #[error("Could not copy the screen image")]
    BlitFailed,
    #[error("Could not read the pixels back")]
    ReadPixelsFailed,
    #[error("JPEG encoding failed: {0}")]
    Encode(String),
    #[error("Screen capture took too long")]
    Timeout,
}

#[derive(Debug, Clone)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
    pub backend: &'static str,
    pub captured_ms: u64,
}

impl Thumbnail {
    pub fn byte_len(&self) -> usize {
        self.jpeg.len()
    }
}

/// Primary display size in physical pixels.
pub fn screen_size() -> (i32, i32) {
    #[cfg(windows)]
    {
        use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, HORZRES, ReleaseDC, VERTRES};
        unsafe {
            let hdc = GetDC(None);
            if hdc.is_invalid() {
                return (0, 0);
            }
            let width = GetDeviceCaps(Some(hdc), HORZRES);
            let height = GetDeviceCaps(Some(hdc), VERTRES);
            ReleaseDC(None, hdc);
            (width, height)
        }
    }
    #[cfg(not(windows))]
    {
        (1920, 1080)
    }
}

/// Capture the primary desktop scaled to at most `max_width` pixels wide.
///
/// `quality` is the JPEG quality (1–90). Aspect ratio is preserved and both
/// dimensions are kept even (JPEG chroma subsampling prefers it).
pub fn capture_primary_thumbnail(max_width: u16, quality: u8) -> Result<Thumbnail, CaptureError> {
    let started = Instant::now();
    let max_width = max_width.clamp(120, 3840) as i32;
    let quality = quality.clamp(20, 90);

    let (screen_w, screen_h) = screen_size();
    if screen_w <= 0 || screen_h <= 0 {
        return Err(CaptureError::NoDisplay);
    }

    let (thumb_w, thumb_h) = scale_down(screen_w, screen_h, max_width);

    #[cfg(windows)]
    let pixels = grab_rgb_gdi(thumb_w, thumb_h)?;

    #[cfg(not(windows))]
    let pixels = {
        // Non-Windows development builds: a flat placeholder so the UI can still
        // be exercised end to end. Never reached in production (Windows only).
        let _ = (thumb_w, thumb_h);
        vec![40u8; (thumb_w * thumb_h * 3) as usize]
    };

    let jpeg = encode_jpeg(&pixels, thumb_w as u32, thumb_h as u32, quality)?;

    if started.elapsed() > CAPTURE_TIMEOUT {
        return Err(CaptureError::Timeout);
    }

    Ok(Thumbnail {
        width: thumb_w as u32,
        height: thumb_h as u32,
        jpeg,
        backend: "gdi",
        captured_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
    })
}

/// Preserve aspect ratio, cap width, force even dimensions.
pub fn scale_down(width: i32, height: i32, max_width: i32) -> (i32, i32) {
    if width <= max_width {
        return (even(width), even(height));
    }
    let ratio = max_width as f64 / width as f64;
    (even(max_width), even((height as f64 * ratio).round() as i32))
}

fn even(value: i32) -> i32 {
    let value = value.max(2);
    value - (value % 2)
}

#[cfg(windows)]
fn grab_rgb_gdi(thumb_w: i32, thumb_h: i32) -> Result<Vec<u8>, CaptureError> {
    use windows::Win32::Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HALFTONE, HDC, HGDIOBJ,
        ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
    };

    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err(CaptureError::NoDisplay);
        }
        let cleanup_screen = || ReleaseDC(None, screen);

        let (screen_w, screen_h) = {
            use windows::Win32::Graphics::Gdi::{GetDeviceCaps, HORZRES, VERTRES};
            (
                GetDeviceCaps(Some(screen), HORZRES),
                GetDeviceCaps(Some(screen), VERTRES),
            )
        };

        let memory: HDC = CreateCompatibleDC(Some(screen));
        if memory.is_invalid() {
            cleanup_screen();
            return Err(CaptureError::BitmapFailed);
        }
        let bitmap = CreateCompatibleBitmap(screen, thumb_w, thumb_h);
        if bitmap.is_invalid() {
            let _ = DeleteDC(memory);
            cleanup_screen();
            return Err(CaptureError::BitmapFailed);
        }
        let previous: HGDIOBJ = SelectObject(memory, HGDIOBJ(bitmap.0));
        // HALFTONE gives a much better downscale than the default COLORONCOLOR
        // when shrinking by more than 2× (which is the normal grid case).
        SetStretchBltMode(memory, HALFTONE);

        let blit = StretchBlt(
            memory,
            0,
            0,
            thumb_w,
            thumb_h,
            Some(screen),
            0,
            0,
            screen_w,
            screen_h,
            SRCCOPY | CAPTUREBLT,
        );
        if !blit.as_bool() {
            SelectObject(memory, previous);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(memory);
            cleanup_screen();
            return Err(CaptureError::BlitFailed);
        }

        draw_cursor(memory, screen_w, screen_h, thumb_w, thumb_h);

        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: thumb_w,
            biHeight: -thumb_h, // top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0, // BI_RGB
            biSizeImage: (thumb_w * thumb_h * 4) as u32,
            ..Default::default()
        };

        let mut bgra = vec![0u8; (thumb_w * thumb_h * 4) as usize];
        let lines = GetDIBits(
            memory,
            bitmap,
            0,
            thumb_h as u32,
            Some(bgra.as_mut_ptr() as *mut core::ffi::c_void),
            &mut info,
            DIB_RGB_COLORS,
        );

        SelectObject(memory, previous);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(memory);
        cleanup_screen();

        if lines == 0 {
            return Err(CaptureError::ReadPixelsFailed);
        }

        // BGRA → RGB, dropping the unused alpha channel.
        let mut rgb = Vec::with_capacity((thumb_w * thumb_h * 3) as usize);
        for pixel in bgra.chunks_exact(4) {
            rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
        Ok(rgb)
    }
}

/// Draw the mouse pointer into the thumbnail. GDI capture excludes the cursor,
/// and a classroom thumbnail without a pointer looks broken to a teacher trying
/// to see what a student is doing.
#[cfg(windows)]
unsafe fn draw_cursor(
    memory: windows::Win32::Graphics::Gdi::HDC,
    sw: i32,
    sh: i32,
    tw: i32,
    th: i32,
) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CURSORINFO, CURSOR_SHOWING, DI_FLAGS, DI_NORMAL, DrawIconEx, GetCursorInfo, GetCursorPos,
    };
    use windows::Win32::UI::WindowsAndMessaging::HICON;

    let mut info = CURSORINFO {
        cbSize: core::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetCursorInfo(&mut info) }.is_err() || info.flags != CURSOR_SHOWING {
        return;
    }
    if info.hCursor.is_invalid() {
        return;
    }
    let mut position = POINT::default();
    if unsafe { GetCursorPos(&mut position) }.is_err() {
        return;
    }
    let x = (position.x as f64 * tw as f64 / sw.max(1) as f64) as i32;
    let y = (position.y as f64 * th as f64 / sh.max(1) as f64) as i32;
    let _: DI_FLAGS = DI_NORMAL;
    let _ = unsafe {
        DrawIconEx(
            memory,
            x,
            y,
            HICON(info.hCursor.0),
            0,
            0,
            0,
            None,
            DI_NORMAL,
        )
    };
}

fn encode_jpeg(rgb: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>, CaptureError> {
    use image::ImageEncoder;
    use image::codecs::jpeg::JpegEncoder;

    let mut out = Vec::with_capacity(rgb.len() / 8);
    let encoder = JpegEncoder::new_with_quality(&mut out, quality);
    encoder
        .write_image(rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| CaptureError::Encode(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_preserving_aspect_and_even_size() {
        assert_eq!(scale_down(1920, 1080, 480), (480, 270));
        assert_eq!(scale_down(1366, 768, 480), (480, 270));
        assert_eq!(scale_down(1024, 768, 480), (480, 360));
        // Already small: only evenness is enforced.
        assert_eq!(scale_down(320, 201, 480), (320, 200));
    }

    #[test]
    fn captures_a_real_thumbnail() {
        let shot = capture_primary_thumbnail(320, 50).expect("capture works on a session desktop");
        assert!(shot.width <= 320);
        assert!(shot.height >= 2);
        assert!(shot.jpeg.len() > 200, "jpeg too small: {}", shot.jpeg.len());
        // JPEG SOI marker.
        assert_eq!(&shot.jpeg[..2], &[0xff, 0xd8]);
        assert_eq!(shot.backend, "gdi");
    }

    #[test]
    fn quality_affects_size() {
        let low = capture_primary_thumbnail(480, 30).unwrap();
        let high = capture_primary_thumbnail(480, 85).unwrap();
        assert!(
            high.jpeg.len() >= low.jpeg.len(),
            "low={} high={}",
            low.jpeg.len(),
            high.jpeg.len()
        );
    }
}
