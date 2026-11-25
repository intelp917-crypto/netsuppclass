//! Wire format of discovery packets.

use netsupp_core::{DeviceId, OsInfo};
use serde::{Deserialize, Serialize};

pub const MAGIC: [u8; 4] = *b"NSUP";
/// Bumped only when the packet layout changes incompatibly. Discovery is
/// best-effort, so a mismatched version is simply ignored (the console still
/// finds the agent through the TCP probe path or a manual endpoint).
pub const PACKET_VERSION: u8 = 1;
pub const MAX_PACKET: usize = 1400; // stay inside a single Ethernet frame

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PacketKind {
    /// "I am here, here is my session port."
    Announce,
    /// "Who is here?" — answered with a unicast Announce.
    Probe,
}

/// Presence announcement. Deliberately unauthenticated (see crate docs); the
/// `nonce` lets the console detect replayed announcements from a caching switch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnouncePacket {
    pub version: u8,
    pub kind: PacketKind,
    pub device_id: DeviceId,
    pub display_name: String,
    pub os: OsInfo,
    pub agent_version: String,
    pub build_number: String,
    /// TCP port the agent's session listener is bound to.
    pub session_port: u16,
    pub enrolled: bool,
    /// Capability strings, so the console can grey out unsupported actions in
    /// the UI before connecting.
    pub capabilities: Vec<String>,
    pub nonce: [u8; 8],
    pub ts_unix: i64,
    /// Set by a relay that forwards an announcement across a subnet boundary.
    pub relayed: bool,
}

impl AnnouncePacket {
    pub fn probe() -> Self {
        Self {
            version: PACKET_VERSION,
            kind: PacketKind::Probe,
            device_id: DeviceId::ZERO,
            display_name: String::new(),
            os: OsInfo::default(),
            agent_version: String::new(),
            build_number: String::new(),
            session_port: 0,
            enrolled: false,
            capabilities: Vec::new(),
            nonce: [0u8; 8],
            ts_unix: netsupp_core::jalali::unix_seconds_now(),
            relayed: false,
        }
    }
}

pub fn encode(packet: &AnnouncePacket) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(&MAGIC);
    match postcard::to_allocvec(packet) {
        Ok(body) => out.extend_from_slice(&body),
        Err(_) => out.clear(),
    }
    out
}

/// Decode and validate. Returns `None` for anything that is not a well-formed
/// NetSupp packet: unknown magic, wrong version, trailing garbage, or a packet
/// larger than [`MAX_PACKET`].
pub fn decode(bytes: &[u8]) -> Option<AnnouncePacket> {
    if bytes.len() < MAGIC.len() + 2 || bytes.len() > MAX_PACKET {
        return None;
    }
    if bytes[..4] != MAGIC {
        return None;
    }
    let packet: AnnouncePacket = postcard::from_bytes(&bytes[4..]).ok()?;
    if packet.version != PACKET_VERSION {
        return None;
    }
    Some(packet)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> AnnouncePacket {
        AnnouncePacket {
            version: PACKET_VERSION,
            kind: PacketKind::Announce,
            device_id: DeviceId::from_bytes([3u8; 16]),
            display_name: "رایانه ۱ — آزمایشگاه شبکه".into(),
            os: OsInfo {
                name: "Windows 10".into(),
                major: 10,
                minor: 0,
                build: 19045,
                arch: "x86_64".into(),
                product_type: 1,
            },
            agent_version: "0.2.0".into(),
            build_number: "20261125.1".into(),
            session_port: 47824,
            enrolled: true,
            capabilities: vec!["gdi_screen_capture".into(), "input_injection".into()],
            nonce: [9u8; 8],
            ts_unix: 1_764_000_000,
            relayed: false,
        }
    }

    #[test]
    fn roundtrips() {
        let packet = sample();
        let bytes = encode(&packet);
        assert!(bytes.len() <= MAX_PACKET);
        assert_eq!(decode(&bytes), Some(packet));
    }

    #[test]
    fn rejects_foreign_traffic() {
        assert!(decode(b"").is_none());
        assert!(decode(b"hello world").is_none());
        assert!(decode(&[0u8; 64]).is_none());
        // Right magic, garbage body.
        let mut bad = b"NSUP".to_vec();
        bad.extend_from_slice(&[0xff; 16]);
        assert!(decode(&bad).is_none());
    }

    #[test]
    fn rejects_oversized_datagrams() {
        let mut big = sample();
        big.display_name = "x".repeat(MAX_PACKET * 2);
        assert!(decode(&encode(&big)).is_none());
    }

    #[test]
    fn probe_has_no_identity() {
        let probe = AnnouncePacket::probe();
        assert_eq!(probe.kind, PacketKind::Probe);
        assert!(probe.device_id.is_zero());
    }
}
