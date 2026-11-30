//! Automatic LAN discovery.
//!
//! # Why both broadcast *and* multicast *and* probes?
//!
//! Classroom networks are hostile to naive discovery: managed switches may drop
//! broadcast, Wi-Fi APs often isolate clients, VLANs and routers never forward
//! link-layer broadcast, and Windows Firewall surfaces differ per profile. Rather
//! than betting on one mechanism, three are combined and each is optional:
//!
//! | Mechanism                 | Where it helps                               |
//! |---------------------------|----------------------------------------------|
//! | IPv4 limited broadcast    | Flat switched LAN (the common lab case)       |
//! | IPv4 multicast (239.x)    | Switches with IGMP snooping, broadcast storms |
//! | Active probe → unicast    | Broadcast filtered, but routing works         |
//! | Loopback                  | Console and agent on the same PC              |
//! | Relay endpoints           | Cross-subnet, behind a router                 |
//!
//! **Ports.** Announcements are sent *to* [`CONSOLE_DISCOVERY_PORT`] (47823);
//! probes are sent *to* [`AGENT_DISCOVERY_PORT`] (47824). Using two ports means
//! an agent and a console can share one computer without `SO_REUSEADDR` games
//! (which on Windows would also let any local process hijack the port).
//!
//! **Trust.** A discovery packet is an unauthenticated *hint*: it only tells the
//! console "someone claiming identity X is listening at address Y". Nothing is
//! authorised until the agent and console complete the signed handshake in
//! `netsupp-network`, and screen/control features require an additional explicit
//! approval in the console. A spoofed announcement can therefore at most create a
//! "pending" card in the UI, which fails to authenticate.
//!
//! **Traffic budget.** One announcement every 15 s per agent with ±20 % jitter,
//! plus one probe every 20 s from the console. A 100-seat lab therefore emits
//! ~7 small packets/second in total and the console sends ~0.05/second.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use netsupp_core::DeviceId;

pub mod announce;
pub mod collector;
pub mod interfaces;
pub mod packets;

pub use announce::{Announcement, AnnouncerConfig, spawn_announcer};
pub use collector::{CollectorConfig, PeerEvent, PeerInfo, spawn_collector};
pub use interfaces::{InterfaceInfo, list_interfaces};
pub use packets::{AnnouncePacket, PacketKind};

/// UDP port the teacher console listens on for announcements.
pub const CONSOLE_DISCOVERY_PORT: u16 = netsupp_core::config::DEFAULT_DISCOVERY_PORT;
/// UDP port the student agent listens on for probes.
pub const AGENT_DISCOVERY_PORT: u16 = netsupp_core::config::DEFAULT_AGENT_SESSION_PORT;

/// Live inventory of peers seen by a console.
///
/// Pure logic with an injected clock, so expiry and duplicate handling are unit
/// tested without sleeping.
#[derive(Debug, Default)]
pub struct PeerTable {
    peers: std::collections::HashMap<DeviceId, PeerInfo>,
    offline_after: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TableEvent {
    Discovered(PeerInfo),
    Updated(PeerInfo),
    Lost(DeviceId),
}

impl PeerTable {
    pub fn new(offline_after: Duration) -> Self {
        Self {
            peers: std::collections::HashMap::with_capacity(64),
            offline_after,
        }
    }

    /// Record an announcement. A device that re-appears on a different address
    /// (DHCP renewal, Wi-Fi → Ethernet) updates the existing entry instead of
    /// creating a duplicate: identity, not address, is the key.
    pub fn observe(&mut self, info: PeerInfo, now_unix: i64) -> TableEvent {
        let mut info = info;
        info.last_seen_unix = now_unix;
        match self.peers.get_mut(&info.device_id) {
            Some(existing) => {
                if existing.addr != info.addr {
                    tracing::info!(
                        device = %info.device_id.short_hex(),
                        from = %existing.addr,
                        to = %info.addr,
                        "the device address changed"
                    );
                }
                info.first_seen_unix = existing.first_seen_unix;
                *existing = info.clone();
                TableEvent::Updated(info)
            }
            None => {
                info.first_seen_unix = now_unix;
                self.peers.insert(info.device_id, info.clone());
                TableEvent::Discovered(info)
            }
        }
    }

    /// Remove peers that stopped announcing.
    pub fn sweep(&mut self, now_unix: i64) -> Vec<DeviceId> {
        let limit = self.offline_after.as_secs() as i64;
        let mut lost = Vec::new();
        self.peers.retain(|id, info| {
            let alive = now_unix - info.last_seen_unix <= limit;
            if !alive {
                lost.push(*id);
            }
            alive
        });
        lost
    }

    pub fn get(&self, id: &DeviceId) -> Option<&PeerInfo> {
        self.peers.get(id)
    }

