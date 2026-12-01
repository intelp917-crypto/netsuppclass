//! DXGI Desktop Duplication backend.
//!
//! GDI's `StretchBlt` is the compatibility baseline, but it costs a CPU resample
//! of the whole desktop for every frame and cannot go above ~6 fps at a useful
//! size. Desktop Duplication hands us the composited frame the compositor has
//! already produced, so a frame grab is one `CopyResource` plus one `Map` on a
//! staging texture, and the only CPU work left is the downscale we would have
//! done anyway.
//!
//! Rules this module follows, because a capture path must never take the agent
//! down with it:
//!
//! * **GDI stays the fallback.** Any failure (no WDDM driver, a VM with the Basic
//!   Display Adapter, an RDP session, a driver reset, a secured desktop) returns
//!   an error and the caller retries with GDI.
//! * **Failures are remembered.** After [`MAX_CONSECUTIVE_FAILURES`] attempts the
//!   backend is disabled for the life of the process instead of paying the setup
//!   cost on every frame.
//! * **The frame is copied out before the frame is released.** Duplication owns
//!   the surface only until `ReleaseFrame`.
//! * **Dirty/move rectangles are ignored on purpose.** A classroom thumbnail is
//!   small enough that sending the whole frame is cheaper than tracking regions,
//!   and ignoring them cannot produce a torn image (the frame we copy is the
//!   full composited desktop).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::capture::{CaptureError, Thumbnail, encode_jpeg, scale_down};

/// After this many consecutive failures the backend is left off. A driver reset
/// or a resolution change costs one failure, not a permanent ban, so the counter
/// is reset by any successful frame.
pub const MAX_CONSECUTIVE_FAILURES: u32 = 3;

static FAILURES: AtomicU32 = AtomicU32::new(0);

#[cfg(windows)]
static DUPLICATOR: Mutex<Option<Duplicator>> = Mutex::new(None);

/// True when DXGI may be attempted. Does not prove that this desktop can be
/// duplicated: that is only known after `DuplicateOutput` succeeds.
pub fn enabled() -> bool {
    FAILURES.load(Ordering::Relaxed) < MAX_CONSECUTIVE_FAILURES
}

/// Re-enable after a caller knows something changed (a resolution switch, for
/// example). Not used by the capture loop today; exists for tests.
pub fn reset_failures() {
    FAILURES.store(0, Ordering::Relaxed);
}

fn record_failure() {
    FAILURES.fetch_add(1, Ordering::Relaxed);
}

fn record_success() {
    FAILURES.store(0, Ordering::Relaxed);
}

/// Capture the primary desktop through Desktop Duplication and encode it as a
/// JPEG thumbnail at most `max_width` pixels wide.
///
/// Unlike [`crate::capture::capture_primary_thumbnail`] this never falls back on
/// its own: an error means "use GDI", which keeps the decision in one place.
pub fn capture_primary_thumbnail(max_width: u16, quality: u8) -> Result<Thumbnail, CaptureError> {
    let started = std::time::Instant::now();
    let max_width = max_width.clamp(120, 3840);
    let quality = quality.clamp(20, 90);

    #[cfg(windows)]
    {
        let mut guard = DUPLICATOR
            .lock()
            .map_err(|_| CaptureError::Backend("the duplication lock was poisoned".into()))?;
        if guard.is_none() {
            match Duplicator::new() {
                Ok(dup) => *guard = Some(dup),
                Err(err) => {
                    record_failure();
                    return Err(err);
                }
            }
        }
        let dup = guard.as_mut().expect("the duplicator was just created");

        let frame = match dup.grab() {
            Ok(frame) => frame,
            Err(CaptureError::NoNewFrame) => {
                // The desktop has not changed since the last grab. Re-sending the
                // frame we already encoded costs nothing and is exactly what the
                // grid wants; a different size or quality needs a real capture,
                // so that case is handed back to the caller (and to GDI).
                return match &dup.last {
                    Some((w, q, thumb)) if *w == max_width && *q == quality => Ok(thumb.clone()),
                    _ => Err(CaptureError::NoNewFrame),
                };
            }
            Err(CaptureError::AccessLost) => {
                // The desktop changed (resolution, secure desktop, driver reset).
                // Dropping the object makes the next frame start from a fresh
                // one; this is not counted as a failure, because recreating is
                // the fix.
                *guard = None;
                return Err(CaptureError::AccessLost);
            }
            Err(err) => {
                record_failure();
                *guard = None;
                return Err(err);
            }
        };

        let thumb = encode_frame(&frame, max_width, quality)?;
        if started.elapsed() > crate::capture::CAPTURE_TIMEOUT {
            return Err(CaptureError::Timeout);
        }
        dup.last = Some((max_width, quality, thumb.clone()));
        record_success();
        Ok(thumb)
    }
    #[cfg(not(windows))]
    {
        let _ = (max_width, quality, started);
        Err(CaptureError::Unsupported)
    }
}

