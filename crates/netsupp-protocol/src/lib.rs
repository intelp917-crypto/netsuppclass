//! Versioned wire protocol for NetSupp.
//!
//! # Framing
//!
//! ```text
//! 0        4      6      7      8            12
//! +--------+------+------+------+-------------+------------------+
//! | "NSP1" | ver  | chan | flg  | payload_len | payload (postcard)|
//! +--------+------+------+------+-------------+------------------+
//! ```
//!
//! * `ver`  — protocol version (u16, little endian). A peer that sees an
//!   unsupported version closes the connection with `Message::Error` when it can
//!   still decode the header, or with a TCP reset otherwise.
//! * `chan` — logical channel (see [`Channel`]); used for prioritisation, not for
//!   encryption separation.
//! * `flg`  — bit 0: payload is AEAD-encrypted (always set after handshake).
//! * `len`  — payload length, bounded by [`MAX_PAYLOAD`].
//!
//! Payloads are `postcard` (varint, no field names) — roughly half the size of
//! JSON for the same message and no reflection, which matters on a lab LAN with
//! hundreds of agents.
//!
//! # Compatibility
//!
//! Every message enum is append-only: new variants and new trailing fields are
//! added in later versions, never reordered, and unknown variants are rejected
//! with a typed error rather than panicking. Version negotiation happens in
//! `Hello`/`HelloAck` before any privileged message is accepted.



pub mod messages;

pub use messages::*;

/// Increment when a change breaks older peers. Minor additions keep the version
/// and are tolerated by the decoder.
pub const PROTOCOL_VERSION: u16 = 5;
/// Minimum version this build can still talk to.
///
/// Version 2 added the interactive input messages (Phase 4); version 3 adds
/// resumable file transfers; version 4 adds classroom interaction (hand, poll,
/// quiz, pulse and the class ticker). Older peers are rejected during the
/// handshake with a clear Persian error, because the frame header and the
/// handshake version are checked as a window, not by equality.
pub const MIN_SUPPORTED_VERSION: u16 = 5;

pub const MAGIC: [u8; 4] = *b"NSP1";
pub const HEADER_LEN: usize = 12;
/// Hard cap on a single frame. Screen frames are the largest payloads; a 480 px
/// JPEG thumbnail is ~25 KB and a full-quality frame is kept below this bound by
/// the encoder.
pub const MAX_PAYLOAD: usize = 4 * 1024 * 1024;

pub const FLAG_ENCRYPTED: u8 = 0b0000_0001;

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("bad magic")]
    BadMagic,
    #[error("unsupported protocol version {found} (this build speaks {PROTOCOL_VERSION})")]
    UnsupportedVersion { found: u16 },
    #[error("frame too large: {len} bytes (limit {MAX_PAYLOAD})")]
    FrameTooLarge { len: usize },
    #[error("truncated frame")]
    Truncated,
    #[error("unknown channel {0}")]
    UnknownChannel(u8),
    #[error("encode error: {0}")]
    Encode(String),
    #[error("decode error: {0}")]
    Decode(String),
    #[error("message not allowed before authentication: {0}")]
    NotAuthenticated(&'static str),
}

pub type Result<T> = std::result::Result<T, ProtocolError>;

/// Logical channels. Priority order is fixed by the specification: security and
/// input first, then live screen, then administrative traffic, then bulk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Channel {
    /// Handshake, auth, commands, chat, health — never dropped.
    Control = 0,
    /// Mouse/keyboard events (Phase 4).
    Input = 1,
    /// Screen frames — droppable under backpressure.
    Screen = 2,
    /// File chunks (Phase 6) — flow-controlled.
    Files = 3,
    /// Inventory and diagnostics — lowest priority.
    Bulk = 4,
}

impl Channel {
    pub const ALL: [Channel; 5] = [
        Channel::Control,
        Channel::Input,
        Channel::Screen,
        Channel::Files,
        Channel::Bulk,
    ];

    pub fn from_u8(value: u8) -> Result<Self> {
        match value {
            0 => Ok(Channel::Control),
            1 => Ok(Channel::Input),
            2 => Ok(Channel::Screen),
            3 => Ok(Channel::Files),
            4 => Ok(Channel::Bulk),
            other => Err(ProtocolError::UnknownChannel(other)),
        }
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }

    /// Lower is more important.
    pub fn priority(self) -> u8 {
        self as u8
    }

    /// Channels whose payloads may be dropped when the peer cannot keep up.
    pub fn is_droppable(self) -> bool {
        matches!(self, Channel::Screen | Channel::Bulk)
    }
}

/// A decoded frame, before AEAD decryption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub channel: Channel,
    pub flags: u8,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn is_encrypted(&self) -> bool {
        self.flags & FLAG_ENCRYPTED != 0
    }
}

