//! The announcement one computer broadcasts so the others can find it without
//! typing an address.
//!
//! The packet is small and fixed: `NS2D`, the device id, the control port, the
//! optional role and a short display name, so every datagram fits in one UDP
//! packet and a reader never buffers more than it agreed to.

use std::time::Duration;

use netsupp_core::{DeviceId, Role};
use netsupp_crypto::Identity;
use thiserror::Error;

pub const MAGIC: [u8; 4] = *b"NS2D";
pub const DISCOVERY_PORT: u16 = 47821;

/// A peer that stops announcing for this long is gone from the table.
pub const ANNOUNCE_TTL: Duration = Duration::from_secs(20);

/// The largest display name (bytes, not characters) one packet carries.
pub const MAX_NAME: usize = 64;

const ROLE_NONE: u8 = 0;
const ROLE_TEACHER: u8 = 1;
const ROLE_STUDENT: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announce {
    pub device: DeviceId,
    pub control_port: u16,
    /// `None` until the computer chose its role on its first run.
    pub role: Option<Role>,
    pub display_name: String,
    pub public_key: [u8; 32],
    pub signature: [u8; 64],
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DiscoveryError {
    #[error("the announcement is shorter than its fixed part")]
    Truncated,
    #[error("the announcement does not start with the NetSupp discovery magic")]
    Magic,
    #[error("the display name is over the {MAX_NAME}-byte limit")]
    TooLong,
    #[error("the display name is not valid UTF-8")]
    Utf8,
    #[error("the role byte {0} is unknown")]
    Role(u8),
}

impl Announce {
    /// Build an announcement and sign every field that a receiver acts on.
    pub fn signed(
        identity: &Identity,
        control_port: u16,
        role: Option<Role>,
        display_name: String,
    ) -> Self {
        let mut announce = Self {
            device: identity.device_id(),
            control_port,
            role,
            display_name,
            public_key: identity.public(),
            signature: [0u8; 64],
        };
        announce.signature = identity.sign(&announce.payload());
        announce
    }

    fn role_byte(&self) -> u8 {
        match self.role {
            None => ROLE_NONE,
            Some(Role::Teacher) => ROLE_TEACHER,
            Some(Role::Student) => ROLE_STUDENT,
        }
    }

    fn payload(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + DeviceId::BYTES + 2 + 1 + 1 + self.display_name.len());
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(self.device.as_bytes());
        out.extend_from_slice(&self.control_port.to_be_bytes());
        out.push(self.role_byte());
        out.push(self.display_name.len() as u8);
        out.extend_from_slice(self.display_name.as_bytes());
        out
    }

    /// True only when the key derives the claimed id and the signature covers
    /// the packet. A receiver must check this before acting on the packet.
    pub fn verify(&self) -> bool {
        Identity::device_id_for(&self.public_key) == self.device
            && Identity::verify(&self.public_key, &self.payload(), &self.signature).is_ok()
    }

    pub fn encode(&self) -> Result<Vec<u8>, DiscoveryError> {
        if self.display_name.len() > MAX_NAME {
            return Err(DiscoveryError::TooLong);
        }
        let mut out =
            Vec::with_capacity(4 + DeviceId::BYTES + 2 + 1 + 1 + self.display_name.len() + 32 + 64);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(self.device.as_bytes());
        out.extend_from_slice(&self.control_port.to_be_bytes());
        out.push(self.role_byte());
        out.push(self.display_name.len() as u8);
        out.extend_from_slice(self.display_name.as_bytes());
        out.extend_from_slice(&self.public_key);
        out.extend_from_slice(&self.signature);
        Ok(out)
    }

    pub fn decode(input: &[u8]) -> Result<Self, DiscoveryError> {
        const FIXED: usize = 4 + DeviceId::BYTES + 2 + 1 + 1 + 32 + 64;
        if input.len() < FIXED {
            return Err(DiscoveryError::Truncated);
        }
        if input[0..4] != MAGIC {
            return Err(DiscoveryError::Magic);
        }
        let mut device = [0u8; DeviceId::BYTES];
        device.copy_from_slice(&input[4..4 + DeviceId::BYTES]);
        let port_at = 4 + DeviceId::BYTES;
        let control_port = u16::from_be_bytes([input[port_at], input[port_at + 1]]);
        let role_at = port_at + 2;
        let role = match input[role_at] {
            ROLE_NONE => None,
            ROLE_TEACHER => Some(Role::Teacher),
            ROLE_STUDENT => Some(Role::Student),
            other => return Err(DiscoveryError::Role(other)),
        };
        let len_at = role_at + 1;
        let name_len = input[len_at] as usize;
        if name_len > MAX_NAME {
            return Err(DiscoveryError::TooLong);
        }
        let name_end = len_at + 1 + name_len;
        if input.len() < name_end {
            return Err(DiscoveryError::Truncated);
        }
        let display_name = std::str::from_utf8(&input[len_at + 1..name_end])
            .map_err(|_| DiscoveryError::Utf8)?
            .to_string();
        let key_at = name_end;
        let signature_at = key_at + 32;
        if input.len() < signature_at + 64 {
            return Err(DiscoveryError::Truncated);
        }
        let mut public_key = [0u8; 32];
        public_key.copy_from_slice(&input[key_at..signature_at]);
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&input[signature_at..signature_at + 64]);
        Ok(Self {
            device: DeviceId::from_bytes(device),
            control_port,
            role,
            display_name,
            public_key,
            signature,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet() -> Announce {
        Announce {
            device: DeviceId::from_bytes([3u8; 16]),
            control_port: 47822,
            role: Some(Role::Student),
            display_name: "کلاس ۱۰۲".to_string(),
            public_key: [3u8; 32],
            signature: [0u8; 64],
        }
    }

    #[test]
    fn a_packet_round_trips() {
        let packet = packet();
        let bytes = packet.encode().expect("a short name");
        assert_eq!(&bytes[0..4], b"NS2D");
        assert_eq!(Announce::decode(&bytes), Ok(packet));
    }

    #[test]
    fn the_role_may_be_unknown() {
        let mut packet = packet();
        packet.role = None;
        let bytes = packet.encode().expect("a short name");
        assert_eq!(Announce::decode(&bytes).map(|ann| ann.role), Ok(None));
    }

    #[test]
    fn a_foreign_packet_is_refused() {
        let mut bytes = packet().encode().expect("a short name");
        bytes[0] = b'X';
        assert_eq!(Announce::decode(&bytes), Err(DiscoveryError::Magic));
    }

    #[test]
    fn a_short_packet_is_refused() {
        assert_eq!(Announce::decode(&[]), Err(DiscoveryError::Truncated));
        assert_eq!(
            Announce::decode(b"NS2Dshort"),
            Err(DiscoveryError::Truncated)
        );
    }

    #[test]
    fn an_unknown_role_is_refused() {
        let mut bytes = packet().encode().expect("a short name");
        bytes[4 + DeviceId::BYTES + 2] = 9;
        assert_eq!(Announce::decode(&bytes), Err(DiscoveryError::Role(9)));
    }

    #[test]
    fn a_name_over_the_limit_is_refused() {
        let mut packet = packet();
        packet.display_name = "x".repeat(MAX_NAME + 1);
        assert_eq!(packet.encode(), Err(DiscoveryError::TooLong));
    }

    #[test]
    fn a_signed_announcement_verifies_and_a_changed_one_does_not() {
        let identity = Identity::from_seed(&[5u8; 32]);
        let announce = Announce::signed(&identity, 47822, Some(Role::Teacher), "معلم".into());
        assert!(announce.verify());
        let mut changed = announce.clone();
        changed.control_port = 47823;
        assert!(!changed.verify());
    }
}
