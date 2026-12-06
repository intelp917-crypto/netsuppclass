use super::*;

fn device() -> DeviceId {
    DeviceId::from_bytes([4u8; 16])
}

fn hello() -> Message {
    Message::Hello {
        version: VERSION,
        device: device(),
        name: "کلاس ۱۰۲".to_string(),
        public_key: [7u8; 32],
        signature: [9u8; 64],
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
    round_trip(Message::Challenge { nonce: [3u8; 32] });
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
    let empty = Message::Thumbnail {
        width: 0,
        height: 0,
        data: Vec::new(),
    };
    assert_eq!(
        Message::decode(&empty.encode()),
        Err(ProtocolError::Message("the thumbnail size is out of range"))
    );

    let no_picture = Message::Thumbnail {
        width: 640,
        height: 360,
        data: Vec::new(),
    };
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
fn an_overlong_command_is_refused_instead_of_truncated() {
    let long = Message::Command {
        id: 1,
        kind: "message".to_string(),
        text: "x".repeat(MAX_TEXT + 1),
    };
    assert_eq!(
        long.to_frame(),
        Err(ProtocolError::Message("a text field is over its limit"))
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
