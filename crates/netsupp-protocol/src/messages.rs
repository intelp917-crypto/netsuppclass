//! Message definitions (protocol version 3).
//!
//! Rules for evolving this file:
//! * Append new variants at the end of [`Message`] and [`AgentCommand`].
//! * Append new fields with `#[serde(default)]` so older peers can still decode.
//! * Never reuse a removed discriminant.

use netsupp_core::{DeviceId, OsInfo};
use serde::{Deserialize, Serialize};

/// Ed25519 signatures are 64 bytes; serde only implements arrays up to 32, so
/// signatures and public keys travel as byte vectors with explicit length checks
/// performed by `netsupp-security`.
pub type SignatureBytes = Vec<u8>;
pub type PublicKeyBytes = Vec<u8>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol_version: u16,
    pub device_id: DeviceId,
    pub display_name: String,
    pub os: OsInfo,
    pub agent_version: String,
    pub build_number: String,
    /// 32 random bytes; mixed into the handshake transcript so a replayed Hello
    /// can never be reused.
    pub nonce: [u8; 32],
    /// Long-term Ed25519 public key of the sender.
    pub public_key: PublicKeyBytes,
    /// Capability strings from `netsupp_core::Capability::as_str`.
    pub capabilities: Vec<String>,
    /// TCP port the agent listens on (0 when sent by a console).
    pub session_port: u16,
    /// Whether the sender already holds a pin for the peer.
    pub enrolled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloAck {
    pub protocol_version: u16,
    pub console_id: DeviceId,
    pub display_name: String,
    pub nonce: [u8; 32],
    pub public_key: PublicKeyBytes,
    pub enrollment_required: bool,
    pub server_time_unix: i64,
    /// Protocol window the console accepts, so an old agent can explain itself.
    pub min_protocol: u16,
    pub max_protocol: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollProof {
    /// HMAC-SHA256(enrollment_code, transcript || "agent")
    pub proof: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthProof {
    /// Ed25519(transcript || role) over the handshake transcript.
    pub signature: SignatureBytes,
    /// Ephemeral X25519 public key for the session key exchange.
    pub ephemeral: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthOk {
    pub signature: SignatureBytes,
    pub ephemeral: [u8; 32],
    /// HMAC-SHA256(enrollment_code, transcript || "console") — proves the
    /// console also knows the code, so an on-path attacker cannot accept a code
    /// it does not know.
    pub enrollment_proof: Vec<u8>,
    pub session_id: u64,
    /// Console wall clock, used to detect clock skew that would break audit
    /// correlation. Agents never change their clock automatically.
    pub server_time_unix: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthReport {
    pub ts_unix: i64,
    pub uptime_secs: u64,
    /// Process-wide CPU usage, 0..=100 (system-wide on the agent's machine).
    pub cpu_percent: f32,
    pub memory_used_mb: u32,
    pub memory_total_mb: u32,
    pub process_memory_mb: u32,
    pub logged_in_user: String,
    pub screen_width: u32,
    pub screen_height: u32,
    pub ipv4: Option<String>,
    pub agent_version: String,
    /// Number of consoles currently attached.
    pub active_sessions: u32,
    /// Whether the optional kernel driver is loaded and compatible.
    pub driver_loaded: bool,
    /// Free disk space on the system volume, MB.
    pub disk_free_mb: u32,
    /// Process name of the window in front, lower-case file stem (`winword`).
    /// `None` when the desktop is locked or the window cannot be queried.
    pub foreground_process: Option<String>,
    /// Title of that window, whitespace-collapsed and capped at 80 characters.
    pub foreground_title: Option<String>,
    /// A restore-on-reboot product (Faronics Deep Freeze or a clone) is running,
    /// so anything the agent writes outside the installation folder disappears
    /// after the next reboot. `#[serde(default)]` keeps older agents readable.
    #[serde(default)]
    pub deep_freeze: bool,
}

/// Foreground activity timeline (Phase 7A, protocol 6).
///
/// The agent samples the window in front every second, folds identical samples
/// into one span per app and title, and sends the last hour at most every ten
/// seconds. Entries are idempotent: the console replaces its list with the one
/// carrying the newest `switch_ms`, so a resend never doubles a span.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityReport {
    pub entries: Vec<ActivityEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityEntry {
    /// Process name, lower-case file stem (`winword`).
    pub app: String,
    /// Window title, whitespace-collapsed and capped by the agent.
    pub title: String,
    /// Unix milliseconds when this app and title came to the front.
    pub switch_ms: i64,
    /// Seconds it stayed in front up to the time the report was built.
    pub seconds: u32,
}

/// A banned program the agent found and stopped (Phase 7B).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolicyViolationReport {
    pub entries: Vec<PolicyViolationEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolicyViolationEntry {
    /// Normalised executable stem (`telegram`).
    pub app: String,
    pub pid: u32,
    /// False when the stop failed (access denied is the usual reason).
    pub terminated: bool,
    /// True when the policy only reported the program (`allow_preview`): nothing
    /// was stopped on purpose. Agents older than the field never send it.
    #[serde(default)]
    pub preview: bool,
    pub ts_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InventoryReport {
    pub computer_name: String,
    pub os: OsInfo,
    pub cpu_model: String,
    pub cpu_cores: u32,
    pub memory_total_mb: u32,
    pub mac_addresses: Vec<String>,
    pub ip_addresses: Vec<String>,
    pub agent_version: String,
    pub build_number: String,
    pub driver_version: Option<String>,
    pub profile: String,
    /// Programming toolchains found on this computer (Phase 9): `python`,
    /// `gcc`, `javac`, … Empty on an agent that predates the field.
    #[serde(default)]
    pub toolchains: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandRequest {
    pub id: u32,
    pub command: AgentCommand,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandResult {
    pub id: u32,
    pub ok: bool,
    /// Persian, user-facing detail (shown verbatim in the console).
    pub detail: String,
}

/// Administrative commands. Everything here is reversible or requires an
/// explicit confirmation in the console UI, and every execution is audited.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AgentCommand {
    Ping,
    /// `LockWorkStation` — the documented way to lock the interactive session.
    LockSession,
    /// Graceful logoff of the active session (`ExitWindowsEx(EWX_LOGOFF)`).
    Logoff,
    Shutdown { delay_secs: u32 },
    Restart { delay_secs: u32 },
    /// Session message via `WTSSendMessage` (works from a service, no injection).
    ShowMessage {
        title: String,
        body: String,
        timeout_secs: u32,
    },
    RequestInventory,
    /// Start low-rate thumbnail streaming (Phase 2) on the screen channel.
    StartScreenWatch {
        max_width: u16,
        fps: u8,
        quality: u8,
    },
    StopScreenWatch,
    /// Cover the student's desktop with a full-screen notice (class lock /
    /// exam mode). The student sees the text but gets no button and no prompt.
    ShowOverlay { title: String, body: String },
    DismissOverlay,
    /// Idempotent system mute through the documented Core Audio endpoint API.
    MuteAudio { mute: bool },
    /// Pack the student's assignment folder and send it back over the `Files`
    /// channel as one ZIP bundle (protocol 5, assignment collection).
    CollectAssignments { folder: String },
    /// A class assignment run is open (Phase 9B). The agent shows the
    /// «تکلیف را تمام کردم» tray item until `AssignmentStop` arrives.
    AssignmentStart {
        run: u64,
        title: String,
        language: String,
        seconds: u32,
    },
    AssignmentStop { run: u64 },
    /// The class's banned-program list (Phase 7B), signed by the console
    /// (Phase 7C). `signature` covers [`policy_payload`]; an agent that does not
    /// recognise the signature refuses the list instead of enforcing it.
    SetProcessPolicy {
        banned: Vec<String>,
        issued_ms: i64,
        signature: Vec<u8>,
    },
    /// The class's process policy with a mode (Phase 7D), signed by the console
    /// over [`policy_payload_v2`]. `names` means banned programs in `deny` and
    /// allowed programs in `allow`/`allow_preview`.
    SetProcessPolicyV2 {
        mode: String,
        names: Vec<String>,
        issued_ms: i64,
        signature: Vec<u8>,
    },
}

/// The exact bytes a policy signature covers: the domain, the issue time and the
/// list in order. Both ends build it from these inputs only, so a signature
/// cannot be lifted onto another list or another moment.
pub fn policy_payload(issued_ms: i64, banned: &[String]) -> Vec<u8> {
    format!("netsupp-policy-v1\n{issued_ms}\n{}", banned.join("\n")).into_bytes()
}

/// The bytes a v2 policy signature covers: the domain, the mode, the issue time
/// and the list in order. A signature cannot be moved to another mode or list.
pub fn policy_payload_v2(mode: &str, issued_ms: i64, names: &[String]) -> Vec<u8> {
    format!(
        "netsupp-policy-v2\n{mode}\n{issued_ms}\n{}",
        names.join("\n")
    )
    .into_bytes()
}

#[cfg(test)]
mod policy_signature_tests {
    use super::*;

    #[test]
    fn the_v2_payload_names_the_mode_and_the_time() {
        let payload = policy_payload_v2("allow", 1_700, &["code".into()]);
        assert_eq!(
            String::from_utf8(payload).unwrap(),
            "netsupp-policy-v2\nallow\n1700\ncode"
        );
        assert_ne!(
            policy_payload_v2("deny", 1_700, &["code".into()]),
            policy_payload_v2("allow", 1_700, &["code".into()])
        );
        assert_ne!(
            policy_payload_v2("allow", 1_700, &["code".into()]),
            policy_payload_v2("allow", 1_701, &["code".into()])
        );
        assert_ne!(
            policy_payload_v2("allow", 1_700, &["code".into()]),
            policy_payload_v2("allow", 1_700, &["code".into(), "steam".into()])
        );
    }

    #[test]
    fn the_signed_payload_names_the_time_and_the_list() {
        let payload = policy_payload(1_700, &["telegram".into(), "steam".into()]);
        assert_eq!(
            String::from_utf8(payload).unwrap(),
            "netsupp-policy-v1\n1700\ntelegram\nsteam"
        );
        assert_ne!(
            policy_payload(1_700, &["telegram".into()]),
            policy_payload(1_700, &["telegram".into(), "steam".into()])
        );
        assert_ne!(
            policy_payload(1_700, &["telegram".into()]),
            policy_payload(1_701, &["telegram".into()])
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeLevel {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenFrame {
    pub seq: u32,
    pub width: u16,
    pub height: u16,
    /// Unix milliseconds at capture time.
    pub captured_ms: u64,
    /// JPEG-encoded image.
    pub jpeg: Vec<u8>,
    /// Capture backend that produced the frame (`gdi`, `dxgi`, `wgc`).
    pub backend: String,
}

/// Teacher's screen pushed to every authorised student. Sent console → agent on
/// the screen channel, so it is dropped (never queued) when the link is slow:
/// stale frames are worse than a lower frame rate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BroadcastFrame {
    pub seq: u32,
    pub width: u16,
    pub height: u16,
    pub quality: u8,
    /// Unix milliseconds when the teacher's screen was captured.
    pub captured_ms: u64,
    /// JPEG image; empty on the final frame of a broadcast.
    pub jpeg: Vec<u8>,
    /// True for the last message, so the agent closes its viewer.
    pub last: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: u32,
    /// Display name of the sender (Persian allowed).
    pub from: String,
    pub text: String,
    pub ts_unix: i64,
}

// ---------------------------------------------------------------------------
// Interactive input (Phase 4)
// ---------------------------------------------------------------------------

/// Mouse buttons, kept explicit so the wire format never depends on the Windows
/// `MOUSEEVENTF_*` bit layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// One low-level input event. Keyboard events carry **scan codes**, not
/// characters: character injection breaks under Persian layouts and IMEs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InputEvent {
    /// Absolute position in the peer's virtual desktop, normalised to 0..=65535
    /// on both axes (the same range `SendInput` expects).
    MoveAbs { x: u16, y: u16 },
    Button { button: MouseButton, down: bool },
    /// Positive is away from the user, in wheel detents.
    Wheel { delta: i16 },
    /// Set `extended` for the navigation/arrow/right-hand modifier keys, which
    /// share scan codes with their non-extended twins.
    Key { scan: u16, extended: bool, down: bool },
}

/// A coalesced batch of input events. `sent_ms` is the console's wall clock and
/// is only used for latency statistics; it is never trusted for ordering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputBatch {
    pub seq: u64,
    pub sent_ms: u64,
    pub events: Vec<InputEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlMode {
    /// Teacher sees the screen; no input is accepted.
    View,
    /// Teacher can type and move the pointer while the student keeps the keyboard.
    Shared,
    /// Teacher has exclusive input (the agent still accepts a local interrupt).
    Full,
}

impl ControlMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ControlMode::View => "view",
            ControlMode::Shared => "shared",
            ControlMode::Full => "full",
        }
    }

    pub fn label_fa(self) -> &'static str {
        match self {
            ControlMode::View => "View only",
            ControlMode::Shared => "Shared control",
            ControlMode::Full => "Full control",
        }
    }
}

/// Opens or closes a remote-control session. `layout_hkl` is the console's active
/// keyboard layout; the agent posts it to its foreground window so scan codes
/// resolve to the same characters on both sides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlSession {
    pub active: bool,
    pub mode: ControlMode,
    pub layout_hkl: u32,
}

/// Agent acknowledgement, sent on the input channel at most a few times per
/// second. It lets the console measure round-trip latency and surface injection
/// failures without an extra request per batch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputAck {
    pub seq: u64,
    pub applied: u16,
    /// Agent wall clock when the batch was processed (Unix ms).
    pub ts_ms: u64,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// File transfer (Phase 5)
// ---------------------------------------------------------------------------

/// Offer to send one file. `id` is chosen by the sender and is unique for the
/// life of the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileOffer {
    pub id: u64,
    pub name: String,
    pub size: u64,
    /// SHA-256 of the whole file, so the receiver can verify before renaming the
    /// partial file into place.
    pub sha256: Vec<u8>,
}

/// Receiver's decision. Only after `accepted` does the sender stream chunks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileAccept {
    pub id: u64,
    pub accepted: bool,
    pub reason: String,
}

/// The receiver already holds a verified prefix of this exact file and asks the
/// sender to continue at `received` (always a multiple of the chunk size).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileResume {
    pub id: u64,
    pub received: u64,
}

