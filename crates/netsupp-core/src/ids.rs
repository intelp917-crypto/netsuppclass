//! Persistent device and classroom identities.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// A 128-bit device identity.
///
/// The identity is generated once per installation from the OS CSPRNG and
/// stored next to the device key pair. It is *not* derived from hardware
/// serial numbers: hardware can be replaced, virtual machines can be cloned,
/// and a machine identifier must never be a stable cross-site tracking handle.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeviceId([u8; 16]);

impl DeviceId {
    pub const LEN: usize = 16;
    /// All-zero id, used as "none" in protocols that need an explicit empty slot.
    pub const ZERO: DeviceId = DeviceId([0u8; 16]);

    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn generate() -> Result<Self, CoreError> {
        let mut buf = [0u8; 16];
        getrandom::fill(&mut buf).map_err(|e| CoreError::Random(e.to_string()))?;
        // Version/variant bits are not meaningful here, but clearing the high
        // bit keeps ids printable and avoids signed-64 truncation surprises.
        buf[0] &= 0x7f;
        Ok(Self(buf))
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    pub fn is_zero(&self) -> bool {
        self.0 == [0u8; 16]
    }

    pub fn to_hex(self) -> String {
        let mut out = String::with_capacity(32);
        for byte in self.0 {
            out.push(char::from_digit((byte >> 4) as u32, 16).unwrap_or('0'));
            out.push(char::from_digit((byte & 0x0f) as u32, 16).unwrap_or('0'));
        }
        out
    }

    /// Short form used in the UI: first 8 hex characters, still unambiguous
    /// for classroom-sized populations.
    pub fn short_hex(self) -> String {
        let full = self.to_hex();
        full[..8].to_string()
    }

    pub fn from_hex(text: &str) -> Result<Self, CoreError> {
        let text = text.trim();
        if text.len() != 32 {
            return Err(CoreError::InvalidId(text.to_string()));
        }
        let mut bytes = [0u8; 16];
        for (i, chunk) in text.as_bytes().chunks(2).enumerate() {
            let hi = (chunk[0] as char)
                .to_digit(16)
                .ok_or_else(|| CoreError::InvalidId(text.to_string()))?;
            let lo = (chunk[1] as char)
                .to_digit(16)
                .ok_or_else(|| CoreError::InvalidId(text.to_string()))?;
            bytes[i] = ((hi << 4) | lo) as u8;
        }
        Ok(Self(bytes))
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceId({})", self.short_hex())
    }
}

impl FromStr for DeviceId {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_hex(s)
    }
}

/// Classroom identity. Classrooms are local to a teacher console installation,
/// so a 64-bit random value is ample and keeps records compact.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ClassroomId(u64);

impl ClassroomId {
    pub fn generate() -> Result<Self, CoreError> {
        let mut buf = [0u8; 8];
        getrandom::fill(&mut buf).map_err(|e| CoreError::Random(e.to_string()))?;
        Ok(Self(u64::from_le_bytes(buf) >> 1))
    }

    pub const fn from_raw(value: u64) -> Self {
        Self(value)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ClassroomId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::Debug for ClassroomId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ClassroomId({})", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let id = DeviceId::from_bytes([
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x10, 0x32, 0x54, 0x76, 0x98, 0xba,
            0xdc, 0xfe,
        ]);
        assert_eq!(id.to_hex(), "0123456789abcdef1032547698badcfe");
        assert_eq!(DeviceId::from_hex(&id.to_hex()).unwrap(), id);
        assert_eq!(id.short_hex(), "01234567");
    }

    #[test]
    fn rejects_bad_hex() {
        assert!(DeviceId::from_hex("zz").is_err());
        assert!(DeviceId::from_hex("").is_err());
    }

    #[test]
    fn generated_ids_are_unique_and_non_zero() {
        let a = DeviceId::generate().unwrap();
        let b = DeviceId::generate().unwrap();
        assert_ne!(a, b);
        assert!(!a.is_zero());
    }
}
