//! The identity of one computer.
//!
//! Every computer owns an Ed25519 key pair. Its public key is its name on the
//! network and 16 bytes of its SHA-256 are its device id, so no computer can
//! claim another's id without its private key.
//!
//! This milestone keeps the seed in memory and derives it from the system random
//! generator. The second security milestone stores it under the machine's own
//! protection (DPAPI) and pins the teacher's public key at enrollment; until it
//! lands, `docs/STATUS.md` says so honestly.

pub mod identity;

pub use identity::{Identity, IdentityError};
