//! Teacher screen broadcasting (Phase 5).
//!
//! The teacher's desktop is captured **once** per tick and the same JPEG is
//! fanned out to every authorised session. Encoding N times for N students is
//! the classic mistake that melts a classroom network; here the cost per extra
//! student is one AEAD seal of an already-encoded frame.
//!
//! Frames go on the screen channel, which is droppable: when a student's link
//! slows down, that student drops frames instead of slowing the whole broadcast.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use netsupp_protocol::{BroadcastFrame, Message};
use tracing::{debug, info, warn};

use crate::state::{BroadcastSettings, BroadcastView, DashboardEvent, Inner};

impl Inner {
    pub fn broadcast_view(&self) -> BroadcastView {
        let cfg = *self.broadcast_cfg.lock().expect("broadcast cfg");
        BroadcastView {
            active: self.broadcast_active.load(Ordering::Relaxed),
            viewers: self.broadcast_viewers.load(Ordering::Relaxed),
            seq: self.broadcast_seq.load(Ordering::Relaxed),
            width: cfg.width,
            fps: cfg.fps,
            quality: cfg.quality,
        }
    }

    fn publish_broadcast(&self) {
        let _ = self
            .events
            .send(DashboardEvent::Snapshot(Box::new(self.snapshot())));
    }

    /// Start or stop the broadcast. Starting is idempotent; the capture loop
    /// exits by itself once `broadcast_active` turns false.
    pub fn set_broadcast(self: &Arc<Self>, active: bool, settings: Option<BroadcastSettings>) {
        if let Some(settings) = settings {
            *self.broadcast_cfg.lock().expect("broadcast cfg") = settings.clamped();
        }
        let was_active = self.broadcast_active.swap(active, Ordering::SeqCst);
        if active && !was_active {
            self.broadcast_viewers.store(0, Ordering::Relaxed);
            self.spawn_broadcast_loop();
        }
        if active && !was_active {
            self.note_lesson_event("broadcast_started", None, "");
        } else if !active && was_active {
            self.note_lesson_event("broadcast_closed", None, "");
        }
        self.publish_broadcast();
    }

    fn spawn_broadcast_loop(self: &Arc<Self>) {
        let state = self.clone();
        tokio::spawn(async move {
            let started = std::time::Instant::now();
            let mut seq: u32 = 0;
            info!("teacher broadcast started");
            loop {
                if state.shutdown.load(Ordering::Relaxed)
                    || !state.broadcast_active.load(Ordering::Relaxed)
                {
                    break;
                }
                let cfg = *state.broadcast_cfg.lock().expect("broadcast cfg");
                let tick = Duration::from_millis(1000 / cfg.fps.max(1) as u64);
                let tick_started = std::time::Instant::now();

                // Capture off the async threads: GDI grab + JPEG encode is 5–20 ms
                // of pure CPU and must never block a session's I/O.
                let captured = tokio::task::spawn_blocking(move || {
                    netsupp_windows_compat::capture::capture_primary_thumbnail(
                        cfg.width, cfg.quality,
                    )
                })
                .await;

                match captured {
                    Ok(Ok(thumb)) => {
                        seq = seq.wrapping_add(1);
                        let frame = BroadcastFrame {
                            seq,
                            width: thumb.width as u16,
                            height: thumb.height as u16,
                            quality: cfg.quality,
                            captured_ms: thumb.captured_ms,
                            jpeg: thumb.jpeg,
                            last: false,
                        };
                        let message = Message::Broadcast(frame);
                        let mut delivered = 0usize;
                        for sender in state.broadcast_targets() {
                            if sender.send_droppable(message.clone()) {
                                delivered += 1;
                            }
                        }
                        state.broadcast_seq.store(seq, Ordering::Relaxed);
                        state.broadcast_viewers.store(delivered, Ordering::Relaxed);
                        if seq % 30 == 0 {
                            debug!(seq, delivered, "broadcast frame sent");
                        }
                    }
                    Ok(Err(err)) => {
                        warn!(%err, "could not record the teacher screen for broadcast");
                        // A transient capture failure (locked session, display
                        // change) must not kill the broadcast.
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        continue;
                    }
                    Err(err) => {
                        warn!(%err, "screen recording task cancelled");
                        break;
                    }
                }

                let elapsed = tick_started.elapsed();
                if elapsed < tick {
                    tokio::time::sleep(tick - elapsed).await;
                }
            }

            // Tell every viewer to close its window, even if nobody is listening.
            let end = Message::Broadcast(BroadcastFrame {
                seq: seq.wrapping_add(1),
                width: 0,
                height: 0,
                quality: 0,
                captured_ms: 0,
                jpeg: Vec::new(),
                last: true,
            });
            for sender in state.broadcast_targets() {
                sender.send_droppable(end.clone());
            }
            state.broadcast_viewers.store(0, Ordering::Relaxed);
            info!(
                frames = seq,
                secs = started.elapsed().as_secs(),
                "teacher broadcast ended"
            );
            state.publish_broadcast();
        });
    }
}
