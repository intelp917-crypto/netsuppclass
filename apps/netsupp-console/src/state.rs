//! Shared console state: inventory, live sessions, and the event stream the
//! dashboard subscribes to.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use netsupp_audit::{AuditAction, AuditLog, AuditEntry};
use netsupp_core::platform::{CompatProfile, OsInfo, Presence};
use netsupp_core::persian;
use netsupp_core::{DeviceId, config::ConsoleConfig};
use netsupp_discovery::PeerEvent;
use netsupp_network::handshake::ClientOptions;
use netsupp_network::session::SessionSender;
use netsupp_network::{NetworkError, ReconnectPolicy, Session};
use netsupp_protocol::{AgentCommand, CommandRequest, HealthReport, Message};
use netsupp_security::{Identity, TrustStore};
use netsupp_storage::Store;
use serde::Serialize;
use tokio::sync::broadcast;
use tracing::{debug, info, warn};

use crate::trust::ConsoleTrust;


/// Thumbnail settings for the grid (low rate, low quality) and for a device the
/// teacher has opened (higher rate, better quality). The agent never sends more
/// than the requested rate, and the grid never asks for more than 2 fps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchSettings {
    pub width: u16,
    pub fps: u8,
    pub quality: u8,
}

impl WatchSettings {
    pub const GRID: WatchSettings = WatchSettings {
        width: 400,
        fps: 1,
        quality: 45,
    };
    pub const FOCUS: WatchSettings = WatchSettings {
        width: 1280,
        fps: 6,
        quality: 70,
    };
}

impl Default for WatchSettings {
    fn default() -> Self {
        Self::GRID
    }
}

#[derive(Debug, Clone)]
pub struct ThumbnailData {
    pub bytes: Arc<Vec<u8>>,
    pub version: i64,
}

#[derive(Debug)]
pub struct DeviceRuntime {
    pub addr: Option<SocketAddr>,
    pub presence: Presence,
    pub sender: Option<SessionSender>,
    pub health: Option<HealthReport>,
    pub os: Option<OsInfo>,
    pub capabilities: Vec<String>,
    pub thumbnail: Option<ThumbnailData>,
    pub watch: WatchSettings,
    pub watching: bool,
    pub last_error: Option<String>,
    pub last_contact_unix: i64,
    pub connected_since: Option<Instant>,
    pub last_command: Option<String>,
}

impl Default for DeviceRuntime {
    fn default() -> Self {
        Self {
            addr: None,
            presence: Presence::Offline,
            sender: None,
            health: None,
            os: None,
            capabilities: Vec::new(),
            thumbnail: None,
            watch: WatchSettings::default(),
            watching: false,
            last_error: None,
            last_contact_unix: 0,
            connected_since: None,
            last_command: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Dashboard payloads
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub student: String,
    pub ip: String,
    pub port: u16,
    pub os: String,
    pub arch: String,
    pub profile: String,
    pub profile_fa: String,
    pub presence: Presence,
    pub presence_fa: String,
    pub authorized: bool,
    pub blocked: bool,
    pub connected: bool,
    pub watching: bool,
    pub cpu_percent: Option<f32>,
    pub cpu_fa: String,
    pub memory_fa: String,
    pub memory_percent: f32,
    pub memory_percent_fa: String,
    pub user: String,
    pub last_seen_fa: String,
    pub last_seen_unix: i64,
    pub agent_version: String,
    pub capture: String,
    pub screen: String,
    pub thumbnail_version: i64,
    pub classroom_id: Option<i64>,
    pub uptime_fa: String,
    pub driver_loaded: bool,
    pub last_command: Option<String>,
    pub error: Option<String>,
}

/// Broadcast quality/size settings. Defaults are chosen for a 100 Mbit classroom
/// switch: 1024 px at 2 fps is roughly 60–120 KB/s in total, regardless of how
/// many students are watching, because the frame is encoded once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastSettings {
    pub width: u16,
    pub fps: u8,
    pub quality: u8,
}

impl BroadcastSettings {
    pub const DEFAULT: BroadcastSettings = BroadcastSettings {
        width: 1024,
        fps: 2,
        quality: 55,
    };

