# Roadmap — NetSupp Classroom

States: ✅ built and tested · 🟡 built but not fully tested · ⬜ not built

> This document describes **what actually exists**. Nothing is marked ✅ unless the code is in
> this repository and a test or a real run confirms it.

---

## Phase 1 — Core foundation ✅

| Item | State | Note |
|---|---|---|
| Cargo workspace with 9 crates and 2 programs | ✅ | `cargo build` green |
| Core abstractions (ids, configuration, platform types) | ✅ | `netsupp-core` |
| Windows compatibility detection | ✅ | registry + `RtlGetVersion`, Modern/Legacy/Unsupported profiles |
| JSON configuration with data-directory paths | ✅ | `--config` = data folder |
| Structured errors with `thiserror` | ✅ | each crate owns its error type |
| SQLite foundation | ✅ | WAL, versioned schema |
| UI foundation | ✅ | design tokens, Jalali calendar, number formatting |
| Chained audit log | ✅ | `netsupp-audit` |

## Phase 2 — Automatic discovery ✅ (a real end-to-end product)

| Item | State | Note |
|---|---|---|
| Student agent as a service/process | 🟡 | persistent process ✅; SCM install ✅; service install untested |
| UDP discovery (broadcast + multicast + loopback) | ✅ | integration test over loopback |
| Stable device identity | ✅ | Ed25519 in a DPAPI-protected file |
| One-time enrollment with a six-character code | ✅ | two-way HMAC, code cleared after success |
| Key pinning and reconnect without a code | ✅ | test: console restart/reconnect with no code |
| Device list and connection-state monitoring | ✅ | SSE + live view |
| Reconnect with exponential backoff | ✅ | policy in `netsupp-network` |
| Device disconnect detection | ✅ | last-packet deadline + event |

**End-to-end test performed:** headless console + agent on this machine → discovery in < 7 s,
enrollment, approval, health report (CPU/memory/user/resolution), an 11 KB thumbnail, then a
console restart and automatic reconnect with no code.

## Phase 3 — Classroom management 🟡

| Item | State |
|---|---|
| Device grid/table with search and filtering | ✅ |
| Classes and device assignment | ✅ |
| Device and student naming | ✅ |
| Approve/block a device | ✅ |
| Automatic approval after proving the class code (no click) | ✅ tested |
| Bulk actions: class lock, unlock, mute, view all, shut down/restart all | ✅ class lock tested |
| Attendance report and CSV export | ✅ tested |
| Management commands (message, lock, sign out, shut down, restart) | 🟡 message and inventory tested; the rest take the same path but were not run on a target machine |
| Hardware/software inventory | 🟡 hardware and OS ✅; software list ⬜ |
| Wake-on-LAN | ⬜ capability detected, magic packet not implemented |
| Dashboard with live statistics | ✅ |

## Phase 4 — Remote control (v0.3.0) 🟡

| Item | State |
|---|---|
| Protocol v2, dedicated Input channel with a 32-slot queue | ✅ unit test |
| `InputBatch` / `InputAck` / `ControlSession` and View/Shared/Full modes | ✅ unit test + E2E |
| `SendInput` injection with scan codes and absolute virtual-desktop coordinates | ✅ built; E2E with `input_test_mode` (never touches the real desktop) |
| Keyboard layout alignment with `WM_INPUTLANGCHANGEREQUEST` | 🟡 built; not tested with a real class and layout switching |
| Mouse-move coalescing every 16 ms; clicks/wheel/keys never dropped | ✅ |
| Instant stop (Escape and a button) + 60 s idle timeout | ✅ E2E |
| Releasing every key/button at session end and on disconnect | ✅ |
| Batched acknowledgement (`InputAck`) and round-trip latency | ✅ (loopback ≈ 0 ms) |
| p95 < 50 ms on a real LAN with 30 devices | ⬜ field test needed |
| DXGI Desktop Duplication as the first capture backend, GDI fallback, automatic re-create after access loss | ✅ tested on this machine (real frames, pointer, JPEG verified by eye) |
| Dirty/move rectangles and DXGI frame reuse for lower CPU | ⬜ the whole frame is sent; see `PERFORMANCE_BENCHMARKS.md` for the measured cost |
| Detailed view raised to 10 fps on the accelerated path (6 fps cap on GDI) | ✅ built; E2E green, a real 30-device field test is still missing |
| Controlling an elevated window / the UAC screen | ❌ UIPI limitation; documented |
| `Ctrl+Alt+Del` | ❌ cannot be injected; only `LockWorkStation` |
| Shared clipboard (4.4) | ⬜ |

