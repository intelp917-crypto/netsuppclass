//! An Ed25519 identity and the device id derived from it.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use netsupp_core::DeviceId;
use sha2::{Digest, Sha256};
use thiserror::Error;

/// A seed is exactly 32 bytes: the long-term identity of one computer.
pub type Seed = [u8; 32];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum IdentityError {
    #[error("the system random generator failed: {0}")]
    Random(String),
    #[error("the stored key is not a valid Ed25519 public key")]
    PublicKey,
    #[error("the signature is not 64 bytes")]
    Signature,
}

#[derive(Debug, Clone)]
pub struct Identity {
    key: SigningKey,
}

impl Identity {
    /// Rebuild the identity from a seed that was stored earlier.
    pub fn from_seed(seed: &Seed) -> Self {
        Self {
            key: SigningKey::from_bytes(seed),
        }
    }

    /// A fresh identity. The caller must store the seed before it is lost,
    /// otherwise the computer gets a second id after the next restart.
    pub fn generate() -> Result<Self, IdentityError> {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(|err| IdentityError::Random(err.to_string()))?;
        Ok(Self::from_seed(&seed))
    }

    /// The seed to store. A secret: it must never be written to the log.
    pub fn seed(&self) -> Seed {
        self.key.to_bytes()
    }

    pub fn public(&self) -> [u8; 32] {
        *self.key.verifying_key().as_bytes()
    }

    /// The id the network knows this computer by: the first 16 bytes of the
    /// SHA-256 of the public key, so anybody holding the public key agrees.
    pub fn device_id(&self) -> DeviceId {
        Self::device_id_for(self.key.verifying_key().as_bytes())
    }

    /// The id for a public key, so a verifier can check that a claimed id
    /// really belongs to the key that signed the message.
    pub fn device_id_for(public: &[u8; 32]) -> DeviceId {
        let digest = Sha256::digest(public);
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        DeviceId::from_bytes(bytes)
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.key.sign(message).to_bytes()
    }

    /// Check a signature against the public key the caller trusts. Only the
    /// pinned key is ever passed here, never a key that arrived with the
    /// message it is checking.
    pub fn verify(
        public: &[u8; 32],
        message: &[u8],
        signature: &[u8; 64],
    ) -> Result<(), IdentityError> {
        let key = VerifyingKey::from_bytes(public).map_err(|_| IdentityError::PublicKey)?;
        let signature = Signature::from_bytes(signature);
        key.verify_strict(message, &signature)
            .map_err(|_| IdentityError::Signature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: Seed = [7u8; 32];

    #[test]
    fn the_same_seed_gives_the_same_id() {
        let first = Identity::from_seed(&SEED);
        let second = Identity::from_seed(&SEED);
        assert_eq!(first.device_id(), second.device_id());
        assert_eq!(first.public(), second.public());
        assert_eq!(first.seed(), SEED);
    }

    #[test]
    fn two_seeds_give_two_ids() {
        let first = Identity::from_seed(&[1u8; 32]);
        let second = Identity::from_seed(&[2u8; 32]);
        assert_ne!(first.device_id(), second.device_id());
    }

    #[test]
    fn a_signature_verifies_against_its_own_key() {
        let identity = Identity::from_seed(&SEED);
        let message = b"netSupp enrollment";
        let signature = identity.sign(message);
        assert_eq!(
            Identity::verify(&identity.public(), message, &signature),
            Ok(())
        );
    }

    #[test]
    fn a_changed_message_and_a_changed_key_are_refused() {
        let identity = Identity::from_seed(&SEED);
        let other = Identity::from_seed(&[9u8; 32]);
        let message = b"netSupp enrollment";
        let signature = identity.sign(message);
        assert!(Identity::verify(&identity.public(), b"other", &signature).is_err());
        assert!(Identity::verify(&other.public(), message, &signature).is_err());
    }

    #[test]
    fn a_generated_identity_signs_and_verifies() {
        let identity = Identity::generate().expect("the system random generator");
        let signature = identity.sign(b"hello");
        assert_eq!(
            Identity::verify(&identity.public(), b"hello", &signature),
            Ok(())
        );
        assert_ne!(identity.seed(), [0u8; 32]);
    }

    #[test]
    fn the_id_of_a_public_key_matches_the_identity_id() {
        let identity = Identity::from_seed(&SEED);
        assert_eq!(
            Identity::device_id_for(&identity.public()),
            identity.device_id()
        );
    }
}
