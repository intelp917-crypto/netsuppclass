//! Teacher console.
//!
//! A single native window (WebView2) over a loopback HTTP API, with discovery,
//! session management, SQLite persistence and the audit trail running in a
//! two-thread Tokio runtime.
//!
//! Why a webview for the UI: correct Persian shaping and bidirectional layout
//! require a real text stack (HarfBuzz-class shaping, bidi reordering, proper
//! RTL forms). The native Rust GUI crates that fit in a 20 MB binary do not do
//! that reliably, and an English-shaped Persian UI would fail the product's core
//! requirement. WebView2 is already present on every supported Windows 10/11
//! build and is not bundled by us, so the console still ships as a ~10 MB binary
//! with no Electron runtime. The same HTML also serves a headless mode for
//! development and for lab machines where the teacher uses a browser.

// A GUI process: double-clicking the desktop shortcut must never open a black
// command window behind the console. A terminal that starts the program still
// gets its output because `attach_parent_console()` re-attaches the handles.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod broadcast;
mod collect;
mod lesson;
mod readiness;
mod native;
mod snapshot;
mod state;
mod trust;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use netsupp_audit::{AuditAction, AuditLog};
use netsupp_core::config::{ConsoleConfig, DEFAULT_AGENT_SESSION_PORT};
use netsupp_core::DeviceId;
use netsupp_discovery::{CollectorConfig, spawn_collector};
use netsupp_security::keystore::{DpapiScope, Keystore};
use netsupp_storage::Store;
use state::{AppState, Inner};
use tokio::sync::mpsc;
use tracing::{error, info};

use crate::trust::ConsoleTrust;

/// Title of the console window. Starting the program twice focuses this window
/// instead of failing to bind the local port and disappearing.
pub const WINDOW_TITLE: &str = "نتساپ کلاس — مدیریت کلاس رایانه";

#[derive(Parser)]
#[command(
    name = "netsupp-console",
    about = "کنسول نتساپ کلاس — مدیریت کلاس رایانه",
    version
)]
struct Cli {
    /// Path of the console data folder
    #[arg(long)]
    config: Option<PathBuf>,
    /// Run without the native window (local server only, for development)
    #[arg(long)]
    headless: bool,
    /// Draw the native GPUI window instead of the Persian dashboard
    /// (fallback for a machine with no WebView2 runtime)
    #[arg(long)]
    native: bool,
    /// Window smoke test: open the native window and close it after this many milliseconds
    #[arg(long, hide = true)]
    smoke_ms: Option<u64>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the console (the default)
    Run,
    /// Print the compatibility and capabilities report for this computer
    Diagnostics,
    /// Print the current enrollment code
    Code,
    /// Issue a new enrollment code
    RotateCode,
}

fn main() -> anyhow::Result<()> {
    netsupp_windows_compat::attach_parent_console();
    netsupp_windows_compat::init_process_dpi_awareness();
    let cli = Cli::parse();
    let data_dir = cli
        .config
        .clone()
        .unwrap_or_else(netsupp_core::config::default_console_data_dir);
    let config_path = ConsoleConfig::config_path(&data_dir);
    let mut config = ConsoleConfig::load_or_default(&config_path)?;
    // `--config` wins over whatever path was persisted in console.json, so a test
    // or portable deployment cannot accidentally write into the default profile.
    config.data_dir = data_dir.clone();

    match cli.command.unwrap_or(Command::Run) {
        Command::Run => run(config, config_path, cli.headless, cli.native, cli.smoke_ms),
        Command::Diagnostics => diagnostics(),
        Command::Code => {
            let store = Arc::new(Store::open(config.data_dir.join("console.db"))?);
            let trust = ConsoleTrust::load(store);
            match trust.current_code() {
                Some(code) => println!("Current class code: {code}"),
                None => println!("New device registration is disabled."),
            }
            Ok(())
        }
        Command::RotateCode => {
            let store = Arc::new(Store::open(config.data_dir.join("console.db"))?);
            let trust = ConsoleTrust::load(store);
            println!("New class code: {}", trust.rotate_code());
            Ok(())
        }
    }
}