**Test performed:** `tools/e2e.ps1` opens a control session, sends 5 events (move, click, key),
confirms `applied=5`, closes the session, checks that input is rejected afterwards and that
`control_started`/`control_stopped` reach the audit log. The agent deliberately does not inject
in this test so the host desktop is untouched; **real injection on a desktop is still untested.**

## Phase 5 — Files and content (v0.4.0) 🟡

| Item | State |
|---|---|
| `FileOffer/Accept/Chunk/Complete/Abort` messages | ✅ unit test + E2E |
| 256 KiB chunks, per-chunk CRC32 + whole-file SHA-256 | ✅ E2E with 3 chunks |
| `.part` file, rename only after the digest matches | ✅ |
| Safe path without traversal and duplicate names | ✅ unit test |
| Extension/size policy from the agent configuration | ✅ E2E (`.exe` refused) |
| Console share folder + listing and single-device send | ✅ E2E |
| Transfer progress in the device view and over SSE | ✅ (UI view not checked by eye) |
| Start/end rows in the `transfers` table | ✅ |
| Bulk send to selected/all devices | ✅ E2E |
| Durable offline queue in SQLite + automatic delivery on connect | ✅ E2E (agent closed and restarted) |
| Resume from a checkpoint after a mid-file cut | ✅ E2E (12 MiB cut mid-flight) |
| Collecting assignments back from students and zipping them | ✅ built; unit-tested (agent packer, core ZIP writer, console receiver, independent `zip` reader on our archive); a real LAN collection is untested |
| «تکالیف کلاس» card in the devices view: folder name, collect the class, live list, download the archive | ✅ built; rendered and read back over DevTools (empty state); not exercised with a real student bundle |
| File cache and fan-out without re-reading the disk | ⬜ |
| 500 MB to 20 devices with one disconnect | ⬜ field test needed |

**Test performed:** a 700 KiB file (three chunks) went from the share folder to
`agentdata/received`, both SHA-256 digests matched, `blocked.exe` was refused before any data
was sent, the bulk send was delivered, and a queued file was delivered automatically after the
agent was closed and restarted. In a separate test a 12 MiB file was cut mid-transfer by
closing the agent and resumed from its checkpoint afterwards (hashes matched). Details:
[`FILE_TRANSFER.md`](FILE_TRANSFER.md) and [`PROTOCOL_V3.md`](PROTOCOL_V3.md).

## Phase 6 — Classroom experience (v0.6.x) 🟡

### 6A Interaction ✅ (v0.6.0)
| Item | State |
|---|---|
| Protocol v4: `Interactive` / `InteractiveReply` / `Ticker` on the Control channel | ✅ unit test + E2E |
| Storage: `interactions`, `interaction_targets`, `interaction_responses` (migration v3) | ✅ unit test |
| One active interaction, closing the previous one automatically, late/invalid answers rejected | ✅ unit test |
| Offline interaction queue and delivery after reconnect | ✅ unit test |
| Teacher view in the native GPUI window (live counts, p95, close, ticker) | ✅ built; appearance not checked by eye |
| Student window (options, raise hand, ticker) + tray item | ✅ built; a real click is untested |
| Acceptance: vote < 1 s, hand p95 < 300 ms | 🟡 loopback: vote and p95 = 6 ms; a 30-device test is needed |
| Anonymous question, private message | 🟡 `anonymous` flag exists in protocol/storage; no UI |
| Automatic grading of the quick test | ⬜ the correct option is stored; no result view |

Details: [`PROTOCOL_V4.md`](PROTOCOL_V4.md) and [`INTERACTION.md`](INTERACTION.md).

### Release 1.0.0 — what is in this package and what is not

This release is **not** the completion of phases 6B–8. What 1.0.0 did was close the delivery
defects that real use exposed:

