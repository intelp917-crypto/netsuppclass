//! The messages a frame can carry. Version 2 starts with a ping and its answer;
//! every other message is added one at a time, with its own test and its own
//! version note in `docs/PROTOCOL.md`.

use crate::frame::{Frame, ProtocolError};

const KIND_PING: u8 = 1;
const KIND_PONG: u8 = 2;
const NUMBER_LEN: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Ping { nonce: u64 },
    Pong { nonce: u64 },
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + NUMBER_LEN);
        match self {
            Message::Ping { nonce } => {
                out.push(KIND_PING);
                out.extend_from_slice(&nonce.to_be_bytes());
            }
            Message::Pong { nonce } => {
                out.push(KIND_PONG);
                out.extend_from_slice(&nonce.to_be_bytes());
            }
        }
        out
    }

    pub fn decode(body: &[u8]) -> Result<Self, ProtocolError> {
        let Some((&kind, rest)) = body.split_first() else {
            return Err(ProtocolError::Message("a message has no kind byte"));
        };
        if rest.len() != NUMBER_LEN {
            return Err(ProtocolError::Message(
                "a ping or a pong carries exactly one 8-byte number",
            ));
        }
        let mut number = [0u8; NUMBER_LEN];
        number.copy_from_slice(rest);
        let nonce = u64::from_be_bytes(number);
        match kind {
            KIND_PING => Ok(Message::Ping { nonce }),
            KIND_PONG => Ok(Message::Pong { nonce }),
            _ => Err(ProtocolError::Message("the message kind is unknown")),
        }
    }

    pub fn to_frame(&self) -> Result<Frame, ProtocolError> {
        Frame::new(self.encode())
    }

    pub fn from_frame(frame: &Frame) -> Result<Self, ProtocolError> {
        Self::decode(&frame.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ping_round_trips_through_a_frame() {
        let message = Message::Ping { nonce: 42 };
        let frame = message.to_frame().expect("a small message");
        let (decoded, _) = Frame::decode(&frame.encode()).expect("our own frame");
        assert_eq!(Message::from_frame(&decoded), Ok(message));
    }

    #[test]
    fn a_pong_round_trips_through_a_frame() {
        let message = Message::Pong { nonce: 7 };
        let frame = message.to_frame().expect("a small message");
        let (decoded, _) = Frame::decode(&frame.encode()).expect("our own frame");
        assert_eq!(Message::from_frame(&decoded), Ok(message));
    }

    #[test]
    fn an_empty_body_is_refused() {
        assert_eq!(
            Message::decode(&[]),
            Err(ProtocolError::Message("a message has no kind byte"))
        );
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        let mut body = Message::Ping { nonce: 1 }.encode();
        body[0] = 99;
        assert_eq!(
            Message::decode(&body),
            Err(ProtocolError::Message("the message kind is unknown"))
        );
    }

    #[test]
    fn a_short_number_is_refused() {
        let body = [KIND_PING, 0, 0];
        assert_eq!(
            Message::decode(&body),
            Err(ProtocolError::Message(
                "a ping or a pong carries exactly one 8-byte number"
            ))
        );
    }
}
