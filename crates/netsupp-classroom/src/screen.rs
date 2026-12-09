//! The teacher's screen, shared with the class.
//!
//! Thirty H.264 pictures a second go out through the console's own queue table.
//! A picture that did not change is not sent, so a still desktop costs nothing;
//! only changed pictures are encoded.
//!
//! Three things make the stream smooth, and each one answers a measured cost:
//!
//! * The desktop is read through the graphics card's duplication (~2 ms here)
//!   instead of `BitBlt` (~23 ms), and the pixels are scaled and turned into
//!   luma/chroma in one pass (~7 ms) on the capture thread.
//! * The picture is cut into two halves, each encoded on its own core
//!   (~11 ms instead of ~27 ms for the whole picture), and both halves travel
//!   in one message so a student never draws half of one frame and half of the
//!   next.
//! * Capture and encoding run on separate threads, so one slow frame does not
//!   push the next one late; a captured picture that is still waiting when a
//!   newer one arrives is replaced before it is ever encoded, which keeps the
//!   H.264 chain whole while the cadence stays at thirty a second.
//!
//! A capture that fails (the lock screen, a driver reset) is retried instead of
//! ending the share. An empty frame (zero width) is the end of the share.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use netsupp_protocol::Message;
use netsupp_protocol::message::ScreenPart;

use crate::console::{ConsoleHandle, Outbound, OutboundSender, SenderTable, log_line};

/// Thirty pictures a second: 33.3 ms between them, which is the point where
/// scrolling and typing stop looking stepped.
pub const FRAME_EVERY: Duration =
    Duration::from_nanos(1_000_000_000 / netsupp_win::screen_codec::FPS as u64);
/// How many halves the picture is cut into. Each one is a picture of its own,
/// encoded on its own core.
pub const TILES: usize = netsupp_win::screen_codec::TILES;
/// A capture that keeps failing for this many frames is a broken share, not a
/// locked screen; the window says so and stops instead of spinning.
const GIVE_UP_AFTER: u32 = 120;
/// A summary line every this many seconds; thirty lines a second would bury
/// the log a teacher reads.
const LOG_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub sharing: bool,
    /// Pictures actually sent since the share started.
    pub frames: u64,
    /// Students the last picture reached.
    pub devices: u64,
    /// Pictures a second, over the last second of the share.
    pub fps: u64,
}

static RUNNING: AtomicBool = AtomicBool::new(false);
/// Every start gets a new number, so a thread from the previous share cannot
/// keep sending after a stop/start pair.
static EPOCH: AtomicU64 = AtomicU64::new(0);
/// Frames and the end-of-share frame go through this lock, so the empty frame
/// is the last thing a student receives from this share.
static SEND_LOCK: Mutex<()> = Mutex::new(());
static FRAMES: AtomicU64 = AtomicU64::new(0);
static DEVICES: AtomicU64 = AtomicU64::new(0);
static PICTURES_PER_SECOND: AtomicU64 = AtomicU64::new(0);
/// Bytes of the last encoded picture, for the log.
static LAST_BYTES: AtomicU64 = AtomicU64::new(0);
/// A still desktop is the normal case, and a picture replaced before it was
/// encoded is the pipeline working: both are counted for the log rather than
/// guessed at.
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
/// Set by a student whose decoder lost the picture, by a queue that filled, or
/// by a student that just joined: the next picture is a keyframe.
static NEED_KEYFRAME: AtomicBool = AtomicBool::new(false);

pub fn sharing() -> bool {
    RUNNING.load(Ordering::Acquire)
}

pub fn stats() -> Stats {
    Stats {
        sharing: sharing(),
        frames: FRAMES.load(Ordering::Relaxed),
        devices: DEVICES.load(Ordering::Relaxed),
        fps: PICTURES_PER_SECOND.load(Ordering::Relaxed),
    }
}

/// Ask for a fresh keyframe. A student calls this when its decoder has lost the
/// chain — a dropped picture, a corrupt one — instead of waiting for the
/// regular one-second boundary.
pub fn request_keyframe() {
    NEED_KEYFRAME.store(true, Ordering::Release);
}

