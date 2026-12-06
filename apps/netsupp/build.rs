//! The student's agent carries its own icon and its own version, so Explorer,
//! the Start Menu shortcut and the file's Properties tab say «NetSupp
//! Classroom», «agent (student)» and the build a school is running — not just
//! the three-part release version.
//!
//! The icon and the version block are Windows resources. `tauri-winres` writes
//! them and finds the resource compiler the way Tauri does for the window, so
//! both programs on this machine carry the same icon from the same file.
//!
//! The fourth number is the build count from `netsupp-core`'s `BUILD_NUMBER`,
//! the same number `tools/msi.sh` stamps into the MSI: `2.4.0` and build 2 read
//! `2.4.0.2` here and in Apps & features.

use std::fs;

fn build_count() -> Option<u16> {
    let manifest = fs::read_to_string("../../crates/netsupp-core/src/version.rs").ok()?;
    let line = manifest
        .lines()
        .find(|line| line.contains("BUILD_NUMBER: &str"))?;
    let build = line.split('"').nth(1)?;
    build.rsplit('.').next()?.parse().ok()
}

fn version_parts() -> Option<[u16; 3]> {
    let mut parts = std::env::var("CARGO_PKG_VERSION")
        .ok()?
        .split('.')
        .map(|part| part.parse::<u16>().ok())
        .collect::<Option<Vec<u16>>>()?;
    if parts.len() != 3 {
        return None;
    }
    Some([parts.remove(0), parts.remove(0), parts.remove(0)])
}

fn main() {
    println!("cargo:rerun-if-changed=../../resources/netsupp.ico");
    println!("cargo:rerun-if-changed=../../crates/netsupp-core/src/version.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resources = tauri_winres::WindowsResource::new();
    resources.set_icon("../../resources/netsupp.ico");
    resources.set("ProductName", "NetSupp Classroom");
    resources.set("FileDescription", "NetSupp Classroom agent (student)");
    resources.set(
        "CompanyName",
        "National University of Skills, Karaj (Shahid Beheshti)",
    );
    resources.set(
        "LegalCopyright",
        "Copyright (c) 2026 Siamak Royatvand Ghiasvand",
    );
    resources.set("OriginalFilename", "netsupp.exe");
    resources.set_language(0x0409);
    if let (Some([major, minor, patch]), Some(count)) = (version_parts(), build_count()) {
        let packed = (u64::from(major) << 48)
            | (u64::from(minor) << 32)
            | (u64::from(patch) << 16)
            | u64::from(count);
        let full = format!("{major}.{minor}.{patch}.{count}");
        resources.set_version_info(tauri_winres::VersionInfo::FILEVERSION, packed);
        resources.set_version_info(tauri_winres::VersionInfo::PRODUCTVERSION, packed);
        resources.set("FileVersion", &full);
        resources.set("ProductVersion", &full);
    }
    match resources.compile() {
        Ok(()) => {}
        // A machine without the Windows SDK still builds; the agent then
        // keeps no icon, and the build says so instead of faking one.
        Err(err) => println!("cargo:warning=the agent keeps no icon: {err}"),
    }
}