    pub fn clamped(self) -> Self {
        Self {
            width: self.width.clamp(480, 1920),
            fps: self.fps.clamp(1, 10),
            quality: self.quality.clamp(25, 85),
        }
    }
}

impl Default for BroadcastSettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BroadcastView {
    pub active: bool,
    pub viewers: usize,
    pub seq: u32,
    pub width: u16,
    pub fps: u8,
    pub quality: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    pub total: usize,
    pub online: usize,
    pub offline: usize,
    pub pending: usize,
    pub connected: usize,
    pub watching: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetworkView {
    pub interfaces: Vec<String>,
    pub discovery_enabled: bool,
    pub discovery_port: u16,
    pub session_port: u16,
    pub http_port: u16,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub about: netsupp_core::version::AboutInfo,
    pub devices: Vec<DeviceView>,
    pub stats: Stats,
    pub network: NetworkView,
    pub enrollment_code: Option<String>,
    pub capabilities: Vec<String>,
    pub profile_fa: String,
    pub os_fa: String,
    pub driver_fa: String,
    pub service_fa: String,
    pub started_fa: String,
    pub classrooms: Vec<ClassroomView>,
    pub now_fa: String,
    pub broadcast: BroadcastView,
    /// True when a freshly enrolled device is admitted without a teacher click.
    pub auto_accept: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClassroomView {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub devices: usize,
}

/// Server-sent events consumed by the dashboard.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DashboardEvent {
    Snapshot(Box<Snapshot>),
    Device(Box<DeviceView>),
    Removed { id: String },
    Toast { level: ToastLevel, text: String },
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastLevel {
    Info,
    Success,
    Warning,
    Error,
}

// ---------------------------------------------------------------------------
// Inner state
// ---------------------------------------------------------------------------

pub struct Inner {
    pub config: ConsoleConfig,
    pub identity: Identity,
    pub store: Arc<Store>,
    pub trust: Arc<ConsoleTrust>,
    pub audit: Arc<AuditLog>,
    pub events: broadcast::Sender<DashboardEvent>,
    pub profile: CompatProfile,
    pub os: OsInfo,
    pub capabilities: Vec<String>,
    pub started_at: Instant,
    pub discovery_running: std::sync::atomic::AtomicBool,
    pub broadcast_active: AtomicBool,
    pub broadcast_seq: std::sync::atomic::AtomicU32,
    pub broadcast_viewers: std::sync::atomic::AtomicUsize,
    pub broadcast_cfg: Mutex<BroadcastSettings>,
    runtimes: Mutex<HashMap<DeviceId, DeviceRuntime>>,
    connectors: Mutex<HashSet<DeviceId>>,
    pub shutdown: AtomicBool,
}

pub type AppState = Arc<Inner>;

impl Inner {
    pub fn new(
        config: ConsoleConfig,
        identity: Identity,
        store: Arc<Store>,
        trust: Arc<ConsoleTrust>,
        audit: Arc<AuditLog>,
        caps: netsupp_windows_compat::Capabilities,
    ) -> Self {
        let (events, _) = broadcast::channel(512);
        Self {
            config,
            identity,
            store,
            trust,
            audit,
            events,
            profile: caps.profile,
            os: caps.os.clone(),
            capabilities: caps.capability_strings(),
            started_at: Instant::now(),
            discovery_running: std::sync::atomic::AtomicBool::new(false),
            broadcast_active: AtomicBool::new(false),
            broadcast_seq: std::sync::atomic::AtomicU32::new(0),
            broadcast_viewers: std::sync::atomic::AtomicUsize::new(0),
            broadcast_cfg: Mutex::new(BroadcastSettings::DEFAULT),
            runtimes: Mutex::new(HashMap::new()),
            connectors: Mutex::new(HashSet::new()),
            shutdown: AtomicBool::new(false),
        }
    }

    pub fn runtime_snapshot(&self) -> HashMap<DeviceId, DeviceRuntime> {
        self.runtimes
            .lock()
            .expect("runtime lock")
            .iter()
            .map(|(id, rt)| {
                (
                    *id,
                    DeviceRuntime {
                        addr: rt.addr,
                        presence: rt.presence,
                        sender: rt.sender.clone(),
                        health: rt.health.clone(),
                        os: rt.os.clone(),
                        capabilities: rt.capabilities.clone(),
                        thumbnail: rt.thumbnail.clone(),
                        watch: rt.watch,
                        watching: rt.watching,
                        last_error: rt.last_error.clone(),
                        last_contact_unix: rt.last_contact_unix,
                        connected_since: rt.connected_since,
                        last_command: rt.last_command.clone(),
                    },
                )
            })
            .collect()
    }

    pub fn with_runtime<R>(&self, device: &DeviceId, f: impl FnOnce(&mut DeviceRuntime) -> R) -> Option<R> {
        let mut map = self.runtimes.lock().expect("runtime lock");
        map.get_mut(device).map(f)
    }

    pub fn forget_runtime(&self, device: &DeviceId) {
        self.runtimes.lock().expect("runtime lock").remove(device);
    }

    pub fn thumbnail(&self, device: &DeviceId) -> Option<ThumbnailData> {
        self.runtimes
            .lock()
            .expect("runtime lock")
            .get(device)
            .and_then(|rt| rt.thumbnail.clone())
    }

    /// Sessions that should receive teacher broadcasts: authorised, unblocked
    /// and currently connected.
    pub fn broadcast_targets(&self) -> Vec<SessionSender> {
        let map = self.runtimes.lock().expect("runtime lock");
        map.iter()
            .filter(|(id, rt)| rt.sender.is_some() && self.is_authorized(id))
            .filter_map(|(_, rt)| rt.sender.clone())
            .collect()
    }

    pub fn sender(&self, device: &DeviceId) -> Option<SessionSender> {
        self.runtimes
            .lock()
            .expect("runtime lock")
            .get(device)
            .and_then(|rt| rt.sender.clone())
    }

    pub fn is_connectable(&self, device: &DeviceId) -> bool {
        if self.shutdown.load(Ordering::Relaxed) {
            return false;
        }
        match self.store.device(&device.to_hex()) {
            Ok(Some(record)) => !record.blocked,
            _ => false,
        }
    }

    pub fn is_authorized(&self, device: &DeviceId) -> bool {
        self.trust.is_authorized(device)
    }

    // -- discovery -------------------------------------------------------

    pub fn handle_peer_event(self: &Arc<Self>, event: PeerEvent) {
        match event {
            PeerEvent::Discovered(info) | PeerEvent::Updated(info) => {
                let id = info.device_id.to_hex();
                let now = netsupp_core::jalali::unix_seconds_now();
                let ip = info.addr.ip().to_string();
                let record = netsupp_storage::DiscoveryRecord {
                    device_id: &id,
                    display_name: &info.display_name,
                    os_name: &info.os_label,
                    os_build: info.os.build,
                    arch: &info.arch,
                    profile: compat_profile_for(info.os.build, info.os.major, info.os.minor).as_str(),
                    last_ip: Some(&ip),
                    last_seen: now,
                    agent_version: &info.agent_version,
                };
                if let Err(err) = self.store.upsert_discovered(&record) {
                    warn!(%err, "ذخیره دستگاه ناموفق بود");
                }

                let device = info.device_id;
                {
                    let mut map = self.runtimes.lock().expect("runtime lock");
                    let rt = map.entry(device).or_default();
                    rt.addr = Some(info.addr);
                    rt.os = Some(info.os.clone());
                    rt.capabilities = info.capabilities.clone();
                    rt.last_contact_unix = now;
                    if rt.sender.is_some() {
                        rt.presence = if self.is_authorized(&device) {
                            Presence::Online
                        } else {
                            Presence::Pending
                        };
                    } else if !self.is_authorized(&device) {
                        rt.presence = Presence::Pending;
                    }
                }
                self.broadcast_device(device);
                self.spawn_connector(device);
            }
            PeerEvent::Lost(device) => {
                let was_connected = self
                    .with_runtime(&device, |rt| rt.sender.is_some())
                    .unwrap_or(false);
                if !was_connected {
                    self.with_runtime(&device, |rt| rt.presence = Presence::Offline);
                    self.broadcast_device(device);
                }
            }
        }
    }

    // -- connectors ------------------------------------------------------

    pub fn spawn_connector(self: &Arc<Self>, device: DeviceId) {
        {
            let mut guard = self.connectors.lock().expect("connector lock");
            if !guard.insert(device) {
                return;
            }
        }
        let state = self.clone();
        tokio::spawn(async move {
            let runner = state.clone();
            runner.run_connector(device).await;
            state.connectors.lock().expect("connector lock").remove(&device);
        });
    }

    async fn run_connector(self: Arc<Self>, device: DeviceId) {
        let policy = ReconnectPolicy::default();
        let mut attempt: u32 = 0;
        loop {
            if !self.is_connectable(&device) {
                debug!(device = %device.short_hex(), "اتصال‌گیرنده متوقف شد");
                return;
            }
            if self.shutdown.load(Ordering::Relaxed) {
                return;
            }
            let addr = match self.with_runtime(&device, |rt| rt.addr) {
                Some(Some(addr)) => addr,
                _ => {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                }
            };

            let mut options = ClientOptions::new(netsupp_core::config::host_name());
            options.enrollment_code = self.trust.current_code();
            options.os = self.os.clone();
            options.capabilities = self.capabilities.clone();
            options.session_port = self.config.http_port;
            options.expected_device = Some(device);
            options.timeout = Duration::from_secs(6);

            match netsupp_network::connect(addr, &self.identity, self.trust.as_ref(), &options).await
            {
                Ok((stream, established)) => {
                    attempt = 0;
                    // Classroom mode: the enrollment code *is* the permission, so a
                    // device that just proved it is admitted immediately. The
                    // admission is still audited; set `require_approval = true` in
                    // console.json to go back to click-to-admit.
                    if !self.config.require_approval && !self.is_authorized(&device) {
                        if self.store.set_authorized(&device.to_hex(), true).is_ok() {
                            let _ = self.audit.append(
                                "استاد",
                                AuditAction::DeviceAutoAuthorized,
                                Some(&device.to_hex()),
                                "پذیرش خودکار پس از اثبات کد ثبت",
                            );
                            info!(device = %device.short_hex(), "دستگاه به‌طور خودکار پذیرفته شد");
                            self.toast(
                                ToastLevel::Success,
                                "دستگاه جدید بدون نیاز به تأیید به کلاس اضافه شد",
                            );
                        }
                    }
                    let console = established.peer.display_name.clone();
                    let enrolled_now = established.enrolled_now;
                    info!(device = %device.short_hex(), %addr, "اتصال برقرار شد");
                    let mut session = Session::start(stream, established);
                    let sender = session.sender.clone();
                    self.with_runtime(&device, |rt| {
                        rt.sender = Some(sender.clone());
                        rt.presence = if self.is_authorized(&device) {
                            Presence::Online
                        } else {
                            Presence::Pending
                        };
                        rt.last_error = None;
                        rt.connected_since = Some(Instant::now());
                    });
                    self.broadcast_device(device);

                    if enrolled_now {
                        let _ = self.audit.append(
                            &console,
                            AuditAction::AgentEnrolled,
                            Some(&device.to_hex()),
                            &format!("ثبت خودکار از {addr}"),
                        );
                        self.toast(
                            ToastLevel::Success,
                            &format!(
                                "دستگاه {} ثبت شد و در انتظار تأیید است",
                                device.short_hex()
                            ),
                        );
                    }

                    if self.is_authorized(&device) {
                        // Ask for an inventory snapshot once per session, then let
                        // the agent's own 5 s health tick keep the card fresh.
                        let request = CommandRequest {
                            id: next_command_id(),
                            command: AgentCommand::RequestInventory,
                        };
                        let _ = sender.send(Message::Command(request)).await;
                        let watch = self
                            .with_runtime(&device, |rt| rt.watch)
                            .unwrap_or_default();
                        self.request_watch(&device, watch).await;
                    }

                    self.session_loop(&device, &mut session).await;

                    self.with_runtime(&device, |rt| {
                        rt.sender = None;
                        rt.presence = Presence::Offline;
                        rt.watching = false;
                        rt.connected_since = None;
                    });
                    self.broadcast_device(device);
                }
                Err(err) => {
                    let message = describe_connect_error(&err);
                    let is_permanent = matches!(
                        err,
                        NetworkError::TrustMismatch | NetworkError::VersionMismatch { .. }
                    );
                    self.with_runtime(&device, |rt| {
                        rt.last_error = Some(message.clone());
                        if is_permanent {
                            rt.presence = Presence::Incompatible;
                        }
                    });
                    if is_permanent {
                        let _ = self.audit.append(
                            "کنسول",
                            AuditAction::AuthFailure,
                            Some(&device.to_hex()),
                            &message,
                        );
                        self.broadcast_device(device);
                        self.toast(ToastLevel::Error, &message);
                        return;
                    }
                    debug!(device = %device.short_hex(), %message, "تلاش اتصال ناموفق بود");
                    self.broadcast_device(device);
                }
            }

            attempt = attempt.saturating_add(1);
            let delay = policy.delay(attempt);
            tokio::time::sleep(delay).await;
        }
    }

    async fn session_loop(&self, device: &DeviceId, session: &mut Session) {
        while let Some(message) = session.recv().await {
            match message {
                Message::Health(health) => {
                    let now = netsupp_core::jalali::unix_seconds_now();
                    self.with_runtime(device, |rt| {
                        rt.health = Some(health);
                        rt.last_contact_unix = now;
                        rt.presence = if self.is_authorized(device) {
                            Presence::Online
                        } else {
                            Presence::Pending
                        };
                    });
                    self.broadcast_device(*device);
                }
                Message::ScreenFrame(frame) => {
                    let data = ThumbnailData {
                        version: frame.captured_ms as i64,
                        bytes: Arc::new(frame.jpeg),
                    };
                    self.with_runtime(device, |rt| {
                        rt.thumbnail = Some(data);
                        rt.watching = true;
                        rt.last_contact_unix = netsupp_core::jalali::unix_seconds_now();
                    });
                    self.broadcast_device(*device);
                }
                Message::CommandResult(result) => {
                    let detail = result.detail.clone();
                    let ok = result.ok;
                    self.with_runtime(device, |rt| {
                        rt.last_command = Some(detail.clone());
                    });
                    let _ = self.audit.append(
                        "کنسول",
                        if ok {
                            AuditAction::CommandSucceeded
                        } else {
                            AuditAction::CommandFailed
                        },
                        Some(&device.to_hex()),
                        &detail,
                    );
                    self.toast(
                        if ok {
                            ToastLevel::Success
                        } else {
                            ToastLevel::Error
                        },
                        &format!("{}: {detail}", device.short_hex()),
                    );
                    self.broadcast_device(*device);
                }
                Message::Inventory(_inventory) => {
                    // Inventory is stored by the UI on demand; nothing further to
                    // do here beyond acknowledging the message.
                    self.with_runtime(device, |rt| {
                        rt.last_contact_unix = netsupp_core::jalali::unix_seconds_now();
                    });
                }
                Message::Error { code, message } => {
                    let text = format!("{} ({code})", message);
                    self.toast(ToastLevel::Warning, &text);
                }
                _ => {}
            }
        }
    }

    /// Called when a teacher approves a device. If a session is already open (the
    /// agent connected while pending) monitoring starts immediately; otherwise the
    /// connector is (re)started.
    pub async fn activate_device(self: &Arc<Self>, device: DeviceId) {
        if self.sender(&device).is_some() {
            self.with_runtime(&device, |rt| rt.presence = Presence::Online);
            let watch = self.with_runtime(&device, |rt| rt.watch).unwrap_or_default();
            self.request_watch(&device, watch).await;
            if let Some(sender) = self.sender(&device) {
                let request = CommandRequest {
                    id: next_command_id(),
                    command: AgentCommand::RequestInventory,
                };
                let _ = sender.send(Message::Command(request)).await;
            }
            self.broadcast_device(device);
        } else {
            self.spawn_connector(device);
        }
    }

    pub async fn request_watch(&self, device: &DeviceId, settings: WatchSettings) {
        self.with_runtime(device, |rt| {
            rt.watch = settings;
            rt.watching = true;
        });
        if let Some(sender) = self.sender(device) {
            if self.is_authorized(device) {
                let command = if settings.fps == 0 {
                    AgentCommand::StopScreenWatch
                } else {
                    AgentCommand::StartScreenWatch {
                        max_width: settings.width,
                        fps: settings.fps,
                        quality: settings.quality,
                    }
                };
                let request = CommandRequest {
                    id: next_command_id(),
                    command,
                };
                let _ = sender.send(Message::Command(request)).await;
                let _ = self.audit.append(
                    "کنسول",
                    AuditAction::ScreenWatchStarted,
                    Some(&device.to_hex()),
                    &format!("عرض {}، {} fps", settings.width, settings.fps),
                );
            }
        }
        self.broadcast_device(*device);
    }

    pub async fn stop_watch(&self, device: &DeviceId) {
        self.with_runtime(device, |rt| {
            rt.watching = false;
            rt.thumbnail = None;
        });
        if let Some(sender) = self.sender(device) {
            let request = CommandRequest {
                id: next_command_id(),
                command: AgentCommand::StopScreenWatch,
            };
            let _ = sender.send(Message::Command(request)).await;
        }
        self.broadcast_device(*device);
    }

    // -- views -----------------------------------------------------------

    pub fn device_views(&self) -> Vec<DeviceView> {
        let records = self.store.devices().unwrap_or_default();
        let runtimes = self.runtime_snapshot();
        let mut out: Vec<DeviceView> = records
            .iter()
            .map(|record| {
                let id = DeviceId::from_hex(&record.device_id).unwrap_or(DeviceId::ZERO);
                let runtime = runtimes.get(&id);
                self.view(record, runtime, id)
            })
            .collect();
        out.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| a.name.cmp(&b.name))
        });
        out
    }

