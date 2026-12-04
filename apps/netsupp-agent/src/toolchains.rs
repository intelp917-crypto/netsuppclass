//! Which programming toolchains this computer can run (Phase 9A).
//!
//! Presence only: an executable on `PATH` or in a well-known install folder.
//! Nothing is executed here, so detection is instant and cannot hang on a
//! broken compiler; a half-installed toolchain still counts as present, which is
//! what a lab image usually needs to know.
//!
//! The ids are what the console shows and what an assignment names as its
//! language, so they stay stable: `python`, `gcc`, `g++`, `clang`, `msvc`,
//! `java`, `dotnet`, `node`, `go`, `rust`, `pascal`, `sqlite`.

use std::path::PathBuf;

/// `(id, executables)`: the first executable found names the toolchain.
const KNOWN: &[(&str, &[&str])] = &[
    ("python", &["python.exe", "python3.exe", "py.exe"]),
    ("gcc", &["gcc.exe"]),
    ("g++", &["g++.exe"]),
    ("clang", &["clang.exe", "clang++.exe"]),
    ("msvc", &["cl.exe"]),
    ("java", &["javac.exe", "java.exe"]),
    ("dotnet", &["dotnet.exe", "csc.exe"]),
    ("node", &["node.exe", "npm.cmd"]),
    ("go", &["go.exe"]),
    ("rust", &["rustc.exe", "cargo.exe"]),
    ("pascal", &["fpc.exe"]),
    ("sqlite", &["sqlite3.exe"]),
];

/// Folders under `Program Files` that hold a toolchain directly.
const FIXED: &[&str] = &[
    "nodejs",
    "Go\\bin",
    "Git\\mingw64\\bin",
    "Git\\usr\\bin",
    "Free Pascal\\bin\\i386-win32",
    "dotnet",
    "Microsoft Platform SDK",
];

/// Folders whose children are versions (`Java\\jdk-21`, `Eclipse Adoptium\\jdk-21.0.2`),
/// so the executables live one or two levels down.
const CONTAINERS: &[&str] = &[
    "Java",
    "Eclipse Adoptium",
    "Microsoft\\jdk",
    "Microsoft\\Visual Studio",
    "Python311",
    "Python312",
    "Python313",
];

/// Ids found in any of `dirs`, in the fixed order above.
pub fn detect_in(dirs: &[PathBuf]) -> Vec<String> {
    let mut found = Vec::new();
    for (id, executables) in KNOWN {
        let present = dirs.iter().any(|dir| {
            executables
                .iter()
                .any(|exe| dir.join(exe).is_file())
        });
        if present {
            found.push((*id).to_string());
        }
    }
    found
}

/// `PATH` plus the install folders a classroom image usually has, including one
/// level of version folders under `Java`, `Eclipse Adoptium` and the Python
/// per-user installs.
pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    let mut containers: Vec<PathBuf> = Vec::new();

    for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        let Some(root) = std::env::var_os(key).map(PathBuf::from) else {
            continue;
        };
        for sub in FIXED {
            dirs.push(root.join(sub));
        }
        for sub in CONTAINERS {
            containers.push(root.join(sub));
        }
        // The Python installer puts a per-user copy here.
        containers.push(root.join("Programs\\Python"));
    }

    // One level of version folders, plus their `bin`: `Java\jdk-21\bin` and
    // `Eclipse Adoptium\jdk-21\bin\javac.exe`.
    for container in containers {
        dirs.push(container.join("bin"));
        let Ok(entries) = std::fs::read_dir(&container) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            dirs.push(path.join("bin"));
            dirs.push(path);
        }
    }
    dirs
}

/// Detect the toolchains on this computer.
pub fn detect() -> Vec<String> {
    detect_in(&search_dirs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-toolchains-{tag}-{}-{}",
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
    fn finds_a_toolchain_in_a_later_directory() {
        let first = temp_dir("one");
        let second = temp_dir("two");
        std::fs::write(second.join("g++.exe"), b"fake").unwrap();
        std::fs::write(second.join("python.exe"), b"fake").unwrap();
        std::fs::write(second.join("notacompiler.exe"), b"fake").unwrap();
        let found = detect_in(&[first.clone(), second.clone()]);
        assert_eq!(found, vec!["python".to_string(), "g++".to_string()]);
        std::fs::remove_dir_all(first).ok();
        std::fs::remove_dir_all(second).ok();
    }

    #[test]
    fn a_directory_without_toolchains_reports_nothing() {
        let dir = temp_dir("none");
        assert!(detect_in(&[dir.clone()]).is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn every_known_id_is_unique() {
        let mut ids: Vec<&str> = KNOWN.iter().map(|(id, _)| *id).collect();
        ids.sort();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len());
    }
}
