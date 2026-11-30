//! Windows plumbing for the installer.
//!
//! Everything here is in-process Win32/COM. The only external programs used are
//! Windows' own `schtasks`, `netsh` and `taskkill`, always started with
//! `CREATE_NO_WINDOW`, so the installer never shows a console window and never
//! needs PowerShell. Shortcuts are written through `IShellLinkW` with UTF-16
//! paths, which is what keeps the product name intact instead
//! of turning into `?????? ????`.

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use windows::core::{PCWSTR, w};
use windows::core::Interface;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Com::CoCreateInstance;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// `{\"…\"}` quoting for arguments that are passed as one command line.
pub fn quote_args(args: &[String]) -> String {
    let mut out = String::new();
    for (index, arg) in args.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        if arg.is_empty() || arg.contains(' ') || arg.contains('"') || arg.contains('\t') {
            out.push('"');
            for ch in arg.chars() {
                if ch == '"' {
                    out.push('"');
                }
                out.push(ch);
            }
            out.push('"');
        } else {
            out.push_str(arg);
        }
    }
    out
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut core::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Start this executable again through the UAC prompt and wait for it.
pub fn relaunch_elevated(exe: &Path, args: &[String]) -> Result<i32, String> {
    let file = wide_path(exe);
    let params = wide(&quote_args(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
        .map_err(|err| format!("The administrator request failed: {err}"))?;
    if info.hProcess.is_invalid() {
        return Err("The administrator request was declined.".to_string());
    }
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        Ok(code as i32)
    }
}

fn output_of(program: &str, args: &[String]) -> Result<(bool, String), String> {
    let out = std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("Could not run {program}: {err}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok((out.status.success(), text))
}

/// Run a Windows tool invisibly and fail with its output when it fails.
pub fn run_hidden(program: &str, args: &[String]) -> Result<String, String> {
    let (ok, text) = output_of(program, args)?;
    if ok {
        Ok(text)
    } else {
        Err(text.trim().to_string())
    }
}

pub fn run_hidden_ignore(program: &str, args: &[String]) {
    let _ = output_of(program, args);
}

pub fn stop_app_processes() {
    for name in ["netsupp-agent.exe", "netsupp-console.exe"] {
        run_hidden_ignore("taskkill.exe", &["/F".into(), "/IM".into(), name.into()]);
    }
    std::thread::sleep(std::time::Duration::from_millis(350));
}

pub fn create_shortcut(
    lnk: &Path,
    target: &Path,
    arguments: &str,
    workdir: &Path,
    icon: Option<&Path>,
    description: &str,
) -> Result<(), String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)
            .map_err(|err| format!("Could not create the shortcut: {err}"))?;
        let target_w = wide_path(target);
        link.SetPath(PCWSTR(target_w.as_ptr()))
            .map_err(|err| format!("Invalid shortcut path: {err}"))?;
        let args_w = wide(arguments);
        link.SetArguments(PCWSTR(args_w.as_ptr()))
            .map_err(|err| format!("Invalid shortcut arguments: {err}"))?;
        let dir_w = wide_path(workdir);
        link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))
            .map_err(|err| format!("Invalid shortcut working folder: {err}"))?;
        if let Some(icon) = icon {
            let icon_w = wide_path(icon);
            link.SetIconLocation(PCWSTR(icon_w.as_ptr()), 0)
                .map_err(|err| format!("Invalid shortcut icon: {err}"))?;
        }
        let desc_w = wide(description);
        let _ = link.SetDescription(PCWSTR(desc_w.as_ptr()));
        let _ = link.SetShowCmd(SW_SHOWNORMAL);
        if let Some(parent) = lnk.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("Could not create the shortcut folder: {err}"))?;
        }
        let lnk_w = wide_path(lnk);
        let file: windows::Win32::System::Com::IPersistFile = link
            .cast()
            .map_err(|err| format!("Could not save the shortcut: {err}"))?;
        file.Save(PCWSTR(lnk_w.as_ptr()), true)
            .map_err(|err| format!("Could not write the shortcut \"{}\": {err}", lnk.display()))?;
        Ok(())
    }
}

fn registry_set_string(key: HKEY, name: PCWSTR, value: &str) -> Result<(), String> {
    let data: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = unsafe {
        std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * std::mem::size_of::<u16>())
    };
    let status = unsafe { RegSetValueExW(key, name, None, REG_SZ, Some(bytes)) };
    if status != ERROR_SUCCESS {
        return Err(format!("Could not write \"{value}\" to the registry."));
    }
    Ok(())
}

fn registry_set_dword(key: HKEY, name: PCWSTR, value: u32) -> Result<(), String> {
    let bytes = value.to_le_bytes();
    let status = unsafe { RegSetValueExW(key, name, None, REG_DWORD, Some(&bytes)) };
    if status != ERROR_SUCCESS {
        return Err("Could not write a numeric registry value.".to_string());
    }
    Ok(())
}

