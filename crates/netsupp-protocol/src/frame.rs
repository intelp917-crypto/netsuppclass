//! One frame on the wire: magic, version, body length and body.
//!
//! The length is 32 bits, so a body is no longer tied to 64 KiB: one H.264
//! keyframe of a 1280 × 720 screen is larger than that, and the reader still
//! refuses anything over the 4 MiB limit below before it buffers it.

use thiserror::Error;

pub const MAGIC: [u8; 4] = *b"NS2\0";

/// The version this build writes and the newest version it reads.
pub const VERSION: u16 = 6;

pub const HEADER_LEN: usize = 10;
pub const MAX_BODY: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub version: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("the frame is shorter than its 10-byte header")]
    Truncated,
    #[error("the frame does not start with the NetSupp magic")]
    Magic,
    #[error("frame version {0} is not supported; this build speaks version 5")]
    Version(u16),
    #[error("the frame body of {0} bytes is over the {MAX_BODY}-byte limit")]
    TooLarge(usize),
    #[error("the message is not valid: {0}")]
    Message(&'static str),
}

impl Frame {
    pub fn new(body: Vec<u8>) -> Result<Self, ProtocolError> {
        if body.len() > MAX_BODY {
            return Err(ProtocolError::TooLarge(body.len()));
        }
        Ok(Self {
            version: VERSION,
            body,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + self.body.len());
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&self.version.to_be_bytes());
        out.extend_from_slice(&(self.body.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.body);
        out
    }

    /// Decode one frame from the front of `input`, returning the frame and the
    /// number of bytes it used, so a stream can carry one frame after another.
    pub fn decode(input: &[u8]) -> Result<(Self, usize), ProtocolError> {
        if input.len() < HEADER_LEN {
            return Err(ProtocolError::Truncated);
        }
        if input[0..4] != MAGIC {
            return Err(ProtocolError::Magic);
        }
        let version = u16::from_be_bytes([input[4], input[5]]);
        if version != VERSION {
            return Err(ProtocolError::Version(version));
        }
        let length = u32::from_be_bytes([input[6], input[7], input[8], input[9]]) as usize;
        if length > MAX_BODY {
            return Err(ProtocolError::TooLarge(length));
        }
        let end = HEADER_LEN + length;
        if input.len() < end {
            return Err(ProtocolError::Truncated);
        }
        let frame = Self {
            version,
            body: input[HEADER_LEN..end].to_vec(),
        };
        Ok((frame, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_round_trips() {
        let frame = Frame::new(b"hello".to_vec()).expect("a small body");
        let bytes = frame.encode();
        assert_eq!(&bytes[0..4], b"NS2\0");
        let (decoded, used) = Frame::decode(&bytes).expect("our own frame");
        assert_eq!(decoded, frame);
        assert_eq!(used, bytes.len());
    }

    #[test]
    fn two_frames_in_one_buffer_are_read_one_after_another() {
        let first = Frame::new(b"one".to_vec()).expect("a small body").encode();
        let second = Frame::new(b"two".to_vec()).expect("a small body").encode();
        let mut stream = first.clone();
        stream.extend_from_slice(&second);

        let (decoded, used) = Frame::decode(&stream).expect("the first frame");
        assert_eq!(decoded.body, b"one");
        let (decoded, used_second) = Frame::decode(&stream[used..]).expect("the second frame");
        assert_eq!(decoded.body, b"two");
        assert_eq!(used + used_second, stream.len());
    }

    #[test]
    fn a_foreign_magic_is_refused() {
        let mut bytes = Frame::new(Vec::new()).expect("an empty body").encode();
        bytes[0] = b'X';
        assert_eq!(Frame::decode(&bytes), Err(ProtocolError::Magic));
    }

    #[test]
    fn a_newer_version_is_refused() {
        let mut bytes = Frame::new(Vec::new()).expect("an empty body").encode();
        bytes[4..6].copy_from_slice(&(VERSION + 1).to_be_bytes());
        assert_eq!(
            Frame::decode(&bytes),
            Err(ProtocolError::Version(VERSION + 1))
        );
    }

    #[test]
    fn an_older_version_is_refused_instead_of_being_guessed_at() {
        let mut bytes = Frame::new(Vec::new()).expect("an empty body").encode();
        bytes[4..6].copy_from_slice(&(VERSION - 1).to_be_bytes());
        assert_eq!(
            Frame::decode(&bytes),
            Err(ProtocolError::Version(VERSION - 1))
        );
    }

    #[test]
    fn a_truncated_frame_is_refused() {
        assert_eq!(Frame::decode(b"NS"), Err(ProtocolError::Truncated));

        let bytes = Frame::new(b"four".to_vec()).expect("a small body").encode();
        assert_eq!(
            Frame::decode(&bytes[..bytes.len() - 1]),
            Err(ProtocolError::Truncated)
        );
    }

    #[test]
    fn an_oversized_body_is_refused() {
        assert_eq!(
            Frame::new(vec![0u8; MAX_BODY + 1]),
            Err(ProtocolError::TooLarge(MAX_BODY + 1))
        );
    }

    #[test]
    fn a_keyframe_sized_body_round_trips() {
        let body = vec![7u8; 300_000];
        let frame = Frame::new(body.clone()).expect("a keyframe fits");
        let bytes = frame.encode();
        let (decoded, used) = Frame::decode(&bytes).expect("decoded");
        assert_eq!(decoded.body.len(), body.len());
        assert_eq!(used, bytes.len());
    }
}
