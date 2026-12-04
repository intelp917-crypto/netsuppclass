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

use crate::control;

/// How often the agent says it is alive while the session lasts.
pub const HEALTH_EVERY: Duration = Duration::from_secs(2);

pub fn run(settings: &mut Settings, code: Option<String>) -> anyhow::Result<()> {
    crate::logging::init(&settings.data_dir, "agent.log")?;
    crate::pid::write(&settings.data_dir)?;
    let identity = crate::seed::identity(&settings.data_dir)?;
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
    control::write(&mut stream, &hello.to_frame()?)?;
    match Message::from_frame(&control::read(&mut stream)?)? {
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
    loop {
        let health = Message::Health {
            uptime_secs: started.elapsed().as_secs(),
            user: settings.display_name.clone(),
        };
        control::write(&mut stream, &health.to_frame()?)?;
        std::thread::sleep(HEALTH_EVERY);
    }
}
