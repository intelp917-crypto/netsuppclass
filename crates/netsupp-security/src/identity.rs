//! Device identity: Ed25519 key pair plus a persistent 128-bit device id.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hmac::{Hmac, Mac};
use sha2::Sha256;

use netsupp_core::DeviceId;

use crate::{Result, SecurityError, TRANSCRIPT_DOMAIN};

type HmacSha256 = Hmac<Sha256>;

/// Which side of the connection a signature belongs to. Mixed into the signed
/// payload so an agent signature can never be replayed as a console signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Agent,
    Console,
}

impl Role {
    fn tag(self) -> &'static [u8] {
        match self {
            Role::Agent => b"agent",
            Role::Console => b"console",
        }
    }
}

/// Long-term identity of an agent or console installation.
pub struct Identity {
    signing: SigningKey,
    device_id: DeviceId,
}

impl Identity {
    pub fn generate() -> Result<Self> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|e| SecurityError::Crypto(e.to_string()))?;
        let device_id = DeviceId::generate().map_err(|e| SecurityError::Crypto(e.to_string()))?;
        Ok(Self {
            signing: SigningKey::from_bytes(&seed),
            device_id,
        })
    }

    /// Deterministic identity for a machine whose local files can be restored
    /// away by a frozen disk image.
    ///
    /// Both the signing seed and the device id are SHA-256 derivations of a
    /// machine fingerprint, so the same computer presents the same key and the
    /// same device id on every boot, with nothing stored that a reboot could
    /// erase. See `netsupp_windows_compat::machine` for the fingerprint and
    /// `docs/DEEPFREEZE.md` for what this trades away.
    pub fn machine(fingerprint: &[u8]) -> Self {
        let seed = digest(b"netsupp-agent-seed-v1", fingerprint);
        let mut id_input = Vec::with_capacity(24 + seed.len());
        id_input.extend_from_slice(b"netsupp-agent-id-v1");
        id_input.extend_from_slice(&seed);
        let id = digest(b"", &id_input);
        let mut device = [0u8; 16];
        device.copy_from_slice(&id[..16]);
        Self::from_seed(seed, DeviceId::from_bytes(device))
    }

    pub fn from_seed(seed: [u8; 32], device_id: DeviceId) -> Self {
        Self {
            signing: SigningKey::from_bytes(&seed),
            device_id,
        }
    }

    /// Serialized form: 32-byte seed followed by 16-byte device id.
    pub fn export(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        out.extend_from_slice(&self.signing.to_bytes());
        out.extend_from_slice(self.device_id.as_bytes());
        out
    }

    pub fn import(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != 48 {
            return Err(SecurityError::BadIdentity);
        }
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&bytes[..32]);
        let mut id = [0u8; 16];
        id.copy_from_slice(&bytes[32..]);
        Ok(Self::from_seed(seed, DeviceId::from_bytes(id)))
    }

    pub fn device_id(&self) -> DeviceId {
        self.device_id
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }

    pub fn verifying_key(&self) -> VerifyingKey {
        self.signing.verifying_key()
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }

    /// Sign a handshake transcript for the given role.
    pub fn sign_transcript(&self, transcript: &[u8; 32], role: Role) -> [u8; 64] {
        let mut payload = Vec::with_capacity(32 + 8);
        payload.extend_from_slice(TRANSCRIPT_DOMAIN);
        payload.extend_from_slice(transcript);
        payload.extend_from_slice(role.tag());
        self.sign(&payload)
    }
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity")
            .field("device_id", &self.device_id.short_hex())
            .field("public_key", &hex(&self.public_key_bytes()))
            .finish()
    }
}

fn digest(domain: &[u8], data: &[u8]) -> [u8; 32] {
    use sha2::Digest as _;
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.update(data);
    hasher.finalize().into()
}

/// Verify a role-tagged transcript signature against a raw 32-byte public key.
pub fn verify_transcript(
    public_key: &[u8],
    transcript: &[u8; 32],
    role: Role,
    signature: &[u8],
) -> bool {
    let Ok(key_bytes) = <[u8; 32]>::try_from(public_key) else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_bytes(&key_bytes) else {
        return false;
    };
    let Ok(sig_bytes) = <[u8; 64]>::try_from(signature) else {
        return false;
    };
    let signature = Signature::from_bytes(&sig_bytes);
    let mut payload = Vec::with_capacity(32 + 8);
    payload.extend_from_slice(TRANSCRIPT_DOMAIN);
    payload.extend_from_slice(transcript);
    payload.extend_from_slice(role.tag());
    key.verify(&payload, &signature).is_ok()
}

/// Verify any detached signature (used by the update-signature checks).
pub fn verify_detached(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(key_bytes) = <[u8; 32]>::try_from(public_key) else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_bytes(&key_bytes) else {
        return false;
    };
    let Ok(sig_bytes) = <[u8; 64]>::try_from(signature) else {
        return false;
    };
    key.verify(message, &Signature::from_bytes(&sig_bytes)).is_ok()
}