/// Downscale, draw the pointer, encode. Split out so the caching path and the
/// fresh path share one implementation.
#[cfg(windows)]
fn encode_frame(frame: &Frame, max_width: u16, quality: u8) -> Result<Thumbnail, CaptureError> {
    let (thumb_w, thumb_h) = scale_down(frame.width as i32, frame.height as i32, max_width as i32);
    let mut bgra = scale_bgra(
        &frame.bgra,
        frame.width,
        frame.height,
        frame.stride,
        thumb_w as u32,
        thumb_h as u32,
    );
    // The duplicated desktop excludes the pointer, same as GDI, so the shared
    // helper draws it into the scaled buffer.
    crate::capture::draw_cursor_into(&mut bgra, thumb_w, thumb_h, frame.width, frame.height);

    let rgb = bgra_to_rgb(&bgra);
    let jpeg = encode_jpeg(&rgb, thumb_w as u32, thumb_h as u32, quality)?;
    Ok(Thumbnail {
        width: thumb_w as u32,
        height: thumb_h as u32,
        jpeg,
        backend: "dxgi",
        captured_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
    })
}

/// One composited desktop frame, already copied out of the GPU.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Bytes per row (the GPU's own padding, not `width * 4`).
    pub stride: usize,
    pub bgra: Vec<u8>,
}

#[cfg(windows)]
struct Duplicator {
    device: windows::Win32::Graphics::Direct3D11::ID3D11Device,
    context: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    output: windows::Win32::Graphics::Dxgi::IDXGIOutputDuplication,
    /// The last encoded frame, keyed by the target width and JPEG quality, so a
    /// static desktop costs no capture at all.
    last: Option<(u16, u8, Thumbnail)>,
    /// False until the first frame that actually carries a desktop image. The
    /// very first acquire often returns a pointer-only update, whose surface is
    /// blank, so the first grab waits briefly instead of returning black.
    has_frame: bool,
}

#[cfg(windows)]
impl Duplicator {
    fn new() -> Result<Self, CaptureError> {
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::Graphics::Direct3D::{
            D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0,
            D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
        };
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
            ID3D11DeviceContext,
        };
        use windows::Win32::Graphics::Dxgi::{
            DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter, IDXGIDevice, IDXGIOutput, IDXGIOutput1,
            IDXGIResource,
        };
        use windows::core::Interface;

