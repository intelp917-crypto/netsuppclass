//! Interactive-session information (who is logged in at the console).

/// Session id of the physical console (the screen the student sees).
pub fn active_session_id() -> u32 {
    #[cfg(windows)]
    {
        use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
        let id = unsafe { WTSGetActiveConsoleSessionId() };
        if id == u32::MAX { 0 } else { id }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// `DOMAIN\user` (or just `user`) of the interactive session, when one exists.
///
/// A service runs in session 0 and cannot read `USERNAME`, so `WTSQuerySessionInformationW`
/// is the correct source. When nothing is logged in (locked lab machine at boot,
/// or a remote-desktop-disconnected session) this returns an empty string and the
/// console shows "بدون کاربر".
pub fn console_user() -> String {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::RemoteDesktop::{
            WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName, WTS_INFO_CLASS,
        };
        use windows::core::PWSTR;

        let session = active_session_id();
        let mut buffer = PWSTR::null();
        let mut bytes = 0u32;
        let info_class: WTS_INFO_CLASS = WTSUserName;
        unsafe {
            if WTSQuerySessionInformationW(
                None::<HANDLE>,
                session,
                info_class,
                &mut buffer,
                &mut bytes,
            )
            .is_err()
            {
                return String::new();
            }
            if buffer.is_null() || bytes == 0 {
                return String::new();
            }
            let slice = std::slice::from_raw_parts(buffer.0, (bytes / 2) as usize);
            let end = slice.iter().position(|c| *c == 0).unwrap_or(slice.len());
            let name = String::from_utf16_lossy(&slice[..end]);
            WTSFreeMemory(buffer.0 as *mut core::ffi::c_void);
            name
        }
    }
    #[cfg(not(windows))]
    {
        std::env::var("USERNAME").unwrap_or_default()
    }
}

/// Best display name for the device card: the logged-in user, or a Persian
/// placeholder when the machine is sitting at the login screen.
pub fn console_user_or_placeholder() -> String {
    let user = console_user();
    if user.trim().is_empty() {
        "بدون کاربر".to_string()
    } else {
        user
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_without_panicking() {
        let _ = active_session_id();
        let user = console_user();
        let display = console_user_or_placeholder();
        assert!(!display.is_empty());
        if user.is_empty() {
            assert_eq!(display, "بدون کاربر");
        }
    }
}
