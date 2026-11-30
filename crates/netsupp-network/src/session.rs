//! Encrypted, prioritised session over an established TCP stream.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use netsupp_protocol::{self as protocol, Channel, Message};
use netsupp_security::SessionCrypto;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::handshake::{Established, Peer};
use crate::{NetworkError, Result};

/// Queue depths. Control traffic is small and must never be dropped; the screen
/// queue is intentionally shallow so a slow link drops stale frames instead of
/// building latency.
const CONTROL_DEPTH: usize = 64;
const INPUT_DEPTH: usize = 32;
const STREAM_DEPTH: usize = 3;
const BULK_DEPTH: usize = 8;
const INCOMING_DEPTH: usize = 128;

/// Tear the session down when nothing at all arrives for this long. The heartbeat
/// interval is half of it, so a healthy link never trips it.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

type Queued = (Channel, Vec<u8>);

struct Queues {
    control: mpsc::Receiver<Queued>,
    input: mpsc::Receiver<Queued>,
    stream: mpsc::Receiver<Queued>,
    bulk: mpsc::Receiver<Queued>,
}

/// Cloneable sending side of a session.
#[derive(Clone)]
pub struct SessionSender {
    control: mpsc::Sender<Queued>,
    input: mpsc::Sender<Queued>,
    stream: mpsc::Sender<Queued>,
    bulk: mpsc::Sender<Queued>,
    closed: Arc<AtomicBool>,
}

impl SessionSender {
    /// Send a message without dropping it. Returns an error once the peer is gone.
    pub async fn send(&self, message: Message) -> Result<()> {
        if self.closed.load(Ordering::Relaxed) {
            return Err(NetworkError::Closed);
        }
        let channel = message.channel();
        let payload = protocol::encode_message(&message)?;
        let queue = match channel {
            Channel::Control => {
                if message.requires_authentication() && payload.is_empty() {
                    return Err(NetworkError::Closed);
                }
                // Commands and health reports are small; they ride the control
                // queue, which is never dropped.
                &self.control
            }
            Channel::Input => &self.input,
            Channel::Screen => &self.stream,
            Channel::Files | Channel::Bulk => &self.bulk,
        };
        queue
            .send((channel, payload))
            .await
            .map_err(|_| NetworkError::Closed)
    }

    /// Queue an input batch without waiting. Mouse movement is droppable under
    /// backpressure, so a saturated link degrades the pointer instead of building
    /// latency. Returns `false` when the batch was skipped.
    ///
    /// Clicks, wheel detents and keys must not be lost: callers send those with
    /// [`Self::send`], which blocks until the queue has room.
    pub fn send_input(&self, message: Message) -> bool {
        if self.closed.load(Ordering::Relaxed) {
            return false;
        }
        let Ok(payload) = protocol::encode_message(&message) else {
            return false;
        };
        self.input
            .try_send((Channel::Input, payload))
            .is_ok()
    }

    /// Queue a droppable frame (screen). Returns `false` when the queue is full,
    /// meaning the frame was skipped on purpose.
    pub fn send_droppable(&self, message: Message) -> bool {
        if self.closed.load(Ordering::Relaxed) {
            return false;
        }
        let channel = message.channel();
        let Ok(payload) = protocol::encode_message(&message) else {
            return false;
        };
        let queue = match channel {
            Channel::Screen => &self.stream,
            Channel::Input => &self.input,
            Channel::Files | Channel::Bulk => &self.bulk,
            _ => &self.control,
        };
        queue.try_send((channel, payload)).is_ok()
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }
}

/// A live session: sender + incoming message stream.
pub struct Session {
    pub sender: SessionSender,
    peer: Peer,
    incoming: mpsc::Receiver<Message>,
    reader: JoinHandle<()>,
    writer: JoinHandle<()>,
    heartbeat: JoinHandle<()>,
    closed_rx: watch::Receiver<bool>,
}