/// One chunk of `FILE_CHUNK_SIZE` (the last one may be shorter). `crc32` covers
/// exactly `data`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileChunk {
    pub id: u64,
    pub index: u32,
    pub crc32: u32,
    pub data: Vec<u8>,
}

/// Sender's final message; the receiver re-sends it after a successful rename as
/// confirmation, with the digest it actually wrote.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileComplete {
    pub id: u64,
    pub sha256: Vec<u8>,
}

/// Either side may abort (rejection is a separate accept with `accepted: false`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileAbort {
    pub id: u64,
    pub reason: String,
}

// ---------------------------------------------------------------------------
// Classroom interaction (Phase 6A)
// ---------------------------------------------------------------------------

/// What the teacher is asking the class. `Hand` and `Understood` carry no
/// options; `Poll` and `Quiz` carry two to four.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InteractiveKind {
    /// A student raises their hand (also used by the teacher to ask for hands).
    Hand,
    /// "I understood" / "I did not understand" pulse.
    Understood,
    Poll,
    Quiz,
}

impl InteractiveKind {
    pub fn as_str(self) -> &'static str {
        match self {
            InteractiveKind::Hand => "hand",
            InteractiveKind::Understood => "understood",
            InteractiveKind::Poll => "poll",
            InteractiveKind::Quiz => "quiz",
        }
    }

    pub fn label_fa(self) -> &'static str {
        match self {
            InteractiveKind::Hand => "Hand",
            InteractiveKind::Understood => "Got it / Not yet",
            InteractiveKind::Poll => "Poll",
            InteractiveKind::Quiz => "Quick test",
        }
    }
}

