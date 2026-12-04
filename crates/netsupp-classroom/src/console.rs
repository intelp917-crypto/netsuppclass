//! The teacher's console: the class code, the discovery listener, one session
//! per student and the live state a window draws.
//!
//! The runtime is headless on purpose. `netsupp teacher` starts it and waits;
//! the window starts the same runtime and reads [`ClassroomState`]. Neither
//! owns a second copy of the logic.

use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use netsupp_core::Role;
use netsupp_core::config::Settings;
use netsupp_discovery::{Announce, DISCOVERY_PORT, Listener};
use netsupp_protocol::Message;
use netsupp_store::{DeviceRecord, Devices, SqliteStore};

use crate::identity;
use crate::state::{ClassroomState, Thumbnail};
use crate::wire;

/// The console binds loopback until the firewall rule of the local-network
/// milestone exists: listening on every address would open the Windows
/// firewall, and that decision belongs to its own milestone.
const CONTROL_AT: [u8; 4] = [127, 0, 0, 1];
const DISCOVERY_AT: [u8; 4] = [127, 0, 0, 1];

/// A student that stops sending for this long is offline.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(10);

pub struct ConsoleHandle {
    pub state: Arc<Mutex<ClassroomState>>,
    pub class_code: String,
    pub control_port: u16,
}

pub fn start(settings: &mut Settings) -> anyhow::Result<ConsoleHandle> {
    std::fs::create_dir_all(&settings.data_dir)
        .with_context(|| format!("could not create {}", settings.data_dir.display()))?;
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
            }
        }
    }

    log_line(&settings.data_dir, "the console started");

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
    let accept_code = class_code.clone();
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
            let class_code = accept_code.clone();
            let data_dir = accept_dir.clone();
            std::thread::spawn(move || {
                if let Err(err) = session(stream, &store, &state, &class_code, &data_dir) {
                    log_line(&data_dir, &format!("a session ended with an error: {err}"));
                }
            });
        }
    });

    Ok(ConsoleHandle {
        state,
        class_code,
        control_port: settings.control_port,
    })
}

fn session(
    mut stream: TcpStream,
    store: &SqliteStore,
    state: &Arc<Mutex<ClassroomState>>,
    class_code: &str,
    data_dir: &Path,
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
        return Ok(());
    }

    let at = now_ms();
    store.upsert_device(&DeviceRecord {
        device_id: device.to_hex(),
        name: name.clone(),
        role: Role::Student.as_str().to_string(),
        authorized: true,
        last_seen_ms: at,
    })?;
    {
        let mut state = lock(state);
        state.upsert(&device.to_hex(), &name, true, at);
    }
    if given_code.is_some() {
        log_line(
            data_dir,
            &format!("device enrolled device={device} name={name}"),
        );
    } else {
        log_line(
            data_dir,
            &format!("device reconnected device={device} name={name}"),
        );
    }

    let mut last_log = Instant::now();
    let mut first_frame = true;
    loop {
        let frame = match wire::read_with(&mut stream, HEALTH_TIMEOUT) {
            Ok(frame) => frame,
            Err(_) => {
                {
                    let mut state = lock(state);
                    state.set_online(&device.to_hex(), false);
                }
                let _ = store.touch(&device.to_hex(), now_ms());
                log_line(
                    data_dir,
                    &format!("device offline device={device} name={name}"),
                );
                return Ok(());
            }
        };
        match Message::from_frame(&frame)? {
            Message::Health { uptime_secs, user } => {
                let at = now_ms();
                store.touch(&device.to_hex(), at)?;
                {
                    let mut state = lock(state);
                    state.touch(&device.to_hex(), at);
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
                    state.set_thumbnail(&device.to_hex(), Thumbnail { width, height, rgb });
                }
                if first_frame {
                    log_line(
                        data_dir,
                        &format!("thumbnail device={device} {width}x{height}"),
                    );
                    first_frame = false;
                }
            }
            _ => {}
        }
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
