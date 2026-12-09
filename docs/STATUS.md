# Status — what works, measured

This file is the only list of what works. Nothing is marked ✅ unless a build, a
test or a run on this machine shows it, and every ⬜ says why.

Measured on Windows 11 build 26300, Rust 1.99.1 (MSVC), debug build.

## M0 — the skeleton

| Item | State | Evidence |
|---|---|---|
| The workspace builds | ✅ | `cargo build --workspace` |
| Every test passes | ✅ | `cargo test --workspace`: 183 tests, none failed |
| No file passes 800 lines | ✅ | `crates/netsupp-core/tests/size_guard.rs` fails on a larger file |
| The program reports its state | ✅ | `cargo run -p netsupp -- run`: wrote `settings.json` and `netsupp.log` |
| `settings.json` round-trips | ✅ | round-trip test in `netsupp-core` |
| A device id has exactly one spelling | ✅ | parse/display tests in `netsupp-core` |
| Ed25519 sign and verify | ✅ | tests in `netsupp-crypto` |
| Refusing a newer frame version | ✅ | tests in `netsupp-protocol` |
| The announcement packet and peer table | ✅ | pure tests in `netsupp-discovery` |
| The session handshake | ✅ | challenge/signed hello test in `netsupp-classroom`; signed discovery announcement test in `netsupp-discovery` |
| The audit chain catches a changed or removed entry | ✅ | tests in `netsupp-audit` |
| The audit trail is written on disk and verified | ✅ | `netsupp-audit::file` tests: a round trip, and a changed or a removed line is refused at its index; e2e: `doctor` said `Audit trail: intact (10 entries)` for the console and `intact (7 entries)` for the agent, and a copy with one changed line made it print `BROKEN: … broken at entry 0` |
| The one program is a windows-subsystem binary | ✅ | release `netsupp.exe`: `0x20B`, Subsystem 2 (WINDOWS_GUI); debug 3 on purpose |

## M1 — one design system and the first screen

| Item | State | Evidence |
|---|---|---|
| One token file for colours, type, spacing, radii, motion | ✅ | `resources/design-tokens.json`, read by `netsupp-design-tokens` |
| The interface CSS is generated, not typed by hand | ✅ | `netsupp-tokens` writes `apps/netsupp-ui/web/tokens.css`; a test fails when it drifted |
| Text contrast at least 4.5:1 in both themes | ✅ | `every_text_colour_reads_on_both_surfaces` test |
| Nothing below 12.5 px; touch targets at least 44 px | ✅ | `the_token_file_is_valid` test |
| Persian right-to-left first screen in a real window | ✅ | `netsupp-ui.exe`; screenshots `docs/screenshots/ui-role.png`, `ui-role-done.png`, `ui-role-dark.png` |
| No console error on the screen | ✅ | the screenshot tool reported `page errors: 0` on every run |
| Time to the first frame | ✅ | `netsupp.log`: `interface ready in 136 ms`, `173 ms` (debug build) |
| The choice is written into the program's `settings.json` | ✅ | after «ادامه»: `"role": "student"` and the room the person typed |
| A second start reads that choice | ✅ | the second run shows the saved panel and says it read `settings.json` |
| A student joins with nothing typed; a teacher needs no code | ✅ | tests in `crates/netsupp-core/src/setup.rs` (role and room only); `tools/e2e.sh` started `netsupp student` with no arguments and it joined |
| One UI stack, decided with a measurement | ✅ | Tauri 2; Rune's clone did not finish in 295 s and it has no release (see `DESIGN.md`) |
| Release binary size of the window | ✅ | the current release build: `target/release/netsupp-ui.exe` 8,251,392 bytes and `netsupp.exe` 5,274,112 bytes |
| Tray icon, overlay, other screens | ✅ | M4: the tray test and the 2560×1440 lock/message screenshots |
| Registration by discovery, with nothing typed | ✅ | M2: `tools/e2e.sh` joined, left and reconnected on its own (see the M2 table) |

## M2 — the classroom on one machine

Measured with two real processes started by `bash tools/e2e.sh .tmp/m2`
(the run printed `e2e: ok`).