/// One classroom interaction pushed to every authorised device. `sent_ms` is the
/// console's clock when the request went out; the agent echoes it so the console
/// can measure the response time without trusting the student's clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InteractiveRequest {
    pub id: u64,
    pub kind: InteractiveKind,
    pub prompt: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub anonymous: bool,
    pub sent_ms: u64,
    /// Monotonic class-state revision, so a device that reconnects can tell a
    /// stale request from the current one.
    #[serde(default)]
    pub revision: u64,
    /// True closes the request on the student side (`id` identifies it).
    #[serde(default)]
    pub closed: bool,
}

/// A student's answer. `id` is `0` for a hand raised without a pending request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InteractiveReply {
    pub id: u64,
    pub kind: InteractiveKind,
    #[serde(default)]
    pub choice: Option<u8>,
    #[serde(default)]
    pub text: String,
    /// Agent wall clock (Unix ms) when the student acted.
    pub ts_ms: u64,
}

/// A one-line message pinned on every student screen (the class ticker).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ticker {
    pub text: String,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Message {
    Hello(Hello),
    HelloAck(HelloAck),
    Enroll(EnrollProof),
    EnrollAck { granted: bool, reason: String },
    Auth(AuthProof),
    AuthOk(AuthOk),
    AuthFail { reason: String },

    Ping { ts_ms: u64 },
    Pong { ts_ms: u64 },

    Health(HealthReport),
    Inventory(InventoryReport),
    Command(CommandRequest),
    CommandResult(CommandResult),
    Chat(ChatMessage),
    Notice { level: NoticeLevel, text: String },
    ScreenFrame(ScreenFrame),
    Broadcast(BroadcastFrame),
    Error { code: u16, message: String },

    // -- protocol 2 (Phase 4) -- appended, never reordered.
    Input(InputBatch),
    InputAck(InputAck),
    Control(ControlSession),

    // -- protocol 2 (Phase 5) -- appended, never reordered.
    FileOffer(FileOffer),
    FileAccept(FileAccept),
    FileResume(FileResume),
    FileChunk(FileChunk),
    FileComplete(FileComplete),
    FileAbort(FileAbort),

    // -- protocol 4 (Phase 6A) -- appended, never reordered.
    Interactive(InteractiveRequest),
    InteractiveReply(InteractiveReply),
    Ticker(Ticker),

    // -- protocol 5 (Phase 9B) -- appended, never reordered.
    /// A student pressed «تکلیف را تمام کردم»; `ts_ms` is the student's own
    /// clock, checked against the run window on the console.
    AssignmentSubmit { run: u64, ts_ms: u64 },

    // -- protocol 6 (Phase 7A) -- appended, never reordered.
    Activity(ActivityReport),

    // -- protocol 6 (Phase 7B) -- appended, never reordered.
    PolicyViolation(PolicyViolationReport),
}