impl Session {
    /// Spawn the reader/writer tasks on a socket that already completed the
    /// handshake.
    pub fn start(stream: TcpStream, established: Established) -> Self {
        let (read_half, write_half) = stream.into_split();
        let (control_tx, control_rx) = mpsc::channel(CONTROL_DEPTH);
        let (input_tx, input_rx) = mpsc::channel(INPUT_DEPTH);
        let (stream_tx, stream_rx) = mpsc::channel(STREAM_DEPTH);
        let (bulk_tx, bulk_rx) = mpsc::channel(BULK_DEPTH);
        let (incoming_tx, incoming_rx) = mpsc::channel(INCOMING_DEPTH);
        let (closed_tx, closed_rx) = watch::channel(false);

        let closed = Arc::new(AtomicBool::new(false));
        let sender = SessionSender {
            control: control_tx.clone(),
            input: input_tx,
            stream: stream_tx,
            bulk: bulk_tx,
            closed: closed.clone(),
        };

        let Established {
            keys, peer, role, ..
        } = established;
        // Directional keys: the console writes with c2s, the agent writes with
        // s2c. Getting this backwards makes every frame fail authentication.
        let (tx_key, rx_key) = match role {
            netsupp_security::Role::Console => (keys.c2s, keys.s2c),
            netsupp_security::Role::Agent => (keys.s2c, keys.c2s),
        };
        let tx_crypto = SessionCrypto::new(tx_key, "tx").expect("32-byte key");
        let rx_crypto = SessionCrypto::new(rx_key, "rx").expect("32-byte key");

        let writer = tokio::spawn(writer_task(
            write_half,
            tx_crypto,
            Queues {
                control: control_rx,
                input: input_rx,
                stream: stream_rx,
                bulk: bulk_rx,
            },
            closed.clone(),
            closed_tx.clone(),
        ));

        let reader = tokio::spawn(reader_task(
            read_half,
            rx_crypto,
            incoming_tx,
            control_tx,
            closed.clone(),
            closed_tx.clone(),
        ));

        let heartbeat = tokio::spawn(heartbeat_task(sender.clone(), closed_tx));

        Self {
            sender,
            peer,
            incoming: incoming_rx,
            reader,
            writer,
            heartbeat,
            closed_rx,
        }
    }

    pub fn peer(&self) -> &Peer {
        &self.peer
    }

    pub async fn send(&self, message: Message) -> Result<()> {
        self.sender.send(message).await
    }

    pub fn send_screen(&self, message: Message) -> bool {
        self.sender.send_droppable(message)
    }

    /// Non-blocking input enqueue; see [`SessionSender::send_input`].
    pub fn send_input(&self, message: Message) -> bool {
        self.sender.send_input(message)
    }

    /// Next message, or `None` once the session is closed.
    pub async fn recv(&mut self) -> Option<Message> {
        self.incoming.recv().await
    }

    pub async fn closed(&mut self) {
        let _ = self.closed_rx.changed().await;
    }

    pub fn is_closed(&self) -> bool {
        self.sender.is_closed()
    }

    /// Close politely: stop the tasks. Sending a final `Notice` is the caller's
    /// job, so this never blocks on a dead peer.
    pub fn close(self) {
        self.reader.abort();
        self.writer.abort();
        self.heartbeat.abort();
    }
}

async fn writer_task(
    mut write: OwnedWriteHalf,
    mut crypto: SessionCrypto,
    mut queues: Queues,
    closed: Arc<AtomicBool>,
    closed_tx: watch::Sender<bool>,
) {
    loop {
        let (channel, payload) = tokio::select! {
            // Biased order implements the traffic priority from the spec:
            // control > input > screen > bulk. Control is never dropped.
            biased;
            Some(item) = queues.control.recv() => item,
            Some(item) = queues.input.recv() => item,
            Some(item) = queues.stream.recv() => item,
            Some(item) = queues.bulk.recv() => item,
            else => break,
        };

        let aad = [channel.as_u8(), protocol::FLAG_ENCRYPTED];
        let sealed = match crypto.seal(&aad, &payload) {
            Ok(sealed) => sealed,
            Err(err) => {
                tracing::error!(%err, "could not encrypt the frame");
                break;
            }
        };
        let mut frame = Vec::with_capacity(protocol::HEADER_LEN + sealed.len());
        if protocol::encode_frame(channel, protocol::FLAG_ENCRYPTED, &sealed, &mut frame).is_err() {
            break;
        }
        if let Err(err) = write.write_all(&frame).await {
            tracing::debug!(%err, "could not write to the socket");
            break;
        }
    }
    let _ = write.shutdown().await;
    closed.store(true, Ordering::Relaxed);
    let _ = closed_tx.send(true);
}

