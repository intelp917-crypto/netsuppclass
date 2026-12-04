# NetSupp Classroom 2.0

<p align="center">
  <img src="National_University_of_Skills.png" alt="National University of Skills, Karaj (Shahid Beheshti)" width="128">
  <br>
  <sub><b>National University of Skills</b> — Karaj (Shahid Beheshti)</sub>
</p>

A classroom management program for Windows teaching labs: one program for the
teacher's console and the student's agent, one Persian right-to-left interface,
one standard MSI installer.

> **Status: 2.0 rewrite in progress — milestone M0 (skeleton).**
> The 1.19 tree was deleted on purpose and is kept only as the tag
> [`legacy-1.19.0`](https://github.com/intelp917-crypto/netsuppclass/releases/tag/legacy-1.19.0),
> so nothing is lost but nothing old is carried into the new tree.
> `docs/STATUS.md` is the only honest list of what works: nothing is marked as
> working there unless a build or a real run shows it.

---

## Why a rewrite

The 1.19 tree had grown into five monoliths (a 3751-line `state.rs`, a
1650-line `native.rs`, a 1415-line `api.rs`, a 63 KB `app.js`) and two
contradicting interfaces: a Persian dashboard in WebView2 and an English native
GPUI window, while `README.md` promised Persian right-to-left and `DESIGN.md`
promised English left-to-right. It was not possible to say which of the two a
screenshot showed, and finding one bug meant reading a file of four thousand
lines.

2.0 starts from the opposite rules:

1. **Small files.** No source file may pass 800 lines; `cargo test` fails if one
   does. A file that needs more is two files.
2. **One interface.** One Persian, right-to-left design system on Windows
   conventions; no second window that contradicts the first.
3. **One standard install.** An MSI that appears in *Apps & features*, installs
   per machine or per user, upgrades and uninstalls like any other Windows
   program — no custom wizard program and no command window.
4. **Honesty.** Every capability in `docs/STATUS.md` is either measured on this
   machine or marked as not built, with the reason.

---

## Layout

```text
netsupp/
├── Cargo.toml               # the workspace, version 2.0.0
├── crates/
│   ├── netsupp-core         # device ids, settings, version, Persian text rules
│   ├── netsupp-protocol     # the versioned wire format and its messages
│   ├── netsupp-crypto       # Ed25519 identity and the derived device id
│   ├── netsupp-discovery    # the announcement packet and the peer table
│   ├── netsupp-net          # the state of one peer connection
│   ├── netsupp-store        # the key-value store (in memory, then SQLite)
│   ├── netsupp-audit        # the hash-chained audit trail
│   └── netsupp-win          # the few Win32 calls (console, message box)
├── apps/netsupp             # the one program: console and agent
├── docs/                    # architecture, design, protocol, security, status
└── resources/netsupp.ico    # the icon the installer and the taskbar show
```

The dependency rule: `core` depends on nothing in this workspace, `protocol`
only on `core`, and the program depends on the rest. No crate reaches back into
the program.

---

## Build and run

```bash
cargo build                    # debug build of the whole workspace
cargo test --workspace         # every unit test, plus the 800-line guard
cargo run -p netsupp -- doctor # version, build, data folder, role
cargo run -p netsupp -- run    # start the program (interface in M1)
```

The data folder is `%LOCALAPPDATA%\NetSupp` unless `--data-dir` says
otherwise. It holds `settings.json`, `netsupp.log` and, from M2, the database.

---

## Milestones

| Milestone | Work | State |
|---|---|---|
| M0 | Workspace, small crates, the 800-line guard, `doctor` and `run` | ✅ built and tested |
| M1 | One Persian RTL design system; the first screen chooses the role; the UI spike (Rune or Tauri 2) | ⬜ |
| M2 | Discovery sockets, enrollment with the class code, sessions, SQLite | ⬜ |
| M3 | Teacher console: devices, live thumbnail, control, files | ⬜ |
| M4 | Student agent: tray, watchdog, overlay, offline queue | ⬜ |
| M5 | MSI installer with WiX (per machine and per user), upgrade, repair | ⬜ |
| M6 | End-to-end run, screenshots, release `2.0.0` | ⬜ |

Not in 2.0.0, with the reason in `docs/STATUS.md`: per-program firewall,
USB/Bluetooth policy, media capture, a full hardware input lock (a signed
kernel driver is needed and this machine has no WDK), and a test across a real
30-device LAN (one machine is available; the run is tested with two processes).

---

## Credits

- **Developer:** Siamak Royatvand Ghiasvand
- **Supervisor:** Prof. Baroutkar
- **Institute:** National University of Skills, Karaj (Shahid Beheshti)

© 2026 — institutional license, National University of Skills, Karaj (Shahid Beheshti).
