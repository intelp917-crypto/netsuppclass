//! Persistence of the device identity.
//!
//! On Windows the private seed is sealed with DPAPI (`CryptProtectData`) under
//! the *machine* scope when running as a service and the *user* scope for the
//! console. DPAPI means a copied file is useless on another computer, and no
//! separate "master password" has to be stored anywhere.
//!
//! If DPAPI is unavailable (non-Windows development builds), the seed is written
//! as-is and a warning is logged by the caller. Production deployments are
//! Windows-only, so this path exists purely for tests and tooling.

use std::path::{Path, PathBuf};

use crate::identity::Identity;
use crate::{Result, SecurityError};

pub const IDENTITY_FILE: &str = "identity.bin";
const FILE_MAGIC: &[u8; 4] = b"NSID";
const SCOPE_MACHINE: u8 = 1;
const SCOPE_USER: u8 = 2;
const SCOPE_PLAIN: u8 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DpapiScope {
    /// Service accounts: decryptable by any process on this machine.
    Machine,
    /// Console: decryptable only by the same Windows user on this machine.
    User,
}

pub struct Keystore {
    dir: PathBuf,
    scope: DpapiScope,
}

impl Keystore {
    pub fn new(dir: impl AsRef<Path>, scope: DpapiScope) -> Self {
        Self {
            dir: dir.as_ref().to_path_buf(),
            scope,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(IDENTITY_FILE)
    }

    pub fn exists(&self) -> bool {
        self.path().exists()
    }

    /// Load the identity, generating and persisting one on first run.
    pub fn load_or_create(&self) -> Result<Identity> {
        if self.exists() {
            self.load()
        } else {
            let identity = Identity::generate()?;
            self.save(&identity)?;
            Ok(identity)
        }
    }

    /// Load the stored identity, or derive the machine's stable one.
    ///
    /// A frozen classroom image restores this directory on every reboot, so on
    /// such a machine the vault is missing at every start. Deriving the seed
    /// from the machine fingerprint keeps the device id and the public key the
    /// same, which is what the console recognises; writing the vault afterwards
    /// is only a convenience for machines that keep their files.
    pub fn load_or_create_stable(&self, fingerprint: &[u8]) -> Result<Identity> {
        if self.exists() {
            return self.load();
        }
        let identity = Identity::machine(fingerprint);
        // A frozen or read-only volume makes this fail; the derived identity is
        // still valid for this session.
        let _ = self.save(&identity);
        Ok(identity)
    }

    pub fn load(&self) -> Result<Identity> {
        let raw = std::fs::read(self.path())?;
        if raw.len() < 5 || &raw[..4] != FILE_MAGIC {
            return Err(SecurityError::Store("The identity vault is not valid".into()));
        }
        let scope = raw[4];
        let body = &raw[5..];
        let plain = if scope == SCOPE_PLAIN {
            body.to_vec()
        } else {
            unprotect(body)?
        };
        Identity::import(&plain)
    }

    pub fn save(&self, identity: &Identity) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let (scope, body) = match protect(&identity.export(), self.scope) {
            Ok(sealed) => (
                if self.scope == DpapiScope::Machine {
                    SCOPE_MACHINE
                } else {
                    SCOPE_USER
                },
                sealed,
            ),
            Err(_) => (SCOPE_PLAIN, identity.export()),
        };
        let mut out = Vec::with_capacity(body.len() + 5);
        out.extend_from_slice(FILE_MAGIC);
        out.push(scope);
        out.extend_from_slice(&body);
        let tmp = self.path().with_extension("bin.tmp");
        std::fs::write(&tmp, &out)?;
        std::fs::rename(&tmp, self.path())?;
        restrict_permissions(&self.path());
        Ok(())
    }
}

/// Best-effort ACL hardening: on Windows the file inherits the data directory's
/// ACL, which the installer restricts to SYSTEM + Administrators.
fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(windows)]
fn protect(plain: &[u8], scope: DpapiScope) -> Result<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{
        CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        CryptProtectData,
    };

    let flags = CRYPTPROTECT_UI_FORBIDDEN
        | if scope == DpapiScope::Machine {
            CRYPTPROTECT_LOCAL_MACHINE
        } else {
            0
        };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            windows::core::PCWSTR::null(),
            None,
            None,
            None,
            flags,
            &mut output,
        )
        .map_err(|e| SecurityError::Store(format!("DPAPI: {e}")))?;
    }
    take_blob(output)
}

#[cfg(windows)]
fn unprotect(sealed: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{
        CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: sealed.len() as u32,
        pbData: sealed.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|_| SecurityError::UnprotectFailed)?;
    }
    take_blob(output)
}

/// Copy a DPAPI output blob into a `Vec` and free the system allocation.
#[cfg(windows)]
fn take_blob(blob: windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB) -> Result<Vec<u8>> {
    if blob.pbData.is_null() {
        return Err(SecurityError::UnprotectFailed);
    }
    let bytes = unsafe {
        let slice = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize);
        let copy = slice.to_vec();
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(
            blob.pbData as *mut core::ffi::c_void,
        )));
        copy
    };
    Ok(bytes)
}

#[cfg(not(windows))]
fn protect(_plain: &[u8], _scope: DpapiScope) -> Result<Vec<u8>> {
    Err(SecurityError::Store("DPAPI only on Windows".into()))
}

#[cfg(not(windows))]
fn unprotect(_sealed: &[u8]) -> Result<Vec<u8>> {
    Err(SecurityError::Store("DPAPI only on Windows".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-keystore-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn creates_loads_and_persists_identity() {
        let dir = temp_dir("machine");
        let store = Keystore::new(&dir, DpapiScope::Machine);
        assert!(!store.exists());
        let first = store.load_or_create().unwrap();
        assert!(store.exists());
        let second = store.load().unwrap();
        assert_eq!(first.device_id(), second.device_id());
        assert_eq!(first.public_key_bytes(), second.public_key_bytes());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_wiped_folder_still_derives_the_same_device() {
        let fingerprint = b"guid-1|LAB-01";
        let dir = temp_dir("frozen");
        let store = Keystore::new(&dir, DpapiScope::Machine);
        let first = store.load_or_create_stable(fingerprint).unwrap();
        assert!(store.exists());
        // A Deep Freeze reboot restores the folder: the vault is gone.
        std::fs::remove_dir_all(&dir).unwrap();
        let second = store.load_or_create_stable(fingerprint).unwrap();
        assert_eq!(first.device_id(), second.device_id());
        assert_eq!(first.public_key_bytes(), second.public_key_bytes());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn user_scope_roundtrips() {
        let dir = temp_dir("user");
        let store = Keystore::new(&dir, DpapiScope::User);
        let id = store.load_or_create().unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(id.public_key_bytes(), loaded.public_key_bytes());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_corrupt_file() {
        let dir = temp_dir("corrupt");
        let store = Keystore::new(&dir, DpapiScope::Machine);
        std::fs::write(store.path(), b"garbage").unwrap();
        assert!(store.load().is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ciphertext_is_not_the_plaintext_seed() {
        let dir = temp_dir("sealed");
        let store = Keystore::new(&dir, DpapiScope::Machine);
        let id = store.load_or_create().unwrap();
        let raw = std::fs::read(store.path()).unwrap();
        assert_ne!(&raw[5..], &id.export()[..]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