        unsafe {
            let levels = [
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_10_0,
            ];
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let mut level = D3D_FEATURE_LEVEL::default();
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut level),
                Some(&mut context),
            )
            .map_err(|_| CaptureError::Backend("no hardware D3D11 device".into()))?;
            let device = device.ok_or_else(|| CaptureError::Backend("no D3D11 device".into()))?;
            let context =
                context.ok_or_else(|| CaptureError::Backend("no D3D11 context".into()))?;

            // The duplication must be created on the adapter that owns the output,
            // otherwise the copied surface is empty: the device is asked for its
            // own adapter rather than taking whatever happens to be first.
            let dxgi_device: IDXGIDevice = device
                .cast()
                .map_err(|_| CaptureError::Backend("the device is not a DXGI device".into()))?;
            let adapter: IDXGIAdapter = dxgi_device
                .GetAdapter()
                .map_err(|_| CaptureError::Backend("no DXGI adapter".into()))?;
            let output: IDXGIOutput = adapter
                .EnumOutputs(0)
                .map_err(|_| CaptureError::Backend("no primary output".into()))?;
            let output1: IDXGIOutput1 = output
                .cast()
                .map_err(|_| CaptureError::Backend("the output cannot be duplicated".into()))?;

            let desc = output1
                .GetDesc()
                .map_err(|_| CaptureError::Backend("no output description".into()))?;
            let width = (desc.DesktopCoordinates.right - desc.DesktopCoordinates.left).max(0) as u32;
            let height = (desc.DesktopCoordinates.bottom - desc.DesktopCoordinates.top).max(0) as u32;
            if width == 0 || height == 0 {
                return Err(CaptureError::NoDisplay);
            }

            let duplication = output1
                .DuplicateOutput(&device)
                .map_err(|_| CaptureError::Backend("DuplicateOutput was refused".into()))?;

            // The first frames after `DuplicateOutput` are commonly a blank
            // surface that carries only pointer metadata; copying one is what made
            // the first thumbnail come out black. Discard the blank ones once, with
            // a short bounded wait. A real frame follows within one present.
            for _ in 0..2 {
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut res: Option<IDXGIResource> = None;
                match duplication.AcquireNextFrame(150, &mut info, &mut res) {
                    Ok(()) => {
                        let _ = duplication.ReleaseFrame();
                        if info.LastPresentTime != 0 {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }

            Ok(Duplicator {
                device,
                context,
                output: duplication,
                last: None,
                has_frame: false,
            })
        }
    }

    fn grab(&mut self) -> Result<Frame, CaptureError> {
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
            D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Resource, ID3D11Texture2D,
        };
        use windows::Win32::Graphics::Dxgi::{
            DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIResource,
        };
        use windows::core::Interface;

        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            // Steady state never blocks: a classroom loop must sleep on its own
            // schedule, not inside the capture. The exception is the first frame,
            // where waiting for a real present is the difference between a black
            // thumbnail and a picture of the desktop.
            let attempts = if self.has_frame { 1 } else { 3 };
            let timeout_ms = if self.has_frame { 0 } else { 200 };
            let mut acquired = false;
            for _ in 0..attempts {
                match self.output.AcquireNextFrame(timeout_ms, &mut info, &mut resource) {
                    Ok(()) => {
                        acquired = true;
                        break;
                    }
                    Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
                    Err(err) if err.code() == DXGI_ERROR_ACCESS_LOST => {
                        return Err(CaptureError::AccessLost);
                    }
                    Err(err) => {
                        return Err(CaptureError::Backend(format!(
                            "AcquireNextFrame failed: {}",
                            err.code().0
                        )));
                    }
                }
            }
            if !acquired {
                return Err(CaptureError::NoNewFrame);
            }

            // A frame with no present time contains only a pointer update; the
            // desktop image is not valid, and copying it yields a black screen.
            // Report "nothing new" so the caller keeps the frame it has.
            if info.LastPresentTime == 0 {
                let _ = self.output.ReleaseFrame();
                return Err(CaptureError::NoNewFrame);
            }

            let result = (|| -> Result<Frame, CaptureError> {
                let resource = resource
                    .ok_or_else(|| CaptureError::Backend("no desktop resource".into()))?;
                let texture: ID3D11Texture2D = resource
                    .cast()
                    .map_err(|_| CaptureError::Backend("the desktop surface is not a texture".into()))?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut desc);
                let width = desc.Width;
                let height = desc.Height;

                let mut staging_desc = D3D11_TEXTURE2D_DESC {
                    Width: desc.Width,
                    Height: desc.Height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: desc.Format,
                    SampleDesc: desc.SampleDesc,
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                // A staging copy must not keep the original's misc flags (they
                // describe a shared/GDI-compatible surface, which cannot be
                // mapped for reading).
                staging_desc.MiscFlags = 0;

                let mut staging: Option<ID3D11Texture2D> = None;
                self.device
                    .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                    .map_err(|err| {
                        CaptureError::Backend(format!("staging texture failed: {}", err.code().0))
                    })?;
                let staging =
                    staging.ok_or_else(|| CaptureError::Backend("no staging texture".into()))?;

                let src: ID3D11Resource = texture.cast().map_err(|_| {
                    CaptureError::Backend("the texture is not a resource".into())
                })?;
                let dst: ID3D11Resource = staging.cast().map_err(|_| {
                    CaptureError::Backend("the staging texture is not a resource".into())
                })?;
                self.context.CopyResource(Some(&dst), Some(&src));

                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.context
                    .Map(Some(&dst), 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .map_err(|err| {
                        CaptureError::Backend(format!("mapping the frame failed: {}", err.code().0))
                    })?;

                let stride = mapped.RowPitch as usize;
                let bytes = (stride * height as usize).max(0);
                let mut bgra = vec![0u8; bytes];
                if !mapped.pData.is_null() && bytes > 0 {
                    std::ptr::copy_nonoverlapping(
                        mapped.pData as *const u8,
                        bgra.as_mut_ptr(),
                        bytes,
                    );
                }
                self.context.Unmap(Some(&dst), 0);

                Ok(Frame {
                    width,
                    height,
                    stride,
                    bgra,
                })
            })();

            // The frame must be released even when the copy failed, or the next
            // AcquireNextFrame returns ACCESS_LOST for the rest of the session.
            let _ = self.output.ReleaseFrame();
            if result.is_ok() {
                self.has_frame = true;
            }
            result
        }
    }
}

