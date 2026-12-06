//! The messages a frame can carry.
//!
//! Version 4 starts with the ping, the hello, the welcome and the health
//! report: enough for one student to join a class, be accepted and keep
//! telling the teacher it is alive. Every later message is added one at a
//! time, with its own test and its own row in `docs/PROTOCOL.md`.

use netsupp_core::DeviceId;

use crate::frame::{Frame, ProtocolError, VERSION};

const KIND_PING: u8 = 1;
const KIND_PONG: u8 = 2;
const KIND_HELLO: u8 = 10;
const KIND_WELCOME: u8 = 11;
const KIND_HEALTH: u8 = 12;
const KIND_THUMBNAIL: u8 = 13;
const KIND_COMMAND: u8 = 20;
const KIND_COMMAND_RESULT: u8 = 21;
const KIND_FILE_OFFER: u8 = 22;
const KIND_FILE_CHUNK: u8 = 23;
const KIND_FILE_DONE: u8 = 24;
const KIND_FILE_RESULT: u8 = 25;
const KIND_ASK_HELP: u8 = 26;
const KIND_LESSON: u8 = 27;
const KIND_LESSON_RESULT: u8 = 28;
const KIND_ASSIGNMENT: u8 = 29;
const KIND_ASSIGNMENT_RESULT: u8 = 30;
const KIND_INVENTORY: u8 = 31;
const KIND_SCREEN: u8 = 32;

const NUMBER_LEN: usize = 8;
const MAX_NAME: usize = 64;
const MAX_REASON: usize = 255;

/// The largest thumbnail one frame may carry: a 640 × 360 JPEG is about
/// 30 KB, and the cap leaves room for a noisy screen.
pub const MAX_THUMBNAIL: usize = 300_000;

/// A file name in one offer, and the SHA-256 text next to it.
pub const MAX_FILE_NAME: usize = 128;
pub const MAX_HASH: usize = 64;
pub const MAX_KIND: usize = 32;
pub const MAX_TEXT: usize = 255;
pub const MAX_DETAIL: usize = 255;

/// A lesson's title and body. The body gets two length bytes, so a lesson
/// can hold a few paragraphs instead of one line.
pub const MAX_LESSON_TITLE: usize = 64;
pub const MAX_LESSON_TEXT: usize = 1024;

/// An assignment's title and body, and the deadline it carries in epoch ms.
pub const MAX_ASSIGNMENT_TITLE: usize = 64;
pub const MAX_ASSIGNMENT_TEXT: usize = 1024;

/// The inventory fields are short labels, not documents.
pub const MAX_INVENTORY_HOSTNAME: usize = 64;
pub const MAX_INVENTORY_OS: usize = 64;
pub const MAX_INVENTORY_IP: usize = 64;
pub const MAX_INVENTORY_USER: usize = 64;
pub const MAX_INVENTORY_ROOM: usize = 64;
pub const MAX_INVENTORY_SSID: usize = 32;

