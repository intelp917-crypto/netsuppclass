//! System watchdog for the student agent.
//!
//! The student build is a tray application in the student's session, so a
//! standard student account can end it from Task Manager. This module runs as
//! `SYSTEM` (installed as the `NetSuppWatchdog` scheduled task at startup) and
//! relaunches the interactive agent through the `NetSuppAgent` logon task within
//! a couple of seconds, in that user's own desktop (`winsta0\default`). A
//! standard user cannot stop a SYSTEM task, so closing the agent from Task
//! Manager only makes it disappear briefly.
//!
//! Honest limit: a local **administrator** can stop the task, delete it, or kill
//! the watchdog itself. Preventing that needs the signed kernel driver
//! (`drivers/`, not buildable without the WDK) — see `docs/SECURITY_MODEL.md`.

use std::path::Path;
use std::time::{Duration, Instant};

use tracing::{info, warn};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{DuplicateTokenEx, TOKEN_ALL_ACCESS, TokenPrimary, SecurityImpersonation};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTSGetActiveConsoleSessionId, WTSQueryUserToken,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, PROCESS_INFORMATION,
    STARTUPINFOW,
};
use windows::core::{PCWSTR, PWSTR};

const CHECK_INTERVAL: Duration = Duration::from_secs(2);
const MIN_RETRY: Duration = Duration::from_secs(4);

pub fn run(data_dir: &Path) -> anyhow::Result<()> {
    info!("student agent watchdog started");
    let mut last_attempt: Option<Instant> = None;
    let mut consecutive_failures = 0u32;
    loop {
        let session = unsafe { WTSGetActiveConsoleSessionId() };
        // No interactive user (lock screen before logon, or a server session):
        // there is nothing to relaunch yet.
        if session != u32::MAX && !agent_running(session) {
            let retry_after = if consecutive_failures >= 5 {
                Duration::from_secs(30)
            } else {
                MIN_RETRY
            };
            let ready = last_attempt.map(|at| at.elapsed() >= retry_after).unwrap_or(true);
            if ready {
                last_attempt = Some(Instant::now());
                match relaunch(data_dir) {
                    Ok(()) => {
                        consecutive_failures = 0;
                        info!(session, "student agent restarted");
                    }
                    Err(err) => {
                        consecutive_failures = consecutive_failures.saturating_add(1);
                        warn!(%err, "could not restart the agent");
                        // Nothing else to fix here: the next iteration retries with
                        // the backoff below.
                    }
                }
            }
        }
        std::thread::sleep(CHECK_INTERVAL);
    }
}

/// True when an agent process (other than this watchdog) is running in the
/// interactive session. On a snapshot failure it answers `true`: a false
/// positive only delays a relaunch, a false negative would spawn duplicates.
fn agent_running(session: u32) -> bool {
    let own_pid = std::process::id();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return true;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let name = String::from_utf16_lossy(&entry.szExeFile);
                let name = name.trim_end_matches('\0').to_ascii_lowercase();
                if name == "netsupp-agent.exe" && entry.th32ProcessID != own_pid {
                    let mut process_session = 0u32;
                    if ProcessIdToSessionId(entry.th32ProcessID, &mut process_session).is_ok()
                        && process_session == session
                    {
                        found = true;
                        break;
                    }
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        found
    }
}

/// Start the agent inside the active console session with that user's token.
///
/// `WTSQueryUserToken` is the documented API for exactly this job and needs
/// `SeTcbPrivilege`, which the SYSTEM account has. The child is created on
/// `winsta0\default`, so its tray icon and screen capture work in the student's
/// real desktop rather than in the isolated session-0 desktop.
fn relaunch(data_dir: &Path) -> Result<(), String> {
    // SAFETY: all handles are closed before returning; the token is duplicated
    // for a primary logon token so CreateProcessAsUserW accepts it.
    unsafe {
        let session = WTSGetActiveConsoleSessionId();
        if session == u32::MAX {
            return Err("There is no active interactive session".into());
        }
        let mut user_token = HANDLE::default();
        WTSQueryUserToken(session, &mut user_token)
            .map_err(|e| format!("Could not get the user token: {e}"))?;
        let mut token = HANDLE::default();
        let duplicated = DuplicateTokenEx(
            user_token,
            TOKEN_ALL_ACCESS,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut token,
        );
        let _ = CloseHandle(user_token);
        duplicated.map_err(|e| format!("Could not duplicate the user token: {e}"))?;

        let mut environment = std::ptr::null_mut();
        let has_environment = CreateEnvironmentBlock(&mut environment, Some(token), false).is_ok();

        let exe = std::env::current_exe().map_err(|e| format!("unknown executable path: {e}"))?;
        let command = format!(
            "\"{}\" run --config \"{}\"",
            exe.display(),
            data_dir.display()
        );
        let mut command: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
        let mut desktop: Vec<u16> = "winsta0\\default"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        let created = CreateProcessAsUserW(
            Some(token),
            None,
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            if has_environment {
                Some(environment)
            } else {
                None
            },
            PCWSTR::null(),
            &startup,
            &mut process,
        );
        if has_environment {
            let _ = DestroyEnvironmentBlock(environment);
        }
        let _ = CloseHandle(token);
        created.map_err(|e| format!("Could not start the agent in the user session: {e}"))?;
        let _ = CloseHandle(process.hThread);
        let _ = CloseHandle(process.hProcess);
        Ok(())
    }
}
