# Installation guide — NetSupp Classroom

This document describes installing release `1.5.0` with the native installer
`netsupp-setup.exe`: no PowerShell, no cmd, no console window at any point — and it states the
boundaries of the student-side protection plainly.

> Prerequisites: Windows 7/8/10/11 (x64 tested), administrator rights, and a Direct3D 11.1 capable
> GPU for the teacher console window (the console also runs headless without any window).

---

## 1. Building the install package

Outputs:

| Path | What it is |
|---|---|
| `dist\NetSuppClassroom-Setup.exe` | single-file installer (self-extracting, built with IExpress) |
| `dist\NetSupp-Setup-1.5.0\` | the same package as a folder (`netsupp-setup.exe` to run) |
| `dist\NetSupp-Setup-1.5.0.zip` | zipped for network distribution |

None of them is code-signed; Windows may show a SmartScreen warning. For wide deployment, sign the
file with your organisation's certificate.

---

## 2. Installing with the wizard (role choice)

Run `NetSuppClassroom-Setup.exe` or `netsupp-setup.exe` on the target computer. Windows asks for
administrator rights directly (UAC); no PowerShell or cmd window opens. The wizard opens with the
**National University of Skills** mark and asks for the role:

### 2.1 Teacher role

* `netsupp-console.exe` is copied to `%ProgramFiles%\NetSupp`.
* A shortcut is created on the public Desktop and in the Start menu.
* An inbound UDP 47823 firewall rule is added for device discovery.
* The program is registered in Apps & features so a standard uninstall works.

The console data folder is `%LOCALAPPDATA%\NetSupp\Console` and holds `console.db`, `identity.bin`,
`console.json` and `audit.jsonl`. The local server listens on `127.0.0.1:47830` only and **must not
be opened in the firewall**.

### 2.2 Student role

1. `netsupp-agent.exe` and `netsupp.ico` are copied to `%ProgramFiles%\NetSupp`.
2. The data folder `%ProgramData%\NetSupp` is created and users are granted write access (identity,
   logs and the console pin).
3. `agent.json` is written with the six-character class code, the device name and
   `activity_notifications = false`. **The class code is the permission:** once the device proves
   it, it joins the class with no approval click.
4. Firewall rules: UDP 47823 (discovery) and TCP 47824 (session).
5. An autostart shortcut is created in the public `StartUp` folder, so the agent runs in the
   session of **every user who signs in** (screen capture and the tray icon only make sense in a
   user session).
6. The scheduled task `NetSuppWatchdog` is created and started as `SYSTEM` at boot. Every 2 seconds
   it checks that the agent is alive in the active session and, if not, restarts it there with that
   user's token (`WTSQueryUserToken`).

After installation the student sees only one tray icon:

* tray menu: "Connection status", "About", "Log folder" — **no exit item**, and no window that can
  be closed.
* During any teacher action (viewing, broadcast, class lock, mute, shut down…) no message, warning
  or confirmation appears on the student screen. Every action lands in that device's `audit.jsonl`.
* If a student ends the agent in Task Manager, the system watchdog restarts it within seconds.

---

## 3. Silent install (lab imaging)

```text
netsupp-setup.exe --role student --code 66CSW0 --silent
netsupp-setup.exe --role teacher --silent
```

For remote deployment with Group Policy or a management tool, run the same file with the same
arguments; it asks for UAC itself and there is no script interpreter in the install path:

```text
\\server\netsupp\netsupp-setup.exe --role student --code 66CSW0 --silent
```

The device name defaults to `COMPUTERNAME` and can be changed from the console later.

Notes:

* The class code is shared; one code covers every device in a class, and each device clears it from
  `agent.json` after enrolling.
* After deployment, rotate the code from the console (`netsupp-console rotate-code`).
* Reinstalling on a device that already enrolled keeps the console pin.

---

## 4. Uninstalling

```text
netsupp-setup.exe --uninstall                  # asks: delete the data too?
netsupp-setup.exe --uninstall --purge --silent
```

Apps & features also works: it runs the same installer with `--uninstall`.

Uninstalling removes the watchdog task, the shortcuts, the firewall rules and the Apps & features
entry. A standard student cannot uninstall, because both paths need administrator rights.

---

## 5. Upgrading

```text
netsupp-setup.exe --role student --code <CODE> --silent
```

Files are replaced; the data folder, identity and pin stay untouched, so the device reconnects
without a new code. Deleting the data folder forces re-enrollment.

---

## 6. Firewall

The installer creates the rules with `netsh`, invisibly. For a manual install:

```powershell
# student (inbound)
New-NetFirewallRule -DisplayName "NetSupp Agent Discovery" -Direction Inbound `
  -Protocol UDP -LocalPort 47823 -Action Allow -Profile Domain,Private
New-NetFirewallRule -DisplayName "NetSupp Agent Session" -Direction Inbound `
  -Protocol TCP -LocalPort 47824 -Action Allow -Profile Domain,Private
```

Do not open the `Public` profile.

---

## 7. Health check after installation

1. `netsupp-console.exe diagnostics` → support level and network state.
2. In the dashboard the device should appear within 15 seconds and be a class member **with no
   approval step**.
3. Thumbnail, CPU, memory, user and resolution should be shown.
4. Press "Broadcast"; the teacher screen should appear on the device.
5. Press "Class lock", then "Unlock".
6. `Get-Content "$env:ProgramData\NetSupp\audit.jsonl" -Tail 5` → `command_issued` and
   `command_succeeded` records with an intact chain.

```powershell
# on the student computer
Get-ScheduledTask -TaskName NetSuppWatchdog | Format-List State
Get-Process netsupp-agent | Select-Object Id, SessionId, MainWindowTitle   # no window
```

---

## 8. Explicit limits of the student build

* **A local administrator can** stop the watchdog, delete the task or refuse to load a driver.
  Preventing a local admin without a signed driver is impossible; claiming "nobody can close it" in
  this release would be false. For a student on a standard account, ending the agent in Task
  Manager is effectively pointless (it restarts automatically).
* "Class lock" is a **full-screen overlay**: it covers the desktop and clicks on it, but it does not
  block keyboard/mouse input at the system level. Real input blocking needs a signed KMDF driver
  (`DRIVER_DESIGN.md`).
* Shut down/restart/sign out run with the user's privilege; on a computer where Group Policy
  removed that right, a clear error returns to the console.
* The installer was built on this machine and the path-sensitive parts (writing `agent.json` and
  creating a shortcut with the product name) were tested with `netsupp-setup.exe --self-test`; a
  full install (UAC, creating the SYSTEM task, testing with a student account) needs administrator
  access and a second account, and has not been done in this release.