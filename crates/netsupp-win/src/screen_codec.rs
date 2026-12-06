//! H.264 for the teacher's live screen.
//!
//! The picture used to travel as raw RGB: 160 × 90, four times a second, no
//! compression. Here the same frames go through an H.264 encoder that only
//! stores what changed between two pictures, and the student decodes them
//! back to RGB for the window that already exists.
//!
//! The codec is `rusty_h264`, a pure-Rust encoder and decoder: no C library,
//! no assembler, no DLL beside the program. A 1600 × 900 frame encodes in a
//! few tens of milliseconds on one core, which leaves the rest of the frame
//! budget and the lab machine free.

use rusty_h264::{Decoder, Encoder, EncoderConfig, YuvFrame};

/// How many pictures a second the console aims for.
pub const FPS: f32 = 12.0;
/// The average number of bits a second one student receives. 2.5 Mbit/s at
/// 1600 × 900 keeps text and diagrams readable without making a lab switch
/// carry a video stream it cannot hold.
pub const BITRATE: u32 = 2_500_000;
/// A fresh independently decodable picture every this many frames; a student
/// that joins late waits at most one second for its first full picture.
pub const GOP: u32 = 12;

/// One encoder, kept for the whole share so the codec can reference the
/// pictures before the current one.
pub struct VideoEncoder {
    inner: Encoder,
}

impl VideoEncoder {
    pub fn new(width: usize, height: usize) -> Result<Self, String> {
        let mut config = EncoderConfig::new(width, height);
        config.framerate = FPS;
        config.bitrate = BITRATE;
        config.gop_size = GOP;
        let inner = Encoder::new(config)
            .map_err(|err| format!("the H.264 encoder refused {width}x{height}: {err}"))?;
        Ok(Self { inner })
    }

    /// Encode one RGB picture into one Annex-B access unit.
    pub fn encode(&mut self, width: usize, height: usize, rgb: &[u8]) -> Result<Vec<u8>, String> {
        let frame = to_yuv420(width, height, rgb)
            .ok_or_else(|| format!("the picture is not {width}x{height}x3 bytes"))?;
        Ok(self.inner.encode(&frame))
    }
}

/// One decoder for the student's window, kept across pictures.
pub struct VideoDecoder {
    inner: Decoder,
}

impl Default for VideoDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoDecoder {
    pub fn new() -> Self {
        Self {
            inner: Decoder::new(),
        }
    }

    /// Decode one access unit into RGB. `None` means this picture could not
    /// be decoded yet (a picture that refers to one the student never saw);
    /// the next keyframe recovers.
    pub fn decode(&mut self, data: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
        let frame = self.inner.decode(data).ok().flatten()?;
        let rgb = to_rgb(&frame);
        Some((frame.width, frame.height, rgb))
    }
}

/// True when this access unit starts with a picture a decoder can show
/// without any earlier one: an IDR slice or the SPS/PPS in front of it.
pub fn is_keyframe(data: &[u8]) -> bool {
    let mut at = 0;
    while at + 4 < data.len() {
        if data[at] == 0 && data[at + 1] == 0 && data[at + 2] == 1 {
            let kind = data[at + 3] & 0x1f;
            if kind == 5 || kind == 7 {
                return true;
            }
            at += 4;
        } else {
            at += 1;
        }
    }
    false
}

