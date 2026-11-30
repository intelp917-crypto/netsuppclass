# Protocol version 2 — interactive input

The protocol moved from **1** to **2**. This document covers only what version 2 changed and the
compatibility rules; framing, handshake and crypto live in
[`NETWORK_PROTOCOL.md`](NETWORK_PROTOCOL.md). Version 3 (file resume) is described in
[`PROTOCOL_V3.md`](PROTOCOL_V3.md) and version 4 (interaction) in [`PROTOCOL_V4.md`](PROTOCOL_V4.md);
the current accepted range is 4.

## 1. Upgrade rule

* Both sides (console and agent) must understand version 2. The accepted range lives in
  `PROTOCOL_VERSION` and `MIN_SUPPORTED_VERSION`, and the frame reader and handshake check it as a
  **range**, not an equality.
* The installer updates every classroom device together. A version 1 device is refused during the
  handshake with an explicit message (`Error 426`) and shows as "incompatible" in the console; there
  is no half-compatible mode.
* Messages are only appended at the **end** of `Message`; no existing tag or order changed.

## 2. The input channel

`Channel::Input` (value 1) is genuinely used from this version on:

* Its own 32-slot queue, **after** Control and **before** Screen in the writer's `select!`.
* Mouse movement is droppable: when the queue is full a sample is dropped so latency never piles
  up.
* Clicks, wheel and keys are never dropped; the console sends them with a blocking `send`. If the
  network falls behind on movement, only the pointer lags.

## 3. Messages

### `InputBatch` (console → agent, Input channel)

```rust
struct InputBatch {
    seq: u64,          // unique per control session, for acks and latency
    sent_ms: u64,      // console clock; statistics only, never ordering
    events: Vec<InputEvent>, // at most 128 per API call, 256 in the protocol
}

enum InputEvent {
    MoveAbs { x: u16, y: u16 },              // 0..=65535 over the virtual desktop
    Button { button: MouseButton, down: bool },
    Wheel { delta: i16 },                   // positive = away from the user
    Key { scan: u16, extended: bool, down: bool }, // scan code, not a character
}
```

**Why scan codes?** Injecting characters breaks with an IME or a non-English layout. A scan code is
what a physical keyboard sends; the student's Windows turns it into a character with its own
layout.

**Layout alignment:** when opening a session the console sends its own `GetKeyboardLayout(0)` in
`ControlSession.layout_hkl`, and the agent forwards it to the foreground window with
`WM_INPUTLANGCHANGEREQUEST`. A window that ignores that message types under the student's layout;
the limit is documented in `SECURITY_MODEL.md`.

### `ControlSession` (console → agent, Control channel)

```rust
struct ControlSession { active: bool, mode: ControlMode, layout_hkl: u32 }
enum ControlMode { View, Shared, Full }
```

* `View`: image only; no input is accepted.
* `Shared`: simultaneous control; the student can still type.
* `Full`: teacher control (local cancel always works; true input locking needs a driver).

Closing the session (`active: false`) obliges the agent to release every held key and button. A
disconnect has the same effect.

### File transfer messages (Files channel)

`FileOffer`, `FileAccept`, `FileChunk`, `FileComplete` and `FileAbort` were added in this version.
Chunking, CRC/SHA and policy details are in [`FILE_TRANSFER.md`](FILE_TRANSFER.md).

### `InputAck` (agent → console, Input channel)

```rust
struct InputAck { seq: u64, applied: u16, ts_ms: u64, error: Option<String> }
```

* Not every batch is acknowledged: the first one, then every 8th, or any error. That keeps the
  traffic at 60 Hz from doubling.
* `applied` is the number of events that went through. Fewer than the batch length means
  `SendInput` returned partial (usually a higher-integrity target window).
* By remembering the send time of each `seq`, the console computes real round-trip latency; the
  two clocks need not agree.

## 4. Data path in the console

The browser's `pointermove` queues at most one `MoveAbs` every 16 ms; `pointerdown/up`, `wheel` and
`keydown/up` are queued immediately. Every 16 ms one `POST /api/device/{id}/input` goes to the
loopback API, which turns it into an `InputBatch` and sends it over the encrypted session. The local
API listens on `127.0.0.1` only and rejects cross-origin requests.

## 5. Honest limits

| Limit | Reason | State |
|---|---|---|
| Elevated windows / the UAC screen cannot be controlled | UIPI; `SendInput` does not reach higher integrity | documented and reported in capabilities |
| `Ctrl+Alt+Del` cannot be injected | secure attention sequence; only `SendSAS` from a signed service | documented; `LockWorkStation` is the equivalent |
| Full local input lock in Full mode | needs a signed driver filter | ⬜ phase 8 |
| Shared clipboard | version 2 only defines the messages | ⬜ phase 4.4 |
| File transfer | messages, chunking and SHA verification implemented | ✅ phase 5 (with resume and bulk since v3/v1.0) |
| p95 < 50 ms on a real LAN | only loopback measured | ⬜ field test |

## 6. Tests

* `crates/netsupp-protocol`: round-trips for every message, including multi-event batches, and
  channel mapping (`Input`/`InputAck` → Input).
* `crates/netsupp-windows-compat`: coordinate normalisation at the corners, off-screen and
  zero-size cases; empty batch.
* `tools/e2e.ps1`: open a session, send 5 events (move, click, key), confirm `applied=5`, close the
  session, check that input is rejected afterwards and that `control_started` / `control_stopped`
  are in the audit log. The agent runs with `input_test_mode` so this machine's pointer and keyboard
  never move.