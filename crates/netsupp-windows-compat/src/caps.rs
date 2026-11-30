//! Runtime capability detection and compatibility classification.

use netsupp_core::platform::{Capability, CompatProfile, OsInfo};

use crate::os::os_info;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureBackend {
    /// DXGI Desktop Duplication: lowest CPU, needs Windows 8+ and WDDM drivers.
    Dxgi,
    /// Windows.Graphics.Capture: needs Windows 10 1809+, best for window capture.
    WindowsGraphicsCapture,
    /// GDI BitBlt/StretchBlt: universally available, CPU-based downscale.
    Gdi,
}

impl CaptureBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            CaptureBackend::Dxgi => "dxgi",
            CaptureBackend::WindowsGraphicsCapture => "wgc",
            CaptureBackend::Gdi => "gdi",
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Capabilities {
    pub os: OsInfo,
    pub profile: CompatProfile,
    /// Backend selected for this machine (first available in `capture_chain`).
    pub capture: CaptureBackend,
    pub capture_chain: Vec<CaptureBackend>,
    pub hardware_encode: bool,
    /// The optional kernel driver is loaded and reachable.
    pub driver_loaded: bool,
    pub driver_version: Option<String>,
    pub multicast_discovery: bool,
    pub ipv6: bool,
    pub input_injection: bool,
    pub wake_on_lan: bool,
    pub capabilities: Vec<Capability>,
}

impl Capabilities {
    pub fn supports(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    /// Compact list of capability strings for the discovery packet.
    pub fn capability_strings(&self) -> Vec<String> {
        self.capabilities
            .iter()
            .map(|c| c.as_str().to_string())
            .collect()
    }
}

/// Map an OS version to a support class.
///
/// * Windows 10 1809 (build 17763) and newer, Windows 11, Server 2019+: **Modern**
/// * Windows 10 1507–1803: **Reduced** (no Windows.Graphics.Capture)
/// * Windows 7 SP1 / 8 / 8.1: **Legacy** (separate build profile, field-tested)
/// * Anything else: **Unsupported**
pub fn classify(major: u32, minor: u32, build: u32) -> CompatProfile {
    match (major, minor) {
        (10, _) if build >= 17_763 => CompatProfile::Modern,
        (10, _) if build >= 10_240 => CompatProfile::Reduced,
        (6, 1) | (6, 2) | (6, 3) => CompatProfile::Legacy,
        _ => CompatProfile::Unsupported,
    }
}

/// Probe whether a DLL can be loaded. `LoadLibraryW` without a path only finds
/// system DLLs, and unloading immediately keeps the handle count clean.
pub fn module_available(name: &str) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FreeLibrary;
        use windows::Win32::System::LibraryLoader::LoadLibraryW;
        use windows::core::PCWSTR;

        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            match LoadLibraryW(PCWSTR(wide.as_ptr())) {
                Ok(handle) if !handle.is_invalid() => {
                    let _ = FreeLibrary(handle);
                    true
                }
                _ => false,
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        false
    }
}

/// Probe whether input injection can actually reach the interactive desktop.
///
/// This opens the input desktop, which fails when the process runs in a
/// non-interactive window station (a Session 0 service) or when the desktop is
/// locked by another user. It cannot prove that a *specific* target window will
/// accept the events — UIPI still blocks elevated windows — so the capability is
/// advertised as "injection is available", not "every window can be controlled".
pub fn probe_input_injection() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::System::StationsAndDesktops::{
            CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_SWITCHDESKTOP, OpenInputDesktop,
        };
        unsafe {
            match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_SWITCHDESKTOP) {
                Ok(desktop) => {
                    let _ = CloseDesktop(desktop);
                    true
                }
                Err(_) => false,
            }
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Probe clipboard access without changing its contents.
pub fn probe_clipboard() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
        unsafe {
            if OpenClipboard(None).is_ok() {
                let _ = CloseClipboard();
                true
            } else {
                false
            }
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Probe the optional kernel driver by opening its device object. This is the
/// same check the driver's user-mode client performs, so a "loaded" report here
/// means the feature is actually usable, not merely installed.
pub fn probe_driver() -> (bool, Option<String>) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_SHARE_READ,
            FILE_SHARE_WRITE, OPEN_EXISTING,
        };
        use windows::core::w;

        let path = w!(r"\\.\NetSuppDrv");
        unsafe {
            match CreateFileW(
                path,
                FILE_GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            ) {
                Ok(handle) => {
                    let _ = CloseHandle(handle);
                    (true, None)
                }
                Err(_) => (false, None),
            }
        }
    }
    #[cfg(not(windows))]
    {
        (false, None)
    }
}