pub struct UninstallInfo<'a> {
    pub label: &'a str,
    pub version: &'a str,
    pub publisher: &'a str,
    pub install_dir: &'a Path,
    pub icon: &'a Path,
    pub setup_exe: &'a Path,
}

/// Register the app in «Programs and Features». `machine` chooses HKLM (needs
/// administrator rights) or HKCU (a per-user install on a locked-down PC).
pub fn write_uninstall_entry(info: &UninstallInfo<'_>, machine: bool) -> Result<(), String> {
    const SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\NetSupp";
    let subkey_w = wide(SUBKEY);
    let mut key = HKEY::default();
    let root = if machine {
        HKEY_LOCAL_MACHINE
    } else {
        windows::Win32::System::Registry::HKEY_CURRENT_USER
    };
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(subkey_w.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err("Could not register the program in Apps & features.".to_string());
    }
    let result = (|| {
        registry_set_string(key, w!("DisplayName"), &format!("NetSupp Classroom — {}", info.label))?;
        registry_set_string(key, w!("DisplayVersion"), info.version)?;
        registry_set_string(key, w!("Publisher"), info.publisher)?;
        registry_set_string(
            key,
            w!("InstallLocation"),
            &info.install_dir.to_string_lossy(),
        )?;
        registry_set_string(key, w!("DisplayIcon"), &info.icon.to_string_lossy())?;
        registry_set_string(
            key,
            w!("UninstallString"),
            &format!(
                "\"{}\" --uninstall --dir \"{}\"",
                info.setup_exe.display(),
                info.install_dir.display()
            ),
        )?;
        registry_set_string(
            key,
            w!("QuietUninstallString"),
            &format!(
                "\"{}\" --uninstall --dir \"{}\" --silent",
                info.setup_exe.display(),
                info.install_dir.display()
            ),
        )?;
        registry_set_dword(key, w!("NoModify"), 1)?;
        registry_set_dword(key, w!("NoRepair"), 1)?;
        Ok(())
    })();
    unsafe {
        let _ = RegCloseKey(key);
    }
    result
}

pub fn delete_uninstall_entry() {
    let subkey = wide(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\NetSupp");
    unsafe {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(subkey.as_ptr()));
        let _ = RegDeleteTreeW(
            windows::Win32::System::Registry::HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
        );
    }
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Register the SYSTEM watchdog through a task XML file. `schtasks /tr` mangles
/// quotes in `C:\Program Files\…`, so the action is described structurally.
pub fn register_watchdog(agent: &Path, data_dir: &Path, program_data: &Path) -> Result<(), String> {
    let xml_path = program_data.join("NetSupp").join("watchdog.xml");
    if let Some(parent) = xml_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Could not create the data folder: {err}"))?;
    }
    let command = xml_escape(&agent.to_string_lossy());
    let arguments = xml_escape(&format!("watch --config \"{}\"", data_dir.display()));
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>NetSupp Classroom</Author>
    <Description>NetSupp Classroom watchdog: restarts the student agent in the signed-in user's session.</Description>
  </RegistrationInfo>
  <Triggers>
    <BootTrigger>
      <Enabled>true</Enabled>
      <Delay>PT10S</Delay>
    </BootTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-18</UserId>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>3</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>{arguments}</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    );
    let mut bytes = vec![0xFFu8, 0xFE];
    for unit in xml.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&xml_path, &bytes)
        .map_err(|err| format!("Could not write the watchdog task definition: {err}"))?;

    let create = run_hidden(
        "schtasks.exe",
        &[
            "/create".into(),
            "/tn".into(),
            "NetSuppWatchdog".into(),
            "/xml".into(),
            xml_path.to_string_lossy().into_owned(),
            "/f".into(),
        ],
    );
    let _ = std::fs::remove_file(&xml_path);
    create.map_err(|err| format!("Could not create the watchdog task: {err}"))?;
    let _ = run_hidden(
        "schtasks.exe",
        &["/run".into(), "/tn".into(), "NetSuppWatchdog".into()],
    );
    Ok(())
}

pub fn remove_watchdog() {
    run_hidden_ignore(
        "schtasks.exe",
        &[
            "/delete".into(),
            "/tn".into(),
            "NetSuppWatchdog".into(),
            "/f".into(),
        ],
    );
}

