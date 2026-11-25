//! Session transport: authenticated, encrypted, prioritised message streams.
//!
//! # Layering
//!
//! ```text
//!  app (agent / console)
//!   │  Message (protocol)
//!   ▼
//!  Session            priority queues, heartbeat, backpressure
//!   │  Frame (channel + flags + payload)
//!   ▼
//!  SessionCrypto      ChaCha20-Poly1305, counter nonce, header as AAD
//!   │
//!   ▼
//!  TCP (NODELAY)      ordered, reliable
//! ```
//!
//! The handshake ([`handshake`]) runs in the clear but is authenticated end to
//! end: both sides sign the transcript, so every byte of the clear-text exchange
//! is protected against modification even though it is not confidential.
//!
//! # Priorities
//!
//! Each direction has four bounded queues. The writer task uses a biased select,
//! so authentication/control frames always win over screen frames, which win
//! over bulk traffic. Screen and bulk queues are *droppable*: when a slow link
//! cannot keep up, the newest frame is dropped rather than queueing megabytes of
//! stale pixels. A file transfer therefore cannot make remote control unusable.
//!
//! # Failure behaviour
//!
//! Anything unexpected — a bad AEAD tag, a frame that fails to decode, an idle
//! timeout, a protocol version mismatch — tears down the session. The app above
//! reconnects with exponential backoff (see [`ReconnectPolicy`]).

pub mod handshake;
pub mod session;

pub use handshake::{accept, connect, Established, Peer};
pub use session::{ReconnectPolicy, Session};

use netsupp_protocol::ProtocolError;
use netsupp_security::SecurityError;

#[derive(Debug, thiserror::Error)]
pub enum NetworkError {
    #[error("خطای شبکه: {0}")]
    Io(#[from] std::io::Error),
    #[error("خطای پروتکل: {0}")]
    Protocol(#[from] ProtocolError),
    #[error("خطای امنیتی: {0}")]
    Security(#[from] SecurityError),
    #[error("احراز هویت ناموفق بود: {0}")]
    HandshakeRejected(String),
    #[error("دستگاه هنوز ثبت نشده است؛ کد ثبت را در کنسول وارد کنید")]
    EnrollmentRequired,
    #[error("کد ثبت نامعتبر است")]
    BadEnrollmentCode,
    #[error("کلید عمومی دستگاه با کلید ثبت‌شده مطابقت ندارد")]
    TrustMismatch,
    #[error("نسخه پروتکل پشتیبانی نمی‌شود (دستگاه: {peer})")]
    VersionMismatch { peer: u16 },
    #[error("نشست بسته شده است")]
    Closed,
    #[error("مهلت زمانی به پایان رسید")]
    Timeout,
}

pub type Result<T> = std::result::Result<T, NetworkError>;

pub fn now_unix() -> i64 {
    netsupp_core::jalali::unix_seconds_now()
}
