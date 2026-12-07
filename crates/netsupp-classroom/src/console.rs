//! The teacher's console: the discovery listener, one session
//! per student and the live state a window draws.
//!
//! The runtime is headless on purpose. `netsupp teacher` starts it and waits;
//! the window starts the same runtime and reads [`ClassroomState`]. Neither
//! owns a second copy of the logic.

use std::collections::HashMap;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use netsupp_audit::AuditFile;
use netsupp_core::Role;
use netsupp_core::config::Settings;
use netsupp_crypto::Identity;
use netsupp_discovery::{Announce, DISCOVERY_PORT, Listener};
use netsupp_protocol::message::hello_payload;
use netsupp_protocol::{Message, VERSION};
use netsupp_store::{
    Attendance, DeviceDetails, DeviceInfoRecord, DeviceRecord, Devices, SqliteStore,
};

use crate::identity;
use crate::state::{ClassroomState, CommandView, DeviceInfoView, HelpView, Thumbnail};
use crate::wire;

/// The console binds loopback until the firewall rule of the local-network
/// milestone exists: listening on every address would open the Windows
/// firewall, and that decision belongs to its own milestone.
/// A student that stops sending for this long is offline.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(10);

static NEXT_COMMAND: AtomicU64 = AtomicU64::new(1);

/// One item on a student's writer queue. A screen picture is already a
/// complete wire frame, so the writer can send it without building or copying
/// the same message once per student.
pub enum Outbound {
    Message(Message),
    Screen(Arc<Vec<u8>>),
}

/// One connection's queue. The token stays the same for every clone of this
/// sender and changes when the student reconnects, so the screen share can
/// tell a new session apart from the old one even when the device id is the
/// same.
///
/// The queue is bounded: eight pictures is a quarter of a second at thirty a
/// second. A student on a slow link falls a quarter of a second behind and then
/// pictures are dropped for it — and a keyframe is asked for — instead of the
/// view falling further and further behind all through the lesson.
#[derive(Clone)]
pub struct OutboundSender {
    sender: mpsc::SyncSender<Outbound>,
    session: Arc<()>,
    keyframe: Arc<AtomicBool>,
    asked_at: Arc<AtomicU64>,
}

impl OutboundSender {
    fn new(sender: mpsc::SyncSender<Outbound>) -> Self {
        Self {
            sender,
            session: Arc::new(()),
            keyframe: Arc::new(AtomicBool::new(false)),
            asked_at: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn send(&self, outbound: Outbound) -> Result<(), mpsc::TrySendError<Outbound>> {
        let result = self.sender.try_send(outbound);
        if matches!(&result, Err(mpsc::TrySendError::Full(Outbound::Screen(_)))) {
            // The picture did not fit in the queue: the student's decoder will
            // miss it, so the next picture is a keyframe it can start from.
            self.request_keyframe();
        }
        result
    }

    /// Ask for a fresh keyframe, at most twice a second: a student whose link
    /// cannot keep up must not turn every picture into a large one.
    pub fn request_keyframe(&self) {
        let now = now_ms().max(0) as u64;
        let last = self.asked_at.load(Ordering::Relaxed);
        if now.saturating_sub(last) < 500 {
            return;
        }
        if self
            .asked_at
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            self.keyframe.store(true, Ordering::Release);
        }
    }

    /// True once when this student has asked for a keyframe.
    pub fn take_keyframe_request(&self) -> bool {
        self.keyframe.swap(false, Ordering::AcqRel)
    }

    pub fn same_session(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.session, &other.session)
    }
}

/// The live connections, in one table the screen share and the tools share.
pub type SenderTable = Arc<Mutex<HashMap<String, OutboundSender>>>;

pub struct ConsoleHandle {
    pub state: Arc<Mutex<ClassroomState>>,
    /// The same database the console writes; the window reads attendance
    /// from it instead of keeping a second copy of the sessions.
    pub store: Arc<SqliteStore>,
    pub control_port: u16,
    senders: SenderTable,
    audit: Option<Audit>,
    data_dir: PathBuf,
}

