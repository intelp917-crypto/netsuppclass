//! Install and uninstall logic, with no PowerShell and no console window.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::sys;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PUBLISHER: &str = "National University of Skills";
pub const DATA_DIR_NAME: &str = "NetSupp";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Teacher,
    Student,
}

impl Role {
    pub fn is_student(self) -> bool {
        matches!(self, Role::Student)
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Teacher => "Teacher console",
            Role::Student => "Student agent",
        }
    }
}

pub struct InstallRequest {
    pub role: Role,
    pub code: String,
    pub install_dir: PathBuf,
    pub payload_dir: PathBuf,
}

pub struct UninstallRequest {
    pub install_dir: PathBuf,
    pub purge_data: bool,
}

pub fn data_dir() -> PathBuf {
    sys::program_data().join(DATA_DIR_NAME)
}

pub fn normalize_code(code: &str) -> Result<String, String> {
    let trimmed = code.trim();
    let valid = trimmed.len() == 6 && trimmed.chars().all(|c| c.is_ascii_alphanumeric());
    if !valid {
        return Err("The class code must be exactly six letters or digits.".to_string());
    }
    Ok(trimmed.to_ascii_uppercase())
}

fn copy_payload(payload_dir: &Path, install_dir: &Path, name: &str) -> Result<PathBuf, String> {
    let source = payload_dir.join(name);
    if !source.is_file() {
        return Err(format!(
            "A file needed for installation is missing: {}
The package is incomplete; extract the ZIP again.",
            source.display()
        ));
    }
    fs::copy(&source, install_dir.join(name))
        .map_err(|err| format!("Could not copy \"{name}\" into the install folder: {err}"))?;
    Ok(install_dir.join(name))
}

fn existing_config(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

fn write_agent_config(data_dir: &Path, code: &str) -> Result<(), String> {
    let config_path = data_dir.join("agent.json");
    let existing = existing_config(&config_path);

    let mut config = Map::new();
    let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "computer".to_string());
    let device_name = existing
        .as_ref()
        .and_then(|v| v.get("device_name"))
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&computer)
        .to_string();
    // Reinstalling must not throw away a console pin the agent already holds.
    let enrollment = existing
        .as_ref()
        .and_then(|v| v.get("enrollment_code"))
        .and_then(Value::as_str)
        .filter(|value| value.len() == 6)
        .map(str::to_string)
        .unwrap_or_else(|| code.to_string());

    config.insert("device_name".into(), Value::String(device_name));
    config.insert("session_port".into(), Value::from(47824u16));
    config.insert(
        "data_dir".into(),
        Value::String(data_dir.to_string_lossy().into_owned()),
    );
    config.insert("log_level".into(), Value::String("info".into()));
    // Classroom mode: the student never sees a prompt or a confirmation.
    config.insert("activity_notifications".into(), Value::Bool(false));
    config.insert("allow_admin_commands".into(), Value::Bool(true));
    config.insert("allow_screen_monitoring".into(), Value::Bool(true));
    config.insert("enrollment_code".into(), Value::String(enrollment));

    let json = serde_json::to_string_pretty(&Value::Object(config))
        .map_err(|err| format!("Could not build the configuration: {err}"))?;
    fs::create_dir_all(data_dir)
        .map_err(|err| format!("Could not create the data folder: {err}"))?;
    fs::write(&config_path, json)
        .map_err(|err| format!("Could not write the configuration: {err}"))?;
    Ok(())
}

fn remove_legacy_shortcuts() {
    // Both the machine and the per-user locations are cleaned: a reinstall after
    // an earlier version must never leave two icons, one of them pointing at a
    // deleted executable (which is exactly what looked like a broken item).
    for desktop in [sys::public_dir().join("Desktop"), sys::desktop_dir(false)] {
        for name in [
            "NetSupp Classroom.lnk",
            "?????? ????.lnk",
            "NetSupp Classroom.lnk",
            "NetSupp Classroom Agent.lnk",
        ] {
            let _ = fs::remove_file(desktop.join(name));
        }
    }
    for programs in [
        sys::program_data().join(r"Microsoft\Windows\Start Menu\Programs"),
        sys::start_menu_dir(false),
    ] {
        for name in ["NetSupp Classroom.lnk", "نت‌ساپ کلاس.lnk", "?????? ????.lnk"] {
            let _ = fs::remove_file(programs.join(name));
        }
    }
    let startup = sys::program_data().join(r"Microsoft\Windows\Start Menu\Programs\StartUp");
    let _ = fs::remove_file(startup.join("NetSupp Agent.lnk"));
    let _ = fs::remove_file(startup.join("NetSuppAgent.lnk"));
}

