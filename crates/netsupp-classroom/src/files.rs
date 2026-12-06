//! The rules for a file that arrives from the network.
//!
//! A student never writes a path the teacher chose: it takes the last part of
//! the name, refuses anything that is not a plain file name, and writes into
//! its own `received/` folder. The SHA-256 in the offer is checked after the
//! last chunk, so a damaged transfer is refused instead of kept.

use std::path::Path;

use sha2::{Digest, Sha256};

/// No transfer over this is accepted; a classroom file is a lesson, not a
/// disk image.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;

/// The last part of a path, when that part is a plain file name.
///
/// `C:\work\lesson.pdf` and `/home/teacher/lesson.pdf` both become
/// `lesson.pdf`; `..`, an empty name and a name with a separator that survived
/// the split are refused.
pub fn safe_name(name: &str) -> Option<String> {
    let base = name.rsplit(['\\', '/']).next().unwrap_or(name).trim();
    if base.is_empty() || base == "." || base == ".." {
        return None;
    }
    if base.len() > 128 {
        return None;
    }
    if base
        .chars()
        .any(|piece| piece.is_control() || piece == ':' || piece == '/' || piece == '\\')
    {
        return None;
    }
    Some(base.to_string())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(char::from_digit((byte >> 4) as u32, 16).expect("a nibble is a hex digit"));
        out.push(char::from_digit((byte & 0x0f) as u32, 16).expect("a nibble is a hex digit"));
    }
    out
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(char::from_digit((byte >> 4) as u32, 16).expect("a nibble is a hex digit"));
        out.push(char::from_digit((byte & 0x0f) as u32, 16).expect("a nibble is a hex digit"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_name_is_kept() {
        assert_eq!(safe_name("lesson.pdf").as_deref(), Some("lesson.pdf"));
        assert_eq!(safe_name("درس ۱.pdf").as_deref(), Some("درس ۱.pdf"));
    }

    #[test]
    fn a_path_is_reduced_to_its_last_part() {
        assert_eq!(
            safe_name(r"C:\work\lesson.pdf").as_deref(),
            Some("lesson.pdf")
        );
        assert_eq!(
            safe_name("/home/teacher/lesson.pdf").as_deref(),
            Some("lesson.pdf")
        );
    }

    #[test]
    fn a_name_that_would_escape_is_refused() {
        assert_eq!(safe_name(".."), None);
        assert_eq!(safe_name("."), None);
        assert_eq!(safe_name(""), None);
        assert_eq!(safe_name("   "), None);
        assert_eq!(safe_name("a:b"), None);
        assert_eq!(safe_name(&"x".repeat(129)), None);
    }

    #[test]
    fn the_hash_is_the_documented_one() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
