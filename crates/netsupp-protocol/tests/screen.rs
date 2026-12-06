//! The teacher's live screen: H.264 pictures in the other direction from the
//! students' raw thumbnails, plus the empty frame that ends a share.

use netsupp_protocol::{Frame, Message, ProtocolError};

fn round_trip(message: Message) {
    let bytes = message.to_frame().expect("a small message").encode();
    let (frame, _used) = Frame::decode(&bytes).expect("decoded");
    let back = Message::from_frame(&frame).expect("the frame is a message");
    assert_eq!(back, message);
}

#[test]
fn a_screen_picture_round_trips() {
    round_trip(Message::Screen {
        width: 1280,
        height: 720,
        seq: 42,
        keyframe: true,
        data: vec![0, 0, 0, 1, 0x65, 9, 8, 7],
    });
}

#[test]
fn an_empty_frame_ends_the_share() {
    round_trip(Message::Screen {
        width: 0,
        height: 0,
        seq: 9,
        keyframe: false,
        data: Vec::new(),
    });
}

#[test]
fn a_frame_larger_than_says_is_refused() {
    let mut bytes = Message::Screen {
        width: 2,
        height: 2,
        seq: 1,
        keyframe: false,
        data: vec![1, 2, 3, 4],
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
        data: vec![0; netsupp_protocol::frame::MAX_BODY],
    };
    assert!(screen.to_frame().is_err());
}

#[test]
fn a_picture_without_data_is_refused() {
    let body = Message::Screen {
        width: 100,
        height: 100,
        seq: 1,
        keyframe: false,
        data: Vec::new(),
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