pub fn install(req: &InstallRequest, progress: &dyn Fn(u8, &str)) -> Result<(), String> {
    // A machine install registers a firewall rule and a SYSTEM watchdog; a
    // per-user install (no administrator prompt) skips both instead of failing.
    let machine = sys::is_elevated();
    progress(4, "Preparing the install folder");
    fs::create_dir_all(&req.install_dir)
        .map_err(|err| format!("Could not create the install folder: {err}"))?;
    sys::stop_app_processes();

    progress(16, "Copying program files");
    let icon = copy_payload(&req.payload_dir, &req.install_dir, "netsupp.ico")?;
    let _logo = copy_payload(
        &req.payload_dir,
        &req.install_dir,
        "National_University_of_Skills.png",
    )?;
    let setup_exe = copy_payload(&req.payload_dir, &req.install_dir, "netsupp-setup.exe")?;

    let data = data_dir();
    fs::create_dir_all(&data).map_err(|err| format!("Could not create the data folder: {err}"))?;

    if req.role.is_student() {
        let code = normalize_code(&req.code)?;
        let agent = copy_payload(&req.payload_dir, &req.install_dir, "netsupp-agent.exe")?;

        progress(32, "Writing the student configuration");
        remove_legacy_shortcuts();
        write_agent_config(&data, &code)?;

        progress(44, "Securing the data folder");
        if machine {
            sys::modify_users_acl(&data)?;
        }

        progress(58, "Opening firewall ports");
        if machine {
            sys::ensure_firewall_rule("NetSupp-Agent-Discovery", "UDP", 47823)?;
            sys::ensure_firewall_rule("NetSupp-Agent-Session", "TCP", 47824)?;
        }

        progress(70, "Creating the startup shortcut");
        let startup = sys::program_data().join(r"Microsoft\Windows\Start Menu\Programs\StartUp");
        sys::create_shortcut(
            &startup.join("NetSupp Agent.lnk"),
            &agent,
            &format!("run --config \"{}\"", data.display()),
            &req.install_dir,
            Some(&icon),
            "NetSupp Classroom — Student agent",
        )?;

        progress(84, "Installing the system watchdog");
        if machine {
            sys::register_watchdog(&agent, &data, &sys::program_data())?;
        }

        progress(93, "Registering in the program list");
        sys::write_uninstall_entry(
            &sys::UninstallInfo {
                label: req.role.label(),
                version: VERSION,
                publisher: PUBLISHER,
                install_dir: &req.install_dir,
                icon: &icon,
                setup_exe: &setup_exe,
            },
            machine,
        )?;

        progress(97, "Starting the agent in the user session");
        let mut command = std::process::Command::new(&agent);
        command
            .args(["run", "--config", &data.to_string_lossy()])
            .current_dir(&req.install_dir);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let _ = command.spawn();
        sys::wait_ms(600);
    } else {
        let console = copy_payload(&req.payload_dir, &req.install_dir, "netsupp-console.exe")?;

        progress(40, "Creating desktop and Start menu shortcuts");
        let desktop = sys::desktop_dir(machine);
        remove_legacy_shortcuts();
        // A machine changing from student to teacher must stop relaunching the agent.
        if machine {
            sys::remove_watchdog();
        }
        sys::create_shortcut(
            &desktop.join("NetSupp Classroom.lnk"),
            &console,
            "",
            &req.install_dir,
            Some(&icon),
            "NetSupp Classroom — Classroom management",
        )?;
        let programs = sys::start_menu_dir(machine);
        sys::create_shortcut(
            &programs.join("NetSupp Classroom.lnk"),
            &console,
            "",
            &req.install_dir,
            Some(&icon),
            "NetSupp Classroom — Classroom management",
        )?;

        progress(62, "Opening the firewall port");
        if machine {
            sys::ensure_firewall_rule("NetSupp-Console-Discovery", "UDP", 47823)?;
        }

        progress(88, "Registering in the program list");
        sys::write_uninstall_entry(
            &sys::UninstallInfo {
                label: req.role.label(),
                version: VERSION,
                publisher: PUBLISHER,
                install_dir: &req.install_dir,
                icon: &icon,
                setup_exe: &setup_exe,
            },
            machine,
        )?;
    }

    progress(100, "Done");
    Ok(())
}