/// The console's own trail on disk; `None` when the file was already broken
/// before the console started, and the log says so.
type Audit = Arc<Mutex<AuditFile>>;

fn audit_event(audit: Option<&Audit>, actor: &str, action: &str, detail: &str) {
    let Some(audit) = audit else {
        return;
    };
    let mut audit = audit
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Err(err) = audit.append(actor, action, detail) {
        eprintln!("the audit entry {action} could not be written: {err}");
    }
}

impl ConsoleHandle {
    /// Where this console keeps its logs and the files a student received.
    pub fn data_dir(&self) -> &std::path::Path {
        &self.data_dir
    }

    /// The one queue table. The teacher's screen share writes to the whole
    /// class through it; a student that connects afterwards is in this table
    /// before the next frame, so a late device is never left out.
    pub fn senders(&self) -> SenderTable {
        Arc::clone(&self.senders)
    }

    /// Send one message to every connected student.
    pub fn send_all(&self, message: Message) -> usize {
        let Ok(senders) = self.senders.lock() else {
            return 0;
        };
        let mut sent = 0;
        for sender in senders.values() {
            if sender.send(Outbound::Message(message.clone())).is_ok() {
                sent += 1;
            }
        }
        sent
    }

    /// Send one command to one connected student. The answer arrives later,
    /// on the session's read loop, and lands in the state as [`CommandView`].
    pub fn send_command(&self, device: &str, kind: &str, text: &str) -> anyhow::Result<()> {
        let sender = self.sender(device)?;
        let id = NEXT_COMMAND.fetch_add(1, Ordering::Relaxed);
        let message = Message::Command {
            id,
            kind: kind.to_string(),
            text: text.to_string(),
        };
        message
            .to_frame()
            .map_err(|err| anyhow::anyhow!("the command is too long: {err}"))?;
        sender
            .send(Outbound::Message(message))
            .map_err(|_| anyhow::anyhow!("the student is no longer connected"))?;
        log_line(
            &self.data_dir,
            &format!(
                "command sent device={device} kind={kind} text_chars={}",
                text.chars().count()
            ),
        );
        audit_event(
            self.audit.as_ref(),
            "teacher",
            "command_sent",
            &format!("device={device} kind={kind}"),
        );
        Ok(())
    }

    /// The teacher approved a computer that was waiting at the door. It is
    /// remembered on disk, so the approval survives the next restart.
    pub fn approve_device(&self, device: &str) -> anyhow::Result<()> {
        if self.store.device(device)?.is_none() {
            anyhow::bail!("the device is not waiting for approval");
        }
        self.store.set_authorized(device, true)?;
        {
            let mut state = lock(&self.state);
            state.set_authorized(device, true);
        }
        log_line(&self.data_dir, &format!("device approved device={device}"));
        audit_event(
            self.audit.as_ref(),
            "teacher",
            "device_approved",
            &format!("device={device}"),
        );
        Ok(())
    }
}

mod deliver;
mod read;

use read::{ReadContext, read_session};

