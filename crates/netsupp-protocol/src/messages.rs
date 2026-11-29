//! Message definitions (protocol version 1).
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
            Message::Inventory(_) => crate::Channel::Bulk,
            _ => crate::Channel::Control,
        }
    }

    /// Short Persian description used in logs and the audit trail.
    pub fn kind_fa(&self) -> &'static str {
        match self {
            Message::Hello(_) => "درخواست اتصال",
            Message::HelloAck(_) => "پاسخ اتصال",
            Message::Enroll(_) => "درخواست ثبت دستگاه",
            Message::EnrollAck { .. } => "نتیجه ثبت دستگاه",
            Message::Auth(_) => "احراز هویت",
            Message::AuthOk(_) => "تأیید احراز هویت",
            Message::AuthFail { .. } => "شکست احراز هویت",
            Message::Ping { .. } => "درخواست پاسخ‌دهی",
            Message::Pong { .. } => "پاسخ پاسخ‌دهی",
            Message::Health(_) => "گزارش سلامت",
            Message::Inventory(_) => "گزارش سخت‌افزار",
            Message::Command(_) => "فرمان مدیریتی",
            Message::CommandResult(_) => "نتیجه فرمان",
            Message::Chat(_) => "پیام",
            Message::Notice { .. } => "اعلان",
            Message::Broadcast(_) => "پخش صفحه استاد",
            Message::ScreenFrame(_) => "تصویر صفحه",
            Message::Error { .. } => "خطا",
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
                protocol_version: 1,
                device_id: device,
                display_name: "آزمایشگاه ۱ — رایانه ۱۲".into(),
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
                protocol_version: 1,
                console_id: device,
                display_name: "کنسول استاد".into(),
                nonce: [3u8; 32],
                public_key: vec![4u8; 32],
                enrollment_required: true,
                server_time_unix: 1_764_000_000,
                min_protocol: 1,
                max_protocol: 1,
            }),
            Message::Enroll(EnrollProof { proof: vec![9u8; 32] }),
            Message::EnrollAck {
                granted: true,
                reason: "ثبت شد".into(),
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
                reason: "کد ثبت نامعتبر است".into(),
            },
            Message::Ping { ts_ms: 10 },
            Message::Pong { ts_ms: 11 },
            Message::Health(HealthReport {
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
            }),
            Message::Command(CommandRequest {
                id: 7,
                command: AgentCommand::ShowMessage {
                    title: "پیام استاد".into(),
                    body: "لطفاً تمرین ۳ را باز کنید".into(),
                    timeout_secs: 20,
                },
            }),
            Message::CommandResult(CommandResult {
                id: 7,
                ok: true,
                detail: "انجام شد".into(),
            }),
            Message::Chat(ChatMessage {
                id: 3,
                from: "استاد".into(),
                text: "سلام".into(),
                ts_unix: 1_764_000_003,
            }),
            Message::Notice {
                level: NoticeLevel::Warning,
                text: "آزمون تا ۵ دقیقه دیگر آغاز می‌شود".into(),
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
                message: "دسترسی مجاز نیست".into(),
            },
        ]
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
    fn rejects_corrupt_payload() {
        assert!(crate::decode_message(&[0xff; 3]).is_err());
    }
}
