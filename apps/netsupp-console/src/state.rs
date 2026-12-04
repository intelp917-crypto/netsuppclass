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
use netsupp_core::files::{crc32, sanitize_file_name, FILE_CHUNK_SIZE};
use netsupp_protocol::{
    AgentCommand, CommandRequest, ControlMode, ControlSession, FileAbort, FileAccept, FileChunk,
    FileComplete, FileOffer, FileResume, HealthReport, InputAck, InputBatch, InputEvent,
    InteractiveKind, InteractiveReply, InteractiveRequest, Message, PolicyViolationReport, Ticker,
};
use netsupp_security::{Identity, TrustStore};
use netsupp_storage::Store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio::sync::{broadcast, oneshot};
use std::sync::atomic::AtomicU64;
use tracing::{debug, info, warn};

use crate::trust::ConsoleTrust;


/// The agent either accepts a fresh transfer or asks to continue a prefix it
/// already holds from an interrupted one.
enum FileReply {
    Accept(FileAccept),
    Resume(FileResume),
}

impl FileReply {
    fn id(&self) -> u64 {
        match self {
            FileReply::Accept(accept) => accept.id,
            FileReply::Resume(resume) => resume.id,
        }
    }
}

enum TransferError {
    /// The file or the policy is wrong; retrying cannot help.
    Fatal(String),
    /// The connection (or the peer) went away; the offer is queued again and the
    /// next connection resumes from the agent's checkpoint.
    Interrupted(String),
}

/// Thumbnail settings for the grid (low rate, low quality) and for a device the
/// teacher has opened (higher rate, better quality). The agent never sends more
/// than the requested rate, and it caps itself at 6 fps when GDI is the backend
/// doing the capture, so a machine without Desktop Duplication cannot be asked
/// to pay for more than it can afford.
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
        width: 960,
        fps: 10,
        quality: 65,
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

/// A remote-control session as the console sees it. The 60-second idle timeout
/// lives here: a teacher who walks away must not leave a student's keyboard
/// under remote control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferState {
    Offered,
    Sending,
    Verifying,
    Completed,
    Failed,
}

impl TransferState {
    pub fn as_str(self) -> &'static str {
        match self {
            TransferState::Offered => "offered",
            TransferState::Sending => "sending",
            TransferState::Verifying => "verifying",
            TransferState::Completed => "completed",
            TransferState::Failed => "failed",
        }
    }

    pub fn label_fa(self) -> &'static str {
        match self {
            TransferState::Offered => "Waiting",
            TransferState::Sending => "Sending",
            TransferState::Verifying => "Verifying",
            TransferState::Completed => "Delivered",
            TransferState::Failed => "Failed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TransferProgress {
    pub id: u64,
    pub name: String,
    pub sent: u64,
    pub total: u64,
    pub state: TransferState,
    pub detail: String,
    /// True while the delivery waits in the offline queue. Used to tell the
    /// reconnect flusher that no bytes are in flight yet.
    pub queued: bool,
}

#[derive(Debug, Clone)]
pub struct ControlState {
    pub mode: ControlMode,
    pub started: Instant,
    pub last_input: Instant,
    pub seq: u64,
    pub last_applied_seq: u64,
    /// Events in the most recent acknowledged batch (not cumulative).
    pub applied_events: u16,
    pub rtt_ms: Option<u32>,
    pub dry_run: bool,
    /// Send instants of the last few batches, so an acknowledgement can be turned
    /// into a real round-trip time without assuming synchronised clocks.
    pub pending: HashMap<u64, Instant>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ControlView {
    pub active: bool,
    pub mode: String,
    pub mode_fa: String,
    pub seq: u64,
    pub applied: u64,
    pub rtt_ms: Option<u32>,
    pub seconds: u64,
    pub dry_run: bool,
}

/// Remote control is closed after this long without a single input event.
pub const CONTROL_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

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
    pub control: Option<ControlState>,
    pub transfer: Option<TransferProgress>,
    /// Toolchains this device reported in its last inventory (Phase 9).
    pub toolchains: Vec<String>,
    /// A bundle a student is sending back right now.
    pub collecting: Option<crate::collect::Receiver>,
    /// Foreground activity, newest first (Phase 7A). Kept in memory only: it is a
    /// live view of the class, not a log.
    pub activity: Vec<ActivityRowView>,
    /// Banned programs this device stopped (Phase 7B), newest first.
    pub violations: Vec<ViolationView>,
    /// Console clock minus the device's clock, in seconds (M1).
    pub clock_skew_secs: i64,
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
            control: None,
            transfer: None,
            toolchains: Vec::new(),
            collecting: None,
            activity: Vec::new(),
            violations: Vec::new(),
            clock_skew_secs: 0,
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
    /// Process name of the window in front on the student's machine.
    pub foreground: String,
    /// Title of that window, already flattened and capped by the agent.
    pub foreground_title: String,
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
    /// The agent reported a restore-on-reboot disk (Deep Freeze).
    pub deep_freeze: bool,
    /// Free disk space on the device's system volume, MB (M1).
    pub disk_free_mb: u32,
    /// Console clock minus the device's clock, seconds (M1).
    pub clock_skew_secs: i64,
    /// Programming toolchains reported by the agent (Phase 9): `python`,
    /// `gcc`, `javac`, … Empty until the first inventory arrives.
    pub toolchains: Vec<String>,
    /// Newest first, at most twelve spans (Phase 7A).
    pub activity: Vec<ActivityRowView>,
    /// Banned programs this device stopped, newest first (Phase 7B).
    pub violations: Vec<ViolationView>,
    pub capture: String,
    pub screen: String,
    pub thumbnail_version: i64,
    pub classroom_id: Option<i64>,
    pub uptime_fa: String,
    pub driver_loaded: bool,
    pub last_command: Option<String>,
    pub error: Option<String>,
    pub control_active: bool,
    pub control_mode: String,
    pub control_mode_fa: String,
    pub control_rtt_fa: String,
    pub control_seconds: u64,
    pub control_seq: u64,
    pub control_applied: u64,
    pub transfer_active: bool,
    pub transfer_name: String,
    pub transfer_state: String,
    pub transfer_state_fa: String,
    pub transfer_percent: f32,
    pub transfer_percent_fa: String,
    pub transfer_sent_fa: String,
    pub transfer_total_fa: String,
    pub transfer_detail: String,
}

// ---------------------------------------------------------------------------
// Classroom interaction (Phase 6A)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct AnswerView {
    pub device_id: String,
    pub name: String,
    pub choice: Option<u8>,
    pub text: String,
    pub latency_ms: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct HandView {
    pub device_id: String,
    pub name: String,
    /// Unix seconds when the hand went up.
    pub raised_at: i64,
    /// Persian relative time, filled when the snapshot is built.
    pub raised_fa: String,
    pub latency_ms: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct InteractionView {
    pub id: i64,
    pub kind: String,
    pub kind_fa: String,
    pub prompt: String,
    pub options: Vec<String>,
    pub anonymous: bool,
    /// Only exposed after the interaction closes, so the teacher never shows the
    /// answer while students are still voting.
    pub correct: Option<u8>,
    pub revision: u64,
    pub started_at: i64,
    pub closed: bool,
    pub invited: usize,
    pub sent: usize,
    pub responded: usize,
    /// One counter per option (two for "got it / not yet").
    pub counts: Vec<usize>,
    pub answers: Vec<AnswerView>,
    pub latency_avg_ms: Option<u32>,
    pub latency_p95_ms: Option<u32>,
    pub hands: Vec<HandView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TickerView {
    pub text: String,
    pub revision: u64,
}

/// Classroom session mode (Phase 6B): what the teacher is doing with the class
/// right now. The mode is a small policy bundle rather than a label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionMode {
    /// Free work; no extra policy.
    Free,
    /// Practice: students work, the teacher can hand out material.
    Practice,
    /// Exam: student screens are held by the console.
    Exam,
    /// Presentation: the teacher screen is broadcast to the class.
    Presentation,
}

impl SessionMode {
    pub const ALL: [SessionMode; 4] = [
        SessionMode::Free,
        SessionMode::Practice,
        SessionMode::Exam,
        SessionMode::Presentation,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SessionMode::Free => "free",
            SessionMode::Practice => "practice",
            SessionMode::Exam => "exam",
            SessionMode::Presentation => "presentation",
        }
    }

    pub fn label_fa(self) -> &'static str {
        match self {
            SessionMode::Free => "Free",
            SessionMode::Practice => "Practice",
            SessionMode::Exam => "Exam",
            SessionMode::Presentation => "Presentation",
        }
    }

    /// Accept the API name or the Persian label, so a hand-written request works.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        SessionMode::ALL
            .into_iter()
            .find(|mode| mode.as_str() == value || mode.label_fa() == value.trim())
    }

    /// Exam mode holds the student screens.
    pub fn locks_devices(self) -> bool {
        matches!(self, SessionMode::Exam)
    }
}

