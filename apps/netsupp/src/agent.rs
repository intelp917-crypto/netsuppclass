//! The student's agent, without a tray icon: it announces itself, joins the
//! teacher, reports health, answers commands, receives files and reconnects
//! without the code once enrolled.
//!
//! One writer queue per session carries health, pictures and answers, so two
//! frames never interleave on the wire while the read loop is free to take
//! commands and file chunks.

use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Context;
use netsupp_classroom::{asks, wire};
use netsupp_core::Role;
use netsupp_core::config::Settings;
use netsupp_discovery::{Announce, Announcer, DISCOVERY_PORT};
use netsupp_protocol::{Message, VERSION};
use tracing::{info, warn};

use crate::incoming::Incoming;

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

    // The watchdog is this loop: a student whose teacher is away keeps
    // trying, and says so once every ten attempts so the log stays readable.
    // A help request waits on disk in the meantime, never in memory only.
    let mut away = 0u32;
    loop {
        match join(settings, &identity, code.as_deref()) {
            Ok(()) => {
                away = 0;
                info!("the session ended");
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

    session(stream, settings, Instant::now())
}

fn session(stream: TcpStream, settings: &Settings, started: Instant) -> anyhow::Result<()> {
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

    // A help request made while the teacher was away waited in the
    // student's own folder. It leaves now, through the same queue as
    // health and pictures, so the teacher sees it in the window.
    match asks::take(&settings.data_dir) {
        Ok(texts) => {
            for text in texts {
                info!(%text, "a waiting help request was sent");
                let _ = tx.send(Message::AskHelp { text });
            }
        }
        Err(err) => warn!(%err, "the waiting help requests could not be read"),
    }

    let reporter = tx.clone();
    let reporter_name = settings.display_name.clone();
    std::thread::spawn(move || {
        let mut next_health = Instant::now();
        let mut next_shot = Instant::now();
        let mut warned = false;
        loop {
            let now = Instant::now();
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
                match netsupp_win::screen::grab(SHOT_WIDTH) {
                    Ok(frame) => {
                        let thumbnail = Message::Thumbnail {
                            width: frame.width as u16,
                            height: frame.height as u16,
                            rgb: frame.rgb,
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

    let received = settings.data_dir.join("received");
    let mut incoming: Option<Incoming> = None;
    loop {
        let frame = wire::read(&mut reader)?;
        match Message::from_frame(&frame)? {
            Message::Command { id, kind, .. } => {
                let (ok, detail) = run_command(&kind, started, settings);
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
                        let _ = tx.send(Message::FileResult {
                            id,
                            ok: true,
                            detail: format!("saved to received/{name}"),
                        });
                    }
                    Err(reason) => {
                        warn!(%reason, "a file was refused");
                        let _ = tx.send(Message::FileResult {
                            id,
                            ok: false,
                            detail: reason,
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

fn run_command(kind: &str, started: Instant, settings: &Settings) -> (bool, String) {
    match kind {
        "info" => (
            true,
            format!(
                "name={} uptime_secs={} user={}",
                settings.display_name,
                started.elapsed().as_secs(),
                settings.display_name
            ),
        ),
        other => (false, format!("unknown command {other}")),
    }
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
        let (ok, detail) = run_command("info", Instant::now(), &settings);
        assert!(ok);
        assert!(detail.contains("uptime_secs="));
        assert!(detail.contains(&settings.display_name));
    }

    #[test]
    fn an_unknown_command_is_refused() {
        let (ok, detail) = run_command("format", Instant::now(), &settings());
        assert!(!ok);
        assert!(detail.contains("format"));
    }
}
