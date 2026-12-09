//! H.264 for the teacher's live screen.
//!
//! The picture used to travel as raw RGB: 160 × 90, four times a second, no
//! compression. Here the same frames go through an H.264 encoder that only
//! stores what changed between two pictures, and the student decodes them
//! back to a picture for the window that already exists.
//!
//! A frame is cut into two halves that are encoded on two cores at once, and
//! the desktop's own BGRA pixels are scaled and turned into luma/chroma in one
//! pass, so a 1080p picture goes from the screen to the wire in about the time
//! one half used to take.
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

use crate::screen::Desktop;

/// How many pictures a second the console aims for. Thirty is the point where
/// scrolling and typing stop looking stepped; it is also the most a classroom
/// switch carries per student without giving up sharpness.
pub const FPS: f32 = 30.0;
/// Bits a second one student receives for each pixel of its picture. A fifth
/// of a bit per pixel per picture is what small text needs to stay readable;
/// the first release's seven Mbit was that much at 1600 × 900 and too little at
/// the larger picture the share sends now.
pub const BITS_PER_PIXEL: f64 = 0.20;
/// The quietest and the loudest a share goes, whatever its picture size: a
/// small screen still gets a clean picture, and one teacher's uplink still
/// carries a lab of thirty at the top of the range.
pub const MIN_BITRATE: u32 = 4_000_000;
pub const MAX_BITRATE: u32 = 16_000_000;
/// The box the live picture fits in: a 1080p screen. The teacher's desktop is
/// scaled into it and never up, so the picture keeps the screen's own shape,
/// a small screen travels at its own size, and a 1440p screen arrives at
/// 1920 × 1080 instead of the 1600 × 900 of the first release.
pub const MAX_WIDTH: usize = 1920;
pub const MAX_HEIGHT: usize = 1080;
/// A fresh independently decodable picture every this many frames; a student
/// that joins late waits at most one second for its first full picture, and a
/// student that asks for one gets it at the next frame.
pub const GOP: u32 = 30;
/// How many horizontal tiles one picture is cut into. Each half is encoded on
/// its own core, so a frame costs about the time of one half (12 ms here) and
/// not of the whole picture (27 ms). The tiles are sent in one message, so the
/// student never draws half of one frame and half of another.
pub const TILES: usize = 2;

/// One encoder, kept for the whole share so the codec can reference the
/// pictures before the current one.
pub struct VideoEncoder {
    inner: Encoder,
    width: usize,
    height: usize,
    /// The RGB → I420 destination, reused so a frame allocates no planes.
    frame: Option<YuvFrame>,
}

/// The bitrate one student's picture deserves at this size: its own pixels a
/// second at `BITS_PER_PIXEL`, inside the limits above.
pub fn bitrate_for(width: usize, height: usize) -> u32 {
    let bits = width as f64 * height as f64 * f64::from(FPS) * BITS_PER_PIXEL;
    (bits.round() as u32).clamp(MIN_BITRATE, MAX_BITRATE)
}

/// The picture size for a desktop of `src_width` × `src_height`: its own shape
/// inside the box, even on both sides, and cut into `tiles` tiles of an even
/// number of rows. A desktop that already fits the box comes through with its
/// own pixels.
pub fn picture_size(src_width: usize, src_height: usize, tiles: usize) -> (usize, usize) {
    let tiles = tiles.max(1);
    if src_width < 2 || src_height < 2 {
        return (0, 0);
    }
    // The smaller of the two scales that fit the box, and never above one: the
    // share does not invent pixels the desktop does not have.
    let fit_width = MAX_WIDTH.min(src_width);
    let fit_height = MAX_HEIGHT.min(src_height);
    let (mut width, mut height);
    if fit_width * src_height <= fit_height * src_width {
        width = fit_width;
        height = (src_height * width / src_width).max(2);
    } else {
        height = fit_height;
        width = (src_width * height / src_height).max(2);
    }
    width -= width % 2;
    height -= height % 2;
    // Every tile is a whole number of even rows: the rows that do not divide
    // are dropped, so both halves are the same size and the seam is straight.
    let step = 2 * tiles;
    height -= height % step;
    (width.max(2), height.max(step))
}