#[derive(Debug, Clone, Copy)]
struct SessionState {
    mode: SessionMode,
    duration_secs: u32,
    /// Unix seconds at which the countdown ends; `None` when no timer runs.
    ends_unix: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionView {
    pub mode: String,
    pub mode_fa: String,
    pub locks_devices: bool,
    pub duration_secs: u32,
    pub remaining_secs: u32,
    pub remaining_fa: String,
    pub timer_running: bool,
    pub ends_unix: Option<i64>,
}

#[derive(Debug, Clone)]
struct TickerState {
    text: String,
    revision: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SharedFileView {
    pub name: String,
    pub size: u64,
    pub size_fa: String,
}

/// One assignment bundle a student sent back (Phase 5 collection).
#[derive(Debug, Clone, Serialize)]
pub struct CollectedView {
    /// Device id, used to name the student in the list.
    pub device: String,
    pub name: String,
    pub size: u64,
    pub size_fa: String,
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
    pub interactive: Option<InteractionView>,
    /// The latest assignment run, open or closed (Phase 9B).
    pub assignment: Option<AssignmentView>,
    /// The class's policy list: banned programs in `deny`, allowed programs in
    /// `allow` (Phase 7B–7D).
    pub policy: Vec<String>,
    /// `off`, `deny`, `allow_preview` or `allow`.
    pub policy_mode: String,
    pub policy_mode_fa: String,
    pub ticker: TickerView,
    pub session: SessionView,
    /// True when a freshly enrolled device is admitted without a teacher click.
    pub auto_accept: bool,
    /// The latest lesson session, open or closed (M1).
    pub lesson: Option<LessonView>,
    /// «آمادگی کارگاه» for every known device (M1).
    pub readiness: Vec<ReadinessView>,
    /// `(ready, warn, error)` so the dashboard needs no second pass.
    pub readiness_counts: (usize, usize, usize),
}

/// One lesson session as the dashboard shows it (M1).
#[derive(Debug, Clone, Serialize)]
pub struct LessonView {
    pub id: i64,
    pub title: String,
    pub note: String,
    pub open: bool,
    /// The lesson day, `۱۴۰۵/۰۹/۱۴`.
    pub date_fa: String,
    pub duration_fa: String,
    pub status_fa: String,
    /// Oldest first, at most twelve.
    pub events: Vec<LessonEventView>,
    pub report_html: String,
    pub report_csv: String,
}

/// One event on the lesson timeline.
#[derive(Debug, Clone, Serialize)]
pub struct LessonEventView {
    /// «۰:۰۲» from the start.
    pub at_fa: String,
    pub kind_fa: String,
    pub detail: String,
}

/// One machine's readiness verdict.
#[derive(Debug, Clone, Serialize)]
pub struct ReadinessView {
    pub device: String,
    pub name: String,
    pub state: String,
    pub state_fa: String,
    pub reasons: Vec<String>,
}

/// One stopped program as the dashboard shows it.
#[derive(Debug, Clone, Serialize)]
pub struct ViolationView {
    pub app: String,
    pub pid: u32,
    /// «بسته شد» or «بسته نشد» when the stop was refused.
    pub result_fa: String,
    pub age_fa: String,
}

/// One foreground span as the dashboard shows it.
#[derive(Debug, Clone, Serialize)]
pub struct ActivityRowView {
    pub app: String,
    pub title: String,
    /// How long the app stayed in front, Persian and readable.
    pub seconds_fa: String,
    /// How long ago it came to the front («۳ دقیقه پیش»).
    pub age_fa: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClassroomView {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub devices: usize,
}

/// One assignment run as the dashboard shows it: the timer, and who finished
/// first. Places come from the store's ranking, so the card and the audit log
/// never disagree about a place.
#[derive(Debug, Clone, Serialize)]
pub struct AssignmentView {
    pub id: i64,
    pub title: String,
    pub language: String,
    pub open: bool,
    pub duration_fa: String,
    /// `mm:ss` counting down, or «پایان یافته» when the run is done.
    pub remaining_fa: String,
    pub remaining_secs: u64,
    /// Share of the timer already used, for the card's bar.
    pub progress_percent: u32,
    pub submitted: usize,
    pub ranking: Vec<AssignmentPlaceView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssignmentPlaceView {
    pub device: String,
    pub name: String,
    pub rank: u32,
    /// Time between the start and the hand-in, Persian and readable.
    pub finished_fa: String,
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
    control_generation: AtomicU64,
    pub share_dir: std::path::PathBuf,
    /// Where collected assignment bundles land: `received/<device>/`.
    pub received_dir: std::path::PathBuf,
    file_waiters: Mutex<HashMap<u64, oneshot::Sender<FileReply>>>,
    file_seq: AtomicU64,
    /// Serialises queued-delivery kicks. The receiver is taken once by `main`,
    /// which owns the `Arc<Inner>` needed to start a transfer.
    deliver_tx: tokio::sync::mpsc::UnboundedSender<DeviceId>,
    deliver_rx: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<DeviceId>>>,
    ticker: Mutex<TickerState>,
    hands: Mutex<Vec<HandView>>,
    interaction_revision: AtomicU64,
    session: Mutex<SessionState>,
    command_seq: AtomicU64,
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
        let share_dir = config.data_dir.join("share");
        let _ = std::fs::create_dir_all(&share_dir);
        let received_dir = config.data_dir.join("received");
        let _ = std::fs::create_dir_all(&received_dir);
        let (deliver_tx, deliver_rx) = tokio::sync::mpsc::unbounded_channel();
        let ticker_text = store.setting("ticker_text").ok().flatten().unwrap_or_default();
        let ticker_revision = store
            .setting("ticker_revision")
            .ok()
            .flatten()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let session_mode = store
            .setting("session_mode")
            .ok()
            .flatten()
            .and_then(|value| SessionMode::parse(&value))
            .unwrap_or(SessionMode::Free);
        let session_duration = store
            .setting("session_duration")
            .ok()
            .flatten()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0);
        // A countdown that ran out while the console was closed must not reappear.
        let session_ends = store
            .setting("session_ends_unix")
            .ok()
            .flatten()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|end| *end > netsupp_core::jalali::unix_seconds_now());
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
            control_generation: AtomicU64::new(1),
            share_dir,
            received_dir,
            file_waiters: Mutex::new(HashMap::new()),
            file_seq: AtomicU64::new(1),
            deliver_tx,
            deliver_rx: Mutex::new(Some(deliver_rx)),
            ticker: Mutex::new(TickerState {
                text: ticker_text,
                revision: ticker_revision,
            }),
            hands: Mutex::new(Vec::new()),
            interaction_revision: AtomicU64::new(ticker_revision),
            session: Mutex::new(SessionState {
                mode: session_mode,
                duration_secs: session_duration,
                ends_unix: session_ends,
            }),
            command_seq: AtomicU64::new(1),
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
                        collecting: None,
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
                        control: rt.control.clone(),
                        transfer: rt.transfer.clone(),
                        toolchains: rt.toolchains.clone(),
                        activity: rt.activity.clone(),
                        violations: rt.violations.clone(),
                        clock_skew_secs: rt.clock_skew_secs,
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
                    warn!(%err, "could not save the device");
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
                debug!(device = %device.short_hex(), "listener stopped");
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
                                "Teacher",
                                AuditAction::DeviceAutoAuthorized,
                                Some(&device.to_hex()),
                                "به‌طور خودکار پس از اثبات کد کلاس پذیرفته شد",
                            );
                            info!(device = %device.short_hex(), "device auto-accepted");
                            self.toast(
                                ToastLevel::Success,
                                "دستگاه تازه‌ای بدون تأیید دستی به کلاس پیوست",
                            );
                        }
                    }
                    let console = established.peer.display_name.clone();
                    let enrolled_now = established.enrolled_now;
                    info!(device = %device.short_hex(), %addr, "connected");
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
                    self.note_lesson_event("device_joined", Some(&device), "");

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
                                "دستگاه {} عضو شد؛ در انتظار تأیید",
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
                        // A device that arrives after the teacher saved the banned
                        // list gets it without a second press of «اعمال».
                        if !self.process_policy().is_empty() {
                            let request = CommandRequest {
                                id: next_command_id(),
                                command: self.policy_command(),
                            };
                            let _ = sender.send(Message::Command(request)).await;
                        }
                        let watch = self
                            .with_runtime(&device, |rt| rt.watch)
                            .unwrap_or_default();
                        self.request_watch(&device, watch).await;
                        // Deliver anything the teacher queued while this device was
                        // offline, oldest first.
                        self.deliver_next(device);
                        // Re-send the class ticker and any interaction this device
                        // has not answered yet.
                        self.deliver_pending_interactive(&device).await;
                    }

                    self.session_loop(&device, &mut session).await;

                    if let Some(control) = self
                        .with_runtime(&device, |rt| rt.control.take())
                        .flatten()
                    {
                        let _ = self.audit.append(
                            "Console",
                            AuditAction::ControlStopped,
                            Some(&device.to_hex()),
                            &format!(
                                "{} — پس از {} ثانیه قطع شد",
                                control.mode.label_fa(),
                                control.started.elapsed().as_secs()
                            ),
                        );
                    }
                    let pending_transfer = self
                        .with_runtime(&device, |rt| {
                            rt.transfer.as_ref().map(|transfer| {
                                (transfer.id, transfer.state, transfer.queued)
                            })
                        })
                        .flatten();
                    if let Some((id, state, queued)) = pending_transfer {
                        // A queued delivery is not in flight; it must survive a
                        // disconnect and be retried on the next connection.
                        if !queued
                            && !matches!(state, TransferState::Completed | TransferState::Failed)
                        {
                            self.pause_transfer(device, id, "device disconnected during the transfer");
                        }
                    }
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
                            "Console",
                            AuditAction::AuthFailure,
                            Some(&device.to_hex()),
                            &message,
                        );
                        self.broadcast_device(device);
                        self.toast(ToastLevel::Error, &message);
                        return;
                    }
                    debug!(device = %device.short_hex(), %message, "connection attempt failed");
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
                Message::Activity(report) => {
                    let now = netsupp_core::jalali::unix_seconds_now();
                    // Newest first, twelve rows: the detail panel is a window into
                    // the last few minutes, not a report.
                    let rows: Vec<ActivityRowView> = report
                        .entries
                        .into_iter()
                        .rev()
                        .take(12)
                        .map(|entry| ActivityRowView {
                            app: entry.app,
                            title: entry.title,
                            seconds_fa: netsupp_core::persian::format_duration_fa(u64::from(
                                entry.seconds,
                            )),
                            age_fa: netsupp_core::persian::relative_time_fa(
                                (now - entry.switch_ms / 1000).max(0),
                            ),
                        })
                        .collect();
                    self.with_runtime(device, |rt| {
                        rt.activity = rows;
                        rt.last_contact_unix = now;
                    });
                    self.broadcast_device(*device);
                }
                Message::Health(health) => {
                    let now = netsupp_core::jalali::unix_seconds_now();
                    let clock_skew_secs = health.ts_unix - now;
                    self.with_runtime(device, |rt| {
                        rt.clock_skew_secs = clock_skew_secs;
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
                Message::InputAck(ack) => {
                    self.note_input_ack(device, ack);
                }
                Message::FileAccept(accept) => {
                    self.note_file_reply(FileReply::Accept(accept));
                }
                Message::FileResume(resume) => {
                    self.note_file_reply(FileReply::Resume(resume));
                }
                Message::FileOffer(offer) => {
                    // An offer from a student is a collected assignment
                    // bundle: the console accepts it implicitly and checks the
                    // whole archive before it appears under its final name.
                    let dir = self.collect_dir(device);
                    match crate::collect::Receiver::open(&dir, &offer).await {
                        Ok(receiver) => {
                            let _ = self.audit.append(
                                "Student",
                                AuditAction::FileTransferStarted,
                                Some(&device.to_hex()),
                                &format!("{} — جمع‌آوری تکلیف", offer.name),
                            );
                            self.with_runtime(device, |rt| rt.collecting = Some(receiver));
                            self.broadcast_device(*device);
                        }
                        Err(reason) => {
                            let _ = self.audit.append(
                                "Student",
                                AuditAction::FileTransferFailed,
                                Some(&device.to_hex()),
                                &format!("{} — {reason}", offer.name),
                            );
                            self.toast(ToastLevel::Error, &reason);
                        }
                    }
                }
                Message::FileChunk(chunk) => {
                    let receiver = self
                        .with_runtime(device, |rt| rt.collecting.take())
                        .flatten();
                    let Some(mut receiver) = receiver else {
                        continue;
                    };
                    match receiver.write_chunk(&chunk).await {
                        Ok(()) => {
                            self.with_runtime(device, |rt| rt.collecting = Some(receiver));
                        }
                        Err(reason) => {
                            let name = receiver.name.clone();
                            receiver.abort().await;
                            let _ = self.audit.append(
                                "Student",
                                AuditAction::FileTransferFailed,
                                Some(&device.to_hex()),
                                &format!("{name} — {reason}"),
                            );
                            self.toast(ToastLevel::Error, &reason);
                            self.broadcast_device(*device);
                        }
                    }
                }
                Message::FileComplete(complete) => {
                    let collecting = self
                        .with_runtime(device, |rt| rt.collecting.take())
                        .flatten();
                    let Some(receiver) = collecting else {
                        self.note_file_complete(device, complete);
                        continue;
                    };
                    let name = receiver.name.clone();
                    match receiver.finish(&complete.sha256).await {
                        Ok(path) => {
                            let _ = self.audit.append(
                                "Student",
                                AuditAction::FileTransferCompleted,
                                Some(&device.to_hex()),
                                &format!("{name} → {}", path.display()),
                            );
                            self.toast(
                                ToastLevel::Success,
                                &format!(
                                    "بستهٔ تکالیف {name} از {} دریافت شد",
                                    device.short_hex()
                                ),
                            );
                        }
                        Err(reason) => {
                            let _ = self.audit.append(
                                "Student",
                                AuditAction::FileTransferFailed,
                                Some(&device.to_hex()),
                                &format!("{name} — {reason}"),
                            );
                            self.toast(ToastLevel::Error, &reason);
                        }
                    }
                    self.broadcast_device(*device);
                }
                Message::FileAbort(abort) => {
                    let collecting = self
                        .with_runtime(device, |rt| rt.collecting.take())
                        .flatten();
                    let Some(receiver) = collecting else {
                        self.note_file_abort(device, abort);
                        continue;
                    };
                    let name = receiver.name.clone();
                    receiver.abort().await;
                    let _ = self.audit.append(
                        "Student",
                        AuditAction::FileTransferFailed,
                        Some(&device.to_hex()),
                        &format!("{name} — {}", abort.reason),
                    );
                    self.toast(ToastLevel::Error, &abort.reason);
                    self.broadcast_device(*device);
                }
                Message::InteractiveReply(reply) => {
                    self.note_interactive_reply(device, reply);
                }
                Message::AssignmentSubmit { run, ts_ms } => {
                    self.note_assignment_submit(*device, run, ts_ms);
                }
                Message::PolicyViolation(report) => {
                    self.note_policy_violation(*device, report);
                }
                Message::CommandResult(result) => {
                    let detail = result.detail.clone();
                    let ok = result.ok;
                    self.with_runtime(device, |rt| {
                        rt.last_command = Some(detail.clone());
                    });
                    let _ = self.audit.append(
                        "Console",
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
                Message::Inventory(inventory) => {
                    // The toolchain list is the part of the inventory the
                    // classroom keeps: it says which assignment this computer
                    // can actually build and run (Phase 9).
                    self.with_runtime(device, |rt| {
                        rt.last_contact_unix = netsupp_core::jalali::unix_seconds_now();
                        rt.toolchains = inventory.toolchains.clone();
                    });
                    self.broadcast_device(*device);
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
                    "Console",
                    AuditAction::ScreenWatchStarted,
                    Some(&device.to_hex()),
                    &format!("عرض {}، {} فریم بر ثانیه", settings.width, settings.fps),
                );
            }
        }
        self.broadcast_device(*device);
    }

    // -- classroom interaction (Phase 6A) --------------------------------

    pub fn ticker_view(&self) -> TickerView {
        let ticker = self.ticker.lock().expect("ticker lock");
        TickerView {
            text: ticker.text.clone(),
            revision: ticker.revision,
        }
    }

    /// The class's banned-program list, as stored for this classroom.
    pub fn process_policy(&self) -> Vec<String> {
        self.store
            .setting(POLICY_KEY)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
            .unwrap_or_default()
    }

    /// The mode the class policy is in. A classroom set up before the modes
    /// existed has a banned list and nothing else, and that list is a deny policy.
    pub fn policy_mode(&self) -> String {
        let stored = self
            .store
            .setting(POLICY_MODE_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        match stored.as_str() {
            "off" | "deny" | "allow_preview" | "allow" => stored,
            _ => {
                if self.process_policy().is_empty() {
                    "off".to_string()
                } else {
                    "deny".to_string()
                }
            }
        }
    }

    pub fn policy_mode_fa(&self) -> String {
        match self.policy_mode().as_str() {
            "deny" => "ممنوع‌ها بسته می‌شوند",
            "allow_preview" => "فقط گزارش",
            "allow" => "فقط برنامه‌های مجاز",
            _ => "خاموش",
        }
        .to_string()
    }

    /// Sign the class's policy with the console key. An agent pins that key when
    /// it enrolls, so only this console can change what a student's machine
    /// enforces. The mode is inside the signature: an agent cannot be pushed from
    /// `deny` to `allow` by replaying an old list.
    pub fn policy_command(&self) -> AgentCommand {
        let names = self.process_policy();
        let mode = self.policy_mode();
        let issued_ms = now_ms() as i64;
        let signature = self
            .identity
            .sign(&netsupp_protocol::policy_payload_v2(&mode, issued_ms, &names))
            .to_vec();
        AgentCommand::SetProcessPolicyV2 {
            mode,
            names,
            issued_ms,
            signature,
        }
    }

    /// Keep only usable names: lower-case stems, no paths, at most 32.
    pub fn set_process_policy(&self, mode: &str, names: &[String]) -> Result<Vec<String>, String> {
        let mode = match mode.trim() {
            "" => "deny".to_string(),
            "off" | "deny" | "allow_preview" | "allow" => mode.trim().to_string(),
            _ => return Err("حالت سیاست شناخته نشد".to_string()),
        };
        let mut kept: Vec<String> = Vec::new();
        for raw in names {
            let lowered = raw.trim().to_ascii_lowercase();
            if lowered.is_empty() || lowered.len() > 40 || lowered.contains(['/', '\\', ':']) {
                continue;
            }
            // The agent matches a stem, so the saved list says `telegram` even when
            // the teacher typed `Telegram.EXE`.
            let lowered = lowered.strip_suffix(".exe").unwrap_or(&lowered).to_string();
            if kept.contains(&lowered) {
                continue;
            }
            if kept.len() >= 32 {
                break;
            }
            kept.push(lowered);
        }
        if matches!(mode.as_str(), "allow" | "allow_preview") && kept.is_empty() {
            // An empty allow-list stops every non-system program on the class;
            // refusing it here is the only place the teacher can be stopped cheaply.
            return Err("فهرست برنامه‌های مجاز نمی‌تواند خالی باشد".to_string());
        }
        let encoded = serde_json::to_string(&kept).map_err(|err| err.to_string())?;
        self.store
            .set_setting(POLICY_KEY, &encoded)
            .map_err(|err| err.to_string())?;
        self.store
            .set_setting(POLICY_MODE_KEY, &mode)
            .map_err(|err| err.to_string())?;
        let _ = self.audit.append(
            "Teacher",
            AuditAction::PolicyUpdated,
            None,
            &format!("{mode}: {} programs", kept.len()),
        );
        self.note_lesson_event(
            "policy_applied",
            None,
            &format!("{mode} — {} برنامه", kept.len()),
        );
        self.broadcast_snapshot();
        Ok(kept)
    }

    fn note_policy_violation(&self, device: DeviceId, report: PolicyViolationReport) {
        let now = netsupp_core::jalali::unix_seconds_now();
        let mut views: Vec<ViolationView> = report
            .entries
            .into_iter()
            .map(|entry| ViolationView {
                result_fa: if entry.preview {
                    "فقط گزارش".to_string()
                } else if entry.terminated {
                    "بسته شد".to_string()
                } else {
                    "بسته نشد".to_string()
                },
                age_fa: netsupp_core::persian::relative_time_fa(
                    (now - entry.ts_ms / 1000).max(0),
                ),
                app: entry.app,
                pid: entry.pid,
            })
            .collect();
        let summary = views
            .iter()
            .map(|view| view.app.clone())
            .collect::<Vec<_>>()
            .join("، ");
        self.with_runtime(&device, |rt| {
            views.extend(rt.violations.iter().cloned());
            views.truncate(8);
            rt.violations = views;
            rt.last_contact_unix = now;
        });
        let _ = self.audit.append(
            "Console",
            AuditAction::PolicyViolation,
            Some(&device.to_hex()),
            &summary,
        );
        self.note_lesson_event("policy_violation", Some(&device), &summary);
        self.toast(
            ToastLevel::Warning,
            &format!("{}: سیاست کلاس — {summary}", device.short_hex()),
        );
        self.broadcast_device(device);
    }

    /// Start a lesson session. Only one lesson can be open at a time.
    pub fn start_lesson(&self, title: &str, note: &str) -> Result<i64, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("عنوان درس را بنویسید".into());
        }
        if title.chars().count() > 120 {
            return Err("عنوان درس از ۱۲۰ نویسه بیشتر است".into());
        }
        if self
            .store
            .lesson_active()
            .map_err(|err| err.to_string())?
            .is_some()
        {
            return Err("یک درس باز است؛ اول آن را ببندید".into());
        }
        let note = note.trim();
        let started = now_ms() as i64;
        let id = self
            .store
            .lesson_start(title, note, started)
            .map_err(|err| err.to_string())?;
        let _ = self.audit.append(
            "Teacher",
            AuditAction::LessonStarted,
            None,
            title,
        );
        let _ = self.store.lesson_event(id, "lesson_started", None, started, title);
        self.broadcast_snapshot();
        Ok(id)
    }

    /// Close the open lesson; an error when none is open.
    pub fn close_lesson(&self) -> Result<(), String> {
        let lesson = self
            .store
            .lesson_active()
            .map_err(|err| err.to_string())?
            .ok_or("هیچ درسی باز نیست")?;
        let ended = now_ms() as i64;
        self.store
            .lesson_close(lesson.id, ended)
            .map_err(|err| err.to_string())?;
        let _ = self.audit.append(
            "Teacher",
            AuditAction::LessonClosed,
            None,
            &lesson.title,
        );
        let _ = self.store.lesson_event(lesson.id, "lesson_closed", None, ended, &lesson.title);
        self.broadcast_snapshot();
        Ok(())
    }

    /// Add one event to the open lesson; silently nothing when none is open.
    pub fn note_lesson_event(&self, kind: &str, device: Option<&DeviceId>, detail: &str) {
        let Ok(Some(lesson)) = self.store.lesson_active() else {
            return;
        };
        let device = device.map(|device| device.to_hex());
        let _ = self.store.lesson_event(
            lesson.id,
            kind,
            device.as_deref(),
            now_ms() as i64,
            detail,
        );
    }

    pub fn lesson_view(&self) -> Option<LessonView> {
        let lesson = self.store.lesson_latest().ok().flatten()?;
        let started = lesson.started_ms;
        let end = lesson.ended_ms.unwrap_or_else(|| now_ms() as i64);
        let open = lesson.ended_ms.is_none();
        let mut events: Vec<LessonEventView> = self
            .store
            .lesson_events(lesson.id)
            .unwrap_or_default()
            .into_iter()
            .map(|row| {
                let device = row
                    .device_id
                    .as_deref()
                    .map(|id| id.chars().take(8).collect::<String>());
                let detail = match device {
                    Some(device) if !row.detail.is_empty() => format!("{device} — {}", row.detail),
                    Some(device) => device,
                    None => row.detail.clone(),
                };
                LessonEventView {
                    at_fa: crate::lesson::offset_fa(row.ts_ms - started),
                    kind_fa: crate::lesson::event_fa(&row.kind),
                    detail,
                }
            })
            .collect();
        events = events.into_iter().rev().take(12).collect::<Vec<_>>();
        events.reverse();
        Some(LessonView {
            id: lesson.id,
            title: lesson.title.clone(),
            note: lesson.note.clone(),
            open,
            date_fa: crate::lesson::date_fa(started),
            duration_fa: netsupp_core::persian::format_duration_fa(
                ((end - started).max(0) / 1000) as u64,
            ),
            status_fa: if open { "در جریان" } else { "پایان یافته" }.to_string(),
            events,
            report_html: "/api/lesson/report.html".into(),
            report_csv: "/api/lesson/report.csv".into(),
        })
    }

    /// One verdict per known device, with the reason in plain Persian.
    pub fn readiness_views(&self) -> Vec<ReadinessView> {
        let expected = netsupp_core::version::AboutInfo::official();
        let now = netsupp_core::jalali::unix_seconds_now();
        self.device_views()
            .into_iter()
            .map(|device| {
                let silence = if device.last_seen_unix > 0 {
                    Some(now - device.last_seen_unix)
                } else {
                    None
                };
                let input = crate::readiness::Input {
                    connected: device.connected,
                    authorized: device.authorized,
                    agent_version: &device.agent_version,
                    clock_skew_secs: device.clock_skew_secs,
                    toolchains: device.toolchains.len(),
                    disk_free_mb: device.disk_free_mb,
                    silence_secs: silence,
                };
                let (level, reasons) = input.evaluate(&expected.version);
                ReadinessView {
                    device: device.id.clone(),
                    name: device.name.clone(),
                    state: level.as_str().to_string(),
                    state_fa: level.fa().to_string(),
                    reasons,
                }
            })
            .collect()
    }

    /// The printable report of the latest lesson, if one exists.
    pub fn lesson_report(&self) -> Option<crate::lesson::ReportData> {
        let lesson = self.store.lesson_latest().ok().flatten()?;
        let started = lesson.started_ms;
        let end = lesson.ended_ms.unwrap_or_else(|| now_ms() as i64);
        let devices = self.device_views();
        let readiness = self.readiness_views();
        let mut ready = 0;
        let mut warn = 0;
        let mut error = 0;
        for row in &readiness {
            match row.state.as_str() {
                "ready" => ready += 1,
                "warn" => warn += 1,
                _ => error += 1,
            }
        }
        let names: HashMap<String, String> = devices
            .iter()
            .map(|device| (device.id.clone(), device.name.clone()))
            .collect();

        let ranking = self
            .store
            .assignment_latest()
            .ok()
            .flatten()
            .map(|run| {
                self.store
                    .assignment_ranking(run.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|row| {
                        format!(
                            "{}. {} — {}",
                            row.rank,
                            names
                                .get(&row.device_id)
                                .cloned()
                                .unwrap_or_else(|| row.device_id.chars().take(8).collect()),
                            netsupp_core::persian::format_duration_fa(
                                ((row.submitted_ms - run.started_ms).max(0) / 1000) as u64,
                            )
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let violations = devices
            .iter()
            .flat_map(|device| {
                device.violations.iter().map(move |violation| {
                    format!("{} — {} — {}", device.name, violation.app, violation.result_fa)
                })
            })
            .collect::<Vec<_>>();

        let events = self
            .store
            .lesson_events(lesson.id)
            .unwrap_or_default()
            .into_iter()
            .map(|row| {
                let device = row
                    .device_id
                    .as_ref()
                    .and_then(|id| names.get(id).cloned());
                let detail = match device {
                    Some(device) if !row.detail.is_empty() => {
                        format!("{device} — {}", row.detail)
                    }
                    Some(device) => device,
                    None => row.detail.clone(),
                };
                (
                    crate::lesson::offset_fa(row.ts_ms - started),
                    crate::lesson::event_fa(&row.kind),
                    detail,
                )
            })
            .collect();

        let assignment = self.assignment_view().map(|view| {
            format!(
                "{} — {}",
                view.title,
                if view.open {
                    view.remaining_fa.clone()
                } else {
                    "پایان یافته".to_string()
                }
            )
        });

        Some(crate::lesson::ReportData {
            title: lesson.title.clone(),
            note: lesson.note.clone(),
            date: crate::lesson::date_fa(started),
            started: crate::lesson::offset_fa(0),
            duration: netsupp_core::persian::format_duration_fa(
                ((end - started).max(0) / 1000) as u64,
            ),
            open: lesson.ended_ms.is_none(),
            devices: devices
                .iter()
                .map(|device| {
                    let row = readiness.iter().find(|row| row.device == device.id);
                    crate::lesson::DeviceReport {
                        name: device.name.clone(),
                        student: device.student.clone(),
                        state: row
                            .map(|row| row.state_fa.clone())
                            .unwrap_or_else(|| "—".into()),
                        reasons: row.map(|row| row.reasons.clone()).unwrap_or_default(),
                        toolchains: if device.toolchains.is_empty() {
                            "—".into()
                        } else {
                            device.toolchains.join("، ")
                        },
                        top: device
                            .activity
                            .iter()
                            .take(3)
                            .map(|span| format!("{} — {}", span.app, span.seconds_fa))
                            .collect(),
                    }
                })
                .collect(),
            ranking,
            violations,
            events,
            assignment,
            readiness: (ready, warn, error),
            expected_version: netsupp_core::version::AboutInfo::official().version,
        })
    }

    pub fn assignment_view(&self) -> Option<AssignmentView> {
        let run = self.store.assignment_latest().ok().flatten()?;
        let now = now_ms() as i64;
        let elapsed_ms = (now - run.started_ms).max(0) as u64;
        let duration_ms = u64::from(run.duration_secs) * 1000;
        let open = run.closed_ms.is_none() && elapsed_ms < duration_ms;
        let remaining_secs = if open {
            (duration_ms - elapsed_ms) / 1000
        } else {
            0
        };
        let names: HashMap<String, String> = self
            .store
            .devices()
            .unwrap_or_default()
            .into_iter()
            .map(|device| {
                let name = device
                    .student_name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(device.display_name);
                (device.device_id, name)
            })
            .collect();
        let ranking = self
            .store
            .assignment_ranking(run.id)
            .unwrap_or_default()
            .into_iter()
            .map(|row| AssignmentPlaceView {
                name: names
                    .get(&row.device_id)
                    .cloned()
                    .unwrap_or_else(|| row.device_id.chars().take(8).collect()),
                finished_fa: netsupp_core::persian::format_duration_fa(
                    ((row.submitted_ms - run.started_ms).max(0) / 1000) as u64,
                ),
                device: row.device_id,
                rank: row.rank,
            })
            .collect::<Vec<_>>();
        Some(AssignmentView {
            id: run.id,
            title: run.title,
            language: run.language,
            open,
            duration_fa: netsupp_core::persian::format_duration_fa(u64::from(run.duration_secs)),
            remaining_fa: if open {
                netsupp_core::persian::to_persian_digits(&format_mmss(remaining_secs))
            } else {
                "پایان یافته".to_string()
            },
            remaining_secs,
            progress_percent: if duration_ms == 0 {
                100
            } else {
                ((elapsed_ms * 100) / duration_ms).min(100) as u32
            },
            submitted: ranking.len(),
            ranking,
        })
    }

    /// Open a run. One open run at a time: an expired run is left alone and a
    /// live one has to be closed first, so two timers never share the ranking.
    pub fn start_assignment(
        &self,
        title: &str,
        language: &str,
        seconds: u32,
    ) -> Result<i64, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("عنوان تکلیف را بنویسید".into());
        }
        if title.chars().count() > 120 {
            return Err("عنوان تکلیف از ۱۲۰ نویسه بیشتر است".into());
        }
        if !(30..=7200).contains(&seconds) {
            return Err("مدت تکلیف باید بین ۳۰ ثانیه و ۲ ساعت باشد".into());
        }
        if let Ok(Some(run)) = self.store.assignment_latest() {
            let elapsed = (now_ms() as i64 - run.started_ms).max(0) as u64;
            if run.closed_ms.is_none() && elapsed < u64::from(run.duration_secs) * 1000 {
                return Err("یک تکلیف باز است؛ اول آن را ببندید".into());
            }
        }
        let run = self
            .store
            .assignment_start(title, language, seconds, now_ms() as i64)
            .map_err(|err| err.to_string())?;
        let _ = self.audit.append(
            "Teacher",
            AuditAction::AssignmentStarted,
            None,
            &format!("{title} — {seconds}s ({language}), run {run}"),
        );
        self.note_lesson_event("assignment_started", None, title);
        self.broadcast_snapshot();
        Ok(run)
    }

    /// Close the open run; `None` when nothing was open. Returns the run id so
    /// the API can tell the students.
    pub fn close_assignment(&self) -> Option<i64> {
        let run = self.store.assignment_latest().ok().flatten()?;
        if run.closed_ms.is_some() {
            return None;
        }
        if self
            .store
            .assignment_close(run.id, now_ms() as i64)
            .is_err()
        {
            return None;
        }
        let _ = self.audit.append(
            "Teacher",
            AuditAction::AssignmentClosed,
            None,
            &format!("run {}", run.id),
        );
        self.note_lesson_event("assignment_closed", None, &format!("run {}", run.id));
        self.broadcast_snapshot();
        Some(run.id)
    }

    /// A student pressed «تکلیف را تمام کردم».
    ///
    /// The timestamp is the student's own clock, so a hand-in far from the
    /// console's clock is refused instead of silently taking a good place: the two
    /// machines need one time source before the ranking means anything.
    pub fn note_assignment_submit(&self, device: DeviceId, run: u64, ts_ms: u64) {
        let Some(latest) = self.store.assignment_latest().ok().flatten() else {
            self.refuse_hand_in(device, "هیچ تکلیفی باز نیست");
            return;
        };
        if latest.id as u64 != run {
            self.refuse_hand_in(device, "این تحویل مربوط به تکلیف باز نیست");
            return;
        }
        let skew = ts_ms as i64 - now_ms() as i64;
        if skew.abs() > 5 * 60 * 1000 {
            self.refuse_hand_in(
                device,
                &format!(
                    "ساعت رایانه با کنسول {} اختلاف دارد",
                    netsupp_core::persian::format_duration_fa((skew.unsigned_abs() / 1000).max(1))
                ),
            );
            return;
        }
        match self.store.assignment_submit(run as i64, &device.to_hex(), ts_ms as i64) {
            Ok(rank) => {
                let _ = self.audit.append(
                    "Student",
                    AuditAction::AssignmentSubmitted,
                    Some(&device.to_hex()),
                    &format!("run {run} — place {rank}"),
                );
                self.toast(
                    ToastLevel::Success,
                    &format!("{}: رتبهٔ {} ثبت شد", device.short_hex(), rank),
                );
                self.note_lesson_event(
                    "assignment_submitted",
                    Some(&device),
                    &format!("رتبهٔ {rank}"),
                );
                self.broadcast_snapshot();
            }
            Err(reason) => self.refuse_hand_in(device, &reason),
        }
    }

    fn refuse_hand_in(&self, device: DeviceId, reason: &str) {
        let _ = self.audit.append(
            "Console",
            AuditAction::AssignmentRefused,
            Some(&device.to_hex()),
            reason,
        );
        self.toast(
            ToastLevel::Error,
            &format!("تحویل {} رد شد: {reason}", device.short_hex()),
        );
    }

    pub fn interaction_view(&self) -> Option<InteractionView> {
        let record = self.store.latest_interaction().ok().flatten()?;
        let kind = interaction_kind(&record.kind);
        let responses = self
            .store
            .interaction_responses(record.id)
            .unwrap_or_default();
        let devices: HashMap<String, String> = self
            .store
            .devices()
            .unwrap_or_default()
            .into_iter()
            .map(|device| {
                let name = device
                    .student_name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(device.display_name);
                (device.device_id, name)
            })
            .collect();
        let option_count = match kind {
            InteractiveKind::Poll | InteractiveKind::Quiz => record.options.len(),
            InteractiveKind::Understood => 2,
            InteractiveKind::Hand => 0,
        };
        let mut counts = vec![0usize; option_count];
        for response in &responses {
            if let Some(choice) = response.choice {
                if let Some(slot) = counts.get_mut(usize::from(choice)) {
                    *slot += 1;
                }
            }
        }
        let answers = responses
            .iter()
            .map(|response| AnswerView {
                device_id: if record.anonymous {
                    String::new()
                } else {
                    response.device_id.clone()
                },
                name: if record.anonymous {
                    "Unknown".to_string()
                } else {
                    devices
                        .get(&response.device_id)
                        .cloned()
                        .unwrap_or_else(|| response.device_id[..response.device_id.len().min(8)].to_string())
                },
                choice: response.choice,
                text: response.text.clone(),
                latency_ms: response.latency_ms,
            })
            .collect::<Vec<_>>();
        let mut latencies: Vec<u32> = responses.iter().map(|r| r.latency_ms).collect();
        latencies.sort_unstable();
        let latency_avg_ms = if latencies.is_empty() {
            None
        } else {
            Some((latencies.iter().map(|v| u64::from(*v)).sum::<u64>() / latencies.len() as u64) as u32)
        };
        let latency_p95_ms = if latencies.is_empty() {
            None
        } else {
            let index = ((latencies.len() as f64 * 0.95).ceil() as usize)
                .saturating_sub(1)
                .min(latencies.len() - 1);
            Some(latencies[index])
        };
        let now = netsupp_core::jalali::unix_seconds_now();
        let hands = self
            .hands
            .lock()
            .expect("hands lock")
            .iter()
            .map(|hand| HandView {
                raised_fa: persian::relative_time_fa(now - hand.raised_at),
                ..hand.clone()
            })
            .collect();
        Some(InteractionView {
            id: record.id,
            kind: kind.as_str().to_string(),
            kind_fa: kind.label_fa().to_string(),
            prompt: record.prompt,
            options: record.options,
            anonymous: record.anonymous,
            correct: if record.closed_at.is_some() {
                record.correct
            } else {
                None
            },
            revision: record.revision,
            started_at: record.started_at,
            closed: record.closed_at.is_some(),
            invited: record.invited,
            sent: record.sent,
            responded: responses.len(),
            counts,
            answers,
            latency_avg_ms,
            latency_p95_ms,
            hands,
        })
    }

    /// Send an interaction to every authorised device. Offline devices keep the
    /// row in `interaction_targets` and receive it on their next connection.
    pub async fn start_interaction(
        &self,
        kind: InteractiveKind,
        prompt: &str,
        options: Vec<String>,
        anonymous: bool,
        correct: Option<u8>,
    ) -> Result<i64, String> {
        let prompt = prompt.trim().to_string();
        if prompt.chars().count() > 300 {
            return Err("The question is longer than 300 characters".into());
        }
        let options: Vec<String> = options
            .into_iter()
            .map(|option| option.trim().to_string())
            .filter(|option| !option.is_empty())
            .collect();
        if matches!(kind, InteractiveKind::Poll | InteractiveKind::Quiz) && options.len() < 2 {
            return Err("At least two options are required".into());
        }
        if options.len() > 4 {
            return Err("At most four options are allowed".into());
        }
        if let Some(index) = correct {
            if usize::from(index) >= options.len() {
                return Err("The correct option is not valid".into());
            }
        }
        let targets: Vec<String> = self
            .store
            .devices()
            .unwrap_or_default()
            .into_iter()
            .filter(|device| device.authorized && !device.blocked)
            .map(|device| device.device_id)
            .collect();
        if targets.is_empty() {
            return Err("No devices are available for this request".into());
        }
        let revision = self.interaction_revision.fetch_add(1, Ordering::Relaxed) + 1;
        let sent_ms = now_ms();
        let id = self
            .store
            .start_interaction(
                kind.as_str(),
                &prompt,
                &options,
                anonymous,
                correct,
                revision,
                sent_ms,
                &targets,
            )
            .map_err(|err| err.to_string())?;
        let request = InteractiveRequest {
            id: id as u64,
            kind,
            prompt: prompt.clone(),
            options,
            anonymous,
            sent_ms,
            revision,
            closed: false,
        };
        for target in &targets {
            let Ok(device) = DeviceId::from_hex(target) else {
                continue;
            };
            let Some(sender) = self.sender(&device) else {
                continue;
            };
            if sender
                .send(Message::Interactive(request.clone()))
                .await
                .is_ok()
            {
                let _ = self.store.mark_interaction_sent(id, target);
            }
        }
        let _ = self.audit.append(
            "Teacher",
            AuditAction::InteractiveRequested,
            None,
            &format!("{} — {prompt}", kind.label_fa()),
        );
        self.broadcast_snapshot();
        Ok(id)
    }

    pub async fn close_interaction(&self) -> Result<Option<i64>, String> {
        let closed = self.store.close_interaction().map_err(|err| err.to_string())?;
        if let Some(id) = closed {
            if let Ok(Some(record)) = self.store.interaction(id) {
                let request = InteractiveRequest {
                    id: id as u64,
                    kind: interaction_kind(&record.kind),
                    prompt: record.prompt,
                    options: record.options,
                    anonymous: record.anonymous,
                    sent_ms: 0,
                    revision: record.revision,
                    closed: true,
                };
                for sender in self.broadcast_targets() {
                    let _ = sender.send(Message::Interactive(request.clone())).await;
                }
                let _ = self.audit.append(
                    "Teacher",
                    AuditAction::InteractiveRequested,
                    None,
                    "تعامل کلاسی را پایان داد",
                );
            }
            self.broadcast_snapshot();
        }
        Ok(closed)
    }

    /// A student's answer (or a hand raised without a pending request).
    pub fn note_interactive_reply(&self, device: &DeviceId, reply: InteractiveReply) {
        let hex = device.to_hex();
        let name = self
            .store
            .device(&hex)
            .ok()
            .flatten()
            .map(|record| {
                record
                    .student_name
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(record.display_name)
            })
            .unwrap_or_else(|| device.short_hex());
        if reply.kind == InteractiveKind::Hand && reply.id == 0 {
            // An unsolicited hand: measured against the agent's own clock, which
            // the LAN keeps within a few seconds of the console. Documented in
            // `docs/INTERACTION.md`.
            let latency_ms = now_ms().saturating_sub(reply.ts_ms).min(600_000) as u32;
            let mut hands = self.hands.lock().expect("hands lock");
            if !hands.iter().any(|hand| hand.device_id == hex) {
                hands.push(HandView {
                    device_id: hex.clone(),
                    name: name.clone(),
                    raised_at: netsupp_core::jalali::unix_seconds_now(),
                    raised_fa: String::new(),
                    latency_ms,
                });
            }
            let _ = self.audit.append(
                "Console",
                AuditAction::InteractiveReplied,
                Some(&hex),
                "دست بالا رفت",
            );
            self.toast(ToastLevel::Info, &format!("{name} دستش را بالا برد"));
            self.broadcast_snapshot();
            return;
        }
        let Ok(Some(record)) = self.store.interaction(reply.id as i64) else {
            return;
        };
        let latency_ms = now_ms().saturating_sub(record.sent_ms).min(600_000) as u32;
        let choice = reply.choice.filter(|index| {
            let limit = match interaction_kind(&record.kind) {
                InteractiveKind::Understood => 2,
                _ => record.options.len(),
            };
            usize::from(*index) < limit
        });
        if let Err(err) = self.store.record_interaction_response(
            record.id,
            &hex,
            choice,
            reply.text.trim(),
            latency_ms,
            netsupp_core::jalali::unix_seconds_now(),
        ) {
            warn!(%err, "could not record the interaction answer");
            return;
        }
        let _ = self.audit.append(
            "Console",
            AuditAction::InteractiveReplied,
            Some(&hex),
            &format!(
                "{} — {} ({} میلی‌ثانیه)",
                interaction_kind(&record.kind).label_fa(),
                choice
                    .map(|index| index.to_string())
                    .unwrap_or_else(|| "—".into()),
                latency_ms
            ),
        );
        self.broadcast_snapshot();
    }

    pub fn clear_hands(&self) {
        self.hands.lock().expect("hands lock").clear();
        self.broadcast_snapshot();
    }

    // -- classroom session (Phase 6B) ------------------------------------

    /// Active mode and countdown, ready for the window and the dashboard.
    pub fn session_view(&self) -> SessionView {
        let session = *self.session.lock().expect("session lock");
        let now = netsupp_core::jalali::unix_seconds_now();
        let remaining = session
            .ends_unix
            .map(|end| (end - now).clamp(0, i64::from(u32::MAX)) as u32)
            .unwrap_or(0);
        SessionView {
            mode: session.mode.as_str().to_string(),
            mode_fa: session.mode.label_fa().to_string(),
            locks_devices: session.mode.locks_devices(),
            duration_secs: session.duration_secs,
            remaining_secs: remaining,
            remaining_fa: netsupp_core::persian::format_duration_en(u64::from(remaining)),
            timer_running: session.ends_unix.is_some() && remaining > 0,
            ends_unix: session.ends_unix,
        }
    }

    /// Send one command to every connected, authorised device; returns how many
    /// were queued.
    fn send_all(&self, command: AgentCommand) -> usize {
        // CommandRequest carries a u32 id; the counter is only a tie-breaker.
        let id = (self.command_seq.fetch_add(1, Ordering::Relaxed) + 1) as u32;
        let mut sent = 0;
        for sender in self.broadcast_targets() {
            if sender.send_droppable(Message::Command(CommandRequest {
                id,
                command: command.clone(),
            })) {
                sent += 1;
            }
        }
        sent
    }

    /// Switch the class mode. Each mode carries its own policy: exam holds the
    /// student screens, presentation starts the teacher broadcast, and leaving
    /// either of them undoes exactly that effect.
    pub fn set_session_mode(self: &Arc<Self>, mode: SessionMode) -> SessionView {
        let previous = {
            let mut session = self.session.lock().expect("session lock");
            let previous = session.mode;
            session.mode = mode;
            previous
        };
        if previous == mode {
            return self.session_view();
        }
        let _ = self.store.set_setting("session_mode", mode.as_str());
        if previous.locks_devices() && !mode.locks_devices() {
            let sent = self.send_all(AgentCommand::DismissOverlay);
            let _ = self.audit.append(
                "Teacher",
                AuditAction::CommandIssued,
                None,
                &format!("حالت آزمون پایان یافت؛ قفل {sent} دستگاه باز شد"),
            );
        }
        if previous == SessionMode::Presentation && mode != SessionMode::Presentation {
            self.set_broadcast(false, None);
        }
        match mode {
            SessionMode::Exam => {
                let sent = self.send_all(AgentCommand::ShowOverlay {
                    title: "آزمون".to_string(),
                    body: "کلاس در حالت آزمون است؛ معلم صفحهٔ هر دستگاه را کنترل می‌کند.".to_string(),
                });
                self.toast(
                    ToastLevel::Warning,
                    &format!("حالت آزمون روشن شد؛ {sent} دستگاه قفل شد"),
                );
            }
            SessionMode::Presentation => {
                if !self.broadcast_active.load(Ordering::Relaxed) {
                    self.set_broadcast(true, None);
                }
            }
            SessionMode::Practice => self.toast(ToastLevel::Info, "حالت تمرین روشن شد"),
            SessionMode::Free => self.toast(ToastLevel::Info, "حالت آزاد روشن شد"),
        }
        let _ = self.audit.append(
            "Teacher",
            AuditAction::CommandIssued,
            None,
            &format!("حالت جلسه به «{}» تغییر کرد", mode.label_fa()),
        );
        self.broadcast_snapshot();
        self.session_view()
    }

    /// Start a countdown (`duration_secs` > 0) or stop the running one (0).
    pub fn set_session_timer(&self, duration_secs: u32) -> SessionView {
        let duration_secs = duration_secs.min(6 * 3600);
        let now = netsupp_core::jalali::unix_seconds_now();
        let ends_unix = (duration_secs > 0).then(|| now + i64::from(duration_secs));
        {
            let mut session = self.session.lock().expect("session lock");
            session.duration_secs = duration_secs;
            session.ends_unix = ends_unix;
        }
        let _ = self
            .store
            .set_setting("session_duration", &duration_secs.to_string());
        let _ = self.store.set_setting(
            "session_ends_unix",
            &ends_unix.map(|value| value.to_string()).unwrap_or_default(),
        );
        if duration_secs == 0 {
            self.toast(ToastLevel::Info, "زمان‌سنج جلسه متوقف شد");
        } else {
            self.toast(
                ToastLevel::Info,
                &format!(
                    "session timer set for {}",
                    netsupp_core::persian::format_duration_en(u64::from(duration_secs))
                ),
            );
        }
        let _ = self.audit.append(
            "Teacher",
            AuditAction::CommandIssued,
            None,
            &format!("زمان‌سنج جلسه: {duration_secs} ثانیه"),
        );
        self.broadcast_snapshot();
        self.session_view()
    }

    /// Called from the five-second tick: ends an expired countdown and releases
    /// an exam lock, so a class can never stay locked after the lesson ended.
    pub fn tick_session(&self) {
        let now = netsupp_core::jalali::unix_seconds_now();
        let (expired, mode) = {
            let session = self.session.lock().expect("session lock");
            (session.ends_unix.is_some_and(|end| end <= now), session.mode)
        };
        if !expired {
            return;
        }
        {
            let mut session = self.session.lock().expect("session lock");
            session.ends_unix = None;
        }
        let _ = self.store.set_setting("session_ends_unix", "");
        if mode.locks_devices() {
            self.send_all(AgentCommand::DismissOverlay);
        }
        self.toast(ToastLevel::Info, "زمان جلسه تمام شد");
        let _ = self.audit.append(
            "Teacher",
            AuditAction::CommandIssued,
            None,
            "زمان‌سنج جلسه پایان یافت",
        );
        self.broadcast_snapshot();
    }

    /// Set (or clear, with an empty string) the class ticker. The revision is
    /// monotonic so a reconnecting device can ignore stale state.
    pub async fn set_ticker(&self, text: &str) -> TickerView {
        let text: String = text.trim().chars().take(200).collect();
        let revision = self.interaction_revision.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let mut ticker = self.ticker.lock().expect("ticker lock");
            ticker.text = text.clone();
            ticker.revision = revision;
        }
        let _ = self.store.set_setting("ticker_text", &text);
        let _ = self.store.set_setting("ticker_revision", &revision.to_string());
        let message = Message::Ticker(Ticker {
            text: text.clone(),
            revision,
        });
        for sender in self.broadcast_targets() {
            let _ = sender.send(message.clone()).await;
        }
        let _ = self.audit.append(
            "Teacher",
            AuditAction::TickerUpdated,
            None,
            if text.is_empty() {
                "نوار اطلاعیهٔ کلاس پاک شد"
            } else {
                &text
            },
        );
        self.broadcast_snapshot();
        self.ticker_view()
    }

    /// Re-send the ticker and every unanswered interaction to a device that just
    /// connected.
    pub async fn deliver_pending_interactive(&self, device: &DeviceId) {
        let Some(sender) = self.sender(device) else {
            return;
        };
        let ticker = self.ticker_view();
        if !ticker.text.is_empty() {
            let _ = sender
                .send(Message::Ticker(Ticker {
                    text: ticker.text,
                    revision: ticker.revision,
                }))
                .await;
        }
        let hex = device.to_hex();
        for record in self.store.open_interactions_for(&hex).unwrap_or_default() {
            let request = InteractiveRequest {
                id: record.id as u64,
                kind: interaction_kind(&record.kind),
                prompt: record.prompt,
                options: record.options,
                anonymous: record.anonymous,
                sent_ms: record.sent_ms,
                revision: record.revision,
                closed: false,
            };
            if sender.send(Message::Interactive(request)).await.is_ok() {
                let _ = self.store.mark_interaction_sent(record.id, &hex);
            }
        }
    }

    // -- file transfer ---------------------------------------------------

    pub fn take_delivery_rx(
        &self,
    ) -> Option<tokio::sync::mpsc::UnboundedReceiver<DeviceId>> {
        self.deliver_rx.lock().expect("delivery lock").take()
    }

    pub fn request_delivery(&self, device: DeviceId) {
        let _ = self.deliver_tx.send(device);
    }

    pub fn share_files(&self) -> Vec<SharedFileView> {
        let mut files: Vec<SharedFileView> = std::fs::read_dir(&self.share_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let metadata = entry.metadata().ok()?;
                if !metadata.is_file() {
                    return None;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                Some(SharedFileView {
                    size_fa: persian::format_bytes_fa(metadata.len()),
                    size: metadata.len(),
                    name,
                })
            })
            .collect();
        files.sort_by(|a, b| a.name.cmp(&b.name));
        files
    }

    /// `received/<device>/`: where one student's collected bundles land.
    pub fn collect_dir(&self, device: &DeviceId) -> std::path::PathBuf {
        self.received_dir.join(device.to_hex())
    }

    /// Every collected bundle on disk, for the list and the ZIP download.
    pub fn collected_files(&self) -> Vec<CollectedView> {
        let mut files = Vec::new();
        let Ok(devices) = std::fs::read_dir(&self.received_dir) else {
            return files;
        };
        for entry in devices.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_dir() {
                continue;
            }
            let device = entry.file_name().to_string_lossy().to_string();
            let Ok(inner) = std::fs::read_dir(entry.path()) else {
                continue;
            };
            for file in inner.flatten() {
                let Ok(meta) = file.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                files.push(CollectedView {
                    device: device.clone(),
                    name: file.file_name().to_string_lossy().to_string(),
                    size: meta.len(),
                    size_fa: persian::format_bytes_fa(meta.len()),
                });
            }
        }
        files.sort_by(|a, b| a.name.cmp(&b.name));
        files
    }

    /// Validate a shared file and start sending it. Returns immediately; progress
    /// is published through the device view and SSE.
    /// Validate a name from the share folder and return its path and size.
    fn resolve_shared(&self, name: &str) -> Result<(std::path::PathBuf, String, u64), String> {
        let safe = sanitize_file_name(name)?;
        if safe != name {
            return Err("Invalid file name".into());
        }
        let path = self.share_dir.join(&safe);
        let metadata = std::fs::metadata(&path)
            .map_err(|_| "File not found in the console share folder".to_string())?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err("That file is not valid".into());
        }
        let size = metadata.len();
        if size > 1024 * 1024 * 1024 {
            return Err("The console transfer limit is 1 GB".into());
        }
        Ok((path, safe, size))
    }

    pub fn start_file_transfer(
        self: &Arc<Self>,
        device: DeviceId,
        name: &str,
    ) -> Result<u64, String> {
        self.start_transfer_inner(device, name, None)
    }

    /// Queue a file for a device that is offline. It is delivered as soon as the
    /// device connects again, in the order it was queued.
    pub fn queue_delivery(&self, device: DeviceId, name: &str) -> Result<u64, String> {
        if !self.is_authorized(&device) {
            return Err("This device is not approved".into());
        }
        let (_path, safe, size) = self.resolve_shared(name)?;
        let id = self.file_seq.fetch_add(1, Ordering::Relaxed) + 1;
        self.store
            .queue_transfer(&id.to_string(), &device.to_hex(), &safe, size)
            .map_err(|err| err.to_string())?;
        self.with_runtime(&device, |rt| {
            rt.transfer = Some(TransferProgress {
                id,
                name: safe.clone(),
                sent: 0,
                total: size,
                state: TransferState::Offered,
                detail: "queued until the device connects".into(),
                queued: true,
            });
        });
        let _ = self.audit.append(
            "Teacher",
            AuditAction::FileTransferStarted,
            Some(&device.to_hex()),
            &format!("{safe} — در صف (دستگاه آفلاین) — {size} بایت"),
        );
        self.toast(
            ToastLevel::Info,
            "دستگاه آفلاین است؛ فایل در صف ماند",
        );
        self.broadcast_device(device);
        Ok(id)
    }

    /// Start the oldest queued delivery for a device, if it is idle. Called on
    /// reconnect and after each transfer finishes.
    pub fn deliver_next(self: &Arc<Self>, device: DeviceId) {
        let state = self.clone();
        tokio::spawn(async move {
            let busy = state
                .with_runtime(&device, |rt| {
                    rt.transfer
                        .as_ref()
                        .map(|transfer| {
                            !transfer.queued
                                && !matches!(
                                    transfer.state,
                                    TransferState::Completed | TransferState::Failed
                                )
                        })
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if busy {
                return;
            }
            let next = match state.store.pending_transfers(&device.to_hex()) {
                Ok(items) => items.into_iter().next(),
                Err(_) => None,
            };
            let Some(next) = next else {
                return;
            };
            let id: u64 = match next.id.parse() {
                Ok(id) => id,
                Err(_) => {
                    let _ = state.store.finish_transfer(&next.id, "failed", None);
                    return;
                }
            };
            state.with_runtime(&device, |rt| {
                if rt.transfer.as_ref().map(|t| t.queued).unwrap_or(false) {
                    rt.transfer = None;
                }
            });
            if let Err(reason) = state.start_transfer_inner(device, &next.name, Some(id)) {
                let _ = state.store.finish_transfer(&next.id, "failed", None);
                let _ = state.audit.append(
                    "Teacher",
                    AuditAction::FileTransferFailed,
                    Some(&device.to_hex()),
                    &format!("{} — {reason}", next.name),
                );
                state.with_runtime(&device, |rt| rt.transfer = None);
                state.broadcast_device(device);
                state.deliver_next(device);
            }
        });
    }

    fn start_transfer_inner(
        self: &Arc<Self>,
        device: DeviceId,
        name: &str,
        queued_id: Option<u64>,
    ) -> Result<u64, String> {
        if !self.is_authorized(&device) {
            return Err("This device is not approved".into());
        }
        if self.sender(&device).is_none() {
            return Err("The device is not connected".into());
        }
        let (path, safe, size) = self.resolve_shared(name)?;
        if queued_id.is_none()
            && self
                .with_runtime(&device, |rt| {
                    rt.transfer
                        .as_ref()
                        .map(|transfer| {
                            !matches!(
                                transfer.state,
                                TransferState::Completed | TransferState::Failed
                            )
                        })
                        .unwrap_or(false)
                })
                .unwrap_or(false)
        {
            return Err("Another transfer is already running on this device".into());
        }

        let id = queued_id.unwrap_or_else(|| self.file_seq.fetch_add(1, Ordering::Relaxed) + 1);
        self.with_runtime(&device, |rt| {
            rt.transfer = Some(TransferProgress {
                id,
                name: safe.clone(),
                sent: 0,
                total: size,
                state: TransferState::Offered,
                detail: "waiting for the device".into(),
                queued: false,
            });
        });
        let _ = self.audit.append(
            "Teacher",
            AuditAction::FileTransferStarted,
            Some(&device.to_hex()),
            &format!("{safe} — {size} بایت"),
        );
        let _ = self.store.begin_transfer(
            &id.to_string(),
            &device.to_hex(),
            "agent",
            &safe,
            size,
        );
        self.broadcast_device(device);

        let state = self.clone();
        let run_name = safe.clone();
        tokio::spawn(async move {
            match state
                .run_transfer(device, id, path, run_name, size)
                .await
            {
                Ok(()) => {}
                Err(TransferError::Fatal(reason)) => state.fail_transfer(device, id, &reason),
                Err(TransferError::Interrupted(reason)) => {
                    state.pause_transfer(device, id, &reason)
                }
            }
        });
        Ok(id)
    }

    async fn run_transfer(
        self: &Arc<Self>,
        device: DeviceId,
        id: u64,
        path: std::path::PathBuf,
        name: String,
        size: u64,
    ) -> Result<(), TransferError> {
        let Some(sender) = self.sender(&device) else {
            return Err(TransferError::Interrupted("The device disconnected".into()));
        };
        let sha_path = path.clone();
        let sha = tokio::task::spawn_blocking(move || hash_file(&sha_path))
            .await
            .map_err(|err| TransferError::Fatal(err.to_string()))?
            .map_err(TransferError::Fatal)?;
        if sha.len() != 32 {
            return Err(TransferError::Fatal(
                "Could not hash the file".into(),
            ));
        }

        let (tx, rx) = oneshot::channel();
        self.file_waiters
            .lock()
            .expect("file waiter lock")
            .insert(id, tx);
        sender
            .send(Message::FileOffer(FileOffer {
                id,
                name: name.clone(),
                size,
                sha256: sha.clone(),
            }))
            .await
            .map_err(|_| TransferError::Interrupted("Could not send the file offer".into()))?;

        let reply = match tokio::time::timeout(Duration::from_secs(15), rx).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => {
                return Err(TransferError::Interrupted(
                    "No answer from the device".into(),
                ))
            }
            Err(_) => {
                self.file_waiters
                    .lock()
                    .expect("file waiter lock")
                    .remove(&id);
                return Err(TransferError::Interrupted(
                    "The device did not answer the file offer".into(),
                ));
            }
        };
        let start = match reply {
            FileReply::Accept(accept) => {
                if !accept.accepted {
                    return Err(TransferError::Fatal(if accept.reason.is_empty() {
                        "The device refused the file".into()
                    } else {
                        accept.reason
                    }));
                }
                0
            }
            FileReply::Resume(resume) => {
                let chunk = FILE_CHUNK_SIZE as u64;
                if resume.received > size || resume.received % chunk != 0 {
                    let _ = sender
                        .send(Message::FileAbort(FileAbort {
                            id,
                            reason: "Invalid resume offset".into(),
                        }))
                        .await;
                    return Err(TransferError::Fatal(
                        "The device reported an invalid resume offset".into(),
                    ));
                }
                resume.received
            }
        };

        let mut file = tokio::fs::File::open(&path)
            .await
            .map_err(|err| TransferError::Fatal(format!("Could not open the file: {err}")))?;
        if start > 0 {
            file.seek(SeekFrom::Start(start))
                .await
                .map_err(|err| TransferError::Fatal(format!("Could not seek in the file: {err}")))?;
        }
        let detail = if start > 0 {
            format!("Resuming from {}", netsupp_core::persian::format_bytes_en(start))
        } else {
            "Sending".to_string()
        };
        self.with_runtime(&device, |rt| {
            if let Some(transfer) = rt.transfer.as_mut() {
                if transfer.id == id {
                    transfer.state = TransferState::Sending;
                    transfer.sent = start;
                    transfer.detail = detail;
                    transfer.queued = false;
                }
            }
        });
        self.broadcast_device(device);
        let mut buffer = vec![0u8; FILE_CHUNK_SIZE];
        let mut index = (start / FILE_CHUNK_SIZE as u64) as u32;
        let mut sent = start;
        loop {
            let read = file
                .read(&mut buffer)
                .await
                .map_err(|err| TransferError::Fatal(format!("Could not read the file: {err}")))?;
            if read == 0 {
                break;
            }
            let data = buffer[..read].to_vec();
            let checksum = crc32(&data);
            sender
                .send(Message::FileChunk(FileChunk {
                    id,
                    index,
                    crc32: checksum,
                    data,
                }))
                .await
                .map_err(|_| {
                    TransferError::Interrupted("Could not send a file chunk".into())
                })?;
            sent += read as u64;
            index += 1;
            self.with_runtime(&device, |rt| {
                if let Some(transfer) = rt.transfer.as_mut() {
                    if transfer.id == id {
                        transfer.sent = sent;
                    }
                }
            });
            if index % 8 == 0 {
                self.broadcast_device(device);
            }
        }
        if sent != size {
            return Err(TransferError::Fatal(
                "The file size changed during the transfer".into(),
            ));
        }
        sender
            .send(Message::FileComplete(FileComplete { id, sha256: sha }))
            .await
            .map_err(|_| {
                TransferError::Interrupted("Could not send the end-of-file message".into())
            })?;
        self.set_transfer_state(
            &device,
            id,
            TransferState::Verifying,
            "waiting for the device to verify",
        );
        Ok(())
    }

    fn set_transfer_state(
        &self,
        device: &DeviceId,
        id: u64,
        state: TransferState,
        detail: &str,
    ) {
        self.with_runtime(device, |rt| {
            if let Some(transfer) = rt.transfer.as_mut() {
                if transfer.id == id {
                    transfer.state = state;
                    transfer.detail = detail.to_string();
                }
            }
        });
        self.broadcast_device(*device);
    }

    fn fail_transfer(&self, device: DeviceId, id: u64, reason: &str) {
        let name = self
            .with_runtime(&device, |rt| {
                rt.transfer.as_mut().and_then(|transfer| {
                    if transfer.id != id {
                        return None;
                    }
                    transfer.state = TransferState::Failed;
                    transfer.detail = reason.to_string();
                    Some(transfer.name.clone())
                })
            })
            .flatten();
        let _ = self.store.finish_transfer(&id.to_string(), "failed", None);
        let _ = self.audit.append(
            "Teacher",
            AuditAction::FileTransferFailed,
            Some(&device.to_hex()),
            &format!("{} — {reason}", name.clone().unwrap_or_default()),
        );
        self.toast(
            ToastLevel::Error,
            &format!("انتقال فایل ناموفق بود: {reason}"),
        );
        self.broadcast_device(device);
        self.request_delivery(device);
    }

    fn note_file_reply(&self, reply: FileReply) {
        if let Some(waiter) = self
            .file_waiters
            .lock()
            .expect("file waiter lock")
            .remove(&reply.id())
        {
            let _ = waiter.send(reply);
        }
    }

    /// An in-flight transfer lost its connection: keep its row as queued so the
    /// next connection resumes it from the agent's verified prefix.
    fn pause_transfer(&self, device: DeviceId, id: u64, reason: &str) {
        let info = self
            .with_runtime(&device, |rt| {
                let transfer = rt.transfer.as_mut()?;
                if transfer.id != id || transfer.queued {
                    return None;
                }
                if matches!(transfer.state, TransferState::Completed | TransferState::Failed) {
                    return None;
                }
                transfer.state = TransferState::Offered;
                transfer.queued = true;
                transfer.detail = format!("{reason} — resumes after reconnecting");
                Some((transfer.name.clone(), transfer.total))
            })
            .flatten();
        let Some((name, total)) = info else {
            return;
        };
        let _ = self
            .store
            .queue_transfer(&id.to_string(), &device.to_hex(), &name, total);
        let _ = self.audit.append(
            "Teacher",
            AuditAction::FileTransferPaused,
            Some(&device.to_hex()),
            &format!("{name} — {reason}"),
        );
        self.toast(
            ToastLevel::Info,
            "انتقال متوقف شد؛ پس از اتصال دوباره از همان نقطه ادامه می‌یابد",
        );
        self.broadcast_device(device);
    }

    pub fn note_file_complete(&self, device: &DeviceId, complete: FileComplete) {
        let name = self
            .with_runtime(device, |rt| {
                rt.transfer.as_mut().and_then(|transfer| {
                    if transfer.id != complete.id {
                        return None;
                    }
                    transfer.state = TransferState::Completed;
                    transfer.sent = transfer.total;
                    transfer.detail = "Delivery confirmed".into();
                    Some(transfer.name.clone())
                })
            })
            .flatten();
        let _ = self.store.finish_transfer(
            &complete.id.to_string(),
            "completed",
            Some(&hex(&complete.sha256)),
        );
        let _ = self.audit.append(
            "Teacher",
            AuditAction::FileTransferCompleted,
            Some(&device.to_hex()),
            &format!("{} — {}", name.unwrap_or_default(), hex(&complete.sha256)),
        );
        self.toast(ToastLevel::Success, "فایل به دستگاه رسید");
        self.broadcast_device(*device);
        self.request_delivery(*device);
    }

    pub fn note_file_abort(&self, device: &DeviceId, abort: FileAbort) {
        self.fail_transfer(*device, abort.id, &abort.reason);
    }

    // -- remote control --------------------------------------------------

    pub fn control_view(&self, device: &DeviceId) -> ControlView {
        let control = self
            .runtime_snapshot()
            .get(device)
            .and_then(|rt| rt.control.clone());
        match control {
            Some(control) => ControlView {
                active: true,
                mode: control.mode.as_str().to_string(),
                mode_fa: control.mode.label_fa().to_string(),
                seq: control.seq,
                applied: control.last_applied_seq,
                rtt_ms: control.rtt_ms,
                seconds: control.started.elapsed().as_secs(),
                dry_run: control.dry_run,
            },
            None => ControlView {
                active: false,
                mode: "view".into(),
                mode_fa: ControlMode::View.label_fa().into(),
                seq: 0,
                applied: 0,
                rtt_ms: None,
                seconds: 0,
                dry_run: false,
            },
        }
    }

    /// Open a control session and start the idle monitor. `dry_run` is used by the
    /// end-to-end harness when the agent runs with `input_test_mode`.
    pub async fn start_control(
        self: &Arc<Self>,
        device: DeviceId,
        mode: ControlMode,
        dry_run: bool,
    ) -> Result<ControlView, String> {
        if !self.is_authorized(&device) {
            return Err("This device is not approved".into());
        }
        let Some(sender) = self.sender(&device) else {
            return Err("The device is not connected".into());
        };
        let capabilities = self
            .with_runtime(&device, |rt| rt.capabilities.clone())
            .unwrap_or_default();
        if !capabilities
            .iter()
            .any(|c| c == netsupp_core::Capability::InputInjection.as_str())
        {
            return Err("The device did not report input injection support".into());
        }

        let generation = self.control_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let session = ControlSession {
            active: true,
            mode,
            layout_hkl: netsupp_windows_compat::input::current_layout(),
        };
        if sender.send(Message::Control(session)).await.is_err() {
            return Err("Could not send the control command".into());
        }
        let now = Instant::now();
        self.with_runtime(&device, |rt| {
            rt.control = Some(ControlState {
                mode,
                started: now,
                last_input: now,
                seq: 0,
                last_applied_seq: 0,
                applied_events: 0,
                rtt_ms: None,
                dry_run,
                pending: HashMap::new(),
            });
        });
        let _ = self.audit.append(
            "Teacher",
            AuditAction::ControlStarted,
            Some(&device.to_hex()),
            &format!("{}", mode.label_fa()),
        );
        self.broadcast_device(device);

        let state = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                let (present, alive) = state
                    .with_runtime(&device, |rt| match rt.control.as_ref() {
                        Some(control) if control.started == now => (
                            true,
                            control.last_input.elapsed() < CONTROL_IDLE_TIMEOUT,
                        ),
                        _ => (false, false),
                    })
                    .unwrap_or((false, false));
                if !present {
                    break;
                }
                if !alive {
                    // Idle for a full minute: close the session and say why.
                    let _ = state
                        .stop_control(&device, "auto-ended after a minute of inactivity")
                        .await;
                    break;
                }
                if state.control_generation.load(Ordering::Relaxed) < generation {
                    break;
                }
            }
        });

        Ok(self.control_view(&device))
    }

    pub async fn stop_control(self: &Arc<Self>, device: &DeviceId, reason: &str) -> Result<ControlView, String> {
        let control = self
            .with_runtime(device, |rt| rt.control.take())
            .flatten();
        if let Some(control) = control {
            if let Some(sender) = self.sender(device) {
                let _ = sender
                    .send(Message::Control(ControlSession {
                        active: false,
                        mode: ControlMode::View,
                        layout_hkl: 0,
                    }))
                    .await;
            }
            let _ = self.audit.append(
                "Teacher",
                AuditAction::ControlStopped,
                Some(&device.to_hex()),
                &format!("{} — {} ثانیه — {reason}", control.mode.label_fa(), control.started.elapsed().as_secs()),
            );
            self.broadcast_device(*device);
        }
        Ok(self.control_view(device))
    }

    /// Forward one batch. Returns an error string suitable for the HTTP API when
    /// the session is not open or the link is saturated.
    pub async fn forward_input(&self, device: &DeviceId, batch: InputBatch) -> Result<(), String> {
        if !self.is_authorized(device) {
            return Err("This device is not approved".into());
        }
        let Some(sender) = self.sender(device) else {
            return Err("The device is not connected".into());
        };
        // Replay protection: a stale tab must not inject events after a newer
        // session has started.
        let accepted = self
            .with_runtime(device, |rt| match rt.control.as_mut() {
                Some(control) if control.mode != ControlMode::View => {
                    if batch.seq <= control.seq && control.seq > 0 {
                        return false;
                    }
                    control.seq = batch.seq;
                    control.last_input = Instant::now();
                    if control.pending.len() >= 32 {
                        control.pending.clear();
                    }
                    control.pending.insert(batch.seq, Instant::now());
                    true
                }
                _ => false,
            })
            .unwrap_or(false);
        if !accepted {
            return Err("No control session is active".into());
        }

        // Keys, buttons and wheel detents are never dropped; pure pointer motion is.
        let critical = batch.events.iter().any(|event| {
            !matches!(event, InputEvent::MoveAbs { .. })
        });
        if critical {
            sender
                .send(Message::Input(batch))
                .await
                .map_err(|_| "Could not send input".to_string())?;
        } else if !sender.send_input(Message::Input(batch)) {
            // A full input queue means the network cannot keep up with the
            // pointer; skipping this sample is the intended degradation.
        }
        Ok(())
    }

    pub fn note_input_ack(&self, device: &DeviceId, ack: InputAck) {
        self.with_runtime(device, |rt| {
            if let Some(control) = rt.control.as_mut() {
                control.last_applied_seq = ack.seq;
                control.applied_events = ack.applied;
                if let Some(sent) = control.pending.remove(&ack.seq) {
                    control.rtt_ms = Some(sent.elapsed().as_millis().min(u128::from(u32::MAX)) as u32);
                }
            }
        });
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
        let control = runtime.and_then(|rt| rt.control.as_ref());
        let transfer = runtime.and_then(|rt| rt.transfer.as_ref());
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
            foreground: health
                .and_then(|h| h.foreground_process.clone())
                .unwrap_or_default(),
            foreground_title: health
                .and_then(|h| h.foreground_title.clone())
                .unwrap_or_default(),
            last_seen_fa: if last_seen > 0 {
                persian::relative_time_fa(now - last_seen)
            } else {
                "—".into()
            },
            last_seen_unix: last_seen,
            agent_version: record.agent_version.clone().unwrap_or_default(),
            deep_freeze: health.map(|h| h.deep_freeze).unwrap_or(false),
            disk_free_mb: health.map(|h| h.disk_free_mb).unwrap_or(0),
            clock_skew_secs: runtime.map(|rt| rt.clock_skew_secs).unwrap_or(0),
            toolchains: runtime
                .map(|rt| rt.toolchains.clone())
                .unwrap_or_default(),
            activity: runtime
                .map(|rt| rt.activity.clone())
                .unwrap_or_default(),
            violations: runtime
                .map(|rt| rt.violations.clone())
                .unwrap_or_default(),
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
                .map(|h| netsupp_core::persian::format_duration_en(h.uptime_secs))
                .unwrap_or_default(),
            driver_loaded: health.map(|h| h.driver_loaded).unwrap_or(false),
            last_command: runtime.and_then(|rt| rt.last_command.clone()),
            error: runtime.and_then(|rt| rt.last_error.clone()),
            control_active: control.is_some(),
            control_mode: control.map(|c| c.mode.as_str().to_string()).unwrap_or_default(),
            control_mode_fa: control.map(|c| c.mode.label_fa().to_string()).unwrap_or_default(),
            control_rtt_fa: control
                .and_then(|c| c.rtt_ms)
                .map(|ms| {
                    format!("{ms} ms")
                })
                .unwrap_or_else(|| "—".into()),
            control_seconds: control.map(|c| c.started.elapsed().as_secs()).unwrap_or(0),
            control_seq: control.map(|c| c.seq).unwrap_or(0),
            control_applied: control.map(|c| u64::from(c.applied_events)).unwrap_or(0),
            // Only a live stream shows a percentage; queued/finished deliveries
            // show their explanatory detail instead.
            transfer_active: transfer
                .map(|t| matches!(t.state, TransferState::Sending | TransferState::Verifying))
                .unwrap_or(false),
            transfer_name: transfer.map(|t| t.name.clone()).unwrap_or_default(),
            transfer_state: transfer
                .map(|t| t.state.as_str().to_string())
                .unwrap_or_default(),
            transfer_state_fa: transfer
                .map(|t| t.state.label_fa().to_string())
                .unwrap_or_default(),
            transfer_percent: transfer
                .filter(|t| t.total > 0)
                .map(|t| (t.sent as f32 / t.total as f32) * 100.0)
                .unwrap_or(0.0),
            transfer_percent_fa: transfer
                .filter(|t| t.total > 0)
                .map(|t| persian::format_percent_fa((t.sent as f64 / t.total as f64) * 100.0))
                .unwrap_or_default(),
            transfer_sent_fa: transfer
                .map(|t| persian::format_bytes_fa(t.sent))
                .unwrap_or_default(),
            transfer_total_fa: transfer
                .map(|t| persian::format_bytes_fa(t.total))
                .unwrap_or_default(),
            transfer_detail: transfer.map(|t| t.detail.clone()).unwrap_or_default(),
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
        let readiness = self.readiness_views();
        let readiness_counts = (
            readiness.iter().filter(|row| row.state == "ready").count(),
            readiness.iter().filter(|row| row.state == "warn").count(),
            readiness.iter().filter(|row| row.state == "error").count(),
        );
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
            started_fa: netsupp_core::persian::format_duration_fa(self.started_at.elapsed().as_secs()),
            classrooms: classroom_count,
            now_fa: netsupp_localization::now_fa(),
            broadcast: self.broadcast_view(),
            interactive: self.interaction_view(),
            assignment: self.assignment_view(),
            lesson: self.lesson_view(),
            readiness: self.readiness_views(),
            readiness_counts: readiness_counts,
            policy: self.process_policy(),
            policy_mode: self.policy_mode(),
            policy_mode_fa: self.policy_mode_fa(),
            ticker: self.ticker_view(),
            session: self.session_view(),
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

fn hash_file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|err| format!("Could not open the file: {err}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; FILE_CHUNK_SIZE];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|err| format!("Could not read the file: {err}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().to_vec())
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn describe_connect_error(err: &NetworkError) -> String {
    match err {
        NetworkError::EnrollmentRequired => {
            "This device is not enrolled yet; enable the class code in the console and type it in the agent".into()
        }
        NetworkError::BadEnrollmentCode => "Invalid class code".into(),
        NetworkError::TrustMismatch => {
            "The device key does not match the enrolled key; the machine image may have been restored".into()
        }
        NetworkError::VersionMismatch { peer } => {
            format!("Device protocol version ({peer}) is not compatible with this console")
        }
        NetworkError::Io(io) => format!("Connection failed: {io}"),
        other => other.to_string(),
    }
}

fn interaction_kind(kind: &str) -> InteractiveKind {
    match kind {
        "hand" => InteractiveKind::Hand,
        "understood" => InteractiveKind::Understood,
        "quiz" => InteractiveKind::Quiz,
        _ => InteractiveKind::Poll,
    }
}

const POLICY_KEY: &str = "process_policy";
const POLICY_MODE_KEY: &str = "process_policy_mode";

fn format_mmss(total_seconds: u64) -> String {
    format!("{:02}:{:02}", total_seconds / 60, total_seconds % 60)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn compat_profile_for(build: u32, major: u32, minor: u32) -> CompatProfile {
    netsupp_windows_compat::caps::classify(major, minor, build)
}

fn next_command_id() -> u32 {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

