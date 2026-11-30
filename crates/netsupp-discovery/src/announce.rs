//! UDP announcer for the student agent.
//!
//! One socket bound to [`crate::AGENT_DISCOVERY_PORT`] does four things:
//! * listens for probes and answers them immediately with a unicast announcement
//!   (so the console sees a device within milliseconds of opening);
//! * announces periodically to broadcast and multicast;
//! * announces to the loopback address so a console on the *same* computer (a
//!   very common lab arrangement) works even when the NIC filters broadcast;
//! * forwards announcements to configured relay endpoints for cross-subnet
//!   discovery.
//!
//! The task never blocks the caller and stops cleanly when the returned handle is
//! aborted. Failures are logged and retried; a missing network interface is never
//! fatal.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use netsupp_core::platform::OsInfo;
use netsupp_core::DeviceId;
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;

use crate::packets::{self, AnnouncePacket, PacketKind};
use crate::Jitter;

#[derive(Debug, Clone)]
pub struct Announcement {
    pub device_id: DeviceId,
    pub display_name: String,
    pub os: OsInfo,
    pub agent_version: String,
    pub build_number: String,
    pub session_port: u16,
    pub enrolled: bool,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AnnouncerConfig {
    /// Port this agent listens on for probes (default 47824).
    pub listen_port: u16,
    /// Port the console listens on for announcements (default 47823).
    pub console_port: u16,
    pub interval: Duration,
    pub multicast_group: Ipv4Addr,
    pub use_broadcast: bool,
    pub use_multicast: bool,
    /// Announce to 127.0.0.1 as well (console on the same PC).
    pub use_loopback: bool,
    pub relay_endpoints: Vec<SocketAddr>,
}

impl Default for AnnouncerConfig {
    fn default() -> Self {
        Self {
            listen_port: crate::AGENT_DISCOVERY_PORT,
            console_port: crate::CONSOLE_DISCOVERY_PORT,
            interval: Duration::from_secs(15),
            multicast_group: "239.255.42.42".parse().unwrap(),
            use_broadcast: true,
            use_multicast: true,
            use_loopback: true,
            relay_endpoints: Vec::new(),
        }
    }
}

/// Build the wire packet from the live announcement payload.
fn build_packet(cfg: &Announcement, jitter: &mut Jitter, relayed: bool) -> AnnouncePacket {
    let mut nonce = [0u8; 8];
    nonce.copy_from_slice(&jitter.next_u64().to_le_bytes());
    AnnouncePacket {
        version: packets::PACKET_VERSION,
        kind: PacketKind::Announce,
        device_id: cfg.device_id,
        display_name: cfg.display_name.clone(),
        os: cfg.os.clone(),
        agent_version: cfg.agent_version.clone(),
        build_number: cfg.build_number.clone(),
        session_port: cfg.session_port,
        enrolled: cfg.enrolled,
        capabilities: cfg.capabilities.clone(),
        nonce,
        ts_unix: netsupp_core::jalali::unix_seconds_now(),
        relayed,
    }
}

pub fn spawn_announcer(
    config: AnnouncerConfig,
    announcement: Announcement,
) -> std::io::Result<JoinHandle<()>> {
    let socket = bind_listener(config.listen_port)?;
    if config.use_multicast {
        // Join on every IPv4 interface; a failure on one interface (e.g. VPN
        // adapters without multicast) must not prevent discovery on the others.
        for iface in crate::list_interfaces() {
            if let Some(ip) = iface.primary_ipv4() {
                if let Err(err) = socket.join_multicast_v4(config.multicast_group, ip) {
                    tracing::debug!(%ip, %err, "could not join the multicast group");
                }
            }
        }
        // Also join on the wildcard interface as a fallback for adapters that
        // report no address yet (common while DHCP is still negotiating).
        if let Err(err) = socket.join_multicast_v4(config.multicast_group, Ipv4Addr::UNSPECIFIED) {
            tracing::debug!(%err, "could not join the multicast group on the default interface");
        }
    }

    let config = Arc::new(config);
    let announcement = Arc::new(announcement);

    Ok(tokio::spawn(async move {
        let mut jitter = Jitter::from_device(announcement.device_id);
        let mut next_announce = tokio::time::Instant::now();
        let mut buf = [0u8; 1500];

        loop {
            let sleep = next_announce.saturating_duration_since(tokio::time::Instant::now());
            tokio::select! {
                _ = tokio::time::sleep(sleep) => {
                    send_all(&socket, &config, &announcement, &mut jitter).await;
                    next_announce = tokio::time::Instant::now() + jitter.apply(config.interval);
                }
                received = socket.recv_from(&mut buf) => {
                    match received {
                        Ok((len, from)) => {
                            if let Some(packet) = packets::decode(&buf[..len]) {
                                if packet.kind == PacketKind::Probe {
                                    // Answer the probe immediately with a unicast
                                    // announcement: this is what makes a console
                                    // populate its list within one RTT.
                                    let reply = build_packet(&announcement, &mut jitter, false);
                                    let bytes = packets::encode(&reply);
                                    let target = SocketAddr::new(from.ip(), config.console_port);
                                    let _ = socket.send_to(&bytes, target).await;
                                    // Re-announce on the normal channels shortly, so
                                    // other consoles benefit too.
                                    next_announce = tokio::time::Instant::now()
                                        + Duration::from_millis(400);
                                }
                            }
                        }
                        Err(err) => {
                            tracing::debug!(%err, "discovery packet receive error");
                            tokio::time::sleep(Duration::from_millis(500)).await;
                        }
                    }
                }
            }
        }
    }))
}

async fn send_all(
    socket: &UdpSocket,
    config: &AnnouncerConfig,
    announcement: &Announcement,
    jitter: &mut Jitter,
) {
    let packet = build_packet(announcement, jitter, false);
    let bytes = packets::encode(&packet);
    if bytes.is_empty() {
        tracing::warn!("the announcement packet could not be encrypted");
        return;
    }

    if config.use_broadcast {
        let _ = socket
            .send_to(&bytes, crate::broadcast_target(config.console_port))
            .await;
    }
    if config.use_multicast {
        let _ = socket
            .send_to(
                &bytes,
                crate::multicast_target(config.multicast_group, config.console_port),
            )
            .await;
    }
    if config.use_loopback {
        let _ = socket
            .send_to(&bytes, SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), config.console_port))
            .await;
    }
    for relay in &config.relay_endpoints {
        let _ = socket.send_to(&bytes, *relay).await;
    }
}

fn bind_listener(port: u16) -> std::io::Result<UdpSocket> {
    let socket = std::net::UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port))?;
    socket.set_broadcast(true)?;
    socket.set_nonblocking(true)?;
    UdpSocket::from_std(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_packets() {
        let announcement = Announcement {
            device_id: DeviceId::from_bytes([1u8; 16]),
            display_name: "LAB-01".into(),
            os: OsInfo::default(),
            agent_version: "0.2.0".into(),
            build_number: "20261125.1".into(),
            session_port: 47824,
            enrolled: false,
            capabilities: vec!["gdi_screen_capture".into()],
        };
        let mut jitter = Jitter::new(7);
        let packet = build_packet(&announcement, &mut jitter, false);
        let decoded = packets::decode(&packets::encode(&packet)).expect("decodable");
        assert_eq!(decoded.device_id, announcement.device_id);
        assert_eq!(decoded.session_port, 47824);
        assert_eq!(decoded.kind, PacketKind::Announce);
    }
}