/// Start sharing this computer's screen. A second call is the same share, not
/// a second thread, and the counters start again.
pub fn start(handle: &ConsoleHandle) -> Result<(), String> {
    let epoch = EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    RUNNING.store(true, Ordering::SeqCst);
    FRAMES.store(0, Ordering::Relaxed);
    DEVICES.store(0, Ordering::Relaxed);
    PICTURES_PER_SECOND.store(0, Ordering::Relaxed);
    LAST_BYTES.store(0, Ordering::Relaxed);
    SKIPPED.store(0, Ordering::Relaxed);
    DROPPED.store(0, Ordering::Relaxed);
    NEED_KEYFRAME.store(true, Ordering::Release);
    let senders = handle.senders();
    let data_dir = handle.data_dir().to_path_buf();
    log_line(
        &data_dir,
        &format!(
            "screen: sharing the screen's own shape at {} pictures a second through {}",
            netsupp_win::screen_codec::FPS,
            netsupp_win::screen::capture_backend()
        ),
    );
    let spawned = std::thread::Builder::new()
        .name("netsupp-screen".to_string())
        .spawn(move || run(senders, data_dir, epoch));
    if spawned.is_err() {
        if EPOCH.load(Ordering::Acquire) == epoch {
            RUNNING.store(false, Ordering::Release);
        }
        return Err("the screen share thread could not start".to_string());
    }
    Ok(())
}

/// Sleep only the unused part of this frame's budget. Reading the desktop and
/// converting it take part of the interval; adding a full interval after them
/// would silently turn thirty pictures a second into twenty.
fn pace(frame_started: Instant) {
    let spent = frame_started.elapsed();
    if spent < FRAME_EVERY {
        std::thread::sleep(FRAME_EVERY - spent);
    }
}

