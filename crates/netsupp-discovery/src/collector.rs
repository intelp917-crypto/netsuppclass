//! Collector side of discovery (teacher console).
//!
//! Binds the announcement port, joins the multicast group, sends periodic probes
//! and turns arriving announcements into [`PeerEvent`]s for the inventory. It
//! also sweeps silent peers so the UI can show them as offline without polling.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use netsupp_core::DeviceId;
use netsupp_core::OsInfo;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::packets::{self, AnnouncePacket, PacketKind};
use crate::{Jitter, PeerTable, TableEvent};

#[derive(Debug, Clone, PartialEq)]
pub struct PeerInfo {
    pub device_id: DeviceId,
    pub display_name: String,
    pub os_label: String,
    pub os: OsInfo,
    pub arch: String,
    pub agent_version: String,
    pub build_number: String,
    pub addr: SocketAddr,
    pub session_port: u16,
    pub enrolled: bool,
    pub capabilities: Vec<String>,
    pub last_seen_unix: i64,
    pub first_seen_unix: i64,
}

impl PeerInfo {
    pub fn from_packet(packet: &AnnouncePacket, from: SocketAddr, ts: i64) -> Self {
        Self {
            device_id: packet.device_id,
            display_name: packet.display_name.clone(),
            os_label: packet.os.name.clone(),
            os: packet.os.clone(),
            arch: packet.os.arch.clone(),
            agent_version: packet.agent_version.clone(),
            build_number: packet.build_number.clone(),
            // The announcement's source port is ephemeral; the session port is
            // the one to dial, on the same host address.
            addr: SocketAddr::new(from.ip(), packet.session_port),
            session_port: packet.session_port,
            enrolled: packet.enrolled,
            capabilities: packet.capabilities.clone(),
            last_seen_unix: ts,
            first_seen_unix: ts,
        }
    }

    pub fn has_capability(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }
}

#[derive(Debug, Clone)]
pub enum PeerEvent {
    Discovered(PeerInfo),
    Updated(PeerInfo),
    Lost(DeviceId),
}

#[derive(Debug, Clone)]
pub struct CollectorConfig {
    /// Port this console listens on for announcements (default 47823).
    pub listen_port: u16,
    /// Port agents listen on for probes (default 47824).
    pub probe_port: u16,
    pub probe_interval: Duration,
    pub offline_after: Duration,
    pub multicast_group: Ipv4Addr,
    pub use_broadcast: bool,
    pub use_multicast: bool,
    /// Probe loopback so an agent on the same PC is always found.
    pub use_loopback: bool,
    pub relay_endpoints: Vec<SocketAddr>,
}

impl Default for CollectorConfig {
    fn default() -> Self {
        Self {
            listen_port: crate::CONSOLE_DISCOVERY_PORT,
            probe_port: crate::AGENT_DISCOVERY_PORT,
            probe_interval: Duration::from_secs(20),
            offline_after: Duration::from_secs(50),
            multicast_group: "239.255.42.42".parse().unwrap(),
            use_broadcast: true,
            use_multicast: true,
            use_loopback: true,
            relay_endpoints: Vec::new(),
        }
    }
}

/// Spawn the collector. Events are delivered on `tx`; when the receiver is
/// dropped the task exits, so the console can shut it down by dropping its
/// handle.
pub fn spawn_collector(
    config: CollectorConfig,
    tx: mpsc::Sender<PeerEvent>,
) -> std::io::Result<JoinHandle<()>> {
    let socket = bind_listener(config.listen_port)?;
    if config.use_multicast {
        for iface in crate::list_interfaces() {
            if let Some(ip) = iface.primary_ipv4() {
                if let Err(err) = socket.join_multicast_v4(config.multicast_group, ip) {
                    tracing::debug!(%ip, %err, "could not join the multicast group");
                }
            }
        }
        if let Err(err) = socket.join_multicast_v4(config.multicast_group, Ipv4Addr::UNSPECIFIED) {
            tracing::debug!(%err, "could not join the default multicast group");
        }
    }

    Ok(tokio::spawn(async move {
        let config = Arc::new(config);
        let mut table = PeerTable::new(config.offline_after);
        let mut buf = [0u8; 1500];
        let mut jitter = Jitter::new(0xC0FF_EE00_1234_5678);
        let mut next_probe = tokio::time::Instant::now();
        let mut next_sweep = tokio::time::Instant::now() + Duration::from_secs(5);

        loop {
            let now = tokio::time::Instant::now();
            let sleep = next_probe.saturating_duration_since(now);
            tokio::select! {
                _ = tokio::time::sleep(sleep) => {
                    send_probes(&socket, &config).await;
                    next_probe = tokio::time::Instant::now() + jitter.apply(config.probe_interval);
                }
                _ = tokio::time::sleep(next_sweep.saturating_duration_since(now)) => {
                    let ts = netsupp_core::jalali::unix_seconds_now();
                    for device in table.sweep(ts) {
                        if tx.send(PeerEvent::Lost(device)).await.is_err() {
                            return;
                        }
                    }
                    next_sweep = tokio::time::Instant::now() + Duration::from_secs(5);
                }
                received = socket.recv_from(&mut buf) => {
                    let (len, from) = match received {
                        Ok(v) => v,
                        Err(err) => {
                            tracing::debug!(%err, "discovery packet receive error");
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            continue;
                        }
                    };
                    let Some(packet) = packets::decode(&buf[..len]) else {
                        // Foreign or corrupt traffic: ignore quietly. A noisy
                        // network must never crash or spam the log.
                        continue;
                    };
                    if packet.kind != PacketKind::Announce || packet.device_id.is_zero() {
                        continue;
                    }
                    let ts = netsupp_core::jalali::unix_seconds_now();
                    let info = PeerInfo::from_packet(&packet, from, ts);
                    let event = match table.observe(info, ts) {
                        TableEvent::Discovered(info) => PeerEvent::Discovered(info),
                        TableEvent::Updated(info) => PeerEvent::Updated(info),
                        TableEvent::Lost(id) => PeerEvent::Lost(id),
                    };
                    if tx.send(event).await.is_err() {
                        return;
                    }
                }
            }
        }
    }))
}