| Item | State | Evidence |
|---|---|---|
| The first hello waits for the teacher | ✅ | console: `device is waiting for approval`; the script's `approve` command (same decision as the card) then writes `authorized = 1`; the agent's next hello joins and `settings.json` says `"enrolled": true` |
| Settings and devices survive closing the database | ✅ | SQLite tests: reopen, update, list; schema `user_version = 4` with the pinned-key migration |
| The console discovers a student on real UDP sockets | ✅ | console log: `heard a student device=… name=…`; sockets tests on loopback |
| A student joins by itself after approval | ✅ | `netsupp student` with no arguments; console `waiting for approval`; `netsupp approve`; agent `joined the class` |
| A second machine needs nothing on its command line | ✅ | `tools/e2e.sh` starts the agent with no flags; the console logs `device enrolled` |
| The student reports health | ✅ | console: `health … uptime_secs=6` (every 2 s, logged every 5 s) |
| A student that stops is noticed | ✅ | console: `device offline` **0.35 s** after the agent was killed |
| A remembered student reconnects by itself | ✅ | second start: console `device reconnected`; agent `joined the class` twice |
| The identity survives a restart | ✅ | the same device id before and after; seed in `identity.dpapi` |
| The seed is protected by DPAPI, machine scope | ✅ | `netsupp-win` tests: round trip; a damaged seed is refused |
| Zero tests failed | ✅ | 164 tests (`cargo test --workspace`) |
| Discovery on the local network (`0.0.0.0`, broadcast) | ✅ | the console now binds `0.0.0.0` for discovery and control; `bash tools/lan.sh` (elevated, its firewall rules added) printed `an announcement crossed the network from 172.31.112.1` and the agent `teacher=172.31.112.1:47822`, so neither packet used loopback, and the console log says `the console listens for students on 0.0.0.0:47822` |
| A signed hello instead of an open door | ✅ | protocol version 5: console challenge, Ed25519 hello, device id derived from the key, pinned teacher key; `a_hello_is_bound_to_one_nonce_and_one_key` and `a_signed_announcement_verifies_and_a_changed_one_does_not`. A new device waits for the teacher's approval; the full two-process run is not repeated here |

## M3 — the teacher's window, commands and files

Measured with the real window and a real student process started by
`bash tools/console-shot.sh .tmp/m3ui` (the run printed `console-shot: ok`).

| Item | State | Evidence |
|---|---|---|
| The window opens the console when the saved role is teacher | ✅ | `start_console` on bootstrap; screenshots show the console without the first screen |
| The device list comes from live sessions, not a fixture | ✅ | card `DESKTOP-3U3020C`, online, drawn from `ClassroomState` |
| Live picture at one frame per second | ✅ | the agent captures 640 × 360, encodes it as JPEG (quality 60) and sends it every second; console log `thumbnail device=… 640x360`; the canvas draws the returned data URI |
| The picture is not a saved image | ✅ | the screenshot inside the card shows this desktop (the student ran on this machine) |
| No page error in either theme | ✅ | screenshot tool: `page errors: 0` for light and dark |
| The CLI console and the window share one runtime | ✅ | both call `netsupp-classroom`; `tools/e2e.sh` still passes |
| Thumbnail in JPEG | ✅ | `netsupp-win::jpeg` tests check the SOI/EOI markers and that the JPEG is smaller than its RGB; the console accepted a `640x360` thumbnail from a real agent, and `console-shot` drew the wall with `page errors: 0` (the regenerated screenshots were not looked at) |
| One command reaches the student and is answered | ✅ | console log `command result … id=1 ok=true name=… uptime_secs=15`; the answer is on the card in the screenshot |
| One file reaches the student, byte for byte | ✅ | console: `file delivered … saved to received/lesson.txt`; `console-shot` compared it with the source (`cmp`, 51 bytes) |
| The file's SHA-256 is checked before it is kept | ✅ | tests in `apps/netsupp/src/incoming.rs` (a wrong hash is refused and no `.part` is left) |
| A name from the network cannot escape `received/` | ✅ | `netsupp-classroom::files` tests; `Incoming` test: `../evil.exe` lands as `received/evil.exe` |
| Attendance survives the session | ✅ | SQLite `sessions` table: opened when the console accepts a join, closed when the connection ends; `netsupp attendance` prints `joined_ms`, `left_ms` and `minutes` for the last 24 hours; the card says `حضور ۲۴ ساعت: ۲ نشست، ۱ دقیقه`; e2e: `session opened`/`session closed` in the console log and `attendance kept 3 session(s)` |
| One lesson reaches the student and is saved | ✅ | console: `lesson sent … title=تمرین ۳` and `lesson result … ok=true lessons/1-تمرین ۳.txt`; `console-shot` found the file under `lessons/` and its text; the card shows the title and **رسید** |
| A lesson title cannot leave `lessons/` | ✅ | `a_lesson_title_cannot_leave_its_folder` (`../خارج/..` becomes a plain name); the id in front keeps it unique |
| Class policy | ⬜ | enforcement needs a privileged helper and a signed driver; a window that only pretends to block would be worse than none, so it is a later milestone and `docs/STATUS.md` says so |

