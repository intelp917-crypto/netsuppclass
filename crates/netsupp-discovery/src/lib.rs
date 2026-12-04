//! Automatic discovery on the local network: one announcement packet and the
//! table of peers that heard it.
//!
//! The packet and the table are pure values, so they are tested without a
//! network. The sockets that carry the packet (UDP broadcast, multicast and
//! loopback) are added in the discovery milestone and are the only part that
//! needs a real interface.

pub mod announce;
pub mod peers;
pub mod sockets;

pub use announce::{ANNOUNCE_TTL, Announce, DISCOVERY_PORT, DiscoveryError};
pub use peers::{Peer, PeerTable};
pub use sockets::{Announcer, Listener};