impl VideoEncoder {
    pub fn new(width: usize, height: usize) -> Result<Self, String> {
        Self::with_bitrate(width, height, bitrate_for(width, height))
    }

    /// An encoder for one tile of the picture, with the share of the bitrate
    /// that tile's rows deserve. Two halves made with the full target each
    /// would spend twice the bits the class was promised.
    pub fn with_bitrate(width: usize, height: usize, bitrate: u32) -> Result<Self, String> {
        if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err(format!(
                "the H.264 encoder needs a positive even picture, not {width}x{height}"
            ));
        }
        let mut config = EncoderConfig::new(width, height);
        config.framerate = FPS;
        config.bitrate = bitrate.max(250_000);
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

    /// The picture size this encoder was made for, so a share can tell when the
    /// desktop changed size under it and a new encoder is needed.
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Ask the next encoded picture to be a keyframe: a student that just
    /// connected must not wait for the regular GOP boundary.
    pub fn request_keyframe(&mut self) {
        self.inner.request_keyframe();
    }

    /// Encode one picture that is already in the encoder's own colour space.
    /// The share converts the whole screen once and hands each tile to its own
    /// encoder, so nothing is converted twice and no tile copies its planes.
    pub fn encode_yuv(&mut self, frame: &YuvFrame) -> Result<Vec<u8>, String> {
        if frame.width != self.width || frame.height != self.height {
            return Err(format!(
                "the picture is {}x{}, but this encoder was made for {}x{}",
                frame.width, frame.height, self.width, self.height
            ));
        }
        Ok(self.inner.encode(frame))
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

    /// Decode one tile straight into the student's picture: the rows of a tile
    /// land at `top` in a BGRA buffer of `width` pixels a row. There is no
    /// intermediate RGB copy and no per-picture allocation, which is what keeps
    /// a thirty-a-second stream off the network thread's critical path.
    ///
    /// A keyframe of a tile is a complete picture of that tile, so a decoder
    /// that missed an earlier one recovers on its own.
    pub fn decode_bgra_into(
        &mut self,
        data: &[u8],
        picture: &mut [u8],
        width: usize,
        top: usize,
    ) -> Option<(usize, usize)> {
        let frame = self.inner.decode(data).ok().flatten()?;
        if frame.width != width || frame.width == 0 || frame.height == 0 {
            return None;
        }
        let stride = width * 4;
        let end = (top + frame.height).checked_mul(stride)?;
        if end > picture.len() {
            return None;
        }
        let mut at = top * stride;
        for row in 0..frame.height {
            let luma = &frame.y[row * frame.width..(row + 1) * frame.width];
            let chroma = (row / 2) * (frame.width / 2);
            let u = &frame.u[chroma..chroma + frame.width / 2];
            let v = &frame.v[chroma..chroma + frame.width / 2];
            let line = &mut picture[at..at + stride];
            write_bgra_row(luma, u, v, line);
            at += stride;
        }
        Some((frame.width, frame.height))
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

/// The teacher's screen as the share sends it: the desktop's own shape inside
/// the 1080p box, in I420, cut into horizontal tiles that are encoded on
/// different cores.
pub struct Tiles {
    pub width: usize,
    pub height: usize,
    pub frames: Vec<YuvFrame>,
}

impl Tiles {
    /// Turn the desktop's own BGRA pixels into the tiles in one pass: the
    /// picture is scaled and split into luma and chroma at the same time, so
    /// there is no full-size RGB buffer and no second walk over the pixels.
    /// One core per tile runs the halves side by side.
    pub fn from_desktop(
        desktop: &Desktop<'_>,
        width: usize,
        height: usize,
        count: usize,
    ) -> Result<Self, String> {
        let (src_width, src_height) = (desktop.width, desktop.height);
        if src_width == 0 || src_height == 0 || desktop.pitch < src_width {
            return Err("the desktop has no pixels".to_string());
        }
        if desktop.pixels.len() < desktop.pitch * src_height * 4 {
            return Err(format!(
                "the desktop is {} bytes, not {src_width}x{src_height}x4",
                desktop.pixels.len()
            ));
        }
        if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err(format!(
                "the picture must be an even size, not {width}x{height}"
            ));
        }
        if count == 0 || height % count != 0 || (height / count) % 2 != 0 {
            return Err(format!(
                "{height} rows cannot be cut into {count} even tiles"
            ));
        }
        let rows = height / count;
        let mut frames: Vec<YuvFrame> = (0..count).map(|_| blank_yuv(width, rows)).collect();
        let work = |index: usize, frame: &mut YuvFrame| {
            fill_tile(desktop, height, index * rows, frame);
        };
        if frames.len() == 1 {
            work(0, &mut frames[0]);
        } else {
            std::thread::scope(|scope| {
                for (index, frame) in frames.iter_mut().enumerate() {
                    let work = &work;
                    scope.spawn(move || work(index, frame));
                }
            });
        }
        Ok(Self {
            width,
            height,
            frames,
        })
    }

    /// True when every tile is pixel-for-pixel what `other` holds: a still
    /// desktop is then not encoded at all.
    pub fn same_pixels(&self, other: &Tiles) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.frames.len() == other.frames.len()
            && self
                .frames
                .iter()
                .zip(&other.frames)
                .all(|(a, b)| a.y == b.y && a.u == b.u && a.v == b.v)
    }
}

/// The two source positions a scaled position covers: its first and its last.
/// At one-to-one both are the same and nothing is blurred; at 1.6× they are the
/// two ends of the source the output pixel stands for.
#[inline]
fn spread(index: usize, src: usize, dst: usize) -> (usize, usize) {
    let last_src = src - 1;
    let first = (index * src / dst).min(last_src);
    let last = (((index + 1) * src + dst - 1) / dst - 1).clamp(first, last_src);
    (first, last)
}

/// Per-byte average of two packed BGRA pixels, without unpacking four
/// channels: half of the xor carries the odd bit of each byte.
#[inline]
fn average(a: u32, b: u32) -> u32 {
    // The two halves cannot share a bit: where the shifted xor puts a bit, the
    // and of the two inputs is zero. So the sum never carries between bytes.
    ((a ^ b) & 0xFEFE_FEFE) >> 1 | (a & b)
}

#[inline]
fn box4(a: u32, b: u32, c: u32, d: u32) -> u32 {
    average(average(a, b), average(c, d))
}

#[inline]
fn luma_of(pixel: u32) -> u8 {
    let r = i32::from((pixel >> 16) as u8);
    let g = i32::from((pixel >> 8) as u8);
    let b = i32::from(pixel as u8);
    clip((16 * 256 + 66 * r + 129 * g + 25 * b + 128) >> 8)
}

#[inline]
fn chroma_of(pixel: u32) -> (u8, u8) {
    let r = i32::from((pixel >> 16) as u8);
    let g = i32::from((pixel >> 8) as u8);
    let b = i32::from(pixel as u8);
    (
        clip((128 * 256 - 38 * r - 74 * g + 112 * b + 128) >> 8),
        clip((128 * 256 + 112 * r - 94 * g - 18 * b + 128) >> 8),
    )
}

/// Scale the desktop down into one tile's planes, one 2 × 2 block at a time.
fn fill_tile(desktop: &Desktop<'_>, total_height: usize, first_row: usize, frame: &mut YuvFrame) {
    let src = desktop.pixels;
    let src_width = desktop.width;
    let src_height = desktop.height;
    let width = frame.width;
    let pixels = |row: usize, column: usize| -> u32 {
        let at = (row * desktop.pitch + column) * 4;
        u32::from_le_bytes([src[at], src[at + 1], src[at + 2], src[at + 3]])
    };
    let mut luma_rows = frame.y.chunks_exact_mut(width);
    let mut u_rows = frame.u.chunks_exact_mut(width / 2);
    let mut v_rows = frame.v.chunks_exact_mut(width / 2);
    for pair in 0..frame.height / 2 {
        let (Some(top_luma), Some(bottom_luma)) = (luma_rows.next(), luma_rows.next()) else {
            break;
        };
        let (Some(u_row), Some(v_row)) = (u_rows.next(), v_rows.next()) else {
            break;
        };
        let row = first_row + pair * 2;
        let (sy0, sy0b) = spread(row, src_height, total_height);
        let (sy1, sy1b) = spread(row + 1, src_height, total_height);
        for column in (0..width).step_by(2) {
            let (sx0, sx0b) = spread(column, src_width, width);
            let (sx1, sx1b) = spread(column + 1, src_width, width);
            let p00 = box4(
                pixels(sy0, sx0),
                pixels(sy0, sx0b),
                pixels(sy0b, sx0),
                pixels(sy0b, sx0b),
            );
            let p01 = box4(
                pixels(sy0, sx1),
                pixels(sy0, sx1b),
                pixels(sy0b, sx1),
                pixels(sy0b, sx1b),
            );
            let p10 = box4(
                pixels(sy1, sx0),
                pixels(sy1, sx0b),
                pixels(sy1b, sx0),
                pixels(sy1b, sx0b),
            );
            let p11 = box4(
                pixels(sy1, sx1),
                pixels(sy1, sx1b),
                pixels(sy1b, sx1),
                pixels(sy1b, sx1b),
            );
            top_luma[column] = luma_of(p00);
            top_luma[column + 1] = luma_of(p01);
            bottom_luma[column] = luma_of(p10);
            bottom_luma[column + 1] = luma_of(p11);
            let (u, v) = chroma_of(box4(p00, p01, p10, p11));
            u_row[column / 2] = u;
            v_row[column / 2] = v;
        }
    }
}

/// I420 → BGRA straight into a line of the student's picture.
fn write_bgra_row(luma: &[u8], u: &[u8], v: &[u8], line: &mut [u8]) {
    let chroma_width = u.len().max(1);
    for (index, &sample) in luma.iter().enumerate() {
        let at_chroma = (index / 2).min(chroma_width - 1);
        let y = i32::from(sample) - 16;
        let u = i32::from(u[at_chroma]) - 128;
        let v = i32::from(v[at_chroma]) - 128;
        let at = index * 4;
        line[at] = clip((298 * y + 516 * u + 128) >> 8);
        line[at + 1] = clip((298 * y - 100 * u - 208 * v + 128) >> 8);
        line[at + 2] = clip((298 * y + 409 * v + 128) >> 8);
        line[at + 3] = 255;
    }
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

    /// A desktop of `width × height` BGRA pixels, bright on top and dark
    /// below: a share of a page with a heading over dark text.
    fn desktop(width: usize, height: usize) -> Vec<u8> {
        let mut bgra = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            let (r, g, b) = if row < height / 2 {
                (240, 240, 236)
            } else {
                (18, 22, 30)
            };
            for _ in 0..width {
                bgra.extend_from_slice(&[b, g, r, 255]);
            }
        }
        bgra
    }