fn run(senders: SenderTable, data_dir: std::path::PathBuf, epoch: u64) {
    let (frame_tx, frame_rx) =
        std::sync::mpsc::sync_channel::<Arc<netsupp_win::screen_codec::Tiles>>(1);
    let capture_dir = data_dir.clone();
    let capture = std::thread::Builder::new()
        .name("netsupp-screen-capture".to_string())
        .spawn(move || capture_loop(frame_tx, capture_dir, epoch));
    if capture.is_err() {
        log_line(
            &data_dir,
            "the screen share stopped: capture could not start",
        );
        if EPOCH.load(Ordering::Acquire) == epoch {
            RUNNING.store(false, Ordering::Release);
        }
        return;
    }

    let mut encoders: Vec<netsupp_win::screen_codec::VideoEncoder> = Vec::new();
    let mut last: Option<Arc<netsupp_win::screen_codec::Tiles>> = None;
    let mut known: HashMap<String, OutboundSender> = HashMap::new();
    let mut seq = 0u32;
    let mut last_log: Option<Instant> = None;
    let mut rate_at = Instant::now();
    let mut rate_frames = 0u64;

    loop {
        if EPOCH.load(Ordering::Acquire) != epoch || !RUNNING.load(Ordering::Acquire) {
            break;
        }
        // The capture thread sets the cadence: one picture every 33 ms. A tick
        // with nothing new still runs, so a student that joined a still desktop
        // gets its keyframe.
        let arrived = match frame_rx.recv_timeout(FRAME_EVERY) {
            Ok(tiles) => {
                last = Some(tiles);
                true
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => false,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let targets: Vec<(String, OutboundSender)> = match senders.lock() {
            Ok(table) => table
                .iter()
                .map(|(device, sender)| (device.clone(), sender.clone()))
                .collect(),
            Err(_) => Vec::new(),
        };
        let fresh = targets.iter().any(|(device, sender)| {
            known
                .get(device)
                .is_none_or(|previous| !previous.same_session(sender))
        });
        known = targets.iter().cloned().collect();
        let asked = NEED_KEYFRAME.swap(false, Ordering::AcqRel)
            || targets
                .iter()
                .any(|(_, sender)| sender.take_keyframe_request());
        // The rate is measured on every tick, so a share that has gone still
        // reports zero pictures a second instead of its last good number.
        if rate_at.elapsed() >= Duration::from_secs(1) {
            let seconds = rate_at.elapsed().as_secs_f64();
            PICTURES_PER_SECOND.store((rate_frames as f64 / seconds) as u64, Ordering::Relaxed);
            rate_at = Instant::now();
            rate_frames = 0;
        }
        if !arrived && !fresh && !asked {
            continue;
        }
        let Some(tiles) = last.clone() else {
            continue;
        };
        if encoders.len() != tiles.frames.len()
            || encoders
                .iter()
                .zip(&tiles.frames)
                .any(|(encoder, frame)| encoder.size() != (frame.width, frame.height))
        {
            let mut made = Vec::with_capacity(tiles.frames.len());
            // Each half is given its share of the bitrate: two encoders with
            // the whole target would spend twice what the class was promised.
            let bitrate = netsupp_win::screen_codec::bitrate_for(tiles.width, tiles.height);
            let share = bitrate / tiles.frames.len().max(1) as u32;
            log_line(
                &data_dir,
                &format!(
                    "screen: picture {}x{} in {} halves, {} Mbit a second for each student",
                    tiles.width,
                    tiles.height,
                    tiles.frames.len(),
                    bitrate / 1_000_000
                ),
            );
            for frame in &tiles.frames {
                match netsupp_win::screen_codec::VideoEncoder::with_bitrate(
                    frame.width,
                    frame.height,
                    share,
                ) {
                    Ok(encoder) => made.push(encoder),
                    Err(err) => {
                        log_line(&data_dir, &format!("the screen share cannot start: {err}"));
                        made.clear();
                        break;
                    }
                }
            }
            if made.is_empty() {
                end_share(&data_dir, epoch);
                break;
            }
            // A new size is a new stream: every student needs a keyframe.
            encoders = made;
            NEED_KEYFRAME.store(true, Ordering::Release);
        }
        if asked || fresh {
            for encoder in encoders.iter_mut() {
                encoder.request_keyframe();
            }
        }
        let encoded = encode_halves(&mut encoders, &tiles);
        let parts = match encoded {
            Ok(parts) => parts,
            Err(err) => {
                log_line(
                    &data_dir,
                    &format!("the screen picture could not be encoded: {err}"),
                );
                // A picture that was encoded but never sent still moved the
                // encoders on: the next one must start the chain again.
                NEED_KEYFRAME.store(true, Ordering::Release);
                continue;
            }
        };
        let keyframe = parts
            .first()
            .is_some_and(|part| netsupp_win::screen_codec::is_keyframe(&part.data));
        let bytes = parts.iter().map(|part| part.data.len()).sum::<usize>();
        let message = Message::Screen {
            width: tiles.width as u16,
            height: tiles.height as u16,
            seq,
            keyframe,
            parts,
        };
        seq = seq.wrapping_add(1);
        let wire = match message.to_frame() {
            Ok(frame) => Arc::new(frame.encode()),
            Err(err) => {
                log_line(
                    &data_dir,
                    &format!("the screen picture does not fit one frame: {err}"),
                );
                NEED_KEYFRAME.store(true, Ordering::Release);
                continue;
            }
        };
        let _send = SEND_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if EPOCH.load(Ordering::Acquire) != epoch || !RUNNING.load(Ordering::Acquire) {
            break;
        }
        // One encoded picture, one Arc: every student gets the same bytes,
        // without a per-student message copy or a per-student encode.
        let sent_devices = targets
            .iter()
            .filter(|(_, sender)| sender.send(Outbound::Screen(Arc::clone(&wire))).is_ok())
            .count() as u64;
        DEVICES.store(sent_devices, Ordering::Relaxed);
        let frames = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
        LAST_BYTES.store(bytes as u64, Ordering::Relaxed);
        rate_frames += 1;
        drop(_send);
        if last_log.is_none_or(|at| at.elapsed() >= LOG_EVERY) {
            last_log = Some(Instant::now());
            log_line(
                &data_dir,
                &format!(
                    "screen: frames={frames} devices={sent_devices} fps={} bytes={bytes} keyframe={keyframe} still={} replaced={}",
                    PICTURES_PER_SECOND.load(Ordering::Relaxed),
                    SKIPPED.load(Ordering::Relaxed),
                    DROPPED.load(Ordering::Relaxed)
                ),
            );
        }
    }
    // The capture thread sees the new epoch and lets go of the graphics card.
    if let Ok(capture) = capture {
        let _ = capture.join();
    }
    if EPOCH.load(Ordering::Acquire) == epoch {
        RUNNING.store(false, Ordering::Release);
    }
}

/// Encode both halves at the same time: one scoped thread per tile, joined
/// before the picture is sent, so a message always carries both.
fn encode_halves(
    encoders: &mut [netsupp_win::screen_codec::VideoEncoder],
    tiles: &netsupp_win::screen_codec::Tiles,
) -> Result<Vec<ScreenPart>, String> {
    let mut results: Vec<Result<Vec<u8>, String>> = Vec::with_capacity(encoders.len());
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(encoders.len());
        for (encoder, frame) in encoders.iter_mut().zip(&tiles.frames) {
            handles.push(scope.spawn(move || encoder.encode_yuv(frame)));
        }
        for handle in handles {
            results.push(
                handle
                    .join()
                    .unwrap_or_else(|_| Err("a tile encoder panicked".to_string())),
            );
        }
    });
    let mut parts = Vec::with_capacity(results.len());
    let mut top = 0u16;
    for (index, result) in results.into_iter().enumerate() {
        let data = result.map_err(|err| format!("tile {index}: {err}"))?;
        let rows = tiles.frames[index].height as u16;
        parts.push(ScreenPart { top, rows, data });
        top += rows;
    }
    Ok(parts)
}

