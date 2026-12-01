# Protocol version 5 — what the student has in front

Version 5 adds two optional fields to an existing message and nothing else: the health report now
carries the process name and title of the window that has focus on the student's machine. No new
message, no new channel, no change to framing or crypto.

| Value | Version |
|---|---|
| `PROTOCOL_VERSION` | `5` |
| `MIN_SUPPORTED_VERSION` | `5` |

> Agent and console must both be version 5. A version 4 peer is refused in the handshake with
> `Error 426`, because `postcard` decodes a struct by field order: an old reader would mis-read a
> report instead of ignoring the new fields. Upgrading is done by installing the new package;
> reinstalling keeps the data.

## 1. `HealthReport` additions

```rust
pub struct HealthReport {
    // ... unchanged fields ...
    pub disk_free_mb: u32,
    /// Process name of the window in front, lower-case file stem (`winword`).
    pub foreground_process: Option<String>,
    /// Title of that window, whitespace-collapsed and capped at 80 characters.
    pub foreground_title: Option<String>,
}
```

Both are appended at the end of the struct, so the earlier fields keep their offsets.

Rules:

1. **Sampled on the health tick** (every 5 seconds), once per report. There is no window history
   and no event stream; the console keeps the latest value and forgets the previous one.
2. **`None` is a normal answer**: a locked or secure desktop, a foreground window owned by a
   higher-integrity process (UIPI), a process that is exiting, or a session with no interactive
   desktop all report `None` and the health report still goes out.
3. **`process` is a file stem, lower-case** (`winword`, `chrome`, `code`), never a full path: the
   student's folder layout is not the teacher's business.
4. **`title` is flattened and capped** at 80 characters on the agent: control characters removed,
   runs of whitespace collapsed to one space, so a crafted document title cannot inject a line into
   a log or a report.
5. **The console treats both as display-only.** They are stored on the device view, never written
   to the audit log, and never used to make a decision. Policy — allow/deny lists, reacting to a
   banned program — is phase 7 and is not part of this version.

## 2. What changed for the reader

Nothing in the protocol layer beyond the struct: `postcard` already round-trips `Option<String>`,
and the tests cover a report with both fields set and one with both empty.

## 3. Tests

* `crates/netsupp-protocol` — round-trip of a `HealthReport` with and without the new fields; the
  version gate still refuses 4 and 6.
* `crates/netsupp-windows-compat` — `clean_title` (tabs, newlines, control characters, the 80
  character cap), `process_name` (full path, forward slashes, a bare name), and a real read of the
  foreground window that tolerates a session with none.
* Verified end to end on this machine: the console's `/api/state` showed
  `foreground = "freebuff"`, `foreground_title = "Freebuff: The free coding agent"` for a live
  agent, which is exactly the window that had focus.
