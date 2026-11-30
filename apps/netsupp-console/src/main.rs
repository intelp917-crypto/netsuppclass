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

mod api;
mod broadcast;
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

#[derive(Parser)]
#[command(
    name = "netsupp-console",
    about = "کنسول استاد نت‌ساپ — سامانه مدیریت کلاس درس",
    version
)]
struct Cli {
    /// مسیر پوشه داده کنسول
    #[arg(long)]
    config: Option<PathBuf>,
    /// اجرا بدون پنجره بومی (فقط سرور محلی، مناسب توسعه)
    #[arg(long)]
    headless: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// اجرای کنسول (حالت پیش‌فرض)
    Run,
    /// نمایش گزارش سازگاری و امکانات این رایانه
    Diagnostics,
    /// نمایش کد ثبت فعلی
    Code,
    /// صدور کد ثبت جدید
    RotateCode,
}

fn main() -> anyhow::Result<()> {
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
        Command::Run => run(config, config_path, cli.headless),
        Command::Diagnostics => diagnostics(),
        Command::Code => {
            let store = Arc::new(Store::open(config.data_dir.join("console.db"))?);
            let trust = ConsoleTrust::load(store);
            match trust.current_code() {
                Some(code) => println!("کد ثبت فعلی: {code}"),
                None => println!("ثبت دستگاه جدید غیرفعال است."),
            }
            Ok(())
        }
        Command::RotateCode => {
            let store = Arc::new(Store::open(config.data_dir.join("console.db"))?);
            let trust = ConsoleTrust::load(store);
            println!("کد ثبت جدید: {}", trust.rotate_code());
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
    info!(path = %log_path.display(), "گزارش‌گیری کنسول آغاز شد");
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

fn run(config: ConsoleConfig, config_path: PathBuf, headless: bool) -> anyhow::Result<()> {
    init_logging(&config)?;
    std::fs::create_dir_all(&config.data_dir)?;
    if !config_path.exists() {
        config.save(&config_path)?;
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;

    let (state, url) = runtime.block_on(bootstrap(config.clone(), &config_path))?;
    println!("کنسول استاد در حال اجراست: {url}");

    if !headless && config.native_window {
        open_window(url, runtime, state)?;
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
        "استاد",
        AuditAction::ConsoleStarted,
        Some(&identity.device_id().to_hex()),
        &format!(
            "نسخه {} — سازگاری {} — مسیر {}",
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
                info!("کشف خودکار شبکه فعال شد");
            }
            Err(err) => {
                error!(%err, "کشف خودکار شبکه فعال نشد؛ اتصال دستی لازم است");
                state.toast(
                    state::ToastLevel::Warning,
                    "کشف خودکار شبکه فعال نشد؛ پورت کشف ممکن است اشغال باشد",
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
        .with_context(|| format!("شنود روی {bind} ناموفق بود (پورت اشغال است؟)"))?;
    let url = format!("http://127.0.0.1:{}", config.http_port);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            error!(%err, "سرور محلی متوقف شد");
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
        .with_title("نت‌ساپ کلاس — سامانه مدیریت کلاس درس")
        .with_inner_size(LogicalSize::new(1380.0, 880.0))
        .with_min_inner_size(LogicalSize::new(1024.0, 640.0))
        .build(&event_loop)
        .context("ایجاد پنجره ناموفق بود")?;

    let webview = wry::WebViewBuilder::new()
        .with_url(url)
        .with_background_color((11, 16, 22, 255))
        .build(&window)
        .context("ایجاد نمای وب ناموفق بود")?;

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
