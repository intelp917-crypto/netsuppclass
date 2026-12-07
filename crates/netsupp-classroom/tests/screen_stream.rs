//! The teacher's live picture from the encoder to the student's window,
//! through the real protocol frame: what the wire carries is one picture cut
//! into two H.264 access units, and the student turns both back into one
//! picture at the right rows.
//!
//! This is the path the share runs thirty times a second, so it is checked
//! over many frames of motion: every picture must decode, and the two halves
//! must meet exactly at the row the second one claims.

use std::net::{TcpListener, TcpStream};

use netsupp_protocol::message::ScreenPart;
use netsupp_protocol::{Frame, Message};
use netsupp_win::screen::Desktop;
use netsupp_win::screen_codec::{Tiles, VideoDecoder, VideoEncoder, is_keyframe};

/// A desktop with a band that moves sideways: something for the motion search
/// to track, like a page being scrolled.
fn desktop(width: usize, height: usize, step: usize) -> Vec<u8> {
    let mut bgra = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        let dark = row > height / 3 && row < height / 2;
        for column in 0..width {
            let lit = (column + step) % 64 < 32;
            let (r, g, b) = if dark && lit {
                (232, 226, 214)
            } else {
                (18, 22, 30)
            };
            bgra.extend_from_slice(&[b, g, r, 255]);
        }
    }
    bgra
}

#[test]
fn a_live_picture_crosses_the_wire_in_two_halves() {
    let (width, height) = (320, 180);
    let mut tiles_encoder: Vec<VideoEncoder> = Vec::new();
    let mut decoder = VideoDecoder::new();
    let mut picture = vec![0u8; width * height * 4];
    let mut shown = 0;
    for step in (0..600).step_by(10) {
        let source = desktop(width, height, step);
        let parsed = Desktop {
            pixels: &source,
            width,
            height,
            pitch: width,
        };
        let tiles = Tiles::from_desktop(&parsed, width, height, 2).expect("the desktop converts");
        if tiles_encoder.len() != tiles.frames.len() {
            tiles_encoder = tiles
                .frames
                .iter()
                .map(|frame| VideoEncoder::new(frame.width, frame.height).expect("an encoder"))
                .collect();
        }
        let mut parts = Vec::new();
        let mut top = 0u16;
        for (encoder, frame) in tiles_encoder.iter_mut().zip(&tiles.frames) {
            let data = encoder.encode_yuv(frame).expect("encoded");
            parts.push(ScreenPart {
                top,
                rows: frame.height as u16,
                data,
            });
            top += frame.height as u16;
        }
        let message = Message::Screen {
            width: width as u16,
            height: height as u16,
            seq: step as u32,
            keyframe: parts.first().is_some_and(|part| is_keyframe(&part.data)),
            parts,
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
            parts,
            ..
        } = back
        else {
            panic!("a screen picture came back as another message");
        };
        assert_eq!(received_width as usize, width);
        assert_eq!(received_height as usize, height);
        assert_eq!(parts.len(), 2, "both halves travel in one picture");
        assert_eq!(parts[0].top, 0);
        assert_eq!(parts[1].top, (height / 2) as u16);
        for part in &parts {
            decoder
                .decode_bgra_into(&part.data, &mut picture, width, usize::from(part.top))
                .expect("the student decodes the half");
        }
        shown += 1;
    }
    assert_eq!(shown, 60, "every picture of the run arrived");
    // The dark interface must come back dark and opaque: a picture decoded in
    // the wrong place or with a stale reference would not.
    let corner = &picture[..4];
    assert_eq!(corner[3], 255, "the picture is opaque");
    assert!(
        corner[0] < 60 && corner[1] < 60 && corner[2] < 60,
        "the dark page stays dark"
    );
}

