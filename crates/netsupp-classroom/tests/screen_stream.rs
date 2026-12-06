//! The teacher's live picture from the encoder to the student's decoder,
//! through the real protocol frame: what the wire carries is one H.264
//! access unit, and the student turns it back into the same size of picture.

use netsupp_protocol::{Frame, Message};

fn moving_picture(width: usize, height: usize, step: usize) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(width * height * 3);
    for _row in 0..height {
        for column in 0..width {
            let lit = (column + step) % 64 < 32;
            if lit {
                rgb.extend_from_slice(&[240, 240, 235]);
            } else {
                rgb.extend_from_slice(&[20, 40, 120]);
            }
        }
    }
    rgb
}

#[test]
fn a_live_picture_crosses_the_wire() {
    let (width, height) = (320, 180);
    let mut encoder =
        netsupp_win::screen_codec::VideoEncoder::new(width, height).expect("an encoder");
    let mut decoder = netsupp_win::screen_codec::VideoDecoder::new();
    let mut shown = 0;
    for step in [0usize, 16, 32] {
        let rgb = moving_picture(width, height, step);
        let data = encoder.encode(width, height, &rgb).expect("encoded");
        let message = Message::Screen {
            width: width as u16,
            height: height as u16,
            seq: step as u32,
            keyframe: netsupp_win::screen_codec::is_keyframe(&data),
            data,
        };
        let bytes = message
            .to_frame()
            .expect("a picture fits one body")
            .encode();
        let (frame, used) = Frame::decode(&bytes).expect("the frame is intact");
        assert_eq!(used, bytes.len());
        let back = Message::from_frame(&frame).expect("the frame is a message");
        let Message::Screen {
            width: received_width,
            height: received_height,
            data,
            ..
        } = back
        else {
            panic!("a screen picture came back as another message");
        };
        let (decoded_width, decoded_height, decoded) =
            decoder.decode(&data).expect("the student decodes it");
        assert_eq!(decoded_width, received_width as usize);
        assert_eq!(decoded_height, received_height as usize);
        assert_eq!(decoded.len(), width * height * 3);
        shown += 1;
    }
    assert_eq!(shown, 3);
}