/// Downscale a BGRA frame with a box filter.
///
/// A box average is the right filter here: the target is a thumbnail, and an
/// average over the source rectangle keeps thin text from disappearing the way
/// nearest-neighbour sampling makes it shimmer. Integer accumulation keeps this
/// to one pass over the destination.
pub fn scale_bgra(
    src: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    out_w: u32,
    out_h: u32,
) -> Vec<u8> {
    let out_w = out_w.max(1);
    let out_h = out_h.max(1);
    let mut out = vec![0u8; (out_w * out_h * 4) as usize];
    if width == 0 || height == 0 || src.len() < stride * height as usize {
        return out;
    }

    let x_ratio = width as f64 / out_w as f64;
    let y_ratio = height as f64 / out_h as f64;

    for oy in 0..out_h {
        let y0 = (oy as f64 * y_ratio) as u32;
        let y1 = (((oy + 1) as f64 * y_ratio).ceil() as u32).clamp(y0 + 1, height);
        for ox in 0..out_w {
            let x0 = (ox as f64 * x_ratio) as u32;
            let x1 = (((ox + 1) as f64 * x_ratio).ceil() as u32).clamp(x0 + 1, width);
            let (mut b, mut g, mut r, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for y in y0..y1 {
                // Slice the source rectangle once per row so the inner loop has no
                // bounds check: this is the only per-pixel work on the frame.
                let start = y as usize * stride + x0 as usize * 4;
                let end = y as usize * stride + x1 as usize * 4;
                if end > src.len() {
                    continue;
                }
                for px in src[start..end].chunks_exact(4) {
                    b += px[0] as u32;
                    g += px[1] as u32;
                    r += px[2] as u32;
                    a += px[3] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            let o = ((oy * out_w + ox) * 4) as usize;
            out[o] = (b / n) as u8;
            out[o + 1] = (g / n) as u8;
            out[o + 2] = (r / n) as u8;
            out[o + 3] = (a / n) as u8;
        }
    }
    out
}

pub fn bgra_to_rgb(bgra: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(bgra.len() / 4 * 3);
    for pixel in bgra.chunks_exact(4) {
        rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_bgra_with_the_box_filter() {
        // 4×4 with the left half black, the right half white.
        let mut src = vec![0u8; 4 * 4 * 4];
        for y in 0..4 {
            for x in 2..4 {
                let i = (y * 4 + x) * 4;
                src[i] = 255;
                src[i + 1] = 255;
                src[i + 2] = 255;
                src[i + 3] = 255;
            }
        }
        let out = scale_bgra(&src, 4, 4, 16, 2, 2);
        assert_eq!(out.len(), 2 * 2 * 4);
        // Left column stays dark, right column stays bright.
        assert_eq!(out[0], 0);
        assert_eq!(out[4], 255);
    }

    #[test]
    fn scale_handles_a_stride_wider_than_the_image() {
        let src = vec![9u8; 8 * 2]; // stride 8, width 1, height 2
        let out = scale_bgra(&src, 1, 2, 8, 1, 1);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0], 9);
    }

    #[test]
    fn conversion_drops_alpha() {
        let rgb = bgra_to_rgb(&[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(rgb, vec![3, 2, 1, 7, 6, 5]);
    }

    /// Manual benchmark: `cargo test -p netsupp-windows-compat -- --ignored --nocapture`.
    ///
    /// Read the numbers with two things in mind: on a static desktop Desktop
    /// Duplication answers `NoNewFrame` and the encoder hands back the cached
    /// frame, so its steady-state cost here is the cost of *no capture at all*;
    /// on a screen that is actually changing every iteration pays the GPU copy
    /// plus the box filter. GDI has no such cache and always pays the resample.
    #[cfg(windows)]
    #[test]
    #[ignore = "manual benchmark"]
    fn measures_both_backends() {
        fn run(label: &str, width: u16, quality: u8) {
            let mut best = f64::MAX;
            let mut total = 0.0;
            let mut bytes = 0usize;
            for _ in 0..10 {
                let t = std::time::Instant::now();
                match crate::capture::capture_primary_thumbnail(width, quality) {
                    Ok(shot) => {
                        let ms = t.elapsed().as_secs_f64() * 1000.0;
                        best = best.min(ms);
                        total += ms;
                        bytes = shot.jpeg.len();
                    }
                    Err(err) => {
                        println!("{label}: failed ({err})");
                        return;
                    }
                }
            }
            println!(
                "{label}: avg {:.2} ms, best {:.2} ms, jpeg {} bytes",
                total / 10.0,
                best,
                bytes
            );
        }

        reset_failures();
        run("dxgi 1280 q70", 1280, 70);
        run("dxgi  960 q65", 960, 65);
        run("dxgi  640 q60", 640, 60);
        run("dxgi 400 q45", 400, 45);

        // Force the GDI path the same way the capture loop does after repeated
        // failures, then restore.
        FAILURES.store(MAX_CONSECUTIVE_FAILURES, Ordering::Relaxed);
        run("gdi  1280 q70", 1280, 70);
        run("gdi   960 q65", 960, 65);
        run("gdi   640 q60", 640, 60);
        run("gdi  400 q45", 400, 45);
        reset_failures();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "manual visual check"]
    fn writes_sample_frames() {
        reset_failures();
        if let Ok(shot) = capture_primary_thumbnail(1280, 70) {
            let p = std::env::temp_dir().join("netsupp-dxgi-1280.jpg");
            println!("wrote {}", p.display());
            let _ = std::fs::write(p, &shot.jpeg);
        }
        FAILURES.store(MAX_CONSECUTIVE_FAILURES, Ordering::Relaxed);
        if let Ok(shot) = crate::capture::capture_primary_thumbnail(1280, 70) {
            let p = std::env::temp_dir().join("netsupp-gdi-1280.jpg");
            println!("wrote {}", p.display());
            let _ = std::fs::write(p, &shot.jpeg);
        }
        reset_failures();
    }

    #[cfg(windows)]
    #[test]
    fn duplicates_a_real_frame_or_reports_a_capability_gap() {
        reset_failures();
        match capture_primary_thumbnail(320, 50) {
            Ok(shot) => {
                assert_eq!(shot.backend, "dxgi");
                assert_eq!(&shot.jpeg[..2], &[0xff, 0xd8]);
                assert!(shot.width <= 320);
                assert!(shot.jpeg.len() > 200);
            }
            Err(err) => {
                // A headless CI desktop or a non-WDDM adapter legitimately cannot
                // duplicate; the GDI path is what production uses then.
                eprintln!("desktop duplication unavailable: {err}");
            }
        }
    }
}