/// Add an inbound allow rule for a port unless one with the same name exists.
pub fn ensure_firewall_rule(name: &str, protocol: &str, port: u16) -> Result<(), String> {
    let (exists, _) = output_of(
        "netsh.exe",
        &[
            "advfirewall".into(),
            "firewall".into(),
            "show".into(),
            "rule".into(),
            format!("name={name}"),
        ],
    )?;
    if exists {
        return Ok(());
    }
    let (ok, text) = output_of(
        "netsh.exe",
        &[
            "advfirewall".into(),
            "firewall".into(),
            "add".into(),
            "rule".into(),
            format!("name={name}"),
            "dir=in".into(),
            "action=allow".into(),
            format!("protocol={protocol}"),
            format!("localport={port}"),
            "profile=domain,private".into(),
        ],
    )?;
    if ok {
        Ok(())
    } else {
        Err(format!("Could not create the firewall rule \"{name}\": {}", text.trim()))
    }
}

pub fn remove_firewall_rule(name: &str) {
    run_hidden_ignore(
        "netsh.exe",
        &[
            "advfirewall".into(),
            "firewall".into(),
            "delete".into(),
            "rule".into(),
            format!("name={name}"),
        ],
    );
}

/// Wait until `pid` exits, then delete `dir`. Used to remove the install folder
/// while the installer image is still running from inside it.
pub fn cleanup_after_exit(dir: &Path, pid: u32) {
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(handle, INFINITE);
            let _ = CloseHandle(handle);
        }
    }
    for _ in 0..20 {
        if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if let Ok(exe) = std::env::current_exe() {
        unsafe {
            let file = wide_path(&exe);
            let _ = windows::Win32::Storage::FileSystem::MoveFileExW(
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                windows::Win32::Storage::FileSystem::MOVEFILE_DELAY_UNTIL_REBOOT,
            );
        }
    }
}

pub fn program_data() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
}

/// `%LOCALAPPDATA%\Programs\NetSupp` — the per-user install root used when the
/// teacher cannot (or will not) approve an administrator prompt.
pub fn user_programs() -> PathBuf {
    local_app_data().join("Programs").join("NetSupp")
}

pub fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|profile| PathBuf::from(profile).join("AppData").join("Local"))
        })
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"))
}

/// Desktop folder that receives the shortcut: Public for a machine install, the
/// signed-in user's own Desktop otherwise (a standard user cannot write to the
/// public one).
pub fn desktop_dir(machine: bool) -> PathBuf {
    if machine {
        public_dir().join("Desktop")
    } else {
        std::env::var_os("USERPROFILE")
            .map(|profile| PathBuf::from(profile).join("Desktop"))
            .filter(|path| path.is_dir())
            .unwrap_or_else(|| public_dir().join("Desktop"))
    }
}

/// Start-menu Programs folder for the same two cases.
pub fn start_menu_dir(machine: bool) -> PathBuf {
    let programs = PathBuf::from("Microsoft").join("Windows").join("Start Menu").join("Programs");
    if machine {
        program_data().join(programs)
    } else {
        std::env::var_os("APPDATA")
            .map(|appdata| PathBuf::from(appdata).join(&programs))
            .unwrap_or_else(|| program_data().join(programs))
    }
}

pub fn program_files() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
}

pub fn public_dir() -> PathBuf {
    std::env::var_os("PUBLIC")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"))
}

pub fn wait_ms(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

pub fn message_box(text: &str, title: &str, flags: u32) {
    let text_w = wide(text);
    let title_w = wide(title);
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            None,
            PCWSTR(text_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE(flags),
        );
    }
}

pub const MB_OK: u32 = 0x0000_0000;
pub const MB_YESNOCANCEL: u32 = 0x0000_0003;
pub const MB_ICONERROR: u32 = 0x0000_0010;
pub const MB_ICONQUESTION: u32 = 0x0000_0020;
pub const MB_ICONINFORMATION: u32 = 0x0000_0040;
pub const IDYES: i32 = 6;
pub const IDNO: i32 = 7;

pub fn ask_uninstall() -> Option<bool> {
    let text = "Remove NetSupp Classroom?\n\nDelete the enrollment data, logs and settings too?\nYes = remove everything, No = keep the data.";
    let text_w = wide(text);
    let title_w = wide("Remove NetSupp Classroom");
    let answer = unsafe {
        windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            None,
            PCWSTR(text_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE(
                MB_YESNOCANCEL | MB_ICONQUESTION,
            ),
        )
    };
    match answer.0 {
        IDYES => Some(true),
        IDNO => Some(false),
        2 => None,
        _ => None,
    }
}

pub fn modify_users_acl(dir: &Path) -> Result<(), String> {
    // `icacls` is a Windows tool; it runs hidden and only touches this folder.
    let args = vec![
        dir.to_string_lossy().into_owned(),
        "/grant".into(),
        "*S-1-5-32-545:(OI)(CI)M".into(),
        "/T".into(),
        "/C".into(),
        "/Q".into(),
    ];
    let (ok, text) = output_of("icacls.exe", &args)?;
    if ok {
        Ok(())
    } else {
        Err(format!(
            "Could not secure the data folder: {}",
            text.trim()
        ))
    }
}

