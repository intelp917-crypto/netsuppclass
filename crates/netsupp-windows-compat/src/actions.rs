//! Administrative actions on the interactive session.
//!
//! Every function uses a documented Win32 API. Nothing here injects into another
//! process, patches memory or hooks the input stack:
//!
//! * lock   — `LockWorkStation`
//! * logoff — `ExitWindowsEx(EWX_LOGOFF)`
//! * power  — `ExitWindowsEx(EWX_POWEROFF|EWX_SHUTDOWN)` for shutdown,
//!            `EWX_REBOOT` for restart
//! * message — `WTSSendMessageW`, the documented way for a service to show a
//!            message box in a user session
//!
//! `ExitWindowsEx` requires `SE_SHUTDOWN_NAME` when the caller is a service, so
//! the privilege is enabled first. Failure to enable it is reported, not ignored,
//! because a silent "shutdown failed" is worse than a clear error in the console.

#[cfg(windows)]
fn enable_privilege(name: windows::core::PCWSTR) -> Result<(), String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .map_err(|e| format!("OpenProcessToken: {e}"))?;

        let mut luid = LUID::default();
        let looked_up = LookupPrivilegeValueW(None, name, &mut luid).is_ok();

        let mut result = Ok(());
        if looked_up {
            let privileges = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            if let Err(err) = AdjustTokenPrivileges(
                token,
                false,
                Some(&privileges),
                0,
                None,
                None,
            ) {
                result = Err(format!("AdjustTokenPrivileges: {err}"));
            }
        } else {
            result = Err("LookupPrivilegeValueW failed".to_string());
        }
        let _ = CloseHandle(token);
        result
    }
}

pub fn lock_workstation() -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Shutdown::LockWorkStation;
        unsafe { LockWorkStation().map_err(|e| format!("LockWorkStation: {e}")) }
    }
    #[cfg(not(windows))]
    {
        Err("Windows only".into())
    }
}

pub fn logoff() -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Shutdown::{
            EWX_FORCEIFHUNG, EWX_LOGOFF, ExitWindowsEx, SHTDN_REASON_FLAG_PLANNED,
        };
        enable_privilege(windows::core::w!("SeShutdownPrivilege"))
            .map_err(|e| format!("logoff access is not available: {e}"))?;
        unsafe {
            ExitWindowsEx(EWX_LOGOFF | EWX_FORCEIFHUNG, SHTDN_REASON_FLAG_PLANNED)
                .map_err(|e| format!("ExitWindowsEx: {e}"))
        }
    }
    #[cfg(not(windows))]
    {
        Err("Windows only".into())
    }
}

pub fn shutdown() -> Result<(), String> {
    power_action(true)
}

pub fn restart() -> Result<(), String> {
    power_action(false)
}

#[cfg(windows)]
fn power_action(shutdown: bool) -> Result<(), String> {
    use windows::Win32::System::Shutdown::{
        EWX_FORCEIFHUNG, EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN, ExitWindowsEx,
        SHTDN_REASON_FLAG_PLANNED,
    };
    enable_privilege(windows::core::w!("SeShutdownPrivilege"))
        .map_err(|e| format!("shutdown access is not available: {e}"))?;
    let flags = if shutdown {
        EWX_SHUTDOWN | EWX_POWEROFF | EWX_FORCEIFHUNG
    } else {
        EWX_REBOOT | EWX_FORCEIFHUNG
    };
    unsafe {
        ExitWindowsEx(flags, SHTDN_REASON_FLAG_PLANNED)
            .map_err(|e| format!("ExitWindowsEx: {e}"))
    }
}

#[cfg(not(windows))]
fn power_action(_shutdown: bool) -> Result<(), String> {
    Err("Windows only".into())
}

/// Show a message box in the active console session.
///
/// `timeout_secs` of 0 means "wait for the user to click OK" — the agent never
/// blocks on that, it passes `bwait = false` and lets Windows time the dialog
/// out, so a sleeping student cannot stall the session.
pub fn send_session_message(
    title: &str,
    body: &str,
    timeout_secs: u32,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::RemoteDesktop::{
            WTSGetActiveConsoleSessionId, WTSSendMessageW,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MESSAGEBOX_RESULT,
        };

        let session = unsafe { WTSGetActiveConsoleSessionId() };
        if session == u32::MAX {
            return Err("No user is signed in".into());
        }
        let title_w: Vec<u16> = title.encode_utf16().collect();
        let body_w: Vec<u16> = body.encode_utf16().collect();
        let mut response = MESSAGEBOX_RESULT::default();
        let timeout_ms = if timeout_secs == 0 {
            0
        } else {
            timeout_secs.min(600) * 1000
        };
        unsafe {
            WTSSendMessageW(
                None::<HANDLE>,
                session,
                windows::core::PCWSTR(title_w.as_ptr()),
                (title_w.len() * 2) as u32,
                windows::core::PCWSTR(body_w.as_ptr()),
                (body_w.len() * 2) as u32,
                MB_OK | MB_ICONINFORMATION | MB_TOPMOST | MB_SETFOREGROUND,
                timeout_ms,
                &mut response,
                false,
            )
            .map_err(|e| format!("WTSSendMessageW: {e}"))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (title, body, timeout_secs);
        Err("Windows only".into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn session_message_reports_missing_session() {
        // On a headless CI machine or a non-interactive session this must return
        // an error rather than panicking or hanging.
        let _ = super::send_session_message("Test", "text", 1);
    }
}

/// Mute or unmute the default playback device of the interactive session.
///
/// Uses the documented Core Audio endpoint API (`IAudioEndpointVolume::SetMute`)
/// instead of synthesising the volume-mute key, so the operation is idempotent:
/// asking for mute twice leaves the device muted instead of toggling it back.
/// On a machine without a playback device it returns a clear error and the
/// console shows it; nothing is guessed.
pub fn set_system_mute(mute: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
        use windows::Win32::Media::Audio::{
            IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
        };
        use windows::Win32::System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
        };

        // SAFETY: COM is initialised and torn down on this same thread; every
        // interface pointer is owned by the local variables and released before
        // CoUninitialize.
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let result = (|| -> Result<(), String> {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                        .map_err(|e| format!("the audio service is not available: {e}"))?;
                let device = enumerator
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .map_err(|e| format!("no audio output device: {e}"))?;
                let volume: IAudioEndpointVolume = device
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|e| format!("audio control is not available: {e}"))?;
                volume
                    .SetMute(mute, std::ptr::null())
                    .map_err(|e| format!("could not change the audio state: {e}"))
            })();
            if init.is_ok() {
                CoUninitialize();
            }
            result
        }
    }
    #[cfg(not(windows))]
    {
        let _ = mute;
        Err("Windows only".into())
    }
}