pub fn start(settings: &mut Settings) -> anyhow::Result<ConsoleHandle> {
    std::fs::create_dir_all(&settings.data_dir)
        .with_context(|| format!("could not create {}", settings.data_dir.display()))?;
    // `$!` in a shell is not always this program's own id, so the console
    // writes the id that actually owns the ports for a script to stop.
    let _ = std::fs::write(
        settings.data_dir.join("netsupp.pid"),
        std::process::id().to_string(),
    );
    let store = Arc::new(
        SqliteStore::open(&settings.data_dir.join("console.db"))
            .context("the console database could not be opened")?,
    );
    if let Ok(closed) = store.close_open_sessions(now_ms()) {
        if closed > 0 {
            log_line(
                &settings.data_dir,
                &format!("closed {closed} session(s) a previous console left open"),
            );
        }
    }

    let identity = identity::load_or_create(&settings.data_dir)?;
    let state = Arc::new(Mutex::new(ClassroomState::new()));
    {
        let mut state = lock(&state);
        for record in store.devices()? {
            if record.authorized {
                state.upsert(&record.device_id, &record.name, false, record.last_seen_ms);
                if let Some(info) = store.info(&record.device_id)? {
                    state.set_info(&record.device_id, inventory_view(info));
                }
            }
        }
    }

    let audit = match AuditFile::open(settings.data_dir.join("audit.jsonl")) {
        Ok(audit) => Some(Arc::new(Mutex::new(audit))),
        Err(err) => {
            log_line(
                &settings.data_dir,
                &format!("the audit trail could not be opened: {err}"),
            );
            None
        }
    };
    log_line(&settings.data_dir, "the console started");
    audit_event(audit.as_ref(), "teacher", "started", "the console started");

    let reply = Announce::signed(
        &identity,
        settings.control_port,
        Some(Role::Teacher),
        settings.display_name.clone(),
    );
    // Every address, because the console is the teacher's side of a classroom
    // on a real network: a socket bound to loopback never hears a broadcast
    // that arrived on the lab's adapter, which is exactly how students stayed
    // invisible. `listen_address` still narrows it to one adapter when a
    // school asks, and the installer opens the firewall for the per-machine
    // install.
    let bind_ip: std::net::IpAddr = match settings.listen_address.as_deref() {
        Some(text) => text
            .parse()
            .with_context(|| format!("`{text}` is not an address to listen on"))?,
        None => std::net::Ipv4Addr::UNSPECIFIED.into(),
    };
    let discovery = Listener::bind_at(SocketAddr::new(bind_ip, DISCOVERY_PORT))
        .context("the discovery port could not be bound")?;
    let discovery_dir = settings.data_dir.clone();
    std::thread::spawn(move || {
        loop {
            match discovery.recv(Duration::from_secs(1)) {
                Ok(Some((announce, from))) => {
                    if !announce.verify() {
                        log_line(
                            &discovery_dir,
                            &format!("ignored an unsigned announcement from {from}"),
                        );
                        continue;
                    }
                    if announce.role == Some(Role::Teacher) {
                        continue;
                    }
                    log_line(
                        &discovery_dir,
                        &format!(
                            "heard a student device={} name={} from {}",
                            announce.device, announce.display_name, from
                        ),
                    );
                    if let Err(err) = discovery.reply(from, &reply) {
                        log_line(
                            &discovery_dir,
                            &format!("a student's announcement could not be answered: {err}"),
                        );
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    log_line(
                        &discovery_dir,
                        &format!("the discovery socket failed: {err}"),
                    );
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    });

    let at = SocketAddr::new(bind_ip, settings.control_port);
    let listener =
        TcpListener::bind(at).with_context(|| format!("control port {at} could not be bound"))?;
    log_line(
        &settings.data_dir,
        &format!("the console listens for students on {at}"),
    );

    let accept_dir = settings.data_dir.clone();
    let accept_store = Arc::clone(&store);
    let accept_state = Arc::clone(&state);
    let accept_audit = audit.clone();
    let senders: SenderTable = Arc::new(Mutex::new(HashMap::new()));
    let accept_senders = Arc::clone(&senders);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(err) => {
                    log_line(&accept_dir, &format!("a connection failed: {err}"));
                    continue;
                }
            };
            let store = Arc::clone(&accept_store);
            let state = Arc::clone(&accept_state);
            let dir = accept_dir.clone();
            let senders = Arc::clone(&accept_senders);
            let audit = accept_audit.clone();
            std::thread::spawn(move || {
                if let Err(err) = session(stream, &store, &state, &dir, &senders, audit.as_ref()) {
                    log_line(&dir, &format!("a session ended with an error: {err}"));
                }
            });
        }
    });

    Ok(ConsoleHandle {
        state,
        store: Arc::clone(&store),
        control_port: settings.control_port,
        senders,
        audit,
        data_dir: settings.data_dir.clone(),
    })
}

/// Closes the session row when the student leaves, on the normal path and
/// on an error path alike. A process that is killed outright leaves the row
/// open; `left_ms` empty is read as "still in class or not closed".
struct OpenSession<'a> {
    store: &'a SqliteStore,
    id: i64,
    data_dir: &'a Path,
    device: String,
    audit: Option<Audit>,
}

