//! Packing a student's assignment folder into one ZIP bundle (Phase 5).
//!
//! The agent only packs a folder that already sits inside
//! `<data_dir>/assignments`: the name from the wire is validated here, never a
//! path, so a request cannot read an arbitrary directory. Symbolic links are
//! skipped (no loops), the walk is depth-limited, and the bundle is capped so
//! one folder cannot exhaust memory.

use std::path::{Path, PathBuf};

use netsupp_core::zip::zip_store;

/// Ceiling for one collected bundle; the files are packed in memory.
pub const MAX_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FILES: usize = 500;
const MAX_DEPTH: usize = 8;
/// Windows refuses a path component longer than this, so a name that would
/// fail on disk is refused with a clear message instead.
const MAX_FOLDER_CHARS: usize = 64;

pub struct Bundle {
    /// `<folder>.zip`.
    pub name: String,
    /// How many files went into the bundle.
    pub files: usize,
    pub bytes: Vec<u8>,
}

/// Accept only a plain folder name: no separators, no drive, no `..`, no
/// leading dot (a hidden or relative name never names an assignment folder).
pub fn sanitize_folder(folder: &str) -> Result<String, String> {
    let folder = folder.trim();
    if folder.is_empty() {
        return Err("نام پوشهٔ تکالیف خالی است".into());
    }
    if folder.chars().count() > MAX_FOLDER_CHARS {
        return Err(format!(
            "نام پوشهٔ تکالیف بلندتر از {MAX_FOLDER_CHARS} نویسه است"
        ));
    }
    if folder == ".." || folder.starts_with('.') {
        return Err("نام پوشهٔ تکالیف معتبر نیست".into());
    }
    if folder
        .chars()
        .any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control())
    {
        return Err("نام پوشهٔ تکالیف نویسهٔ غیرمجاز دارد".into());
    }
    Ok(folder.to_string())
}

/// Read every file under `root/folder` and return one ZIP bundle.
pub fn collect(root: &Path, folder: &str) -> Result<Bundle, String> {
    let folder = sanitize_folder(folder)?;
    let dir = root.join(&folder);
    if !dir.is_dir() {
        return Err(format!(
            "پوشهٔ تکالیف «{folder}» روی این دستگاه نیست (باید در {} باشد)",
            root.display()
        ));
    }

    let mut entries = Vec::new();
    let mut total = 0u64;
    walk(&dir, &folder, 0, &mut entries, &mut total)?;
    if entries.is_empty() {
        return Err(format!("پوشهٔ تکالیف «{folder}» هیچ فایلی ندارد"));
    }

    let files = entries.len();
    let bytes = zip_store(&entries);
    Ok(Bundle {
        name: format!("{folder}.zip"),
        files,
        bytes,
    })
}

fn walk(
    dir: &Path,
    prefix: &str,
    depth: usize,
    entries: &mut Vec<(String, Vec<u8>)>,
    total: &mut u64,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("پوشهٔ تکالیف بیش از حد تودرتو است".into());
    }
    let listing = std::fs::read_dir(dir)
        .map_err(|err| format!("خواندن {} ممکن نشد: {err}", dir.display()))?;
    // A stable order keeps the bundle reproducible, which makes a digest
    // comparison between two collections meaningful.
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|err| format!("خواندن فهرست پوشه ممکن نشد: {err}"))?;
        paths.push(entry.path());
    }
    paths.sort();

    for path in paths {
        let metadata = std::fs::symlink_metadata(&path)
            .map_err(|err| format!("خواندن {} ممکن نشد: {err}", path.display()))?;
        if metadata.file_type().is_symlink() {
            // A link can point anywhere, or back into this folder.
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if metadata.is_dir() {
            walk(&path, &format!("{prefix}/{name}"), depth + 1, entries, total)?;
            continue;
        }
        if !metadata.is_file() {
            continue;
        }
        if entries.len() >= MAX_FILES {
            return Err(format!("پوشهٔ تکالیف بیش از {MAX_FILES} فایل دارد"));
        }
        *total += metadata.len();
        if *total > MAX_BUNDLE_BYTES {
            return Err(format!(
                "پوشهٔ تکالیف بزرگ‌تر از سقف بسته ({}) است",
                netsupp_core::persian::format_bytes_fa(MAX_BUNDLE_BYTES)
            ));
        }
        let data = std::fs::read(&path)
            .map_err(|err| format!("خواندن «{name}» ممکن نشد: {err}"))?;
        entries.push((format!("{prefix}/{name}"), data));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_core::zip::read_store;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-collect-{tag}-{}-{}",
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
    fn packs_a_nested_folder_with_persian_names() {
        let root = temp_dir("ok");
        let folder = root.join("درس اول");
        std::fs::create_dir_all(folder.join("زیرپوشه")).unwrap();
        std::fs::write(folder.join("جواب.txt"), b"first answer").unwrap();
        std::fs::write(folder.join("زیرپوشه/extra.bin"), [1u8, 2, 3, 4]).unwrap();

        let bundle = collect(&root, "درس اول").unwrap();
        assert_eq!(bundle.name, "درس اول.zip");
        assert_eq!(bundle.files, 2);

        let entries = read_store(&bundle.bytes).unwrap();
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            vec!["درس اول/جواب.txt", "درس اول/زیرپوشه/extra.bin"]
        );
        assert_eq!(entries[0].1, b"first answer");
        assert_eq!(entries[1].1, vec![1, 2, 3, 4]);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn refuses_a_path_and_a_relative_name() {
        let root = temp_dir("bad");
        for folder in ["..", "../secret", "/etc/passwd", "a\\b", ".hidden", "", "a:b"] {
            assert!(collect(&root, folder).is_err(), "{folder:?} was accepted");
        }
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn refuses_a_missing_or_empty_folder() {
        let root = temp_dir("missing");
        assert!(collect(&root, "درس دوم").is_err());
        std::fs::create_dir_all(root.join("خالی")).unwrap();
        assert!(collect(&root, "خالی").is_err());
        std::fs::remove_dir_all(root).ok();
    }
}
