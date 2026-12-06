//! The student's agent, without a tray icon: it announces itself, joins the
//! teacher, reports health, answers commands, receives files and reconnects on
//! every start without asking anyone.
//!
//! One writer queue per session carries health, pictures and answers, so two
//! frames never interleave on the wire while the read loop is free to take
//! commands and file chunks.

use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use netsupp_audit::AuditFile;
use netsupp_classroom::wire;
use netsupp_core::Role;
use netsupp_core::config::Settings;
use netsupp_discovery::{Announce, Announcer, DISCOVERY_PORT};
use netsupp_protocol::message::hello_payload;
use netsupp_protocol::{Message, VERSION};
use tracing::{info, warn};

use crate::incoming::Incoming;

/// How often the agent says it is alive while the session lasts.
pub const HEALTH_EVERY: Duration = Duration::from_secs(2);

/// The teacher's live wall is one picture per second; 800 × 450 at quality 72
/// is sharp enough that a window title is readable in the card, while one
/// JPEG still fits comfortably in a single frame body. The full-resolution
/// H.264 stream is separate and only goes to the student's viewer.
pub const SHOT_EVERY: Duration = Duration::from_secs(1);
pub const SHOT_WIDTH: u32 = 800;
pub const SHOT_HEIGHT: u32 = 450;
pub const SHOT_QUALITY: u8 = 72;