    fn view(
        &self,
        record: &netsupp_storage::DeviceRecord,
        runtime: Option<&DeviceRuntime>,
        _id: DeviceId,
    ) -> DeviceView {
        let presence = if record.blocked {
            Presence::Unauthorized
        } else {
            runtime.map(|rt| rt.presence).unwrap_or(Presence::Offline)
        };
        let health = runtime.and_then(|rt| rt.health.as_ref());
        let now = netsupp_core::jalali::unix_seconds_now();
        let last_seen = record.last_seen.unwrap_or(0);
        let connected = runtime.map(|rt| rt.sender.is_some()).unwrap_or(false);

        let memory_percent = health
            .filter(|h| h.memory_total_mb > 0)
            .map(|h| (h.memory_used_mb as f32 / h.memory_total_mb as f32) * 100.0)
            .unwrap_or(0.0);

        DeviceView {
            id: record.device_id.clone(),
            name: record.display_name.clone(),
            student: record.student_name.clone().unwrap_or_default(),
            ip: record.last_ip.clone().unwrap_or_default(),
            port: runtime
                .and_then(|rt| rt.addr)
                .map(|a| a.port())
                .unwrap_or(self.config.discovery.port),
            os: record.os_name.clone(),
            arch: record.arch.clone(),
            profile: record.profile.clone(),
            profile_fa: persian::compat_profile_fa(
                match record.profile.as_str() {
                    "modern" => CompatProfile::Modern,
                    "reduced" => CompatProfile::Reduced,
                    "legacy" => CompatProfile::Legacy,
                    _ => CompatProfile::Unsupported,
                },
            )
            .to_string(),
            presence,
            presence_fa: persian::presence_fa(presence).to_string(),
            authorized: record.authorized && !record.blocked,
            blocked: record.blocked,
            connected,
            watching: runtime.map(|rt| rt.watching).unwrap_or(false),
            cpu_percent: health.map(|h| h.cpu_percent),
            cpu_fa: health
                .map(|h| persian::format_percent_fa(h.cpu_percent as f64))
                .unwrap_or_else(|| "—".into()),
            memory_fa: health
                .map(|h| {
                    format!(
                        "{} / {}",
                        persian::format_bytes_fa(u64::from(h.memory_used_mb) * 1024 * 1024),
                        persian::format_bytes_fa(u64::from(h.memory_total_mb) * 1024 * 1024)
                    )
                })
                .unwrap_or_else(|| "—".into()),
            memory_percent,
            memory_percent_fa: persian::format_percent_fa(memory_percent as f64),
            user: health
                .map(|h| h.logged_in_user.clone())
                .unwrap_or_else(|| "—".into()),
            last_seen_fa: if last_seen > 0 {
                persian::relative_time_fa(now - last_seen)
            } else {
                "—".into()
            },
            last_seen_unix: last_seen,
            agent_version: record.agent_version.clone().unwrap_or_default(),
            capture: runtime
                .and_then(|rt| rt.capabilities.iter().find(|c| c.contains("capture")).cloned())
                .unwrap_or_default(),
            screen: health
                .map(|h| format!("{}×{}", h.screen_width, h.screen_height))
                .unwrap_or_default(),
            thumbnail_version: runtime
                .and_then(|rt| rt.thumbnail.as_ref().map(|t| t.version))
                .unwrap_or(0),
            classroom_id: record.classroom_id,
            uptime_fa: health
                .map(|h| persian::format_duration_fa(h.uptime_secs))
                .unwrap_or_default(),
            driver_loaded: health.map(|h| h.driver_loaded).unwrap_or(false),
            last_command: runtime.and_then(|rt| rt.last_command.clone()),
            error: runtime.and_then(|rt| rt.last_error.clone()),
        }
    }

