//! Shared vocabulary of NetSupp Classroom: device ids, settings, the build number
//! and the Persian text helpers the interface needs.
//!
//! This crate has no Windows dependency and no I/O of its own. Everything that
//! touches the machine lives in `netsupp-win`, the wire format in
//! `netsupp-protocol`, the database in `netsupp-store` and the file transfers in
//! their own crates, so this one stays testable on any host.

pub mod config;
pub mod fa;
pub mod ids;
pub mod setup;
pub mod version;

pub use config::{Role, Settings};
pub use ids::DeviceId;
