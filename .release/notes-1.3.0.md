## NetSupp Classroom 1.3.0 — English UI, one design scale

The interface is now **English and left-to-right everywhere**: installer and console. Persian text is no longer painted by either window, so the RTL shaping and mirroring problems that kept coming back cannot appear at all.

### Language

- Every visible string in the wizard and the console is English: title bar, buttons, cards, steps, status lines, toasts, hints, empty states, footer.
- The wizard draws with GDI+ in left-to-right mode only; the console uses the same path for every label and no longer runs any display-order conversion.
- Durations shown in the window read `12m 30s`, `1h 05m` instead of Persian numerals. Class codes, IP addresses and counters are Latin digits, as before.

### Type and scale

- One Latin UI face: **Segoe UI** (the Windows system face) at a fixed scale — 12.5 caption, 13 body, 15 card title, 20 window title, 24 completion title. Nothing is drawn below 12.5px.
- Digits stay Latin: the mixed numeral system (Persian digits in some labels, Latin in others) was a large part of why the old screens looked inconsistent.
- The wizard keeps one radius (10px) across cards, fields and buttons, and one 8/12/16/24/32 spacing rhythm.

### Colour

- One accent: indigo `#4338CA` for the primary action, the selected card and the progress fill. Selected cards take a 6% indigo tint, everything else is white.
- Semantic only where it means something: green success, red destructive, and neutral outline buttons for everything else — amber fills are gone.
- The console gets the same treatment: `Broadcast` is the only filled primary, `Shut down all` is the only red, and all the bulk actions are hairline outline buttons.

### Tests

| Check | Result |
|---|---|
| `cargo test --workspace` | all green |
| `tools/e2e.ps1` | full console/agent path, 6A and 6B green |
| Visual review | 5 wizard scenes rendered at 2× and the console window captured after the change |

### Install

- `NetSupp-Setup-1.3.0.zip` (folder) or `NetSuppClassroom-Setup.exe` (single file).

### Still not done

- 6C media (webcam, audio, recording), 6D mosaic and full Exam Lock, 7 policy/firewall, 8 signing/TLS/updates.
- Seat map and grouping.
- Some protocol and audit payloads (JSON bodies, audit log lines, CSV headers) are still Persian; they are not part of the window chrome.
- Real install with UAC on a clean machine and a 30-device LAN test remain unverified.

### Files

| File | Size | SHA-256 |
|---|---|---|
| `NetSupp-Setup-1.3.0.zip` | 8,103,524 bytes | `0c69ee91b3dc4dbd5feb762387c5a0595561b63e3001a076df90d7303f2776ee` |
| `NetSuppClassroom-Setup.exe` | 6,770,688 bytes | `b70405be6d36d0e68e28c299e0eca8bba3dcd6cabd9c22a3bc35afa8b638f907` |