impl Drop for OpenSession<'_> {
    fn drop(&mut self) {
        let left = now_ms();
        if self.store.close_session(self.id, left).is_ok() {
            log_line(
                self.data_dir,
                &format!(
                    "session closed device={} id={} left_ms={left}",
                    self.device, self.id
                ),
            );
            audit_event(
                self.audit.as_ref(),
                "student",
                "session_closed",
                &format!("device={} id={} left_ms={left}", self.device, self.id),
            );
        } else {
            log_line(
                self.data_dir,
                &format!(
                    "the session could not be closed device={} id={}",
                    self.device, self.id
                ),
            );
        }
    }
}

fn session(
    mut stream: TcpStream,
    store: &SqliteStore,
    state: &Arc<Mutex<ClassroomState>>,
    data_dir: &Path,
    senders: &SenderTable,
    audit: Option<&Audit>,
) -> anyhow::Result<()> {
    // Pictures are small and must not wait for Nagle to gather another one:
    // a live frame is already a complete, self-contained message.
    let _ = stream.set_nodelay(true);
    // A hello is only useful for one connection: the console chooses the
    // nonce, the student signs it with its pinned key, and a recorded hello
    // from another day is refused.
    let nonce = Identity::generate()
        .context("the system random generator")?
        .seed();
    wire::write(&mut stream, &Message::Challenge { nonce }.to_frame()?)?;
    let (device, name, public_key) = match Message::from_frame(&wire::read(&mut stream)?)? {
        Message::Hello {
            version,
            device,
            name,
            public_key,
            signature,
        } => {
            if version != VERSION {
                anyhow::bail!("the student speaks version {version}, not {VERSION}");
            }
            if Identity::device_id_for(&public_key) != device {
                anyhow::bail!("the hello names {device}, but the key belongs to another device");
            }
            Identity::verify(
                &public_key,
                &hello_payload(&nonce, version, &device, &name, &public_key),
                &signature,
            )
            .context("the hello signature does not cover this connection")?;
            log_line(
                data_dir,
                &format!("a student said hello version={version} device={device} name={name}"),
            );
            (device, name, public_key)
        }
        other => anyhow::bail!("expected a hello, got {other:?}"),
    };

    let key = device.to_hex();
    let at = now_ms();
    let key_hex = public_key_hex(&public_key);
    let known = store.device(&key)?;
    if let Some(record) = &known {
        if !record.public_key.is_empty() && record.public_key != key_hex {
            wire::write(
                &mut stream,
                &Message::Welcome {
                    accepted: false,
                    reason: "this device key changed; ask the teacher to approve it again".into(),
                }
                .to_frame()?,
            )?;
            audit_event(
                audit,
                "student",
                "key_changed",
                &format!("device={device} name={name}"),
            );
            log_line(
                data_dir,
                &format!("device key changed device={device} name={name}"),
            );
            return Ok(());
        }
    }
    let authorized = known.as_ref().is_some_and(|record| record.authorized);
    if !authorized {
        // A first run, or a device the teacher has not approved yet. It is
        // visible in the class list, but it receives no commands or pictures.
        store.upsert_device(&DeviceRecord {
            device_id: key.clone(),
            name: name.clone(),
            role: Role::Student.as_str().to_string(),
            authorized: false,
            public_key: key_hex.clone(),
            last_seen_ms: at,
        })?;
        {
            let mut state = lock(state);
            state.upsert_authorized(&key, &name, false, false, at);
        }
        wire::write(
            &mut stream,
            &Message::Welcome {
                accepted: false,
                reason: "teacher approval pending".into(),
            }
            .to_frame()?,
        )?;
        audit_event(
            audit,
            "student",
            "approval_pending",
            &format!("device={device} name={name}"),
        );
        log_line(
            data_dir,
            &format!("device is waiting for approval device={device} name={name}"),
        );
        return Ok(());
    }

    wire::write(
        &mut stream,
        &Message::Welcome {
            accepted: true,
            reason: String::new(),
        }
        .to_frame()?,
    )?;
    let session_id = store.open_session(&key, &name, at)?;
    log_line(
        data_dir,
        &format!("session opened device={device} id={session_id}"),
    );
    audit_event(
        audit,
        "student",
        "session_opened",
        &format!("device={device} id={session_id}"),
    );
    let _session = OpenSession {
        store,
        id: session_id,
        data_dir,
        device: key.clone(),
        audit: audit.cloned(),
    };
    store.upsert_device(&DeviceRecord {
        device_id: key.clone(),
        name: name.clone(),
        role: Role::Student.as_str().to_string(),
        authorized: true,
        public_key: key_hex,
        last_seen_ms: at,
    })?;
    {
        let mut state = lock(state);
        state.upsert(&key, &name, true, at);
    }
    log_line(
        data_dir,
        &format!("device reconnected device={device} name={name}"),
    );
    audit_event(
        audit,
        "teacher",
        "reconnected",
        &format!("device={device} name={name}"),
    );

    // One writer thread per session: health, pictures and the teacher's
    // commands all leave through the same queue, so two frames never
    // interleave on the wire.
    let mut writer = stream
        .try_clone()
        .context("the student connection could not be shared")?;
    let (tx, rx) = mpsc::sync_channel::<Outbound>(8);
    let tx = OutboundSender::new(tx);
    std::thread::spawn(move || {
        for outbound in rx {
            let result = match outbound {
                Outbound::Message(message) => match message.to_frame() {
                    Ok(frame) => wire::write(&mut writer, &frame).map_err(|_| ()),
                    Err(_) => Err(()),
                },
                Outbound::Screen(bytes) => wire::write_bytes(&mut writer, &bytes).map_err(|_| ()),
            };
            if result.is_err() {
                break;
            }
        }
    });
    senders
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(key.clone(), tx.clone());

    let outcome = read_session(
        &mut stream,
        store,
        state,
        &key,
        &name,
        &device,
        ReadContext { data_dir, audit },
    );
    senders
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&key);
    outcome
}