async fn send_probes(socket: &UdpSocket, config: &CollectorConfig) {
    let probe = packets::encode(&AnnouncePacket::probe());
    if config.use_broadcast {
        let _ = socket
            .send_to(&probe, crate::broadcast_target(config.probe_port))
            .await;
    }
    if config.use_multicast {
        let _ = socket
            .send_to(
                &probe,
                crate::multicast_target(config.multicast_group, config.probe_port),
            )
            .await;
    }
    if config.use_loopback {
        let _ = socket
            .send_to(
                &probe,
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), config.probe_port),
            )
            .await;
    }
    for relay in &config.relay_endpoints {
        let _ = socket.send_to(&probe, *relay).await;
    }
}

fn bind_listener(port: u16) -> std::io::Result<UdpSocket> {
    let socket =
        std::net::UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port))?;
    socket.set_broadcast(true)?;
    socket.set_nonblocking(true)?;
    UdpSocket::from_std(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_info_uses_announced_session_port() {
        let mut packet = AnnouncePacket::probe();
        packet.kind = PacketKind::Announce;
        packet.device_id = DeviceId::from_bytes([4u8; 16]);
        packet.display_name = "LAB-07".into();
        packet.session_port = 47824;
        let from: SocketAddr = "192.168.1.31:50000".parse().unwrap();
        let info = PeerInfo::from_packet(&packet, from, 1_000);
        assert_eq!(info.addr.to_string(), "192.168.1.31:47824");
        assert_eq!(info.device_id, packet.device_id);
    }

    #[tokio::test]
    async fn collector_reports_a_loopback_agent() {
        // End-to-end over real UDP sockets on distinct ports, so the test does
        // not depend on NIC broadcast behaviour.
        let (tx, mut rx) = mpsc::channel(16);
        let listen_port = 47_900 + (std::process::id() % 50) as u16;
        let agent_port = listen_port + 100;
        let cfg = CollectorConfig {
            listen_port,
            probe_port: agent_port,
            probe_interval: Duration::from_millis(100),
            offline_after: Duration::from_secs(5),
            use_broadcast: false,
            use_multicast: false,
            ..Default::default()
        };
        let _collector = spawn_collector(cfg, tx).expect("collector binds");

        let agent_cfg = crate::AnnouncerConfig {
            listen_port: agent_port,
            console_port: listen_port,
            interval: Duration::from_millis(150),
            use_broadcast: false,
            use_multicast: false,
            use_loopback: true,
            ..Default::default()
        };
        let announcement = crate::Announcement {
            device_id: DeviceId::from_bytes([9u8; 16]),
            display_name: "LAB-LOOPBACK".into(),
            os: OsInfo::default(),
            agent_version: "0.2.0".into(),
            build_number: "test".into(),
            session_port: 47824,
            enrolled: false,
            capabilities: vec![],
        };
        let _agent = crate::spawn_announcer(agent_cfg, announcement.clone()).expect("agent binds");

        let event = tokio::time::timeout(Duration::from_secs(6), rx.recv())
            .await
            .expect("discovery event within timeout")
            .expect("channel open");
        match event {
            PeerEvent::Discovered(info) => {
                assert_eq!(info.device_id, announcement.device_id);
                assert_eq!(info.display_name, "LAB-LOOPBACK");
                assert_eq!(info.addr.port(), 47824);
            }
            other => panic!("unexpected first event: {other:?}"),
        }
    }
}
