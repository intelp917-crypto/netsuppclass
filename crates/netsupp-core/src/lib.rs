//! Shared foundations for the NetSupp classroom platform.
//!
//! This crate intentionally has no Windows dependency: it defines the value
//! types, configuration model, Jalali calendar maths and Persian formatting
//! helpers used by both the teacher console and the student agent, so that the
//! same semantics (device identity, time, digits, dates) are guaranteed on both
//! sides of the wire.

pub mod config;
pub mod error;
pub mod files;
pub mod ids;
pub mod jalali;
pub mod persian;
pub mod platform;
pub mod version;
pub mod zip;

pub use error::{CoreError, Result};
pub use ids::{ClassroomId, DeviceId};
pub use platform::{Capability, CompatProfile, OsInfo};
pub use version::BuildInfo;
