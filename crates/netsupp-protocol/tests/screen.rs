//! The teacher's screen frame: the same small RGB picture the students send
//! up, in the other direction, plus the empty frame that ends a share.

use netsupp_protocol::{Frame, Message};

fn round_trip(message: Message) {
    let bytes = message.to_frame().expect("a small message").encode();
    let (frame, _used) = Frame::decode(&bytes).expect("decoded");
    let back = Message::from_frame(&frame).expect("the frame is a message");
    assert_eq!(back, message);
}

#[test]
fn a_screen_frame_round_trips() {
    round_trip(Message::Screen {
        width: 2,
        height: 1,
        rgb: vec![9, 8, 7, 6, 5, 4],
    });
}

#[test]
fn an_empty_frame_ends_the_share() {
    round_trip(Message::Screen {
        width: 0,
        height: 0,
        rgb: Vec::new(),
    });
}

#[test]
fn a_frame_larger_than_says_is_refused() {
    let mut bytes = Message::Screen {
        width: 2,
        height: 2,
        rgb: vec![0; 12],
    }
    .to_frame()
    .expect("a small message")
    .encode();
    bytes.pop();
    assert!(Frame::decode(&bytes).is_err());
}

#[test]
fn a_frame_over_the_limit_is_refused() {
    // 200 x 200 x 3 is 120,000 bytes, over the 63,000-byte picture the
    // reader accepts; the frame is refused before it is written.
    let screen = Message::Screen {
        width: 200,
        height: 200,
        rgb: vec![0; 200 * 200 * 3],
    };
    assert!(screen.to_frame().is_err());
}
