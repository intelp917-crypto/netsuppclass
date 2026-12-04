# Foreground activity timeline

What each student's computer had in front, as a list of spans in the console's device panel.
This is a live classroom view, not a log: the agent keeps the last hour in memory, the console
keeps the newest twelve spans per device, and a console restart starts both empty.

## How a span is made

The agent samples the window in front once a second (`GetForegroundWindow` +
`GetWindowThreadProcessId`, through `netsupp-windows-compat::foreground`). A sample is folded into
the open span when the process name and the title are unchanged; anything else closes the span and
opens a new one. A sample that answers nothing — a locked screen, a secure desktop, a window this
session may not query — is skipped rather than counted as a switch to an empty app.

The agent reports the timeline at most once every ten seconds, and only when something changed.
The report carries every span from the last hour, oldest first, with the open span's seconds
brought up to the report time. It is idempotent: the console replaces its list with the report, so
a resend never doubles a span.

Polling was chosen over a `WinEventHook` (which the roadmap names): one cheap query per second
needs no hook lifetime and no callback thread, and it measures the same thing. A hook would lower
the CPU cost slightly and catch sub-second switches; neither matters for a classroom view.

## What the console shows

`Message::Activity(ActivityReport)` arrives on the bulk channel. The console turns the newest
twelve spans into `ActivityRowView` — process name, title, the span's duration and how long ago
it started — and puts them in the device snapshot as `activity`. The device panel renders
«فعالیت اخیر» under the detail rows.

## Limits

- **Not persisted.** Nothing is written to SQLite: the timeline is a live view. An activity log
  with retention is a separate decision (storage, privacy, retention period).
- **Process and title only.** No window handles, no keystrokes, no file paths. The title is the
  one the agent already sends in the health report, whitespace-collapsed and capped.
- **Twelve spans on the console**, so a long session shows the most recent activity rather than
  the whole hour. The agent keeps more, but a fresh console only receives what the agent reports
  after the connection.
- **Same machine as the agent.** The timeline is only as complete as the agent's ability to query
  the foreground window; a locked session contributes nothing.
- **No policy action yet.** Banned programs, `TerminateProcess` and reactions are the next rows
  in phase 7 of [`ROADMAP.md`](ROADMAP.md); the timeline gives them the data they need.

## Verified

An agent and a headless console were run together on this machine with a temporary data folder:
the agent enrolled, connected, sampled `freebuff` as the foreground app, and the console's
`/api/state` carried the span (`freebuff`, the window title, «۴۳ ثانیه», «۴۴ ثانیه پیش»). The
device panel was opened in a browser and read back: the app, the title, the duration and the
relative time all render in the RTL list.
