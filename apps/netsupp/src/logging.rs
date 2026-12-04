//! One log file per process, so the console and the agent on one machine
//! never write into each other's log.

use std::path::Path;

use anyhow::Context;
use tracing_subscriber::EnvFilter;

pub fn init(data_dir: &Path, file: &str) -> anyhow::Result<()> {
    let log_path = data_dir.join(file);
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("could not open {}", log_path.display()))?;
    let filter = EnvFilter::try_from_env("NETSUPP_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::sync::Mutex::new(log))
        .with_ansi(false)
        .with_target(false)
        .init();
    tracing::info!(path = %log_path.display(), "log opened");
    Ok(())
}
