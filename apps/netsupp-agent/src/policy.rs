//! Banned-program policy (Phase 7B).
//!
//! The console sends the class's banned list; the agent keeps it next to its own
//! files so a restart still enforces it, and stops any matching process it finds.
//! The console stays the source of truth for the class, this is the local copy.
//!
//! Names are normalised to a lower-case executable stem (`Telegram.EXE` →
//! `telegram`) so a teacher does not have to guess the exact spelling. A few
//! programs are protected: stopping the agent, the watchdog, the shell or the
//! console itself would take the machine or the classroom down.

use std::path::Path;

use netsupp_protocol::PolicyViolationEntry;

pub const MAX_NAMES: usize = 32;
const MAX_NAME_LEN: usize = 40;
const POLICY_FILE: &str = "policy.json";

/// Programs a policy may never stop.
const PROTECTED: &[&str] = &[
    "netsupp-agent",
    "netsupp-watchdog",
    "netsupp-console",
    "explorer",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "svchost",
    "dwm",
];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Policy {
    /// Normalised stems, no duplicates, at most [`MAX_NAMES`].
    pub banned: Vec<String>,
    /// When the console issued this list. A signed list older than the one already
    /// stored is a replay and is refused, so an old `policy.json` cannot be paired
    /// with an old signature to bring a lifted policy back.
    pub issued_ms: i64,
}

/// `Telegram.EXE` → `telegram`. `None` for an empty or unusable name.
pub fn normalize(raw: &str) -> Option<String> {
    let lowered = raw.trim().to_ascii_lowercase();
    if lowered.is_empty() || lowered.len() > MAX_NAME_LEN {
        return None;
    }
    if lowered.contains(['/', '\\', ':']) {
        return None;
    }
    let stem = lowered.strip_suffix(".exe").unwrap_or(&lowered).trim();
    if stem.is_empty() {
        return None;
    }
    // Keep program names only: letters, digits and the few symbols real Windows
    // executables use (`code`, `7zfm`, `mingw32-make`, `notepad++`).
    if !stem
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " _-+.()".contains(c))
    {
        return None;
    }
    Some(stem.to_string())
}

pub fn is_protected(stem: &str) -> bool {
    PROTECTED.contains(&stem)
}

/// The executable name of a process as a stem, lower-case.
fn stem_of(exe_name: &str) -> String {
    exe_name
        .to_ascii_lowercase()
        .strip_suffix(".exe")
        .unwrap_or(exe_name)
        .to_string()
}

impl Policy {
    /// Replace the list with the teacher's names. Returns the normalised list that
    /// was kept, so the console can show what it actually applied.
    pub fn set(&mut self, raw: &[String]) -> Vec<String> {
        let mut banned = Vec::new();
        for name in raw {
            let Some(stem) = normalize(name) else {
                continue;
            };
            if is_protected(&stem) || banned.contains(&stem) {
                continue;
            }
            if banned.len() >= MAX_NAMES {
                break;
            }
            banned.push(stem);
        }
        self.banned = banned.clone();
        banned
    }

    /// Install a signed list. The signature is checked before this is called; the
    /// only question here is whether the list is newer than what is already kept.
    pub fn accept(&mut self, banned: &[String], issued_ms: i64) -> bool {
        if issued_ms < self.issued_ms {
            return false;
        }
        self.set(banned);
        self.issued_ms = issued_ms;
        true
    }

    pub fn matches(&self, exe_name: &str) -> bool {
        let stem = stem_of(exe_name);
        !is_protected(&stem) && self.banned.contains(&stem)
    }

    /// Pids to stop right now: every matching process except this agent.
    pub fn targets(&self, processes: &[netsupp_windows_compat::ProcessInfo]) -> Vec<Violation> {
        let own_pid = std::process::id();
        processes
            .iter()
            .filter(|process| process.pid != own_pid && self.matches(&process.name))
            .map(|process| Violation {
                app: stem_of(&process.name),
                pid: process.pid,
                terminated: false,
            })
            .collect()
    }

    /// Stop every matching process and report what happened.
    pub fn enforce(&self) -> Vec<Violation> {
        let processes = netsupp_windows_compat::list_processes();
        let mut violations = self.targets(&processes);
        for violation in &mut violations {
            violation.terminated = netsupp_windows_compat::terminate(violation.pid).is_ok();
        }
        violations
    }

    pub fn load(dir: &Path) -> Self {
        let path = dir.join(POLICY_FILE);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        #[derive(serde::Deserialize)]
        struct Stored {
            #[serde(default)]
            banned: Vec<String>,
            #[serde(default)]
            issued_ms: i64,
        }
        match serde_json::from_str::<Stored>(&text) {
            Ok(stored) => {
                let mut policy = Self::default();
                policy.set(&stored.banned);
                policy.issued_ms = stored.issued_ms;
                policy
            }
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let payload = serde_json::json!({
            "banned": self.banned,
            "issued_ms": self.issued_ms
        });
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(POLICY_FILE), payload.to_string())
    }

