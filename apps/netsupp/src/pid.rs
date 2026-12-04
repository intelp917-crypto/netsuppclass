//! The process id next to the data it owns, so a script or the tray can stop
//! exactly the process that started here instead of guessing at it.
//!
//! `$!` in a shell is not always the program's own id (a wrapper or a
//! subshell can hold it), and a test that kills the wrong id leaves the
//! program running; the program writes the id that actually owns the ports.

use std::path::Path;

pub const PID_FILE: &str = "netsupp.pid";

pub fn write(data_dir: &Path) -> std::io::Result<()> {
    std::fs::write(data_dir.join(PID_FILE), std::process::id().to_string())
}