| Item | State |
|---|---|
| Application icon in the exe, shortcut, taskbar and tray | ✅ tested (7 sizes) |
| No cmd window behind the program or after install | ✅ tested |
| Text layout in GPUI | ✅ unit guard + visual review of the window |
| Installer with a standard-wizard layout (header, steps, role cards, footer) | ✅ reviewed with `--render-preview` |
| Phases 6B (session/timer), 6C (media), 6D (mosaic/pHash), 7 (policy), 8 (signing/updates) | ⬜ not built |

### 6B Session management 🟡 (v1.1.0)
| Item | State |
|---|---|
| Free/practice/exam/presentation as a policy bundle | ✅ tested (E2E) |
| Session timer with automatic end and exam unlock | ✅ tested (E2E) |
| "Session mode" bar in the GPUI window | ✅ built; real clicks untested |
| Seat map and grouping | ⬜ |
| Multiple classes and device assignment | ✅ |
| Attendance and CSV | ✅ tested |

### 6C Media 🟡
| Item | State |
|---|---|
| Teacher screen broadcast (JPEG, fan-out, final frame) | ✅ tested on 1 device |
| 30+ simultaneous viewers and saturation behaviour | ⬜ |
| Webcam through Media Foundation | ⬜ |
| Opus audio (AAC fallback), audio only, video from disk | ⬜ |
| Student-to-teacher streaming and MP4 recording | ⬜ |
| Bandwidth scheduler between thumbnail/webcam/fan-out | ⬜ |

### 6D Teacher view and exams 🟡
| Item | State |
|---|---|
| Thumbnail grid and detailed view | ✅ |
| Priority mosaic and Focus Mode | ⬜ |
| Activity light and pHash duplicate-screen detection | ⬜ |
| Simultaneous snapshot: fresh frame from every connected device, saved with a JSON index | ✅ tested on one device ([`SNAPSHOT.md`](SNAPSHOT.md)) |
| Simple quiz and Exam Lock (overlay + process end + policy) | 🟡 full-screen overlay ✅; the rest ⬜ |

## Phase 7 — Program monitoring and policy (v0.6.0) 🟡
| Item | State |
|---|---|
| Foreground process and window title in the health report (one sample every 5 s, no history) | ✅ tested end to end (protocol v5) |
| Foreground tracking every 1 s as an activity timeline | 🟡 polls instead of using a `WinEventHook`; one sample a second, folded into spans, reported at most every 10 s ([`ACTIVITY.md`](ACTIVITY.md)); the timeline unit tests pass and a real agent filled the console |
| Activity timeline | 🟡 last hour kept in agent memory, newest 12 spans shown per device as «فعالیت اخیر» in the device panel; nothing is persisted |
| Process policy with a mode, `TerminateProcess`, reactions | ✅ `deny` (the original banned list), `allow` (only these programs stay open) and `allow_preview` (report what `allow` would stop, stop nothing): the console stores the mode next to the list, every agent enforces it at start-up and every 2 s, closes matches and reports them ([`POLICY.md`](POLICY.md)); an allow-list only ever targets a program with a visible window in the student's own session, so services and background hosts are out of reach; unit tests plus a real stop, a real preview, an empty-list refusal and an `off` check |
| Policy signed with the console key | ✅ Ed25519 over `netsupp-policy-v1` + issue time + list, verified against the key pinned at enrollment; a foreign signature or an older issue time is refused and audited (`policy_rejected`); unit tests for a good signature, another list, another moment and another key |
| Survives Deep Freeze without being installed again | ✅ the device id and the key are derived from `MachineGuid` + the computer name, so a wipe of `C:\ProgramData\NetSupp` comes back as the same device; the installer also writes the class code next to the agent (inside the frozen image), so the agent enrols itself again with no code and no click — measured on this machine by deleting the data folder and restarting the agent: same device id, one device, authorised ([`DEEPFREEZE.md`](DEEPFREEZE.md)) |
| Deep Freeze state in the device panel | 🟡 the agent reports `deep_freeze` in its health report and the panel shows «دیپ‌فریز: فعال/غیرفعال»; this machine has no Deep Freeze, so the row has only been checked as `false` |
| Policy stored in the agent's SQLite | ✅ the agent opens `agent.db`, the mode, list and issue time live in its settings table, and a `policy.json` from an older version is moved into it once (`policy.json.migrated`); checked by restarting the agent after deleting the file |
| Per-program firewall with `INetFwPolicy2` (internet policy) | ⬜ next |
| "Only allowed sites" through a forced proxy (DoH/QUIC limits documented) | ⬜ |
| USB/Bluetooth/optical policy through a privileged SYSTEM helper | ⬜ needs a lab machine and an elevated helper |
| Acceptance: closing a banned program < 2 s, policy survives a restart, violation panel | ✅ measured on this machine: `ping.exe` copied as `netsupp-policytest.exe` was stopped within 2–3 s (immediately on apply), the policy survived an agent restart and stopped a fresh copy with no console action, and «تخلف‌های اخیر» showed the program, pid and «بسته شد» |

