//! The student's agent carries its own icon and its own version, so Explorer,
//! the Start Menu shortcut and the file's Properties tab say «NetSupp
//! Classroom» and «agent (student)» instead of a nameless executable.
//!
//! The icon and the version block are Windows resources. `tauri-winres` writes
//! them and finds the resource compiler the way Tauri does for the window, so
//! both programs on this machine carry the same icon from the same file.

fn main() {
    println!("cargo:rerun-if-changed=../../resources/netsupp.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resources = tauri_winres::WindowsResource::new();
    resources.set_icon("../../resources/netsupp.ico");
    resources.set("ProductName", "NetSupp Classroom");
    resources.set("FileDescription", "NetSupp Classroom agent (student)");
    resources.set("CompanyName", "National University of Skills, Karaj (Shahid Beheshti)");
    resources.set("LegalCopyright", "Copyright (c) 2026 Siamak Royatvand Ghiasvand");
    resources.set("OriginalFilename", "netsupp.exe");
    resources.set_language(0x0409);
    match resources.compile() {
        Ok(()) => {}
        // A machine without the Windows SDK still builds; the agent then
        // keeps no icon, and the build says so instead of faking one.
        Err(err) => println!("cargo:warning=the agent keeps no icon: {err}"),
    }
}
