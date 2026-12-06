//! The two sockets that carry announcements on the local network.
//!
//! `Announcer` is what a student's agent uses: it binds an ephemeral port,
//! broadcasts one packet to the discovery port, and hears the teacher's answer
//! on the same socket. `Listener` is what the teacher's console uses: it binds
//! the discovery port and answers each announcement with one of its own.
//!
//! A packet that does not decode is ignored, so a foreign program on the same
//! port cannot stop discovery; the caller logs it rather than trusting it.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use crate::announce::{Announce, DISCOVERY_PORT};

/// The most one announcement can weigh; a datagram over this is not ours.
const MAX_PACKET: usize = 512;

#[derive(Debug)]
pub struct Announcer {
    socket: UdpSocket,
    port: u16,
}

impl Announcer {
    /// Bind an ephemeral port. Two students on one machine never collide
    /// because neither needs the fixed discovery port.
    pub fn bind(port: u16) -> io::Result<Self> {
        let socket = UdpSocket::bind(("0.0.0.0", 0))?;
        socket.set_broadcast(true)?;
        Ok(Self { socket, port })
    }

    pub fn local_port(&self) -> io::Result<u16> {
        Ok(self.socket.local_addr()?.port())
    }

    /// Announce on loopback and, best effort, on the whole local network.
    ///
    /// The loopback copy is what two programs on one machine use, and it must
    /// arrive. A broadcast that the network refuses is not an error: a lab
    /// computer without an interface still finds the teacher on loopback.
    pub fn send(&self, announce: &Announce) -> io::Result<()> {
        let bytes = announce
            .encode()
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))?;
        let _ = self
            .socket
            .send_to(&bytes, SocketAddr::from(([255, 255, 255, 255], self.port)));
        self.socket
            .send_to(&bytes, SocketAddr::from(([127, 0, 0, 1], self.port)))?;
        Ok(())
    }

    pub fn send_to(&self, announce: &Announce, at: SocketAddr) -> io::Result<()> {
        let bytes = announce
            .encode()
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))?;
        self.socket.send_to(&bytes, at)?;
        Ok(())
    }

    /// The next announcement heard within the timeout, or `None` when nothing
    /// (or nothing readable) arrived.
    pub fn recv(&self, timeout: Duration) -> io::Result<Option<(Announce, SocketAddr)>> {
        self.socket.set_read_timeout(Some(timeout))?;
        let mut buffer = [0u8; MAX_PACKET];
        match self.socket.recv_from(&mut buffer) {
            Ok((length, from)) => Ok(Announce::decode(&buffer[..length])
                .ok()
                .map(|announce| (announce, from))),
            Err(err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut =>
            {
                Ok(None)
            }
            Err(err) => Err(err),
        }
    }

    pub fn socket(&self) -> &UdpSocket {
        &self.socket
    }
}

#[derive(Debug)]
pub struct Listener {
    socket: UdpSocket,
}

impl Listener {
    /// Bind every address: what a classroom console does on the local network.
    pub fn bind(port: u16) -> io::Result<Self> {
        Self::bind_at(SocketAddr::from(([0, 0, 0, 0], port)))
    }

    /// Bind one address. The run on one machine binds loopback,
    /// because listening on every address would open the Windows firewall,
    /// and the firewall rule is a later milestone with its own decision.
    pub fn bind_at(at: SocketAddr) -> io::Result<Self> {
        let socket = UdpSocket::bind(at)?;
        Ok(Self { socket })
    }

    pub fn bind_discovery() -> io::Result<Self> {
        Self::bind(DISCOVERY_PORT)
    }

    pub fn recv(&self, timeout: Duration) -> io::Result<Option<(Announce, SocketAddr)>> {
        self.socket.set_read_timeout(Some(timeout))?;
        let mut buffer = [0u8; MAX_PACKET];
        match self.socket.recv_from(&mut buffer) {
            Ok((length, from)) => Ok(Announce::decode(&buffer[..length])
                .ok()
                .map(|announce| (announce, from))),
            Err(err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut =>
            {
                Ok(None)
            }
            Err(err) => Err(err),
        }
    }

    /// Answer one announcement on the address it came from.
    pub fn reply(&self, to: SocketAddr, announce: &Announce) -> io::Result<()> {
        let bytes = announce
            .encode()
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))?;
        self.socket.send_to(&bytes, to)?;
        Ok(())
    }

    pub fn socket(&self) -> &UdpSocket {
        &self.socket
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_core::{DeviceId, Role};
    use std::time::Duration;

    fn student() -> Announce {
        Announce {
            device: DeviceId::from_bytes([7u8; 16]),
            control_port: 47822,
            role: Some(Role::Student),
            display_name: "کلاس ۱۰۲".to_string(),
            public_key: [0u8; 32],
            signature: [0u8; 64],
        }
    }

    fn teacher() -> Announce {
        Announce {
            device: DeviceId::from_bytes([8u8; 16]),
            control_port: 47823,
            role: Some(Role::Teacher),
            display_name: "معلم".to_string(),
            public_key: [0u8; 32],
            signature: [0u8; 64],
        }
    }

    #[test]
    fn an_announcement_travels_to_the_listener_and_back() {
        let listener = Listener::bind_at(SocketAddr::from(([127, 0, 0, 1], 0)))
            .expect("an ephemeral loopback port");
        let at = listener.socket().local_addr().expect("a local address");
        let announcer = Announcer::bind(DISCOVERY_PORT).expect("an ephemeral port");
        announcer
            .send_to(&student(), at)
            .expect("a reachable listener");
        let heard = listener
            .recv(Duration::from_secs(2))
            .expect("a readable socket")
            .expect("our own packet");
        assert_eq!(heard.0, student());
        let from = heard.1;
        assert_eq!(from.port(), announcer.local_port().expect("a local port"));
        listener
            .reply(from, &teacher())
            .expect("a reachable sender");
        let answer = announcer
            .recv(Duration::from_secs(2))
            .expect("a readable socket")
            .expect("the teacher's answer");
        assert_eq!(answer.0, teacher());
    }

    #[test]
    fn silent_for_the_timeout_means_none() {
        let listener = Listener::bind_at(SocketAddr::from(([127, 0, 0, 1], 0)))
            .expect("an ephemeral loopback port");
        assert_eq!(
            listener
                .recv(Duration::from_millis(50))
                .expect("a readable socket"),
            None
        );
    }

    #[test]
    fn a_foreign_packet_is_ignored() {
        let listener = Listener::bind_at(SocketAddr::from(([127, 0, 0, 1], 0)))
            .expect("an ephemeral loopback port");
        let at = listener.socket().local_addr().expect("a local address");
        let sender = UdpSocket::bind(("127.0.0.1", 0)).expect("an ephemeral port");
        sender
            .send_to(b"not netsupp", at)
            .expect("a reachable listener");
        assert_eq!(
            listener
                .recv(Duration::from_millis(300))
                .expect("a readable socket"),
            None
        );
    }
}
