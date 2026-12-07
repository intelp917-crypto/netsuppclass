//! NetSupp 2.0 — one program for the teacher's console and the student's agent.
//!
//! The program is a GUI-subsystem executable, so a double-clicked shortcut
//! never opens a command window behind it; starting it from a terminal still
//! shows its output because it attaches to that console first.
//!
//! This milestone (M2) is the classroom: a teacher's console generates the
//! announces itself on loopback, accepts one student and keeps
//! the device in SQLite; the student's agent announces itself, joins with
//! the code once and reconnects without it afterwards. The window (M1) draws
//! the first screen; the console window (M3), the tray (M4) and the MSI (M5)
//! come later, and the firewall rule for the real local network is a
//! milestone of its own.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use netsupp_audit::AuditTrail;
use netsupp_core::config::{Role, Settings, default_data_dir};
use netsupp_core::version::AboutInfo;
use netsupp_store::{Attendance, Devices, SqliteStore};
use netsupp_win::attach_parent_console;
use tracing::{info, warn};

mod agent;
mod cleanup;
mod incoming;
mod logging;
mod pid;
mod reader;
mod report;
mod requests;
mod screen_view;

#[derive(Parser)]
#[command(
    name = "netsupp",
    version,
    about = "NetSupp Classroom 2.0 — classroom management for Windows teaching labs"
)]
struct Cli {
    /// The data folder: settings, the log and the database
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
    /// Run the teacher's console here
    Teacher {
        /// Listen on this address instead of loopback, for a classroom on the network
        #[arg(long)]
        bind: Option<String>,
    },
    /// Run the student's agent here; it finds the teacher by itself
    Student,
    /// Set this computer's role without the window; the installer calls it
    Setup {
        /// teacher or student
        #[arg(long)]
        role: String,
        /// The room or lab this computer sits in
        #[arg(long)]
        room: Option<String>,
    },
    /// Put the agent in the login list, or take it out again
    Autostart {
        /// Remove the entry instead of adding it
        #[arg(long)]
        off: bool,
        /// The login list of every user (needs an administrator)
        #[arg(long)]
        machine: bool,
    },
    /// Print the devices the console remembers
    Devices,
    /// Approve a computer that is waiting at the class door; with no id,
    /// approve every waiting computer
    Approve {
        /// The device id from the console's waiting list
        device: Option<String>,
    },
    /// Empty the data folder of this computer (what `REMOVEDATA=1` asks an
    /// uninstall to do)
    Cleanup,
    /// Print the class sessions, and optionally write them as a CSV
    Attendance {
        /// How many days back to count
        #[arg(long, default_value_t = 1)]
        days: u32,
        /// Write the same rows to this CSV file
        #[arg(long)]
        csv: Option<PathBuf>,
    },
}

fn main() -> anyhow::Result<()> {
    attach_parent_console();
    let cli = Cli::parse();

    let data_dir = cli.data_dir.clone().unwrap_or_else(default_data_dir);
    // `cleanup` is about a folder that may not exist yet: an uninstall asks for
    // it, and creating the folder to empty it would leave one behind.
    if !matches!(cli.command, Some(Command::Cleanup)) {
        std::fs::create_dir_all(&data_dir)
            .with_context(|| format!("could not create the data folder {}", data_dir.display()))?;
    }

    let path = Settings::path_in(&data_dir);
    let mut settings = Settings::load_or_default(&path)?;
    settings.data_dir = data_dir;

    match cli.command.unwrap_or(Command::Run) {
        Command::Doctor => {
            doctor(&settings);
            Ok(())
        }
        Command::Run => run(&settings, &path),
        Command::Teacher { bind } => teacher(&mut settings, bind),
        Command::Student => agent::run(&mut settings),
        Command::Devices => devices(&settings),
        Command::Setup { role, room } => setup(&mut settings, &path, &role, room),
        Command::Autostart { off, machine } => autostart(off, machine),
        Command::Cleanup => cleanup(&settings),
        Command::Approve { device } => approve(&settings, device.as_deref()),
        Command::Attendance { days, csv } => attendance(&settings, days, csv),
    }
}

fn cleanup(settings: &Settings) -> anyhow::Result<()> {
    let removed = cleanup::remove(&settings.data_dir).with_context(|| {
        format!(
            "the data folder {} could not be cleaned",
            settings.data_dir.display()
        )
    })?;
    println!(
        "removed {} file(s) and {} folder(s) from {}",
        removed.files,
        removed.folders,
        settings.data_dir.display()
    );
    if removed.folder_gone {
        println!("the data folder is gone");
    } else {
        println!("the data folder holds something this program did not write; it stayed");
    }
    Ok(())
}

