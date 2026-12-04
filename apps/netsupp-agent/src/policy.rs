//! Class process policy (Phase 7B–7D).
//!
//! The console sends one policy: a mode and a list of names. The agent keeps it
//! in its own SQLite database so a restart still enforces it, and applies it to
//! the running processes every two seconds.
//!
//! Modes:
//!
//! | Mode | Meaning |
//! |---|---|
//! | `off` | nothing is blocked |
//! | `deny` | the listed programs are stopped (the original 7B behaviour) |
//! | `allow_preview` | report what `allow` *would* stop, stop nothing |
//! | `allow` | stop every program that is not listed, except the baseline below |
//!
//! The base list exists because an allow-list that could stop `explorer` or the
//! agent would take the machine down with it; it is also why an empty `allow`
//! list is refused instead of locking a lab out of Windows.
//!
//! Names are normalised to a lower-case executable stem (`Telegram.EXE` →
//! `telegram`) so a teacher does not have to guess the exact spelling.

use std::path::Path;

use netsupp_protocol::PolicyViolationEntry;

pub const MAX_NAMES: usize = 64;
const MAX_NAME_LEN: usize = 40;
const POLICY_FILE: &str = "policy.json";
const POLICY_SETTING: &str = "process_policy";

/// Processes the policy never stops: Windows' own shell and infrastructure, the
/// classroom's own programs, and the tools a broken machine is repaired with.
const BASELINE: &[&str] = &[
    "explorer",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "svchost",
    "dwm",
    "smss",
    "fontdrvhost",
    "ctfmon",
    "sihost",
    "taskhostw",
    "runtimebroker",
    "searchhost",
    "startmenuexperiencehost",
    "textinputhost",
    "shellexperiencehost",
    "applicationframehost",
    "widgetservice",
    "systemsettings",
    "consent",
    "lockapp",
    "backgroundtaskhost",
    "dllhost",
    "taskmgr",
    "mmc",
    "conhost",
    "wudfhost",
    "lsaiso",
    "registry",
    "secure system",
    "system",
    "[system process]",
    "memcompression",
    "memory compression",
    "idle",
    "netsupp-agent",
    "netsupp-watchdog",
    "netsupp-console",
    "netsupp-setup",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Deny,
    AllowPreview,
    Allow,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Deny => "deny",
            Mode::AllowPreview => "allow_preview",
            Mode::Allow => "allow",
        }
    }

    pub fn parse(raw: &str) -> Mode {
        match raw.trim().to_ascii_lowercase().as_str() {
            "deny" => Mode::Deny,
            "allow_preview" | "allow-preview" | "preview" => Mode::AllowPreview,
            "allow" => Mode::Allow,
            _ => Mode::Off,
        }
    }

    fn is_allow(self) -> bool {
        matches!(self, Mode::Allow | Mode::AllowPreview)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Policy {
    pub mode: Mode,
    /// Normalised stems, no duplicates, at most [`MAX_NAMES`]. For `deny` these
    /// are the banned programs; for `allow` they are the only ones left running.
    pub names: Vec<String>,
    /// When the console issued this policy. A signed policy older than the one
    /// already stored is a replay and is refused, so an old database row cannot be
    /// paired with an old signature to bring a lifted policy back.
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
    BASELINE.contains(&stem)
}

/// The executable name of a process as a stem, lower-case.
fn stem_of(exe_name: &str) -> String {
    let lowered = exe_name.to_ascii_lowercase();
    lowered.strip_suffix(".exe").unwrap_or(&lowered).to_string()
}

impl Policy {
    pub fn is_off(&self) -> bool {
        self.mode == Mode::Off || (self.mode == Mode::Deny && self.names.is_empty())
    }

    /// Replace the list with the teacher's names. Returns the normalised list that
    /// was kept, so the console can show what it actually applied.
    pub fn set_names(&mut self, raw: &[String]) -> Vec<String> {
        let mut names = Vec::new();
        for name in raw {
            let Some(stem) = normalize(name) else {
                continue;
            };
            // The baseline is protected in both directions: it can neither be
            // banned nor be forced to stay by listing it.
            if is_protected(&stem) || names.contains(&stem) {
                continue;
            }
            if names.len() >= MAX_NAMES {
                break;
            }
            names.push(stem);
        }
        self.names = names.clone();
        names
    }

    /// Install a signed policy. The signature is checked before this is called;
    /// the questions here are ordering and safety.
    pub fn accept(&mut self, mode: Mode, names: &[String], issued_ms: i64) -> bool {
        if issued_ms < self.issued_ms {
            return false;
        }
        if mode == Mode::Allow && names.is_empty() {
            // An empty allow-list would stop every non-baseline program on the
            // machine; that is a mistake, not a policy, and it is refused.
            return false;
        }
        self.mode = mode;
        self.set_names(names);
        self.issued_ms = issued_ms;
        true
    }

    /// Pids to stop right now: every matching process except this agent.
    pub fn targets(&self, processes: &[netsupp_windows_compat::ProcessInfo]) -> Vec<Violation> {
        let own_pid = std::process::id();
        let preview = self.mode == Mode::AllowPreview;
        processes
            .iter()
            // Pid 0 and 4 are the kernel and `System`; they are not programs a
            // teacher can allow, and listing them in a preview is only noise.
            .filter(|process| process.pid != own_pid && process.pid > 4)
            .filter(|process| {
                let stem = stem_of(&process.name);
                if is_protected(&stem) {
                    return false;
                }
                match self.mode {
                    Mode::Off => false,
                    Mode::Deny => self.names.contains(&stem),
                    // An allow-list is about what the student sees: only a program
                    // with a visible window, in the student's own session.
                    Mode::Allow | Mode::AllowPreview => {
                        process.session > 0 && process.window && !self.names.contains(&stem)
                    }
                }
            })
            .map(|process| Violation {
                app: stem_of(&process.name),
                pid: process.pid,
                terminated: false,
                preview,
            })
            .collect()
    }

    /// Apply the mode: select the targets, and for `deny`/`allow` stop them.
    pub fn enforce(&self) -> Vec<Violation> {
        if self.is_off() {
            return Vec::new();
        }
        let processes = netsupp_windows_compat::list_processes();
        let mut violations = self.targets(&processes);
        if self.mode != Mode::AllowPreview {
            for violation in &mut violations {
                violation.terminated = netsupp_windows_compat::terminate(violation.pid).is_ok();
            }
        }
        violations
    }

    pub fn load(store: &netsupp_storage::Store, dir: &Path) -> Self {
        if let Ok(Some(text)) = store.setting(POLICY_SETTING) {
            if let Some(policy) = Self::parse(&text) {
                return policy;
            }
        }
        // One upgrade path: a policy.json written by an older agent is moved into
        // the database and renamed so it cannot shadow later updates.
        let from_file = Self::load_file(dir);
        if !from_file.is_off() || from_file.issued_ms != 0 {
            let _ = from_file.save(store);
            let _ = std::fs::rename(dir.join(POLICY_FILE), dir.join("policy.json.migrated"));
        }
        from_file
    }

    fn parse(text: &str) -> Option<Self> {
        #[derive(serde::Deserialize)]
        struct Stored {
            #[serde(default)]
            mode: String,
            #[serde(default)]
            names: Vec<String>,
            #[serde(default)]
            banned: Vec<String>,
            #[serde(default)]
            issued_ms: i64,
        }
        let stored = serde_json::from_str::<Stored>(text).ok()?;
        let mut policy = Self::default();
        policy.mode = Mode::parse(&stored.mode);
        if policy.mode == Mode::Off && !stored.mode.is_empty() {
            policy.mode = Mode::Off;
        }
        let names = if stored.names.is_empty() {
            stored.banned
        } else {
            stored.names
        };
        policy.set_names(&names);
        policy.issued_ms = stored.issued_ms;
        Some(policy)
    }

    fn load_file(dir: &Path) -> Self {
        let path = dir.join(POLICY_FILE);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        match Self::parse(&text) {
            Some(policy) => policy,
            None => Self::default(),
        }
    }

    pub fn save(&self, store: &netsupp_storage::Store) -> netsupp_storage::Result<()> {
        let payload = serde_json::json!({
            "mode": self.mode.as_str(),
            "names": self.names,
            "issued_ms": self.issued_ms
        });
        store.set_setting(POLICY_SETTING, &payload.to_string())
    }

    pub fn entries(&self, violations: &[Violation], ts_ms: i64) -> Vec<PolicyViolationEntry> {
        violations
            .iter()
            .map(|violation| PolicyViolationEntry {
                app: violation.app.clone(),
                pid: violation.pid,
                terminated: violation.terminated,
                preview: violation.preview,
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
    /// True when the mode only reports (`allow_preview`); nothing was stopped.
    pub preview: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_windows_compat::ProcessInfo;

    fn process(name: &str, pid: u32) -> ProcessInfo {
        ProcessInfo {
            name: name.to_string(),
            pid,
            session: 1,
            window: true,
        }
    }

    fn memory_store() -> netsupp_storage::Store {
        netsupp_storage::Store::open_memory().unwrap()
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-policy-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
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
    fn modes_parse_and_round_trip() {
        assert_eq!(Mode::parse("deny"), Mode::Deny);
        assert_eq!(Mode::parse("ALLOW"), Mode::Allow);
        assert_eq!(Mode::parse("allow_preview"), Mode::AllowPreview);
        assert_eq!(Mode::parse("nonsense"), Mode::Off);
        assert_eq!(Mode::AllowPreview.as_str(), "allow_preview");
    }

    #[test]
    fn set_drops_duplicates_invalid_names_and_protected_programs() {
        let mut policy = Policy::default();
        let kept = policy.set_names(&[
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
        let names: Vec<String> = (0..MAX_NAMES + 10)
            .map(|index| format!("app{index}"))
            .collect();
        assert_eq!(policy.set_names(&names).len(), MAX_NAMES);
    }

    #[test]
    fn deny_selects_only_banned_programs_and_never_this_agent() {
        let mut policy = Policy {
            mode: Mode::Deny,
            ..Policy::default()
        };
        policy.set_names(&["telegram".into(), "explorer".into()]);
        let processes = vec![
            process("telegram.exe", 100),
            process("explorer.exe", 200),
            process("netsupp-agent.exe", std::process::id()),
            process("notepad.exe", 300),
        ];
        let targets = policy.targets(&processes);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].app, "telegram");
        assert_eq!(targets[0].pid, 100);
        assert!(!targets[0].terminated, "targets are only selected, not stopped");
        assert!(!targets[0].preview);
    }

    #[test]
    fn allow_selects_everything_outside_the_list_and_the_baseline() {
        let mut policy = Policy {
            mode: Mode::Allow,
            ..Policy::default()
        };
        policy.set_names(&["code".into(), "python".into()]);
        let processes = vec![
            process("code.exe", 10),
            process("python.exe", 11),
            process("chrome.exe", 12),
            process("explorer.exe", 13),
            process("dwm.exe", 14),
            process("netsupp-agent.exe", std::process::id()),
            process("steam.EXE", 15),
        ];
        let mut targets = policy.targets(&processes);
        targets.sort_by_key(|violation| violation.pid);
        assert_eq!(
            targets.iter().map(|v| v.app.as_str()).collect::<Vec<_>>(),
            vec!["chrome", "steam"]
        );
    }

    #[test]
    fn a_service_in_session_zero_is_never_an_allow_list_target() {
        let mut policy = Policy {
            mode: Mode::Allow,
            ..Policy::default()
        };
        policy.set_names(&["code".into()]);
        let service = ProcessInfo {
            name: "spoolsv.exe".into(),
            pid: 900,
            session: 0,
            window: true,
        };
        let background = ProcessInfo {
            name: "nvcontainer.exe".into(),
            pid: 901,
            session: 1,
            window: false,
        };
        assert!(policy.targets(&[service, background]).is_empty());
    }

    #[test]
    fn an_empty_allow_list_is_refused_but_an_empty_deny_list_is_fine() {
        let mut policy = Policy::default();
        assert!(!policy.accept(Mode::Allow, &[], 10), "allow-all-empty is a lockout");
        assert_eq!(policy.mode, Mode::Off);
        assert!(policy.accept(Mode::Deny, &[], 10));
        assert!(policy.is_off(), "an empty deny list locks nothing");
    }

    #[test]
    fn preview_reports_without_stopping() {
        let mut policy = Policy {
            mode: Mode::AllowPreview,
            ..Policy::default()
        };
        policy.set_names(&["code".into()]);
        let targets = policy.targets(&[process("chrome.exe", 50)]);
        assert_eq!(targets.len(), 1);
        assert!(targets[0].preview);
        assert!(!targets[0].terminated);
        let entries = policy.entries(&targets, 1_700);
        assert!(entries[0].preview);
        assert!(!entries[0].terminated);
    }

    #[test]
    fn an_older_signed_policy_is_refused_and_a_newer_one_wins() {
        let mut policy = Policy::default();
        assert!(policy.accept(Mode::Deny, &["telegram".into()], 1_000));
        assert_eq!(policy.issued_ms, 1_000);
        assert!(
            !policy.accept(Mode::Deny, &["steam".into()], 900),
            "older policy is a replay"
        );
        assert_eq!(policy.names, vec!["telegram".to_string()]);
        assert!(policy.accept(Mode::Allow, &["code".into()], 1_500));
        assert_eq!(policy.mode, Mode::Allow);
        assert_eq!(policy.names, vec!["code".to_string()]);
    }

    #[test]
    fn a_signed_payload_verifies_only_for_the_console_that_signed_it() {
        let console = netsupp_security::Identity::generate().unwrap();
        let names = vec!["telegram".to_string(), "steam".to_string()];
        let issued_ms = 1_700;
        let payload = netsupp_protocol::policy_payload_v2("deny", issued_ms, &names);
        let signature = console.sign(&payload);
        assert!(netsupp_security::verify_detached(
            &console.public_key_bytes(),
            &payload,
            &signature
        ));
        // Another list, another mode, another moment, another key: all rejected.
        let other_list =
            netsupp_protocol::policy_payload_v2("deny", issued_ms, &["telegram".to_string()]);
        assert!(!netsupp_security::verify_detached(
            &console.public_key_bytes(),
            &other_list,
            &signature
        ));
        let other_mode =
            netsupp_protocol::policy_payload_v2("allow", issued_ms, &names);
        assert!(!netsupp_security::verify_detached(
            &console.public_key_bytes(),
            &other_mode,
            &signature
        ));
        let later = netsupp_protocol::policy_payload_v2("deny", issued_ms + 1, &names);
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
    fn a_policy_round_trips_through_the_database() {
        let store = memory_store();
        let mut policy = Policy {
            mode: Mode::Allow,
            ..Policy::default()
        };
        policy.set_names(&["Code.EXE".into(), "python".into()]);
        policy.issued_ms = 9_500;
        policy.save(&store).unwrap();
        let loaded = Policy::load(&store, Path::new("."));
        assert_eq!(loaded.mode, Mode::Allow);
        assert_eq!(loaded.names, vec!["code".to_string(), "python".to_string()]);
        assert_eq!(loaded.issued_ms, 9_500);
    }

    #[test]
    fn a_legacy_policy_file_is_moved_into_the_database() {
        let dir = temp_dir("legacy");
        let store = memory_store();
        std::fs::write(
            dir.join(POLICY_FILE),
            r#"{"banned":["Telegram.EXE","steam"],"issued_ms":4200}"#,
        )
        .unwrap();
        let loaded = Policy::load(&store, &dir);
        assert_eq!(loaded.mode, Mode::Off, "a legacy file is a deny list, not a mode");
        assert_eq!(loaded.names, vec!["telegram".to_string(), "steam".to_string()]);
        assert_eq!(loaded.issued_ms, 4_200);
        assert!(!dir.join(POLICY_FILE).exists(), "the file is renamed");
        assert!(dir.join("policy.json.migrated").exists());
        assert!(store.setting(POLICY_SETTING).unwrap().is_some());
        std::fs::remove_dir_all(&dir).ok();
    }
}