/// One chunk stays well inside the 64 KiB frame body.
pub const MAX_CHUNK: usize = 48 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Ping {
        nonce: u64,
    },
    Pong {
        nonce: u64,
    },
    /// A student asks to join a class. Nothing is typed by hand: the agent
    /// announces itself and the teacher's console takes it in.
    Hello {
        version: u16,
        device: DeviceId,
        name: String,
    },
    /// The teacher's answer to one hello.
    Welcome {
        accepted: bool,
        reason: String,
    },
    /// What a student keeps reporting while it is connected.
    Health {
        uptime_secs: u64,
        user: String,
    },
    /// One small live picture of the student's screen: a JPEG, so the wall
    /// carries sixteen times the pixels of the old raw 160 × 90 picture.
    Thumbnail {
        width: u16,
        height: u16,
        data: Vec<u8>,
    },
    /// One compressed picture of the teacher's screen, in the other
    /// direction from [`Self::Thumbnail`]. A zero width is the end of the
    /// share, not a black picture; `data` is one H.264 Annex-B access unit.
    Screen {
        width: u16,
        height: u16,
        seq: u32,
        keyframe: bool,
        data: Vec<u8>,
    },
    /// One order from the teacher to one student, with an id so the answer
    /// can be matched to it.
    Command {
        id: u64,
        kind: String,
        text: String,
    },
    /// What the student did with one command.
    CommandResult {
        id: u64,
        ok: bool,
        detail: String,
    },
    /// A file the teacher is about to send: name, size and the SHA-256 the
    /// student must find after the last chunk.
    FileOffer {
        id: u64,
        name: String,
        size: u64,
        sha256: String,
    },
    FileChunk {
        id: u64,
        offset: u64,
        data: Vec<u8>,
    },
    FileDone {
        id: u64,
    },
    /// The student's answer: accepted, written under `received/`, or refused.
    FileResult {
        id: u64,
        ok: bool,
        detail: String,
    },
    /// A request for help that waited on the student's own disk while the
    /// teacher was away; it leaves when the class is reachable again.
    AskHelp {
        text: String,
    },
    /// One lesson the teacher gives the class: a short title and its text.
    Lesson {
        id: u64,
        title: String,
        text: String,
    },
    /// What the student did with one lesson: saved under `lessons/`, or why
    /// it was refused.
    LessonResult {
        id: u64,
        ok: bool,
        detail: String,
    },
    /// One assignment with its deadline in epoch milliseconds: the student
    /// saves it anyway and says whether it was before the deadline.
    Assignment {
        id: u64,
        title: String,
        text: String,
        due_ms: u64,
    },
    /// What the student did with one assignment: saved under
    /// `assignments/`, and whether it arrived before its deadline.
    AssignmentResult {
        id: u64,
        ok: bool,
        detail: String,
    },
    /// What the student's machine reports about itself in user mode. The
    /// console shows these facts; none of them is a keystroke or a page body.
    Inventory {
        hostname: String,
        os: String,
        ip: String,
        user: String,
        room: String,
        battery_percent: Option<u8>,
        wifi_ssid: Option<String>,
        wifi_signal: Option<u8>,
        usb_count: Option<u8>,
    },
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Message::Ping { nonce } => {
                out.push(KIND_PING);
                out.extend_from_slice(&nonce.to_be_bytes());
            }
            Message::Pong { nonce } => {
                out.push(KIND_PONG);
                out.extend_from_slice(&nonce.to_be_bytes());
            }
            Message::Hello {
                version,
                device,
                name,
            } => {
                out.push(KIND_HELLO);
                out.extend_from_slice(&version.to_be_bytes());
                out.extend_from_slice(device.as_bytes());
                put_str(&mut out, name);
            }
            Message::Welcome { accepted, reason } => {
                out.push(KIND_WELCOME);
                out.push(u8::from(*accepted));
                put_str(&mut out, reason);
            }
            Message::Health { uptime_secs, user } => {
                out.push(KIND_HEALTH);
                out.extend_from_slice(&uptime_secs.to_be_bytes());
                put_str(&mut out, user);
            }
            Message::Thumbnail {
                width,
                height,
                data,
            } => {
                out.push(KIND_THUMBNAIL);
                out.extend_from_slice(&width.to_be_bytes());
                out.extend_from_slice(&height.to_be_bytes());
                out.extend_from_slice(data);
            }
            Message::Screen {
                width,
                height,
                seq,
                keyframe,
                data,
            } => {
                out.push(KIND_SCREEN);
                out.extend_from_slice(&width.to_be_bytes());
                out.extend_from_slice(&height.to_be_bytes());
                out.extend_from_slice(&seq.to_be_bytes());
                out.push(u8::from(*keyframe));
                out.extend_from_slice(data);
            }
            Message::Command { id, kind, text } => {
                out.push(KIND_COMMAND);
                out.extend_from_slice(&id.to_be_bytes());
                put_str(&mut out, kind);
                put_str(&mut out, text);
            }
            Message::CommandResult { id, ok, detail } => {
                out.push(KIND_COMMAND_RESULT);
                out.extend_from_slice(&id.to_be_bytes());
                out.push(u8::from(*ok));
                put_str(&mut out, detail);
            }
            Message::FileOffer {
                id,
                name,
                size,
                sha256,
            } => {
                out.push(KIND_FILE_OFFER);
                out.extend_from_slice(&id.to_be_bytes());
                put_str(&mut out, name);
                out.extend_from_slice(&size.to_be_bytes());
                put_str(&mut out, sha256);
            }
            Message::FileChunk { id, offset, data } => {
                out.push(KIND_FILE_CHUNK);
                out.extend_from_slice(&id.to_be_bytes());
                out.extend_from_slice(&offset.to_be_bytes());
                out.extend_from_slice(&(data.len() as u16).to_be_bytes());
                out.extend_from_slice(data);
            }
            Message::FileDone { id } => {
                out.push(KIND_FILE_DONE);
                out.extend_from_slice(&id.to_be_bytes());
            }
            Message::FileResult { id, ok, detail } => {
                out.push(KIND_FILE_RESULT);
                out.extend_from_slice(&id.to_be_bytes());
                out.push(u8::from(*ok));
                put_str(&mut out, detail);
            }
            Message::AskHelp { text } => {
                out.push(KIND_ASK_HELP);
                put_str(&mut out, text);
            }
            Message::Lesson { id, title, text } => {
                out.push(KIND_LESSON);
                out.extend_from_slice(&id.to_be_bytes());
                put_str(&mut out, title);
                put_str16(&mut out, text);
            }
            Message::LessonResult { id, ok, detail } => {
                out.push(KIND_LESSON_RESULT);
                out.extend_from_slice(&id.to_be_bytes());
                out.push(u8::from(*ok));
                put_str(&mut out, detail);
            }
            Message::Assignment {
                id,
                title,
                text,
                due_ms,
            } => {
                out.push(KIND_ASSIGNMENT);
                out.extend_from_slice(&id.to_be_bytes());
                put_str(&mut out, title);
                put_str16(&mut out, text);
                out.extend_from_slice(&due_ms.to_be_bytes());
            }
            Message::AssignmentResult { id, ok, detail } => {
                out.push(KIND_ASSIGNMENT_RESULT);
                out.extend_from_slice(&id.to_be_bytes());
                out.push(u8::from(*ok));
                put_str(&mut out, detail);
            }
            Message::Inventory {
                hostname,
                os,
                ip,
                user,
                room,
                battery_percent,
                wifi_ssid,
                wifi_signal,
                usb_count,
            } => {
                out.push(KIND_INVENTORY);
                put_str(&mut out, hostname);
                put_str(&mut out, os);
                put_str(&mut out, ip);
                put_str(&mut out, user);
                put_str(&mut out, room);
                out.push(battery_percent.unwrap_or(255));
                put_str(&mut out, wifi_ssid.as_deref().unwrap_or(""));
                out.push(wifi_signal.unwrap_or(0));
                out.push(usb_count.unwrap_or(255));
            }
        }
        out
    }

    pub fn decode(body: &[u8]) -> Result<Self, ProtocolError> {
        let Some((&kind, rest)) = body.split_first() else {
            return Err(ProtocolError::Message("a message has no kind byte"));
        };
        let mut at = 0;
        let message = match kind {
            KIND_PING => Message::Ping {
                nonce: number(rest, &mut at)?,
            },
            KIND_PONG => Message::Pong {
                nonce: number(rest, &mut at)?,
            },
            KIND_HELLO => {
                let version = u16::from_be_bytes([byte(rest, &mut at)?, byte(rest, &mut at)?]);
                if version > VERSION {
                    return Err(ProtocolError::Version(version));
                }
                let mut device = [0u8; DeviceId::BYTES];
                for slot in &mut device {
                    *slot = byte(rest, &mut at)?;
                }
                let name = string(rest, &mut at, MAX_NAME)?;
                Message::Hello {
                    version,
                    device: DeviceId::from_bytes(device),
                    name,
                }
            }
            KIND_WELCOME => {
                let accepted = byte(rest, &mut at)? != 0;
                let reason = string(rest, &mut at, MAX_REASON)?;
                Message::Welcome { accepted, reason }
            }
            KIND_HEALTH => Message::Health {
                uptime_secs: number(rest, &mut at)?,
                user: string(rest, &mut at, MAX_NAME)?,
            },
            KIND_THUMBNAIL => {
                let width = u16::from_be_bytes([byte(rest, &mut at)?, byte(rest, &mut at)?]);
                let height = u16::from_be_bytes([byte(rest, &mut at)?, byte(rest, &mut at)?]);
                if width == 0 || height == 0 || width > 4096 || height > 4096 {
                    return Err(ProtocolError::Message("the thumbnail size is out of range"));
                }
                let data = rest[at..].to_vec();
                if data.is_empty() || data.len() > MAX_THUMBNAIL {
                    return Err(ProtocolError::Message("the thumbnail is over its limit"));
                }
                at = rest.len();
                Message::Thumbnail {
                    width,
                    height,
                    data,
                }
            }
            KIND_SCREEN => {
                let width = u16::from_be_bytes([byte(rest, &mut at)?, byte(rest, &mut at)?]);
                let height = u16::from_be_bytes([byte(rest, &mut at)?, byte(rest, &mut at)?]);
                let seq = u32::from_be_bytes([
                    byte(rest, &mut at)?,
                    byte(rest, &mut at)?,
                    byte(rest, &mut at)?,
                    byte(rest, &mut at)?,
                ]);
                let keyframe = byte(rest, &mut at)? != 0;
                if width == 0 || height == 0 {
                    if rest.len() != at {
                        return Err(ProtocolError::Message(
                            "the end of a share carries no picture",
                        ));
                    }
                    return Ok(Message::Screen {
                        width: 0,
                        height: 0,
                        seq,
                        keyframe: false,
                        data: Vec::new(),
                    });
                }
                if width > 4096 || height > 4096 {
                    return Err(ProtocolError::Message("the screen frame is out of range"));
                }
                if rest.len() == at {
                    return Err(ProtocolError::Message("the screen frame carries no data"));
                }
                let data = rest[at..].to_vec();
                at = rest.len();
                Message::Screen {
                    width,
                    height,
                    seq,
                    keyframe,
                    data,
                }
            }
            KIND_COMMAND => Message::Command {
                id: number(rest, &mut at)?,
                kind: string(rest, &mut at, MAX_KIND)?,
                text: string(rest, &mut at, MAX_TEXT)?,
            },
            KIND_COMMAND_RESULT => Message::CommandResult {
                id: number(rest, &mut at)?,
                ok: byte(rest, &mut at)? != 0,
                detail: string(rest, &mut at, MAX_DETAIL)?,
            },
            KIND_FILE_OFFER => Message::FileOffer {
                id: number(rest, &mut at)?,
                name: string(rest, &mut at, MAX_FILE_NAME)?,
                size: number(rest, &mut at)?,
                sha256: string(rest, &mut at, MAX_HASH)?,
            },
            KIND_FILE_CHUNK => {
                let id = number(rest, &mut at)?;
                let offset = number(rest, &mut at)?;
                let length =
                    u16::from_be_bytes([byte(rest, &mut at)?, byte(rest, &mut at)?]) as usize;
                if length > MAX_CHUNK {
                    return Err(ProtocolError::Message("the file chunk is over its limit"));
                }
                let end = at + length;
                let data = rest
                    .get(at..end)
                    .ok_or(ProtocolError::Message(
                        "the file chunk is shorter than it says",
                    ))?
                    .to_vec();
                at = end;
                Message::FileChunk { id, offset, data }
            }
            KIND_FILE_DONE => Message::FileDone {
                id: number(rest, &mut at)?,
            },
            KIND_FILE_RESULT => Message::FileResult {
                id: number(rest, &mut at)?,
                ok: byte(rest, &mut at)? != 0,
                detail: string(rest, &mut at, MAX_DETAIL)?,
            },
            KIND_ASK_HELP => Message::AskHelp {
                text: string(rest, &mut at, MAX_TEXT)?,
            },
            KIND_LESSON => Message::Lesson {
                id: number(rest, &mut at)?,
                title: string(rest, &mut at, MAX_LESSON_TITLE)?,
                text: string16(rest, &mut at, MAX_LESSON_TEXT)?,
            },
            KIND_LESSON_RESULT => Message::LessonResult {
                id: number(rest, &mut at)?,
                ok: byte(rest, &mut at)? != 0,
                detail: string(rest, &mut at, MAX_DETAIL)?,
            },
            KIND_ASSIGNMENT => Message::Assignment {
                id: number(rest, &mut at)?,
                title: string(rest, &mut at, MAX_ASSIGNMENT_TITLE)?,
                text: string16(rest, &mut at, MAX_ASSIGNMENT_TEXT)?,
                due_ms: number(rest, &mut at)?,
            },
            KIND_ASSIGNMENT_RESULT => Message::AssignmentResult {
                id: number(rest, &mut at)?,
                ok: byte(rest, &mut at)? != 0,
                detail: string(rest, &mut at, MAX_DETAIL)?,
            },
            KIND_INVENTORY => {
                let hostname = string(rest, &mut at, MAX_INVENTORY_HOSTNAME)?;
                let os = string(rest, &mut at, MAX_INVENTORY_OS)?;
                let ip = string(rest, &mut at, MAX_INVENTORY_IP)?;
                let user = string(rest, &mut at, MAX_INVENTORY_USER)?;
                let room = string(rest, &mut at, MAX_INVENTORY_ROOM)?;
                let battery = byte(rest, &mut at)?;
                let wifi_ssid = string(rest, &mut at, MAX_INVENTORY_SSID)?;
                let wifi_signal = byte(rest, &mut at)?;
                let usb_count = byte(rest, &mut at)?;
                Message::Inventory {
                    hostname,
                    os,
                    ip,
                    user,
                    room,
                    battery_percent: (battery <= 100).then_some(battery),
                    wifi_ssid: (!wifi_ssid.is_empty()).then_some(wifi_ssid),
                    wifi_signal: (wifi_signal > 0).then_some(wifi_signal),
                    usb_count: (usb_count != 255).then_some(usb_count),
                }
            }
            _ => return Err(ProtocolError::Message("the message kind is unknown")),
        };
        if at != rest.len() {
            return Err(ProtocolError::Message("the message carries extra bytes"));
        }
        Ok(message)
    }

    pub fn to_frame(&self) -> Result<Frame, ProtocolError> {
        Frame::new(self.encode())
    }

    pub fn from_frame(frame: &Frame) -> Result<Self, ProtocolError> {
        Self::decode(&frame.body)
    }
}