fn setup(
    settings: &mut Settings,
    path: &std::path::Path,
    role: &str,
    room: Option<String>,
) -> anyhow::Result<()> {
    netsupp_core::setup::apply(settings, role, room.as_deref())
        .with_context(|| format!("`{role}` is not a role this program can be"))?;
    settings
        .save_to(path)
        .with_context(|| format!("could not write {}", path.display()))?;
    let chosen = settings.role.unwrap_or(Role::Teacher);
    println!(
        "this computer is set up as {} ({})",
        chosen.as_str(),
        chosen.fa()
    );
    Ok(())
}

fn autostart(off: bool, machine: bool) -> anyhow::Result<()> {
    if off {
        netsupp_win::autostart::disable(machine).context("the login entry could not be removed")?;
        println!("the agent no longer starts at login");
    } else {
        netsupp_win::autostart::enable(machine).context("the login entry could not be written")?;
        println!("the agent starts at login");
    }
    Ok(())
}

fn teacher(settings: &mut Settings, bind: Option<String>) -> anyhow::Result<()> {
    if let Some(bind) = bind {
        settings.listen_address = Some(bind);
        settings
            .save()
            .context("the address the console listens on could not be saved")?;
    }
    let handle = netsupp_classroom::start(settings)?;
    println!("the class is open on port {}", handle.control_port);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

fn devices(settings: &Settings) -> anyhow::Result<()> {
    let store = SqliteStore::open(&settings.data_dir.join("console.db"))
        .context("the console database could not be opened")?;
    let devices = store.devices()?;
    if devices.is_empty() {
        println!("no devices yet");
    }
    for device in devices {
        println!(
            "{} {} {} {}",
            device.device_id,
            device.role,
            if device.authorized {
                "authorized"
            } else {
                "not authorized"
            },
            device.last_seen_ms
        );
    }
    Ok(())
}

/// A teacher can approve from the console window; this is the same decision
/// from a script or a support session, before the next hello arrives.
fn approve(settings: &Settings, device: Option<&str>) -> anyhow::Result<()> {
    let store = SqliteStore::open(&settings.data_dir.join("console.db"))?;
    let waiting: Vec<String> = match device {
        Some(id) => {
            if store.device(id)?.is_none() {
                anyhow::bail!("device {id} is not known");
            }
            vec![id.to_string()]
        }
        None => store
            .devices()?
            .into_iter()
            .filter(|record| !record.authorized)
            .map(|record| record.device_id)
            .collect(),
    };
    if waiting.is_empty() {
        anyhow::bail!("no device is waiting for approval");
    }
    for id in &waiting {
        store.set_authorized(id, true)?;
        println!("approved {id}");
    }
    Ok(())
}

fn attendance(settings: &Settings, days: u32, csv_path: Option<PathBuf>) -> anyhow::Result<()> {
    let store = SqliteStore::open(&settings.data_dir.join("console.db"))
        .context("the console database could not be opened")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0);
    let since = now - i64::from(days.max(1)) * 24 * 60 * 60 * 1000;
    let sessions = store.sessions_all(since)?;
    if sessions.is_empty() {
        println!("no sessions in the last {} day(s)", days.max(1));
    }
    for session in &sessions {
        let left = session
            .left_ms
            .map(|left| left.to_string())
            .unwrap_or_else(|| "open".to_string());
        println!(
            "{} {} joined_ms={} left_ms={} minutes={}",
            session.device_id,
            session.name,
            session.joined_ms,
            left,
            session.minutes(now)
        );
    }
    let reports = report::summarize(&sessions, now);
    let total_sessions: usize = reports.iter().map(|report| report.sessions).sum();
    let total_minutes: i64 = reports.iter().map(|report| report.minutes).sum();
    println!(
        "{} device(s), {} session(s), {} minute(s) in the last {} day(s)",
        reports.len(),
        total_sessions,
        total_minutes,
        days.max(1)
    );
    if let Some(path) = csv_path {
        let text = report::csv(&reports);
        std::fs::write(&path, text)
            .with_context(|| format!("the report could not be written to {}", path.display()))?;
        println!("wrote {} ({} device(s))", path.display(), reports.len());
    }
    Ok(())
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
    println!("Enrolled: {}", if settings.enrolled { "yes" } else { "no" });
    println!("Interface: Persian right-to-left (M1)");
    println!("Installer: MSI (M5)");
    let audit_path = settings.data_dir.join("audit.jsonl");
    if audit_path.exists() {
        match netsupp_audit::AuditFile::open(&audit_path) {
            Ok(audit) => match audit.verify() {
                Ok(entries) => println!("Audit trail: intact ({entries} entries)"),
                Err(err) => println!("Audit trail: BROKEN: {err}"),
            },
            Err(err) => println!("Audit trail: BROKEN: {err}"),
        }
    } else {
        println!("Audit trail: none yet");
    }
    println!("Institute: {}", about.institute_fa);
}

fn run(settings: &Settings, path: &std::path::Path) -> anyhow::Result<()> {
    logging::init(&settings.data_dir, "netsupp.log")?;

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

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_is_the_crate_version() {
        assert_eq!(netsupp_core::version::VERSION, env!("CARGO_PKG_VERSION"));
    }
}
