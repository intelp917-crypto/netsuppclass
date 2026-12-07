//! The desktop's pixels straight from the graphics card.
//!
//! `BitBlt` from the screen device context reads the composed desktop through
//! a path that costs about 23 ms for a 2560 × 1440 desktop on the machine this
//! was measured on — most of a thirty-a-second frame before anything is even
//! converted. Desktop Duplication hands the same picture over as a Direct3D
//! texture, and a staging copy plus a map is a straight memory read of the
//! same pixels: about four milliseconds here.
//!
//! Nothing is drawn with Direct3D; it is used only to read the desktop.
//! `screen.rs` falls back to `BitBlt` when any step of this fails — a driver
//! without duplication, a locked session, a remote desktop connection — so a
//! share never stops because one path is unavailable.

use std::time::Duration;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter,
    IDXGIDevice, IDXGIOutput, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

/// One desktop that can be duplicated: the device that reads it, the
/// duplication itself, and the staging texture reused for every picture.
pub struct Duplicator {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: IDXGIOutputDuplication,
    staging: Option<ID3D11Resource>,
    size: (u32, u32),
}

impl Duplicator {
    pub fn new() -> Result<Self, String> {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let mut level = D3D_FEATURE_LEVEL_11_0;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut level),
                Some(&mut context),
            )
        }
        .map_err(|err| format!("no Direct3D device for the screen: {err}"))?;
        let device = device.ok_or("Direct3D made no device")?;
        let context = context.ok_or("Direct3D made no context")?;
        let dxgi: IDXGIDevice = device
            .cast()
            .map_err(|err| format!("the device is not a DXGI device: {err}"))?;
        let adapter: IDXGIAdapter = unsafe { dxgi.GetAdapter() }
            .map_err(|err| format!("the screen has no adapter: {err}"))?;
        let output = primary_output(&adapter).ok_or("no display sits at the desktop origin")?;
        let output: IDXGIOutput1 = output
            .cast()
            .map_err(|err| format!("the display cannot be duplicated: {err}"))?;
        let duplication = unsafe { output.DuplicateOutput(&device) }
            .map_err(|err| format!("the desktop refused duplication: {err}"))?;
        Ok(Self {
            device,
            context,
            output: duplication,
            staging: None,
            size: (0, 0),
        })
    }

    /// Wait at most `wait` for the desktop to change, then hand the newest
    /// picture to `work`: its pixels, its width and height, and how many pixels
    /// a row occupies in memory. `Ok(None)` means the desktop did not change,
    /// so nothing needs converting at all.
    pub fn with_frame<R>(
        &mut self,
        wait: Duration,
        work: impl FnOnce(&[u8], usize, usize, usize) -> R,
    ) -> Result<Option<R>, String> {
        let timeout = wait.as_millis().clamp(0, 200) as u32;
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match unsafe {
            self.output
                .AcquireNextFrame(timeout, &mut info, &mut resource)
        } {
            Ok(()) => {}
            Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(err) if err.code() == DXGI_ERROR_ACCESS_LOST => {
                // The desktop changed hands: a lock screen, a secure prompt, a
                // projector being plugged in. The caller makes a new duplication.
                return Err("the desktop changed hands".to_string());
            }
            Err(err) => return Err(format!("the desktop frame was refused: {err}")),
        }
        let Some(resource) = resource else {
            let _ = unsafe { self.output.ReleaseFrame() };
            return Ok(None);
        };
        let texture: ID3D11Texture2D = resource
            .cast()
            .map_err(|err| format!("the frame is not a texture: {err}"))?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        if self.staging.is_none() || self.size != (desc.Width, desc.Height) {
            self.make_staging(&desc)?;
        }
        let source: ID3D11Resource = texture
            .cast()
            .map_err(|err| format!("the texture is not a resource: {err}"))?;
        let staging = self
            .staging
            .as_ref()
            .ok_or("the staging texture was not made")?;
        unsafe { self.context.CopyResource(staging, &source) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(|err| format!("the desktop pixels could not be read: {err}"))?;
        let pitch = mapped.RowPitch as usize;
        let rows = desc.Height as usize;
        let read = if pitch % 4 == 0 {
            let len = pitch.saturating_mul(rows);
            // The mapped bytes stay valid until the matching unmap below.
            let pixels = unsafe { std::slice::from_raw_parts(mapped.pData as *const u8, len) };
            Some(work(pixels, desc.Width as usize, rows, pitch / 4))
        } else {
            None
        };
        unsafe { self.context.Unmap(staging, 0) };
        let _ = unsafe { self.output.ReleaseFrame() };
        read.map(Some)
            .ok_or_else(|| "the desktop rows are not whole pixels".to_string())
    }

    fn make_staging(&mut self, from: &D3D11_TEXTURE2D_DESC) -> Result<(), String> {
        let mut desc = *from;
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.MiscFlags = 0;
        desc.ArraySize = 1;
        desc.MipLevels = 1;
        desc.SampleDesc.Count = 1;
        desc.SampleDesc.Quality = 0;
        let mut texture: Option<ID3D11Texture2D> = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture)) }
            .map_err(|err| format!("the staging texture was refused: {err}"))?;
        let texture = texture.ok_or("the staging texture was not made")?;
        let resource: ID3D11Resource = texture
            .cast()
            .map_err(|err| format!("the staging texture is not a resource: {err}"))?;
        self.staging = Some(resource);
        self.size = (desc.Width, desc.Height);
        Ok(())
    }
}

/// The display whose top-left corner is the desktop origin: the primary one.
fn primary_output(adapter: &IDXGIAdapter) -> Option<IDXGIOutput> {
    for index in 0..8 {
        let Ok(output) = (unsafe { adapter.EnumOutputs(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { output.GetDesc() }) else {
            continue;
        };
        if desc.DesktopCoordinates.left == 0 && desc.DesktopCoordinates.top == 0 {
            return Some(output);
        }
    }
    None
}
