//! Configuration model, defaults and on-disk layout.
//!
//! Configuration is plain JSON so an institution can deploy it with Group
//! Policy, a login script or the installer's silent mode. Every value has a
//! conservative default that works on an isolated classroom LAN with no
//! internet access.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

/// Default UDP port for presence announcements and probes.
pub const DEFAULT_DISCOVERY_PORT: u16 = 47_823;
/// Default TCP port of the student agent session listener.
pub const DEFAULT_AGENT_SESSION_PORT: u16 = 47_824;
/// Default TCP port of the teacher console (loopback-only HTTP + API).
pub const DEFAULT_CONSOLE_HTTP_PORT: u16 = 47_830;
/// IPv4 multicast group used for discovery on networks where broadcast is
/// filtered but multicast is allowed (common on managed switches with IGMP
/// snooping).
pub const DEFAULT_MULTICAST_GROUP: &str = "239.255.42.42";

fn default_discovery_port() -> u16 {
    DEFAULT_DISCOVERY_PORT
}
fn default_multicast() -> String {
    DEFAULT_MULTICAST_GROUP.to_string()
}
fn default_announce_secs() -> u64 {
    15
}
fn default_probe_secs() -> u64 {
    20
}
fn default_offline_secs() -> u64 {
    50
}
fn default_true() -> bool {
    true
}
fn default_log_level() -> String {
    "info".to_string()
}

/// Discovery tuning. Intervals are deliberately slow: a 50-seat lab with a
/// 15 s announce interval produces well under one packet per second in total,
/// and the console's probe makes first contact immediate anyway.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoverySettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_discovery_port")]
    pub port: u16,
    #[serde(default = "default_multicast")]
    pub multicast_group_v4: String,
    /// Seconds between presence announcements (jittered by ±20 %).
    #[serde(default = "default_announce_secs")]
    pub announce_interval_secs: u64,
    /// Console-side probe interval.
    #[serde(default = "default_probe_secs")]
    pub probe_interval_secs: u64,
    /// A device that has not announced for this long is shown as offline.
    #[serde(default = "default_offline_secs")]
    pub offline_after_secs: u64,
    /// Extra subnets to probe directly (e.g. `"192.168.20.0/24"`), for
    /// networks where the console and a lab segment are separated by a router
    /// that drops broadcast. Bounded to /22 or larger to avoid scan storms.
    #[serde(default)]
    pub extra_subnets: Vec<String>,
    /// Cross-subnet discovery relays (`"10.20.0.5:47823"`): agents forward
    /// announcements to a relay which re-broadcasts them on the console side.
    #[serde(default)]
    pub relay_endpoints: Vec<String>,
    /// Send to the limited broadcast address as well as multicast. Disable on
    /// networks where broadcast is expensive.
    #[serde(default = "default_true")]
    pub use_broadcast: bool,
    #[serde(default = "default_true")]
    pub use_multicast: bool,
}

impl Default for DiscoverySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            port: DEFAULT_DISCOVERY_PORT,
            multicast_group_v4: DEFAULT_MULTICAST_GROUP.to_string(),
            announce_interval_secs: default_announce_secs(),
            probe_interval_secs: default_probe_secs(),
            offline_after_secs: default_offline_secs(),
            extra_subnets: Vec::new(),
            relay_endpoints: Vec::new(),
            use_broadcast: true,
            use_multicast: true,
        }
    }
}

