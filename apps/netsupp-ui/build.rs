fn main() {
    // The window's HTML, CSS and JS are embedded in the binary, so a change
    // to any of them has to rebuild the window; without this line a rebuilt
    // `.exe` keeps showing the page it was compiled with.
    println!("cargo:rerun-if-changed=web");
    tauri_build::build()
}
