# NetSupp Classroom

<p align="center">
  <img src="National_University_of_Skills.png" alt="National University of Skills, Karaj (Shahid Beheshti)" width="128">
  <br>
  <sub><b>National University of Skills</b> — Karaj (Shahid Beheshti)</sub>
</p>

A classroom management, monitoring and remote-control platform for Windows teaching labs.

A lightweight, Rust-based Windows classroom management platform with a single Persian (right-to-left) interface, drawn with a bundled Persian font.

> **Status:** release `1.19.0` — every window opens as a **Persian, right-to-left application**
> in WebView2, drawn with the bundled Vazirmatn font (letter joins and ZWNJ intact on a machine
> with no Persian font installed), and the same executable still carries the native GPUI window
> as its fallback (`--native`, for a computer with no WebView2 runtime). The wizard and the
> console share one design: dark brand rail, white sheets, hairline borders, one indigo accent,
> nothing below 12.5 px. A lesson is now one object: start it, see whether the room is ready,
> work, close it, and hand over the report it wrote (`docs/LESSON.md`). The class policy has
> three modes — banned programs only, only these programs, or report-only — and lives in the agent's own
> database (`docs/POLICY.md`). The agent and the class code survive Faronics Deep Freeze: the identity
> is derived from the machine, and the code lives next to the executable, so a frozen lab needs no
> reinstall and no new enrollment after every reboot ([`docs/DEEPFREEZE.md`](docs/DEEPFREEZE.md)).
> No cmd window opens behind the program (GUI subsystem + attach to
> the parent console), the application icon is embedded in the executables, and the installer
> draws a two-panel wizard (brand rail on the right + work area, five screens, all Persian — see §0.1). Phase 6A (class interaction) was already built on protocol v4
> (hand, got it / not yet, poll, ticker) and is exercised by `tools/e2e.ps1`. The end-to-end path
> "automatic discovery → enrollment with a code → automatic approval → health report → live
> thumbnail → remote control → file transfer → teacher screen broadcast → class lock and bulk
> action" has been tested on this machine (real input injection is simulated with
> `input_test_mode`, not against the host desktop). The student agent is a **tray-only** program:
> no window, no exit button, no prompt for teacher actions; a system watchdog restarts it.
> The real boundaries of that protection (and what needs a signed driver) are in
> [`docs/SECURITY_MODEL.md`](docs/SECURITY_MODEL.md).

---

## 0. Screenshot tour

Every image below was produced by the program itself, not drawn by hand: the wizard with
`netsupp-setup.exe --render-preview` (2× scale) and the console from the dashboard it serves,
on the `1.9.0` build (`tools/screenshot.mjs` drives the browser at a fixed 1800×1240).
The student device in the console shots is a real agent on this machine, enrolled with the
class code and reporting over the same protocol the classroom uses.

### 0.1 Installer — `netsupp-setup.exe`

| | |
|---|---|
| ![Computer role: student](docs/screenshots/setup-student.png)<br>**Computer role** — student selected, the class-code field and its hint are ready | ![Computer role: teacher](docs/screenshots/setup-teacher.png)<br>**Computer role** — teacher selected, the card explains what the console does |
| ![Install progress](docs/screenshots/setup-progress.png)<br>**Install** — real percentage in the status line and a progress bar; the primary button locks to “Working…” | ![Installation complete](docs/screenshots/setup-success.png)<br>**Finish** — the success screen owns the page: check, message, Finish |

### 0.2 Lesson card — «جلسهٔ درس»

![Lesson card](docs/screenshots/lesson-panel.png)

One card starts the lesson, shows the class readiness («۱ آماده · ۰ هشدار · ۰ ایراد»),
the timeline with offsets and the two report downloads. The same run is a real console
with a real agent enrolled by code; the assignment timer in it was started from the API.
| ![Uninstall](docs/screenshots/setup-uninstall.png)<br>**Uninstall** — what leaves the computer and what stays in `ProgramData\NetSupp` | |

### 0.2 Teacher console

