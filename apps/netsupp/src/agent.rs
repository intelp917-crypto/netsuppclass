//! The student's agent, without a tray icon: it announces itself, joins the
//! teacher, reports health and reconnects without the code once enrolled.
//!
//! The tray icon, the watchdog and the offline queue arrive in M4; this agent
//! is what that icon will start and stop.

use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use anyhow::Context;
use netsupp_core::Role;
use netsupp_core::config::Settings;
use netsupp_discovery::{Announce, Announcer, DISCOVERY_PORT};
use netsupp_protocol::{Message, VERSION};
use tracing::{info, warn};

use netsupp_classroom::wire;

/// How often the agent says it is alive while the session lasts.
pub const HEALTH_EVERY: Duration = Duration::from_secs(2);

/// The teacher's live view is one frame per second and 160 pixels wide; a raw
/// picture that wide is 160 × 90 × 3 = 43,200 bytes and fits one frame body.
pub const SHOT_EVERY: Duration = Duration::from_secs(1);
pub const SHOT_WIDTH: u32 = 160;

pub fn run(settings: &mut Settings, code: Option<String>) -> anyhow::Result<()> {
    crate::logging::init(&settings.data_dir, "agent.log")?;
    crate::pid::write(&settings.data_dir)?;
    let identity = netsupp_classroom::identity::load_or_create(&settings.data_dir)?;
    info!(device = %identity.device_id(), "the agent started");
    if !settings.enrolled && code.is_none() {
        anyhow::bail!(
            "this computer is not enrolled yet: run `netsupp student --code <class code>` once"
        );
    }

    loop {
        match join(settings, &identity, code.as_deref()) {
            Ok(()) => info!("the session ended"),
            Err(err) => warn!(%err, "the teacher could not be reached"),
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn join(
    settings: &mut Settings,
    identity: &netsupp_crypto::Identity,
    code: Option<&str>,
) -> anyhow::Result<()> {
    let announcer =
        Announcer::bind(DISCOVERY_PORT).context("an announcement port could not be bound")?;
    let me = Announce {
        device: identity.device_id(),
        control_port: settings.control_port,
        role: Some(Role::Student),
        display_name: settings.display_name.clone(),
    };
    let teacher = loop {
        announcer.send(&me)?;
        if let Ok(Some((announce, from))) = announcer.recv(Duration::from_secs(1)) {
            if announce.role == Some(Role::Teacher) {
                break SocketAddr::new(from.ip(), announce.control_port);
            }
        }
    };
    info!(teacher = %teacher, "the teacher was found");

    let mut stream = TcpStream::connect(teacher)
        .with_context(|| format!("the teacher at {teacher} could not be reached"))?;
    let _ = stream.set_nodelay(true);
    let hello = Message::Hello {
        version: VERSION,
        device: identity.device_id(),
        name: settings.display_name.clone(),
        code: if settings.enrolled {
            None
        } else {
            code.map(str::to_string)
        },
    };
    wire::write(&mut stream, &hello.to_frame()?)?;
    match Message::from_frame(&wire::read(&mut stream)?)? {
        Message::Welcome { accepted: true, .. } => {}
        Message::Welcome {
            accepted: false,
            reason,
        } => {
            info!(%reason, "the teacher refused this computer");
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

    let started = Instant::now();
    let mut next_health = Instant::now();
    let mut next_shot = Instant::now();
    let mut warned = false;
    loop {
        let now = Instant::now();
        if now >= next_health {
            let health = Message::Health {
                uptime_secs: started.elapsed().as_secs(),
                user: settings.display_name.clone(),
            };
            wire::write(&mut stream, &health.to_frame()?)?;
            next_health = now + HEALTH_EVERY;
        }
        if now >= next_shot {
            match netsupp_win::screen::grab(SHOT_WIDTH) {
                Ok(frame) => {
                    let thumbnail = Message::Thumbnail {
                        width: frame.width as u16,
                        height: frame.height as u16,
                        rgb: frame.rgb,
                    };
                    wire::write(&mut stream, &thumbnail.to_frame()?)?;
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
}