/// RGB → I420 with the BT.601 limited range H.264 assumes.
fn to_yuv420(width: usize, height: usize, rgb: &[u8]) -> Option<YuvFrame> {
    if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
        return None;
    }
    if rgb.len() != width * height * 3 {
        return None;
    }
    let mut y = vec![0u8; width * height];
    let chroma_width = width / 2;
    let mut u = vec![0u8; chroma_width * (height / 2)];
    let mut v = vec![0u8; chroma_width * (height / 2)];

    for row in 0..height {
        for column in 0..width {
            let at = (row * width + column) * 3;
            let r = i32::from(rgb[at]);
            let g = i32::from(rgb[at + 1]);
            let b = i32::from(rgb[at + 2]);
            let luma = (16 * 256 + 66 * r + 129 * g + 25 * b + 128) >> 8;
            y[row * width + column] = luma.clamp(0, 255) as u8;

            // One chroma sample covers the 2 × 2 block it sits in.
            if row % 2 == 0 && column % 2 == 0 {
                let r = (r
                    + i32::from(rgb[at + 3])
                    + i32::from(rgb[at + width * 3])
                    + i32::from(rgb[at + width * 3 + 3]))
                    / 4;
                let g = (g
                    + i32::from(rgb[at + 4])
                    + i32::from(rgb[at + width * 3 + 1])
                    + i32::from(rgb[at + width * 3 + 4]))
                    / 4;
                let b = (b
                    + i32::from(rgb[at + 5])
                    + i32::from(rgb[at + width * 3 + 2])
                    + i32::from(rgb[at + width * 3 + 5]))
                    / 4;
                let at_chroma = (row / 2) * chroma_width + column / 2;
                u[at_chroma] = (128 * 256 - 38 * r - 74 * g + 112 * b + 128)
                    .div_euclid(256)
                    .clamp(0, 255) as u8;
                v[at_chroma] = (128 * 256 + 112 * r - 94 * g - 18 * b + 128)
                    .div_euclid(256)
                    .clamp(0, 255) as u8;
            }
        }
    }
    Some(YuvFrame {
        width,
        height,
        y,
        u,
        v,
    })
}

/// I420 → RGB, the inverse of [`to_yuv420`].
fn to_rgb(frame: &YuvFrame) -> Vec<u8> {
    let width = frame.width;
    let height = frame.height;
    let chroma_width = width / 2;
    let mut rgb = vec![0u8; width * height * 3];
    for row in 0..height {
        for column in 0..width {
            let luma = i32::from(frame.y[row * width + column]) - 16;
            let at_chroma = (row / 2) * chroma_width + column / 2;
            let u = i32::from(frame.u[at_chroma]) - 128;
            let v = i32::from(frame.v[at_chroma]) - 128;
            let at = (row * width + column) * 3;
            rgb[at] = ((298 * luma + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            rgb[at + 1] = ((298 * luma - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            rgb[at + 2] = ((298 * luma + 516 * u + 128) >> 8).clamp(0, 255) as u8;
        }
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat-colour picture with a darker square, so the encoder has
    /// something real to encode and the decoder has something to recover.
    fn picture(width: usize, height: usize) -> Vec<u8> {
        let mut rgb = Vec::with_capacity(width * height * 3);
        for row in 0..height {
            for column in 0..width {
                let inside = row > height / 4
                    && row < height / 2
                    && column > width / 4
                    && column < width / 2;
                if inside {
                    rgb.extend_from_slice(&[220, 30, 40]);
                } else {
                    rgb.extend_from_slice(&[245, 245, 240]);
                }
            }
        }
        rgb
    }

    #[test]
    fn a_picture_survives_the_codec() {
        let (width, height) = (160, 96);
        let source = picture(width, height);
        let mut encoder = VideoEncoder::new(width, height).expect("an encoder");
        let mut decoder = VideoDecoder::new();

        let first = encoder.encode(width, height, &source).expect("encoded");
        assert!(is_keyframe(&first), "the first picture must stand alone");
        let (decoded_width, decoded_height, decoded) = decoder.decode(&first).expect("decoded");
        assert_eq!((decoded_width, decoded_height), (width, height));
        assert_eq!(decoded.len(), source.len());
        // Lossy, so not equal: close enough that the white and the red are
        // still those two colours.
        let centre = ((height / 2 - 10) * width + width / 2 - 10) * 3;
        assert!(decoded[centre] > 150, "the red square is still red");
        assert!(decoded[0] > 200, "the white background is still white");
    }

    #[test]
    fn the_second_picture_is_smaller_than_a_keyframe() {
        let (width, height) = (160, 96);
        let source = picture(width, height);
        let mut encoder = VideoEncoder::new(width, height).expect("an encoder");
        let keyframe = encoder.encode(width, height, &source).expect("encoded");
        let same = encoder.encode(width, height, &source).expect("encoded");
        assert!(same.len() < keyframe.len());
    }

    #[test]
    fn a_picture_of_the_wrong_size_is_refused() {
        let mut encoder = VideoEncoder::new(160, 96).expect("an encoder");
        assert!(encoder.encode(160, 96, &[0; 10]).is_err());
    }
}
