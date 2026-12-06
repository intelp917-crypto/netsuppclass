//! Measure the live screen path at one resolution:
//!
//! `cargo run --release -p netsupp-win --example live-bench -- 1600 900`
//!
//! The loop captures the real desktop and encodes the same pixels the screen
//! share sends. Capture is outside the timed section; encode and decode are
//! timed separately, so the numbers describe the CPU cost of the codec.

use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let width = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1600u32);
    let height = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(900u32);
    let frames = 60usize;

    let mut encoder = None;
    let mut decoder = netsupp_win::screen_codec::VideoDecoder::new();
    let mut capture_times = Vec::with_capacity(frames);
    let mut encode_times = Vec::with_capacity(frames);
    let mut decode_times = Vec::with_capacity(frames);
    let mut total = 0usize;
    let mut picture = (0, 0);

    for index in 0..frames {
        let at = Instant::now();
        let frame = netsupp_win::screen::grab_fit(width, height).expect("screen");
        capture_times.push(at.elapsed());
        if encoder.is_none() {
            picture = (frame.width, frame.height);
            encoder = Some(
                netsupp_win::screen_codec::VideoEncoder::new(
                    frame.width as usize,
                    frame.height as usize,
                )
                .expect("encoder"),
            );
            println!(
                "picture {}x{} at {} fps",
                frame.width,
                frame.height,
                netsupp_win::screen_codec::FPS
            );
        }
        let at = Instant::now();
        let data = encoder
            .as_mut()
            .unwrap()
            .encode(frame.width as usize, frame.height as usize, &frame.rgb)
            .expect("encode");
        encode_times.push(at.elapsed());
        total += data.len();
        if index == 0 || index == 9 || index == 29 || index == frames - 1 {
            println!(
                "frame {index}: {} bytes keyframe={}",
                data.len(),
                netsupp_win::screen_codec::is_keyframe(&data)
            );
        }
        let at = Instant::now();
        decoder.decode(&data).expect("decoded");
        decode_times.push(at.elapsed());
    }

    println!(
        "{}x{}: capture p50 {:?} / p95 {:?}; encode {:?} / p50 {:?} / p95 {:?}; decode {:?} / p50 {:?} / p95 {:?}; {} bytes total",
        picture.0,
        picture.1,
        percentile(&capture_times, 50),
        percentile(&capture_times, 95),
        Duration::from_nanos(average(&encode_times)),
        percentile(&encode_times, 50),
        percentile(&encode_times, 95),
        Duration::from_nanos(average(&decode_times)),
        percentile(&decode_times, 50),
        percentile(&decode_times, 95),
        total
    );
}

fn average(times: &[Duration]) -> u64 {
    let total: u128 = times.iter().map(Duration::as_nanos).sum();
    (total / times.len() as u128) as u64
}

fn percentile(times: &[Duration], percent: usize) -> Duration {
    let mut sorted: Vec<Duration> = times.to_vec();
    sorted.sort_unstable();
    let index = ((sorted.len() - 1) * percent / 100).min(sorted.len() - 1);
    sorted[index]
}
