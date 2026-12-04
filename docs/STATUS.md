# Status — what works, measured

This file is the only list of what works. Nothing is marked ✅ unless a build, a
test or a run on this machine shows it, and every ⬜ says why.

Measured on Windows 11 build 26300, Rust 1.99.1 (MSVC), debug build.

## M0 — the skeleton

| Item | State | Evidence |
|---|---|---|
| The workspace builds | ✅ | `cargo build --workspace` |
| Every test passes | ✅ | `cargo test --workspace`: 60 tests, none failed |
| No file passes 800 lines | ✅ | `crates/netsupp-core/tests/size_guard.rs` fails on a larger file |
| The program reports its state | ✅ | `cargo run -p netsupp -- run`: wrote `settings.json` and `netsupp.log` |
| `settings.json` round-trips | ✅ | round-trip test in `netsupp-core` |
| A device id has exactly one spelling | ✅ | parse/display tests in `netsupp-core` |
| Ed25519 sign and verify | ✅ | tests in `netsupp-crypto` |
| Refusing a newer frame version | ✅ | tests in `netsupp-protocol` |
| The announcement packet and peer table | ✅ | pure tests in `netsupp-discovery` |
| The session state machine | ✅ | tests in `netsupp-net` |
| The audit chain catches a changed or removed entry | ✅ | tests in `netsupp-audit` |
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
| The choice is written into the program's `settings.json` | ✅ | after «ادامه»: `"role": "student"`, `"class_code": "ABC123"` |
| A second start reads that choice | ✅ | the second run shows the saved panel and says it read `settings.json` |
| A student must bring six letters or digits; a teacher clears the code | ✅ | tests in `apps/netsupp-ui/src/setup.rs` |
| One UI stack, decided with a measurement | ✅ | Tauri 2; Rune's clone did not finish in 295 s and it has no release (see `DESIGN.md`) |
| Release binary size of the window | ⬜ | measured in M5 with the installer |
| Tray icon, overlay, other screens | ⬜ | M3 |
| Registration with the class code and discovery | ⬜ | M2; the screen says so instead of pretending |

## Not in 2.0.0, and why

| Item | Why not |
|---|---|
| Per-program firewall (`INetFwPolicy2`) | Needs an elevated helper and a lab machine to test |
| USB / Bluetooth / optical policy | Needs a privileged SYSTEM helper and a lab machine |
| Webcam / audio / MP4 media | Needs a lab machine and a capture pipeline |
| A full keyboard and mouse lock, hidden from Task Manager | Needs a signed kernel driver; this machine has no WDK, and an unsigned driver cannot be installed on a current Windows build |
| A real 30-device LAN test | One machine is available; the run is tested with two processes on one machine and reported as that |

## What 1.19 claimed and 2.0 must earn back

The 1.19 `README.md` listed discovery, enrollment, the live thumbnail, file
transfer, policy, lessons, assignments and interaction. The 2.0 tree rebuilds
that list one milestone at a time; each row above moves from ⬜ to ✅ only
when its test or its run exists. Until then, the old tag
[`legacy-1.19.0`](https://github.com/intelp917-crypto/netsuppclass/releases/tag/legacy-1.19.0)
is where that behaviour can be read.
