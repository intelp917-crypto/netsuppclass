//! Windows compatibility layer.
//!
//! Every OS-specific call used by the product lives behind this crate, and every
//! function answers "did it work?" instead of aborting: a missing API on an older
//! build selects the next implementation in the chain (see [`CaptureBackend`]),
//! and an unavailable optional subsystem never prevents the agent from running.
//!
//! Detection is layer-cake style:
//! 1. **OS identity** — read from the registry (`CurrentBuild`), never from the
//!    manifest-dependent `GetVersionEx`, which lies unless the binary carries a
//!    supported-OS manifest.
//! 2. **Capabilities** — probe modules/APIs with `LoadLibraryW`, which is safe on
//!    every supported Windows version.
//! 3. **Classification** — map to [`netsupp_core::CompatProfile`] so the UI can
//!    state plainly what is fully supported, reduced, legacy or unsupported.
//!
//! Screen capture in this release uses the GDI path, which exists on every
//! supported build (Windows 7 through Windows 11, x86/x64/ARM64 under emulation)
//! and needs no display-composition support. DXGI Desktop Duplication and
//! Windows.Graphics.Capture are detected and reported, and are the preferred
//! backends for the high-frame-rate streaming work in Phase 4
//! (`docs/ROADMAP.md`); the capability report already tells an administrator
//! exactly which backend a given machine will use.

pub mod actions;
pub mod capture;
pub mod caps;
pub mod input;
pub mod inventory;
pub mod metrics;
pub mod os;
pub mod service;
pub mod session;

pub use capture::{CaptureError, Thumbnail, capture_primary_thumbnail};
pub use caps::{Capabilities, CaptureBackend, detect};
pub use metrics::{CpuSample, SystemSampler};
pub use os::os_info;

/// Declare per-monitor DPI awareness so screen captures match physical pixels
/// instead of being virtually scaled by the OS on high-DPI lab machines.
///
/// Must be called once, early, before any window or device context is created.
/// Failure (e.g. on Windows 7, where the API does not exist) is ignored: capture
/// still works, just at the virtualised size.
pub fn init_process_dpi_awareness() {
    #[cfg(windows)]
    {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    }
}

/// True when the process is running with administrator rights, which is required
/// for service installation and for several administrative commands.
pub fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION::default();
            let mut size = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                Some(&mut elevation as *mut _ as *mut core::ffi::c_void),
                core::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut size,
            )
            .is_ok();
            let _ = CloseHandle(token);
            ok && elevation.TokenIsElevated != 0
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}
