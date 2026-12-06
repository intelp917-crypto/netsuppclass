//! The table of peers that announced themselves recently.
//!
//! A peer stays in the table for [`ANNOUNCE_TTL`] after its last announcement,
//! so a crashed computer disappears without any goodbye message, and a peer that
//! keeps announcing cannot appear twice.

use std::collections::HashMap;
use std::time::Instant;

use netsupp_core::DeviceId;

use crate::announce::ANNOUNCE_TTL;
use crate::announce::Announce;

#[derive(Debug, Clone)]
pub struct Peer {
    pub announce: Announce,
    pub last_seen: Instant,
}

#[derive(Debug, Default)]
pub struct PeerTable {
    seen: HashMap<DeviceId, Peer>,
}

impl PeerTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one announcement. A second announcement from the same device
    /// replaces the first instead of adding a duplicate row.
    pub fn announce(&mut self, announce: Announce, now: Instant) {
        let device = announce.device;
        self.seen.insert(
            device,
            Peer {
                announce,
                last_seen: now,
            },
        );
    }

    /// The peers that announced themselves recently, in a stable order so the
    /// list does not jump between two refreshes.
    pub fn live(&self, now: Instant) -> Vec<&Peer> {
        let mut live: Vec<&Peer> = self
            .seen
            .values()
            .filter(|peer| now.duration_since(peer.last_seen) < ANNOUNCE_TTL)
            .collect();
        live.sort_by(|left, right| {
            left.announce
                .display_name
                .cmp(&right.announce.display_name)
                .then_with(|| left.announce.device.cmp(&right.announce.device))
        });
        live
    }

    pub fn live_count(&self, now: Instant) -> usize {
        self.live(now).len()
    }

    pub fn forget(&mut self, device: &DeviceId) -> Option<Peer> {
        self.seen.remove(device)
    }

    /// Remove the peers whose announcement expired, returning their ids so the
    /// caller can record the departure.
    pub fn prune(&mut self, now: Instant) -> Vec<DeviceId> {
        let stale: Vec<DeviceId> = self
            .seen
            .iter()
            .filter(|(_, peer)| now.duration_since(peer.last_seen) >= ANNOUNCE_TTL)
            .map(|(device, _)| *device)
            .collect();
        for device in &stale {
            self.seen.remove(device);
        }
        stale
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_core::Role;
    use std::time::Duration;

    fn announce(device_byte: u8, name: &str) -> Announce {
        Announce {
            device: DeviceId::from_bytes([device_byte; 16]),
            control_port: 47822,
            role: Some(Role::Student),
            display_name: name.to_string(),
            public_key: [0u8; 32],
            signature: [0u8; 64],
        }
    }

    #[test]
    fn an_announcement_adds_one_row() {
        let now = Instant::now();
        let mut table = PeerTable::new();
        table.announce(announce(1, "الف"), now);
        assert_eq!(table.live_count(now), 1);
    }

    #[test]
    fn a_second_announcement_replaces_the_row() {
        let now = Instant::now();
        let mut table = PeerTable::new();
        table.announce(announce(1, "الف"), now);
        table.announce(announce(1, "ب"), now + Duration::from_secs(1));
        assert_eq!(table.live_count(now + Duration::from_secs(1)), 1);
        assert_eq!(
            table.live(now + Duration::from_secs(1))[0]
                .announce
                .display_name,
            "ب"
        );
    }

    #[test]
    fn an_expired_peer_is_gone_and_pruned() {
        let now = Instant::now();
        let mut table = PeerTable::new();
        table.announce(announce(1, "الف"), now);
        let later = now + ANNOUNCE_TTL + Duration::from_secs(1);
        assert_eq!(table.live_count(later), 0);
        assert_eq!(table.prune(later), vec![DeviceId::from_bytes([1u8; 16])]);
        assert_eq!(table.live_count(later), 0);
    }

    #[test]
    fn live_is_in_a_stable_order() {
        let now = Instant::now();
        let mut table = PeerTable::new();
        table.announce(announce(2, "ب"), now);
        table.announce(announce(1, "الف"), now);
        let names: Vec<&str> = table
            .live(now)
            .iter()
            .map(|peer| peer.announce.display_name.as_str())
            .collect();
        assert_eq!(names, vec!["الف", "ب"]);
    }
}
