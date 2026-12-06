//! The teacher's screen, shared with the class.
//!
//! Four small pictures a second go out through the console's own queue table.
//! A picture that did not change is not sent, so a still desktop costs
//! nothing; when the class grows or shrinks the same picture is sent once
//! more, so a laptop that connects after the share started draws the screen
//! within a frame with no join step and no extra click. A capture that fails
//! (the lock screen, a driver reset) is retried instead of ending the share.
//! An empty frame (zero width) is the end of the share.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use netsupp_protocol::Message;

use crate::console::{ConsoleHandle, log_line};

/// Four pictures a second: a mouse that moves is shown as it moves, and a
/// still desktop is not sent at all.
pub const FRAME_EVERY: Duration = Duration::from_millis(250);
/// The same width as the live wall: 160 × 90 × 3 is 43,200 bytes, which is
/// one 63,000-byte frame without bundling an encoder.
pub const WIDTH: u32 = 160;
/// A capture that keeps failing for this many frames is a broken share, not a
/// locked screen; the window says so and stops instead of spinning.
const GIVE_UP_AFTER: u32 = 120;
/// A summary line every this many seconds; four lines a second would bury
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
static FRAMES: AtomicU64 = AtomicU64::new(0);
static DEVICES: AtomicU64 = AtomicU64::new(0);
/// The picture last sent, for "nothing changed" and "the class changed".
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
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    FRAMES.store(0, Ordering::Relaxed);
    DEVICES.store(0, Ordering::Relaxed);
    if let Ok(mut last) = LAST.lock() {
        *last = None;
    }
    let senders = handle.senders();
    let data_dir = handle.data_dir().to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("netsupp-screen".to_string())
        .spawn(move || run(senders, data_dir));
    if spawned.is_err() {
        RUNNING.store(false, Ordering::Release);
        return Err("the screen share thread could not start".to_string());
    }
    Ok(())
}

fn run(
    senders: std::sync::Arc<
        Mutex<std::collections::HashMap<String, std::sync::mpsc::Sender<Message>>>,
    >,
    data_dir: std::path::PathBuf,
) {
    let mut last_devices = 0u64;
    let mut failures = 0u32;
    let mut skipped = 0u64;
    // The first frame is worth a line too: a teacher looks for a sign that
    // the share is on, not for the size of the log.
    let mut last_log: Option<Instant> = None;
    loop {
        if !RUNNING.load(Ordering::Acquire) {
            break;
        }
        let frame = match netsupp_win::screen::grab(WIDTH) {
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
                    log_line(&data_dir, "the screen share stopped: no screen could be read");
                    RUNNING.store(false, Ordering::Release);
                    break;
                }
                std::thread::sleep(FRAME_EVERY);
                continue;
            }
        };
        // The table's size is the class; a change means a laptop joined or
        // left, and even a still picture is worth one frame to a new one.
        let devices = senders.lock().map(|table| table.len() as u64).unwrap_or(0);
        let changed = match LAST.lock() {
            Ok(mut last) => {
                let changed = last.as_deref() != Some(frame.rgb.as_slice());
                *last = Some(frame.rgb.clone());
                changed
            }
            Err(_) => true,
        };
        if !changed && devices == last_devices {
            skipped += 1;
            std::thread::sleep(FRAME_EVERY);
            continue;
        }
        let message = Message::Screen {
            width: frame.width as u16,
            height: frame.height as u16,
            rgb: frame.rgb,
        };
        let sent_devices = match senders.lock() {
            Ok(table) => {
                let mut sent = 0u64;
                for sender in table.values() {
                    if sender.send(message.clone()).is_ok() {
                        sent += 1;
                    }
                }
                sent
            }
            Err(_) => 0,
        };
        last_devices = devices;
        DEVICES.store(sent_devices, Ordering::Relaxed);
        FRAMES.fetch_add(1, Ordering::Relaxed);
        if last_log.map_or(true, |at| at.elapsed() >= LOG_EVERY) {
            last_log = Some(Instant::now());
            log_line(
                &data_dir,
                &format!(
                    "screen: frames={} devices={sent_devices} skipped={skipped}",
                    FRAMES.load(Ordering::Relaxed)
                ),
            );
        }
        std::thread::sleep(FRAME_EVERY);
    }
    RUNNING.store(false, Ordering::Release);
}

/// End the share and close every viewer with an empty frame.
pub fn stop(handle: &ConsoleHandle) -> Result<usize, String> {
    let was_running = RUNNING.swap(false, Ordering::SeqCst);
    if let Ok(mut last) = LAST.lock() {
        *last = None;
    }
    if !was_running {
        return Ok(0);
    }
    let told = handle.send_all(Message::Screen {
        width: 0,
        height: 0,
        rgb: Vec::new(),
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
    use super::{sharing, stats, FRAME_EVERY, WIDTH};

    #[test]
    fn a_share_that_never_started_has_no_frames() {
        let stats = stats();
        assert!(!sharing());
        assert_eq!(stats.frames, 0);
        assert_eq!(stats.devices, 0);
    }

    #[test]
    fn a_picture_fits_one_frame() {
        let height = (WIDTH as f32 * 9.0 / 16.0) as usize;
        assert!(WIDTH as usize * height * 3 <= 63_000);
        assert!(FRAME_EVERY >= std::time::Duration::from_millis(200));
    }
}