    pub fn len(&self) -> usize {
        self.peers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &PeerInfo> {
        self.peers.values()
    }
}

/// Small deterministic jitter source (xorshift64*) so discovery does not need a
/// random-number dependency and does not synchronise across a lab after every
/// machine boots at the same moment from the same image.
#[derive(Debug, Clone)]
pub struct Jitter {
    state: u64,
}

impl Jitter {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed | 1,
        }
    }

    pub fn from_device(id: DeviceId) -> Self {
        let mut seed = 0u64;
        for (i, byte) in id.as_bytes().iter().take(8).enumerate() {
            seed |= (*byte as u64) << (i * 8);
        }
        Self::new(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// ±20 % around `base`.
    pub fn apply(&mut self, base: Duration) -> Duration {
        let factor = 0.8 + (self.next_u64() % 401) as f64 / 1000.0;
        base.mul_f64(factor)
    }
}

/// Utility: parse a `SocketAddr`-ish config string, accepting bare IPv4.
pub fn parse_discovery_endpoint(text: &str, default_port: u16) -> Option<SocketAddr> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(addr) = text.parse::<SocketAddr>() {
        return Some(addr);
    }
    if let Ok(ip) = text.parse::<IpAddr>() {
        return Some(SocketAddr::new(ip, default_port));
    }
    netsupp_core::config::parse_endpoint(text, default_port)
        .and_then(|(host, port)| format!("{host}:{port}").parse::<SocketAddr>().ok())
}

pub fn broadcast_target(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), port)
}

pub fn multicast_target(group: Ipv4Addr, port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(group), port)
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_core::platform::OsInfo;

    fn peer(name: &str, addr: &str) -> PeerInfo {
        PeerInfo {
            device_id: DeviceId::from_bytes([name.len() as u8; 16]),
            display_name: name.to_string(),
            os_label: "Windows 11".into(),
            arch: "x86_64".into(),
            agent_version: "0.2.0".into(),
            build_number: "test".into(),
            addr: addr.parse().unwrap(),
            session_port: 47824,
            enrolled: false,
            capabilities: vec!["gdi_screen_capture".into()],
            last_seen_unix: 0,
            first_seen_unix: 0,
            os: OsInfo::default(),
        }
    }

    #[test]
    fn detects_new_and_known_peers() {
        let mut table = PeerTable::new(Duration::from_secs(50));
        assert!(matches!(
            table.observe(peer("lab-pc-1", "192.168.1.10:47823"), 100),
            TableEvent::Discovered(_)
        ));
        assert!(matches!(
            table.observe(peer("lab-pc-1", "192.168.1.10:47823"), 110),
            TableEvent::Updated(_)
        ));
        assert_eq!(table.len(), 1);
        let info = table
            .get(&DeviceId::from_bytes([8u8; 16]))
            .expect("peer present");
        assert_eq!(info.first_seen_unix, 100);
        assert_eq!(info.last_seen_unix, 110);
    }

    #[test]
    fn follows_address_changes_without_duplicating() {
        let mut table = PeerTable::new(Duration::from_secs(50));
        table.observe(peer("lab-pc-1", "192.168.1.10:47823"), 100);
        table.observe(peer("lab-pc-1", "192.168.1.77:47823"), 120);
        assert_eq!(table.len(), 1);
        let info = table.get(&DeviceId::from_bytes([8u8; 16])).unwrap();
        assert_eq!(info.addr.to_string(), "192.168.1.77:47823");
    }

    #[test]
    fn expires_silent_peers() {
        let mut table = PeerTable::new(Duration::from_secs(50));
        table.observe(peer("lab-pc-1", "192.168.1.10:47823"), 100);
        table.observe(peer("lab-pc-2x", "192.168.1.11:47823"), 160);
        let lost = table.sweep(155);
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0], DeviceId::from_bytes([8u8; 16]));
        assert_eq!(table.len(), 1);
    }

    #[test]
    fn jitter_stays_within_bounds() {
        let mut jitter = Jitter::new(42);
        for _ in 0..1000 {
            let d = jitter.apply(Duration::from_secs(10));
            assert!(d >= Duration::from_secs(8) && d <= Duration::from_secs(12));
        }
    }

    #[test]
    fn parses_endpoints() {
        assert_eq!(
            parse_discovery_endpoint("10.0.0.1", 47823).unwrap().to_string(),
            "10.0.0.1:47823"
        );
        assert_eq!(
            parse_discovery_endpoint("10.0.0.1:9999", 47823)
                .unwrap()
                .to_string(),
            "10.0.0.1:9999"
        );
        assert!(parse_discovery_endpoint("", 1).is_none());
    }
}
