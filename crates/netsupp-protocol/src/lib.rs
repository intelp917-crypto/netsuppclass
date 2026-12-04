//! The wire format two NetSupp computers speak.
//!
//! One frame is `NS2\0`, a `u16` version, a `u16` body length and the body.
//! A frame that says a newer version than this build speaks is refused, never
//! guessed at, so an old agent cannot silently misread a newer message.

pub mod frame;
pub mod message;

pub use frame::{Frame, ProtocolError, VERSION};
pub use message::Message;
