//! The 2.0 rule that keeps this tree readable: no source file grows into a
//! monolith.
//!
//! The 1.19 tree had a 3751-line `state.rs`, a 1650-line `native.rs`, a
//! 1415-line `api.rs` and a 63 KB `app.js`; finding a bug in a file that large
//! is why the rewrite started. The limit below is a hard failure, not a warning.

use std::fs;
use std::path::{Path, PathBuf};

/// Lines allowed in one file. A module that needs more is a module that should
/// be two modules.
const LIMIT: usize = 800;

fn collect(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if matches!(
                name.as_ref(),
                "target" | "dist" | ".git" | ".agents" | ".tmp"
            ) {
                continue;
            }
            collect(&path, out);
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_source_file_is_a_monolith() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    collect(&root, &mut files);
    assert!(files.len() > 5, "the workspace is expected to have sources");

    let mut too_large = Vec::new();
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let lines = text.lines().count();
        if lines > LIMIT {
            too_large.push(format!("{}: {lines} lines", file.display()));
        }
    }

    assert!(
        too_large.is_empty(),
        "these files are over {LIMIT} lines and must be split:\n{}",
        too_large.join("\n")
    );
}