fn put_str(out: &mut Vec<u8>, text: &str) {
    out.push(text.len() as u8);
    out.extend_from_slice(text.as_bytes());
}

fn put_str16(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u16).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn byte(input: &[u8], at: &mut usize) -> Result<u8, ProtocolError> {
    let value = *input.get(*at).ok_or(ProtocolError::Message(
        "the message is shorter than it says",
    ))?;
    *at += 1;
    Ok(value)
}

fn number(input: &[u8], at: &mut usize) -> Result<u64, ProtocolError> {
    let mut bytes = [0u8; NUMBER_LEN];
    for slot in &mut bytes {
        *slot = byte(input, at)?;
    }
    Ok(u64::from_be_bytes(bytes))
}

fn string16(input: &[u8], at: &mut usize, max: usize) -> Result<String, ProtocolError> {
    let len = u16::from_be_bytes([byte(input, at)?, byte(input, at)?]) as usize;
    if len > max {
        return Err(ProtocolError::Message("a text field is over its limit"));
    }
    let end = *at + len;
    let slice = input.get(*at..end).ok_or(ProtocolError::Message(
        "the message is shorter than it says",
    ))?;
    *at = end;
    std::str::from_utf8(slice)
        .map(str::to_string)
        .map_err(|_| ProtocolError::Message("a text field is not valid UTF-8"))
}