fn inventory_view(info: DeviceInfoRecord) -> DeviceInfoView {
    DeviceInfoView {
        hostname: info.hostname,
        os: info.os,
        ip: info.ip,
        user: info.user,
        room: info.room,
        battery_percent: info.battery_percent,
        wifi_ssid: info.wifi_ssid,
        wifi_signal: info.wifi_signal,
        usb_count: info.usb_count,
        updated_ms: info.updated_ms,
    }
}

fn lock(state: &Arc<Mutex<ClassroomState>>) -> MutexGuard<'_, ClassroomState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// The console writes its own log lines: the window and the command line both
/// use this runtime, and a log line must not depend on which one started it.
pub fn log_line(data_dir: &Path, text: &str) {
    let path = data_dir.join("console.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(file, "{} INFO {text}", now_ms());
    }
}

/// A public key is stored as lowercase hex; the device id is a hash of these
/// same 32 bytes, so a changed key is visible without decoding anything.
fn public_key_hex(key: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(64);
    for byte in key {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_line_goes_into_the_console_log() {
        let dir = std::env::temp_dir().join(format!("netsupp-console-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp folder");
        log_line(&dir, "device enrolled device=aa");
        let text = std::fs::read_to_string(dir.join("console.log")).expect("the log");
        assert!(text.contains("device enrolled device=aa"));
    }

    #[test]
    fn a_hello_is_bound_to_one_nonce_and_one_key() {
        let identity = Identity::from_seed(&[11u8; 32]);
        let nonce = [12u8; 32];
        let device = identity.device_id();
        let name = "کلاس ۱۰۲".to_string();
        let key = identity.public();
        let payload = hello_payload(&nonce, VERSION, &device, &name, &key);
        let signature = identity.sign(&payload);
        assert!(Identity::verify(&key, &payload, &signature).is_ok());
        assert_eq!(Identity::device_id_for(&key), device);

        let another = hello_payload(&[13u8; 32], VERSION, &device, &name, &key);
        assert!(Identity::verify(&key, &another, &signature).is_err());
        assert_eq!(public_key_hex(&key).len(), 64);
    }
}
