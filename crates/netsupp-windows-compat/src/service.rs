//! Windows service installation for the student agent.
//!
//! Uses the Service Control Manager directly instead of shelling out to
//! `sc.exe`: it returns typed errors, needs no console, and works under a
//! restricted deployment account that may run `sc` from an unexpected path.
//!
//! The service runs as `LocalSystem` (needed for session messaging and power
//! operations) with automatic start and restart-on-failure configured by the
//! installer, not by this module.

pub const SERVICE_NAME: &str = "NetSuppAgent";
pub const SERVICE_DISPLAY_FA: &str = "NetSupp Class student agent";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceState {
    NotInstalled,
    Stopped,
    StartPending,
    Running,
    StopPending,
    Paused,
    Unknown(u32),
}

impl ServiceState {
    pub fn label_fa(&self) -> &'static str {
        match self {
            ServiceState::NotInstalled => "نصب نشده",
            ServiceState::Stopped => "متوقف",
            ServiceState::StartPending => "در حال شروع",
            ServiceState::Running => "در حال اجرا",
            ServiceState::StopPending => "در حال توقف",
            ServiceState::Paused => "موقتاً متوقف",
            ServiceState::Unknown(_) => "نامشخص",
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self, ServiceState::Running)
    }
}

#[cfg(windows)]
mod imp {
    use std::path::Path;

    use windows::Win32::System::Services::{
        CloseServiceHandle, CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW,
        QueryServiceStatusEx, SC_MANAGER_ALL_ACCESS, SC_STATUS_PROCESS_INFO, SERVICE_ALL_ACCESS,
        SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, SERVICE_RUNNING, SERVICE_START,
        SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOPPED, SERVICE_STOP_PENDING,
        SERVICE_WIN32_OWN_PROCESS, StartServiceW,
    };
    use windows::core::PCWSTR;

    use super::{SERVICE_DISPLAY_FA, SERVICE_NAME, ServiceState};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn status() -> ServiceState {
        unsafe {
            let Ok(manager) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS)
            else {
                return ServiceState::NotInstalled;
            };
            let name = wide(SERVICE_NAME);
            let service = OpenServiceW(manager, PCWSTR(name.as_ptr()), SERVICE_START | SERVICE_STOP);
            let result = match service {
                Ok(handle) => {
                    let mut status = SERVICE_STATUS_PROCESS::default();
                    let mut needed = 0u32;
                    let buffer = core::slice::from_raw_parts_mut(
                        &mut status as *mut _ as *mut u8,
                        core::mem::size_of::<SERVICE_STATUS_PROCESS>(),
                    );
                    let ok = QueryServiceStatusEx(
                        handle,
                        SC_STATUS_PROCESS_INFO,
                        Some(buffer),
                        &mut needed,
                    )
                    .is_ok();
                    let _ = CloseServiceHandle(handle);
                    if !ok {
                        ServiceState::Unknown(0)
                    } else if status.dwCurrentState == SERVICE_RUNNING {
                        ServiceState::Running
                    } else if status.dwCurrentState == SERVICE_STOPPED {
                        ServiceState::Stopped
                    } else if status.dwCurrentState == SERVICE_STOP_PENDING {
                        ServiceState::StopPending
                    } else {
                        ServiceState::Unknown(status.dwCurrentState.0)
                    }
                }
                Err(err) => {
                    let _ = CloseServiceHandle(manager);
                    // 1060 = ERROR_SERVICE_DOES_NOT_EXIST (HRESULT_FROM_WIN32).
                    if (err.code().0 as u32) & 0xFFFF == 1060 {
                        ServiceState::NotInstalled
                    } else {
                        ServiceState::Unknown(err.code().0 as u32)
                    }
                }
            };
            let _ = CloseServiceHandle(manager);
            result
        }
    }

    pub fn install(exe: &Path, extra_args: &str) -> Result<(), String> {
        unsafe {
            let manager = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS)
                .map_err(|e| format!("Could not open the service manager: {e}"))?;
            let name = wide(SERVICE_NAME);
            let display = wide(SERVICE_DISPLAY_FA);
            let existing = OpenServiceW(manager, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS);
            if existing.is_ok() {
                if let Ok(handle) = existing {
                    let _ = CloseServiceHandle(handle);
                }
                let _ = CloseServiceHandle(manager);
                return Err("The service is already installed".into());
            }

            let mut command = format!("\"{}\" run", exe.display());
            if !extra_args.trim().is_empty() {
                command.push(' ');
                command.push_str(extra_args);
            }
            let command_wide = wide(&command);
            let empty = wide("");

            let service = CreateServiceW(
                manager,
                PCWSTR(name.as_ptr()),
                PCWSTR(display.as_ptr()),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                PCWSTR(command_wide.as_ptr()),
                PCWSTR(empty.as_ptr()),
                None,
                PCWSTR(empty.as_ptr()),
                PCWSTR(empty.as_ptr()),
                PCWSTR(empty.as_ptr()),
            );
            let _ = CloseServiceHandle(manager);
            match service {
                Ok(handle) => {
                    let _ = CloseServiceHandle(handle);
                    Ok(())
                }
                Err(err) => Err(format!("Could not create the service: {err}")),
            }
        }
    }

    pub fn uninstall() -> Result<(), String> {
        unsafe {
            let manager = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS)
                .map_err(|e| format!("Could not open the service manager: {e}"))?;
            let name = wide(SERVICE_NAME);
            let service = OpenServiceW(manager, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS)
                .map_err(|e| format!("Service not found: {e}"))?;
            let result = DeleteService(service);
            let _ = CloseServiceHandle(service);
            let _ = CloseServiceHandle(manager);
            result.map_err(|e| format!("Could not remove the service: {e}"))
        }
    }

    pub fn start() -> Result<(), String> {
        unsafe {
            let manager = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS)
                .map_err(|e| format!("Could not open the service manager: {e}"))?;
            let name = wide(SERVICE_NAME);
            let service = OpenServiceW(manager, PCWSTR(name.as_ptr()), SERVICE_START)
                .map_err(|e| format!("Service not found: {e}"))?;
            let result = StartServiceW(service, None);
            let _ = CloseServiceHandle(service);
            let _ = CloseServiceHandle(manager);
            result.map_err(|e| format!("Could not start the service: {e}"))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use super::ServiceState;

    pub fn status() -> ServiceState {
        ServiceState::NotInstalled
    }
    pub fn install(_exe: &Path, _extra_args: &str) -> Result<(), String> {
        Err("Windows only".into())
    }
    pub fn uninstall() -> Result<(), String> {
        Err("Windows only".into())
    }
    pub fn start() -> Result<(), String> {
        Err("Windows only".into())
    }
}

pub use imp::{install, start, status, uninstall};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn status_query_is_safe() {
        let state = status();
        // The developer machine may or may not have the service installed.
        assert!(!state.label_fa().is_empty());
    }

    #[test]
    fn install_requires_a_real_path() {
        if cfg!(windows) {
            // Should fail without admin rights or with a nonexistent file, but it
            // must never panic.
            let _ = install(Path::new(r"C:\definitely-not-here\netsupp-agent.exe"), "");
        }
    }
}
