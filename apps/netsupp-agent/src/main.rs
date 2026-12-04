//! Student agent.
//!
//! Runs on every classroom computer. Responsibilities in this release:
//! * announce its presence on the LAN (UDP) and answer console probes instantly;
//! * accept one authenticated, encrypted session from the teacher console;
//! * report health, answer administrative commands, and stream low-rate
//!   thumbnails when the teacher opens this device;
//! * write a tamper-evident audit log of every administrative action.
//!
//! The classroom build is tray-only: one notification-area icon, no window, no
//! confirmation prompt for any teacher action, and no "exit" command. A SYSTEM
//! watchdog (`watch` subcommand) relaunches it if it is killed; see
//! `docs/SECURITY_MODEL.md` for the honest limits of that protection.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod activity;
mod broadcast;
mod assignment;
mod collect;
mod files;
mod interactive;
mod overlay;
mod policy;
mod toolchains;
mod tray;
mod trust;
mod watchdog;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use netsupp_audit::{AuditAction, AuditLog};
use netsupp_core::config::{AgentConfig, AgentConfig as Config};
use netsupp_core::persian;
use netsupp_discovery::{Announcement, AnnouncerConfig, spawn_announcer};
use netsupp_network::handshake::ServerOptions;
use netsupp_network::session::SessionSender;
use netsupp_network::{NetworkError, Session};
use netsupp_protocol::{
    ActivityEntry, ActivityReport, AgentCommand, CommandRequest, CommandResult, ControlMode,
    FileAbort, FileAccept, FileChunk, FileComplete, FileOffer, FileResume, HealthReport, InputAck,
    InputBatch, InteractiveReply, InventoryReport, Message, PolicyViolationReport, ScreenFrame,
};
use sha2::{Digest, Sha256};
use netsupp_security::keystore::{DpapiScope, Keystore};
use netsupp_security::{Identity, TrustStore as _};
use netsupp_windows_compat as win;
use tokio::net::TcpListener;
use tracing::{error, info, warn};

#[derive(Parser)]
#[command(
    name = "netsupp-agent",
    about = "NetSupp Classroom student agent — Classroom management",
    version
)]
struct Cli {
    /// Path to the configuration file
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Run without a tray icon (automated tests and diagnostics)
    #[arg(long, global = true)]
    no_tray: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the agent (the default)
    Run,
    /// System watchdog: restarts the agent if it is closed
    Watch,
    /// Show device status and connection
    Status,
    /// Enroll the device with a code from the teacher console
    Enroll {
        /// The six-character enrollment code
        #[arg(long)]
        code: String,
    },
    /// Install the agent as a Windows service
    InstallService {
        #[arg(long)]
        code: Option<String>,
    },
    /// Remove the Windows service
    UninstallService,
    /// Full compatibility and capability report
    Diagnostics,
    /// Capture one test screenshot and save it
    Capture {
        #[arg(long, default_value = "thumbnail.jpg")]
        out: PathBuf,
    },
    /// Forget the enrolled console key (to enroll again)
    ForgetConsole,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    win::init_process_dpi_awareness();
    // `--config` names the *data directory* (same convention as the console); the
    // file inside it is always `agent.json`.
    let data_dir = cli
        .config
        .clone()
        .unwrap_or_else(netsupp_core::config::default_agent_data_dir);
    let config_path = AgentConfig::config_path(&data_dir);

    match cli.command.unwrap_or(Command::Run) {
        Command::Run => run(config_path, !cli.no_tray),
        Command::Watch => watch(&config_path),
        Command::Status => status(&config_path),
        Command::Enroll { code } => enroll(&config_path, &code),
        Command::InstallService { code } => install_service(&config_path, code.as_deref()),
        Command::UninstallService => uninstall_service(),
        Command::Diagnostics => diagnostics(&config_path),
        Command::Capture { out } => capture_command(&out),
        Command::ForgetConsole => forget_console(&config_path),
    }
}

fn status(config_path: &PathBuf) -> anyhow::Result<()> {
    let config = AgentConfig::load_or_default(config_path)?;
    let keystore = Keystore::new(&config.data_dir, DpapiScope::Machine);
    println!("{}\n", netsupp_localization::ui::APP_SUBTITLE);
    println!("{}", netsupp_localization::ui::OFFLINE_MODE);
    println!("Configuration file: {}", config_path.display());
    println!("Data folder: {}", config.data_dir.display());
    if keystore.exists() {
        let identity = keystore.load()?;
        let trust = trust::AgentTrust::load(config_path, &config);
        println!("{}", trust::describe(&identity, &trust));
        if let Some(at) = trust.enrolled_at() {
            let date = netsupp_core::jalali::from_unix_seconds(at);
            println!("Enrolled: {}", date.format_iso());
        }
    } else {
        println!("The device identity does not exist yet (the first run creates it).");
    }
    let service = win::service::status();
    println!("Windows service: {}", service.label_fa());
    let free_mb = win::metrics::disk_free_mb();
    println!(
        "Free disk space: {}",
        persian::format_bytes_fa(u64::from(free_mb) * 1024 * 1024)
    );
    Ok(())
}

fn enroll(config_path: &PathBuf, code: &str) -> anyhow::Result<()> {
    let mut config = AgentConfig::load_or_default(config_path)?;
    config.enrollment_code = Some(code.trim().to_uppercase());
    config.save(config_path)?;
    // Persist the code in a file readable only by administrators/SYSTEM.
    println!("Class code saved. Start the agent to connect.");
    println!("{}", netsupp_localization::messages::ENROLLED);
    Ok(())
}

fn forget_console(config_path: &PathBuf) -> anyhow::Result<()> {
    let config = AgentConfig::load_or_default(config_path)?;
    let trust_store = trust::AgentTrust::load(config_path, &config);
    trust_store.forget_console()?;
    println!("The enrolled console key was cleared; enroll again with a new code.");
    Ok(())
}

/// The class code written next to the executable by the installer.
///
/// Deep Freeze restores the data folder on every reboot, so a code saved with
/// `enroll` is gone the next morning; the installation folder is part of the
/// frozen image and keeps it.
fn install_dir_code() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.parent()?.join("agent.json");
    let text = std::fs::read_to_string(path).ok()?;
    let config: AgentConfig = serde_json::from_str(&text).ok()?;
    config
        .enrollment_code
        .map(|code| code.trim().to_string())
        .filter(|code| !code.is_empty())
}

