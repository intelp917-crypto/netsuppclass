//! Console-side trust store, backed by SQLite.
//!
//! The console pins each agent's Ed25519 key the first time it completes an
//! enrollment, and stores the current enrollment code in the settings table. A
//! device is *authorized* only when a teacher approves it explicitly; key
//! possession alone never grants screen access.

use std::sync::{Arc, RwLock};

use netsupp_core::DeviceId;
use netsupp_security::TrustStore;

use netsupp_storage::Store;

pub const ENROLLMENT_CODE_KEY: &str = "enrollment_code";

pub struct ConsoleTrust {
    store: Arc<Store>,
    code: RwLock<Option<String>>,
}

impl ConsoleTrust {
    /// Load the enrollment code, generating and persisting one on first run.
    pub fn load(store: Arc<Store>) -> Self {
        let existing = store
            .setting(ENROLLMENT_CODE_KEY)
            .ok()
            .flatten()
            .filter(|code| netsupp_security::identity::is_valid_code(code));

        let code = match existing {
            Some(code) => code,
            None => {
                let generated = netsupp_security::identity::generate_code()
                    .unwrap_or_else(|_| "AAAAAA".to_string());
                let _ = store.set_setting(ENROLLMENT_CODE_KEY, &generated);
                generated
            }
        };

        Self {
            store,
            code: RwLock::new(Some(code)),
        }
    }

    pub fn current_code(&self) -> Option<String> {
        self.code.read().expect("code lock").clone()
    }

    /// Issue a new code (invalidates screenshots of the old one). Existing pinned
    /// devices are unaffected: enrollment only matters for new machines.
    pub fn rotate_code(&self) -> String {
        let generated =
            netsupp_security::identity::generate_code().unwrap_or_else(|_| "AAAAAA".to_string());
        *self.code.write().expect("code lock") = Some(generated.clone());
        let _ = self.store.set_setting(ENROLLMENT_CODE_KEY, &generated);
        generated
    }

}

impl TrustStore for ConsoleTrust {
    fn console_public_key(&self) -> Option<Vec<u8>> {
        None
    }

    fn agent_public_key(&self, device: &DeviceId) -> Option<Vec<u8>> {
        self.store.public_key(&device.to_hex()).ok().flatten()
    }

    fn is_authorized(&self, device: &DeviceId) -> bool {
        match self.store.device(&device.to_hex()) {
            Ok(Some(record)) => record.authorized && !record.blocked,
            _ => false,
        }
    }

    fn pin_console(&self, _public_key: &[u8]) -> Result<(), String> {
        // The console is the side that verifies agents; it never pins itself.
        Ok(())
    }

    fn pin_agent(&self, device: &DeviceId, public_key: &[u8]) -> Result<(), String> {
        let id = device.to_hex();
        // The device row normally exists from discovery; create a minimal one if
        // the announcement was missed so the pin is never lost.
        if self
            .store
            .device(&id)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            self.store
                .upsert_discovered(&netsupp_storage::DiscoveryRecord {
                    device_id: &id,
                    display_name: "دستگاه تازه",
                    os_name: "",
                    os_build: 0,
                    arch: "",
                    profile: "modern",
                    last_ip: None,
                    last_seen: netsupp_core::jalali::unix_seconds_now(),
                    agent_version: "",
                })
                .map_err(|e| e.to_string())?;
        }
        self.store
            .set_public_key(&id, public_key)
            .map_err(|e| e.to_string())
    }

    fn enrollment_code(&self) -> Option<String> {
        self.current_code()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_storage::{DiscoveryRecord, Store};

    fn trust() -> ConsoleTrust {
        ConsoleTrust::load(Arc::new(Store::open_memory().unwrap()))
    }

    #[test]
    fn generates_and_persists_a_code() {
        let store = Arc::new(Store::open_memory().unwrap());
        let first = ConsoleTrust::load(store.clone()).current_code().unwrap();
        assert!(netsupp_security::identity::is_valid_code(&first));
        let second = ConsoleTrust::load(store).current_code().unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn rotation_changes_the_code() {
        let trust = trust();
        let before = trust.current_code().unwrap();
        let after = trust.rotate_code();
        assert_ne!(before, after);
        assert_eq!(trust.current_code().unwrap(), after);
    }

    #[test]
    fn unknown_devices_are_not_authorized() {
        let trust = trust();
        let id = DeviceId::from_bytes([1u8; 16]);
        assert!(!trust.is_authorized(&id));
        assert!(trust.agent_public_key(&id).is_none());
    }

    #[test]
    fn pinning_creates_a_record_and_still_requires_approval() {
        let store = Arc::new(Store::open_memory().unwrap());
        let trust = ConsoleTrust::load(store.clone());
        let id = DeviceId::from_bytes([2u8; 16]);
        trust.pin_agent(&id, &[5u8; 32]).unwrap();
        assert_eq!(trust.agent_public_key(&id).unwrap(), vec![5u8; 32]);
        assert!(!trust.is_authorized(&id));

        store.set_authorized(&id.to_hex(), true).unwrap();
        assert!(trust.is_authorized(&id));
        store.set_blocked(&id.to_hex(), true).unwrap();
        assert!(!trust.is_authorized(&id));
        let _ = DiscoveryRecord {
            device_id: &id.to_hex(),
            display_name: "x",
            os_name: "y",
            os_build: 1,
            arch: "z",
            profile: "modern",
            last_ip: None,
            last_seen: 0,
            agent_version: "0",
        };
    }
}
