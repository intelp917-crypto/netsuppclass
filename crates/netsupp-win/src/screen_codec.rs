//! H.264 for the teacher's live screen.
//!
//! The picture used to travel as raw RGB: 160 × 90, four times a second, no
//! compression. Here the same frames go through an H.264 encoder that only
//! stores what changed between two pictures, and the student decodes them
//! back to RGB for the window that already exists.
//!
//! The codec is `rusty_h264`, a pure-Rust encoder and decoder: no C library,
//! no assembler, no DLL beside the program. Screen sharing is mostly integer
//! motion (typing, scrolling, a window moving), so the fast preset keeps the
//! picture sharp while cutting the encode time a lab computer can spend on it.
//!
//! The RGB → I420 conversion and its output frame are reused for every picture:
//! a live share must not allocate and free three full-size planes sixty times a
//! second. The encoder still owns the compressed output, which is small.

use rusty_h264::{Decoder, Encoder, EncoderConfig, Preset, YuvFrame};

/// How many pictures a second the console aims for. Fifteen is smooth enough
/// for typing and scrolling, and lets the encoder finish inside the frame
/// budget on a computer without a graphics card.
pub const FPS: f32 = 15.0;
/// The average number of bits a second one student receives. 4 Mbit/s at
/// 1600 × 900 keeps text and diagrams readable without making a lab switch
/// carry a video stream it cannot hold.
pub const BITRATE: u32 = 4_000_000;
/// A fresh independently decodable picture every this many frames; a student
/// that joins late waits at most two seconds for its first full picture, and
/// a new student can ask for one immediately.
pub const GOP: u32 = 30;

/// One encoder, kept for the whole share so the codec can reference the
/// pictures before the current one.
pub struct VideoEncoder {
    inner: Encoder,
    width: usize,
    height: usize,
    /// The RGB → I420 destination, reused so a frame allocates no planes.
    frame: Option<YuvFrame>,
}