pub fn run(settings: &mut Settings) -> anyhow::Result<()> {
    crate::logging::init(&settings.data_dir, "agent.log")?;
    crate::pid::write(&settings.data_dir)?;
    crate::requests::set_data_dir(settings.data_dir.clone());
    let identity = netsupp_classroom::identity::load_or_create(&settings.data_dir)?;
    let mut audit = match AuditFile::open(settings.data_dir.join("audit.jsonl")) {
        Ok(audit) => Some(audit),
        Err(err) => {
            warn!(%err, "the audit trail could not be opened");
            None
        }
    };
    info!(device = %identity.device_id(), "the agent started");
    audit_event(&mut audit, "student", "started", "the agent started");
    // The tray icon is the student's one way in while the agent runs. A
    // script stops the agent with a kill, so `NETSUPP_NO_TRAY=1` keeps the
    // icon out of a test run instead of leaving a dead icon behind.
    if std::env::var_os(netsupp_win::tray::NO_TRAY_ENV).is_none() {
        match netsupp_win::tray::start(Box::new(|| {
            if let Err(err) = crate::requests::ask("کمک می‌خواهم") {
                warn!(%err, "the help request from the tray was not queued");
            }
        })) {
            Ok(_tray) => info!("the tray icon is in the notification area"),
            Err(err) => warn!(%err, "the tray icon could not be started"),
        }
    }

    // The watchdog is this loop: a student whose teacher is away keeps
    // trying, and says so once every ten attempts so the log stays readable.
    // A help request waits on disk in the meantime, never in memory only.
    let mut away = 0u32;
    loop {
        match join(settings, &identity, &mut audit) {
            Ok(()) => {
                away = 0;
                info!("the session ended");
                netsupp_win::tray::set_status(false, "معلم در دسترس نیست");
            }
            Err(err) => {
                away += 1;
                if away % 10 == 0 {
                    warn!(attempts = away, %err, "the teacher is still away; the help waits");
                } else {
                    warn!(%err, "the teacher could not be reached");
                }
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn join(
    settings: &mut Settings,
    identity: &netsupp_crypto::Identity,
    audit: &mut Option<AuditFile>,
) -> anyhow::Result<()> {
    let announcer =
        Announcer::bind(DISCOVERY_PORT).context("an announcement port could not be bound")?;
    let me = Announce::signed(
        identity,
        settings.control_port,
        Some(Role::Student),
        settings.display_name.clone(),
    );
    let teacher = loop {
        announcer.send(&me)?;
        if let Ok(Some((announce, from))) = announcer.recv(Duration::from_secs(1)) {
            if announce.role == Some(Role::Teacher) {
                if !announce.verify() {
                    warn!("ignored a teacher announcement with a bad signature");
                    continue;
                }
                let key = public_key_hex(&announce.public_key);
                match settings.teacher_public_key.as_deref() {
                    Some(pinned) if pinned != key => {
                        warn!(
                            "a different teacher key was ignored; clear the pinned key to enroll again"
                        );
                        continue;
                    }
                    None => {
                        settings.teacher_public_key = Some(key);
                        if let Err(err) = settings.save() {
                            warn!(%err, "the teacher key could not be pinned");
                        } else {
                            info!("the teacher key was pinned on first contact");
                        }
                    }
                    Some(_) => {}
                }
                break SocketAddr::new(from.ip(), announce.control_port);
            }
        }
    };
    info!(teacher = %teacher, "the teacher was found");

    let mut stream = TcpStream::connect(teacher)
        .with_context(|| format!("the teacher at {teacher} could not be reached"))?;
    let _ = stream.set_nodelay(true);
    let nonce = match Message::from_frame(&wire::read(&mut stream)?)? {
        Message::Challenge { nonce } => nonce,
        other => anyhow::bail!("expected a challenge, got {other:?}"),
    };
    let public_key = identity.public();
    let signature = identity.sign(&hello_payload(
        &nonce,
        VERSION,
        &identity.device_id(),
        &settings.display_name,
        &public_key,
    ));
    let hello = Message::Hello {
        version: VERSION,
        device: identity.device_id(),
        name: settings.display_name.clone(),
        public_key,
        signature,
    };
    wire::write(&mut stream, &hello.to_frame()?)?;
    match Message::from_frame(&wire::read(&mut stream)?)? {
        Message::Welcome { accepted: true, .. } => {}
        Message::Welcome {
            accepted: false,
            reason,
        } => {
            info!(%reason, "the teacher refused this computer");
            audit_event(audit, "student", "refused", &format!("reason={reason}"));
            println!("refused: {reason}");
            std::thread::sleep(Duration::from_secs(2));
            anyhow::bail!(reason);
        }
        other => anyhow::bail!("expected a welcome, got {other:?}"),
    }

    if !settings.enrolled {
        settings.enrolled = true;
        settings
            .save()
            .context("the enrollment could not be saved")?;
        info!("the enrollment was saved; the next start needs no code");
    }
    println!("joined the class");
    info!(device = %identity.device_id(), "joined the class");
    audit_event(
        audit,
        "student",
        "joined",
        &format!("device={}", identity.device_id()),
    );
    netsupp_win::tray::set_status(true, &settings.display_name);

    session(stream, settings, Instant::now(), audit)
}

fn session(
    stream: TcpStream,
    settings: &Settings,
    started: Instant,
    audit: &mut Option<AuditFile>,
) -> anyhow::Result<()> {
    let mut reader = stream
        .try_clone()
        .context("the teacher connection could not be shared")?;
    let mut writer = stream
        .try_clone()
        .context("the teacher connection could not be shared")?;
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

    // The tray and the queue go through one channel: the session keeps it
    // while the connection lasts, and everything that waited leaves now.
    match crate::requests::install(tx.clone()) {
        Ok(0) => {}
        Ok(sent) => {
            info!(sent, "the waiting help requests were sent");
            audit_event(audit, "student", "help_sent", &format!("sent={sent}"));
        }
        Err(err) => warn!(%err, "the waiting help requests were not sent"),
    }

    let reporter = tx.clone();
    let reporter_name = settings.display_name.clone();
    let reporter_inventory = settings.clone();
    std::thread::spawn(move || {
        let mut next_health = Instant::now();
        let mut next_shot = Instant::now();
        let mut next_inventory = Instant::now();
        let mut warned = false;
        loop {
            let now = Instant::now();
            if now >= next_inventory {
                let inventory = netsupp_inventory::collect(
                    &reporter_inventory.display_name,
                    &reporter_inventory.room,
                );
                let message = Message::Inventory {
                    hostname: inventory.hostname,
                    os: inventory.os,
                    ip: inventory.ip,
                    user: inventory.user,
                    room: inventory.room,
                    battery_percent: inventory.battery_percent,
                    wifi_ssid: inventory.wifi_ssid,
                    wifi_signal: inventory.wifi_signal,
                    usb_count: inventory.usb_count,
                };
                if reporter.send(message).is_err() {
                    break;
                }
                next_inventory = now + Duration::from_secs(30);
            }
            if now >= next_health {
                let health = Message::Health {
                    uptime_secs: started.elapsed().as_secs(),
                    user: reporter_name.clone(),
                };
                if reporter.send(health).is_err() {
                    break;
                }
                next_health = now + HEALTH_EVERY;
            }
            if now >= next_shot {
                match netsupp_win::screen::grab_fit(SHOT_WIDTH, SHOT_HEIGHT) {
                    Ok(frame) => {
                        let jpeg = match netsupp_win::jpeg::encode(
                            frame.width as usize,
                            frame.height as usize,
                            &frame.rgb,
                            SHOT_QUALITY,
                        ) {
                            Ok(jpeg) => jpeg,
                            Err(err) => {
                                if !warned {
                                    warn!(%err, "the thumbnail cannot be encoded");
                                    warned = true;
                                }
                                next_shot = now + SHOT_EVERY;
                                continue;
                            }
                        };
                        let thumbnail = Message::Thumbnail {
                            width: frame.width as u16,
                            height: frame.height as u16,
                            data: jpeg,
                        };
                        if reporter.send(thumbnail).is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        if !warned {
                            warn!(%err, "the screen cannot be captured");
                            warned = true;
                        }
                    }
                }
                next_shot = now + SHOT_EVERY;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });

    let outcome = (|| -> anyhow::Result<()> {
        let received = settings.data_dir.join("received");
        let mut incoming: Option<Incoming> = None;
        loop {
            // A quiet console is not a closed one: the teacher may be reading
            // rather than clicking, so a read that times out keeps the session
            // instead of dropping it and re-enrolling every half minute.
            let frame = match wire::read_idle(&mut reader, wire::READ_TIMEOUT)? {
                Some(frame) => frame,
                None => continue,
            };
            match Message::from_frame(&frame)? {
                Message::Command { id, kind, text } => {
                    // A PDF share is not a screen command: it keeps the reader
                    // on this computer in step with the teacher's page.
                    let (ok, detail) = if kind == "pdf" {
                        crate::reader::apply(&text, &received)
                    } else {
                        run_command(&kind, &text, started, settings)
                    };
                    audit_event(
                        audit,
                        "student",
                        "command",
                        &format!("id={id} kind={kind} ok={ok}"),
                    );
                    let _ = tx.send(Message::CommandResult { id, ok, detail });
                }
                Message::FileOffer {
                    id,
                    name,
                    size,
                    sha256,
                } => match Incoming::begin(id, &name, size, &sha256, &received) {
                    Ok(file) => {
                        info!(name = %name, size, "receiving a file");
                        incoming = Some(file);
                    }
                    Err(reason) => {
                        audit_event(
                            audit,
                            "student",
                            "file_refused",
                            &format!("id={id} {reason}"),
                        );
                        let _ = tx.send(Message::FileResult {
                            id,
                            ok: false,
                            detail: reason,
                        });
                    }
                },
                Message::FileChunk { id, offset, data } => {
                    let Some(file) = incoming.as_mut() else {
                        continue;
                    };
                    if file.id() != id {
                        continue;
                    }
                    if let Err(reason) = file.write_chunk(offset, &data) {
                        incoming = None;
                        let _ = tx.send(Message::FileResult {
                            id,
                            ok: false,
                            detail: reason,
                        });
                    }
                }
                Message::FileDone { id } => {
                    let Some(file) = incoming.take() else {
                        continue;
                    };
                    if file.id() != id {
                        continue;
                    }
                    match file.finish() {
                        Ok(name) => {
                            info!(name = %name, "file received");
                            audit_event(
                                audit,
                                "student",
                                "file_received",
                                &format!("id={id} name={name}"),
                            );
                            let _ = tx.send(Message::FileResult {
                                id,
                                ok: true,
                                detail: format!("saved to received/{name}"),
                            });
                        }
                        Err(reason) => {
                            warn!(%reason, "a file was refused");
                            audit_event(
                                audit,
                                "student",
                                "file_refused",
                                &format!("id={id} {reason}"),
                            );
                            let _ = tx.send(Message::FileResult {
                                id,
                                ok: false,
                                detail: reason,
                            });
                        }
                    }
                }
                Message::Lesson { id, title, text } => {
                    let lessons = settings.data_dir.join("lessons");
                    match save_lesson(&lessons, id, &title, &text) {
                        Ok(path) => {
                            info!(id, %title, %path, "lesson saved");
                            audit_event(
                                audit,
                                "student",
                                "lesson_saved",
                                &format!("id={id} title={title} path={path}"),
                            );
                            if std::env::var_os(netsupp_win::overlay::NO_OVERLAY_ENV).is_none() {
                                if let Err(err) = netsupp_win::overlay::show_message(&format!(
                                    "درس تازه: {title}\n\n{text}"
                                )) {
                                    warn!(%err, "the lesson window could not be shown");
                                }
                            }
                            let _ = tx.send(Message::LessonResult {
                                id,
                                ok: true,
                                detail: path,
                            });
                        }
                        Err(reason) => {
                            warn!(id, %reason, "a lesson was refused");
                            audit_event(
                                audit,
                                "student",
                                "lesson_refused",
                                &format!("id={id} {reason}"),
                            );
                            let _ = tx.send(Message::LessonResult {
                                id,
                                ok: false,
                                detail: reason,
                            });
                        }
                    }
                }
                Message::Assignment {
                    id,
                    title,
                    text,
                    due_ms,
                } => {
                    let dir = settings.data_dir.join("assignments");
                    match save_assignment(&dir, id, &title, &text, due_ms) {
                        Ok(path) => {
                            let late = now_ms() > due_ms as i64;
                            info!(id, %title, %path, late, "assignment saved");
                            audit_event(
                                audit,
                                "student",
                                "assignment_saved",
                                &format!("id={id} title={title} path={path} late={late}"),
                            );
                            if std::env::var_os(netsupp_win::overlay::NO_OVERLAY_ENV).is_none() {
                                if let Err(err) = netsupp_win::overlay::show_message(&format!(
                                    "تکلیف تازه: {title}\n\n{text}"
                                )) {
                                    warn!(%err, "the assignment window could not be shown");
                                }
                            }
                            let detail = if late { format!("{path} (late)") } else { path };
                            let _ = tx.send(Message::AssignmentResult {
                                id,
                                ok: !late,
                                detail,
                            });
                        }
                        Err(reason) => {
                            warn!(id, %reason, "an assignment was refused");
                            audit_event(
                                audit,
                                "student",
                                "assignment_refused",
                                &format!("id={id} {reason}"),
                            );
                            let _ = tx.send(Message::AssignmentResult {
                                id,
                                ok: false,
                                detail: reason,
                            });
                        }
                    }
                }
                Message::Screen {
                    width,
                    height,
                    seq: _,
                    keyframe: _,
                    data,
                } => {
                    // The teacher's screen: one H.264 picture, decoded into
                    // the window of its own. An empty frame ends the share.
                    if width == 0 || height == 0 {
                        netsupp_win::watch::hide();
                        if SCREEN_LIVE.swap(false, std::sync::atomic::Ordering::AcqRel) {
                            audit_event(audit, "student", "screen_stopped", "");
                        }
                        if let Ok(mut held) = SCREEN_DECODER.lock() {
                            *held = None;
                        }
                    } else {
                        let decoded = {
                            let mut held = SCREEN_DECODER
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            if held.as_ref().map(|(w, h, _)| (*w, *h)) != Some((width, height)) {
                                *held = Some((
                                    width,
                                    height,
                                    netsupp_win::screen_codec::VideoDecoder::new(),
                                ));
                            }
                            held.as_mut()
                                .and_then(|(_, _, decoder)| decoder.decode(&data))
                        };
                        match decoded {
                            Some((decoded_width, decoded_height, rgb)) => {
                                match netsupp_win::watch::show(
                                    decoded_width as u16,
                                    decoded_height as u16,
                                    &rgb,
                                ) {
                                    Ok(()) => {
                                        if !SCREEN_LIVE
                                            .swap(true, std::sync::atomic::Ordering::AcqRel)
                                        {
                                            audit_event(
                                                audit,
                                                "student",
                                                "screen",
                                                &format!(
                                                    "width={decoded_width} height={decoded_height} h264=1"
                                                ),
                                            );
                                        }
                                    }
                                    Err(err) => {
                                        warn!(%err, "the teacher's screen could not be shown");
                                        audit_event(
                                            audit,
                                            "student",
                                            "screen_refused",
                                            &format!("{err}"),
                                        );
                                    }
                                }
                            }
                            None => {
                                // A picture before the first keyframe cannot be
                                // decoded; the next IDR (inside one second)
                                // recovers and is not worth a line each time.
                                if !SCREEN_WARNED.swap(true, std::sync::atomic::Ordering::AcqRel) {
                                    warn!("the first screen picture waited for a keyframe");
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    })();
    crate::requests::clear();
    outcome
}

/// What a teacher's command does to the screen, without touching it yet:
/// the tests can name each one without a window opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Overlay {
    Lock,
    Message,
    Unlock,
}

/// A lesson's title becomes a file name: separators and characters Windows
/// refuses are dropped, and the id in front keeps the name unique and never
/// one of Windows' reserved device names.
/// The student's decoder and window state, kept across pictures.
static SCREEN_DECODER: std::sync::Mutex<
    Option<(u16, u16, netsupp_win::screen_codec::VideoDecoder)>,
> = std::sync::Mutex::new(None);
static SCREEN_LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SCREEN_WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn lesson_file_name(id: u64, title: &str) -> String {
    let cleaned: String = title
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let cleaned = cleaned.trim().trim_matches('.');
    let cleaned: String = cleaned.chars().take(40).collect();
    let cleaned = if cleaned.is_empty() {
        "lesson"
    } else {
        &cleaned
    };
    format!("{id}-{cleaned}.txt")
}

/// Write the lesson under `lessons/`, with its title and text, and say where.
/// Write the assignment with its deadline, so a student reading the file
/// later still knows when it was due.
fn save_assignment(
    dir: &Path,
    id: u64,
    title: &str,
    text: &str,
    due_ms: u64,
) -> Result<String, String> {
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("the assignments folder could not be made: {err}"))?;
    let name = lesson_file_name(id, title);
    let body = format!("{title}\n\ndue_ms={due_ms}\n\n{text}\n");
    std::fs::write(dir.join(&name), body)
        .map_err(|err| format!("the assignment could not be written: {err}"))?;
    Ok(format!("assignments/{name}"))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn save_lesson(dir: &Path, id: u64, title: &str, text: &str) -> Result<String, String> {
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("the lessons folder could not be made: {err}"))?;
    let name = lesson_file_name(id, title);
    let body = format!("{title}\n\n{text}\n");
    std::fs::write(dir.join(&name), body)
        .map_err(|err| format!("the lesson could not be written: {err}"))?;
    Ok(format!("lessons/{name}"))
}

fn overlay_action(kind: &str) -> Option<Overlay> {
    match kind {
        "lock" => Some(Overlay::Lock),
        "message" => Some(Overlay::Message),
        "unlock" => Some(Overlay::Unlock),
        _ => None,
    }
}

const LOCK_BODY: &str = "کلاس توسط معلم قفل شد.";
const MESSAGE_BODY: &str = "معلم برای کلاس پیامی نوشته است.";

fn audit_event(audit: &mut Option<AuditFile>, actor: &str, action: &str, detail: &str) {
    let Some(audit) = audit else {
        return;
    };
    if let Err(err) = audit.append(actor, action, detail) {
        warn!(%err, "the audit entry was not written");
    }
}

fn run_command(kind: &str, text: &str, started: Instant, settings: &Settings) -> (bool, String) {
    if kind == "info" {
        let user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "unknown".to_string());
        return (
            true,
            format!(
                "name={} uptime_secs={} user={}",
                settings.display_name,
                started.elapsed().as_secs(),
                user
            ),
        );
    }
    let default_body = |fallback: &str| {
        if text.is_empty() {
            fallback.to_string()
        } else {
            text.to_string()
        }
    };
    let result = match overlay_action(kind) {
        Some(Overlay::Lock) => netsupp_win::overlay::show_lock(&default_body(LOCK_BODY)),
        Some(Overlay::Message) => netsupp_win::overlay::show_message(&default_body(MESSAGE_BODY)),
        Some(Overlay::Unlock) => {
            netsupp_win::overlay::hide();
            Ok(())
        }
        None => return (false, format!("unknown command {kind}")),
    };
    match result {
        Ok(()) => (true, format!("the screen shows {kind}")),
        Err(err) => (false, format!("{kind} could not be shown: {err}")),
    }
}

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

    fn settings() -> Settings {
        Settings::at(std::env::temp_dir().join("netsupp-agent-tests"))
    }

    #[test]
    fn an_info_command_answers_with_this_computer() {
        let settings = settings();
        let (ok, detail) = run_command("info", "", Instant::now(), &settings);
        assert!(ok);
        assert!(detail.contains("uptime_secs="));
        assert!(detail.contains(&settings.display_name));
    }

    #[test]
    fn an_unknown_command_is_refused() {
        let (ok, detail) = run_command("format", "", Instant::now(), &settings());
        assert!(!ok);
        assert!(detail.contains("format"));
    }

    #[test]
    fn a_lesson_is_saved_under_its_title() {
        let dir = std::env::temp_dir().join(format!("netsupp-lesson-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = save_lesson(&dir, 7, "تمرین ۳", "دو جمله از درس.").expect("a lesson");
        assert_eq!(path, "lessons/7-تمرین ۳.txt");
        let saved = std::fs::read_to_string(dir.join("7-تمرین ۳.txt")).expect("the file");
        assert!(saved.starts_with("تمرین ۳\n\n"));
        assert!(saved.contains("دو جمله از درس."));
    }

    #[test]
    fn an_assignment_is_saved_with_its_deadline() {
        let dir = std::env::temp_dir().join(format!("netsupp-assignment-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = save_assignment(&dir, 4, "تکلیف ۴", "تا پایان هفته", 1_796_000_000_000)
            .expect("an assignment");
        let saved = std::fs::read_to_string(dir.join("4-تکلیف ۴.txt")).expect("the file");
        assert!(saved.contains("due_ms=1796000000000"));
        assert!(saved.contains("تا پایان هفته"));
        assert_eq!(path, "assignments/4-تکلیف ۴.txt");
    }

    #[test]
    fn a_lesson_title_cannot_leave_its_folder() {
        let name = lesson_file_name(1, "../خارج/..");
        assert!(!name.contains('/'));
        assert!(!name.contains('\\'));
        assert!(!name.contains(".."));
        assert!(name.ends_with(".txt"));
    }

    #[test]
    fn the_screen_commands_are_named() {
        assert_eq!(overlay_action("lock"), Some(Overlay::Lock));
        assert_eq!(overlay_action("message"), Some(Overlay::Message));
        assert_eq!(overlay_action("unlock"), Some(Overlay::Unlock));
        assert_eq!(overlay_action("info"), None);
        assert_eq!(overlay_action("format"), None);
    }
}
