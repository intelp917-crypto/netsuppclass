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
pub mod dxgi_capture;
pub mod foreground;
pub mod input;
pub mod inventory;
pub mod machine;
pub mod metrics;
pub mod os;
pub mod processes;
pub mod service;
pub mod session;

pub use capture::{CaptureError, Thumbnail, capture_primary_thumbnail};
pub use caps::{Capabilities, CaptureBackend, detect};
pub use foreground::{ForegroundApp, foreground_app};
pub use metrics::{CpuSample, SystemSampler};
pub use os::os_info;
pub use processes::{ProcessInfo, list_processes, terminate};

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

/// Attach the standard output to the console that started this process.
///
/// The console and the installer are Windows-subsystem binaries so that a
/// double-clicked shortcut never flashes a command window. A teacher who runs
/// `netsupp-console.exe diagnostics` from a terminal still expects the output
/// there, so the parent console is attached when one exists. Called before any
/// printing, it is a no-op when the program was started from Explorer.
pub fn attach_parent_console() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// Show a blocking message box, used when a GUI program cannot start.
///
/// A double-clicked shortcut only looks broken when the program dies quietly:
/// the console window closes before anyone can read the reason. Every fatal
/// start-up path reports through here instead.
pub fn message_box(title: &str, text: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            MB_ICONERROR, MB_OK, MESSAGEBOX_STYLE, MessageBoxW,
        };
        use windows::core::PCWSTR;

        let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MESSAGEBOX_STYLE(MB_OK.0 | MB_ICONERROR.0),
            );
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("{title}: {text}");
    }
}

/// Bring a window with this exact title to the front, so starting the program a
/// second time focuses the window that is already open instead of doing nothing.
pub fn summon_window(title: &str) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
        };
        use windows::core::PCWSTR;

        let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let Ok(hwnd) = (unsafe { FindWindowW(None, PCWSTR(title.as_ptr())) }) else {
            return false;
        };
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        true
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        false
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