/// Student agent configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    /// Empty means "use the computer name".
    #[serde(default)]
    pub device_name: String,
    #[serde(default = "default_agent_port")]
    pub session_port: u16,
    #[serde(default)]
    pub discovery: DiscoverySettings,
    /// Optional list of console device ids allowed to control this agent. When
    /// empty, any console that knows the enrollment code may enroll, and after
    /// enrollment the pinned console key is enforced.
    #[serde(default)]
    pub allowed_console_ids: Vec<String>,
    /// Initial enrollment code (six characters). Normally supplied once by the
    /// administrator through the installer or `netsupp-agent enroll`.
    #[serde(default)]
    pub enrollment_code: Option<String>,
    /// Manual console endpoints to connect to when the console is on another
    /// subnet and discovery is blocked (`"10.20.0.5:47830"`).
    #[serde(default)]
    pub console_endpoints: Vec<String>,
    /// Directory for identity, logs and the local database.
    #[serde(default)]
    pub data_dir: PathBuf,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    /// Show a visible notification in the active session while a teacher is
    /// watching the screen. `false` (classroom default): the student sees no
    /// pop-up and no confirmation for teacher actions; every action is still
    /// written to the tamper-evident audit log on this device.
    #[serde(default)]
    pub activity_notifications: bool,
    /// Allow administrative commands (shutdown, restart, logoff, lock).
    /// Disabling this leaves monitoring and messaging available.
    #[serde(default = "default_true")]
    pub allow_admin_commands: bool,
    /// Allow the teacher to view this device's screen.
    #[serde(default = "default_true")]
    pub allow_screen_monitoring: bool,
    /// Allow the teacher to send keyboard and mouse input to this device
    /// (Phase 4). Every session is audited and ends on disconnect or timeout.
    #[serde(default = "default_true")]
    pub allow_remote_control: bool,
    /// Test-only: acknowledge input batches without injecting them into the real
    /// desktop. The end-to-end harness uses this so it never moves the cursor or
    /// types into an application on the machine running the tests.
    #[serde(default)]
    pub input_test_mode: bool,
    /// Largest file the agent accepts (Phase 5). The console checks the same
    /// bound before offering, so oversized files fail fast.
    #[serde(default = "default_max_file_mb")]
    pub max_file_mb: u64,
    /// Extensions the agent refuses to receive, lower-case without the dot.
    /// Empty disables the filter; an administrator distributing installers can
    /// clear the default list in `agent.json`.
    #[serde(default = "default_blocked_extensions")]
    pub blocked_file_extensions: Vec<String>,
    /// Test-only: sleep this long after each received chunk so the end-to-end
    /// harness can interrupt a transfer deterministically. Zero in production.
    #[serde(default)]
    pub file_test_chunk_delay_ms: u64,
    /// Test-only: answer classroom interaction requests automatically with the
    /// first option instead of showing the student window. The end-to-end harness
    /// uses this so it never opens a window on the machine running the tests.
    #[serde(default)]
    pub interactive_test_mode: bool,
    /// Thumbnail stream defaults used when a console requests monitoring.
    #[serde(default)]
    pub thumbnail: ThumbnailSettings,
}

fn default_max_file_mb() -> u64 {
    512
}

fn default_blocked_extensions() -> Vec<String> {
    ["exe", "msi", "scr", "dll", "bat", "cmd", "ps1", "vbs"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn default_agent_port() -> u16 {
    DEFAULT_AGENT_SESSION_PORT
}

/// Thumbnail/stream defaults (Phase 2 delivers GDI thumbnails; Phase 4 adds
/// DXGI duplication and full-quality streaming, see `docs/ROADMAP.md`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThumbnailSettings {
    #[serde(default = "default_thumb_width")]
    pub max_width: u16,
    #[serde(default = "default_thumb_fps")]
    pub fps: u8,
    /// JPEG quality, 1..=90.
    #[serde(default = "default_thumb_quality")]
    pub quality: u8,
    /// Never capture more often than this, regardless of the requested rate.
    #[serde(default = "default_thumb_min_interval")]
    pub min_interval_ms: u64,
}

fn default_thumb_width() -> u16 {
    480
}
fn default_thumb_fps() -> u8 {
    2
}
fn default_thumb_quality() -> u8 {
    55
}
fn default_thumb_min_interval() -> u64 {
    350
}

impl Default for ThumbnailSettings {
    fn default() -> Self {
        Self {
            max_width: default_thumb_width(),
            fps: default_thumb_fps(),
            quality: default_thumb_quality(),
            min_interval_ms: default_thumb_min_interval(),
        }
    }
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            device_name: String::new(),
            session_port: DEFAULT_AGENT_SESSION_PORT,
            discovery: DiscoverySettings::default(),
            allowed_console_ids: Vec::new(),
            enrollment_code: None,
            console_endpoints: Vec::new(),
            data_dir: default_agent_data_dir(),
            log_level: default_log_level(),
            activity_notifications: false,
            allow_admin_commands: true,
            allow_screen_monitoring: true,
            allow_remote_control: true,
            input_test_mode: false,
            max_file_mb: default_max_file_mb(),
            blocked_file_extensions: default_blocked_extensions(),
            file_test_chunk_delay_ms: 0,
            interactive_test_mode: false,
            thumbnail: ThumbnailSettings::default(),
        }
    }
}

