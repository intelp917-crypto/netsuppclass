//! A small JPEG picture of one screen, for the teacher's wall.
//!
//! The wall used to carry 160 × 90 raw RGB: 43,200 bytes for every student
//! every second, and too small to read. One JPEG at 640 × 360 is a twentieth
//! of that size and sixteen times the pixels, so thirty machines on the wall
//! cost less than the old raw pictures did.

/// Encode one RGB picture as a JPEG. `quality` is 0–100.
pub fn encode(width: usize, height: usize, rgb: &[u8], quality: u8) -> anyhow::Result<Vec<u8>> {
    if width == 0 || height == 0 || width > u16::MAX as usize || height > u16::MAX as usize {
        anyhow::bail!("the thumbnail size is out of range");
    }
    if rgb.len() != width * height * 3 {
        anyhow::bail!("the picture is not {width}x{height}x3 bytes");
    }
    let mut out = Vec::new();
    let encoder = jpeg_encoder::Encoder::new(&mut out, quality);
    encoder.encode(
        rgb,
        width as u16,
        height as u16,
        jpeg_encoder::ColorType::Rgb,
    )?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumbnail_is_a_jpeg_and_smaller_than_its_pixels() {
        let (width, height) = (320, 180);
        let mut rgb = Vec::with_capacity(width * height * 3);
        for row in 0..height {
            for column in 0..width {
                if (row / 10 + column / 10) % 2 == 0 {
                    rgb.extend_from_slice(&[245, 245, 240]);
                } else {
                    rgb.extend_from_slice(&[30, 60, 140]);
                }
            }
        }
        let jpeg = encode(width, height, &rgb, 60).expect("encoded");
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "a JPEG starts with SOI");
        assert_eq!(&jpeg[jpeg.len() - 2..], &[0xFF, 0xD9], "and ends with EOI");
        assert!(jpeg.len() < rgb.len());
    }

    #[test]
    fn a_picture_of_the_wrong_size_is_refused() {
        assert!(encode(320, 180, &[0; 10], 60).is_err());
        assert!(encode(0, 180, &[], 60).is_err());
    }
}
