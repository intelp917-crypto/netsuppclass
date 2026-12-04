# Status — what works, measured

This file is the only list of what works. Nothing is marked ✅ unless a build, a
test or a run on this machine shows it, and every ⬜ says why.

Measured on Windows 11 build 26300, Rust 1.99.1 (MSVC), debug build.

## The 2.0 skeleton (M0)

| Item | State | Evidence |
|---|---|---|
| The workspace builds | ✅ | `cargo build --workspace` |
| Every unit test passes | ✅ | `cargo test --workspace`: 56 tests in 10 binaries, none failed |
| No file passes 800 lines | ✅ | `crates/netsupp-core/tests/size_guard.rs` fails on a larger file |
| The program starts and reports its state | ✅ | `cargo run -p netsupp -- run`; `doctor` prints version and folder |
| `settings.json` is read and written | ✅ | round-trip test in `netsupp-core` |
| A device id has exactly one spelling | ✅ | parse/display tests in `netsupp-core` |
| Ed25519 sign and verify | ✅ | tests in `netsupp-crypto` |
| The frame format and the version refusal | ✅ | tests in `netsupp-protocol` |
| The announcement packet and the peer table | ✅ | pure tests in `netsupp-discovery` |
| The session state machine | ✅ | tests in `netsupp-net` |
| The audit chain catches a changed or removed entry | ✅ | tests in `netsupp-audit` |
| The one program is a windows-subsystem binary | ✅ | `cargo build --release -p netsupp`: the PE optional header says `0x20B` and Subsystem `2` (WINDOWS_GUI), while the debug binary says `3` (WINDOWS_CUI) on purpose |
| The UI exists | ⬜ | M1 |
| Discovery sockets send and receive on a real network | ⬜ | M2; the packet and table are pure values today |
| Enrollment with the class code | ⬜ | M2 |
| The teacher's key is pinned | ⬜ | M2; today a key is only a valid Ed25519 key |
| The seed survives a restart (DPAPI) | ⬜ | M2; the seed is in memory today |
| SQLite database | ⬜ | M2; the in-memory store is a placeholder |
| The audit trail reaches the disk | ⬜ | M2; the chain is in memory today |
| Teacher console, devices, live thumbnail | ⬜ | M3 |
| Control, files, lesson, policy | ⬜ | M3 |
| Student agent: tray, watchdog, overlay | ⬜ | M4 |
| The MSI installer | ⬜ | M5 |
| End-to-end run and screenshots | ⬜ | M6 |

## Not in 2.0.0, and why

| Item | Why not |
|---|---|
| Per-program firewall (`INetFwPolicy2`) | Needs an elevated helper and a lab machine to test; not built here |
| USB / Bluetooth / optical policy | Needs a privileged SYSTEM helper and a lab machine |
| Webcam / audio / MP4 media | Needs a lab machine and a capture pipeline that is not built |
| A full keyboard and mouse lock, hidden from Task Manager | Needs a signed kernel driver; this machine has no WDK, and an unsigned driver cannot be installed on a current Windows build |
| A real 30-device LAN test | One machine is available; the run is tested with two processes on one machine and reported as that |

## What 1.19 claimed and 2.0 must earn back

The 1.19 `README.md` listed discovery, enrollment, the live thumbnail, file
transfer, policy, lessons, assignments and interaction. The 2.0 tree rebuilds
that list one milestone at a time; each row above moves from ⬜ to ✅ only when
its test or its run exists. Until then, the old tag
[`legacy-1.19.0`](https://github.com/intelp917-crypto/netsuppclass/releases/tag/legacy-1.19.0)
is where that behaviour can be read.