impl Message {
    /// True for messages that are only legal inside an established, encrypted
    /// session. The session layer refuses to process them otherwise, so a
    /// malformed or malicious peer cannot reach privileged code before auth.
    pub fn requires_authentication(&self) -> bool {
        !matches!(
            self,
            Message::Hello(_)
                | Message::HelloAck(_)
                | Message::Enroll(_)
                | Message::EnrollAck { .. }
                | Message::Auth(_)
                | Message::AuthOk(_)
                | Message::AuthFail { .. }
                | Message::Error { .. }
        )
    }

    pub fn channel(&self) -> crate::Channel {
        match self {
            Message::ScreenFrame(_) | Message::Broadcast(_) => crate::Channel::Screen,
            Message::Input(_) | Message::InputAck(_) => crate::Channel::Input,
            Message::FileOffer(_)
            | Message::FileAccept(_)
            | Message::FileResume(_)
            | Message::FileChunk(_)
            | Message::FileComplete(_)
            | Message::FileAbort(_) => crate::Channel::Files,
            Message::Interactive(_) | Message::InteractiveReply(_) | Message::Ticker(_) => {
                crate::Channel::Control
            }
            Message::Inventory(_) | Message::Activity(_) => crate::Channel::Bulk,
            _ => crate::Channel::Control,
        }
    }

