//! The state of one peer connection.
//!
//! The class code is the permission to join, so a connection is only ready
//! after the teacher answered the hello; a session that never reached that
//! point refuses every command, and one that speaks a newer protocol version is
//! refused before it says anything else.

use netsupp_core::DeviceId;
use netsupp_protocol::frame::VERSION;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Nothing sent yet.
    Idle,
    /// The student sent its hello and waits for the teacher's answer.
    HelloSent,
    /// The teacher received a hello from a student.
    HelloReceived,
    /// Both sides agreed; commands and files may use this session.
    Ready,
    /// Either side closed it; nothing is sent on it again.
    Closed,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SessionError {
    #[error("a session that is {0:?} cannot {1}")]
    WrongState(State, &'static str),
    #[error("the peer speaks protocol version {0}, this build speaks version {VERSION}")]
    Version(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    peer: DeviceId,
    state: State,
    version: u16,
}

impl Session {
    /// A student starts a session: it sends the hello first.
    pub fn connect(peer: DeviceId) -> Self {
        Self {
            peer,
            state: State::HelloSent,
            version: VERSION,
        }
    }

    /// A teacher starts a session from the hello it received. A newer version
    /// is refused here, before any other message is read.
    pub fn accept(peer: DeviceId, version: u16) -> Result<Self, SessionError> {
        if version == 0 || version > VERSION {
            return Err(SessionError::Version(version));
        }
        Ok(Self {
            peer,
            state: State::HelloReceived,
            version,
        })
    }

    /// The teacher answered the hello: the session may now be used.
    pub fn agreed(&mut self) -> Result<(), SessionError> {
        if self.state != State::HelloReceived {
            return Err(SessionError::WrongState(self.state, "agree to the hello"));
        }
        self.state = State::Ready;
        Ok(())
    }

    /// The student received the teacher's answer.
    pub fn accepted(&mut self) -> Result<(), SessionError> {
        if self.state != State::HelloSent {
            return Err(SessionError::WrongState(self.state, "accept the answer"));
        }
        self.state = State::Ready;
        Ok(())
    }

    /// Only a ready session carries a command or a file chunk.
    pub fn require_ready(&self) -> Result<(), SessionError> {
        if self.state != State::Ready {
            return Err(SessionError::WrongState(self.state, "send on it"));
        }
        Ok(())
    }

    pub fn close(&mut self) {
        self.state = State::Closed;
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn peer(&self) -> DeviceId {
        self.peer
    }

    pub fn version(&self) -> u16 {
        self.version
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer() -> DeviceId {
        DeviceId::from_bytes([5u8; 16])
    }

    #[test]
    fn a_student_is_ready_after_the_answer() {
        let mut session = Session::connect(peer());
        assert_eq!(session.state(), State::HelloSent);
        assert!(session.require_ready().is_err());
        assert_eq!(session.accepted(), Ok(()));
        assert_eq!(session.state(), State::Ready);
        assert_eq!(session.require_ready(), Ok(()));
    }

    #[test]
    fn a_teacher_is_ready_after_it_agrees() {
        let mut session = Session::accept(peer(), VERSION).expect("our own version");
        assert_eq!(session.state(), State::HelloReceived);
        assert_eq!(session.agreed(), Ok(()));
        assert_eq!(session.state(), State::Ready);
    }

    #[test]
    fn a_newer_version_is_refused() {
        assert_eq!(
            Session::accept(peer(), VERSION + 1),
            Err(SessionError::Version(VERSION + 1))
        );
        assert!(Session::accept(peer(), 0).is_err());
    }

    #[test]
    fn a_wrong_step_is_refused() {
        let mut session = Session::connect(peer());
        assert_eq!(
            session.agreed(),
            Err(SessionError::WrongState(
                State::HelloSent,
                "agree to the hello"
            ))
        );
        assert_eq!(
            session.accepted(),
            Ok(()),
            "a second accept is refused below"
        );
        assert_eq!(
            session.accepted(),
            Err(SessionError::WrongState(State::Ready, "accept the answer"))
        );
    }

    #[test]
    fn a_closed_session_carries_nothing() {
        let mut session = Session::connect(peer());
        session.accepted().expect("the answer");
        session.close();
        assert_eq!(
            session.require_ready(),
            Err(SessionError::WrongState(State::Closed, "send on it"))
        );
    }
}