pub fn uninstall(req: &UninstallRequest, progress: &dyn Fn(u8, &str)) -> Result<(), String> {
    progress(8, "Stopping running programs");
    sys::stop_app_processes();

    progress(24, "Removing the system watchdog");
    sys::remove_watchdog();

    progress(38, "Removing shortcuts");
    remove_legacy_shortcuts();

    progress(52, "Removing firewall rules");
    for name in [
        "NetSupp-Agent-Discovery",
        "NetSupp-Agent-Session",
        "NetSupp-Console-Discovery",
        "NetSupp Agent Discovery",
        "NetSupp Agent Session",
        "NetSupp Console Discovery",
    ] {
        sys::remove_firewall_rule(name);
    }

    progress(64, "Removing the program registration");
    sys::delete_uninstall_entry();

    progress(76, "Deleting files");
    for entry in fs::read_dir(&req.install_dir)
        .map_err(|err| format!("Could not read the install folder: {err}"))?
        .flatten()
    {
        let path = entry.path();
        let is_self = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("netsupp-setup.exe"));
        if is_self {
            continue;
        }
        if path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }

    if req.purge_data {
        progress(88, "Deleting data and reports");
        let _ = fs::remove_dir_all(data_dir());
    }

    progress(100, "Done");
    Ok(())
}

/// Exercise the path-sensitive parts without touching the registry or firewall:
/// write and re-read `agent.json`, then create a Persian-named shortcut.
pub fn self_test(dir: &Path) -> Result<String, String> {
    fs::create_dir_all(dir).map_err(|err| format!("self-test dir: {err}"))?;
    write_agent_config(dir, "ABC123")?;
    let text = fs::read_to_string(dir.join("agent.json"))
        .map_err(|err| format!("self-test config read: {err}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|err| format!("self-test json: {err}"))?;
    if value.get("enrollment_code").and_then(Value::as_str) != Some("ABC123") {
        return Err("self-test: enrollment_code missing".to_string());
    }
    let lnk = dir.join("NetSupp Classroom.lnk");
    let _ = fs::remove_file(&lnk);
    let notepad = PathBuf::from(r"C:\Windows\System32\notepad.exe");
    sys::create_shortcut(
        &lnk,
        &notepad,
        "",
        dir,
        None,
        "NetSupp Classroom — Shortcut test",
    )?;
    if !lnk.is_file() {
        return Err(format!("self-test: shortcut not written: {}", lnk.display()));
    }
    Ok(format!(
        "config OK ({} bytes), shortcut OK: {}",
        text.len(),
        lnk.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// Copy the running installer to TEMP and let it remove the install folder after
/// this process exits (the running image cannot delete itself).
pub fn spawn_self_cleanup(install_dir: &Path) {
    let Ok(current) = std::env::current_exe() else {
        return;
    };
    let temp = std::env::temp_dir().join(format!("netsupp-cleanup-{}.exe", std::process::id()));
    if fs::copy(&current, &temp).is_err() {
        return;
    }
    let args = vec![
        "--cleanup".to_string(),
        install_dir.to_string_lossy().into_owned(),
        std::process::id().to_string(),
    ];
    let mut command = std::process::Command::new(&temp);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let _ = command.spawn();
}
