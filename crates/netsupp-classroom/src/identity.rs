//! The one identity of this computer, kept between starts.
//!
//! The seed is written with DPAPI (`identity.dpapi`), so a copy of the file
//! does not open on another computer and the id stays the same across a
//! restart. A file that cannot be unprotected is a first run: a new one is
//! written instead of guessing at the old.

use std::path::Path;

use anyhow::Context;
use netsupp_crypto::Identity;
use netsupp_win::dpapi;

pub const SEED_FILE: &str = "identity.dpapi";

pub fn load_or_create(data_dir: &Path) -> anyhow::Result<Identity> {
    let path = data_dir.join(SEED_FILE);
    match std::fs::read(&path) {
        Ok(sealed) => {
            let plain = dpapi::unprotect(&sealed)
                .context("the identity file exists but this computer cannot open it")?;
            let seed = <[u8; 32]>::try_from(plain.as_slice())
                .context("the identity file does not hold a 32-byte seed")?;
            return Ok(Identity::from_seed(&seed));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err).context("the identity file could not be read"),
    }
    let identity = Identity::generate().context("the system random generator")?;
    let sealed = dpapi::protect(&identity.seed())?;
    let temporary = data_dir.join(format!("{SEED_FILE}.tmp-{}", std::process::id()));
    std::fs::write(&temporary, sealed)
        .with_context(|| format!("could not write {}", temporary.display()))?;
    std::fs::rename(&temporary, &path)
        .with_context(|| format!("could not publish {}", path.display()))?;
    Ok(identity)
}
