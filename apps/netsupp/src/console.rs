//! The teacher's console, without a window: the class code, the discovery
//! listener and one session per student.
//!
//! The console remembers every device in `console.db` and logs what happened
//! in `console.log`. The window that draws the same state arrives in M3; this
//! console is what the real window will talk to.

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use netsupp_core::Role;
use netsupp_core::config::Settings;
use netsupp_discovery::{Announce, DISCOVERY_PORT, Listener};
use netsupp_protocol::Message;
use netsupp_store::{DeviceRecord, Devices, SqliteStore};
use tracing::{info, warn};

use crate::control;

/// The console binds loopback until the firewall rule of the local-network
/// milestone exists: listening on every address would open the Windows
/// firewall, and that decision belongs to its own milestone.
const CONTROL_AT: [u8; 4] = [127, 0, 0, 1];
const DISCOVERY_AT: [u8; 4] = [127, 0, 0, 1];

/// A student that stops sending health for this long is offline.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(10);

pub fn run(settings: &mut Settings) -> anyhow::Result<()> {
    crate::logging::init(&settings.data_dir, "console.log")?;
    crate::pid::write(&settings.data_dir)?;
    let store = Arc::new(
        SqliteStore::open(&settings.data_dir.join("console.db"))
            .context("the console database could not be opened")?,
    );

    let class_code = match settings.class_code.clone() {
        Some(code) => code,
        None => {
            let code = crate::code::new_code().context("the class code could not be made")?;
            settings.class_code = Some(code.clone());
            settings
                .save()
                .context("the class code could not be saved")?;
            code
        }
    };
    println!("class code {class_code}");
    info!("the console started");

    let identity = crate::seed::identity(&settings.data_dir)?;
    let reply = Announce {
        device: identity.device_id(),
        control_port: settings.control_port,
        role: Some(Role::Teacher),
        display_name: settings.display_name.clone(),
    };

    let discovery = Listener::bind_at(SocketAddr::from((DISCOVERY_AT, DISCOVERY_PORT)))
        .context("the discovery port could not be bound")?;
    std::thread::spawn(move || {
        loop {
            match discovery.recv(Duration::from_secs(1)) {
                Ok(Some((announce, from))) => {
                    if announce.role == Some(Role::Teacher) {
                        continue;
                    }
                    info!(device = %announce.device, name = %announce.display_name, "heard a student");
                    if let Err(err) = discovery.reply(from, &reply) {
                        warn!(%err, "a student's announcement could not be answered");
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    warn!(%err, "the discovery socket failed");
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    });

    let at = SocketAddr::from((CONTROL_AT, settings.control_port));
    let listener =
        TcpListener::bind(at).with_context(|| format!("control port {at} could not be bound"))?;
    println!("control port {}", settings.control_port);
    info!("the console listens for students");

    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(err) => {
                warn!(%err, "a connection failed");
                continue;
            }
        };
        let store = Arc::clone(&store);
        let class_code = class_code.clone();
        std::thread::spawn(move || {
            if let Err(err) = session(stream, &store, &class_code) {
                warn!(%err, "a session ended with an error");
            }
        });
    }
    Ok(())
}

fn session(mut stream: TcpStream, store: &SqliteStore, class_code: &str) -> anyhow::Result<()> {
    let (device, name, given_code) = match Message::from_frame(&control::read(&mut stream)?)? {
        Message::Hello {
            version,
            device,
            name,
            code,
        } => {
            info!(version, device = %device, name = %name, "a student said hello");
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
    control::write(
        &mut stream,
        &Message::Welcome { accepted, reason }.to_frame()?,
    )?;
    if !accepted {
        info!(device = %device, name = %name, "a student was refused");
        return Ok(());
    }

    store.upsert_device(&DeviceRecord {
        device_id: device.to_hex(),
        name: name.clone(),
        role: Role::Student.as_str().to_string(),
        authorized: true,
        last_seen_ms: now_ms(),
    })?;
    if given_code.is_some() {
        info!(device = %device, name = %name, "device enrolled");
    } else {
        info!(device = %device, name = %name, "device reconnected");
    }

    let mut last_log = Instant::now();
    loop {
        let frame = match control::read_with(&mut stream, HEALTH_TIMEOUT) {
            Ok(frame) => frame,
            Err(_) => {
                info!(device = %device, name = %name, "device offline");
                return Ok(());
            }
        };
        if let Message::Health { uptime_secs, user } = Message::from_frame(&frame)? {
            store.touch(&device.to_hex(), now_ms())?;
            if last_log.elapsed() >= Duration::from_secs(5) {
                info!(device = %device, uptime_secs, user = %user, "health");
                last_log = Instant::now();
            }
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}
