//! The teacher's screen, shared with the class.
//!
//! Fifteen H.264 pictures a second go out through the console's own queue
//! table. A picture that did not change is not sent, so a still desktop costs
//! nothing; only changed pictures are encoded. A student that joins late asks
//! for a keyframe immediately and sees the screen at 1600 × 900 instead of the
//! old 160 × 90 raw picture. The loop sleeps only the time the frame budget
//! has left, so capture and encoding do not add latency on top of the frame
//! interval.
//!
//! A capture that fails (the lock screen, a driver reset) is retried instead
//! of ending the share. An empty frame (zero width) is the end of the share.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use netsupp_protocol::Message;

use crate::console::{ConsoleHandle, Outbound, OutboundSender, SenderTable, log_line};

/// Fifteen pictures a second: enough for typing and scrolling, and a still
/// desktop is not sent at all. The loop keeps this cadence even when capture
/// and encoding take part of the interval.
pub const FRAME_EVERY: Duration = Duration::from_millis(66);
/// The live picture fits this box; the screen's own shape is kept. 1600 × 900
/// is the best balance for a 1080p lab screen: a 1920 × 1080 capture measured
/// ~38 ms plus ~40 ms of encoding here, so it could not hold fifteen frames a
/// second on the same CPU; 1600 × 900 does, and text is still sharper than
/// 720p.
pub const WIDTH: u32 = 1600;
pub const HEIGHT: u32 = 900;
/// A capture that keeps failing for this many frames is a broken share, not a
/// locked screen; the window says so and stops instead of spinning.
const GIVE_UP_AFTER: u32 = 120;
/// A summary line every this many seconds; ten lines a second would bury
/// the log a teacher reads.
const LOG_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub sharing: bool,
    /// Pictures actually sent since the share started.
    pub frames: u64,
    /// Students the last picture reached.
    pub devices: u64,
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
/// Bytes of the last encoded picture, for the log.
static LAST_BYTES: AtomicU64 = AtomicU64::new(0);
/// The picture last sent, for "nothing changed".
static LAST: Mutex<Option<Vec<u8>>> = Mutex::new(None);

pub fn sharing() -> bool {
    RUNNING.load(Ordering::Acquire)
}

pub fn stats() -> Stats {
    Stats {
        sharing: sharing(),
        frames: FRAMES.load(Ordering::Relaxed),
        devices: DEVICES.load(Ordering::Relaxed),
    }
}