    pub fn entries(&self, violations: &[Violation], ts_ms: i64) -> Vec<PolicyViolationEntry> {
        violations
            .iter()
            .map(|violation| PolicyViolationEntry {
                app: violation.app.clone(),
                pid: violation.pid,
                terminated: violation.terminated,
                ts_ms,
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub app: String,
    pub pid: u32,
    pub terminated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_windows_compat::ProcessInfo;

    fn process(name: &str, pid: u32) -> ProcessInfo {
        ProcessInfo {
            name: name.to_string(),
            pid,
        }
    }

    #[test]
    fn normalizes_the_way_a_teacher_types_it() {
        assert_eq!(normalize("Telegram.EXE").as_deref(), Some("telegram"));
        assert_eq!(normalize("  steam  ").as_deref(), Some("steam"));
        assert_eq!(normalize("notepad++").as_deref(), Some("notepad++"));
        assert_eq!(normalize(""), None);
        assert_eq!(normalize("   "), None);
        assert_eq!(normalize("C:\\Program Files\\x.exe"), None);
    }

    #[test]
    fn set_drops_duplicates_invalid_names_and_protected_programs() {
        let mut policy = Policy::default();
        let kept = policy.set(&[
            "telegram".into(),
            "TELEGRAM.exe".into(),
            "".into(),
            "explorer".into(),
            "netsupp-agent".into(),
            "7zfm".into(),
        ]);
        assert_eq!(kept, vec!["telegram".to_string(), "7zfm".to_string()]);
    }

    #[test]
    fn set_is_capped() {
        let mut policy = Policy::default();
        let names: Vec<String> = (0..MAX_NAMES + 10).map(|index| format!("app{index}")).collect();
        assert_eq!(policy.set(&names).len(), MAX_NAMES);
    }

    #[test]
    fn matches_a_running_executable_by_stem() {
        let mut policy = Policy::default();
        policy.set(&["telegram".into()]);
        assert!(policy.matches("telegram.exe"));
        assert!(policy.matches("Telegram.EXE"));
        assert!(!policy.matches("telegram-desktop.exe"));
        assert!(!policy.matches("code.exe"));
    }

    #[test]
    fn targets_skip_this_agent_and_protected_names() {
        let mut policy = Policy::default();
        policy.set(&["telegram".into(), "explorer".into()]);
        let processes = vec![
            process("telegram.exe", 100),
            process("explorer.exe", 200),
            process("netsupp-agent.exe", std::process::id()),
        ];
        let targets = policy.targets(&processes);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].app, "telegram");
        assert_eq!(targets[0].pid, 100);
        assert!(!targets[0].terminated, "targets are only selected, not stopped");
    }

    #[test]
    fn an_older_signed_list_is_refused_and_a_newer_one_wins() {
        let mut policy = Policy::default();
        assert!(policy.accept(&["telegram".into()], 1_000));
        assert_eq!(policy.issued_ms, 1_000);
        assert!(!policy.accept(&["steam".into()], 900), "older list is a replay");
        assert_eq!(policy.banned, vec!["telegram".to_string()]);
        assert!(policy.accept(&["steam".into()], 1_500));
        assert_eq!(policy.banned, vec!["steam".to_string()]);
    }

    #[test]
    fn a_signed_payload_verifies_only_for_the_console_that_signed_it() {
        let console = netsupp_security::Identity::generate().unwrap();
        let banned = vec!["telegram".to_string(), "steam".to_string()];
        let issued_ms = 1_700;
        let payload = netsupp_protocol::policy_payload(issued_ms, &banned);
        let signature = console.sign(&payload);
        assert!(netsupp_security::verify_detached(
            &console.public_key_bytes(),
            &payload,
            &signature
        ));
        // Another list, another moment, another key: all rejected.
        let other_list = netsupp_protocol::policy_payload(issued_ms, &["telegram".to_string()]);
        assert!(!netsupp_security::verify_detached(
            &console.public_key_bytes(),
            &other_list,
            &signature
        ));
        let later = netsupp_protocol::policy_payload(issued_ms + 1, &banned);
        assert!(!netsupp_security::verify_detached(
            &console.public_key_bytes(),
            &later,
            &signature
        ));
        let stranger = netsupp_security::Identity::generate().unwrap();
        assert!(!netsupp_security::verify_detached(
            &stranger.public_key_bytes(),
            &payload,
            &signature
        ));
    }

    #[test]
    fn a_policy_round_trips_through_its_file() {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-policy-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut policy = Policy::default();
        policy.set(&["Telegram.EXE".into(), "steam".into()]);
        policy.save(&dir).unwrap();
        let loaded = Policy::load(&dir);
        assert_eq!(loaded.banned, vec!["telegram".to_string(), "steam".to_string()]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