impl AgentConfig {
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)?;
        // Windows editors and PowerShell's `Set-Content -Encoding utf8` prepend a
        // BOM; serde_json treats it as a syntax error, so strip it before parsing.
        let text = text.trim_start_matches('\u{feff}');
        let mut cfg: AgentConfig =
            serde_json::from_str(&text).map_err(|e| CoreError::Config(e.to_string()))?;
        cfg.normalize()?;
        Ok(cfg)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        // Write-then-rename so a crash never leaves a truncated config behind.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn normalize(&mut self) -> Result<()> {
        if self.data_dir.as_os_str().is_empty() {
            self.data_dir = default_agent_data_dir();
        }
        if self.session_port == 0 {
            self.session_port = DEFAULT_AGENT_SESSION_PORT;
        }
        if self.thumbnail.max_width < 120 || self.thumbnail.max_width > 3840 {
            self.thumbnail.max_width = default_thumb_width();
        }
        if self.thumbnail.fps == 0 || self.thumbnail.fps > 30 {
            self.thumbnail.fps = default_thumb_fps();
        }
        if self.thumbnail.quality == 0 || self.thumbnail.quality > 90 {
            self.thumbnail.quality = default_thumb_quality();
        }
        Ok(())
    }

    pub fn config_path(data_dir: &Path) -> PathBuf {
        data_dir.join("agent.json")
    }
}

/// Teacher console configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleConfig {
    /// Loopback HTTP port used by the native window. Never bound to 0.0.0.0.
    #[serde(default = "default_console_port")]
    pub http_port: u16,
    #[serde(default)]
    pub discovery: DiscoverySettings,
    #[serde(default)]
    pub data_dir: PathBuf,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    /// Open the native WebView2 window. `false` starts headless (used by tests
    /// and by the browser-based development preview).
    #[serde(default = "default_true")]
    pub native_window: bool,
    /// Six-character enrollment code shown in the UI. Generated on first run.
    #[serde(default)]
    pub enrollment_code: Option<String>,
    /// Require an explicit teacher click before an enrolled device may be
    /// monitored or controlled. `false` (classroom mode, the default): a device
    /// that proves the enrollment code is admitted immediately — the code is the
    /// permission, and the admission is still written to the audit log. Set it
    /// to `true` for labs where the teacher must vet every machine by hand.
    #[serde(default)]
    pub require_approval: bool,
    /// Automatically request low-rate thumbnails for online devices.
    #[serde(default = "default_true")]
    pub auto_thumbnails: bool,
    /// Poll interval for thumbnail requests.
    #[serde(default = "default_thumb_poll")]
    pub thumbnail_poll_ms: u64,
    /// Optional classroom name used as the default group.
    #[serde(default)]
    pub default_classroom: Option<String>,
}

fn default_console_port() -> u16 {
    DEFAULT_CONSOLE_HTTP_PORT
}
fn default_thumb_poll() -> u64 {
    1200
}

impl Default for ConsoleConfig {
    fn default() -> Self {
        Self {
            http_port: DEFAULT_CONSOLE_HTTP_PORT,
            discovery: DiscoverySettings::default(),
            data_dir: default_console_data_dir(),
            log_level: default_log_level(),
            native_window: true,
            enrollment_code: None,
            require_approval: false,
            auto_thumbnails: true,
            thumbnail_poll_ms: default_thumb_poll(),
            default_classroom: None,
        }
    }
}