## Phase 10 — Lesson sessions (v1.18.0) 🟡

A lesson is one object around the other features, so the teacher starts and ends one thing and
gets a file at the end, instead of switching five cards. [`LESSON.md`](LESSON.md)

| Item | State |
|---|---|
| Lesson object: start/close, SQLite schema 5 (`lessons`, `lesson_events`), audit | ✅ |
| Lesson timeline of joins, hand-ins, violations, broadcast and policy | ✅ |
| Workshop readiness per device with Persian reasons and «بررسی همه» | ✅ |
| Printable report (HTML, RTL, offline font) and CSV with BOM | ✅ |
| Student HUD (timer, own place, message) and class wall | ⬜ M2 |
| Lesson history and a term export | ⬜ |

## Phase 8 — Security and delivery (v1.0.0) ⬜
| Item | State |
|---|---|
| Ed25519-signed updates + rollout/rollback | ⬜ |
| Authenticode (depends on an organisational certificate) | ⬜ |
| Admin/teacher/assistant roles with Argon2 and PIN | ⬜ |
| Self-signed TLS and loopback-only default bind | 🟡 loopback ✅; TLS ⬜ |
| 100+ scale (lazy view, SIMD, optional relay, self-healing) | ⬜ |
| Optional WDK driver + signing + a with/without-driver table | ⬜ |
| Final package, English guide, teaching scenarios, consent form | ⬜ |

## Phase 9 — Programming assignments (v1.2.0) 🟡

A lab instructor sets one exercise, every student works in their own editor, a clock runs, and
the first hand-in is ranked first. The product's job is the classroom part: who has which
toolchain, how much time is left, and who finished first. Compiling and running the code stays
in the student's own toolchain on the student's own machine: no source is sent anywhere and no
compiler execution is sandboxed here.

### 9A Toolchains this classroom mode recognizes
| Toolchain | Typical course | Detected by | State |
|---|---|---|---|
| Python 3 | first programming course | `python.exe` / `py.exe` on PATH | ✅ detected and reported in the inventory |
| C / C++ (MinGW-w64, MSYS2) | fundamentals, olympiad | `gcc.exe`, `g++.exe` | ✅ |
| C / C++ (LLVM) | modern toolchain | `clang.exe`, `clang++.exe` | ✅ |
| C / C++ (Visual Studio Build Tools) | faculty standard | `cl.exe` | ✅ |
| Java (JDK 8/17/21) | AP-style courses | `javac.exe`, `java.exe` | ✅ |
| C# / .NET | Windows courses | `dotnet.exe`, `csc.exe` | ✅ |
| JavaScript / TypeScript | web courses | `node.exe`, `npm.cmd` | ✅ |
| Go | systems course | `go.exe` | ✅ |
| Rust | systems course | `rustc.exe`, `cargo.exe` | ✅ |
| Pascal (Free Pascal) | legacy curriculum | `fpc.exe` | ✅ |
| Scratch (offline editor) | primary school | install path, no CLI | ⬜ not detected |
| SQL (SQLite / SSMS) | databases | `sqlite3.exe`, `ssms.exe` | ⬜ |

Detection is presence only: a file on `PATH` or in a well-known install folder. The compiler is
never run, so a broken install is still reported as present. Versions (`gcc --version`) are a
follow-up: they need a process spawn with a timeout for every toolchain at inventory time.

