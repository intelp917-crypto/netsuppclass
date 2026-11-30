//! AEAD session keys and frame sealing.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;

use crate::{Result, SecurityError, SESSION_KEY_INFO};

/// Two independent keys, one per direction.
#[derive(Clone)]
pub struct SessionKeys {
    pub c2s: [u8; 32],
    pub s2c: [u8; 32],
}

impl std::fmt::Debug for SessionKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SessionKeys(<redacted>)")
    }
}

impl SessionKeys {
    /// HKDF-SHA256 over the X25519 shared secret, salted with the handshake
    /// transcript. Because the transcript contains both nonces and both static
    /// public keys, keys are unique per session even if an ephemeral key were
    /// ever reused.
    pub fn derive(shared_secret: &[u8; 32], transcript: &[u8; 32]) -> Self {
        let hk = Hkdf::<Sha256>::new(Some(transcript), shared_secret);
        let mut okm = [0u8; 64];
        hk.expand(SESSION_KEY_INFO, &mut okm)
            .expect("64 bytes is a valid HKDF-SHA256 output length");
        let mut c2s = [0u8; 32];
        let mut s2c = [0u8; 32];
        c2s.copy_from_slice(&okm[..32]);
        s2c.copy_from_slice(&okm[32..]);
        Self { c2s, s2c }
    }

    pub fn zeroize(&mut self) {
        use zeroize::Zeroize;
        self.c2s.zeroize();
        self.s2c.zeroize();
    }
}

/// One direction of an encrypted stream.
pub struct SessionCrypto {
    cipher: ChaCha20Poly1305,
    counter: u64,
    label: &'static str,
}

impl std::fmt::Debug for SessionCrypto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SessionCrypto({}, counter={})", self.label, self.counter)
    }
}

impl SessionCrypto {
    pub fn new(key: [u8; 32], label: &'static str) -> Result<Self> {
        let cipher = ChaCha20Poly1305::new_from_slice(&key)
            .map_err(|e| SecurityError::Crypto(e.to_string()))?;
        Ok(Self {
            cipher,
            counter: 0,
            label,
        })
    }

    pub fn counter(&self) -> u64 {
        self.counter
    }

    fn nonce(counter: u64) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[4..].copy_from_slice(&counter.to_le_bytes());
        nonce
    }

    /// Seal one frame. `aad` binds the frame header (channel + flags) so an
    /// attacker cannot relabel a screen frame as a control frame.
    pub fn seal(&mut self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        let counter = self.counter;
        let next = counter
            .checked_add(1)
            .ok_or_else(|| SecurityError::Crypto("the session counter overflowed".into()))?;
        let nonce = Nonce::from(Self::nonce(counter));
        let sealed = self
            .cipher
            .encrypt(&nonce, Payload {
                msg: plaintext,
                aad,
            })
            .map_err(|_| SecurityError::Crypto("encryption failed".into()))?;
        self.counter = next;
        Ok(sealed)
    }

    /// Open one frame. A counter mismatch (replay or reorder) or a bad tag is a
    /// hard error: the session is torn down rather than continuing with an
    /// unauthenticated stream.
    pub fn open(&mut self, aad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>> {
        let counter = self.counter;
        let nonce = Nonce::from(Self::nonce(counter));
        let opened = self
            .cipher
            .decrypt(&nonce, Payload {
                msg: ciphertext,
                aad,
            })
            .map_err(|_| SecurityError::BadSignature)?;
        self.counter = counter
            .checked_add(1)
            .ok_or_else(|| SecurityError::Crypto("the session counter overflowed".into()))?;
        Ok(opened)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open_roundtrip() {
        let keys = SessionKeys::derive(&[7u8; 32], &[9u8; 32]);
        let mut sender = SessionCrypto::new(keys.c2s, "c2s").unwrap();
        let mut receiver = SessionCrypto::new(keys.c2s, "c2s").unwrap();
        for i in 0..64u8 {
            let sealed = sender.seal(b"hdr", &[i; 32]).unwrap();
            let opened = receiver.open(b"hdr", &sealed).unwrap();
            assert_eq!(opened, vec![i; 32]);
        }
        assert_eq!(sender.counter(), 64);
        assert_eq!(receiver.counter(), 64);
    }

    #[test]
    fn different_directions_use_different_keys() {
        let keys = SessionKeys::derive(&[1u8; 32], &[2u8; 32]);
        assert_ne!(keys.c2s, keys.s2c);
        let mut a = SessionCrypto::new(keys.c2s, "c2s").unwrap();
        let mut b = SessionCrypto::new(keys.s2c, "s2c").unwrap();
        let sealed = a.seal(b"h", b"x").unwrap();
        assert!(b.open(b"h", &sealed).is_err());
    }

    #[test]
    fn rejects_replay_and_reorder() {
        let keys = SessionKeys::derive(&[3u8; 32], &[4u8; 32]);
        let mut sender = SessionCrypto::new(keys.c2s, "c2s").unwrap();
        let mut receiver = SessionCrypto::new(keys.c2s, "c2s").unwrap();
        let first = sender.seal(b"h", b"one").unwrap();
        let _second = sender.seal(b"h", b"two").unwrap();
        assert!(receiver.open(b"h", &first).is_ok());
        // Replaying the first frame fails: the receiver is already at counter 1.
        assert!(receiver.open(b"h", &first).is_err());
    }

    #[test]
    fn aad_mismatch_fails() {
        let keys = SessionKeys::derive(&[5u8; 32], &[6u8; 32]);
        let mut sender = SessionCrypto::new(keys.c2s, "c2s").unwrap();
        let mut receiver = SessionCrypto::new(keys.c2s, "c2s").unwrap();
        let sealed = sender.seal(&[0, 2], b"payload").unwrap();
        assert!(receiver.open(&[0, 3], &sealed).is_err());
    }

    #[test]
    fn truncated_ciphertext_fails() {
        let keys = SessionKeys::derive(&[5u8; 32], &[6u8; 32]);
        let mut sender = SessionCrypto::new(keys.c2s, "c2s").unwrap();
        let mut receiver = SessionCrypto::new(keys.c2s, "c2s").unwrap();
        let sealed = sender.seal(b"", b"payload").unwrap();
        assert!(receiver.open(b"", &sealed[..4]).is_err());
    }
}
