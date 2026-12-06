//! The few Windows details the program needs, kept in one small crate so the
//! rest of the tree has no unsafe code and no Win32 types.
//!
//! The agent's seed is stored with DPAPI (`dpapi`), in machine scope, so one
//! computer keeps one identity across Windows users.
//!
//! The program is a GUI-subsystem executable, so double-clicking a shortcut
//! never opens a black command window behind it. A terminal that starts the
//! program still gets its output because the program attaches to the console
//! that started it.

pub mod dpapi;
pub mod autostart;
pub mod inventory;
pub mod jpeg;
pub mod overlay;
pub mod picker;
pub mod screen;
pub mod screen_codec;
pub mod shell;
pub mod tray;
pub mod watch;

/// Give the program a console when a terminal started it.
///
/// A double-clicked shortcut has no parent console and this does nothing, which
/// is exactly the point: no command window opens behind the program.
#[cfg(windows)]
pub fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

    // Fails when there is no parent console; a double-click is normal and the
    // program never treats it as an error.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

#[cfg(not(windows))]
pub fn attach_parent_console() {}

/// Show one message box for a failure that happened before the interface
/// exists, so a double-click shows a sentence instead of nothing.
#[cfg(windows)]
pub fn message_box(title: &str, text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};

    let title = wide(title);
    let text = wide(text);
    // `HWND` is an `isize` in this version of the Windows API: 0 is "no owner".
    let _ = unsafe { MessageBoxW(0, text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION) };
}

#[cfg(not(windows))]
pub fn message_box(title: &str, text: &str) {
    eprintln!("{title}: {text}");
}

/// UTF-16 with the terminating zero every Win32 wide-string call needs.
#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_crate_is_linked() {
        // The functions are exercised by the program itself; this test keeps
        // the crate in `cargo test --workspace` on a non-Windows host.
        super::attach_parent_console();
    }
}