### 9B Assignment run: timer and first-to-finish ranking
| Item | State |
|---|---|
| Schema 4: `assignment_runs` (title, language, duration, started_ms, closed_ms) and `assignment_submissions` (run, device, submitted_ms) | ✅ built; the upgrade from 2 to 4 is tested on an existing database |
| `POST /api/assignment/start`, `POST /api/assignment/close` (the run is in the state snapshot, so there is no second copy to fetch) | ✅ built; both called against a running console and read back from `/api/state` |
| Agent side: a Persian tray item «تکلیف را تمام کردم» that only exists while a run is open, and `AssignmentSubmit { run, ts_ms }` | ✅ built; the run state, a late stop and the single hand-in are unit-tested |
| Ranking: sort by `submitted_ms`, ties inside one second share a place; a submission before `started_ms` or after `closed_ms` is refused and audited | ✅ built; ties, the window edges, a double hand-in and a closed run are unit-tested |
| Timer end: submissions refused, the run stays in the list with its final ranking | ✅ built (a run past its window is closed for hand-ins and shows «پایان یافته»); the exact expiry instant is not swept by a background job |
| Dashboard card: title, language, remaining time, the live ranking | ✅ built; rendered at 1800×1240 from a running console with an open run |
| Toolchains shown on the device card («ابزارهای برنامه‌نویسی»), Persian labels, unknown ids shown as-is | ✅ built |
| Honest limit: the timestamp comes from the student's own clock and is only bound to the enrolled session; treat it as a classroom signal, not exam-grade proof | ⚠️ handled as far as a client clock can be: a hand-in more than five minutes from the console's clock is refused with an audit entry, and the UI says the clocks must match |

## Appendix — Production hardening 🟡
| Item | State |
|---|---|
| Release profile (LTO fat, strip, panic=abort) | ✅ |
| Small binaries | ✅ |
| Native installer without PowerShell | ✅ |
| Per-user install without UAC (`--per-user` and automatic fallback) | ✅ built |
| Installer window without flicker (double buffer, redraw only on change) | ✅ built |
| Native GPUI console instead of WebView2 | ✅ start and clean exit tested ([`GPUI_CONSOLE.md`](GPUI_CONSOLE.md)) |
| A real install with UAC and a student account | ⬜ untested |
| "The shortcut does not open the program" fix (stale-shortcut cleanup, error message, focus the running instance) | ✅ built; a real install is untested ([`INSTALLER.md`](INSTALLER.md)) |
| Closing it from Task Manager in a standard account | ⬜ untested |
| Tests on real Windows 7/8/10 | ⬜ **no claim is made about untested support** |
| One shared palette for wizard and console, with a guard test over `ui.rs` | ✅ built ([`DESIGN.md`](DESIGN.md)) |
| Persian, right-to-left console with a bundled Vazirmatn font and one design scale | ✅ built and reviewed with real renders and screenshots (`1.10.0`) |
| Persian console window, audit log, CSV, tray notifications and help catalog | ✅ built; audit actions, details and toasts are Persian, the chain stays verifiable |
| Persian web dashboard (markup, client strings, RTL layout, `?view=` deep links) | ✅ built and photographed from the running console at `1.10.0` |
| Persian installer wizard (GDI+ strings, RTL string format, mirrored brand rail) | ✅ built; the five screens are rendered with `--render-preview` and reviewed by eye (`1.10.0`) |

---

## Next work, in order

1. **Field-test the assignment run** on two real computers: start a run, hand in from the tray,
   check the place and the timer, then a run that ends by itself. Everything in 9B is built but
   no student has pressed the tray item on a real machine yet.
2. **Field-test control** on two real computers on a LAN: typing, dragging, reconnect mid-type,
   and a p95 measurement with 30 devices. Then the clipboard (4.4).
2. **DXGI dirty rectangles** — the backend landed in 1.6.0 and sends whole frames; tracking
   `GetFrameDirtyRects` and re-encoding only the changed screen area is the next saving, and its
   value depends on the field measurement above.
3. **Finish phase 5:** resume after disconnect, bulk send, assignment collection and a 500 MB
   test across 20 real devices.
4. **6B session management polish**, then 6C/6D.
5. **Privileged SYSTEM helper** and then program/internet policy (phase 7).
6. **Real input lock** in a signed driver; today there is only the full-screen overlay and
   software-level control.
7. **Assignment collection in the dashboard** — the protocol, the agent packer and the console
   receiver are built (see `FILE_TRANSFER.md` §4.1), but the teacher can only start it with the
   API today; a card listing `GET /api/assignments` with a download button is the next step.
8. **Persian agent tray menu** — strings are translated (`tray.rs`); it is drawn by Win32 and
   still unchecked in a real session (the tray icon is not part of `--render-preview`).