//! File-name rules and the checksum used by the transfer protocol.
//!
//! The receiving side must never trust a name from the network: a name like
//! `..\..\Windows\System32\evil.dll` would otherwise write outside the download
//! directory. [`sanitize_file_name`] keeps only the final component, replaces
//! characters Windows forbids, rejects reserved device names and bounds the
//! length, so the result is always a plain file in the chosen directory.

/// Chunk size for `FileChunk`. 256 KiB keeps a single frame well under the
/// 4 MiB protocol limit and lets a slow link interleave screen frames between
/// two chunks.
pub const FILE_CHUNK_SIZE: usize = 256 * 1024;

/// CRC-32 (IEEE 802.3, the zlib polynomial). Computed on every chunk so a
/// corrupted chunk is rejected immediately instead of after the whole file.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Reduce a network-supplied name to a safe single file name.
pub fn sanitize_file_name(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("The file name is empty".into());
    }
    // Keep only the last path component, whichever separator arrived.
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .trim()
        .trim_end_matches(['.', ' ']);
    if base.is_empty() || base == "." || base == ".." {
        return Err("Invalid file name".into());
    }
    let mut out: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    if out.chars().count() > 120 {
        // Preserve the extension when shortening.
        let path = std::path::Path::new(&out);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.chars().take(16).collect::<String>()))
            .unwrap_or_default();
        let stem_len = 120usize.saturating_sub(ext.chars().count());
        let stem: String = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("file")
            .chars()
            .take(stem_len)
            .collect();
        out = format!("{stem}{ext}");
    }
    let stem_upper = out
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    if RESERVED.contains(&stem_upper.as_str()) {
        out = format!("_{out}");
    }
    Ok(out)
}

/// Lower-case extension without the dot, if any.
pub fn extension_of(name: &str) -> Option<String> {
    std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_standard_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn strips_path_components() {
        assert_eq!(sanitize_file_name(r"..\..\Windows\evil.dll").unwrap(), "evil.dll");
        assert_eq!(sanitize_file_name("/etc/passwd").unwrap(), "passwd");
        assert_eq!(sanitize_file_name("  video.mp4  ").unwrap(), "video.mp4");
    }

    #[test]
    fn rejects_empty_and_dot_names() {
        assert!(sanitize_file_name("").is_err());
        assert!(sanitize_file_name("..").is_err());
        assert!(sanitize_file_name("   ").is_err());
        assert!(sanitize_file_name("folder/").is_err());
    }

    #[test]
    fn replaces_forbidden_characters() {
        assert_eq!(sanitize_file_name("a<b>c:d\"e|f?g*h.txt").unwrap(), "a_b_c_d_e_f_g_h.txt");
    }

    #[test]
    fn strips_trailing_dots_and_spaces() {
        assert_eq!(sanitize_file_name("report.txt... ").unwrap(), "report.txt");
    }

    #[test]
    fn escapes_reserved_device_names() {
        assert_eq!(sanitize_file_name("CON.txt").unwrap(), "_CON.txt");
        assert_eq!(sanitize_file_name("nul").unwrap(), "_nul");
    }

    #[test]
    fn shortens_long_names_but_keeps_the_extension() {
        let long = format!("{}.pdf", "x".repeat(300));
        let safe = sanitize_file_name(&long).unwrap();
        assert!(safe.chars().count() <= 120);
        assert!(safe.ends_with(".pdf"));
    }

    #[test]
    fn extension_is_lower_cased() {
        assert_eq!(extension_of("Report.PDF").as_deref(), Some("pdf"));
        assert_eq!(extension_of("README"), None);
    }
}
