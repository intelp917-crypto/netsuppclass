//! The teacher's console: the class code, the discovery listener, one session
//! per student and the live state a window draws.
//!
//! The runtime is headless on purpose. `netsupp teacher` starts it and waits;
//! the window starts the same runtime and reads [`ClassroomState`]. Neither
//! owns a second copy of the logic.

use std::collections::HashMap;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use netsupp_audit::AuditFile;
use netsupp_core::Role;
use netsupp_core::config::Settings;
use netsupp_discovery::{Announce, DISCOVERY_PORT, Listener};
use netsupp_protocol::Message;
use netsupp_store::{Attendance, DeviceDetails, DeviceInfoRecord, DeviceRecord, Devices, SqliteStore};

use crate::identity;
use crate::state::{ClassroomState, CommandView, DeviceInfoView, HelpView, Thumbnail};
use crate::wire;

/// The console binds loopback until the firewall rule of the local-network
/// milestone exists: listening on every address would open the Windows
/// firewall, and that decision belongs to its own milestone.
const CONTROL_AT: [u8; 4] = [127, 0, 0, 1];
const DISCOVERY_AT: [u8; 4] = [127, 0, 0, 1];

/// A student that stops sending for this long is offline.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(10);

static NEXT_COMMAND: AtomicU64 = AtomicU64::new(1);

pub struct ConsoleHandle {
    pub state: Arc<Mutex<ClassroomState>>,
    /// The same database the console writes; the window reads attendance
    /// from it instead of keeping a second copy of the sessions.
    pub store: Arc<SqliteStore>,
    pub class_code: String,
    pub control_port: u16,
    senders: Arc<Mutex<HashMap<String, mpsc::Sender<Message>>>>,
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
    let _ = audit.append(actor, action, detail);
}

impl ConsoleHandle {
    /// Where this console keeps its logs and the files a student received.
    pub fn data_dir(&self) -> &std::path::Path {
        &self.data_dir
    }

    /// The one queue table. The teacher's screen share writes to the whole
    /// class through it; a student that connects afterwards is in this table
    /// before the next frame, so a late device is never left out.
    pub fn senders(&self) -> Arc<Mutex<HashMap<String, mpsc::Sender<Message>>>> {
        Arc::clone(&self.senders)
    }

