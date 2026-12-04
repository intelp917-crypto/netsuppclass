//! One connection between two computers, and the rules that decide when it is
//! ready. The sockets and the heartbeat are added with the discovery milestone;
//! a session that is in the wrong state can never be used by accident.

pub mod session;

pub use session::{Session, SessionError, State};