/// Full detection pass. Cheap (a handful of registry reads and two
/// `LoadLibraryW` calls) and safe to run once at startup.
pub fn detect() -> Capabilities {
    let os = os_info();
    let profile = classify(os.major, os.minor, os.build);

    let mut chain = Vec::new();
    if module_available("d3d11.dll") && module_available("dxgi.dll") {
        chain.push(CaptureBackend::Dxgi);
    }
    if os.major >= 10 && os.build >= 17_763 && module_available("windows.graphics.capture.dll") {
        chain.push(CaptureBackend::WindowsGraphicsCapture);
    }
    chain.push(CaptureBackend::Gdi);

    let capture = *chain.first().unwrap_or(&CaptureBackend::Gdi);
    let hardware_encode = module_available("mfplat.dll") && module_available("d3d11.dll");
    let (driver_loaded, driver_version) = probe_driver();
    let input_injection = probe_input_injection();

    let mut capabilities = Vec::new();
    if chain.contains(&CaptureBackend::Dxgi) {
        capabilities.push(Capability::DxgiDesktopDuplication);
    }
    if chain.contains(&CaptureBackend::WindowsGraphicsCapture) {
        capabilities.push(Capability::WindowsGraphicsCapture);
    }
    capabilities.push(Capability::GdiScreenCapture);
    if hardware_encode {
        capabilities.push(Capability::HardwareVideoEncode);
    }
    capabilities.push(Capability::AudioPlayback);
    if input_injection {
        capabilities.push(Capability::InputInjection);
    }
    // Clipboard sync is not implemented yet, so `clipboard` is deliberately not
    // advertised even when the probe succeeds: a capability string means "usable
    // today", not "the OS has this API".
    capabilities.push(Capability::MulticastDiscovery);
    capabilities.push(Capability::Ipv6);
    capabilities.push(Capability::WakeOnLan);
    if driver_loaded {
        capabilities.push(Capability::KernelDriver);
    }

    Capabilities {
        os,
        profile,
        capture,
        capture_chain: chain,
        hardware_encode,
        driver_loaded,
        driver_version,
        multicast_discovery: true,
        ipv6: true,
        input_injection,
        wake_on_lan: true,
        capabilities,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_supported_builds() {
        assert_eq!(classify(10, 0, 26_100), CompatProfile::Modern);
        assert_eq!(classify(10, 0, 17_763), CompatProfile::Modern);
        assert_eq!(classify(10, 0, 16_299), CompatProfile::Reduced);
        assert_eq!(classify(6, 1, 7601), CompatProfile::Legacy);
        assert_eq!(classify(6, 3, 9600), CompatProfile::Legacy);
        assert_eq!(classify(5, 1, 2600), CompatProfile::Unsupported);
    }

    #[test]
    fn detection_always_has_a_capture_backend() {
        let caps = detect();
        assert!(!caps.capture_chain.is_empty());
        assert!(caps.capture_chain.contains(&CaptureBackend::Gdi));
        assert!(caps.supports(Capability::GdiScreenCapture));
        assert!(!caps.capability_strings().is_empty());
    }

    #[test]
    fn gdi_is_always_last_resort() {
        let caps = detect();
        assert_eq!(caps.capture_chain.last(), Some(&CaptureBackend::Gdi));
    }
}