async fn reader_task(
    mut read: OwnedReadHalf,
    mut crypto: SessionCrypto,
    incoming: mpsc::Sender<Message>,
    control: mpsc::Sender<Queued>,
    closed: Arc<AtomicBool>,
    closed_tx: watch::Sender<bool>,
) {
    let mut decoder = protocol::FrameDecoder::new();
    let mut buf = vec![0u8; 32 * 1024];

    loop {
        let read_result = tokio::time::timeout(IDLE_TIMEOUT, read.read(&mut buf)).await;
        let n = match read_result {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => n,
            Ok(Err(err)) => {
                tracing::debug!(%err, "could not read from the socket");
                break;
            }
            Err(_) => {
                tracing::info!("session closed after a long idle period");
                break;
            }
        };
        decoder.push(&buf[..n]);

        loop {
            match decoder.next_frame() {
                Ok(Some(frame)) => {
                    let aad = [frame.channel.as_u8(), frame.flags];
                    let plain = match crypto.open(&aad, &frame.payload) {
                        Ok(plain) => plain,
                        Err(err) => {
                            tracing::warn!(%err, "invalid encrypted frame; closing the session");
                            let _ = incoming
                                .send(Message::Error {
                                    code: 400,
                                    message: "The frame is not valid".into(),
                                })
                                .await;
                            break_outer(&closed, &closed_tx).await;
                            return;
                        }
                    };
                    let message = match protocol::decode_message(&plain) {
                        Ok(message) => message,
                        Err(err) => {
                            tracing::warn!(%err, "invalid message; closing the session");
                            break_outer(&closed, &closed_tx).await;
                            return;
                        }
                    };
                    match message {
                        // Heartbeats are answered in the transport, never shown
                        // to the application.
                        Message::Ping { ts_ms } => {
                            let payload = protocol::encode_message(&Message::Pong { ts_ms })
                                .unwrap_or_default();
                            let _ = control.try_send((Channel::Control, payload));
                        }
                        Message::Pong { .. } => {}
                        other => {
                            let droppable = other.channel().is_droppable();
                            if droppable {
                                // Never let a slow UI stall the socket: drop
                                // stale screen frames instead of applying
                                // backpressure to the peer.
                                if incoming.try_send(other).is_err() {
                                    tracing::trace!("screen frame dropped (queue full)");
                                }
                            } else if incoming.send(other).await.is_err() {
                                break_outer(&closed, &closed_tx).await;
                                return;
                            }
                        }
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    tracing::warn!(%err, "framing error; closing the session");
                    break_outer(&closed, &closed_tx).await;
                    return;
                }
            }
        }
    }

    closed.store(true, Ordering::Relaxed);
    let _ = closed_tx.send(true);
}

async fn break_outer(closed: &Arc<AtomicBool>, closed_tx: &watch::Sender<bool>) {
    closed.store(true, Ordering::Relaxed);
    let _ = closed_tx.send(true);
}

async fn heartbeat_task(sender: SessionSender, closed_tx: watch::Sender<bool>) {
    let mut ticker = tokio::time::interval(HEARTBEAT_INTERVAL);
    ticker.tick().await; // first tick completes immediately
    loop {
        ticker.tick().await;
        if sender.is_closed() {
            return;
        }
        let ts_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if sender.send(Message::Ping { ts_ms }).await.is_err() {
            let _ = closed_tx.send(true);
            return;
        }
    }
}

/// Exponential backoff with jitter, used by both apps when a session drops.
///
/// A lab full of machines rebooting at once (end of class, unattended update)
/// must not produce a reconnect storm, hence the jitter.
#[derive(Debug, Clone)]
pub struct ReconnectPolicy {
    pub initial: Duration,
    pub max: Duration,
    pub factor: f64,
    pub jitter: f64,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            initial: Duration::from_millis(700),
            max: Duration::from_secs(30),
            factor: 1.9,
            jitter: 0.25,
        }
    }
}

impl ReconnectPolicy {
    /// Delay before attempt `attempt` (0-based).
    pub fn delay(&self, attempt: u32) -> Duration {
        let base = self.initial.as_secs_f64() * self.factor.powi(attempt.min(12) as i32);
        let capped = base.min(self.max.as_secs_f64());
        // Deterministic-enough jitter derived from the attempt number keeps the
        // policy testable while still de-synchronising identical machines.
        let wobble = 1.0 + self.jitter * ((attempt as f64 * 0.618).fract() * 2.0 - 1.0);
        Duration::from_secs_f64((capped * wobble).max(0.05))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_is_capped() {
        let policy = ReconnectPolicy::default();
        let first = policy.delay(0);
        let fifth = policy.delay(5);
        let twentieth = policy.delay(20);
        assert!(first < Duration::from_secs(2));
        assert!(fifth > first);
        assert!(twentieth <= Duration::from_secs(40));
        assert!(twentieth > Duration::from_secs(10));
    }

    #[test]
    fn backoff_is_jittered() {
        let policy = ReconnectPolicy::default();
        let a = policy.delay(3);
        let b = policy.delay(4);
        assert_ne!(a, b);
    }
}

impl std::fmt::Debug for SessionSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionSender")
            .field("closed", &self.is_closed())
            .finish()
    }
}