The console's window is this Persian dashboard (all five views driven by the live state, audit
chain and discovery engine). The interface is entirely right-to-left: the brand rail sits on
the right, navigation and labels are Persian, and every number, address and class code stays
left-to-right inside its own span so it reads the way it is typed.

| | |
|---|---|
| ![Dashboard](docs/screenshots/console-dashboard.png)<br>**Dashboard** — class code, discovery state, counters, bulk actions and one card per student device | ![Devices](docs/screenshots/console-devices.png)<br>**Devices** — every discovered device as a row: student, address, OS, state, CPU, memory, last seen |
| ![Classes](docs/screenshots/console-classes.png)<br>**Classes** — defined classes beside the create form | ![Events](docs/screenshots/console-events.png)<br>**Events** — the tamper-evident audit log with its chain status |
| ![About](docs/screenshots/console-about.png)<br>**About** — credits, version and build, and what is supported on this computer | |

> **Why the words join correctly.** The page carries its own `@font-face` (Vazirmatn, ~50 KB per
> weight) and no rule that can hold Persian uses `letter-spacing` or `word-break: break-all:
> spacing between letters is what breaks the cursive joins and turns a word like «اینجوری» into
> «این ج وری». Latin-only fields (IP addresses, ports, the class code, version numbers) sit in a
> `.ltr` monospace span; everything else is shaped by the browser's Persian text stack.
>
> The installer wizard is Persian now too: its GDI+ strings are translated, every Persian block
> is drawn with `StringFormatFlagsDirectionRightToLeft` and the brand rail is mirrored to the
> right, so a tick keeps its shape while the layout flips. The agent's tray menu (status, About,
> log folder, raise hand and its balloons) is Persian too; it is drawn by Win32, so it is checked
> by building, not by the off-screen renderer.

---

## 1. What this software does

| Capability | State | Note |
|---|---|---|
| Automatic device discovery on the local network (no internet) | ✅ tested | UDP broadcast + multicast + loopback, no IP entry |
| Stable, encrypted identity per device | ✅ tested | Ed25519 + X25519 + ChaCha20-Poly1305 |
| One-time enrollment with a six-character code, key pinned | ✅ tested | Reconnects without a code, even after a console restart |
| Automatic approval of student devices (code = permission) | ✅ tested | No approval click; the approval is written to the audit log |
| Live device list, connection state, health (CPU/memory/user/resolution) | ✅ tested | Event-driven updates over SSE |
| Live screen thumbnail (1 fps, 400 px) | ✅ tested | DXGI Desktop Duplication with a GDI fallback; ~11 KB per frame, 0.9 ms average per grab here |
| Higher-quality live view of one device (10 fps, 960 px) | ✅ built | "Live view"; the agent keeps 10 fps only while Desktop Duplication is the backend and caps itself at 6 fps on GDI |
| Remote mouse/keyboard control (scan codes, three modes, instant stop, 60 s timeout) | 🟡 E2E with test mode | Protocol v2; real injection on a LAN/desktop is untested; UIPI limits documented |
| File transfer with 256 KiB chunks, per-chunk CRC and whole-file SHA-256, extension/size policy | ✅ tested | Console share folder; 700 KiB in 3 chunks with matching hashes; `.exe` refused |
| Bulk send and durable offline queue with automatic delivery after reconnect | ✅ tested | `POST /api/group/share`; queue in SQLite; agent restart tested |
| Assignment collection: the agent packs one folder as a verified ZIP bundle and the console stores it per device | ✅ unit-tested (packer, core ZIP writer, independent `zip` reader, console receiver); card rendered, not exercised with a real bundle | «تکالیف کلاس» card in the devices view, and `POST /api/device/{id}/command {"command":"collect","folder":…}`; see [`docs/FILE_TRANSFER.md`](docs/FILE_TRANSFER.md) |
| Banned-program policy: the teacher keeps one list, every agent stops matching programs every two seconds and reports the violation | 🟡 built and measured with a real agent (a renamed `ping.exe` stopped, a restart still enforced the list, a violation panel); the list is signed with the console key and verified against the pinned key; deny list only, process names only, stored in a JSON file | «برنامه‌های ممنوع» card, `POST /api/policy`, [`docs/POLICY.md`](docs/POLICY.md) |
| Foreground activity timeline: the agent samples the window in front every second and the device panel lists the recent spans | 🟡 built and tried with a real agent on this machine (one span, `freebuff`, rendered in the panel); polling, not `WinEventHook`; nothing persisted | [`docs/ACTIVITY.md`](docs/ACTIVITY.md) |
| Class assignment run: title, language and a timer, with the student's tray item «تکلیف را تمام کردم» and a first-to-finish ranking | ✅ built; storage ranking, the window edges and the agent's run state are unit-tested, and the start/close routes were called against a running console; no hand-in from a real student machine yet | «تکلیف کلاسی — تایمر» card in the devices view, `POST /api/assignment/start`, `POST /api/assignment/close`; see [`docs/ASSIGNMENTS.md`](docs/ASSIGNMENTS.md) |
| Programming toolchains reported per device (Python, C/C++ GCC/Clang/MSVC, Java, .NET, Node, Go, Rust, Pascal, SQLite) | ✅ detection unit-tested; the inventory field and the device-card row are built, not yet seen with a real agent | Presence only in `PATH` and well-known install folders ([`docs/ROADMAP.md`](docs/ROADMAP.md), phase 9A) |
| Transfer resume after a disconnect (protocol v3) | ✅ tested | Checkpoint every 8 chunks in `.parts`; E2E cut a 12 MiB transfer mid-flight and resumed |
| Management commands: message, lock, sign out, shut down, restart, system inventory | ✅ tested (lock/message/inventory) | No prompt or message on the student device |
| "In front" on every device — the process and window title the student has focused | ✅ tested | One sample per 5 s health report, title flattened and capped at 80 characters; protocol v5 |
| Class snapshot — a fresh frame from every connected device, saved with an index | ✅ tested on one device | `POST /api/snapshot`; folder + `index.json` under the data directory ([`SNAPSHOT.md`](docs/SNAPSHOT.md)) |
| Bulk actions: class lock, unlock, mute, view all, shut down/restart all | ✅ tested (class lock) | Multi-select or "every connected device" |
| Teacher screen broadcast to every device (fan-out) | ✅ tested | Capture and JPEG once, droppable delivery; 8 frames to 1 device in E2E |
| Full-screen broadcast viewer on the agent (no WebView2) | ✅ built | Win32 + `StretchDIBits` |
| Attendance report with CSV export | ✅ tested | `/api/attendance.csv` |
| Native installer with role choice and institute mark | ✅ built | `netsupp-setup.exe`; no PowerShell/cmd, direct UAC; a real install on this machine is untested |
| Tray-only agent + system watchdog | ✅ built | No window; closing it in Task Manager restarts it within seconds |
| Classes, grouping and device assignment | ✅ built | Stored in SQLite |
| Audit log with a hash chain (tamper-evident) | ✅ tested | JSONL + SHA-256 chain |
| Class interaction: hand, got it / not yet, poll, quick test, ticker (protocol v4) | ✅ tested | E2E: vote recorded, p95 = 6 ms, ticker with revision, audit on both sides ([`docs/INTERACTION.md`](docs/INTERACTION.md)) |
| Native GPUI console window (fallback, no WebView2) | ✅ launch tested | D3D11.1; the default window is the Persian dashboard, `--native` asks for this one ([`docs/GPUI_CONSOLE.md`](docs/GPUI_CONSOLE.md)) |
| Installer without flicker + automatic per-user fallback without UAC | ✅ built | [`docs/INSTALLER.md`](docs/INSTALLER.md) |
| Application icon (projector and class) in exe, shortcut and tray | ✅ tested | `resources/netsupp.ico`, 7 sizes (16–256) |
| No cmd window when started from a shortcut or after install | ✅ tested | Windows subsystem + `attach_parent_console` |
| Persian, right-to-left interface on one design scale, every window | ✅ unit guard + visual review | [`docs/DESIGN.md`](docs/DESIGN.md) |
| Session mode: free/practice/exam/presentation + timer with automatic end | ✅ tested (E2E) | Exam mode locks the devices and unlocks them at the end; presentation starts the broadcast |
| Media (webcam/audio/MP4), program/internet/USB policy | ⬜ phases 6C–8 | Design in `docs/ROADMAP.md` |
| Full keyboard/mouse input lock and hiding from Task Manager for an admin user | ⬜ | Needs a signed driver; today only the full-screen overlay exists |
| Kernel driver | ⬜ phase 8 | Documented skeleton only; not compiled here (no WDK) |

---

## 2. Quick start (development)

```powershell
# build
cargo build -p netsupp-console -p netsupp-agent