/// Start sharing this computer's screen. A second call is the same share, not
/// a second thread, and the counters start again.
pub fn start(handle: &ConsoleHandle) -> Result<(), String> {
    let epoch = EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    RUNNING.store(true, Ordering::SeqCst);
    FRAMES.store(0, Ordering::Relaxed);
    DEVICES.store(0, Ordering::Relaxed);
    LAST_BYTES.store(0, Ordering::Relaxed);
    if let Ok(mut last) = LAST.lock() {
        *last = None;
    }
    let senders = handle.senders();
    let data_dir = handle.data_dir().to_path_buf();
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

/// Sleep only the unused part of this frame's budget. Encoding, capture and
/// sending already took their time; adding a full interval after them would
/// silently turn fifteen pictures a second into ten or eleven.
fn pace(frame_started: Instant) {
    let spent = frame_started.elapsed();
    if spent < FRAME_EVERY {
        std::thread::sleep(FRAME_EVERY - spent);
    }
}

fn run(senders: SenderTable, data_dir: std::path::PathBuf, epoch: u64) {
    let mut failures = 0u32;
    let mut skipped = 0u64;
    let mut seq = 0u32;
    let mut encoder: Option<netsupp_win::screen_codec::VideoEncoder> = None;
    // Which connection received the previous picture. A student that was not
    // here then, or that reconnected with the same device id, gets a keyframe
    // at the next frame even when the screen did not change.
    let mut known: HashMap<String, OutboundSender> = HashMap::new();
    // The first frame is worth a line too: a teacher looks for a sign that
    // the share is on, not for the size of the log.
    let mut last_log: Option<Instant> = None;
    loop {
        if EPOCH.load(Ordering::Acquire) != epoch || !RUNNING.load(Ordering::Acquire) {
            break;
        }
        let frame_started = Instant::now();
        let frame = match netsupp_win::screen::grab_fit(WIDTH, HEIGHT) {
            Ok(frame) => {
                failures = 0;
                frame
            }
            Err(err) => {
                failures += 1;
                if failures == 1 {
                    // A locked screen or a reset adapter is normal; the
                    // share keeps trying instead of ending over it.
                    log_line(&data_dir, &format!("the screen cannot be read yet: {err}"));
                }
                if failures >= GIVE_UP_AFTER {
                    log_line(
                        &data_dir,
                        "the screen share stopped: no screen could be read",
                    );
                    if EPOCH.load(Ordering::Acquire) == epoch {
                        RUNNING.store(false, Ordering::Release);
                    }
                    break;
                }
                pace(frame_started);
                continue;
            }
        };
        // Take one snapshot of the queue: a student that joins during the
        // encode is picked up at the next frame, and no lock is held while the
        // CPU encodes. The snapshot also tells us who has never seen a picture.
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

        let changed = match LAST.lock() {
            Ok(last) => last.as_deref() != Some(frame.rgb.as_slice()),
            Err(_) => true,
        };
        if !changed && !fresh {
            skipped += 1;
            pace(frame_started);
            continue;
        }
        if encoder.is_none() {
            match netsupp_win::screen_codec::VideoEncoder::new(
                frame.width as usize,
                frame.height as usize,
            ) {
                Ok(made) => encoder = Some(made),
                Err(err) => {
                    log_line(&data_dir, &format!("the screen share cannot start: {err}"));
                    if EPOCH.load(Ordering::Acquire) == epoch {
                        RUNNING.store(false, Ordering::Release);
                    }
                    break;
                }
            }
        }
        if fresh {
            if let Some(encoder) = encoder.as_mut() {
                // A new student must not wait for the regular GOP boundary.
                encoder.request_keyframe();
                log_line(&data_dir, "screen: a new student asked for a keyframe");
            }
        }
        let data = match encoder.as_mut() {
            Some(encoder) => {
                match encoder.encode(frame.width as usize, frame.height as usize, &frame.rgb) {
                    Ok(data) => data,
                    Err(err) => {
                        log_line(
                            &data_dir,
                            &format!("the screen picture could not be encoded: {err}"),
                        );
                        pace(frame_started);
                        continue;
                    }
                }
            }
            None => continue,
        };
        let encoded_size = data.len();
        let keyframe = netsupp_win::screen_codec::is_keyframe(&data);
        let message = Message::Screen {
            width: frame.width as u16,
            height: frame.height as u16,
            seq,
            keyframe,
            data,
        };
        seq = seq.wrapping_add(1);
        // The picture just encoded is the next "unchanged" comparison. Move
        // its RGB buffer into the slot instead of cloning 4.3 MB per frame.
        if let Ok(mut last) = LAST.lock() {
            *last = Some(frame.rgb);
        }
        let wire = match message.to_frame() {
            Ok(frame) => Arc::new(frame.encode()),
            Err(err) => {
                log_line(
                    &data_dir,
                    &format!("the screen picture does not fit one frame: {err}"),
                );
                pace(frame_started);
                continue;
            }
        };
        let _send = SEND_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if EPOCH.load(Ordering::Acquire) != epoch || !RUNNING.load(Ordering::Acquire) {
            break;
        }
        // One encoded frame, one Arc: every student gets the same bytes,
        // without a per-student message copy or a per-student encode.
        let sent_devices = targets
            .iter()
            .filter(|(_, sender)| sender.send(Outbound::Screen(Arc::clone(&wire))).is_ok())
            .count() as u64;
        DEVICES.store(sent_devices, Ordering::Relaxed);
        FRAMES.fetch_add(1, Ordering::Relaxed);
        drop(_send);
        if last_log.is_none_or(|at| at.elapsed() >= LOG_EVERY) {
            last_log = Some(Instant::now());
            log_line(
                &data_dir,
                &format!(
                    "screen: frames={} devices={sent_devices} skipped={skipped} bytes={encoded_size} keyframe={keyframe}",
                    FRAMES.load(Ordering::Relaxed)
                ),
            );
        }
        pace(frame_started);
    }
    if EPOCH.load(Ordering::Acquire) == epoch {
        RUNNING.store(false, Ordering::Release);
    }
}

/// End the share and close every viewer with an empty frame.
pub fn stop(handle: &ConsoleHandle) -> Result<usize, String> {
    // Invalidate the running share first, then take the send lock. A frame
    // already inside the lock finishes; every later frame sees the new epoch
    // and exits. The empty frame is sent after that lock, so it is last.
    EPOCH.fetch_add(1, Ordering::SeqCst);
    let was_running = RUNNING.swap(false, Ordering::SeqCst);
    if let Ok(mut last) = LAST.lock() {
        *last = None;
    }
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
        data: Vec::new(),
    });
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
    use super::{FRAME_EVERY, HEIGHT, WIDTH, sharing, stats};

    #[test]
    fn a_share_that_never_started_has_no_frames() {
        let stats = stats();
        assert!(!sharing());
        assert_eq!(stats.frames, 0);
        assert_eq!(stats.devices, 0);
    }

    #[test]
    fn the_live_picture_is_sharp_and_even() {
        assert_eq!(WIDTH, 1600);
        assert_eq!(HEIGHT, 900);
        assert_eq!(WIDTH % 2, 0);
        assert_eq!(HEIGHT % 2, 0);
        assert!(FRAME_EVERY <= std::time::Duration::from_millis(66));
        // The old raw picture was 160 × 90: this is 100 times the pixels.
        assert_eq!((WIDTH * HEIGHT) / (160 * 90), 100);
    }
}
