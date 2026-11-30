//! Operating-system facts and capability descriptors shared by both sides.
//!
//! Detection itself lives in `netsupp-windows-compat`; the plain data types live
//! here so that protocol messages, the database and the UI all agree on one
//! shape. Nothing in this module performs I/O.

use serde::{Deserialize, Serialize};

/// Coarse compatibility classification (see `docs/WINDOWS_COMPATIBILITY.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompatProfile {
    /// Windows 10 1809+ / Windows 11 / Server 2019+: every subsystem available.
    Modern,
    /// Supported, but one or more optional subsystems degrade (e.g. no DXGI
    /// duplication on very old drivers, no hardware encoding).
    Reduced,
    /// Windows 7 SP1 / 8 / 8.1: core features only, tested build required.
    Legacy,
    /// Known-unsupported build (Vista and earlier, or unknown).
    Unsupported,
}

impl CompatProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            CompatProfile::Modern => "modern",
            CompatProfile::Reduced => "reduced",
            CompatProfile::Legacy => "legacy",
            CompatProfile::Unsupported => "unsupported",
        }
    }
}

/// Presence state of a device in the teacher console inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    /// Announcing and authorized: usable.
    Online,
    /// Known device, not currently announcing.
    Offline,
    /// Discovered, awaiting the teacher's approval (never auto-controlled).
    Pending,
    /// Announcing but explicitly blocked by the teacher.
    Unauthorized,
    /// Agent protocol version or OS build outside the supported range.
    Incompatible,
}

/// A capability that the platform can probe at runtime. Optional subsystems
/// degrade to the next available implementation instead of failing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    DxgiDesktopDuplication,
    WindowsGraphicsCapture,
    GdiScreenCapture,
    HardwareVideoEncode,
    AudioCapture,
    AudioPlayback,
    InputInjection,
    /// Clipboard read/write is available (probed by opening the clipboard).
    Clipboard,
    /// The agent can enumerate and terminate other processes with the rights it
    /// currently holds (Phase 7).
    ProcessPolicy,
    /// The privileged broker is present, so USB/registry policy is enforceable
    /// (Phase 7).
    UsbPolicy,
    KernelDriver,
    SecureDesktopInput,
    MulticastDiscovery,
    Ipv6,
    WakeOnLan,
}

impl Capability {
    pub fn as_str(self) -> &'static str {
        match self {
            Capability::DxgiDesktopDuplication => "dxgi_desktop_duplication",
            Capability::WindowsGraphicsCapture => "windows_graphics_capture",
            Capability::GdiScreenCapture => "gdi_screen_capture",
            Capability::HardwareVideoEncode => "hardware_video_encode",
            Capability::AudioCapture => "audio_capture",
            Capability::AudioPlayback => "audio_playback",
            Capability::InputInjection => "input_injection",
            Capability::Clipboard => "clipboard",
            Capability::ProcessPolicy => "process_policy",
            Capability::UsbPolicy => "usb_policy",
            Capability::KernelDriver => "kernel_driver",
            Capability::SecureDesktopInput => "secure_desktop_input",
            Capability::MulticastDiscovery => "multicast_discovery",
            Capability::Ipv6 => "ipv6",
            Capability::WakeOnLan => "wake_on_lan",
        }
    }
}

/// Operating-system identification. `build` is the real NT build number
/// (`RtlGetVersion`), not the shimmed value reported by `GetVersionEx`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsInfo {
    pub name: String,
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    /// `x86_64`, `x86`, `aarch64`.
    pub arch: String,
    /// 1 = workstation, 2 = domain controller, 3 = server.
    pub product_type: u32,
}

impl OsInfo {
    pub fn display_fa(&self) -> String {
        format!("{} ({} {})", self.name, self.arch, self.build)
    }

    pub fn is_server(&self) -> bool {
        self.product_type == 3
    }
}

impl Default for OsInfo {
    fn default() -> Self {
        Self {
            name: "Windows".into(),
            major: 10,
            minor: 0,
            build: 0,
            arch: std::env::consts::ARCH.to_string(),
            product_type: 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_serialize_snake_case() {
        let json = serde_json::to_string(&CompatProfile::Legacy).unwrap();
        assert_eq!(json, "\"legacy\"");
    }

    #[test]
    fn presence_roundtrips() {
        let json = serde_json::to_string(&Presence::Pending).unwrap();
        assert_eq!(json, "\"pending\"");
        let back: Presence = serde_json::from_str(&json).unwrap();
        assert_eq!(back, Presence::Pending);
    }
}
