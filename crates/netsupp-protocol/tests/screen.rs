//! The teacher's live screen: one picture cut into tiles, each an H.264 access
//! unit of its own, plus the empty frame that ends a share and the student's
//! request for a fresh keyframe.

use netsupp_protocol::message::ScreenPart;
use netsupp_protocol::{Frame, Message, ProtocolError};

fn round_trip(message: Message) {
    let bytes = message.to_frame().expect("a small message").encode();
    let (frame, _used) = Frame::decode(&bytes).expect("decoded");
    let back = Message::from_frame(&frame).expect("the frame is a message");
    assert_eq!(back, message);
}

fn part(top: u16, rows: u16) -> ScreenPart {
    ScreenPart {
        top,
        rows,
        data: vec![0, 0, 0, 1, 0x65, 9, 8, 7],
    }
}

#[test]
fn a_single_tile_round_trips() {
    round_trip(Message::Screen {
        width: 1280,
        height: 720,
        seq: 42,
        keyframe: true,
        parts: vec![part(0, 720)],
    });
}

#[test]
fn both_halves_of_a_picture_arrive_in_order() {
    let mut second = part(450, 450);
    second.data = vec![
        9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9,
    ];
    round_trip(Message::Screen {
        width: 1600,
        height: 900,
        seq: 7,
        keyframe: false,
        parts: vec![part(0, 450), second],
    });
}

#[test]
fn a_keyframe_request_round_trips() {
    round_trip(Message::ScreenKeyframe);
}

#[test]
fn an_empty_frame_ends_the_share() {
    round_trip(Message::Screen {
        width: 0,
        height: 0,
        seq: 9,
        keyframe: false,
        parts: Vec::new(),
    });
}

#[test]
fn a_frame_larger_than_says_is_refused() {
    let mut bytes = Message::Screen {
        width: 2,
        height: 2,
        seq: 1,
        keyframe: false,
        parts: vec![ScreenPart {
            top: 0,
            rows: 2,
            data: vec![1, 2, 3, 4],
        }],
    }
    .to_frame()
    .expect("a small message")
    .encode();
    bytes.pop();
    assert!(Frame::decode(&bytes).is_err());
}

#[test]
fn a_picture_larger_than_the_limit_is_refused() {
    let screen = Message::Screen {
        width: 1280,
        height: 720,
        seq: 1,
        keyframe: true,
        parts: vec![ScreenPart {
            top: 0,
            rows: 720,
            data: vec![0; netsupp_protocol::frame::MAX_BODY],
        }],
    };
    assert!(screen.to_frame().is_err());
}

#[test]
fn a_picture_without_tiles_is_refused() {
    let body = Message::Screen {
        width: 100,
        height: 100,
        seq: 1,
        keyframe: false,
        parts: Vec::new(),
    }
    .to_frame()
    .expect("a small message")
    .encode();
    let (frame, _) = Frame::decode(&body).expect("decoded");
    assert!(matches!(
        Message::from_frame(&frame),
        Err(ProtocolError::Message(_))
    ));
}

#[test]
fn tiles_that_leave_a_band_of_the_picture_are_refused() {
    // The second tile starts at 500 instead of 450: a student that drew it
    // would keep fifty rows of the previous frame.
    let body = Message::Screen {
        width: 1600,
        height: 900,
        seq: 2,
        keyframe: false,
        parts: vec![part(0, 450), part(500, 400)],
    }
    .to_frame()
    .expect("a small message")
    .encode();
    let (frame, _) = Frame::decode(&body).expect("decoded");
    assert!(matches!(
        Message::from_frame(&frame),
        Err(ProtocolError::Message(_))
    ));
}

#[test]
fn tiles_that_do_not_reach_the_bottom_are_refused() {
    let body = Message::Screen {
        width: 1600,
        height: 900,
        seq: 2,
        keyframe: false,
        parts: vec![part(0, 450)],
    }
    .to_frame()
    .expect("a small message")
    .encode();
    let (frame, _) = Frame::decode(&body).expect("decoded");
    assert!(matches!(
        Message::from_frame(&frame),
        Err(ProtocolError::Message(_))
    ));
}