    /// Short Persian description used in logs and the audit trail.
    pub fn kind_fa(&self) -> &'static str {
        match self {
            Message::Hello(_) => "connection request",
            Message::HelloAck(_) => "connection reply",
            Message::Enroll(_) => "device enrollment request",
            Message::EnrollAck { .. } => "device enrollment result",
            Message::Auth(_) => "authentication",
            Message::AuthOk(_) => "authentication accepted",
            Message::AuthFail { .. } => "authentication failed",
            Message::Ping { .. } => "keepalive request",
            Message::Pong { .. } => "keepalive reply",
            Message::Health(_) => "health report",
            Message::Inventory(_) => "hardware inventory",
            Message::Command(_) => "management command",
            Message::CommandResult(_) => "command result",
            Message::Chat(_) => "message",
            Message::Notice { .. } => "notice",
            Message::Broadcast(_) => "teacher screen broadcast",
            Message::ScreenFrame(_) => "screen frame",
            Message::Input(_) => "input event",
            Message::InputAck(_) => "input acknowledged",
            Message::Control(_) => "control session",
            Message::FileOffer(_) => "file offer",
            Message::FileAccept(_) => "file accepted",
            Message::FileResume(_) => "file resume",
            Message::FileChunk(_) => "file chunk",
            Message::FileComplete(_) => "file complete",
            Message::FileAbort(_) => "file transfer aborted",
            Message::Interactive(_) => "class interaction request",
            Message::InteractiveReply(_) => "student reply",
            Message::Ticker(_) => "class ticker",
            Message::AssignmentSubmit { .. } => "assignment hand-in",
            Message::Activity(_) => "foreground activity",
            Message::PolicyViolation(_) => "banned program stopped",
            Message::Error { .. } => "error",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_core::CompatProfile;

    fn sample_os() -> OsInfo {
        OsInfo {
            name: "Windows 11".into(),
            major: 10,
            minor: 0,
            build: 26100,
            arch: "x86_64".into(),
            product_type: 1,
        }
    }

    fn all_messages() -> Vec<Message> {
        let device = DeviceId::from_bytes([7u8; 16]);
        vec![
            Message::Hello(Hello {
                protocol_version: 2,
                device_id: device,
                display_name: "Lab 1 — Computer 12".into(),
                os: sample_os(),
                agent_version: "0.2.0".into(),
                build_number: "20261125.1".into(),
                nonce: [1u8; 32],
                public_key: vec![2u8; 32],
                capabilities: vec!["gdi_screen_capture".into()],
                session_port: 47824,
                enrolled: true,
            }),
            Message::HelloAck(HelloAck {
                protocol_version: 2,
                console_id: device,
                display_name: "Teacher console".into(),
                nonce: [3u8; 32],
                public_key: vec![4u8; 32],
                enrollment_required: true,
                server_time_unix: 1_764_000_000,
                min_protocol: 2,
                max_protocol: 2,
            }),
            Message::Enroll(EnrollProof { proof: vec![9u8; 32] }),
            Message::EnrollAck {
                granted: true,
                reason: "enrolled".into(),
            },
            Message::Auth(AuthProof {
                signature: vec![5u8; 64],
                ephemeral: [6u8; 32],
            }),
            Message::AuthOk(AuthOk {
                signature: vec![7u8; 64],
                ephemeral: [8u8; 32],
                enrollment_proof: vec![1u8; 32],
                session_id: 42,
                server_time_unix: 1_764_000_001,
            }),
            Message::AuthFail {
                reason: "invalid class code".into(),
            },
            Message::Ping { ts_ms: 10 },
            Message::Pong { ts_ms: 11 },
            Message::Health(HealthReport {
                foreground_process: Some("winword".into()),
                foreground_title: Some("Report.docx".into()),
                deep_freeze: false,
                ts_unix: 1_764_000_002,
                uptime_secs: 3600,
                cpu_percent: 3.5,
                memory_used_mb: 2048,
                memory_total_mb: 8192,
                process_memory_mb: 22,
                logged_in_user: "student01".into(),
                screen_width: 1920,
                screen_height: 1080,
                ipv4: Some("192.168.1.20".into()),
                agent_version: "0.2.0".into(),
                active_sessions: 1,
                driver_loaded: false,
                disk_free_mb: 40_000,
            }),
            Message::Inventory(InventoryReport {
                computer_name: "LAB-PC-01".into(),
                os: sample_os(),
                cpu_model: "Intel Core i3-4130".into(),
                cpu_cores: 4,
                memory_total_mb: 4096,
                mac_addresses: vec!["00-11-22-33-44-55".into()],
                ip_addresses: vec!["192.168.1.20".into()],
                agent_version: "0.2.0".into(),
                build_number: "20261125.1".into(),
                driver_version: None,
                profile: CompatProfile::Modern.as_str().into(),
                toolchains: vec!["python".into(), "gcc".into()],
            }),
            Message::Command(CommandRequest {
                id: 7,
                command: AgentCommand::ShowMessage {
                    title: "Teacher message".into(),
                    body: "Please open exercise 3".into(),
                    timeout_secs: 20,
                },
            }),
            Message::CommandResult(CommandResult {
                id: 7,
                ok: true,
                detail: "done".into(),
            }),
            Message::Chat(ChatMessage {
                id: 3,
                from: "Teacher".into(),
                text: "Hello".into(),
                ts_unix: 1_764_000_003,
            }),
            Message::Notice {
                level: NoticeLevel::Warning,
                text: "The quiz starts in 5 minutes".into(),
            },
            Message::ScreenFrame(ScreenFrame {
                seq: 1,
                width: 480,
                height: 270,
                captured_ms: 1_764_000_004_000,
                jpeg: vec![0xff, 0xd8, 0xff, 0xe0, 1, 2, 3],
                backend: "gdi".into(),
            }),
            Message::Error {
                code: 401,
                message: "Access is not allowed".into(),
            },
            Message::Input(InputBatch {
                seq: 9,
                sent_ms: 1_764_000_005_000,
                events: vec![
                    InputEvent::MoveAbs { x: 32_000, y: 65_535 },
                    InputEvent::Button {
                        button: MouseButton::Left,
                        down: true,
                    },
                    InputEvent::Wheel { delta: -3 },
                    InputEvent::Key {
                        scan: 0x1e,
                        extended: false,
                        down: true,
                    },
                ],
            }),
            Message::InputAck(InputAck {
                seq: 9,
                applied: 4,
                ts_ms: 1_764_000_005_010,
                error: None,
            }),
            Message::Control(ControlSession {
                active: true,
                mode: ControlMode::Shared,
                layout_hkl: 0x0409_0409,
            }),
            Message::FileOffer(FileOffer {
                id: 11,
                name: "exercise-3.pdf".into(),
                size: 5_242_880,
                sha256: vec![9u8; 32],
            }),
            Message::FileAccept(FileAccept {
                id: 11,
                accepted: true,
                reason: String::new(),
            }),
            Message::FileResume(FileResume {
                id: 11,
                received: 524_288,
            }),
            Message::FileChunk(FileChunk {
                id: 11,
                index: 0,
                crc32: 0x1234_5678,
                data: vec![7u8; 32],
            }),
            Message::FileComplete(FileComplete {
                id: 11,
                sha256: vec![9u8; 32],
            }),
            Message::FileAbort(FileAbort {
                id: 11,
                reason: "not enough disk space".into(),
            }),
            Message::Interactive(InteractiveRequest {
                id: 21,
                kind: InteractiveKind::Poll,
                prompt: "Which protocol belongs to the transport layer?".into(),
                options: vec!["TCP".into(), "UDP".into(), "ICMP".into()],
                anonymous: true,
                sent_ms: 1_764_000_006_000,
                revision: 3,
                closed: false,
            }),
            Message::InteractiveReply(InteractiveReply {
                id: 21,
                kind: InteractiveKind::Poll,
                choice: Some(1),
                text: String::new(),
                ts_ms: 1_764_000_006_120,
            }),
            Message::Ticker(Ticker {
                text: "The quiz starts in 5 minutes".into(),
                revision: 4,
            }),
        ]
    }

    #[test]
    fn interactive_traffic_uses_the_control_channel() {
        assert_eq!(
            Message::Ticker(Ticker {
                text: "x".into(),
                revision: 1
            })
            .channel(),
            crate::Channel::Control
        );
        assert_eq!(InteractiveKind::Quiz.as_str(), "quiz");
        assert!(!InteractiveKind::Understood.label_fa().is_empty());
    }

    #[test]
    fn every_message_roundtrips() {
        for msg in all_messages() {
            let bytes = crate::encode_message(&msg).expect("encode");
            let back = crate::decode_message(&bytes).expect("decode");
            assert_eq!(msg, back, "roundtrip failed for {:?}", msg.kind_fa());
        }
    }

    #[test]
    fn framing_preserves_messages() {
        for msg in all_messages() {
            let payload = crate::encode_message(&msg).unwrap();
            let mut wire = Vec::new();
            crate::encode_frame(msg.channel(), crate::FLAG_ENCRYPTED, &payload, &mut wire).unwrap();
            let mut decoder = crate::FrameDecoder::new();
            decoder.push(&wire);
            let frame = decoder.next_frame().unwrap().unwrap();
            let decoded = crate::decode_message(&frame.payload).unwrap();
            assert_eq!(decoded, msg);
        }
    }

    #[test]
    fn privileged_messages_require_auth() {
        // Only the handshake and the generic error frame may appear in plaintext.
        assert!(!Message::Error { code: 1, message: "x".into() }.requires_authentication());
        assert!(Message::Ping { ts_ms: 1 }.requires_authentication());
        assert!(
            Message::Command(CommandRequest {
                id: 1,
                command: AgentCommand::LockSession
            })
            .requires_authentication()
        );
        assert!(Message::ScreenFrame(ScreenFrame {
            seq: 0,
            width: 1,
            height: 1,
            captured_ms: 0,
            jpeg: vec![],
            backend: "gdi".into()
        })
        .requires_authentication());
    }

    #[test]
    fn input_traffic_uses_the_input_channel() {
        assert_eq!(
            Message::Input(InputBatch {
                seq: 1,
                sent_ms: 0,
                events: Vec::new(),
            })
            .channel(),
            crate::Channel::Input
        );
        assert_eq!(
            Message::Control(ControlSession {
                active: false,
                mode: ControlMode::View,
                layout_hkl: 0,
            })
            .channel(),
            crate::Channel::Control
        );
        assert_eq!(ControlMode::Shared.as_str(), "shared");
        assert!(!ControlMode::Full.label_fa().is_empty());
    }

    #[test]
    fn file_traffic_uses_the_files_channel() {
        for message in [
            Message::FileOffer(FileOffer {
                id: 1,
                name: "a.bin".into(),
                size: 1,
                sha256: vec![0u8; 32],
            }),
            Message::FileChunk(FileChunk {
                id: 1,
                index: 0,
                crc32: 0,
                data: vec![1],
            }),
        ] {
            assert_eq!(message.channel(), crate::Channel::Files);
        }
    }

    #[test]
    fn rejects_corrupt_payload() {
        assert!(crate::decode_message(&[0xff; 3]).is_err());
    }
}
