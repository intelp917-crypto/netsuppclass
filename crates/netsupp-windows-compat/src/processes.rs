//! Process inventory and termination for the classroom policy (Phase 7B).
//!
//! Both calls are deliberately small: the agent decides *what* to stop, this
//! module only answers "which processes exist" and "did the stop work". A
//! protected process, a higher integrity level or a process that just exited
//! answers with an error instead of taking the agent down.

#[cfg(windows)]
use windows::Win32::Foundation::CloseHandle;
#[cfg(windows)]
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
#[cfg(windows)]
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
#[cfg(windows)]
use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    /// Lower-case executable name including `.exe` (`telegram.exe`).
    pub name: String,
    pub pid: u32,
    /// Windows session. 0 is the services session, which an allow-list must not
    /// fight: stopping `spoolsv` or a driver host breaks the machine rather than a
    /// student's distraction.
    pub session: u32,
    /// True when the process owns a visible top-level window. An allow-list only
    /// targets windows: a background service or an updater without one is not a
    /// student's distraction, and stopping it can break the machine.
    pub window: bool,
}

/// Pids that own at least one visible top-level window.
#[cfg(windows)]
fn visible_window_pids() -> std::collections::HashSet<u32> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::core::BOOL;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    };

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the set created below and outlives the callback.
        let pids = unsafe { &mut *(lparam.0 as *mut std::collections::HashSet<u32>) };
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            let mut pid = 0u32;
            let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid != 0 {
                pids.insert(pid);
            }
        }
        BOOL(1)
    }

    let mut pids = std::collections::HashSet::new();
    // SAFETY: the set lives past the call; `EnumWindows` keeps no reference.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut pids as *mut _ as isize));
    }
    pids
}

#[cfg(not(windows))]
fn visible_window_pids() -> std::collections::HashSet<u32> {
    std::collections::HashSet::new()
}

/// The session a process runs in; 0 when Windows cannot say.
#[cfg(windows)]
fn session_of(pid: u32) -> u32 {
    // SAFETY: the call only writes the out-parameter.
    unsafe {
        let mut session = 0u32;
        match ProcessIdToSessionId(pid, &mut session) {
            Ok(()) => session,
            Err(_) => 0,
        }
    }
}

#[cfg(not(windows))]
fn session_of(_pid: u32) -> u32 {
    0
}

/// Every process in the session, or an empty list when the snapshot fails.
#[cfg(windows)]
pub fn list_processes() -> Vec<ProcessInfo> {
    let mut out = Vec::new();
    let windows = visible_window_pids();
    // SAFETY: the snapshot handle is closed before returning, and the entry is a
    // stack value the API fills in after `dwSize` is set.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let name = String::from_utf16_lossy(&entry.szExeFile);
                let name = name.trim_end_matches('\0').to_ascii_lowercase();
                if !name.is_empty() {
                    out.push(ProcessInfo {
                        name,
                        pid: entry.th32ProcessID,
                        session: session_of(entry.th32ProcessID),
                        window: windows.contains(&entry.th32ProcessID),
                    });
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

#[cfg(not(windows))]
pub fn list_processes() -> Vec<ProcessInfo> {
    Vec::new()
}

/// Terminate one process. `Err` carries the Win32 error text so the console can
/// show why a program survived (usually access denied).
#[cfg(windows)]
pub fn terminate(pid: u32) -> Result<(), String> {
    // SAFETY: the handle is closed on both paths; `TerminateProcess` needs only
    // the handle and an exit code.
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, false, pid)
            .map_err(|err| format!("OpenProcess: {err}"))?;
        let result = TerminateProcess(handle, 1);
        let _ = CloseHandle(handle);
        result.map_err(|err| format!("TerminateProcess: {err}"))
    }
}

#[cfg(not(windows))]
pub fn terminate(_pid: u32) -> Result<(), String> {
    Err("not supported on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_this_process_with_its_executable_name() {
        let processes = list_processes();
        if processes.is_empty() {
            // A sandbox that forbids the snapshot: nothing to assert, but the call
            // must not panic.
            return;
        }
        let own = processes
            .iter()
            .find(|process| process.pid == std::process::id())
            .expect("the snapshot includes this process");
        assert!(own.name.ends_with(".exe") || !cfg!(windows));
        assert_eq!(own.name, own.name.to_ascii_lowercase());
    }
}
