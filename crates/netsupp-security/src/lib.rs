//! Cryptography and trust primitives.
//!
//! # Why not TLS/rustls?
//!
//! A classroom LAN is usually an isolated network with no PKI, no DNS and no
//! internet access. Certificates would have to be self-signed and installed by
//! hand on every lab machine, which is exactly the kind of operational burden
//! that gets bypassed in practice. Instead the product uses a *mutual*,
//! certificate-free authenticated key exchange:
//!
//! 1. Both sides have a long-term Ed25519 identity generated on first run.
//! 2. A one-time six-character enrollment code bootstraps trust (it is a shared
//!    secret proving *both* sides know it — see [`enrollment_proof`]).
//! 3. After enrollment each side pins the other's public key; the code is no
//!    longer needed and is never reused for control.
//! 4. Ephemeral X25519 keys are exchanged inside the signed transcript and
//!    HKDF-SHA256 derives two independent ChaCha20-Poly1305 keys, one per
//!    direction. Frames are AEAD-sealed with a monotonic counter nonce, which
//!    makes replay and reordering detectable by construction on an ordered TCP
//!    stream.
//!
//! This is a reduced Noise `XX`-style pattern with static identities. The design
//! and its threat model are documented in `docs/SECURITY_MODEL.md`. rustls/TLS
//! remains a supported alternative for institutions that already run an internal
//! CA; the transport is isolated behind `netsupp-network`.

pub mod identity;
pub mod keystore;
pub mod ratelimit;
pub mod session;

pub use identity::{Identity, Role, enrollment_proof, verify_enrollment};
pub use keystore::Keystore;
pub use ratelimit::FailureLimiter;
pub use session::{SessionCrypto, SessionKeys};

use sha2::{Digest, Sha256};

use netsupp_core::DeviceId;

#[derive(Debug, thiserror::Error)]
pub enum SecurityError {
    #[error("خطای رمزنگاری: {0}")]
    Crypto(String),
    #[error("امضای دیجیتال نامعتبر است")]
    BadSignature,
    #[error("کلید عمومی نامعتبر است")]
    BadPublicKey,
    #[error("شناسه دستگاه نامعتبر است")]
    BadIdentity,
    #[error("خطای ذخیره‌سازی امن: {0}")]
    Store(String),
    #[error("خطای ورودی/خروجی: {0}")]
    Io(#[from] std::io::Error),
    #[error("قفل داده خراب است یا با این کاربر قابل بازگشایی نیست")]
    UnprotectFailed,
}

pub type Result<T> = std::result::Result<T, SecurityError>;

/// Domain separator so a signature made for the handshake can never be replayed
/// as a signature over application data.
pub const TRANSCRIPT_DOMAIN: &[u8] = b"NETSUPP-HS1";
pub const SESSION_KEY_INFO: &[u8] = b"netsupp-session-keys-v1";

/// Handshake transcript accumulator.
///
/// The transcript hashes the exact serialized bytes of `Hello` and `HelloAck`
/// plus both ephemeral public keys, so any modification by an on-path attacker
/// invalidates both signatures.
#[derive(Debug)]
pub struct Transcript {
    hasher: Sha256,
}

impl Default for Transcript {
    fn default() -> Self {
        Self::new()
    }
}

impl Transcript {
    pub fn new() -> Self {
        let mut hasher = Sha256::new();
        hasher.update(TRANSCRIPT_DOMAIN);
        Self { hasher }
    }

    pub fn absorb(mut self, bytes: &[u8]) -> Self {
        // Length-prefixed so "ab"+"c" and "a"+"bc" cannot collide.
        self.hasher.update((bytes.len() as u32).to_le_bytes());
        self.hasher.update(bytes);
        self
    }

    pub fn finish(self) -> [u8; 32] {
        let digest = self.hasher.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest);
        out
    }
}

/// Pin store used by the handshake to decide whether a peer is already trusted.
///
/// The trait is deliberately synchronous and small so the agent can back it with
/// a JSON file and the console with SQLite, without either depending on the
/// other's storage code.
pub trait TrustStore: Send + Sync {
    /// Agent side: the pinned console public key, if any.
    fn console_public_key(&self) -> Option<Vec<u8>>;
    /// Console side: the pinned public key for a device, if any.
    fn agent_public_key(&self, device: &DeviceId) -> Option<Vec<u8>>;
    /// Console side: may this device be controlled at all?
    fn is_authorized(&self, device: &DeviceId) -> bool;
    /// Console side: record a newly enrolled device key.
    fn pin_agent(&self, device: &DeviceId, public_key: &[u8]) -> std::result::Result<(), String>;
    /// Agent side: record the console key.
    fn pin_console(&self, public_key: &[u8]) -> std::result::Result<(), String>;
    /// The current enrollment code, when enrollment is open.
    fn enrollment_code(&self) -> Option<String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_is_order_sensitive_and_length_prefixed() {
        let a = Transcript::new().absorb(b"ab").absorb(b"c").finish();
        let b = Transcript::new().absorb(b"a").absorb(b"bc").finish();
        assert_ne!(a, b);
    }

    #[test]
    fn transcript_is_domain_separated() {
        let t = Transcript::new().absorb(b"x").finish();
        let mut hasher = Sha256::new();
        hasher.update(b"x");
        let raw: [u8; 32] = hasher.finalize().into();
        assert_ne!(t, raw);
    }
}