    pub fn stats(&self, devices: &[DeviceView]) -> Stats {
        Stats {
            total: devices.len(),
            online: devices
                .iter()
                .filter(|d| matches!(d.presence, Presence::Online))
                .count(),
            offline: devices
                .iter()
                .filter(|d| matches!(d.presence, Presence::Offline))
                .count(),
            pending: devices
                .iter()
                .filter(|d| matches!(d.presence, Presence::Pending))
                .count(),
            connected: devices.iter().filter(|d| d.connected).count(),
            watching: devices.iter().filter(|d| d.watching).count(),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let devices = self.device_views();
        let stats = self.stats(&devices);
        let classroom_count = self.classrooms();
        Snapshot {
            about: netsupp_core::version::AboutInfo::official(),
            devices,
            stats,
            network: NetworkView {
                interfaces: netsupp_discovery::list_interfaces()
                    .into_iter()
                    .filter_map(|i| i.primary_ipv4().map(|ip| format!("{} ({})", ip, i.name)))
                    .collect(),
                discovery_enabled: self.config.discovery.enabled
                    && self.discovery_running.load(Ordering::Relaxed),
                discovery_port: self.config.discovery.port,
                session_port: netsupp_core::config::DEFAULT_AGENT_SESSION_PORT,
                http_port: self.config.http_port,
            },
            enrollment_code: self.trust.current_code(),
            capabilities: self.capabilities.clone(),
            profile_fa: persian::compat_profile_fa(self.profile).to_string(),
            os_fa: self.os.display_fa(),
            driver_fa: if self
                .capabilities
                .iter()
                .any(|c| c == netsupp_core::Capability::KernelDriver.as_str())
            {
                netsupp_localization::messages::DRIVER_LOADED.to_string()
            } else {
                netsupp_localization::messages::DRIVER_ABSENT.to_string()
            },
            service_fa: netsupp_windows_compat::service::status().label_fa().to_string(),
            started_fa: persian::format_duration_fa(self.started_at.elapsed().as_secs()),
            classrooms: classroom_count,
            now_fa: netsupp_localization::now_fa(),
            broadcast: self.broadcast_view(),
            auto_accept: !self.config.require_approval,
        }
    }

    pub fn classrooms(&self) -> Vec<ClassroomView> {
        let devices = self.store.devices().unwrap_or_default();
        self.store
            .classrooms()
            .unwrap_or_default()
            .into_iter()
            .map(|room| ClassroomView {
                devices: devices
                    .iter()
                    .filter(|d| d.classroom_id == Some(room.id))
                    .count(),
                id: room.id,
                name: room.name,
                description: room.description,
            })
            .collect()
    }

    // -- events ----------------------------------------------------------

    pub fn broadcast_device(&self, device: DeviceId) {
        let Some(record) = self.store.device(&device.to_hex()).ok().flatten() else {
            let _ = self.events.send(DashboardEvent::Removed {
                id: device.to_hex(),
            });
            return;
        };
        let runtime = self.runtime_snapshot();
        let view = self.view(&record, runtime.get(&device), device);
        let _ = self.events.send(DashboardEvent::Device(Box::new(view)));
    }

    pub fn toast(&self, level: ToastLevel, text: &str) {
        let _ = self.events.send(DashboardEvent::Toast {
            level,
            text: text.to_string(),
        });
    }

    pub fn broadcast_snapshot(&self) {
        let _ = self
            .events
            .send(DashboardEvent::Snapshot(Box::new(self.snapshot())));
    }

    pub fn audit_recent(&self, limit: usize) -> Vec<AuditEntry> {
        self.audit.recent(limit).unwrap_or_default()
    }
}

fn describe_connect_error(err: &NetworkError) -> String {
    match err {
        NetworkError::EnrollmentRequired => {
            "دستگاه هنوز ثبت نشده است؛ کد ثبت را در کنسول فعال و در عامل وارد کنید".into()
        }
        NetworkError::BadEnrollmentCode => "کد ثبت نامعتبر است".into(),
        NetworkError::TrustMismatch => {
            "کلید دستگاه با کلید ثبت‌شده مطابقت ندارد؛ ممکن است تصویر دستگاه بازنویسی شده باشد".into()
        }
        NetworkError::VersionMismatch { peer } => {
            format!("نسخه پروتکل دستگاه ({peer}) با کنسول سازگار نیست")
        }
        NetworkError::Io(io) => format!("اتصال برقرار نشد: {io}"),
        other => other.to_string(),
    }
}

fn compat_profile_for(build: u32, major: u32, minor: u32) -> CompatProfile {
    netsupp_windows_compat::caps::classify(major, minor, build)
}

fn next_command_id() -> u32 {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

