//! The classroom runtime behind the window.
//!
//! The teacher's console is not a drawing: it owns the discovery listener, the
//! discovery listener, one session per student and the database. This crate
//! keeps that runtime and the state a window draws in one place, so the
//! window and the command line start the same console instead of two
//! implementations that disagree.

pub mod asks;
pub mod console;
pub mod files;
pub mod identity;
pub mod screen;
pub mod state;
pub mod transfer;
pub mod wire;

pub use console::{ConsoleHandle, start};
pub use state::{
    ClassroomState, CommandView, DeviceInfoView, DeviceView, Thumbnail, Transfer, TransferState,
};
