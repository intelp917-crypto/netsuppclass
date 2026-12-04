//! The one identity of this computer, kept between starts.
//!
//! The seed is written with DPAPI (`identity.dpapi`), so a copy of the file
//! does not open on another computer and the id stays the same across a
//! restart. A file that cannot be unprotected is a first run: the program
//! writes a new one instead of guessing at the old.

use std::path::Path;

use anyhow::Context;
use netsupp_crypto::Identity;
use netsupp_win::dpapi;

pub const SEED_FILE: &str = "identity.dpapi";

pub fn identity(data_dir: &Path) -> anyhow::Result<Identity> {
    let path = data_dir.join(SEED_FILE);
    if let Ok(sealed) = std::fs::read(&path) {
        if let Ok(plain) = dpapi::unprotect(&sealed) {
            if let Ok(seed) = <[u8; 32]>::try_from(plain.as_slice()) {
                return Ok(Identity::from_seed(&seed));
            }
        }
        // A seed from another computer (or a damaged one) is replaced, not
        // reported: the first start on a new machine cannot have one.
    }
    let identity = Identity::generate().context("the system random generator")?;
    let sealed = dpapi::protect(&identity.seed())?;
    std::fs::write(&path, sealed).with_context(|| format!("could not write {}", path.display()))?;
    Ok(identity)
}
