//! Agent-side trust state: the pinned console key and the one-time enrollment
//! code.
//!
//! Pins live in `trust.json` (public keys only — safe to back up, useless to an
//! attacker). The enrollment code lives in `agent.json` and is **erased** the
//! moment an enrollment succeeds, so a code photographed from the teacher's
//! screen cannot be reused later: the agent is then pinned to that one console
//! key and refuses anything else until an administrator clears the pin.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use netsupp_core::config::AgentConfig;
use netsupp_core::DeviceId;
use netsupp_security::{Identity, TrustStore};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Serialize, Deserialize)]
struct PinFile {
    console_public_key: Option<String>,
    enrolled_at_unix: Option<i64>,
}

struct State {
    console_key: Option<Vec<u8>>,
    enrollment_code: Option<String>,
    enrolled_at: Option<i64>,
}

pub struct AgentTrust {
    pin_path: PathBuf,
    config_path: PathBuf,
    state: Mutex<State>,
}

impl AgentTrust {
    pub fn load(config_path: &Path, config: &AgentConfig) -> Self {
        let pin_path = config.data_dir.join("trust.json");
        let pinned = std::fs::read_to_string(&pin_path)
            .ok()
            .and_then(|text| serde_json::from_str::<PinFile>(&text).ok())
            .and_then(|pin| {
                pin.console_public_key
                    .as_deref()
                    .and_then(|hex| decode_hex(hex))
                    .map(|key| (key, pin.enrolled_at_unix))
            });

        let (console_key, enrolled_at) = match pinned {
            Some((key, at)) => (Some(key), at),
            None => (None, None),
        };

        Self {
            pin_path,
            config_path: config_path.to_path_buf(),
            state: Mutex::new(State {
                console_key,
                enrollment_code: config
                    .enrollment_code
                    .as_deref()
                    .map(|c| c.trim().to_string())
                    .filter(|c| !c.is_empty()),
                enrolled_at,
            }),
        }
    }

    pub fn is_enrolled(&self) -> bool {
        self.state.lock().unwrap().console_key.is_some()
    }

    pub fn enrolled_at(&self) -> Option<i64> {
        self.state.lock().unwrap().enrolled_at
    }

    /// Remove the pin so a different console can enroll (administrator action,
    /// recorded in the audit log by the caller).
    pub fn forget_console(&self) -> std::io::Result<()> {
        let mut state = self.state.lock().unwrap();
        state.console_key = None;
        state.enrolled_at = None;
        drop(state);
        let _ = std::fs::remove_file(&self.pin_path);
        Ok(())
    }

    fn persist_pin(&self, key: &[u8], enrolled_at: i64) -> Result<(), String> {
        let pin = PinFile {
            console_public_key: Some(encode_hex(key)),
            enrolled_at_unix: Some(enrolled_at),
        };
        let text = serde_json::to_string_pretty(&pin).map_err(|e| e.to_string())?;
        if let Some(parent) = self.pin_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&self.pin_path, text).map_err(|e| e.to_string())
    }

    /// Erase the enrollment code from both memory and the config file.
    fn consume_enrollment_code(&self) -> Result<(), String> {
        match AgentConfig::load_or_default(&self.config_path) {
            Ok(mut config) => {
                if config.enrollment_code.is_some() {
                    config.enrollment_code = None;
                    config.save(&self.config_path).map_err(|e| e.to_string())?;
                }
            }
            Err(err) => {
                // Never block enrollment because the config file is unreadable;
                // the in-memory code is still cleared, which is what matters.
                tracing::warn!(%err, "could not rewrite the configuration after enrollment");
            }
        }
        Ok(())
    }
}

impl TrustStore for AgentTrust {
    fn console_public_key(&self) -> Option<Vec<u8>> {
        self.state.lock().unwrap().console_key.clone()
    }

    fn agent_public_key(&self, _device: &DeviceId) -> Option<Vec<u8>> {
        // The agent never verifies a console against a per-device pin.
        None
    }

    fn is_authorized(&self, _device: &DeviceId) -> bool {
        // Authorisation of students is the console's job; the agent only cares
        // that the console itself is the pinned one.
        true
    }

    fn pin_agent(&self, _device: &DeviceId, _public_key: &[u8]) -> Result<(), String> {
        Ok(())
    }

    fn pin_console(&self, public_key: &[u8]) -> Result<(), String> {
        let now = netsupp_core::jalali::unix_seconds_now();
        self.persist_pin(public_key, now)?;
        {
            let mut state = self.state.lock().unwrap();
            state.console_key = Some(public_key.to_vec());
            state.enrolled_at = Some(now);
            state.enrollment_code = None;
        }
        self.consume_enrollment_code()?;
        Ok(())
    }

    fn enrollment_code(&self) -> Option<String> {
        self.state.lock().unwrap().enrollment_code.clone()
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit((byte >> 4) as u32, 16).unwrap_or('0'));
        out.push(char::from_digit((byte & 0x0f) as u32, 16).unwrap_or('0'));
    }
    out
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(text.len() / 2);
    for chunk in bytes.chunks(2) {
        let hi = (chunk[0] as char).to_digit(16)?;
        let lo = (chunk[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

/// Identity + trust summary for `netsupp-agent status`.
pub fn describe(identity: &Identity, trust: &AgentTrust) -> String {
    format!(
        "Device id: {}\nPublic key: {}\nEnrollment: {}",
        identity.device_id().short_hex(),
        netsupp_security::identity::hex(&identity.public_key_bytes())[..16].to_string(),
        if trust.is_enrolled() {
            "enrolled with a console"
        } else {
            "not enrolled (waiting for a class code)"
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(tag: &str) -> (PathBuf, PathBuf, AgentConfig) {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-agent-trust-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("agent.json");
        let mut config = AgentConfig::default();
        config.data_dir = dir.clone();
        config.enrollment_code = Some("ABC123".into());
        config.save(&config_path).unwrap();
        (dir, config_path, config)
    }

    #[test]
    fn starts_unenrolled_and_accepts_a_pin() {
        let (dir, path, config) = setup("pin");
        let trust = AgentTrust::load(&path, &config);
        assert!(!trust.is_enrolled());
        assert_eq!(trust.enrollment_code().as_deref(), Some("ABC123"));

        trust.pin_console(&[1u8; 32]).unwrap();
        assert!(trust.is_enrolled());
        assert!(trust.console_public_key().is_some());
        // Single use: the code is gone from memory and from the config file.
        assert!(trust.enrollment_code().is_none());
        let reloaded = AgentConfig::load_or_default(&path).unwrap();
        assert!(reloaded.enrollment_code.is_none());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pins_survive_a_restart() {
        let (dir, path, config) = setup("persist");
        {
            let trust = AgentTrust::load(&path, &config);
            trust.pin_console(&[7u8; 32]).unwrap();
        }
        let trust = AgentTrust::load(&path, &config);
        assert!(trust.is_enrolled());
        assert_eq!(trust.console_public_key().unwrap(), vec![7u8; 32]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hex_helpers_roundtrip() {
        let bytes = vec![0u8, 1, 15, 16, 254, 255];
        assert_eq!(decode_hex(&encode_hex(&bytes)).unwrap(), bytes);
        assert!(decode_hex("zz").is_none());
        assert!(decode_hex("abc").is_none());
    }
}