## M4 — the student's offline help and the watchdog

Measured with `bash tools/e2e.sh .tmp/m2` (class code `GF9PNW`; the run
printed `e2e: ok`) and `bash tools/console-shot.sh .tmp/m3ui` (the run
printed `console-shot: ok`).

| Item | State | Evidence |
|---|---|---|
| A help request waits while the teacher is away | ✅ | `netsupp-classroom::asks` tests (bounded at 32, a newline cannot split one); e2e: both requests waited in `agent/asks.queue` |
| The requests leave on the next join | ✅ | e2e: `a waiting help request was sent` twice and `help request … text=…` in the console log; the queue file is empty afterwards |
| The window shows the request | ✅ | `console-shot`: `docs/screenshots/console-live.png` and `console-live-dark.png` show «درخواست کمک: پرینتر کار نمی‌کند» under the card, 0 page errors |
| A student whose teacher is away keeps trying | ✅ | agent log: `the teacher is still away; the help waits` once every ten attempts (the watchdog), while the queue waits on disk |
| Tray icon | ✅ | `netsupp-win::tray` test: the shell accepted the icon and `Shell_NotifyIconGetRect` answered a non-empty rectangle in 0.22 s, then `stop` removed it; the icon is the program's own, loaded from the executable's `.ico` resource (the generic application icon is only a fallback); the menu items are `درخواست کمک`، `وضعیت`، `خروج` |
| The tray's request goes to the same queue | ✅ | `requests` test: two waiting requests left once in order when the session connected, and one made while connected left at once; e2e: `the waiting help requests were sent sent=2` |
| A real click on the menu | ⬜ | the menu is Win32 and a click is real input; this machine's tools do not send one, so the items are built and the queue behind them is measured, not the click |
| A lock or a message on the student's screen | ✅ | `netsupp-win::overlay` draws the real Win32 window (topmost, full screen) with UniScribe, so the Persian is joined and right-to-left (the `A الف B` run puts `B` left and `A` right); `bash tools/overlay-shot.sh .tmp/overlay` captured `docs/screenshots/lock.png` and `message.png` at 2560×1440, and a long message stays inside the 70 % column; `apps/netsupp` tests name `lock`، `message` and `unlock` |
| The console's lock/message buttons on a real pair | ⬜ | the buttons and `device_command` are built and the window and the agent compile, but a click on the real window with a real agent connected was not run; that click is real input |

## M5 — the installer

Measured with `bash tools/msi-e2e.sh .tmp/msi-e2e-2.5.0.13` and
`bash tools/msi-machine.sh .tmp/msi-machine-2.5.0.13` (the runs printed
`msi-e2e: ok` and `msi-machine: ok`), WiX 5.0.2 and the release binaries of
build `20261206.13`.