impl ConsoleConfig {
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)?;
        // Windows editors and PowerShell's `Set-Content -Encoding utf8` prepend a
        // BOM; serde_json treats it as a syntax error, so strip it before parsing.
        let text = text.trim_start_matches('\u{feff}');
        let mut cfg: ConsoleConfig =
            serde_json::from_str(&text).map_err(|e| CoreError::Config(e.to_string()))?;
        if cfg.data_dir.as_os_str().is_empty() {
            cfg.data_dir = default_console_data_dir();
        }
        Ok(cfg)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn config_path(data_dir: &Path) -> PathBuf {
        data_dir.join("console.json")
    }
}

/// `%PROGRAMDATA%\NetSupp` — machine-wide, writable by the service.
pub fn default_agent_data_dir() -> PathBuf {
    program_data_dir().join("NetSupp")
}

/// `%LOCALAPPDATA%\NetSupp\Console` — per-teacher profile.
pub fn default_console_data_dir() -> PathBuf {
    local_app_data_dir().join("NetSupp").join("Console")
}

fn program_data_dir() -> PathBuf {
    std::env::var_os("PROGRAMDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\ProgramData"))
}

fn local_app_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Users\\Public\\AppData\\Local"))
}

/// Best-effort host name, used as the default display name of a device.
pub fn host_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Windows-PC".to_string())
}

/// Parses `host:port` or a bare IP with a default port.
pub fn parse_endpoint(text: &str, default_port: u16) -> Option<(String, u16)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some((host, port)) = text.rsplit_once(':') {
        if let Ok(port) = port.parse::<u16>() {
            return Some((host.to_string(), port));
        }
    }
    Some((text.to_string(), default_port))
}

/// Validates an IPv4 CIDR no larger than /16 so a mis-typed subnet cannot turn
/// the console into a port scanner.
pub fn validate_subnet_cidr(text: &str) -> Result<()> {
    let (addr, prefix) = text
        .split_once('/')
        .ok_or_else(|| CoreError::Config(format!("The subnet must be written as CIDR: {text}")))?;
    let ip: IpAddr = addr
        .parse()
        .map_err(|_| CoreError::Config(format!("Invalid network address: {text}")))?;
    let prefix: u8 = prefix
        .parse()
        .map_err(|_| CoreError::Config(format!("Invalid prefix length: {text}")))?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    if prefix > max {
        return Err(CoreError::Config(format!("Invalid prefix: {text}")));
    }
    if ip.is_ipv4() && prefix < 16 {
        return Err(CoreError::Config(
            "Scanning subnets larger than /16 is not allowed".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let cfg = AgentConfig::default();
        assert_eq!(cfg.session_port, DEFAULT_AGENT_SESSION_PORT);
        assert!(cfg.discovery.enabled);
        // Classroom mode: teacher actions never interrupt the student.
        assert!(!cfg.activity_notifications);
        assert_eq!(cfg.thumbnail.max_width, 480);
    }

    #[test]
    fn parses_endpoints() {
        assert_eq!(
            parse_endpoint("10.0.0.5:5000", 47830),
            Some(("10.0.0.5".into(), 5000))
        );
        assert_eq!(
            parse_endpoint("10.0.0.5", 47830),
            Some(("10.0.0.5".into(), 47830))
        );
        assert_eq!(parse_endpoint("   ", 1), None);
    }

    #[test]
    fn validates_subnets() {
        assert!(validate_subnet_cidr("192.168.10.0/24").is_ok());
        assert!(validate_subnet_cidr("192.168.10.0/33").is_err());
        assert!(validate_subnet_cidr("10.0.0.0/8").is_err());
        assert!(validate_subnet_cidr("not-a-subnet").is_err());
    }

    #[test]
    fn config_roundtrips_through_disk() {
        let dir = std::env::temp_dir().join(format!("netsupp-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.json");
        let mut cfg = AgentConfig::default();
        cfg.device_name = "LAB-PC-01".into();
        cfg.save(&path).unwrap();
        let loaded = AgentConfig::load_or_default(&path).unwrap();
        assert_eq!(loaded.device_name, "LAB-PC-01");
        std::fs::remove_dir_all(&dir).ok();
    }
}
