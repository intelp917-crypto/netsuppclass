# Architecture — NetSupp 2.0

## Layers

```text
apps/netsupp ──────────────── the one program (teacher console, student agent)
   │
   ├── netsupp-discovery ───── who is in the room (announcement, peer table)
   ├── netsupp-net ────────── one connection and its state
   ├── netsupp-store ──────── what the program remembers (settings, database)
   ├── netsupp-audit ──────── what happened, in a chain nobody can edit
   ├── netsupp-crypto ─────── the identity of one computer
   ├── netsupp-win ────────── the few Win32 calls
   ├── netsupp-protocol ───── the wire format, versioned
   └── netsupp-core ───────── ids, settings, version, Persian text rules

apps/netsupp-ui ──────────── the window: Tauri 2 over apps/netsupp-ui/web
   │
   ├── netsupp-design-tokens ─ resources/design-tokens.json → tokens.css
   └── netsupp-core ───────── the role words the first screen sends
```

`core` depends on nothing in this workspace. `protocol` depends only on `core`.
`crypto`, `discovery`, `net`, `store` and `audit` depend on `core` (and
`protocol` where they speak on the wire). `win` depends on nothing but the
Windows SDK. The program depends on all of them; nothing depends on the
program.

## Why this shape

The 1.19 tree had one crate per feature and one program per role, but the
logic that mattered lived in four files of more than a thousand lines, so the
shape of the tree told a reader nothing about the shape of the program. Here
each crate has one sentence of responsibility in its `lib.rs`, and the guard in
`crates/netsupp-core/tests/size_guard.rs` keeps every file under 800 lines.

## The one program

One executable serves both roles. The 1.19 product shipped a separate wizard
executable (a custom GDI+ window), a console and an agent; 2.0 ships one
program that asks the role on its first screen and is installed by one MSI.
That is how an ordinary Windows program behaves: install it once, choose the
role, and the same shortcut starts the teacher's console or the student's agent.

The window is `apps/netsupp-ui` (Tauri 2 over WebView2). It draws the
interface as plain HTML, CSS and JavaScript from `apps/netsupp-ui/web`, which
is also what `tools/ui-shot.sh` screenshots without a window, and its two
commands write the first screen's choice into the same `settings.json` the
program reads.

The classroom itself is two runtimes in `apps/netsupp`: `console.rs` (the
class code, the UDP listener, one TCP session per student, `console.db`) and
`agent.rs` (announce, join, health, reconnect). Both are deliberately
headless in M2; M3 and M4 put the window and the tray in front of the same
runtimes instead of writing a second implementation. The console binds
loopback until the firewall milestone, so a test never opens a Windows
Firewall prompt; `docs/STATUS.md` records that measurement as a limit, not as
a finished network feature.

The runtime lives in `crates/netsupp-classroom`, not in either program: it
owns the class code, the discovery listener, the sessions, the database and
the live `ClassroomState` (each device, whether it is online and its last
picture). `apps/netsupp` calls it for `netsupp teacher`; `apps/netsupp-ui`
calls the same `start` and reads `state().snapshot()` once a second through
`console_state`. That is why the window cannot show a device the runtime does
not have, and why the command line and the window cannot disagree.

The live picture is captured by the student with GDI in
`netsupp-win::screen`, sampled to 160 pixels wide as RGB, and sent as one
`Thumbnail` frame; the console keeps the newest one per device in memory and
the window paints it on a canvas. Nothing writes the picture to disk.

One session has one write queue. The read loop takes health, pictures, the
answer to a command and the answer to a file; the writer thread sends
health, pictures and commands through the same queue, so two frames never
interleave on the wire. `ConsoleHandle` keeps a sender per device, which is
how the window's `device_command` and `send_file_to_online` reach a student
without owning the socket.

A request for help (`AskHelp`) can be made while the teacher is away: the
student's tray icon (`netsupp-win::tray`) calls `apps/netsupp`'s `requests`,
which writes it into `asks.queue` beside its settings through
`netsupp-classroom::asks` and sends it on the next join; the console keeps
the last one in `ClassroomState` for the window to draw. The tray owns no
socket: `requests::install` hands it the session's writer queue, and a
request made while connected leaves at once, so the icon and the queue
cannot disagree about what was sent.

A file is sent by `netsupp-classroom::transfer` as one offer (name, size,
SHA-256), many 48 KiB chunks and one `FileDone`. The student writes into
`.part` under its own `received/` folder (`apps/netsupp/src/incoming.rs`),
checks the size and the hash after the last chunk, and renames the file. A
chunk out of order, a wrong hash or a name that would escape the folder
refuses the file and leaves no part behind. The same `Incoming` rules are
what a test with a temporary folder covers.

## Windows rules

- The release binary is a GUI-subsystem executable, so no command window opens
  behind it; `netsupp-win::attach_parent_console` keeps the output when a
  terminal starts it.
- The icon is `resources/netsupp.ico`; the installer, the Start Menu shortcut
  and the taskbar all use that one file.
- The installer is an MSI (WiX), so it appears in *Apps & features*, upgrades
  in place and uninstalls completely.

## The interface rules

- Persian and right to left, in one design system, for every window.
- Numbers the reader looks at are Persian digits; addresses, ports and the class
  code stay Latin in their own left-to-right span.
- No letter spacing and no breaking inside a word (see `docs/DESIGN.md`).

## Milestones and this document

This document describes the target architecture. Sections that are not built yet
say which milestone builds them; `docs/STATUS.md` is the measured list.