impl VideoEncoder {
    pub fn new(width: usize, height: usize) -> Result<Self, String> {
        if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err(format!(
                "the H.264 encoder needs a positive even picture, not {width}x{height}"
            ));
        }
        let mut config = EncoderConfig::new(width, height);
        config.framerate = FPS;
        config.bitrate = BITRATE;
        config.gop_size = GOP;
        config.min_keyint = GOP;
        // A screen is not a film: do not spend a keyframe on every window
        // switch. Repeated frames are already skipped before they reach here.
        config.scenecut = 0;
        // No lookahead means encode() returns the current picture immediately,
        // instead of buffering one and adding latency to the live view.
        config.lookahead = 0;
        config.num_ref_frames = 1;
        config.level_idc = 40;
        // Screen content is almost all integer motion. Fast skips sub-pixel
        // interpolation, which is the largest cost in the balanced preset.
        config.preset = Preset::Fast;
        let inner = Encoder::new(config)
            .map_err(|err| format!("the H.264 encoder refused {width}x{height}: {err}"))?;
        Ok(Self {
            inner,
            width,
            height,
            frame: None,
        })
    }

    /// Ask the next encoded picture to be a keyframe: a student that just
    /// connected must not wait for the regular GOP boundary.
    pub fn request_keyframe(&mut self) {
        self.inner.request_keyframe();
    }

    /// Encode one RGB picture into one Annex-B access unit.
    pub fn encode(&mut self, width: usize, height: usize, rgb: &[u8]) -> Result<Vec<u8>, String> {
        if width != self.width || height != self.height {
            return Err(format!(
                "the picture is {width}x{height}, but this encoder was made for {}x{}",
                self.width, self.height
            ));
        }
        let frame = self.frame.get_or_insert_with(|| blank_yuv(width, height));
        if !fill_yuv420(width, height, rgb, frame) {
            return Err(format!("the picture is not {width}x{height}x3 bytes"));
        }
        Ok(self.inner.encode(frame))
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

fn blank_yuv(width: usize, height: usize) -> YuvFrame {
    let chroma_width = width / 2;
    YuvFrame {
        width,
        height,
        y: vec![0u8; width * height],
        u: vec![0u8; chroma_width * (height / 2)],
        v: vec![0u8; chroma_width * (height / 2)],
    }
}

/// RGB → I420 with the BT.601 limited range H.264 assumes, one 2 × 2 block at
/// a time so each chroma sample is computed beside its four luma samples.
fn fill_yuv420(width: usize, height: usize, rgb: &[u8], frame: &mut YuvFrame) -> bool {
    if rgb.len() != width * height * 3 {
        return false;
    }
    let chroma_width = width / 2;
    let y = &mut frame.y;
    let u = &mut frame.u;
    let v = &mut frame.v;

    for row in (0..height).step_by(2) {
        let top = row * width * 3;
        let bottom = top + width * 3;
        let y_top = row * width;
        let y_bottom = y_top + width;
        let chroma = (row / 2) * chroma_width;

        for column in (0..width).step_by(2) {
            let at = column * 3;
            let a = top + at;
            let b = bottom + at;
            let r00 = i32::from(rgb[a]);
            let g00 = i32::from(rgb[a + 1]);
            let b00 = i32::from(rgb[a + 2]);
            let r01 = i32::from(rgb[a + 3]);
            let g01 = i32::from(rgb[a + 4]);
            let b01 = i32::from(rgb[a + 5]);
            let r10 = i32::from(rgb[b]);
            let g10 = i32::from(rgb[b + 1]);
            let b10 = i32::from(rgb[b + 2]);
            let r11 = i32::from(rgb[b + 3]);
            let g11 = i32::from(rgb[b + 4]);
            let b11 = i32::from(rgb[b + 5]);

            let y0 = y_top + column;
            y[y0] = luma(r00, g00, b00);
            y[y0 + 1] = luma(r01, g01, b01);
            y[y_bottom + column] = luma(r10, g10, b10);
            y[y_bottom + column + 1] = luma(r11, g11, b11);

            // One chroma sample covers the 2 × 2 block. Shifting after adding
            // 2 keeps the average exact for these four small integers.
            let r = (r00 + r01 + r10 + r11) >> 2;
            let g = (g00 + g01 + g10 + g11) >> 2;
            let b = (b00 + b01 + b10 + b11) >> 2;
            let at_chroma = chroma + column / 2;
            u[at_chroma] = clip((128 * 256 - 38 * r - 74 * g + 112 * b + 128) >> 8);
            v[at_chroma] = clip((128 * 256 + 112 * r - 94 * g - 18 * b + 128) >> 8);
        }
    }
    true
}

#[inline(always)]
fn luma(r: i32, g: i32, b: i32) -> u8 {
    clip((16 * 256 + 66 * r + 129 * g + 25 * b + 128) >> 8)
}

#[inline(always)]
fn clip(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

/// I420 → RGB, the inverse of [`fill_yuv420`].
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
            rgb[at] = clip((298 * luma + 409 * v + 128) >> 8);
            rgb[at + 1] = clip((298 * luma - 100 * u - 208 * v + 128) >> 8);
            rgb[at + 2] = clip((298 * luma + 516 * u + 128) >> 8);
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
    fn a_new_student_can_ask_for_a_keyframe() {
        let (width, height) = (160, 96);
        let source = picture(width, height);
        let mut encoder = VideoEncoder::new(width, height).expect("an encoder");
        let first = encoder.encode(width, height, &source).expect("encoded");
        assert!(is_keyframe(&first));
        let second = encoder.encode(width, height, &source).expect("encoded");
        assert!(!is_keyframe(&second));
        encoder.request_keyframe();
        let third = encoder.encode(width, height, &source).expect("encoded");
        assert!(is_keyframe(&third));
    }

    #[test]
    fn a_picture_of_the_wrong_size_is_refused() {
        let mut encoder = VideoEncoder::new(160, 96).expect("an encoder");
        assert!(encoder.encode(160, 96, &[0; 10]).is_err());
    }

    #[test]
    fn a_picture_for_another_encoder_size_is_refused() {
        let mut encoder = VideoEncoder::new(160, 96).expect("an encoder");
        assert!(encoder.encode(320, 180, &[0; 320 * 180 * 3]).is_err());
    }
}
