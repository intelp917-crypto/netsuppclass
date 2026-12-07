//! Measure the live screen path at one resolution:
//!
//! `cargo run --release -p netsupp-win --example live-bench -- 1600 900`
//!
//! The loop reads the real desktop the way the share does — the graphics
//! card's own duplication into a staging texture, then one fused
//! scale-and-convert pass that fills both tiles — and times each step.
//! Encoding runs one encoder per tile, exactly as the share runs it on two
//! cores, and decoding goes straight into a BGRA picture, exactly as the
//! student's window takes it.
//!
//! The last lines say what one whole frame costs: capture and conversion on one
//! thread against the slowest tile's encode on another. That ceiling is what
//! decides whether thirty pictures a second fit.
//!
//! Desktop Duplication only hands over a picture when the desktop changed, so
//! the loop keeps asking until it has its samples; a still desktop is a share
//! with nothing to send, not a slow one.

use std::time::{Duration, Instant};

use netsupp_win::screen_codec::{TILES, VideoDecoder, VideoEncoder};

fn main() {
    let mut args = std::env::args().skip(1);
    let width = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1600usize);
    let height = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(900usize);
    let samples = 60usize;

    let mut encoders: Vec<VideoEncoder> = Vec::new();
    let mut decoder = VideoDecoder::new();
    let mut read_times = Vec::with_capacity(samples);
    let mut convert_times = Vec::with_capacity(samples);
    let mut encode_times = Vec::with_capacity(samples);
    let mut decode_times = Vec::with_capacity(samples);
    let mut picture = vec![0u8; width * height * 4];
    let mut total = 0usize;
    let mut picture_size = (0, 0);
    let mut taken = 0usize;
    let mut attempts = 0usize;

    while taken < samples && attempts < samples * 25 {
        attempts += 1;
        let started = Instant::now();
        let frame = netsupp_win::screen::with_native(|desktop| {
            let read = started.elapsed();
            let at = Instant::now();
            let tiles =
                netsupp_win::screen_codec::Tiles::from_desktop(desktop, width, height, TILES)
                    .expect("the desktop converts");
            (tiles, (read, at.elapsed()))
        })
        .expect("this session has a desktop");
        let Some((tiles, (read, converted))) = frame else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        taken += 1;
        read_times.push(read);
        convert_times.push(converted);
        if encoders.is_empty() {
            picture_size = (tiles.width, tiles.height);
            println!(
                "desktop read through {}, picture {}x{} in {} tile(s) at {} fps",
                netsupp_win::screen::capture_backend(),
                tiles.width,
                tiles.height,
                tiles.frames.len(),
                netsupp_win::screen_codec::FPS
            );
        }
        if encoders.len() != tiles.frames.len() {
            encoders = tiles
                .frames
                .iter()
                .map(|frame| VideoEncoder::new(frame.width, frame.height).expect("an encoder"))
                .collect();
        }
        let mut slowest = Duration::ZERO;
        let mut parts: Vec<Vec<u8>> = Vec::new();
        for (encoder, frame) in encoders.iter_mut().zip(&tiles.frames) {
            let started = Instant::now();
            let encoded = encoder.encode_yuv(frame).expect("encoded");
            slowest = slowest.max(started.elapsed());
            total += encoded.len();
            parts.push(encoded);
        }
        encode_times.push(slowest);
        if taken == 1 || taken == 30 || taken == samples {
            println!(
                "frame {taken}: {} byte(s) in {} tile(s), first keyframe={}",
                parts.iter().map(Vec::len).sum::<usize>(),
                parts.len(),
                parts
                    .first()
                    .is_some_and(|data| netsupp_win::screen_codec::is_keyframe(data))
            );
        }
        let mut slowest_decode = Duration::ZERO;
        let mut top = 0;
        for (tile, data) in parts.iter().enumerate() {
            let started = Instant::now();
            decoder
                .decode_bgra_into(data, &mut picture, width, top)
                .expect("the student decodes the tile");
            slowest_decode = slowest_decode.max(started.elapsed());
            top += tiles.frames[tile].height;
        }
        decode_times.push(slowest_decode);
    }

    netsupp_win::screen::release();
    if taken < 5 {
        println!(
            "only {taken} of {samples} pictures arrived in {attempts} reads: this desktop hardly changed"
        );
        return;
    }
    let capture = add(&read_times, &convert_times);
    println!(
        "{}x{}: read p50 {:?} / p95 {:?}; convert p50 {:?} / p95 {:?} (capture {:?} / p95 {:?})",
        picture_size.0,
        picture_size.1,
        percentile(&read_times, 50),
        percentile(&read_times, 95),
        percentile(&convert_times, 50),
        percentile(&convert_times, 95),
        percentile(&capture, 50),
        percentile(&capture, 95),
    );
    println!(
        "encode slowest tile p50 {:?} / p95 {:?}; decode slowest tile p50 {:?} / p95 {:?}",
        percentile(&encode_times, 50),
        percentile(&encode_times, 95),
        percentile(&decode_times, 50),
        percentile(&decode_times, 95),
    );
    println!(
        "one frame of the share: {} a second (capture and encoding overlap); {} bytes sent in {taken} pictures",
        ceiling(&capture, &encode_times),
        total,
    );
}

/// The capture and the conversion happen one after the other on one thread.
fn add(first: &[Duration], second: &[Duration]) -> Vec<Duration> {
    first.iter().zip(second).map(|(a, b)| *a + *b).collect()
}

fn percentile(times: &[Duration], percent: usize) -> Duration {
    let mut sorted: Vec<Duration> = times.to_vec();
    sorted.sort_unstable();
    let index = ((sorted.len() - 1) * percent / 100).min(sorted.len() - 1);
    sorted[index]
}

/// Pictures a second when capture and encoding run side by side.
fn ceiling(capture: &[Duration], encode: &[Duration]) -> u64 {
    let slowest = percentile(capture, 95).max(percentile(encode, 95));
    let slowest = slowest.as_nanos().max(1);
    (1_000_000_000 / slowest) as u64
}
