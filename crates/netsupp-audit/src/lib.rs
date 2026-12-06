//! A trail nobody can edit without leaving a mark.
//!
//! Every entry carries the hash of the entry before it, so changing a sentence,
//! removing a line or adding one in the middle breaks the chain from that point
//! on, and `verify` says exactly where. The file on disk is written by the
//! storage milestone; this milestone keeps the chain and proves it.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub mod file;
pub use file::{AuditFile, AuditFileError};

/// The hash of the entry before the first one: 32 zero bytes in hex.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub seq: u64,
    pub unix_ms: u128,
    pub actor: String,
    pub action: String,
    pub detail: String,
    pub prev: String,
    pub hash: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuditError {
    #[error("audit entry {0} does not match its hash or the entry before it")]
    Broken(usize),
}

/// The current time in milliseconds since the Unix epoch.
pub fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0)
}

#[derive(Debug, Default, Clone)]
pub struct AuditTrail {
    entries: Vec<Entry>,
}

impl AuditTrail {
    pub fn new() -> Self {
        Self::default()
    }

    /// The trail read back from a file, before `verify` decides whether it
    /// is still the chain that was written.
    pub fn from_entries(entries: Vec<Entry>) -> Self {
        Self { entries }
    }

    /// Append one action and return the entry, so the caller can log its hash
    /// next to the action itself.
    pub fn append_at(&mut self, actor: &str, action: &str, detail: &str, unix_ms: u128) -> &Entry {
        let seq = self.entries.len() as u64;
        let prev = self
            .entries
            .last()
            .map(|entry| entry.hash.clone())
            .unwrap_or_else(|| GENESIS.to_string());
        let hash = entry_hash(seq, unix_ms, actor, action, detail, &prev);
        self.entries.push(Entry {
            seq,
            unix_ms,
            actor: actor.to_string(),
            action: action.to_string(),
            detail: detail.to_string(),
            prev,
            hash,
        });
        self.entries.last().expect("the entry was just pushed")
    }

    pub fn append(&mut self, actor: &str, action: &str, detail: &str) -> &Entry {
        self.append_at(actor, action, detail, now_ms())
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Recompute the chain from the first entry and return how many entries it
    /// covers; the first index that does not match is the error.
    pub fn verify(&self) -> Result<usize, AuditError> {
        let mut prev = GENESIS.to_string();
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.seq != index as u64 || entry.prev != prev {
                return Err(AuditError::Broken(index));
            }
            let expected = entry_hash(
                entry.seq,
                entry.unix_ms,
                &entry.actor,
                &entry.action,
                &entry.detail,
                &entry.prev,
            );
            if expected != entry.hash {
                return Err(AuditError::Broken(index));
            }
            prev = entry.hash.clone();
        }
        Ok(self.entries.len())
    }
}

fn entry_hash(
    seq: u64,
    unix_ms: u128,
    actor: &str,
    action: &str,
    detail: &str,
    prev: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(seq.to_be_bytes());
    hasher.update(unix_ms.to_be_bytes());
    // The fields are length-prefixed, so two different sets of fields cannot
    // produce the same bytes by moving a character across a separator.
    for field in [actor, action, detail, prev] {
        hasher.update((field.len() as u64).to_be_bytes());
        hasher.update(field.as_bytes());
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(char::from_digit((byte >> 4) as u32, 16).expect("a nibble is a hex digit"));
        out.push(char::from_digit((byte & 0x0f) as u32, 16).expect("a nibble is a hex digit"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trail() -> AuditTrail {
        let mut trail = AuditTrail::new();
        trail.append_at("teacher", "started", "version 2.0.0", 1_000);
        trail.append_at("teacher", "policy_applied", "mode deny", 2_000);
        trail.append_at("student", "command", "lock", 3_000);
        trail
    }

    #[test]
    fn a_fresh_trail_starts_at_genesis() {
        let mut trail = AuditTrail::new();
        let entry = trail
            .append_at("teacher", "started", "version 2.0.0", 1_000)
            .clone();
        assert_eq!(entry.seq, 0);
        assert_eq!(entry.prev, GENESIS);
        assert_eq!(entry.hash.len(), 64);
        assert_eq!(trail.verify(), Ok(1));
    }

    #[test]
    fn a_chain_verifies() {
        assert_eq!(trail().verify(), Ok(3));
    }

    #[test]
    fn a_changed_detail_is_caught_at_its_index() {
        let mut trail = trail();
        trail.entries[1].detail = "mode allow".to_string();
        assert_eq!(trail.verify(), Err(AuditError::Broken(1)));
    }

    #[test]
    fn a_removed_entry_is_caught() {
        let mut trail = trail();
        trail.entries.remove(1);
        assert_eq!(trail.verify(), Err(AuditError::Broken(1)));
    }

    #[test]
    fn an_added_entry_is_caught() {
        let mut trail = trail();
        let copied = trail.entries[0].clone();
        trail.entries.insert(1, copied);
        assert_eq!(trail.verify(), Err(AuditError::Broken(1)));
    }

    #[test]
    fn the_length_prefix_keeps_fields_apart() {
        let first = entry_hash(0, 0, "ab", "c", "", GENESIS);
        let second = entry_hash(0, 0, "a", "bc", "", GENESIS);
        assert_ne!(first, second);
    }
}
