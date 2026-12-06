//! Start the student's agent when the person logs in.
//!
//! A lab machine is imaged once and then used by whoever sits down: the agent
//! has to be there without a click. The installer asks for this entry
//! (`AUTOSTART=0` says no) and the uninstall takes it away again. The entry
//! names this executable with the `student` word, so a computer that enrolled
//! once keeps its class on every login.

use std::io;
use std::path::Path;

/// The name of the value under `Run`.
pub const VALUE: &str = "NetSuppAgent";

/// The command line a login should run, for the program at `exe`.
pub fn command_line(exe: &Path) -> String {
    format!("\"{}\" student", exe.display())
}

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn root(machine: bool) -> windows_sys::Win32::System::Registry::HKEY {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    if machine {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    }
}

/// Put this program in the login list of this user, or of every user.
#[cfg(windows)]
pub fn enable(machine: bool) -> io::Result<()> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyW, RegSetValueExW,
    };

    let exe = std::env::current_exe()?;
    let line = command_line(&exe);
    let data: Vec<u16> = line.encode_utf16().chain(std::iter::once(0)).collect();
    let mut handle = 0;
    let status = unsafe { RegCreateKeyW(root(machine), wide(RUN_KEY).as_ptr(), &mut handle) };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let status = unsafe {
        RegSetValueExW(
            handle,
            wide(VALUE).as_ptr(),
            0,
            REG_SZ,
            data.as_ptr() as *const u8,
            (data.len() * std::mem::size_of::<u16>()) as u32,
        )
    };
    unsafe {
        RegCloseKey(handle);
    }
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    // `KEY_SET_VALUE` is what the value needed; naming it keeps the intent of
    // the open handle explicit for the reader.
    let _ = KEY_SET_VALUE;
    Ok(())
}

/// Take the entry away. A machine that has none is not an error.
#[cfg(windows)]
pub fn disable(machine: bool) -> io::Result<()> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    };

    let mut handle = 0;
    let status = unsafe {
        RegOpenKeyExW(
            root(machine),
            wide(RUN_KEY).as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut handle,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let status = unsafe { RegDeleteValueW(handle, wide(VALUE).as_ptr()) };
    unsafe {
        RegCloseKey(handle);
    }
    if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    Err(io::Error::from_raw_os_error(status as i32))
}

#[cfg(not(windows))]
pub fn enable(_machine: bool) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the login list is a Windows registry entry",
    ))
}

#[cfg(not(windows))]
pub fn disable(_machine: bool) -> io::Result<()> {
    enable(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_starts_the_agent_and_not_the_window() {
        let line = command_line(Path::new(r"C:\Program Files\NetSupp\netsupp.exe"));
        assert_eq!(line, r#""C:\Program Files\NetSupp\netsupp.exe" student"#);
        assert!(!line.contains("netsupp-ui"));
    }
}