fn string(input: &[u8], at: &mut usize, max: usize) -> Result<String, ProtocolError> {
    let len = byte(input, at)? as usize;
    if len > max {
        return Err(ProtocolError::Message("a text field is over its limit"));
    }
    let end = *at + len;
    let slice = input.get(*at..end).ok_or(ProtocolError::Message(
        "the message is shorter than it says",
    ))?;
    *at = end;
    std::str::from_utf8(slice)
        .map(str::to_string)
        .map_err(|_| ProtocolError::Message("a text field is not valid UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> DeviceId {
        DeviceId::from_bytes([4u8; 16])
    }

    fn hello() -> Message {
        Message::Hello {
            version: VERSION,
            device: device(),
            name: "کلاس ۱۰۲".to_string(),
        }
    }

    fn round_trip(message: Message) {
        let frame = message.to_frame().expect("a small message");
        let (decoded, _) = Frame::decode(&frame.encode()).expect("our own frame");
        assert_eq!(Message::from_frame(&decoded), Ok(message));
    }

    #[test]
    fn every_message_round_trips() {
        round_trip(Message::Ping { nonce: 1 });
        round_trip(Message::Pong { nonce: 2 });
        round_trip(hello());
        round_trip(Message::Welcome {
            accepted: true,
            reason: String::new(),
        });
        round_trip(Message::Health {
            uptime_secs: 9,
            user: "دانش‌آموز".to_string(),
        });
        round_trip(Message::Thumbnail {
            width: 640,
            height: 360,
            data: vec![0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9],
        });
        round_trip(Message::Command {
            id: 7,
            kind: "info".to_string(),
            text: String::new(),
        });
        round_trip(Message::CommandResult {
            id: 7,
            ok: true,
            detail: "uptime=3".to_string(),
        });
        round_trip(Message::FileOffer {
            id: 8,
            name: "درس.pdf".to_string(),
            size: 9,
            sha256: "a".repeat(64),
        });
        round_trip(Message::FileChunk {
            id: 8,
            offset: 0,
            data: vec![7; MAX_CHUNK],
        });
        round_trip(Message::FileDone { id: 8 });
        round_trip(Message::FileResult {
            id: 8,
            ok: false,
            detail: "the hash does not match".to_string(),
        });
        round_trip(Message::AskHelp {
            text: "پرینتر کار نمی‌کند".to_string(),
        });
        round_trip(Message::Lesson {
            id: 9,
            title: "تمرین ۳".to_string(),
            text: "این جمله‌ها از یک درس طولانی‌اند. ".repeat(8),
        });
        round_trip(Message::LessonResult {
            id: 9,
            ok: true,
            detail: "lessons/9-تمرین ۳.txt".to_string(),
        });
        round_trip(Message::Assignment {
            id: 10,
            title: "تکلیف ۴".to_string(),
            text: "این تکلیف تا پایان هفته فرصت دارد. ".repeat(10),
            due_ms: 1_796_000_000_000,
        });
        round_trip(Message::AssignmentResult {
            id: 10,
            ok: false,
            detail: "assignments/10-تکلیف ۴.txt (late)".to_string(),
        });
    }

    #[test]
    fn a_lesson_over_its_limits_is_refused() {
        let title = Message::Lesson {
            id: 1,
            title: "x".repeat(MAX_LESSON_TITLE + 1),
            text: String::new(),
        }
        .encode();
        assert_eq!(
            Message::decode(&title),
            Err(ProtocolError::Message("a text field is over its limit"))
        );

        let text = Message::Lesson {
            id: 1,
            title: "درس".to_string(),
            text: "y".repeat(MAX_LESSON_TEXT + 1),
        }
        .encode();
        assert_eq!(
            Message::decode(&text),
            Err(ProtocolError::Message("a text field is over its limit"))
        );
    }

    #[test]
    fn a_chunk_over_the_limit_is_refused() {
        let large = vec![0u8; MAX_CHUNK + 1];
        let mut bytes = vec![KIND_FILE_CHUNK];
        bytes.extend_from_slice(&1u64.to_be_bytes());
        bytes.extend_from_slice(&0u64.to_be_bytes());
        bytes.extend_from_slice(&(large.len() as u16).to_be_bytes());
        bytes.extend_from_slice(&large);
        assert_eq!(
            Message::decode(&bytes),
            Err(ProtocolError::Message("the file chunk is over its limit"))
        );
    }

    #[test]
    fn an_empty_thumbnail_is_refused() {
        let empty = Message::Thumbnail { width: 0, height: 0, data: Vec::new() };
        assert_eq!(
            Message::decode(&empty.encode()),
            Err(ProtocolError::Message("the thumbnail size is out of range"))
        );

        let no_picture = Message::Thumbnail { width: 640, height: 360, data: Vec::new() };
        assert_eq!(
            Message::decode(&no_picture.encode()),
            Err(ProtocolError::Message("the thumbnail is over its limit"))
        );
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
        assert_eq!(
            Message::decode(&[99]),
            Err(ProtocolError::Message("the message kind is unknown"))
        );
    }

    #[test]
    fn a_newer_hello_version_is_refused() {
        let newer = VERSION + 1;
        let body = vec![KIND_HELLO, (newer >> 8) as u8, (newer & 0xff) as u8];
        assert_eq!(
            Message::decode(&body),
            Err(ProtocolError::Version(VERSION + 1)),
            "the version is refused before the rest of the fields are read"
        );
    }

    #[test]
    fn a_truncated_message_is_refused() {
        let body = vec![KIND_HELLO, 0];
        assert!(Message::decode(&body).is_err());
    }

    #[test]
    fn extra_bytes_are_refused() {
        let mut body = hello().encode();
        body.push(0);
        assert_eq!(
            Message::decode(&body),
            Err(ProtocolError::Message("the message carries extra bytes"))
        );
    }
}