fn init_logging(config: &ConsoleConfig) -> anyhow::Result<()> {
    use tracing_subscriber::EnvFilter;
    std::fs::create_dir_all(&config.data_dir)?;
    let log_path = config.data_dir.join("console.log");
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
    info!(path = %log_path.display(), "console logging started");
    Ok(())
}

fn diagnostics() -> anyhow::Result<()> {
    let caps = netsupp_windows_compat::detect();
    let report = serde_json::json!({
        "about": netsupp_core::version::AboutInfo::official(),
        "os": caps.os,
        "profile": caps.profile.as_str(),
        "capture_chain": caps.capture_chain.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "capabilities": caps.capability_strings(),
        "hardware_encode": caps.hardware_encode,
        "driver_loaded": caps.driver_loaded,
        "service": format!("{:?}", netsupp_windows_compat::service::status()),
        "interfaces": netsupp_discovery::list_interfaces().iter().map(|i| serde_json::json!({
            "name": i.name,
            "ipv4": i.ipv4.iter().map(|ip| ip.to_string()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn run(
    config: ConsoleConfig,
    config_path: PathBuf,
    headless: bool,
    native: bool,
    smoke_ms: Option<u64>,
) -> anyhow::Result<()> {
    init_logging(&config)?;
    std::fs::create_dir_all(&config.data_dir)?;
    if !config_path.exists() {
        config.save(&config_path)?;
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;

    let (state, url) = match runtime.block_on(bootstrap(config.clone(), &config_path)) {
        Ok(result) => result,
        Err(err) => {
            // Most often this is the port already belonging to a running console.
            if !headless && netsupp_windows_compat::summon_window(WINDOW_TITLE) {
                return Ok(());
            }
            if !headless {
                let log = config.data_dir.join("console.log");
                netsupp_windows_compat::message_box(
                    "نتساپ کلاس — خطای اجرا",
                    &format!(
                        "کنسول معلم اجرا نشد.

{err}

گزارش کامل: {}",
                        log.display()
                    ),
                );
            }
            return Err(err);
        }
    };
    println!("Teacher console running at {url}");

    if !headless && config.native_window {
        // The Persian dashboard comes first: WebView2 renders the console page,
        // the only surface in this product with guaranteed Persian shaping
        // (letter joins, ZWNJ, bidirectional layout). `--native` draws the GPUI
        // window instead, for a machine with no WebView2 runtime, and a failed
        // WebView2 start falls back to it automatically. The window smoke test
        // still opens the native window, which is what it was written for.
        let mut opened = false;
        if !native && smoke_ms.is_none() {
            match open_window(url.clone(), runtime, state.clone()) {
                Ok(()) => opened = true,
                Err(err) => {
                    info!(%err, "the dashboard window did not open; trying the native window");
                }
            }
        }
        if !opened {
            let port = config.http_port;
            let data_dir = config.data_dir.clone();
            opened = native::run(state.clone(), port, data_dir, smoke_ms).is_ok();
        }
        if !opened {
            state.shutdown.store(true, Ordering::Relaxed);
            let log = config.data_dir.join("console.log");
            netsupp_windows_compat::message_box(
                "نتساپ کلاس — خطای پنجره",
                &format!(
                    "پنجرهٔ کنسول باز نشد.

گزارش کامل: {}

این نشانی را در مرورگر باز کنید:
{url}",
                    log.display()
                ),
            );
            return Err(anyhow::anyhow!("the console window did not open"));
        }
        state.shutdown.store(true, Ordering::Relaxed);
        Ok(())
    } else {
        runtime.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
            state.shutdown.store(true, Ordering::Relaxed);
        });
        Ok(())
    }
}

async fn bootstrap(
    config: ConsoleConfig,
    config_path: &std::path::Path,
) -> anyhow::Result<(AppState, String)> {
    let store = Arc::new(Store::open(config.data_dir.join("console.db"))?);
    let keystore = Keystore::new(&config.data_dir, DpapiScope::User);
    let identity = keystore.load_or_create()?;
    let trust = Arc::new(ConsoleTrust::load(store.clone()));
    let audit = Arc::new(AuditLog::open(config.data_dir.join("audit.jsonl"))?);
    let caps = netsupp_windows_compat::detect();

    audit.append(
        "Teacher",
        AuditAction::ConsoleStarted,
        Some(&identity.device_id().to_hex()),
        &format!(
            "نسخهٔ {} — سازگاری {} — مسیر {}",
            env!("CARGO_PKG_VERSION"),
            caps.profile.as_str(),
            config_path.display()
        ),
    )?;

    let state = Arc::new(Inner::new(
        config.clone(),
        identity,
        store.clone(),
        trust,
        audit.clone(),
        caps,
    ));

    // Queued file deliveries are kicked from synchronous code (transfer finish,
    // disconnect) that only has `&Inner`; this worker owns the Arc needed to
    // start the next transfer.
    if let Some(mut deliveries) = state.take_delivery_rx() {
        let delivery_state = state.clone();
        tokio::spawn(async move {
            while let Some(device) = deliveries.recv().await {
                delivery_state.deliver_next(device);
            }
        });
    }

    // --- discovery ------------------------------------------------------
    if config.discovery.enabled {
        let (tx, mut rx) = mpsc::channel(256);
        let collector = CollectorConfig {
            listen_port: config.discovery.port,
            probe_port: DEFAULT_AGENT_SESSION_PORT,
            probe_interval: Duration::from_secs(config.discovery.probe_interval_secs.max(2)),
            offline_after: Duration::from_secs(config.discovery.offline_after_secs.max(10)),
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
                .filter_map(|e| {
                    netsupp_discovery::parse_discovery_endpoint(
                        e,
                        netsupp_core::config::DEFAULT_DISCOVERY_PORT,
                    )
                })
                .collect(),
        };
        match spawn_collector(collector, tx) {
            Ok(_handle) => {
                state.discovery_running.store(true, Ordering::Relaxed);
                let sink = state.clone();
                tokio::spawn(async move {
                    while let Some(event) = rx.recv().await {
                        sink.handle_peer_event(event);
                    }
                });
                info!("automatic network discovery enabled");
            }
            Err(err) => {
                error!(%err, "automatic network discovery failed; manual connect is required");
                state.toast(
                    state::ToastLevel::Warning,
                    "Automatic discovery is unavailable; the discovery port may be in use",
                );
            }
        }
    }

    // --- reconnect known, authorised devices ----------------------------
    for record in store.devices().unwrap_or_default() {
        if record.authorized && !record.blocked {
            if let Ok(id) = DeviceId::from_hex(&record.device_id) {
                state.spawn_connector(id);
            }
        }
    }

    // --- periodic snapshot (time-based fields: "3 minutes ago", uptime) --
    {
        let ticker = state.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            interval.tick().await;
            loop {
                interval.tick().await;
                if ticker.shutdown.load(Ordering::Relaxed) {
                    return;
                }
                ticker.tick_session();
                ticker.broadcast_snapshot();
            }
        });
    }

    // --- HTTP server (loopback only) ------------------------------------
    let app = api::router(state.clone())
        .layer(axum::middleware::from_fn(api::guard_origin));
    let bind = SocketAddr::from(([127, 0, 0, 1], config.http_port));
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .with_context(|| format!("Could not listen on {bind} (is the port in use?)"))?;
    let url = format!("http://127.0.0.1:{}", config.http_port);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            error!(%err, "local server stopped");
        }
    });

    state.toast(
        state::ToastLevel::Info,
        netsupp_localization::ui::DISCOVERY_ACTIVE,
    );

    Ok((state, url))
}

/// Open the native WebView2 window on the main thread. The Tokio runtime stays
/// alive (owned by the caller) so discovery and sessions keep running.
fn open_window(url: String, _runtime: tokio::runtime::Runtime, state: AppState) -> anyhow::Result<()> {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::window::WindowBuilder;

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(WINDOW_TITLE)
        .with_inner_size(LogicalSize::new(1380.0, 880.0))
        .with_min_inner_size(LogicalSize::new(1024.0, 640.0))
        .build(&event_loop)
        .context("Could not create the window")?;

    let webview = wry::WebViewBuilder::new()
        .with_url(url)
        .with_background_color((11, 16, 22, 255))
        .build(&window)
        .context("Could not create the web view")?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                state.shutdown.store(true, Ordering::Relaxed);
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
        let _ = &webview;
    });
}
