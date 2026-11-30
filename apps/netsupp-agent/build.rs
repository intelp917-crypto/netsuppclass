//! Embed the product icon in the executable.
//!
//! Without a resource the file shows up in Explorer, the taskbar and the Start
//! menu with the generic blank icon — which is exactly what "the shortcut has no
//! icon" looked like. The icon is a single `.ico` holding 16-256 px images, so
//! Windows picks a crisp one at every size.

use std::path::Path;

fn main() {
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = manifest.join("../../resources/netsupp.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if !icon.is_file() {
        // A checkout without the generated asset still builds, with no icon.
        return;
    }
    let icon = icon
        .canonicalize()
        .unwrap_or(icon)
        .to_string_lossy()
        .replace('\\', "/");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = out.join("netsupp-icon.rc");
    if std::fs::write(&rc, format!("1 ICON \"{icon}\"\n")).is_err() {
        return;
    }
    // Never fail the build over cosmetics: skip and carry on without an icon.
    let _ = embed_resource::compile(&rc, embed_resource::NONE);
    let _ = Path::new(&rc);
}