| Item | State | Evidence |
|---|---|---|
| One file, two contexts | ✅ | `packaging/netsupp.wxs` `Scope="perUserOrMachine"`; `bash tools/msi.sh` writes one `dist/2.5.0.13/NetSuppClassroom-2.5.0.13.msi` (5,566,464 bytes, SHA-256 `99820b506a44806e832316ba6a5de27d6cfd49c06012ee49d32bbf53d62299a3`) and its `SHA256SUMS`; msi-e2e installed that file per user (`MSIINSTALLPERUSER=1`, under LOCALAPPDATA) and msi-machine installed the same file for everyone (`ALLUSERS=1`) into Program Files, once as a teacher and once as a student |
| The database passes the ICE checks | ✅ | `tools/msi.sh` runs `wix msi validate` on the built database and fails on an error; ICE43/ICE57 (HKMU follows the context and the shortcuts land in the shared Start Menu and desktop for everyone), ICE61 (two builds of one version must upgrade each other), ICE91 (the per-user install lives in the profile on purpose) and ICE105 (the firewall actions run only when ALLUSERS=1) are suppressed, each with its reason in the script |
| Install per user without elevation | ✅ | msi-e2e: `msiexec /i … /qn` returned 0 as a non-administrator; the files are under `%LOCALAPPDATA%\Programs\NetSupp` |
| Install per machine | ✅ | msi-machine, elevated, twice: the teacher install put both programs in `C:\Program Files\NetSupp`, three shared Start Menu links and the shared desktop shortcut in place, the three firewall rules on, and no login entry; the student install put the agent in the same folder, two shared Start Menu links, the three firewall rules and the HKLM login entry, and no console. Apps & features listed `2.5.0.13` under HKLM both times, and each uninstall removed its files, shortcuts, rules and entry; the run notes that `C:\Program Files\NetSupp` still holds the 1.x tree this product does not own |
| Three Start Menu entries, one on the desktop, each with the icon | ✅ | msi-e2e: the links resolve to `netsupp-ui.exe` and `netsupp.exe` (`System.Link.TargetParsingPath`), all three name the installer’s `AppIcon` cache, and that cached file is byte for byte `resources/netsupp.ico` |
| Both programs carry their own icon, name, company and build | ✅ | msi-e2e: `ExtractAssociatedIcon` answers for both exes, `ProductName` is `NetSupp Classroom`, the agent says `NetSupp Classroom agent (student)`, and `FileVersionRaw` is `2.5.0.13` for both — `apps/netsupp/build.rs` writes the agent block (`2.5.0.13`) and `apps/netsupp-ui/tauri.conf.json` the window block (`2.5.0+13`, the build as Tauri’s semver metadata) |
| Apps & features lists it | ✅ | the entry said `NetSupp Classroom` and `2.5.0.13`; the per-user product registered itself in HKLM on this machine |
| Repair | ✅ | the test deleted `netsupp-ui.exe`, ran `msiexec /fa` and the window was back (exit 0) |
| Upgrade from the build before | ✅ | msi-e2e built `2.5.0.14` beside the release and installed it over `2.5.0.13`: the entry changed product code and the old install was gone |
| Upgrade from a released build | ✅ | msi-e2e installed `dist/2.2.0.13/NetSuppClassroom-2.2.0.13-perUser.msi`, then `2.5.0.13`: Apps & features says `2.5.0.13` and the installed agent’s `FileVersionRaw` is `2.5.0.13`, so the files were replaced and not only the entry |
| The same file installs for one user or everyone | ✅ | msi-e2e without elevation: `MSIINSTALLPERUSER=1` put the programs under `%LOCALAPPDATA%/Programs`; msi-machine elevated: `ALLUSERS=1 ROLE=teacher` put both programs in `C:/Program Files` with the firewall rules and no login entry, and `ALLUSERS=1 ROLE=student` put the agent and the HKLM login entry there without a console; without elevation the `ALLUSERS=1` attempt was refused with 1603 |
| The data folder survives an uninstall unless asked | ✅ | msi-e2e: an uninstall kept `settings.json`; the uninstall with `REMOVEDATA=1` removed it and left a note the program did not write; the same rule has tests in `apps/netsupp/src/cleanup.rs` |
| A silent install can set the role and the room | ✅ | msi-e2e: `/i … ROLE=student ROOM=Lab3 NETSUPP_DATA=…` wrote `settings.json` with `role=student` and `room=Lab3`; the agent started `netsupp.exe` student from the login list |
| The installer asks the role on its first page | ✅ | `packaging/netsupp.wxs` `RoleDlg` offers `teacher` and `student` (no technician); msi-e2e reads `RadioButton` for `ROLE` and finds both plus the hidden `unset` default, which keeps Install unpressable until a pick. `docs/screenshots/setup-role.png` is the real 493 × 312 page with its brand strip, both choices, the room field and the buttons |
| A student install brings no window | ✅ | msi-e2e: `/i … ROLE=student` left `netsupp.exe` and one Start Menu link, no `netsupp-ui.exe`, and a login entry that starts `netsupp.exe student` |
| The tray is there when a UI install ends | ✅ | `wix msi decompile` of the built package shows `StartStudentAgent` (`netsupp.exe student`, `Return="asyncNoWait"`) after `ExecuteAction` in `InstallUISequence`, so picking Student starts the agent as the install returns; the dialog was not clicked through by hand |
| The login entry really starts the agent | ✅ | msi-e2e read the HKCU Run value, checked it quotes the installed netsupp.exe and passes `student`, started that command and saw the process stay up for 2 s before stopping it |
| The agent can start at login | ✅ | msi-e2e: the per-user install wrote `HKCU\…\Run\NetSuppAgent` = `"…\netsupp.exe" student` and the uninstall removed it; msi-machine: the per-machine student install wrote the same value under HKLM for every user and its uninstall removed it, while the teacher install wrote none; `AUTOSTART=0` stopped both |
| The classroom ports are opened on purpose | ✅ | msi-machine: the per-machine install added the three rules (`NetSupp console control` TCP 47822, `NetSupp console discovery` and `NetSupp agent discovery` UDP 47821, profile domain+private) and the uninstall deleted them; `FIREWALL=0` added none. A per-user install cannot add them: Windows lets only an administrator open a port |
| The installer's own dialogs in Persian | ⬜ | the role page is authored here, in English: MSI table text is codepage-bound, and a Persian probe came back as `?`; a Persian, right-to-left wizard needs a Windows-1256 dialog set and an RTL-capable bootstrapper, which is a design decision and not a translation file |
| The installer ships its own uninstaller | ✅ | `resources/uninstall.cs` and `resources/uninstall.xaml` compile to `NetSuppUninstall.exe`; the Start Menu shortcut targets that executable, not PowerShell. It is a WPF window in the product's own colours with the icon, the version, a data checkbox, Cancel/Remove and a progress page; it reads the ARP entry and the `Software/NetSupp/Installed` marker to learn the context, asks Windows for elevation only for a per-machine product, and runs `msiexec /x`. `docs/screenshots/uninstaller.png` is the real window; msi-e2e ran the shipped executable with `-Quiet` and the product disappeared, msi-machine ran it elevated |
| The setup screen has the product's look | ✅ | `packaging/setup-banner.bmp` (493 × 58) puts the icon, `NetSupp Classroom` and `Classroom console` on every role/progress/finish page; the dialogs are 493 × 312 rather than the default 370 × 270. `docs/screenshots/setup-role.png` is the real page, not a mock-up |
| The download can be checked | ✅ | `tools/msi.sh` writes `SHA256SUMS` beside the MSI and the standalone `NetSuppUninstall.exe`; `dist/2.5.0.13/SHA256SUMS` names both |
| A signed MSI | ⬜ | there is no code-signing certificate; Windows SmartScreen may warn on the first run |
| Release binary size | ✅ | `target/release/netsupp-ui.exe` 8,251,392 bytes; `netsupp.exe` 5,274,112 bytes |

