# NetSupp Classroom 2.0

<p align="center">
  <img src="National_University_of_Skills.png" alt="National University of Skills, Karaj (Shahid Beheshti)" width="128">
  <br>
  <sub><b>National University of Skills</b> — Karaj (Shahid Beheshti)</sub>
</p>

A classroom management program for Windows teaching labs: one program for the
teacher's console and the student's agent, one Persian right-to-left interface,
one standard MSI installer.

> **Status: 2.0 rewrite in progress — M0, the first screen (M1), the classroom on one machine (M2), the teacher's live window with commands and files (M3), the student's agent (M4), the installer for both scopes (M5), the attendance report (M7), assignments (M8), the shared PDF (M9), the teacher's screen (M10) and the technician's view (M11).**
> The 1.19 tree was deleted on purpose and is kept only as the tag
> [`legacy-1.19.0`](https://github.com/intelp917-crypto/netsuppclass/releases/tag/legacy-1.19.0),
> so nothing is lost but nothing old is carried into the new tree.
> `docs/STATUS.md` is the only honest list of what works: nothing is marked
> there unless a build, a test or a run on this machine shows it.

---

## Why a rewrite

The 1.19 tree had grown into five monoliths (a 3751-line `state.rs`, a
1650-line `native.rs`, a 1415-line `api.rs`, a 63 KB `app.js`) and two
contradicting interfaces: a Persian dashboard in WebView2 and an English
native window, while `README.md` promised Persian right-to-left and
`DESIGN.md` promised English left-to-right. No screenshot could tell which
promise the product kept.

2.0 starts from the opposite rules:

1. **Small files.** No source file may pass 800 lines; a test fails if one
   does. A file that needs more is two files.
2. **One interface.** One Persian, right-to-left design system, drawn by one
   window.
3. **One standard install.** An MSI that appears in *Apps & features*,
   installs per machine or per user, upgrades and uninstalls like any other
   Windows program.
4. **Honesty.** Every capability in `docs/STATUS.md` is either measured on
   this machine or marked as not built, with the reason.

---

## 0. The first screen

The program opens on this screen and the choice is written into the
program's own `settings.json`; the next start reads it back.

| | |
|---|---|
| ![First screen](docs/screenshots/ui-role.png)<br>**Which role?** — both computers, nothing chosen yet, «ادامه» is disabled | ![Choice saved](docs/screenshots/ui-role-done.png)<br>**Saved** — the program wrote `settings.json` and says so |
| ![Dark](docs/screenshots/ui-role-dark.png)<br>**Dark** — the same tokens, following the system setting | |

Measured on this machine (debug build): the window drew its first frame in
**136–173 ms**, the page logged **0 console errors**, and `settings.json`
held `"role": "student"`, `"class_code": "ABC123"`. A second start shows the
same panel and says it read it from `settings.json`.

The screen is served by `apps/netsupp-ui/web` and drawn by Tauri 2 over
WebView2, which every supported Windows 10/11 machine already has.

---

## 0.1 The classroom on one machine (M2)

Two real processes, the real sockets and the real SQLite file:

```bash
cargo build -p netsupp
bash tools/e2e.sh .tmp/m2
```

The run does this and checks each line in the programs' own logs:

1. the console makes a six-character class code (`NKG48K` in the run above)
   and keeps it in `settings.json`;
2. the student's agent announces itself on real UDP sockets, is heard and
   joins with the code — the console logs `device enrolled`;
3. a second agent with a wrong code is refused, and its `settings.json` is
   not marked enrolled;
4. the student sends health every two seconds (`uptime_secs=6`);
5. killing the agent makes the console log `device offline` **0.35 s** later;
6. starting the agent again joins **without the code**, with the same device
   id, because the seed is in `identity.dpapi` under DPAPI.

Measured limits, kept in `docs/STATUS.md`: the console binds loopback only, so
Windows Firewall is never opened and the real local network is a later
milestone; the class code crosses the socket unencrypted and the hello is not
signed yet.

---

## 0.2 The teacher's console window (M3)

| | |
|---|---|
| ![Console](docs/screenshots/console-live.png)<br>**The console** — class code `YZWKPC`, the student online with its live screen, the answer to the `info` command, the lesson row, the attendance line and `lesson.txt` marked **رسید** | ![Console dark](docs/screenshots/console-live-dark.png)<br>**The same window in dark** — same tokens, no page errors |

The screenshot above is not a mock-up: `tools/console-shot.sh` starts the real
window as the teacher, reads the code the window made, starts a real student
agent with that code in another folder, and waits until the console has drawn
a picture. The picture inside the card shows this desktop, because the student
ran on this machine.

The runtime is one crate (`netsupp-classroom`): `netsupp teacher` and the
window start the same console, so there is no second implementation to drift.
The picture is 160 pixels wide and plain RGB (43,200 bytes), which fits one
protocol frame without bundling a JPEG encoder.

`tools/console-shot.sh` also does what the buttons do: it asks the student
`info` through the window command and sends `lesson.txt` through the same
command. The checks are on what arrived: the console logged
`command result … ok=true`, the student saved both bytes under
`received/lesson.txt` after checking the SHA-256, and the script compared
the files itself. A wrong hash, an out-of-order chunk, a chunk over 48 KiB
or a name that would escape `received/` is refused by tests, not by hope.

The same window sends a lesson: one title and a body of up to 1024 bytes go
to every online student in one command. The student writes it under
`lessons/<id>-<safe title>.txt` and answers with the path; the console card
shows the title and **رسید** when it is saved, or the reason it was refused.
`tools/console-shot.sh` sends `تمرین ۳` through the window command, finds the
file the student wrote and checks its text.

Every join is also a row in the console's SQLite file: the `sessions` table
keeps the device, the name, `joined_ms` and `left_ms`, and the row is closed
when the connection ends (the session guard closes it on an error path too).
The card shows `حضور ۲۴ ساعت: N نشست، M دقیقه`, an open session counts up to
now, and `netsupp attendance` prints the same rows from the command line. The
figure is the last 24 hours, not "today", so it needs no time-zone guess.

## 0.3 The student's offline help (M4, first part)

A request for help must survive the teacher being away. The student's tray
icon is the real caller: `netsupp-win::tray` puts it in the notification
area with `درخواست کمک`، `وضعیت` and `خروج`, and `apps/netsupp`'s `requests`
sends what the tray asks through the session's own writer queue. The queue
behind it is `netsupp-classroom::asks`: one line per request in `asks.queue`
beside the student's settings, at most 32 of them, and a newline inside a
request cannot split it into two. The tray's tooltip changes when the class
is reached or lost.

The icon's test starts it for real and asks the shell where it is:
`Shell_NotifyIconGetRect` answered a non-empty rectangle in 0.22 s, and
`stop` removed it. A script stops the agent with a kill, so `e2e.sh` and
`console-shot.sh` run with `NETSUPP_NO_TRAY=1` and never leave a dead icon
behind.

`tools/e2e.sh` stops the agent, puts two requests in that queue with
`cargo run -p netsupp-classroom --example ask`, and starts the agent again.
The log shows `a waiting help request was sent` twice; the teacher's console
logs `help request … text=…`; and the queue file is empty afterwards.
`tools/console-shot.sh` does the same against the real window, and the
screenshots show «درخواست کمک: پرینتر کار نمی‌کند» under the student's
card, with 0 page errors.

A student whose teacher is away keeps trying, and the watchdog says so in the
log once every ten attempts instead of once a second while the requests wait.

Not here yet, and said so in `docs/STATUS.md`: class policy, which needs a
privileged helper and a signed driver; a window that only pretends to block
would be worse than none.

---

## 0.4 The installer (M5)

One WiX source, `packaging/netsupp.wxs`, builds the two MSIs from the same
release binaries: one per user and one per machine. `tools/msi.sh` reads the
version and the build count and stamps the fourth field of the MSI version,
so two builds of 2.4.0 still upgrade each other:

```bash
cargo build --release -p netsupp -p netsupp-ui
bash tools/msi.sh
# dist/2.4.0.4/NetSuppClassroom-2.4.0.4-perUser.msi
# dist/2.4.0.4/NetSuppClassroom-2.4.0.4-perMachine.msi
# dist/2.4.0.4/SHA256SUMS
```

Both programs say what they are in Explorer and in their Properties tab:
`ProductName` is *NetSupp Classroom*, the window is the console, the agent
says *NetSupp Classroom agent (student)*, the company is the university, and
both files carry `resources/netsupp.ico` as their icon. The window block
comes from `apps/netsupp-ui/tauri.conf.json`, the agent block from
`apps/netsupp/build.rs` (`tauri-winres`), so a file header and an installer
cannot drift apart. The installer also puts «کنسول معلم» on the desktop,
next to the two Start Menu entries.

The fourth number is the build, in the MSI and in both files: the agent says
`2.4.0.4` in its Properties tab and the window says `2.4.0+4` (Tauri accepts
only a semantic version, and `+3` is its build metadata; the numeric file
version is `2.4.0.4` in both). `tools/msi.sh` also runs `wix msi validate` on
both databases and fails the build on an ICE error, and writes `SHA256SUMS`
next to the MSIs so a school can check the download.

`tools/msi-e2e.sh` measures what a build cannot show. It installs the
per-user MSI as a non-administrator (`msiexec /i … /qn` returned 0, the
files landed under `%LOCALAPPDATA%\Programs\NetSupp`, and the Start Menu
folder got «کنسول معلم» and «عامل شاگرد»), reads the entry in
Apps & features, deletes `netsupp-ui.exe` and repairs it with `msiexec /fa`,
installs the 2.4.0.5 build, sees the product code change and the old files
go, installs the released `2.2.0.13` MSI first and then upgrades it to this
build (the files are replaced, not only the entry), and checks the data
policy: an uninstall keeps `%LOCALAPPDATA%\NetSupp`, and `REMOVEDATA=1`
empties the program's own files while leaving a note it did not write. Then
it uninstalls and checks that the files, the three shortcuts and the entry
are gone.

A lab that images thirty machines does not click thirty windows, so the MSI
takes the answers on its command line:

```bash
msiexec /i NetSuppClassroom-2.4.0.4-perMachine.msi /qn \
    ROLE=student CLASSCODE=ABC123 ROOM=LAB3
```

`netsupp setup --role … --code … --room …` is the same rule without an MSI,
and the role, the class code and the room land in the same `settings.json`
the first screen writes. `AUTOSTART=0` keeps the agent out of the login list
(otherwise the installer adds it, so the agent is there when the student sits
down; `netsupp autostart --off` takes it away again), and `FIREWALL=0` keeps a per-machine install from adding the three
rules that open TCP 47822 and UDP 47821 for the classroom.
`tools/msi-machine.sh` measures the half that needs an administrator:
installed for every user the programs land in `C:\Program Files\NetSupp`,
the shared Start Menu and the shared desktop get their shortcuts, and a
per-user install is refused with the sentence the source carries (the two
scopes watch each other through a registry marker, because Windows Installer
skips a related product of the other scope on purpose). Without elevation the
per-machine attempt is refused with 1603, and the run says so.

Not here, and said so in `docs/STATUS.md`: a signed MSI (there is no
code-signing certificate), and the installer's own dialogs are still English
and minimal.

---

## 1. Layout

```text
netsupp/
├── Cargo.toml                    # the workspace, version 2.4.0
├── resources/
│   ├── design-tokens.json       # the one source of colours, type, spacing
│   └── netsupp.ico              # the icon of the window, shortcut and MSI
├── crates/
│   ├── netsupp-core            # device ids, settings, version, Persian text
│   ├── netsupp-design-tokens   # generates web/tokens.css, checks contrast
│   ├── netsupp-protocol        # the versioned wire format
│   ├── netsupp-crypto          # Ed25519 identity and the derived device id
│   ├── netsupp-discovery       # the announcement packet and the peer table
│   ├── netsupp-net             # the state of one peer connection
│   ├── netsupp-store           # what the program remembers
│   ├── netsupp-inventory       # what a console may know about a machine
│   ├── netsupp-audit           # the hash-chained audit trail
│   └── netsupp-win             # the few Win32 calls
├── apps/
│   ├── netsupp                  # the one program (state, log, first start)
│   └── netsupp-ui               # the Tauri window over web/
├── docs/                         # architecture, design, protocol, security, status
└── tools/                        # screenshot and headless-window scripts
```

The dependency rule: `netsupp-core` depends on nothing in this workspace and
`netsupp-protocol` only on it; the programs depend on the rest. No crate
reaches back into the programs.

---

## Build and run

```bash
cargo build                    # debug build of the whole workspace
cargo test --workspace         # 157 tests, plus the 800-line guard
cargo run -p netsupp -- doctor # version, build, data folder, role
cargo run -p netsupp -- run    # M0 state report (settings and log)

# the classroom, two processes on one machine
cargo run -p netsupp -- teacher           # prints the class code
cargo run -p netsupp -- code              # prints the saved code
cargo run -p netsupp -- student --code ABC123
cargo run -p netsupp -- devices           # what the console remembers

# the window with the first screen
cargo build -p netsupp-ui
NETSUPP_DATA_DIR=.tmp/ui-data ./target/debug/netsupp-ui.exe
```

The data folder is `%LOCALAPPDATA%\NetSupp` unless `--data-dir`
(`NETSUPP_DATA_DIR`) says otherwise. It holds `settings.json`, the logs, the
DPAPI-protected seed `identity.dpapi`, and — in the console's folder —
`console.db` with the devices and the SQLite schema version.

```bash
# the design tokens: regenerate the CSS and check nothing drifted
cargo run -p netsupp-design-tokens --bin netsupp-tokens -- apps/netsupp-ui/web/tokens.css

# screenshots of the window (headless Edge for the web assets, the program
# itself for the first screen)
bash tools/ui-shot.sh .tmp/ui.png
bash tools/app-shot.sh .tmp/app.png

# the console window with a real student and a live picture
bash tools/console-shot.sh .tmp/m3ui

# the installer: build both scopes, then install, repair, upgrade and
# uninstall the per-user one (the per-machine install needs an
# administrator and the run reports it refused without one)
cargo build --release -p netsupp -p netsupp-ui
bash tools/msi.sh
bash tools/msi-e2e.sh .tmp/msi
# the per-machine half, run elevated (request_elevation): Program Files,
# the shared shortcuts, and the per-user build refusing to sit next to it
bash tools/msi-machine.sh .tmp/msi-machine
# the documents against the tree: screenshots, sizes, the MSI folder
bash tools/status-check.sh
```

---

## Milestones

| Milestone | Work | State |
|---|---|---|
| M0 | Workspace, small crates, the 800-line guard, `doctor` and `run` | ✅ measured |
| M1 | One design system, the Persian RTL first screen in a real window, the UI stack decision | ✅ measured |
| M2 | Discovery sockets, enrollment with the class code, sessions, SQLite, DPAPI seed | ✅ measured on one machine |
| M3 | Teacher console: devices, live thumbnail, control, files, lessons | 🟡 window, devices, 1 fps live view, the `info` command, one file and one lesson measured; policy is not here |
| M4 | Student agent: tray, watchdog, overlay, offline queue | 🟡 the tray icon, the offline help queue, the teacher's row, the watchdog and the lock/message window measured (right-to-left Persian, captured at 2560×1440); the button on a real pair and policy are not here |
| M5 | MSI installer with WiX (per machine and per user), upgrade, repair, unattended provisioning, autostart and the classroom firewall rules | ✅ both scopes measured end to end (`tools/msi-e2e.sh`: per-user install, Apps & features, three shortcuts with the icon, repair, upgrade from `2.4.0.4` and from the released `2.2.0.13`, data policy; `tools/msi-machine.sh`, elevated: Program Files, shared shortcuts, scope guard, the three firewall rules and the machine login entry with their removal, and `FIREWALL=0`/`AUTOSTART=0` leaving both alone; `ROLE`/`CLASSCODE`/`ROOM` on the install command line write the same `settings.json` the first screen writes), the databases pass `wix msi validate`, and `SHA256SUMS` ships with them; the MSI is unsigned |
| M11 | The technician's view and the inventory (2.4.0) | 🟡 `tools/tech-shot.sh` wrote `technician.png` with this computer's real inventory, audit state and device count, 0 page errors; the inventory message has protocol tests and is wired to the card and the drawer, but no run in this session showed those fields for a live device |
| M6 | End-to-end run, screenshots, release `2.0.0` | ✅ build `20261204.11`: 122 tests, `e2e.sh`, `console-shot.sh` and `msi-e2e.sh` green; [release `v2.0.0`](https://github.com/intelp917-crypto/netsuppclass/releases/tag/v2.0.0) shipped both `2.0.0.11` MSIs |
| M8 | The assignment with a deadline (2.2.0) | ✅ `assignment_to_online` from the window; `console-shot`: the student saved `assignments/3-تکلیف ۴.txt` with `due_ms=…`, the console logged `ok=true`, and the card said `تکلیف «تکلیف ۴» — مهلت ۱۴۰۵/۰۹/۱۴ ۰۳:۳۳ — رسید`; [release `v2.2.0`](https://github.com/intelp917-crypto/netsuppclass/releases/tag/v2.2.0) ships both `2.2.0.13` MSIs |
| M7 | The attendance report for the institute (2.1.0) | ✅ `netsupp attendance --days N --csv <path>` writes the same rows the card shows; `report` tests: a comma or a quote is quoted, an open session counts to now, a backwards clock counts 0; e2e: `the report has 1 device row(s)` with the header, the name and the totals; [release `v2.1.0`](https://github.com/intelp917-crypto/netsuppclass/releases/tag/v2.1.0) ships both `2.1.0.12` MSIs |
| M10 | The teacher's screen on every student's computer (2.4.0) | ✅ `console-shot: ok` with a real student and a second one that joined while the share was running: the console log shows `screen: frames=1 devices=2` and `screen share: stopped after 15 frame(s), 2 device(s) told`, the student's audit trail has 15 `"screen"` lines and `"screen_stopped"`, and the picture is sent only when it changed (four times a second at most); `docs/screenshots/console-live.png` shows the button and its counters beside the wall size |
| M9 | Sharing a file by dialog or drop, and a PDF the class reads together (2.4.0) | 🟡 `pick_file` (the Windows dialog) and `send_file_to_online` measured byte for byte; a dedicated PDF reader in the console (`docs/screenshots/console-pdf.png`) and the student's own reader page (`docs/screenshots/reader.png`); `console-shot`: the student follows page 2 locked, scrolls freely after `lock=0`, a device that joined after the share got it with no click, and `pdf_stop` reached the reader; a drop with the mouse is not measured (the tools here cannot drop a file into the window) |

2.2.0 is the classroom on one Windows lab: the window, discovery and
enrollment, the console with devices and the 1 fps picture, commands, files
with a checked SHA-256, lessons, assignments with a deadline marked late or
on time, attendance in SQLite, the attendance report as a CSV for the
institute, the audit trail on disk and the MSI installer.
Every claim in `docs/STATUS.md` has a test, a real run or a screenshot
behind it.

Not in 2.2.0, with the reason in `docs/STATUS.md`: per-program firewall,
USB/Bluetooth policy, media capture, a full hardware input lock (needs a
signed kernel driver, and this machine has no WDK), and a test across a real
30-device LAN (one machine is available; the run is tested with two
processes).

### The interface stack

Tauri 2 was chosen over Rune after measuring both: the Rune repository clone
alone did not finish in 295 seconds, Rune has no release and must be pinned
to a `dev` commit with global patches to winit, wgpu, naga and accesskit.
Tauri 2 builds here, draws the Persian screen, and needs no browser engine
bundle because WebView2 is part of Windows. The comparison is in
`docs/DESIGN.md`.

---

## Credits

- **Developer:** Siamak Royatvand Ghiasvand
- **Supervisor:** Prof. Baroutkar
- **Institute:** National University of Skills, Karaj (Shahid Beheshti)

© 2026 — institutional license, National University of Skills, Karaj (Shahid Beheshti).
