//! The teacher's screen on the student's computer: decode, place, draw.
//!
//! The network loop hands a whole picture over and goes straight back to
//! reading; a thread of its own decodes the tiles and draws them.
//!
//! An H.264 picture is only whole if the decoder saw the ones before it, so a
//! picture is never skipped quietly: when two arrive before the decoder took
//! the first, both are dropped and the console is asked for a keyframe, and
//! nothing is decoded until that keyframe arrives. That is what keeps a slow
//! student from smearing blocks across the screen for the rest of the lesson.
//!
//! Each picture is decoded straight into one BGRA buffer at the place its tile
//! covers, so nothing is converted twice and no six-megabyte buffer is
//! allocated per frame; the window gives the last buffer back to be reused.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use netsupp_protocol::Message;
use netsupp_protocol::message::ScreenPart;
use netsupp_win::screen_codec::VideoDecoder;

/// One whole picture: both halves of the frame the console encoded together.
pub struct Picture {
    pub width: u16,
    pub height: u16,
    /// True when the decoders can start from it, whatever came before.
    pub keyframe: bool,
    pub parts: Vec<ScreenPart>,
}

/// What happened since the last check, so the agent writes one audit line per
/// event instead of one per picture.
pub struct Events {
    pub started: bool,
    pub stopped: bool,
    pub failures: u64,
}

enum State {
    Empty,
    Picture(Picture),
    Stopped,
}

struct View {
    state: Mutex<State>,
    ready: Condvar,
    reporter: Mutex<std::sync::mpsc::Sender<Message>>,
    /// A picture was dropped before the decoder saw it: every picture until a
    /// keyframe refers to something this student never had.
    broken: AtomicBool,
    asked: Mutex<Option<Instant>>,
}

/// How often this side may ask for a keyframe: the same quarter-of-a-second
/// bound the console keeps on its side.
const ASK_EVERY: Duration = Duration::from_millis(500);

static VIEW: OnceLock<&'static View> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);
static STOPPED: AtomicBool = AtomicBool::new(false);
static FAILURES: AtomicU64 = AtomicU64::new(0);

/// Start the picture thread, or point it at this session's writer. `reporter`
/// is the agent's queue to the console: it is how this side asks for a
/// keyframe.
pub fn start(reporter: std::sync::mpsc::Sender<Message>) {
    let view = *VIEW.get_or_init(|| {
        let view: &'static View = Box::leak(Box::new(View {
            state: Mutex::new(State::Empty),
            ready: Condvar::new(),
            reporter: Mutex::new(reporter.clone()),
            broken: AtomicBool::new(false),
            asked: Mutex::new(None),
        }));
        std::thread::Builder::new()
            .name("netsupp-picture".to_string())
            .spawn(move || decode_loop(view))
            .ok();
        view
    });
    *lock(&view.reporter) = reporter;
}

/// What becomes of a picture that just arrived.
#[derive(Debug, PartialEq, Eq)]
enum Take {
    /// Queue it for the decoder, behind nothing.
    Queue,
    /// It starts a new chain, so it replaces whatever waits.
    Restart,
    /// Drop it, and drop what waits too: one of the two would be skipped.
    Drop,
}

/// An H.264 picture is only whole if the decoder saw every picture before it.
fn take(keyframe: bool, broken: bool, waiting: bool) -> Take {
    if keyframe {
        Take::Restart
    } else if broken || waiting {
        Take::Drop
    } else {
        Take::Queue
    }
}

/// Hand a picture to the picture thread. `false` means it was not taken: this
/// student is waiting for a keyframe, and a keyframe was asked for.
pub fn offer(picture: Picture) -> bool {
    let Some(view) = VIEW.get().copied() else {
        return false;
    };
    let mut state = lock(&view.state);
    let choice = take(
        picture.keyframe,
        view.broken.load(Ordering::Acquire),
        matches!(*state, State::Picture(_)),
    );
    match choice {
        Take::Restart => {
            view.broken.store(false, Ordering::Release);
            *state = State::Picture(picture);
            drop(state);
            view.ready.notify_one();
            true
        }
        Take::Queue => {
            *state = State::Picture(picture);
            drop(state);
            view.ready.notify_one();
            true
        }
        Take::Drop => {
            view.broken.store(true, Ordering::Release);
            *state = State::Empty;
            drop(state);
            ask_for_keyframe(view);
            false
        }
    }
}

