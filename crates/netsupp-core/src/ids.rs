//! A stable device id: 128 bits written as 32 lowercase hex characters.
//!
//! The id is derived from the machine itself (see `netsupp-crypto`), so the same
//! computer keeps the same id across a restart, a reinstall and a Deep Freeze
//! restore. Every log line, every announcement and every stored record uses this
//! one type, so no two spellings of the same device can appear.

use std::fmt;
use std::str::FromStr;

/// A 128-bit device id, written as 32 lowercase hex characters.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId([u8; 16]);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IdError {
    #[error("a device id is exactly 32 hexadecimal characters, got {0}")]
    Length(usize),
    #[error("a device id contains a character that is not hexadecimal")]
    Digit,
}

impl DeviceId {
    pub const BYTES: usize = 16;
    pub const HEX_LEN: usize = 32;

    pub const fn from_bytes(bytes: [u8; Self::BYTES]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; Self::BYTES] {
        &self.0
    }

    /// Parse the canonical lowercase hex form written by [`DeviceId::to_hex`].
    ///
    /// Uppercase is rejected on purpose: one id must have exactly one spelling,
    /// otherwise the same device could be stored twice.
    pub fn parse_hex(text: &str) -> Result<Self, IdError> {
        if text.len() != Self::HEX_LEN {
            return Err(IdError::Length(text.len()));
        }
        let mut bytes = [0u8; Self::BYTES];
        for (index, pair) in text.as_bytes().chunks_exact(2).enumerate() {
            let high = hex_value(pair[0]).ok_or(IdError::Digit)?;
            let low = hex_value(pair[1]).ok_or(IdError::Digit)?;
            bytes[index] = high << 4 | low;
        }
        Ok(Self(bytes))
    }

    pub fn to_hex(self) -> String {
        let mut out = String::with_capacity(Self::HEX_LEN);
        for byte in self.0 {
            out.push(char::from_digit((byte >> 4) as u32, 16).expect("a nibble is a hex digit"));
            out.push(char::from_digit((byte & 0x0f) as u32, 16).expect("a nibble is a hex digit"));
        }
        out
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceId({})", self.to_hex())
    }
}

impl FromStr for DeviceId {
    type Err = IdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        let id = DeviceId::from_bytes([
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ]);
        let text = id.to_hex();
        assert_eq!(text, "00112233445566778899aabbccddeeff");
        assert_eq!(DeviceId::parse_hex(&text), Ok(id));
        assert_eq!(format!("{id}"), text);
    }

    #[test]
    fn a_short_id_is_refused() {
        assert_eq!(DeviceId::parse_hex("00"), Err(IdError::Length(2)));
    }

    #[test]
    fn uppercase_and_non_hex_are_refused() {
        assert_eq!(
            DeviceId::parse_hex("00112233445566778899aabbccddeeFF"),
            Err(IdError::Digit)
        );
        assert_eq!(
            DeviceId::parse_hex("zz112233445566778899aabbccddeeff"),
            Err(IdError::Digit)
        );
    }
}