#[test]
fn a_still_desktop_is_not_a_new_picture() {
    let (width, height) = (160, 96);
    let source = desktop(width, height, 0);
    let parsed = Desktop {
        pixels: &source,
        width,
        height,
        pitch: width,
    };
    let first = Tiles::from_desktop(&parsed, width, height, 2).expect("tiles");
    let same = Tiles::from_desktop(&parsed, width, height, 2).expect("tiles");
    assert!(first.same_pixels(&same));
    let moved = desktop(width, height, 8);
    let parsed = Desktop {
        pixels: &moved,
        width,
        height,
        pitch: width,
    };
    let other = Tiles::from_desktop(&parsed, width, height, 2).expect("tiles");
    assert!(!first.same_pixels(&other));
}
/// The whole path over a real TCP connection on loopback: the console's writer
/// puts 120 whole pictures on the wire, the student's reader takes them off
/// and decodes both halves of every one. Nothing may be lost, and every
/// picture must decode — a picture that does not is the "black pieces" a
/// student used to see.
#[test]
fn a_hundred_and_twenty_pictures_cross_a_real_connection() {
    let (width, height) = (320, 180);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = listener.local_addr().expect("the port's address");
    let sender = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(address).expect("the student's port");
        let _ = stream.set_nodelay(true);
        let mut encoders: Vec<VideoEncoder> = Vec::new();
        for step in (0..1200).step_by(10) {
            let source = desktop(width, height, step);
            let parsed = Desktop {
                pixels: &source,
                width,
                height,
                pitch: width,
            };
            let tiles = Tiles::from_desktop(&parsed, width, height, 2).expect("tiles");
            if encoders.len() != tiles.frames.len() {
                encoders = tiles
                    .frames
                    .iter()
                    .map(|frame| VideoEncoder::new(frame.width, frame.height).expect("encoder"))
                    .collect();
            }
            let mut parts = Vec::new();
            let mut top = 0u16;
            for (encoder, frame) in encoders.iter_mut().zip(&tiles.frames) {
                let data = encoder.encode_yuv(frame).expect("encoded");
                parts.push(ScreenPart {
                    top,
                    rows: frame.height as u16,
                    data,
                });
                top += frame.height as u16;
            }
            let message = Message::Screen {
                width: width as u16,
                height: height as u16,
                seq: step as u32,
                keyframe: parts.first().is_some_and(|part| is_keyframe(&part.data)),
                parts,
            };
            let frame = message.to_frame().expect("a picture fits one body");
            if netsupp_classroom::wire::write(&mut stream, &frame).is_err() {
                return;
            }
        }
        // The end of the share, the way the console sends it.
        let stop = Message::Screen {
            width: 0,
            height: 0,
            seq: u32::MAX,
            keyframe: false,
            parts: Vec::new(),
        };
        let _ = netsupp_classroom::wire::write(&mut stream, &stop.to_frame().expect("stop"));
    });

    let (mut stream, _) = listener.accept().expect("the writer connects");
    let mut decoder = VideoDecoder::new();
    let mut picture = vec![0u8; width * height * 4];
    let mut shown = 0;
    loop {
        let frame = netsupp_classroom::wire::read(&mut stream).expect("a frame arrives");
        let message = Message::from_frame(&frame).expect("the frame is a message");
        let Message::Screen {
            width: received_width,
            height: received_height,
            parts,
            ..
        } = message
        else {
            panic!("a screen picture came back as another message");
        };
        if received_width == 0 || received_height == 0 {
            break;
        }
        assert_eq!(parts.len(), 2);
        for part in &parts {
            decoder
                .decode_bgra_into(&part.data, &mut picture, width, usize::from(part.top))
                .expect("every picture crosses the wire decodable");
        }
        shown += 1;
    }
    sender.join().expect("the writer finished");
    assert_eq!(shown, 120, "every picture crossed the connection");
    let corner = &picture[..4];
    assert_eq!(corner[3], 255, "the last picture is whole");
    assert!(corner[0] < 60, "and it is the dark page, not a smear");
}