    /// Send one message to every connected student.
    pub fn send_all(&self, message: Message) -> usize {
        let Ok(senders) = self.senders.lock() else {
            return 0;
        };
        let mut sent = 0;
        for sender in senders.values() {
            if sender.send(message.clone()).is_ok() {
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
        sender
            .send(Message::Command {
                id,
                kind: kind.to_string(),
                text: text.to_string(),
            })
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
}

mod deliver;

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

    let class_code = match settings.class_code.clone() {
        Some(code) => code,
        None => {
            let code = new_code()?;
            settings.class_code = Some(code.clone());
            settings
                .save()
                .context("the class code could not be saved")?;
            code
        }
    };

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

    let reply = Announce {
        device: identity.device_id(),
        control_port: settings.control_port,
        role: Some(Role::Teacher),
        display_name: settings.display_name.clone(),
    };
    let discovery = Listener::bind_at(SocketAddr::from((DISCOVERY_AT, DISCOVERY_PORT)))
        .context("the discovery port could not be bound")?;
    let discovery_dir = settings.data_dir.clone();
    std::thread::spawn(move || {
        loop {
            match discovery.recv(Duration::from_secs(1)) {
                Ok(Some((announce, from))) => {
                    if announce.role == Some(Role::Teacher) {
                        continue;
                    }
                    log_line(
                        &discovery_dir,
                        &format!(
                            "heard a student device={} name={}",
                            announce.device, announce.display_name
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

    let at = SocketAddr::from((CONTROL_AT, settings.control_port));
    let listener =
        TcpListener::bind(at).with_context(|| format!("control port {at} could not be bound"))?;
    log_line(&settings.data_dir, "the console listens for students");

    let accept_dir = settings.data_dir.clone();
    let accept_store = Arc::clone(&store);
    let accept_state = Arc::clone(&state);
    let accept_audit = audit.clone();
    let accept_code = class_code.clone();
    let senders: Arc<Mutex<HashMap<String, mpsc::Sender<Message>>>> =
        Arc::new(Mutex::new(HashMap::new()));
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
            let code = accept_code.clone();
            let dir = accept_dir.clone();
            let senders = Arc::clone(&accept_senders);
            let audit = accept_audit.clone();
            std::thread::spawn(move || {
                if let Err(err) = session(
                    stream,
                    &store,
                    &state,
                    &code,
                    &dir,
                    &senders,
                    audit.as_ref(),
                ) {
                    log_line(&dir, &format!("a session ended with an error: {err}"));
                }
            });
        }
    });

    Ok(ConsoleHandle {
        state,
        store: Arc::clone(&store),
        class_code,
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
    class_code: &str,
    data_dir: &Path,
    senders: &Arc<Mutex<HashMap<String, mpsc::Sender<Message>>>>,
    audit: Option<&Audit>,
) -> anyhow::Result<()> {
    let (device, name, given_code) = match Message::from_frame(&wire::read(&mut stream)?)? {
        Message::Hello {
            version,
            device,
            name,
            code,
        } => {
            log_line(
                data_dir,
                &format!("a student said hello version={version} device={device} name={name}"),
            );
            (device, name, code)
        }
        other => anyhow::bail!("expected a hello, got {other:?}"),
    };

    let known = store.device(&device.to_hex())?;
    let accepted = match &given_code {
        Some(given) => given.eq_ignore_ascii_case(class_code),
        None => known.as_ref().is_some_and(|record| record.authorized),
    };
    let reason = if accepted {
        String::new()
    } else if given_code.is_some() {
        "the class code does not match".to_string()
    } else {
        "this computer is not enrolled".to_string()
    };
    wire::write(
        &mut stream,
        &Message::Welcome { accepted, reason }.to_frame()?,
    )?;
    if !accepted {
        log_line(data_dir, &format!("a student was refused device={device}"));
        audit_event(audit, "teacher", "refused", &format!("device={device}"));
        return Ok(());
    }

    let key = device.to_hex();
    let at = now_ms();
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
        last_seen_ms: at,
    })?;
    {
        let mut state = lock(state);
        state.upsert(&key, &name, true, at);
    }
    if given_code.is_some() {
        log_line(
            data_dir,
            &format!("device enrolled device={device} name={name}"),
        );
        audit_event(
            audit,
            "teacher",
            "enrolled",
            &format!("device={device} name={name}"),
        );
    } else {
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
    }

    // One writer thread per session: health, pictures and the teacher's
    // commands all leave through the same queue, so two frames never
    // interleave on the wire.
    let mut writer = stream
        .try_clone()
        .context("the student connection could not be shared")?;
    let (tx, rx) = mpsc::channel::<Message>();
    std::thread::spawn(move || {
        for message in rx {
            let Ok(frame) = message.to_frame() else {
                break;
            };
            if wire::write(&mut writer, &frame).is_err() {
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
        data_dir,
        audit,
    );
    senders
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&key);
    outcome
}

fn read_session(
    stream: &mut TcpStream,
    store: &SqliteStore,
    state: &Arc<Mutex<ClassroomState>>,
    key: &str,
    name: &str,
    device: &netsupp_core::DeviceId,
    data_dir: &Path,
    audit: Option<&Audit>,
) -> anyhow::Result<()> {
    let mut last_log = Instant::now();
    let mut first_frame = true;
    loop {
        let frame = match wire::read_with(stream, HEALTH_TIMEOUT) {
            Ok(frame) => frame,
            Err(_) => {
                {
                    let mut state = lock(state);
                    state.set_online(key, false);
                }
                let _ = store.touch(key, now_ms());
                log_line(
                    data_dir,
                    &format!("device offline device={device} name={name}"),
                );
                audit_event(
                    audit,
                    "teacher",
                    "offline",
                    &format!("device={device} name={name}"),
                );
                return Ok(());
            }
        };
        match Message::from_frame(&frame)? {
            Message::Health { uptime_secs, user } => {
                let at = now_ms();
                store.touch(key, at)?;
                {
                    let mut state = lock(state);
                    state.touch(key, at);
                }
                if last_log.elapsed() >= Duration::from_secs(5) {
                    log_line(
                        data_dir,
                        &format!("health device={device} uptime_secs={uptime_secs} user={user}"),
                    );
                    last_log = Instant::now();
                }
            }
            Message::Thumbnail { width, height, rgb } => {
                if rgb.len() != usize::from(width) * usize::from(height) * 3 {
                    log_line(
                        data_dir,
                        &format!("a thumbnail with the wrong size was ignored device={device}"),
                    );
                    continue;
                }
                {
                    let mut state = lock(state);
                    state.set_thumbnail(key, Thumbnail { width, height, rgb });
                }
                if first_frame {
                    log_line(
                        data_dir,
                        &format!("thumbnail device={device} {width}x{height}"),
                    );
                    first_frame = false;
                }
            }
            Message::CommandResult { id, ok, detail } => {
                {
                    let mut state = lock(state);
                    state.set_command(
                        key,
                        CommandView {
                            ok,
                            detail: detail.clone(),
                            at_ms: now_ms(),
                        },
                    );
                }
                log_line(
                    data_dir,
                    &format!("command result device={device} id={id} ok={ok} {detail}"),
                );
                audit_event(
                    audit,
                    "student",
                    "command_result",
                    &format!("device={device} id={id} ok={ok} {detail}"),
                );
            }
            Message::FileResult { id, ok, detail } => {
                {
                    let mut state = lock(state);
                    state.finish_transfer(key, ok, detail.clone());
                }
                if ok {
                    log_line(
                        data_dir,
                        &format!("file delivered device={device} id={id} {detail}"),
                    );
                    audit_event(
                        audit,
                        "student",
                        "file_delivered",
                        &format!("device={device} id={id} {detail}"),
                    );
                } else {
                    log_line(
                        data_dir,
                        &format!("file failed device={device} id={id} {detail}"),
                    );
                    audit_event(
                        audit,
                        "student",
                        "file_failed",
                        &format!("device={device} id={id} {detail}"),
                    );
                }
            }
            Message::AssignmentResult { id, ok, detail } => {
                lock(state).finish_assignment(key, ok, detail.clone(), now_ms());
                log_line(
                    data_dir,
                    &format!("assignment result device={device} id={id} ok={ok} {detail}"),
                );
                audit_event(
                    audit,
                    "student",
                    if ok {
                        "assignment_saved"
                    } else {
                        "assignment_late"
                    },
                    &format!("device={device} id={id} {detail}"),
                );
            }
            Message::LessonResult { id, ok, detail } => {
                lock(state).finish_lesson(key, ok, detail.clone(), now_ms());
                log_line(
                    data_dir,
                    &format!("lesson result device={device} id={id} ok={ok} {detail}"),
                );
                audit_event(
                    audit,
                    "student",
                    if ok { "lesson_saved" } else { "lesson_refused" },
                    &format!("device={device} id={id} {detail}"),
                );
            }
            Message::Inventory {
                hostname,
                os,
                ip,
                user,
                room,
                battery_percent,
                wifi_ssid,
                wifi_signal,
                usb_count,
            } => {
                let at = now_ms();
                let record = DeviceInfoRecord {
                    device_id: key.to_string(),
                    hostname: hostname.clone(),
                    os: os.clone(),
                    ip: ip.clone(),
                    user: user.clone(),
                    room: room.clone(),
                    battery_percent,
                    wifi_ssid: wifi_ssid.clone(),
                    wifi_signal,
                    usb_count,
                    updated_ms: at,
                };
                store.upsert_info(&record)?;
                lock(state).set_info(
                    key,
                    DeviceInfoView {
                        hostname,
                        os,
                        ip,
                        user,
                        room,
                        battery_percent,
                        wifi_ssid,
                        wifi_signal,
                        usb_count,
                        updated_ms: at,
                    },
                );
                log_line(
                    data_dir,
                    &format!(
                        "inventory device={device} ip={} room={} battery={:?} usb={:?}",
                        record.ip, record.room, record.battery_percent, record.usb_count
                    ),
                );
            }
            Message::AskHelp { text } => {
                {
                    let mut state = lock(state);
                    state.set_help(
                        key,
                        HelpView {
                            text: text.clone(),
                            at_ms: now_ms(),
                        },
                    );
                }
                log_line(
                    data_dir,
                    &format!("help request device={device} text={text}"),
                );
                audit_event(
                    audit,
                    "student",
                    "help",
                    &format!("device={device} text={text}"),
                );
            }
            _ => {}
        }
    }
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

fn new_code() -> anyhow::Result<String> {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let mut raw = [0u8; 6];
    getrandom::getrandom(&mut raw)
        .map_err(|err| anyhow::anyhow!("the system random generator failed: {err}"))?;
    Ok(raw
        .iter()
        .map(|byte| ALPHABET[*byte as usize % ALPHABET.len()] as char)
        .collect())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_six_letters_from_the_alphabet() {
        let code = new_code().expect("the system random generator");
        assert_eq!(code.len(), 6);
        assert!(
            code.bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        );
        assert!(!code.contains('I'));
        assert!(!code.contains('O'));
    }

    #[test]
    fn the_log_line_goes_into_the_console_log() {
        let dir = std::env::temp_dir().join(format!("netsupp-console-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp folder");
        log_line(&dir, "device enrolled device=aa");
        let text = std::fs::read_to_string(dir.join("console.log")).expect("the log");
        assert!(text.contains("device enrolled device=aa"));
    }
}
