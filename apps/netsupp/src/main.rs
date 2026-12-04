//! NetSupp 2.0 — one program for the teacher's console and the student's agent.
//!
//! The program is a GUI-subsystem executable, so a double-clicked shortcut
//! never opens a command window behind it; starting it from a terminal still
//! shows its output because it attaches to that console first.
//!
//! This milestone (M0) is the skeleton: it reads or writes `settings.json`,
//! records one audit entry and reports where everything lives. The Persian
//! right-to-left interface arrives in M1, the classroom itself in M2, and the
//! MSI installer in M5.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::{Parser, Subcommand};
use netsupp_audit::AuditTrail;
use netsupp_core::config::{default_data_dir, Role, Settings};
use netsupp_core::version::{AboutInfo, BUILD_NUMBER};
use netsupp_win::attach_parent_console;
use tracing::{info, warn};

#[derive(Parser)]
#[command(
    name = "netsupp",
    version,
    about = "NetSupp Classroom 2.0 — classroom management for Windows teaching labs"
)]
struct Cli {
    /// The data folder: settings, the log and later the database
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Start the program (the default)
    Run,
    /// Print the version, the build number and where the data lives
    Doctor,
}

fn main() -> anyhow::Result<()> {
    attach_parent_console();
    let cli = Cli::parse();

    let data_dir = cli.data_dir.clone().unwrap_or_else(default_data_dir);
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("could not create the data folder {}", data_dir.display()))?;

    let path = Settings::path_in(&data_dir);
    let mut settings = Settings::load_or_default(&path)?;
    settings.data_dir = data_dir;

    match cli.command.unwrap_or(Command::Run) {
        Command::Doctor => {
            doctor(&settings);
            Ok(())
        }
        Command::Run => run(&settings, &path),
    }
}

fn doctor(settings: &Settings) {
    let about = AboutInfo::official();
    println!("NetSupp {}", about.version);
    println!("Build: {}", about.build);
    println!("Data folder: {}", settings.data_dir.display());
    match settings.role {
        Some(role) => println!("Role: {} ({})", role.as_str(), role.fa()),
        None => println!("Role: not chosen yet"),
    }
    println!(
        "Class code: {}",
        if settings.class_code.is_some() {
            "saved"
        } else {
            "not enrolled"
        }
    );
    println!("Interface: Persian right-to-left (M1)");
    println!("Installer: MSI (M5)");
    println!("Institute: {}", about.institute_fa);
}

fn run(settings: &Settings, path: &Path) -> anyhow::Result<()> {
    init_logging(&settings.data_dir)?;

    if !path.exists() {
        settings
            .save_to(path)
            .with_context(|| format!("could not write {}", path.display()))?;
        info!(path = %path.display(), "the first run wrote its settings");
    }

    let about = AboutInfo::official();
    let mut trail = AuditTrail::new();
    trail.append_at(
        settings.role.map(Role::as_str).unwrap_or("program"),
        "started",
        &format!("{} ({})", about.version, about.build),
        netsupp_audit::now_ms(),
    );
    match trail.verify() {
        Ok(entries) => info!(entries, "the audit chain is intact"),
        Err(err) => warn!(%err, "the audit chain is broken"),
    }

    println!("NetSupp {} ({})", about.version, about.build);
    println!("Data folder: {}", settings.data_dir.display());
    match settings.role {
        Some(role) => println!("Role: {} ({})", role.as_str(), role.fa()),
        None => println!("Role: the first screen asks for it in milestone M1"),
    }
    println!("Interface: the Persian right-to-left console is built in milestone M1.");
    println!("Installer: the MSI is built in milestone M5.");
    Ok(())
}

fn init_logging(data_dir: &Path) -> anyhow::Result<()> {
    use tracing_subscriber::EnvFilter;

    let log_path = data_dir.join("netsupp.log");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    let filter = EnvFilter::try_from_env("NETSUPP_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    // One subscriber per process: a second `init` here would be a bug, so the
    // function is only called once, from `run`.
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::sync::Mutex::new(file))
        .with_ansi(false)
        .with_target(false)
        .init();
    info!(path = %log_path.display(), build = BUILD_NUMBER, "program started");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_is_the_crate_version() {
        assert_eq!(netsupp_core::version::VERSION, env!("CARGO_PKG_VERSION"));
    }
}