fn install_service(config_path: &PathBuf, code: Option<&str>) -> anyhow::Result<()> {
    if !win::is_elevated() {
        anyhow::bail!("Run the command prompt as administrator to install the service.");
    }
    if let Some(code) = code {
        enroll(config_path, code)?;
    }
    let exe = std::env::current_exe().context("could not resolve the executable path")?;
    let args = format!("--config \"{}\"", config_path.display());
    win::service::install(&exe, &args).map_err(anyhow::Error::msg)?;
    win::service::start().map_err(anyhow::Error::msg)?;
    println!("Service \"{}\" installed and started.", win::service::SERVICE_DISPLAY_FA);
    Ok(())
}

fn uninstall_service() -> anyhow::Result<()> {
    if !win::is_elevated() {
        anyhow::bail!("Run the command prompt as administrator to remove the service.");
    }
    win::service::uninstall().map_err(anyhow::Error::msg)?;
    println!("Service removed.");
    Ok(())
}

fn diagnostics(config_path: &PathBuf) -> anyhow::Result<()> {
    let config = AgentConfig::load_or_default(config_path)?;
    let caps = win::detect();
    let inventory = win::inventory::collect();
    let report = serde_json::json!({
        "about": netsupp_core::version::AboutInfo::official(),
        "os": caps.os,
        "profile": caps.profile.as_str(),
        "profile_fa": persian::compat_profile_fa(caps.profile),
        "capture": caps.capture.as_str(),
        "capture_chain": caps.capture_chain.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "hardware_encode": caps.hardware_encode,
        "driver_loaded": caps.driver_loaded,
        "driver_version": caps.driver_version,
        "capabilities": caps.capability_strings(),
        "service": format!("{:?}", win::service::status()),
        "deep_freeze": win::machine::deep_freeze_active(),
        "inventory": {
            "computer_name": inventory.computer_name,
            "cpu_model": inventory.cpu_model,
            "cpu_cores": inventory.cpu_cores,
            "memory_total_mb": inventory.memory_total_mb,
            "mac_addresses": inventory.mac_addresses,
            "ip_addresses": inventory.ip_addresses,
        },
        "session_user": win::session::console_user_or_placeholder(),
        "session_id": win::session::active_session_id(),
        "config_path": config_path.display().to_string(),
        "session_port": config.session_port,
        "data_dir": config.data_dir.display().to_string(),
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    println!("\n{}", netsupp_localization::messages::DRIVER_ABSENT);
    Ok(())
}

fn capture_command(out: &PathBuf) -> anyhow::Result<()> {
    let shot = win::capture_primary_thumbnail(960, 70)?;
    std::fs::write(out, &shot.jpeg)?;
    println!(
        "Saved a {}×{} image: {} ({})",
        shot.width,
        shot.height,
        out.display(),
        persian::format_bytes_fa(shot.byte_len() as u64)
    );
    Ok(())
}

/// Everything a session handler needs, cloned per connection.
#[derive(Clone)]
struct AgentContext {
    identity: Arc<Identity>,
    config: Arc<Config>,
    trust: Arc<trust::AgentTrust>,
    audit: Arc<AuditLog>,
    capabilities: Arc<win::Capabilities>,
    sessions: Arc<AtomicU32>,
    started_at: std::time::Instant,
    /// The agent's own database: the class policy lives here, so it survives a
    /// restart and a Deep Freeze wipe of the data folder is the only thing that
    /// can lose it.
    store: Arc<netsupp_storage::Store>,
    /// The class's process policy (Phase 7B–7D), enforced by every session.
    policy: Arc<std::sync::Mutex<crate::policy::Policy>>,
    /// Deep Freeze (or a clone) is running: writes outside the installation
    /// folder disappear on the next reboot.
    deep_freeze: bool,
}

fn init_logging(config: &AgentConfig) -> anyhow::Result<()> {
    use tracing_subscriber::EnvFilter;
    std::fs::create_dir_all(&config.data_dir)?;
    let log_path = config.data_dir.join("agent.log");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    let filter = EnvFilter::try_from_env("NETSUPP_LOG")
        .unwrap_or_else(|_| EnvFilter::new(config.log_level.clone()));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::sync::Mutex::new(file))
        .with_ansi(false)
        .with_target(false)
        .init();
    info!(path = %log_path.display(), "logging started");
    Ok(())
}

fn run(config_path: PathBuf, show_tray: bool) -> anyhow::Result<()> {
    let mut config = AgentConfig::load_or_default(&config_path)?;
    config.normalize()?;
    // A frozen image restores the data folder but keeps the installation
    // folder, so the installer writes the class code there once.
    if config.enrollment_code.is_none() {
        config.enrollment_code = install_dir_code();
        if config.enrollment_code.is_some() {
            info!("using the class code from the installation folder");
        }
    }
    init_logging(&config)?;
    if show_tray {
        crate::tray::spawn(config.data_dir.clone());
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        // Two worker threads are plenty: the agent is I/O bound, and lab machines
        // are often dual-core. Tokio's default (one per core) is fine too, but
        // capping keeps the thread count predictable for the benchmark suite.
        .worker_threads(2)
        .enable_all()
        .build()?;

    runtime.block_on(async move {
        let config = Arc::new(config);
        let keystore = Keystore::new(&config.data_dir, DpapiScope::Machine);
        // Derived from the machine, so a Deep Freeze reboot that restores the
        // data folder still presents the same device.
        let identity = Arc::new(keystore.load_or_create_stable(&win::machine::fingerprint())?);
        let audit = Arc::new(AuditLog::open(config.data_dir.join("audit.jsonl"))?);
        let store = Arc::new(netsupp_storage::Store::open(config.data_dir.join("agent.db"))?);
        let trust_store = Arc::new(trust::AgentTrust::load(&config_path, &config));
        let capabilities = Arc::new(win::detect());

        audit.append(
            "Agent",
            AuditAction::AgentStarted,
            Some(&identity.device_id().to_hex()),
            &format!(
                "version {} — compatible {} — capture {}",
                env!("CARGO_PKG_VERSION"),
                capabilities.profile.as_str(),
                capabilities.capture.as_str()
            ),
        )?;

        // Partial transfers that were never resumed are not worth the disk after
        // a day; the checkpoint disappears with them.
        files::prune_stale(
            &config.data_dir.join("received"),
            Duration::from_secs(24 * 60 * 60),
        )
        .await;

        if capabilities.profile == netsupp_core::CompatProfile::Unsupported {
            warn!(
                os = %capabilities.os.name,
                build = capabilities.os.build,
                "This Windows version is not supported; core features stay available"
            );
        }

        let display_name = if config.device_name.trim().is_empty() {
            netsupp_core::config::host_name()
        } else {
            config.device_name.clone()
        };

        // --- Discovery ---------------------------------------------------
        if config.discovery.enabled {
            let announcer = AnnouncerConfig {
                listen_port: netsupp_discovery::AGENT_DISCOVERY_PORT,
                console_port: config.discovery.port,
                interval: Duration::from_secs(config.discovery.announce_interval_secs.max(3)),
                multicast_group: config
                    .discovery
                    .multicast_group_v4
                    .parse()
                    .unwrap_or(netsupp_core::config::DEFAULT_MULTICAST_GROUP.parse().unwrap()),
                use_broadcast: config.discovery.use_broadcast,
                use_multicast: config.discovery.use_multicast,
                use_loopback: true,
                relay_endpoints: config
                    .discovery
                    .relay_endpoints
                    .iter()
                    .filter_map(|e| netsupp_discovery::parse_discovery_endpoint(
                        e,
                        netsupp_core::config::DEFAULT_DISCOVERY_PORT,
                    ))
                    .collect(),
            };
            let announcement = Announcement {
                device_id: identity.device_id(),
                display_name: display_name.clone(),
                os: capabilities.os.clone(),
                agent_version: env!("CARGO_PKG_VERSION").to_string(),
                build_number: netsupp_core::version::BUILD_NUMBER.to_string(),
                session_port: config.session_port,
                enrolled: trust_store.is_enrolled(),
                capabilities: capabilities.capability_strings(),
            };
            match spawn_announcer(announcer, announcement) {
                Ok(_handle) => info!("presence announcement started"),
                Err(err) => warn!(%err, "could not announce presence; manual connect may be needed"),
            }
        }

        // --- Session listener --------------------------------------------
        let bind = SocketAddr::from(([0, 0, 0, 0], config.session_port));
        let listener = TcpListener::bind(bind)
            .await
            .with_context(|| format!("Could not listen on {bind}"))?;
        info!(%bind, "agent ready");

        let context = AgentContext {
            identity: identity.clone(),
            config: config.clone(),
            trust: trust_store.clone(),
            audit: audit.clone(),
            capabilities,
            sessions: Arc::new(AtomicU32::new(0)),
            started_at: std::time::Instant::now(),
            // Computed once: a frozen image does not start or stop Deep Freeze
            // while the agent runs.
            deep_freeze: win::machine::deep_freeze_active(),
            store: store.clone(),
            // The policy survives a restart in the agent's database; a policy.json
            // left by an older version is moved into it on the first start.
            policy: Arc::new(std::sync::Mutex::new(crate::policy::Policy::load(
                &store,
                &config.data_dir,
            ))),
        };

        let mut limiter = netsupp_security::FailureLimiter::default_for_agent();

        loop {
            let (stream, peer) = match listener.accept().await {
                Ok(pair) => pair,
                Err(err) => {
                    error!(%err, "could not accept the connection");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
            };
            let now = std::time::Instant::now();
            if !limiter.allow(peer.ip(), now) {
                warn!(%peer, "connection rejected after repeated failures");
                continue;
            }
            let context = context.clone();
            tokio::spawn(async move {
                match handle_session(stream, peer, context).await {
                    Ok(()) => {}
                    Err(err) => {
                        warn!(%peer, %err, "session ended");
                    }
                }
            });
        }
    })
}

/// SYSTEM watchdog entry point. The service host is a scheduled task at startup,
/// so this runs without any interactive desktop of its own.
fn watch(config_path: &PathBuf) -> anyhow::Result<()> {
    let config = AgentConfig::load_or_default(config_path)?;
    init_logging(&config)?;
    crate::watchdog::run(&config.data_dir)
}

async fn handle_session(
    stream: tokio::net::TcpStream,
    peer: SocketAddr,
    context: AgentContext,
) -> anyhow::Result<()> {
    let options = ServerOptions::new(netsupp_core::config::host_name());
    let (stream, established) = match netsupp_network::accept(
        stream,
        context.identity.as_ref(),
        context.trust.as_ref(),
        &options,
    )
    .await
    {
        Ok(established) => established,
        Err(err) => {
            let action = match &err {
                NetworkError::BadEnrollmentCode | NetworkError::HandshakeRejected(_) => {
                    AuditAction::EnrollmentRejected
                }
                _ => AuditAction::AuthFailure,
            };
            let _ = context.audit.append(
                "Network",
                action,
                None,
                &format!("{peer} — {err}"),
            );
            return Err(err.into());
        }
    };

    if established.enrolled_now {
        info!(%peer, "new console enrolled");
        let _ = context.audit.append(
            "Console",
            AuditAction::AgentEnrolled,
            Some(&established.peer.device_id.to_hex()),
            &format!("enrolled from {peer}"),
        );
    }

    let console_id = established.peer.device_id;
    let console_name = established.peer.display_name.clone();
    let _ = context.audit.append(
        &console_name,
        AuditAction::SessionOpened,
        Some(&console_id.to_hex()),
        &format!("from {peer}"),
    );
    let sessions = context.sessions.fetch_add(1, Ordering::Relaxed) + 1;
    crate::tray::set_sessions(sessions);

    let mut session = Session::start(stream, established);
    // Sending goes through a cloneable handle so the receive future can hold the
    // session mutably while the heartbeat branch sends independently.
    let sender = session.sender.clone();
    let mut sampler = win::SystemSampler::new();
    let mut watch: Option<ScreenWatch> = None;
    let mut control = ControlRuntime::default();
    let mut receiving: Option<files::FileReceiver> = None;

    send_health(&sender, &context, &mut sampler, sessions).await?;

    // The interaction window runs on its own (blocking) Win32 thread; clicks
    // arrive here through a channel and are turned into protocol messages.
    let (student_tx, mut student_rx) =
        tokio::sync::mpsc::unbounded_channel::<interactive::StudentReply>();
    crate::interactive::set_sender(Some(student_tx));
    // The tray's «تکلیف را تمام کردم» item hands the open run id to this loop,
    // which owns the wire and stamps the message with the student's clock.
    let (handin_tx, mut handin_rx) = tokio::sync::mpsc::unbounded_channel::<u64>();
    crate::assignment::set_sender(Some(handin_tx));

    let mut health_tick = tokio::time::interval(Duration::from_secs(5));
    health_tick.tick().await;
    // Phase 7A: one foreground sample per second, reported at most every ten
    // seconds, so a busy student does not turn into a message per second.
    let mut timeline = crate::activity::Timeline::new();
    let mut activity_sent_ms: i64 = 0;
    let mut activity_tick = tokio::time::interval(Duration::from_secs(1));
    activity_tick.tick().await;
    let mut policy_tick = tokio::time::interval(Duration::from_secs(2));
    policy_tick.tick().await;

    loop {
        tokio::select! {
            _ = health_tick.tick() => {
                send_health(&sender, &context, &mut sampler, sessions).await?;
            }
            _ = policy_tick.tick() => {
                // Two seconds is enough to catch a program the student starts after
                // the lesson began, without a process snapshot every second.
                let entries = {
                    let policy = context.policy.lock().expect("policy lock");
                    if policy.is_off() {
                        Vec::new()
                    } else {
                        let violations = policy.enforce();
                        policy.entries(&violations, now_ms() as i64)
                    }
                };
                if !entries.is_empty() {
                    for entry in &entries {
                        let _ = context.audit.append(
                            "Console",
                            AuditAction::PolicyViolation,
                            Some(&context.identity.device_id().to_hex()),
                            &format!(
                                "{} (pid {}) {}",
                                entry.app,
                                entry.pid,
                                if entry.preview {
                                    "reported by a preview policy"
                                } else if entry.terminated {
                                    "stopped by policy"
                                } else {
                                    "could not be stopped"
                                }
                            ),
                        );
                    }
                    sender
                        .send(Message::PolicyViolation(PolicyViolationReport { entries }))
                        .await?;
                }
            }
            _ = activity_tick.tick() => {
                let ts = now_ms() as i64;
                if let Some(app) = win::foreground_app() {
                    timeline.record(&app.process, &app.title, ts);
                }
                if timeline.dirty() && ts - activity_sent_ms >= 10_000 {
                    activity_sent_ms = ts;
                    let entries = timeline
                        .report(ts)
                        .into_iter()
                        .map(|entry| ActivityEntry {
                            app: entry.app,
                            title: entry.title,
                            switch_ms: entry.switch_ms,
                            seconds: entry.seconds,
                        })
                        .collect();
                    sender.send(Message::Activity(ActivityReport { entries })).await?;
                }
            }
            Some(reply) = student_rx.recv() => {
                let message = InteractiveReply {
                    id: reply.id,
                    kind: reply.kind,
                    choice: reply.choice,
                    text: String::new(),
                    ts_ms: now_ms(),
                };
                let _ = context.audit.append(
                    "Student",
                    AuditAction::InteractiveReplied,
                    Some(&context.identity.device_id().to_hex()),
                    &format!("{} — {:?}", message.kind.label_fa(), message.choice),
                );
                sender.send(Message::InteractiveReply(message)).await?;
            }
            Some(run) = handin_rx.recv() => {
                let _ = context.audit.append(
                    "Student",
                    AuditAction::AssignmentSubmitted,
                    Some(&context.identity.device_id().to_hex()),
                    &format!("run {run}"),
                );
                sender
                    .send(Message::AssignmentSubmit { run, ts_ms: now_ms() })
                    .await?;
            }
            message = session.recv() => {
                let Some(message) = message else { break };
                match message {
                    Message::Command(request) => {
                        let result = handle_command(&sender, &context, request, &mut watch).await;
                        sender.send(Message::CommandResult(result)).await?;
                    }
                    Message::Control(session) => {
                        apply_control_session(&sender, &context, &mut control, session).await;
                    }
                    Message::Input(batch) => {
                        let ack = apply_input_batch(&context, &mut control, batch).await;
                        // Acks are informational: throttled to a few per second so
                        // a 60 Hz pointer stream does not double the input traffic.
                        control.ack_counter += 1;
                        // First batch is acknowledged immediately so the console
                        // gets a latency sample without waiting for seven more.
                        if ack.error.is_some() || control.ack_counter % 8 == 1 {
                            let _ = sender.send(Message::InputAck(ack)).await;
                        }
                    }
                    Message::FileOffer(offer) => {
                        if let Some(previous) = receiving.take() {
                            previous.abort().await;
                        }
                        let download_dir = context.config.data_dir.join("received");
                        match files::FileReceiver::open(
                            &download_dir,
                            &context.config,
                            &offer,
                        )
                        .await
                        {
                            Ok(opened) => {
                                let receiver = opened.receiver;
                                let detail = if opened.resume_from > 0 {
                                    format!(
                                        "{} ({}) — resuming from {}",
                                        receiver.name,
                                        offer.size,
                                        netsupp_core::persian::format_bytes_fa(opened.resume_from)
                                    )
                                } else {
                                    format!("{} ({})", receiver.name, offer.size)
                                };
                                let _ = context.audit.append(
                                    "Console",
                                    AuditAction::FileTransferStarted,
                                    Some(&context.identity.device_id().to_hex()),
                                    &detail,
                                );
                                receiving = Some(receiver);
                                if opened.resume_from > 0 {
                                    let _ = sender
                                        .send(Message::FileResume(FileResume {
                                            id: offer.id,
                                            received: opened.resume_from,
                                        }))
                                        .await;
                                } else {
                                    let _ = sender
                                        .send(Message::FileAccept(FileAccept {
                                            id: offer.id,
                                            accepted: true,
                                            reason: String::new(),
                                        }))
                                        .await;
                                }
                            }
                            Err(reason) => {
                                let _ = context.audit.append(
                                    "Console",
                                    AuditAction::FileTransferFailed,
                                    Some(&context.identity.device_id().to_hex()),
                                    &format!("{} — {reason}", offer.name),
                                );
                                let _ = sender
                                    .send(Message::FileAccept(FileAccept {
                                        id: offer.id,
                                        accepted: false,
                                        reason,
                                    }))
                                    .await;
                            }
                        }
                    }
                    Message::FileChunk(chunk) => {
                        let failure = match receiving.as_mut() {
                            Some(receiver) => receiver.write_chunk(&chunk).await.err(),
                            None => Some("No transfer is running".to_string()),
                        };
                        if let Some(reason) = failure {
                            if let Some(receiver) = receiving.take() {
                                let id = receiver.id;
                                let name = receiver.name.clone();
                                receiver.abort().await;
                                let _ = context.audit.append(
                                    "Console",
                                    AuditAction::FileTransferFailed,
                                    Some(&context.identity.device_id().to_hex()),
                                    &format!("{name} — {reason}"),
                                );
                                let _ = sender
                                    .send(Message::FileAbort(FileAbort { id, reason }))
                                    .await;
                            }
                        }
                    }
                    Message::FileComplete(complete) => {
                        let Some(receiver) = receiving.take() else {
                            let _ = sender
                                .send(Message::FileAbort(FileAbort {
                                    id: complete.id,
                                    reason: "No transfer is running".into(),
                                }))
                                .await;
                            continue;
                        };
                        let name = receiver.name.clone();
                        match receiver.finish(&complete.sha256).await {
                            Ok(path) => {
                                let _ = context.audit.append(
                                    "Console",
                                    AuditAction::FileTransferCompleted,
                                    Some(&context.identity.device_id().to_hex()),
                                    &format!("{name} → {}", path.display()),
                                );
                                let _ = sender.send(Message::FileComplete(complete)).await;
                            }
                            Err(reason) => {
                                let _ = context.audit.append(
                                    "Console",
                                    AuditAction::FileTransferFailed,
                                    Some(&context.identity.device_id().to_hex()),
                                    &format!("{name} — {reason}"),
                                );
                                let _ = sender
                                    .send(Message::FileAbort(FileAbort {
                                        id: complete.id,
                                        reason,
                                    }))
                                    .await;
                            }
                        }
                    }
                    Message::FileAbort(abort) => {
                        if let Some(receiver) = receiving.take() {
                            let name = receiver.name.clone();
                            receiver.abort().await;
                            let _ = context.audit.append(
                                "Console",
                                AuditAction::FileTransferFailed,
                                Some(&context.identity.device_id().to_hex()),
                                &format!("{name} — {}", abort.reason),
                            );
                        }
                    }
                    Message::Interactive(request) => {
                        if request.closed {
                            crate::interactive::dismiss(request.id);
                        } else if context.config.interactive_test_mode {
                            // Harness mode: answer without opening a window on the
                            // machine running the tests.
                            let reply = InteractiveReply {
                                id: request.id,
                                kind: request.kind,
                                choice: Some(0),
                                text: String::new(),
                                ts_ms: now_ms(),
                            };
                            let _ = context.audit.append(
                                "Student",
                                AuditAction::InteractiveReplied,
                                Some(&context.identity.device_id().to_hex()),
                                &format!("Automatic quiz answer — {}", request.kind.label_fa()),
                            );
                            sender.send(Message::InteractiveReply(reply)).await?;
                        } else {
                            let _ = context.audit.append(
                                "Console",
                                AuditAction::InteractiveRequested,
                                Some(&context.identity.device_id().to_hex()),
                                &format!("{} — {}", request.kind.label_fa(), request.prompt),
                            );
                            crate::interactive::present(request);
                        }
                    }
                    Message::Ticker(ticker) => {
                        crate::interactive::set_ticker(&ticker.text);
                        let _ = context.audit.append(
                            "Console",
                            AuditAction::TickerUpdated,
                            Some(&context.identity.device_id().to_hex()),
                            &ticker.text,
                        );
                    }
                    Message::Broadcast(frame) => {
                        if frame.last {
                            crate::broadcast::dismiss();
                            crate::tray::set_broadcast(false);
                            info!("teacher broadcast ended");
                        } else {
                            crate::tray::set_broadcast(true);
                            if !crate::broadcast::present(&frame.jpeg) {
                                warn!("a broadcast frame could not be decoded");
                            }
                        }
                    }
                    Message::Error { message, .. } => {
                        warn!(%message, "console reported an error");
                    }
                    other => {
                        tracing::debug!(kind = other.kind_fa(), "message ignored");
                    }
                }
            }
        }
    }

    if let Some(watch) = watch.take() {
        watch.stop();
    }
    if let Some(receiver) = receiving.take() {
        let name = receiver.name.clone();
        // Keep the verified prefix so the next offer can continue it.
        receiver.detach().await;
        let _ = context.audit.append(
            &console_name,
            AuditAction::FileTransferPaused,
            Some(&console_id.to_hex()),
            &format!("{name} — disconnected, ready to resume"),
        );
    }
    if control.active {
        let seconds = control.started_at.map(|t| t.elapsed().as_secs()).unwrap_or(0);
        let _guard = control.lock.lock().await;
        let _ = tokio::task::spawn_blocking(win::input::release_all).await;
        drop(_guard);
        let _ = context.audit.append(
            &console_name,
            AuditAction::ControlStopped,
            Some(&console_id.to_hex()),
            &format!("control ended automatically after {seconds} s"),
        );
    }
    // A session that ends while the class lock or the broadcast is up must not
    // leave the student staring at a dead overlay.
    crate::overlay::dismiss();
    crate::broadcast::dismiss();
    crate::interactive::clear_session();
    crate::tray::set_broadcast(false);
    let remaining = context
        .sessions
        .fetch_sub(1, Ordering::Relaxed)
        .saturating_sub(1);
    crate::tray::set_sessions(remaining);
    let _ = context.audit.append(
        &console_name,
        AuditAction::SessionClosed,
        Some(&console_id.to_hex()),
        &format!("session with {peer} closed"),
    );
    session.close();
    Ok(())
}

async fn send_health(
    sender: &SessionSender,
    context: &AgentContext,
    sampler: &mut win::SystemSampler,
    sessions: u32,
) -> anyhow::Result<()> {
    let sample = sampler.sample();
    let (width, height) = win::capture::screen_size();
    let ipv4 = netsupp_discovery::list_interfaces()
        .into_iter()
        .find_map(|i| i.primary_ipv4().map(|ip| ip.to_string()));
    // One sampling point per health tick; the value is informational, so a
    // secure desktop or a window this session may not query simply reports
    // nothing instead of failing the report.
    let foreground = win::foreground_app();
    let report = HealthReport {
        ts_unix: netsupp_core::jalali::unix_seconds_now(),
        uptime_secs: context.started_at.elapsed().as_secs(),
        cpu_percent: sample.cpu_percent,
        memory_used_mb: sample.memory_used_mb,
        memory_total_mb: sample.memory_total_mb,
        process_memory_mb: sample.process_memory_mb,
        logged_in_user: win::session::console_user_or_placeholder(),
        screen_width: width.max(0) as u32,
        screen_height: height.max(0) as u32,
        ipv4,
        agent_version: env!("CARGO_PKG_VERSION").to_string(),
        active_sessions: sessions,
        driver_loaded: context.capabilities.driver_loaded,
        disk_free_mb: sample.disk_free_mb,
        foreground_process: foreground.as_ref().map(|f| f.process.clone()),
        foreground_title: foreground.as_ref().map(|f| f.title.clone()),
        deep_freeze: context.deep_freeze,
    };
    sender.send(Message::Health(report)).await?;
    Ok(())
}

/// Install, persist and apply one signed policy, then report what it did.
///
/// Shared by the v1 (deny only) and v2 (mode) commands so both keep the same
/// ordering rules, the same audit trail and the same immediate effect.
async fn apply_policy(
    context: &AgentContext,
    sender: &SessionSender,
    mode: crate::policy::Mode,
    names: Vec<String>,
    issued_ms: i64,
) -> Result<String, String> {
    // The whole update runs in one scope so the lock never lives across an await
    // (the session future has to stay `Send`).
    let (kept, save_error, violations, entries, accepted) = {
        let mut policy = context.policy.lock().expect("policy lock");
        let accepted = policy.accept(mode, &names, issued_ms);
        let kept = policy.names.clone();
        // A failed save keeps the policy in memory for this session; the reply
        // says why it will not survive a restart.
        let save_error = policy.save(&context.store).err();
        // Apply it now instead of waiting for the next tick: the teacher sees the
        // effect of pressing «اعمال» immediately.
        let violations = if save_error.is_some() {
            Vec::new()
        } else {
            policy.enforce()
        };
        let entries = policy.entries(&violations, now_ms() as i64);
        (kept, save_error, violations, entries, accepted)
    };
    if !accepted {
        let detail = if mode == crate::policy::Mode::Allow && names.is_empty() {
            "Policy refused: an allow-list with no programs would stop everything".to_string()
        } else {
            format!("Policy ignored: issue {issued_ms} is older than the stored one")
        };
        let _ = context.audit.append(
            "Console",
            AuditAction::PolicyRejected,
            Some(&context.identity.device_id().to_hex()),
            &detail,
        );
        return Ok(detail);
    }
    if let Some(err) = save_error {
        return Ok(format!(
            "{} programs applied, but the policy could not be saved: {err}",
            kept.len()
        ));
    }
    for violation in &violations {
        let _ = context.audit.append(
            "Console",
            AuditAction::PolicyViolation,
            Some(&context.identity.device_id().to_hex()),
            &format!(
                "{} (pid {}) {}",
                violation.app,
                violation.pid,
                if violation.preview {
                    "reported by a preview policy"
                } else if violation.terminated {
                    "stopped"
                } else {
                    "could not be stopped"
                }
            ),
        );
    }
    if !entries.is_empty() {
        let _ = sender
            .send(Message::PolicyViolation(PolicyViolationReport { entries }))
            .await;
    }
    Ok(format!(
        "{} — {} programs, {} running {}",
        mode.as_str(),
        kept.len(),
        violations.len(),
        if violations.is_empty() { "none" } else { "handled" }
    ))
}

async fn handle_command(
    sender: &SessionSender,
    context: &AgentContext,
    request: CommandRequest,
    watch: &mut Option<ScreenWatch>,
) -> CommandResult {
    let id = request.id;
    let audit_issued = |detail: &str| {
        let _ = context.audit.append(
            "Console",
            AuditAction::CommandIssued,
            Some(&context.identity.device_id().to_hex()),
            detail,
        );
    };

    // Every command except read-only ones is gated by the administrator's
    // configuration and audited *before* execution.
    let outcome: Result<String, String> = match request.command {
        AgentCommand::Ping => Ok("answered".to_string()),
        AgentCommand::RequestInventory => {
            let inventory = win::inventory::collect();
            let report = InventoryReport {
                computer_name: inventory.computer_name,
                os: context.capabilities.os.clone(),
                cpu_model: inventory.cpu_model,
                cpu_cores: inventory.cpu_cores,
                memory_total_mb: inventory.memory_total_mb,
                mac_addresses: inventory.mac_addresses,
                ip_addresses: inventory.ip_addresses,
                agent_version: env!("CARGO_PKG_VERSION").to_string(),
                build_number: netsupp_core::version::BUILD_NUMBER.to_string(),
                driver_version: context.capabilities.driver_version.clone(),
                profile: context.capabilities.profile.as_str().to_string(),
                toolchains: crate::toolchains::detect(),
            };
            match sender.send(Message::Inventory(report)).await {
                Ok(()) => Ok("فهرست سخت‌افزار ارسال شد".to_string()),
                Err(err) => Err(err.to_string()),
            }
        }
        AgentCommand::ShowMessage {
            title,
            body,
            timeout_secs,
        } => {
            audit_issued(&format!("Show message: {title}"));
            match tokio::task::spawn_blocking(move || {
                win::actions::send_session_message(&title, &body, timeout_secs)
            })
            .await
            {
                Ok(Ok(())) => Ok("message displayed".to_string()),
                Ok(Err(err)) => Err(err),
                Err(err) => Err(err.to_string()),
            }
        }
        AgentCommand::LockSession => {
            if !context.config.allow_admin_commands {
                Err("Management commands are disabled in this device's settings".into())
            } else {
                audit_issued("lock session");
                win::actions::lock_workstation().map(|()| "session locked".to_string())
            }
        }
        AgentCommand::Logoff => {
            if !context.config.allow_admin_commands {
                Err("Management commands are disabled in this device's settings".into())
            } else {
                audit_issued("user logoff");
                win::actions::logoff().map(|()| "the user is being logged off".to_string())
            }
        }
        AgentCommand::Shutdown { delay_secs } => {
            if !context.config.allow_admin_commands {
                Err("Management commands are disabled in this device's settings".into())
            } else {
                audit_issued("shut down the device");
                if delay_secs > 0 {
                    tokio::time::sleep(Duration::from_secs(delay_secs as u64)).await;
                }
                win::actions::shutdown().map(|()| "the device is shutting down".to_string())
            }
        }
        AgentCommand::Restart { delay_secs } => {
            if !context.config.allow_admin_commands {
                Err("Management commands are disabled in this device's settings".into())
            } else {
                audit_issued("restart the device");
                if delay_secs > 0 {
                    tokio::time::sleep(Duration::from_secs(delay_secs as u64)).await;
                }
                win::actions::restart().map(|()| "the device is restarting".to_string())
            }
        }
        AgentCommand::StartScreenWatch {
            max_width,
            fps,
            quality,
        } => {
            if !context.config.allow_screen_monitoring {
                Err("Screen viewing is disabled in this device's settings".into())
            } else {
                audit_issued("screen watch started");
                if let Some(previous) = watch.take() {
                    previous.stop();
                }
                let settings = netsupp_core::config::ThumbnailSettings {
                    max_width: max_width.max(120),
                    fps: fps.max(1),
                    quality: quality.clamp(20, 90),
                    min_interval_ms: context.config.thumbnail.min_interval_ms,
                };
                *watch = Some(ScreenWatch::start(sender.clone(), settings, context.clone()));
                // Transparency requirement: the student can always tell when the
                // teacher is watching.
                if context.config.activity_notifications {
                    let _ = tokio::task::spawn_blocking(|| {
                        win::actions::send_session_message(
                            "Screen viewing",
                            "This computer is now visible to the teacher.",
                            4,
                        )
                    })
                    .await;
                }
                let _ = context.audit.append(
                    "Console",
                    AuditAction::ScreenWatchStarted,
                    Some(&context.identity.device_id().to_hex()),
                    "screen watch started",
                );
                Ok("نمایش صفحه آغاز شد".to_string())
            }
        }
        AgentCommand::StopScreenWatch => {
            if let Some(previous) = watch.take() {
                previous.stop();
            }
            let _ = context.audit.append(
                "Console",
                AuditAction::ScreenWatchStopped,
                Some(&context.identity.device_id().to_hex()),
                "screen watch ended",
            );
            Ok("Screen viewing ended".to_string())
        }
        AgentCommand::ShowOverlay { title, body } => {
            audit_issued(&format!("Class lock: {title}"));
            crate::overlay::show(&title, &body);
            Ok("Full-screen overlay shown".to_string())
        }
        AgentCommand::DismissOverlay => {
            crate::overlay::dismiss();
            Ok("Full-screen overlay removed".to_string())
        }
        AgentCommand::MuteAudio { mute } => {
            audit_issued(if mute {
                "muting device audio"
            } else {
                "unmuting device audio"
            });
            match tokio::task::spawn_blocking(move || win::actions::set_system_mute(mute)).await {
                Ok(Ok(())) => Ok(if mute {
                    "Device audio muted".to_string()
                } else {
                    "Device audio unmuted".to_string()
                }),
                Ok(Err(err)) => Err(err),
                Err(err) => Err(err.to_string()),
            }
        }
        AgentCommand::AssignmentStart {
            run,
            title,
            language,
            seconds,
        } => {
            audit_issued(&format!(
                "class assignment started: run {run}, {language}, {seconds}s"
            ));
            crate::assignment::start(run, &title);
            Ok(format!("Assignment run {run} is open"))
        }
        AgentCommand::SetProcessPolicy {
            banned,
            issued_ms,
            signature,
        } => {
            // Phase 7C: a policy is only enforced when it carries the pinned
            // console's signature. An unsigned list is refused and audited, not
            // quietly applied — otherwise anything that can reach the session
            // could edit the list.
            let payload = netsupp_protocol::policy_payload(issued_ms, &banned);
            match context
                .trust
                .console_public_key()
                .map(|key| netsupp_security::verify_detached(&key, &payload, &signature))
                .unwrap_or(false)
            {
                true => {
                    apply_policy(context, sender, crate::policy::Mode::Deny, banned, issued_ms)
                        .await
                }
                false => {
                    let _ = context.audit.append(
                        "Console",
                        AuditAction::PolicyRejected,
                        Some(&context.identity.device_id().to_hex()),
                        &format!(
                            "issue {issued_ms}: signature missing or not from the enrolled console"
                        ),
                    );
                    Ok("Policy refused: the signature is not from the enrolled console".to_string())
                }
            }
        }
        AgentCommand::SetProcessPolicyV2 {
            mode,
            names,
            issued_ms,
            signature,
        } => {
            let payload = netsupp_protocol::policy_payload_v2(&mode, issued_ms, &names);
            match context
                .trust
                .console_public_key()
                .map(|key| netsupp_security::verify_detached(&key, &payload, &signature))
                .unwrap_or(false)
            {
                true => {
                    apply_policy(
                        context,
                        sender,
                        crate::policy::Mode::parse(&mode),
                        names,
                        issued_ms,
                    )
                    .await
                }
                false => {
                    let _ = context.audit.append(
                        "Console",
                        AuditAction::PolicyRejected,
                        Some(&context.identity.device_id().to_hex()),
                        &format!(
                            "issue {issued_ms}: signature missing or not from the enrolled console"
                        ),
                    );
                    Ok("Policy refused: the signature is not from the enrolled console".to_string())
                }
            }
        }
        AgentCommand::AssignmentStop { run } => {
            audit_issued(&format!("class assignment closed: run {run}"));
            crate::assignment::stop(run);
            Ok(format!("Assignment run {run} is closed"))
        }
        AgentCommand::CollectAssignments { folder } => {
            audit_issued(&format!("جمع‌آوری تکالیف: {folder}"));
            let root = context.config.data_dir.join("assignments");
            match tokio::task::spawn_blocking(move || crate::collect::collect(&root, &folder))
                .await
            {
                Ok(Ok(bundle)) => {
                    let name = bundle.name.clone();
                    let files = bundle.files;
                    let size = netsupp_core::persian::format_bytes_fa(bundle.bytes.len() as u64);
                    // The stream runs on its own clone of the sender so the
                    // message loop keeps answering heartbeats while 256 KiB
                    // chunks are in flight.
                    let sender = sender.clone();
                    let id = now_ms();
                    tokio::spawn(async move { send_bundle(sender, id, bundle).await });
                    Ok(format!("بستهٔ «{name}» با {files} فایل ({size}) برای معلم فرستاده شد"))
                }
                Ok(Err(reason)) => Err(reason),
                Err(err) => Err(format!("بسته‌بندی تکالیف ممکن نشد: {err}")),
            }
        }
    };

    let (ok, detail) = match outcome {
        Ok(detail) => (true, detail),
        Err(detail) => (false, detail),
    };
    let _ = context.audit.append(
        "Console",
        if ok {
            AuditAction::CommandSucceeded
        } else {
            AuditAction::CommandFailed
        },
        Some(&context.identity.device_id().to_hex()),
        &detail,
    );
    CommandResult { id, ok, detail }
}

/// Stream one collected bundle back to the console on the `Files` channel.
///
/// The agent pushes after the offer (the console accepts implicitly instead of
/// waiting for a round trip on a folder that already exists), chunks are 256 KiB
/// with a small pause so the console's writer keeps up, and a failed send stops
/// the stream: the console records the transfer as failed.
async fn send_bundle(sender: SessionSender, id: u64, bundle: collect::Bundle) {
    let digest = Sha256::digest(&bundle.bytes).to_vec();
    let offer = FileOffer {
        id,
        name: bundle.name.clone(),
        size: bundle.bytes.len() as u64,
        sha256: digest.clone(),
    };
    if sender.send(Message::FileOffer(offer)).await.is_err() {
        return;
    }
    let chunk_size = netsupp_core::files::FILE_CHUNK_SIZE as usize;
    for (index, data) in bundle.bytes.chunks(chunk_size).enumerate() {
        let chunk = FileChunk {
            id,
            index: index as u32,
            crc32: netsupp_core::files::crc32(data),
            data: data.to_vec(),
        };
        if sender.send(Message::FileChunk(chunk)).await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let _ = sender
        .send(Message::FileComplete(FileComplete { id, sha256: digest }))
        .await;
}

// ---------------------------------------------------------------------------
// Remote control (Phase 4)
// ---------------------------------------------------------------------------

/// Per-session control state. The mutex serialises injection so batches are
/// applied in the order they were received: `spawn_blocking` alone could reorder
/// two batches that arrive back to back.
struct ControlRuntime {
    active: bool,
    mode: ControlMode,
    started_at: Option<Instant>,
    ack_counter: u64,
    lock: tokio::sync::Mutex<()>,
}

impl Default for ControlRuntime {
    fn default() -> Self {
        Self {
            active: false,
            mode: ControlMode::View,
            started_at: None,
            ack_counter: 0,
            lock: tokio::sync::Mutex::new(()),
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

async fn apply_control_session(
    sender: &SessionSender,
    context: &AgentContext,
    control: &mut ControlRuntime,
    session: netsupp_protocol::ControlSession,
) {
    let device = context.identity.device_id().to_hex();
    if session.active {
        if !context.config.allow_remote_control {
            let _ = context.audit.append(
                "Console",
                AuditAction::ControlRejected,
                Some(&device),
                "Remote control is disabled in this device's settings",
            );
            let _ = sender
                .send(Message::Notice {
                    level: netsupp_protocol::NoticeLevel::Warning,
                    text: "Remote control is disabled on this device".into(),
                })
                .await;
            return;
        }
        if !control.active {
            control.started_at = Some(Instant::now());
        }
        control.active = true;
        control.mode = session.mode;
        control.ack_counter = 0;
        win::input::post_layout_to_foreground(session.layout_hkl);
        let _ = context.audit.append(
            "Console",
            AuditAction::ControlStarted,
            Some(&device),
            &format!("{} — layout 0x{:08X}", session.mode.label_fa(), session.layout_hkl),
        );
        tracing::info!(mode = session.mode.as_str(), "control session started");
    } else {
        if control.active {
            let seconds = control.started_at.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            // Release everything the teacher may have left held before reporting
            // the session closed.
            let guard = control.lock.lock().await;
            let _ = tokio::task::spawn_blocking(win::input::release_all).await;
            drop(guard);
            let _ = context.audit.append(
                "Console",
                AuditAction::ControlStopped,
                Some(&device),
                &format!("{} — {seconds} s", control.mode.label_fa()),
            );
        }
        control.active = false;
        control.mode = ControlMode::View;
        control.started_at = None;
    }
}

async fn apply_input_batch(
    context: &AgentContext,
    control: &mut ControlRuntime,
    batch: InputBatch,
) -> InputAck {
    let ts_ms = now_ms();
    if !control.active || control.mode == ControlMode::View {
        return InputAck {
            seq: batch.seq,
            applied: 0,
            ts_ms,
            error: Some("No control session is active".into()),
        };
    }
    if batch.events.len() > 256 {
        return InputAck {
            seq: batch.seq,
            applied: 0,
            ts_ms,
            error: Some("That input batch is too large".into()),
        };
    }
    if context.config.input_test_mode {
        // Automated end-to-end tests exercise the whole pipeline without moving
        // the real cursor or typing into an application on this computer.
        return InputAck {
            seq: batch.seq,
            applied: batch.events.len().min(u16::MAX as usize) as u16,
            ts_ms,
            error: None,
        };
    }

    let events = batch.events;
    let guard = control.lock.lock().await;
    let report = tokio::task::spawn_blocking(move || win::input::inject(&events)).await;
    drop(guard);
    match report {
        Ok(report) => {
            if let Some(error) = &report.error {
                tracing::warn!(%error, "input injection failed");
            }
            InputAck {
                seq: batch.seq,
                applied: report.applied,
                ts_ms,
                error: report.error,
            }
        }
        Err(err) => InputAck {
            seq: batch.seq,
            applied: 0,
            ts_ms,
            error: Some(err.to_string()),
        },
    }
}

/// Background thumbnail pump for one session.
struct ScreenWatch {
    stop: Arc<AtomicBool>,
    handle: tokio::task::JoinHandle<()>,
}

impl ScreenWatch {
    fn start(
        sender: netsupp_network::session::SessionSender,
        settings: netsupp_core::config::ThumbnailSettings,
        context: AgentContext,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = tokio::spawn(async move {
            let mut seq = 0u32;
            let mut failures = 0u32;
            // Desktop Duplication can sustain a far higher rate than a GDI
            // resample of the whole desktop, so the requested rate is honoured
            // only while the accelerated backend is the one running. On GDI the
            // rate is held at 6 fps, which is what a lab machine can pay for.
            let mut accelerated = false;
            while !flag.load(Ordering::Relaxed) {
                let rate = settings.fps.max(1).min(if accelerated { 15 } else { 6 });
                let interval =
                    Duration::from_millis((1000u64 / rate as u64).max(settings.min_interval_ms));
                let width = settings.max_width;
                let quality = settings.quality;
                let shot =
                    tokio::task::spawn_blocking(move || win::capture_primary_thumbnail(width, quality))
                        .await;
                match shot {
                    Ok(Ok(thumb)) => {
                        failures = 0;
                        accelerated = thumb.backend == "dxgi";
                        seq = seq.wrapping_add(1);
                        let frame = ScreenFrame {
                            seq,
                            width: thumb.width as u16,
                            height: thumb.height as u16,
                            captured_ms: thumb.captured_ms,
                            jpeg: thumb.jpeg,
                            backend: thumb.backend.to_string(),
                        };
                        if !sender.send_droppable(Message::ScreenFrame(frame)) {
                            // The link is saturated; skipping is correct.
                            tracing::trace!("frame dropped");
                        }
                    }
                    Ok(Err(err)) => {
                        failures += 1;
                        warn!(%err, "could not capture the screen");
                        if failures >= 10 {
                            let _ = context.audit.append(
                                "Agent",
                                AuditAction::ScreenWatchStopped,
                                None,
                                &format!("Stopped watching after repeated errors: {err}"),
                            );
                            break;
                        }
                    }
                    Err(err) => {
                        warn!(%err, "capture task failed");
                        break;
                    }
                }
                tokio::time::sleep(interval).await;
            }
        });
        Self { stop, handle }
    }

    fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
        self.handle.abort();
    }
}