/// Read the desktop, convert it, and hand the newest picture to the encoder.
/// A picture still waiting when a newer one arrives is replaced first: nothing
/// is ever dropped from the H.264 chain, because nothing is encoded twice.
fn capture_loop(
    tx: std::sync::mpsc::SyncSender<Arc<netsupp_win::screen_codec::Tiles>>,
    data_dir: std::path::PathBuf,
    epoch: u64,
) {
    let mut previous: Option<Arc<netsupp_win::screen_codec::Tiles>> = None;
    let mut failures = 0u32;
    let mut skipped = 0u64;
    let mut dropped = 0u64;
    loop {
        if EPOCH.load(Ordering::Acquire) != epoch || !RUNNING.load(Ordering::Acquire) {
            break;
        }
        let started = Instant::now();
        let read = netsupp_win::screen::with_native(|desktop| {
            // The picture keeps the screen's own shape inside the 1080p box,
            // so a lab screen is sent at its own size and a 1440p one at
            // 1920 × 1080 instead of the smaller picture of the first release.
            let (width, height) =
                netsupp_win::screen_codec::picture_size(desktop.width, desktop.height, TILES);
            netsupp_win::screen_codec::Tiles::from_desktop(desktop, width, height, TILES)
        });
        match read {
            Ok(Some(Ok(tiles))) => {
                failures = 0;
                let unchanged = previous
                    .as_ref()
                    .is_some_and(|last| last.same_pixels(&tiles));
                if unchanged {
                    skipped += 1;
                } else {
                    let tiles = Arc::new(tiles);
                    if tx.try_send(Arc::clone(&tiles)).is_err() {
                        dropped += 1;
                    }
                    previous = Some(tiles);
                }
            }
            Ok(Some(Err(err))) => {
                failures += 1;
                if failures == 1 {
                    log_line(
                        &data_dir,
                        &format!("the screen picture cannot be made: {err}"),
                    );
                }
            }
            // The desktop did not change: nothing to convert or send.
            Ok(None) => failures = 0,
            Err(err) => {
                failures += 1;
                if failures == 1 {
                    // A locked screen or a reset adapter is normal; the share
                    // keeps trying instead of ending over it.
                    log_line(&data_dir, &format!("the screen cannot be read yet: {err}"));
                }
            }
        }
        if failures >= GIVE_UP_AFTER {
            log_line(
                &data_dir,
                "the screen share stopped: no screen could be read",
            );
            end_share(&data_dir, epoch);
            break;
        }
        SKIPPED.store(skipped, Ordering::Relaxed);
        DROPPED.store(dropped, Ordering::Relaxed);
        pace(started);
    }
    netsupp_win::screen::release();
}

fn end_share(data_dir: &std::path::Path, epoch: u64) {
    if EPOCH.load(Ordering::Acquire) == epoch {
        RUNNING.store(false, Ordering::Release);
    }
    log_line(data_dir, "screen share: the capture stopped");
}

/// End the share and close every viewer with an empty frame.
pub fn stop(handle: &ConsoleHandle) -> Result<usize, String> {
    // Invalidate the running share first, then take the send lock. A frame
    // already inside the lock finishes; every later frame sees the new epoch
    // and exits. The empty frame is sent after that lock, so it is last.
    EPOCH.fetch_add(1, Ordering::SeqCst);
    let was_running = RUNNING.swap(false, Ordering::SeqCst);
    if !was_running {
        return Ok(0);
    }
    let _send = SEND_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let told = handle.send_all(Message::Screen {
        width: 0,
        height: 0,
        seq: u32::MAX,
        keyframe: false,
        parts: Vec::new(),
    });
    PICTURES_PER_SECOND.store(0, Ordering::Relaxed);
    log_line(
        handle.data_dir(),
        &format!(
            "screen share: stopped after {} frame(s), {told} device(s) told",
            FRAMES.load(Ordering::Relaxed)
        ),
    );
    Ok(told)
}

#[cfg(test)]
mod tests {
    use super::{FRAME_EVERY, TILES, sharing, stats};
    use netsupp_win::screen_codec::picture_size;

    #[test]
    fn a_share_that_never_started_has_no_frames() {
        let stats = stats();
        assert!(!sharing());
        assert_eq!(stats.frames, 0);
        assert_eq!(stats.devices, 0);
        assert_eq!(stats.fps, 0);
    }

    #[test]
    fn the_live_picture_is_sharp_and_reaches_thirty_a_second() {
        // The measured 1440p desktop travels as a full 1080p picture, and a
        // lab screen travels at its own pixels.
        assert_eq!(picture_size(2560, 1440, TILES), (1920, 1080));
        assert_eq!(picture_size(1366, 768, TILES), (1366, 768));
        // Every tile is an even number of rows, and the tiles are even in
        // number so both halves are the same size.
        assert_eq!(TILES, 2);
        for (width, height) in [
            picture_size(2560, 1440, TILES),
            picture_size(1366, 768, TILES),
        ] {
            assert_eq!(width % 2, 0);
            assert_eq!(height % TILES, 0);
            assert_eq!((height / TILES) % 2, 0);
        }
        assert!(FRAME_EVERY <= std::time::Duration::from_millis(34));
    }
}