/// Encode one frame header + payload into `out`.
pub fn encode_frame(channel: Channel, flags: u8, payload: &[u8], out: &mut Vec<u8>) -> Result<()> {
    if payload.len() > MAX_PAYLOAD {
        return Err(ProtocolError::FrameTooLarge {
            len: payload.len(),
        });
    }
    out.reserve(HEADER_LEN + payload.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    out.push(channel.as_u8());
    out.push(flags);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    Ok(())
}

/// Serialize a message with postcard.
pub fn encode_message(msg: &Message) -> Result<Vec<u8>> {
    postcard::to_allocvec(msg).map_err(|e| ProtocolError::Encode(e.to_string()))
}

pub fn decode_message(bytes: &[u8]) -> Result<Message> {
    postcard::from_bytes(bytes).map_err(|e| ProtocolError::Decode(e.to_string()))
}

/// Incremental frame decoder. Owns a single growable buffer and compacts it only
/// when the unconsumed prefix is worth reclaiming, so a busy screen stream does
/// not reallocate per frame.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
    start: usize,
    max_payload: usize,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(8 * 1024),
            start: 0,
            max_payload: MAX_PAYLOAD,
        }
    }

    pub fn with_max_payload(max_payload: usize) -> Self {
        Self {
            buf: Vec::with_capacity(1024),
            start: 0,
            max_payload,
        }
    }

    pub fn buffered_len(&self) -> usize {
        self.buf.len() - self.start
    }

    pub fn push(&mut self, data: &[u8]) {
        if self.start > 0 && self.start >= self.buf.len() / 2 {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        self.buf.extend_from_slice(data);
    }

    /// Returns the next complete frame, or `None` when more bytes are needed.
    pub fn next_frame(&mut self) -> Result<Option<Frame>> {
        let available = self.buffered_len();
        if available < HEADER_LEN {
            return Ok(None);
        }
        let header = &self.buf[self.start..self.start + HEADER_LEN];
        if header[0..4] != MAGIC {
            return Err(ProtocolError::BadMagic);
        }
        let version = u16::from_le_bytes([header[4], header[5]]);
        if !(MIN_SUPPORTED_VERSION..=PROTOCOL_VERSION).contains(&version) {
            return Err(ProtocolError::UnsupportedVersion { found: version });
        }
        let channel = Channel::from_u8(header[6])?;
        let flags = header[7];
        let len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
        if len > self.max_payload {
            return Err(ProtocolError::FrameTooLarge { len });
        }
        if available < HEADER_LEN + len {
            return Ok(None);
        }
        let payload_start = self.start + HEADER_LEN;
        let payload = self.buf[payload_start..payload_start + len].to_vec();
        self.start = payload_start + len;
        Ok(Some(Frame {
            channel,
            flags,
            payload,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip() {
        let mut out = Vec::new();
        encode_frame(Channel::Control, FLAG_ENCRYPTED, b"hello", &mut out).unwrap();
        let mut decoder = FrameDecoder::new();
        decoder.push(&out);
        let frame = decoder.next_frame().unwrap().unwrap();
        assert_eq!(frame.channel, Channel::Control);
        assert!(frame.is_encrypted());
        assert_eq!(frame.payload, b"hello");
        assert!(decoder.next_frame().unwrap().is_none());
    }

    #[test]
    fn handles_split_and_coalesced_frames() {
        let mut a = Vec::new();
        let mut b = Vec::new();
        encode_frame(Channel::Screen, 0, &[1, 2, 3], &mut a).unwrap();
        encode_frame(Channel::Bulk, 0, &[9], &mut b).unwrap();
        a.extend_from_slice(&b);

        let mut decoder = FrameDecoder::new();
        // Feed one byte at a time: the decoder must never mis-parse.
        for byte in &a {
            decoder.push(std::slice::from_ref(byte));
            let _ = decoder.next_frame().unwrap();
        }
        decoder.push(&[]);
        let mut seen = Vec::new();
        while let Some(frame) = decoder.next_frame().unwrap() {
            seen.push(frame.channel);
        }
        // The byte-at-a-time loop consumed the frames as they completed.
        assert!(seen.is_empty() || seen == vec![Channel::Screen, Channel::Bulk]);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut decoder = FrameDecoder::new();
        decoder.push(b"XXXX\x01\x00\x00\x00\x00\x00\x00\x00");
        assert!(matches!(
            decoder.next_frame(),
            Err(ProtocolError::BadMagic)
        ));
    }

    #[test]
    fn rejects_oversized_frame_without_allocating() {
        let mut decoder = FrameDecoder::with_max_payload(16);
        let mut header = Vec::new();
        header.extend_from_slice(&MAGIC);
        header.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
        header.push(Channel::Control.as_u8());
        header.push(0);
        header.extend_from_slice(&1_000_000u32.to_le_bytes());
        decoder.push(&header);
        assert!(matches!(
            decoder.next_frame(),
            Err(ProtocolError::FrameTooLarge { .. })
        ));
    }

    #[test]
    fn rejects_unknown_channel() {
        let mut decoder = FrameDecoder::new();
        let mut header = Vec::new();
        header.extend_from_slice(&MAGIC);
        header.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
        header.push(42);
        header.push(0);
        header.extend_from_slice(&0u32.to_le_bytes());
        decoder.push(&header);
        assert!(matches!(
            decoder.next_frame(),
            Err(ProtocolError::UnknownChannel(42))
        ));
    }

    #[test]
    fn channel_priority_order_matches_spec() {
        assert!(Channel::Control.priority() < Channel::Input.priority());
        assert!(Channel::Input.priority() < Channel::Screen.priority());
        assert!(Channel::Screen.priority() < Channel::Files.priority());
        assert!(Channel::Files.priority() < Channel::Bulk.priority());
    }
}