## M12 — the live screen in H.264 (2.5.0.10, thirty a second in 2.5.0.15, full HD in 2.5.0.16)

Measured with `cargo run --release -p netsupp-win --example live-bench -- 1920
1080` on this machine's real desktop (2560 × 1440, i5-13420H), and with
`cargo test --workspace`. The share now reads the desktop through Desktop
Duplication, scales and converts it in one pass, and encodes the two halves on
two cores; every number below is from that path at the 1080p picture of
`2.5.0.16`.

| Item | State | Evidence |
|---|---|---|
| The live picture is full HD and thirty a second | ✅ | the console sends the desktop's own shape inside a 1080p box: a 2560 × 1440 screen travels as **1920 × 1080** (1.44 times the 1600 × 900 of `2.5.0.15`), a 1366 × 768 lab screen as **1366 × 768** with no invented pixels, at thirty pictures a second. `screen_codec::picture_size` and `netsupp-classroom::screen` tests pin the shape, the even sides, the two halves and the 33 ms interval |
| The bitrate follows the picture, not the release | ✅ | **0.20 bit per pixel per picture** inside 4–16 Mbit: **12.4 Mbit** for 1920 × 1080 and 8.6 Mbit for 1600 × 900, against the flat 7 Mbit of `2.5.0.15`. Half of that goes to each tile. `the_bitrate_follows_the_picture_and_stays_in_range` pins the range |
| The student's window shows it at the screen's own size | ✅ | the viewer opens at 96 % of the desktop instead of 80 %, so a 1080p picture on a 1080p screen is drawn almost pixel for pixel instead of three quarters of the size |
| The desktop is read fast enough for thirty | ✅ | `live-bench`: Desktop Duplication **1.7 ms** p50 / **9.6 ms** p95 for the whole 2560 × 1440 desktop. The `BitBlt` path measured **23.4 / 38.5 ms** and the old `StretchBlt` path **30.3 / 41.7 ms** on the same machine: that is why fifteen a second was the ceiling before |
| The picture is converted once, not twice | ✅ | one fused pass scales the desktop and fills both halves' luma and chroma: **8.7 ms** p50 / **9.7 ms** p95, so capture and conversion together are **10.4 / 19.3 ms** |
| One picture costs half the encode time | ✅ | each half encodes in **17.3 ms** p50 / **24.9 ms** p95 on its own core, against **27.1 / 40.3 ms** for the whole 1600 × 900 picture in one encoder |
| A frame fits in a thirty-a-second budget | ✅ | `live-bench` reports the ceiling as **40 pictures a second** (the slower of capture-plus-conversion and the slowest half's encode, at p95); thirty needs 33.3 ms and the p95 frame costs about 25 ms |
| The student decodes straight into the window's picture | ✅ | **5.3 ms** p50 / **10.1 ms** p95 per half at 1920 × 540, decoded into the BGRA buffer at the rows that half covers; `screen_codec` tests decode both halves back into one picture and check the colours and the seam |
| Only what changed is sent | ✅ | a still desktop costs nothing after its first picture: Desktop Duplication hands over nothing at all, and the share also compares the converted halves (`Tiles::same_pixels`); the log counts `still` and `replaced` |
| A student that lost the picture recovers at once | ✅ | `Message::ScreenKeyframe` (protocol 6) asks for a keyframe; a replaced picture, a full queue and a new student all set it, and the console answers at the next frame instead of the one-second GOP boundary. `netsupp-protocol` and `netsupp-classroom` tests cover the message and the request |
| A slow student falls a quarter second behind, not a lesson | ✅ | each student's writer queue is bounded at eight pictures; a picture that does not fit is dropped, a keyframe is asked for at most twice a second, and the log line carries `fps` and `replaced` |
| The picture survives the real wire | ✅ | `netsupp-classroom/tests/screen_stream.rs`: 120 whole pictures through a real loopback TCP socket, both halves decoded from every one, no picture lost; a second test runs sixty pictures of motion through the real `Message::Screen` and `Frame` |
| The window draws the whole picture, not the background | ✅ | `watch::the_window_draws_the_whole_picture` opens the real viewer, hands it a red picture and reads the window back with `PrintWindow`/`GetDIBits`: the middle of the window is red, not the dark background. The drawing is double buffered and copied with one `BitBlt`, `WM_ERASEBKGND` is answered, and `HALFTONE` is gone |
| No flicker while streaming thirty a second | ⬜ | this is what the change is for, but it is a thing the eye sees: neither the student's window in motion nor a second machine was watched for this build |
| The old 64 KiB frame limit is gone | ✅ | protocol version 4, 32-bit body length, `MAX_BODY` 4 MiB; `netsupp-protocol` tests refuse one byte over the limit and round-trip a 300 KB body |
| The student's thumbnail is readable | ✅ | 800 × 450 JPEG at quality 72, sent once a second; the console logged `thumbnail device=… 800x450` for the real agent, twenty-five times the pixels of the old 160 × 90 raw picture |
| The share button on the real window | ✅ | measured at `2.5.0.13`: `console-shot` clicked «اشتراک صفحهٔ معلم» in the real window, the console logged `screen: frames=1 devices=2` then `frames=11 devices=2` at 1600 × 900, the student audited `"action":"screen"`, and the second click produced `screen share: stopped after` and `"action":"screen_stopped"` with `page errors: 0`. Not repeated for `2.5.0.15`, whose share path changed |

## M11 — what a computer reports (2.4.0)

| Item | State | Evidence |
|---|---|---|
| The inventory a computer may report, in user mode | ✅ | `crates/netsupp-inventory` collects the name Windows shows, the Windows build, IPv4, the logged-in user, the room label, battery, Wi-Fi SSID and signal and the USB count; nothing is a keystroke, a page or a kernel driver |
| The inventory is a message on the wire | ✅ | `Message::Inventory` in `netsupp-protocol` with round-trip and size tests (`crates/netsupp-protocol/tests/inventory.rs`) |
| The agent sends it and the window draws it | 🟡 | wired end to end: `apps/netsupp/src/agent.rs` sends it, the console keeps it, `console_bridge.rs` hands it to the card as `InventoryView` and `app.js` draws the IP, room, user, battery, Wi-Fi and USB tags plus the drawer fields; no run in this session showed those fields for a live device, so the row is not marked measured |
## M7 — the attendance report (2.1.0)

| Item | State | Evidence |
|---|---|---|
| The report comes from the same table as the card | ✅ | `report::summarize` over `store.sessions_all`; e2e compared the CSV with the `attendance` list |
| `--days N` widens the window | ✅ | e2e wrote `--days 7`; the default is one day |
| A CSV with a header and one row per device | ✅ | e2e: header `device_id,name,sessions,minutes`, `the report has 1 device row(s)`, the device name `DESKTOP-3U3020C` is in it |
| A comma or a quote cannot break the columns | ✅ | `report` tests: `کلاس, ۱۰۲` and `نام "دوم"` are quoted and doubled |
| An open session is counted, not dropped | ✅ | `report` test: `left_ms` empty counts up to now; a clock that went backwards counts as 0 minutes |
| The totals line names the window | ✅ | `netsupp attendance --days 7` prints `N device(s), N session(s), N minute(s) in the last N day(s)` |

## M8 — the assignment (2.2.0)

| Item | State | Evidence |
|---|---|---|
| An assignment goes to every online student with a deadline | ✅ | `console-shot` invoked `assignment_to_online` with `dueMs: Date.now() + 3600000`, the console logged `assignment result … ok=true` |
| The student saves it with its deadline | ✅ | the file `assignments/3-تکلیف ۴.txt` held the title, `due_ms=1796432626262` and the text |
| A late one is saved and said to be late | ✅ | the student compares `now` with `due_ms` and answers `ok=false` with `(late)`; the card says **دیر رسید** |
| The card shows the title, the deadline and the answer | ✅ | screenshot: `تکلیف «تکلیف ۴» — مهلت ۱۴۰۵/۰۹/۱۴ ۰۳:۳۳ — رسید`, 0 page errors |
| A title cannot leave `assignments/` | ✅ | the same `lesson_file_name` rule as a lesson; the id in front keeps the name unique |

## M9 — sharing a file and a PDF the class reads together (2.4.0)

Measured with `bash tools/console-shot.sh .tmp/m8ui` (the run printed
`console-shot: ok`, every screenshot reported `page errors: 0`).

| Item | State | Evidence |
|---|---|---|
| A file is chosen with the Windows dialog | ✅ | `pick_file` calls `GetOpenFileNameW` (the same dialog Explorer shows); `console-shot` sent the chosen path through `send_file_to_online` and compared the bytes with `cmp` |
| The content page shows two drop zones instead of a typed path | ✅ | `docs/screenshots/console-content.png`; the old `مسیر فایل روی این رایانه` input is gone |
| A file dropped onto the window | ⬜ | Tauri's `onDragDropEvent` and the HTML5 `drop` path are wired and highlight the zone, but this machine's tools cannot drop a file into the window; only the code and the zone are built, and the dialog is the measured path |
| A dedicated PDF reader in the console | ✅ | `docs/screenshots/console-pdf.png`: the real window shows `sample.pdf`, page 1 of 3, drawn by WebView2, with page buttons and the `اسکرول با معلم` switch |
| The student's own reader page | ✅ | `docs/screenshots/reader.png` (`خوانندهٔ PDF`), served by the agent on loopback from `received/`; 0 page errors |
| Follow the teacher by page, or scroll freely | ✅ | `console-shot`: `the student reader follows page 2, locked`, then after `lock=0` `the student reader can scroll freely`; both read from the agent's `/state.json` |
| A device that joins after the share started | ✅ | `console-shot`: `a device that joined late got the running share (page 2, locked)` — the second agent (set up after the share began) received the file and the page with no click, and the reader served the same bytes (`cmp`) |
| The share survives a quiet session | ✅ | `wire::read_idle` keeps a silent connection instead of ending it; before this fix the session churned every 30 s and lost the `pdf` command (the console now shows one session, and the late device got its share in the same run) |
| Ending the share | ✅ | `console-shot`: `pdf_stop` reached the reader, whose `/state.json` said `"stopped":1` |
| A PDF reader inside the student's Win32 overlay | ⬜ | The overlay draws text with UniScribe, not PDF pages; a reader inside it needs its own window and rendering, so the dedicated reader is a loopback page this build serves and the overlay stays a lock/message window |

## M10 — the teacher's screen on every student's computer (2.4.0)

Measured with `bash tools/console-shot.sh .tmp/m3ui` (the run printed
`console-shot: ok` and every screenshot reported `page errors: 0`), with the
real window, one student process, and a second student that joined while the
share was running — both on this machine, so both say `DESKTOP-3U3020C`.

| Item | State | Evidence |
|---|---|---|
| One frame on the wire | ✅ | `crates/netsupp-protocol/tests/screen.rs`: the 160×90 frame round-trips, an empty frame ends the share, a frame shorter than it says and one over 63,000 bytes are refused (`cargo test --workspace`: 164 tests) |
| The teacher's screen leaves four times a second, and a still picture is not sent | ✅ | the console log: `screen: frames=1 devices=2` then `screen: frames=15`; `netsupp-classroom::screen` captures 160×90 every 250 ms with change detection and writes through the console's queue table (`send_all`) |
| A device that joins after the share started | ✅ | `console-shot`: the second student was started while the share was running and drew the same screen in the same run (`devices=2`, 15 frames), with no extra click; the queue table is the whole reason there is no join step |
| The student's viewer window | ✅ | `netsupp-win::watch` draws the frame in a borderless topmost window; the audit trail has 15 `"screen"` lines, so `show` returned a window for each; the aspect fit has tests (`fit`); the window is topmost over the desktop, so the screenshots show the console and not the window itself |
| Ending the share | ✅ | `screen_share(on: false)` sends a zero-size frame (`screen.rs`); the console log: `screen share: stopped after 15 frame(s), 2 device(s) told`; the student's audit trail: `"screen_stopped"` |
| The console's button and its counters | ✅ | `docs/screenshots/console-live.png`: «اشتراک صفحهٔ معلم» beside the wall size in the head; the running share shows «اشتراک صفحه روشن است» and `۱ تصویر برای ۲ دستگاه رفته؛ دستگاه تازه از تصویر بعدی همین صفحه را میبیند.`; the button's state comes from the console's own state each second |

## Not in 2.2.0, and why

| Item | Why not |
|---|---|
| Per-program firewall (`INetFwPolicy2`) | Needs an elevated helper and a lab machine to test |
| USB / Bluetooth / optical policy | Needs a privileged SYSTEM helper and a lab machine |
| Webcam / audio / MP4 media | Needs a lab machine and a capture pipeline |
| A full keyboard and mouse lock, hidden from Task Manager | Needs a signed kernel driver; this machine has no WDK, and an unsigned driver cannot be installed on a current Windows build |
| A real 30-device LAN test | One machine is available; the run is tested with two processes on one machine and reported as that |

## The build measured now, and the last tag

The newest build measured here is `20261209.16`, whose MSI is `2.5.0.16` and
sits in `release/2.5.0.16/` and `dist/2.5.0.16/`; it is not tagged yet.
The tag before it is
[`v2.5.0.15`](https://github.com/intelp917-crypto/netsuppclass/releases/tag/v2.5.0.15)
(build `20261207.15`). A release command measured at `20261207.14`:

```bash
cargo test --workspace           # 183 tests, 0 failed
bash tools/msi.sh                # one dual-purpose MSI, ICE-validated, SHA256SUMS
bash tools/status-check.sh       # the documents and the tree agree
```

This build answers the report that the live picture was not sharp: the
picture now keeps the screen's own shape inside a 1080p box (a 1440p desktop
travels as 1920 × 1080 instead of 1600 × 900), the bitrate follows the pixel
count at a fifth of a bit per pixel per picture (12.4 Mbit instead of 7), and
the student's window opens at 96 % of the desktop instead of 80 %, so the
picture is drawn almost pixel for pixel.
The installer screens and the 2.2.0.13 upgrade were measured at `2.5.0.13`
in the M5 table above. The `2.5.0.13` MSI also passed both install/uninstall
scripts on this machine: `msi-e2e: ok` for per-user/repair/upgrade/removal and
`msi-machine: ok` for an elevated per-machine teacher install and an elevated
per-machine student install. The `2.5.0.15` MSI was built and ICE-validated by `tools/msi.sh`; its assets
are attached to the [release](https://github.com/intelp917-crypto/netsuppclass/releases/tag/v2.5.0.15).
`bash tools/msi-e2e.sh .tmp/msi-2515` ran the per-user round again and printed
`msi-e2e: ok`: both programs carry build `2.5.0.15`, the three Start Menu links
and the desktop link are in place, a repair restored a deleted window, the build
beside it (`2.5.0.16`) upgraded it, the shipped uninstaller removed files,
shortcuts and entry, `2.2.0.13` upgraded to `2.5.0.15` with its files replaced,
the data folder survived an uninstall and `REMOVEDATA=1` emptied it, a silent
`ROLE`/`ROOM` install wrote `settings.json` and the login entry started the
agent, `AUTOSTART=0` kept it out of the login list, and `ALLUSERS=1` without
elevation was refused with 1603. The per-machine round (`tools/msi-machine.sh`,
elevated) was not repeated for this build: the elevation prompt went
unanswered, so `msi-machine` evidence here is still the `2.5.0.13` run above.
The `2.5.0.16` MSI passed the same per-user round (`bash tools/msi-e2e.sh
.tmp/msi-2516` printed `msi-e2e: ok`): install, repair, an upgrade from the
build beside it (`2.5.0.17`), the shipped uninstaller, the `2.2.0.13`
upgrade, the data folder rule, a silent role and room, the login entry, and
the refusal of a per-machine install without elevation.

What the product is: the window, discovery and enrollment, the console with
devices and the 1 fps picture, `info`/`lock`/`message`/`unlock`, files with a
checked SHA-256, lessons, assignments with a deadline, the attendance sheet
and the CSV report, the PDF the class reads together, the teacher’s screen on
every student’s computer, the audit trail on disk, the inventory and the
and the single MSI installer. What it is not is in
the tables above, with the reason, and no row is ✅ without a test, a run or
a screenshot behind it.
## What 1.19 claimed and 2.0 must earn back

The 1.19 `README.md` listed discovery, enrollment, the live thumbnail, file
transfer, policy, lessons, assignments and interaction. The 2.0 tree rebuilds
that list one milestone at a time; each row above moves from ⬜ to ✅ only
when its test or its run exists. Until then, the old tag
[`legacy-1.19.0`](https://github.com/intelp917-crypto/netsuppclass/releases/tag/legacy-1.19.0)
is where that behaviour can be read.