/// The teacher stopped sharing: close the viewer and forget the decoders.
pub fn stop() {
    let Some(view) = VIEW.get().copied() else {
        return;
    };
    let mut state = lock(&view.state);
    if matches!(*state, State::Stopped) {
        return;
    }
    *state = State::Stopped;
    drop(state);
    view.ready.notify_one();
}

pub fn take_events() -> Events {
    Events {
        started: STARTED.swap(false, Ordering::AcqRel),
        stopped: STOPPED.swap(false, Ordering::AcqRel),
        failures: FAILURES.swap(0, Ordering::AcqRel),
    }
}

fn ask_for_keyframe(view: &'static View) {
    let mut asked = lock(&view.asked);
    let now = Instant::now();
    if asked.is_some_and(|at| now.duration_since(at) < ASK_EVERY) {
        return;
    }
    *asked = Some(now);
    drop(asked);
    let _ = lock(&view.reporter).send(Message::ScreenKeyframe);
}

fn lock<T>(slot: &Mutex<T>) -> MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::{Take, take};

    #[test]
    fn a_keyframe_always_starts_the_chain_again() {
        assert_eq!(take(true, false, false), Take::Restart);
        assert_eq!(take(true, true, true), Take::Restart);
    }

    #[test]
    fn a_picture_behind_nothing_is_decoded() {
        assert_eq!(take(false, false, false), Take::Queue);
    }

    #[test]
    fn a_picture_that_would_be_skipped_is_dropped_with_the_one_waiting() {
        assert_eq!(take(false, false, true), Take::Drop);
    }

    #[test]
    fn nothing_is_decoded_after_a_gap_until_a_keyframe() {
        assert_eq!(take(false, true, false), Take::Drop);
        assert_eq!(take(false, true, true), Take::Drop);
    }
}

fn decode_loop(view: &'static View) {
    let mut decoders: Vec<VideoDecoder> = Vec::new();
    let mut picture: Option<Vec<u8>> = None;
    loop {
        let mut state = lock(&view.state);
        while matches!(*state, State::Empty) {
            state = view
                .ready
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        let next = std::mem::replace(&mut *state, State::Empty);
        drop(state);
        let job = match next {
            State::Picture(picture) => picture,
            State::Stopped => {
                netsupp_win::watch::hide();
                STOPPED.store(true, Ordering::Release);
                decoders.clear();
                picture = None;
                continue;
            }
            State::Empty => continue,
        };
        let width = usize::from(job.width);
        let height = usize::from(job.height);
        if width == 0 || height == 0 || job.parts.is_empty() {
            continue;
        }
        let needed = width * height * 4;
        if picture.as_ref().is_none_or(|buffer| buffer.len() != needed) {
            picture = Some(vec![0u8; needed]);
        }
        if decoders.len() != job.parts.len() {
            decoders = (0..job.parts.len()).map(|_| VideoDecoder::new()).collect();
        }
        let mut buffer = picture.take().expect("a picture buffer");
        let mut decoded = true;
        for (index, part) in job.parts.iter().enumerate() {
            if decoders[index]
                .decode_bgra_into(&part.data, &mut buffer, width, usize::from(part.top))
                .is_none()
            {
                decoded = false;
                break;
            }
        }
        if !decoded {
            // A picture that refers to one this student never saw cannot be
            // drawn; nothing else is drawn until a keyframe arrives, because
            // the pictures after it depend on it too.
            FAILURES.fetch_add(1, Ordering::Relaxed);
            view.broken.store(true, Ordering::Release);
            picture = Some(buffer);
            ask_for_keyframe(view);
            continue;
        }
        match netsupp_win::watch::show_bgra(job.width, job.height, buffer) {
            Ok(recycled) => {
                picture = recycled;
                STARTED.store(true, Ordering::Release);
            }
            Err(_) => {
                FAILURES.fetch_add(1, Ordering::Relaxed);
                picture = None;
            }
        }
    }
}