/// HMAC proof that the sender knows the enrollment code, bound to the transcript
/// and to the sender's role. Constant-time comparison is used on verification.
pub fn enrollment_proof(code: &str, transcript: &[u8; 32], role: Role) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(normalize_code(code).as_bytes())
        .expect("HMAC accepts any key length");
    mac.update(TRANSCRIPT_DOMAIN);
    mac.update(b"enroll");
    mac.update(transcript);
    mac.update(role.tag());
    let out = mac.finalize().into_bytes();
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&out);
    bytes
}

pub fn verify_enrollment(
    code: &str,
    transcript: &[u8; 32],
    role: Role,
    proof: &[u8],
) -> bool {
    if proof.len() != 32 {
        return false;
    }
    let expected = enrollment_proof(code, transcript, role);
    constant_time_eq(&expected, proof)
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Normalize an enrollment code: uppercase, strip separators and spaces.
/// Crockford-style alphabet excludes `I`, `L`, `O`, `U` so a code read aloud in
/// a classroom cannot be mistyped.
pub fn normalize_code(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

pub const CODE_ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Generate a six-character enrollment code from the OS CSPRNG.
pub fn generate_code() -> Result<String> {
    let mut raw = [0u8; 6];
    getrandom::fill(&mut raw).map_err(|e| SecurityError::Crypto(e.to_string()))?;
    Ok(raw
        .iter()
        .map(|b| CODE_ALPHABET[(*b as usize) % CODE_ALPHABET.len()] as char)
        .collect())
}

pub fn is_valid_code(code: &str) -> bool {
    let normalized = normalize_code(code);
    normalized.len() == 6
        && normalized
            .bytes()
            .all(|b| CODE_ALPHABET.contains(&b))
}

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit((byte >> 4) as u32, 16).unwrap_or('0'));
        out.push(char::from_digit((byte & 0x0f) as u32, 16).unwrap_or('0'));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_identity_survives_a_wipe() {
        let first = Identity::machine(b"guid-1|LAB-01");
        let second = Identity::machine(b"guid-1|LAB-01");
        assert_eq!(first.device_id(), second.device_id());
        assert_eq!(first.public_key_bytes(), second.public_key_bytes());
        assert_ne!(
            first.public_key_bytes(),
            Identity::machine(b"guid-2|LAB-01").public_key_bytes()
        );
    }
    use crate::Transcript;

    fn transcript() -> [u8; 32] {
        Transcript::new().absorb(b"hello").absorb(b"world").finish()
    }

    #[test]
    fn signs_and_verifies_transcript() {
        let id = Identity::generate().unwrap();
        let t = transcript();
        let sig = id.sign_transcript(&t, Role::Agent);
        assert!(verify_transcript(&id.public_key_bytes(), &t, Role::Agent, &sig));
    }

    #[test]
    fn role_separation_prevents_cross_use() {
        let id = Identity::generate().unwrap();
        let t = transcript();
        let sig = id.sign_transcript(&t, Role::Console);
        assert!(!verify_transcript(&id.public_key_bytes(), &t, Role::Agent, &sig));
    }

    #[test]
    fn rejects_tampered_transcript_and_signature() {
        let id = Identity::generate().unwrap();
        let t = transcript();
        let mut sig = id.sign_transcript(&t, Role::Agent);
        let other = Transcript::new().absorb(b"hello").absorb(b"worle").finish();
        assert!(!verify_transcript(&id.public_key_bytes(), &other, Role::Agent, &sig));
        sig[0] ^= 0xff;
        assert!(!verify_transcript(&id.public_key_bytes(), &t, Role::Agent, &sig));
        assert!(!verify_transcript(&[0u8; 31], &t, Role::Agent, &sig));
    }

    #[test]
    fn enrollment_proof_is_code_and_role_bound() {
        let t = transcript();
        let proof = enrollment_proof("ABC123", &t, Role::Agent);
        assert!(verify_enrollment("ABC123", &t, Role::Agent, &proof));
        assert!(verify_enrollment("abc-123", &t, Role::Agent, &proof));
        assert!(!verify_enrollment("ABC124", &t, Role::Agent, &proof));
        assert!(!verify_enrollment("ABC123", &t, Role::Console, &proof));
        assert!(!verify_enrollment("ABC123", &t, Role::Agent, &proof[..31]));
    }

    #[test]
    fn identity_export_import_roundtrip() {
        let id = Identity::generate().unwrap();
        let bytes = id.export();
        let back = Identity::import(&bytes).unwrap();
        assert_eq!(back.device_id(), id.device_id());
        assert_eq!(back.public_key_bytes(), id.public_key_bytes());
        assert!(Identity::import(&bytes[..47]).is_err());
    }

    #[test]
    fn codes_are_valid_and_unambiguous() {
        for _ in 0..200 {
            let code = generate_code().unwrap();
            assert_eq!(code.len(), 6);
            assert!(is_valid_code(&code));
            assert!(!code.chars().any(|c| "ILOU".contains(c)));
        }
        assert!(!is_valid_code("ABC"));
        assert!(!is_valid_code("ABC12I"));
    }

    #[test]
    fn detached_verification() {
        let id = Identity::generate().unwrap();
        let msg = b"update-package-v1";
        let sig = id.sign(msg);
        assert!(verify_detached(&id.public_key_bytes(), msg, &sig));
        assert!(!verify_detached(&id.public_key_bytes(), b"other", &sig));
    }
}