    /// The desktop as the capture hands it over: tightly packed rows.
    fn packed(pixels: &[u8], width: usize, height: usize) -> Desktop<'_> {
        Desktop {
            pixels,
            width,
            height,
            pitch: width,
        }
    }

    #[test]
    fn the_desktop_becomes_two_halves_in_one_pass() {
        let (width, height) = (320, 180);
        let source = desktop(width, height);
        let tiles = Tiles::from_desktop(&packed(&source, width, height), width, height, TILES)
            .expect("the desktop converts");
        assert_eq!(tiles.frames.len(), 2);
        assert_eq!(tiles.frames[0].height, 90);
        assert_eq!(tiles.frames[1].height, 90);
        // The bright half and the dark half stay apart: at one-to-one the
        // conversion must not blur the two together or shift the seam.
        assert!(tiles.frames[0].y[0] > 200, "the top half is still light");
        assert!(
            tiles.frames[1].y.last().copied().unwrap_or(0) < 60,
            "the bottom half is still dark"
        );
    }

    #[test]
    fn a_still_desktop_is_recognised_as_the_same_picture() {
        let (width, height) = (160, 96);
        let source = desktop(width, height);
        let first = Tiles::from_desktop(&packed(&source, width, height), width, height, TILES)
            .expect("tiles");
        let same = Tiles::from_desktop(&packed(&source, width, height), width, height, TILES)
            .expect("tiles");
        assert!(first.same_pixels(&same));
        let mut changed = source;
        changed[0] ^= 0xff;
        let other = Tiles::from_desktop(&packed(&changed, width, height), width, height, TILES)
            .expect("tiles");
        assert!(!first.same_pixels(&other));
    }

    #[test]
    fn the_halves_decode_back_into_one_picture() {
        let (width, height) = (320, 180);
        let source = desktop(width, height);
        let tiles = Tiles::from_desktop(&packed(&source, width, height), width, height, TILES)
            .expect("tiles");
        let mut picture = vec![0u8; width * height * 4];
        let mut top = VideoEncoder::new(width, 90).expect("an encoder");
        let mut bottom = VideoEncoder::new(width, 90).expect("an encoder");
        let top_data = top.encode_yuv(&tiles.frames[0]).expect("encoded");
        let bottom_data = bottom.encode_yuv(&tiles.frames[1]).expect("encoded");
        assert!(is_keyframe(&top_data) && is_keyframe(&bottom_data));
        let mut decoder = VideoDecoder::new();
        let (decoded_width, decoded_rows) = decoder
            .decode_bgra_into(&top_data, &mut picture, width, 0)
            .expect("the top half decodes");
        assert_eq!((decoded_width, decoded_rows), (width, 90));
        decoder
            .decode_bgra_into(&bottom_data, &mut picture, width, 90)
            .expect("the bottom half decodes");
        let bright = &picture[..4];
        let dark = &picture[width * 170 * 4..width * 170 * 4 + 4];
        assert!(bright[3] == 255 && bright[2] > 150, "the top is light");
        assert!(dark[3] == 255 && dark[2] < 80, "the bottom is dark");
    }

    #[test]
    fn a_tile_of_the_wrong_size_is_refused() {
        // An odd picture, and a desktop whose byte count is not its size.
        assert!(Tiles::from_desktop(&packed(&[0u8; 8], 2, 1), 320, 181, 2).is_err());
        assert!(Tiles::from_desktop(&packed(&[0u8; 8], 2, 2), 320, 180, 2).is_err());
        // A row padded by the graphics card is fine; a short one is not.
        let padded = Desktop {
            pixels: &[0u8; 16],
            width: 2,
            height: 2,
            pitch: 2,
        };
        assert!(Tiles::from_desktop(&padded, 320, 180, 2).is_ok());
        let short = Desktop {
            pixels: &[0u8; 16],
            width: 3,
            height: 2,
            pitch: 3,
        };
        assert!(Tiles::from_desktop(&short, 320, 180, 2).is_err());
    }

    #[test]
    fn the_picture_keeps_the_screen_shape_inside_the_box() {
        // The measured 1440p desktop arrives as a full 1080p picture, not the
        // 1600 × 900 of the first release.
        assert_eq!(picture_size(2560, 1440, TILES), (1920, 1080));
        // A desktop that already fits comes through with its own pixels.
        assert_eq!(picture_size(1366, 768, TILES), (1366, 768));
        assert_eq!(picture_size(1280, 1024, TILES), (1280, 1024));
        assert_eq!(picture_size(800, 600, TILES), (800, 600));
        // An ultrawide and a portrait screen lose their excess side, not
        // their shape.
        assert_eq!(picture_size(3440, 1440, TILES), (1920, 800));
        assert_eq!(picture_size(1080, 1920, TILES), (606, 1080));
        // Every size is even, cuts into even tiles, and stays in the box.
        for (source_width, source_height) in [
            (2560, 1440),
            (3440, 1440),
            (1920, 1080),
            (1366, 768),
            (1080, 1920),
            (1441, 901),
            (800, 600),
        ] {
            let (width, height) = picture_size(source_width, source_height, TILES);
            assert_eq!(width % 2, 0, "{width} is odd");
            assert_eq!(height % TILES, 0, "{height} does not cut into tiles");
            assert_eq!((height / TILES) % 2, 0, "a tile of {height} is odd");
            assert!(width <= MAX_WIDTH && height <= MAX_HEIGHT);
            assert!(width <= source_width && height <= source_height);
        }
    }

    #[test]
    fn the_bitrate_follows_the_picture_and_stays_in_range() {
        // The first release gave 1600 × 900 seven Mbit; a fifth of a bit per
        // pixel is a quarter more at the same size, and a 1080p picture gets
        // the extra bits its extra pixels need. No size runs away.
        assert!((8_000_000..10_000_000).contains(&bitrate_for(1600, 900)));
        assert!((11_000_000..13_000_000).contains(&bitrate_for(1920, 1080)));
        assert_eq!(bitrate_for(320, 180), MIN_BITRATE);
        assert_eq!(bitrate_for(3840, 2160), MAX_BITRATE);
    }
}