# 0) teacher console with the native GPUI window
.\target\debug\netsupp-console.exe

# 1) teacher console (headless, for tests)
.\target\debug\netsupp-console.exe --headless --config .\.tmp\console

# 2) read the class code from the console
#    http://127.0.0.1:47830/api/state  →  snapshot.enrollment_code

# 3) enroll the student agent (once)
.\target\debug\netsupp-agent.exe --config .\.tmp\agent enroll --code 66CSW0

# 4) run the agent
.\target\debug\netsupp-agent.exe --config .\.tmp\agent run
```

The device then joins the class **with no approval step** (the class code is the
permission; set `require_approval: true` in `console.json` to go back to manual
approval) and its live thumbnail appears. In automated tests, start the agent with
`--no-tray` so no tray icon is created.

A real install on a classroom computer (teacher or student role):

```powershell
.\installers\build-setup.ps1 -Exe     # builds dist\NetSuppClassroom-Setup.exe
# then run the installer on the target computer and pick a role
```

The installer is native: `netsupp-setup.exe` uses the GUI subsystem, opens no PowerShell
or cmd window, asks for UAC itself and draws the wizard with GDI+. Shortcuts are created
with `IShellLinkW` and UTF-16 paths, so the product name survives intact. Silent install:
`netsupp-setup.exe --role student --code ABC123 --silent`.

Run the console with its native window:

```powershell
.\target\release\netsupp-console.exe
```

Full details in [`docs/BUILD_INSTRUCTIONS.md`](docs/BUILD_INSTRUCTIONS.md) and
[`docs/INSTALLATION_GUIDE.md`](docs/INSTALLATION_GUIDE.md).

---

## 3. Repository layout

```text
netsupp/
├── Cargo.toml                 # workspace + release profile (LTO fat, panic=abort, strip)
├── crates/
│   ├── netsupp-core           # shared types, ids, configuration, Jalali calendar, number formatting
│   ├── netsupp-protocol       # binary format, 12-byte header, messages, channels
│   ├── netsupp-security       # Ed25519 identity, handshake, AEAD, DPAPI, rate limiter
│   ├── netsupp-discovery      # UDP packets, announcer, collector, peer table, interfaces
│   ├── netsupp-network        # TCP handshake, prioritised session, heartbeat, reconnect
│   ├── netsupp-storage        # SQLite (rusqlite bundled, WAL)
│   ├── netsupp-audit          # tamper-evident hash chain
│   ├── netsupp-windows-compat # detection, DXGI/GDI capture, metrics, SCM, WTS
│   └── netsupp-localization   # UI catalogue, Persian formatting helpers kept for reports
├── apps/
│   ├── netsupp-console        # teacher console (axum on 127.0.0.1 + native GPUI window)
│   │   └── src/broadcast.rs   # capture once, broadcast to every session
│   └── netsupp-agent          # student agent: tray, broadcast viewer, class lock overlay
│       ├── src/tray.rs        # tray icon without an exit item
│       ├── src/watchdog.rs    # SYSTEM watchdog; relaunch in the user session
│       ├── src/broadcast.rs   # full-screen teacher screen viewer
│       └── src/overlay.rs     # full-screen class/exam lock overlay
├── drivers/netsupp-driver     # KMDF driver skeleton (outside the workspace; needs WDK)
├── apps/netsupp-console/assets # web dashboard served by the console
├── docs/                      # engineering documentation
├── installers/                # build-setup.ps1 (folder and EXE); the wizard lives in apps/netsupp-setup
└── tools/                     # end-to-end test and benchmark
```

The full dependency map is in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

---

## 4. Engineering principles

1. **Performance:** zero polling while idle; everything is event-driven. Bounded queues with
   backpressure; screen frames are droppable so control never queues behind video.
2. **Compatibility:** every modern API sits behind runtime detection with a safe fallback
   (DXGI → GDI, for example). An optional subsystem failing never takes the program down.
3. **Modularity:** each subsystem is its own crate with a versioned contract; the binary
   protocol is versioned with a minimum supported version.
4. **Security:** no TLS/PKI; pinned Ed25519 identities + X25519 ephemeral handshake + AEAD
   with directional counters (anti-replay). Details in
   [`docs/SECURITY_MODEL.md`](docs/SECURITY_MODEL.md).
5. **Honesty:** every unfinished capability is marked ⬜ with the technical reason.

---

## 5. Measured numbers (this machine)

Windows 11 build 26300, 12 cores, **debug** build, agent streaming 1 fps:

| Process | Working set | Private bytes | Threads | Handles | CPU (10 s) |
|---|---|---|---|---|---|
| `netsupp-agent` | 23.2 MB | 3.7 MB | 9 | 207 | 0.34% of one core |
| `netsupp-console` | 18.7 MB | 3.4 MB | 6 | 226 | 0.07% of one core |

Method and targets in [`docs/PERFORMANCE_BENCHMARKS.md`](docs/PERFORMANCE_BENCHMARKS.md).

**Release** binary sizes (built from this repository): agent `2.11 MB`, console
`4.83 MB`, single-file installer `6.76 MB`. No Electron or browser engine is loaded by the
agent.

---

## 6. Documentation

| Document | Subject |
|---|---|
| [ARCHITECTURE](docs/ARCHITECTURE.md) | layers, dependency map, execution model, decisions |
| [ROADMAP](docs/ROADMAP.md) | phases and the real state of each capability |
| [DESIGN](docs/DESIGN.md) | tokens, type scale, colour rules, review path |
| [WINDOWS_COMPATIBILITY](docs/WINDOWS_COMPATIBILITY.md) | support matrix, detection, profiles |
| [NETWORK_PROTOCOL](docs/NETWORK_PROTOCOL.md) | binary format, handshake, channels, priority |
| [DISCOVERY_ENGINE](docs/DISCOVERY_ENGINE.md) | UDP packets, timing, multi-interface, relay |
| [SECURITY_MODEL](docs/SECURITY_MODEL.md) | identity, enrollment, sessions, threats, audit |
| [DRIVER_DESIGN](docs/DRIVER_DESIGN.md) | why a driver, surface area, signing, state |
| [PERFORMANCE_BENCHMARKS](docs/PERFORMANCE_BENCHMARKS.md) | method and results |
| [BUILD_INSTRUCTIONS](docs/BUILD_INSTRUCTIONS.md) | toolchain, build, troubleshooting |
| [INSTALLATION_GUIDE](docs/INSTALLATION_GUIDE.md) | console/agent install, service, firewall |
| [TESTING_GUIDE](docs/TESTING_GUIDE.md) | unit, integration and end-to-end tests |
| [DEVELOPMENT_GUIDE](docs/DEVELOPMENT_GUIDE.md) | code rules, adding a message or command, style |

---

## 7. Credits

- **Developer:** Siamak Royatvand Ghiasvand
- **Supervisor:** Prof. Baroutkar
- **Institute:** National University of Skills, Karaj (Shahid Beheshti)

The institute mark appears in the installer, the console sidebar and the About view
(`National_University_of_Skills.png`).

The same details are shown in the About view and can be configured for future releases
through `netsupp_core::about::AboutInfo`.

© 2026 — institutional license, National University of Skills, Karaj (Shahid Beheshti).
