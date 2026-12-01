# Network protocol — NetSupp Classroom

Protocol version: **4** · minimum supported version: **1** · implementation:
`crates/netsupp-protocol`, `crates/netsupp-network`, `crates/netsupp-security`.

---

## 1. Framing

Every message on TCP is one frame:

```text
offset  size  field
0       4     magic = "NSP1"
4       2     version (u16, little-endian)
6       1     channel (u8)
7       1     flags (u8)  — bit0 = FLAG_ENCRYPTED
8       4     payload_len (u32, little-endian) — at most 4 MiB
12      N     payload (postcard)
```

* `HEADER_LEN = 12`, `MAX_PAYLOAD = 4 * 1024 * 1024`.
* Wrong magic → `BadMagic`; version out of range → `UnsupportedVersion`; oversize length →
  `FrameTooLarge`. All three close the connection; none of them panics.
* Byte order is **little-endian** (matching x86/x64/ARM64 Windows).
* Payloads use `postcard` (no schema, compact, no extra allocation). Unvalidated data never
  reaches a privileged operation: version, length and message type are checked first.

### Channels

| Channel | Value | Purpose | Queue |
|---|---|---|---|
| `Control` | 0 | handshake, auth, heartbeat, commands, results, events | bounded, **never dropped** |
| `Input` | 1 | mouse/keyboard input (version 2) | 32 slots; only mouse movement may be dropped |
| `Screen` | 2 | screen frames | bounded, **droppable** |
| `Files` | 3 | file transfer (phase 5; 256 KiB chunks) | 8 slots, with backpressure |
| `Bulk` | 4 | background inventory/diagnostics | bounded, droppable |

The writer runs a `select!` that favours `Control`/`Input`: while either has a message,
`Screen`/`Bulk` is not written. If the screen queue fills, the oldest frame is discarded (freshness
beats completeness).

Version 2 messages (`InputBatch`, `InputAck`, `ControlSession`) are described in
[`PROTOCOL_V2.md`](PROTOCOL_V2.md), version 3 (`FileResume`) in [`PROTOCOL_V3.md`](PROTOCOL_V3.md),
version 4 (interaction and ticker) in [`PROTOCOL_V4.md`](PROTOCOL_V4.md), and version 5
(the foreground window in the health report) in [`PROTOCOL_V5.md`](PROTOCOL_V5.md).

---

## 2. Handshake order

```text
console (client)                                      agent (server, port 47824)
     │  TCP connect(ip, session_port)                        │
     │──── Hello {ver, device_id, nonce_c, pubkey_c, enrolled, caps, …} ───▶
     │◀─── HelloAck {ver, console_id, nonce_s, pubkey_s, enrollment_required,
     │                server_time, min_protocol, max_protocol}
     │
     │  T = SHA-256( encode(Hello) ‖ encode(HelloAck) )      ← handshake transcript
     │
     │  [if no pin exists, or the agent says enrollment_required]
     │──── Enroll { HMAC-SHA256(code, T ‖ "console") } ────▶
     │◀─── EnrollAck { granted: true }  |  { granted: false, reason, code }
     │
     │──── Auth { Ed25519_c(T ‖ "console"), eph_c } ───────▶
     │◀─── AuthOk { Ed25519_s(T ‖ "agent"), eph_s, HMAC(code, T ‖ "agent") }
     │        (or AuthFail / Error)
     │
     │  X25519(eph_c, eph_s) → HKDF-SHA256(salt=T) → (c2s, s2c)
     │
     │═══════════ encrypted session (ChaCha20-Poly1305) ═══════════
```

* **`T`** binds both nonces, so replaying an old `Hello` is useless.
* `Hello` carries the sender's `device_id` and long-term public key.
* `HelloAck` announces the acceptable protocol range so an old build can show why it is
  incompatible.
* `expected_device`: the console knows which device it is connecting to (from discovery). A reply
  with a different `console_id` — a stale DHCP entry or an impersonation — is rejected with
  `TrustMismatch`. **The pinned key is looked up by that same id, not by the console's own id.**

### Session keys

```text
shared  = X25519(eph_private_self, eph_public_peer)
okm     = HKDF-SHA256(salt = T, ikm = shared, info = "netsupp-session-v1", 64 bytes)
c2s     = okm[0..32]     // console writes, agent reads
s2c     = okm[32..64]    // agent writes, console reads
```

`Established { keys, peer, enrolled_now, role }` carries the role; `Session::start` uses it to pick
which key is for writing. (This was a real bug that the integration test caught: both sides wrote
with `c2s` and the frames never authenticated.)

### AEAD and anti-replay

* Algorithm: ChaCha20-Poly1305, nonce = a 12-byte counter **per direction**, starting at zero and
  incremented once per frame.
* Because the counter lives in the nonce, a repeated or reordered frame fails authentication; keys
  are unique per session, so the counter never repeats.
* Any decryption error ⇒ send `Error` and close the session (fail closed).

---

## 3. Messages

`Message` is a tagged enum. Groups:

| Group | Messages |
|---|---|
| Handshake | `Hello`, `HelloAck`, `Enroll(EnrollProof)`, `EnrollAck`, `Auth(AuthProof)`, `AuthOk`, `AuthFail` |
| Keepalive | `Ping`, `Pong` |
| Health | `Health(HealthReport)`, `Inventory(InventoryReport)` |
| Commands | `Command(CommandRequest)`, `CommandResult(CommandResult)` |
| Comm | `Chat`, `Notice` |
| Screen | `ScreenFrame(ScreenFrame)` (student → teacher), `Broadcast(BroadcastFrame)` (teacher → all) |
| Errors | `Error { code, message }` |
| Interaction (v4) | `Interactive(InteractiveRequest)`, `InteractiveReply(InteractiveReply)`, `Ticker(TickerMessage)` |
| Foreground app (v5) | no new message: two `Option<String>` fields appended to `HealthReport` |

Example: `CommandRequest { id: u64, command: AgentCommand }` with
`AgentCommand::{Ping, RequestInventory, ShowMessage{…}, LockSession, Logoff, Shutdown{delay_secs},
Restart{delay_secs}, StartScreenWatch{width, fps, quality}, StopScreenWatch, ShowOverlay{title,
body}, DismissOverlay, MuteAudio{mute}}`.

`ShowOverlay` is a full-screen overlay with no buttons on the student desktop (class/exam lock);
`DismissOverlay` removes it. `MuteAudio` uses `IAudioEndpointVolume::SetMute` and is therefore
idempotent (unlike pressing a mute key).

`BroadcastFrame { seq, width, height, quality, captured_ms, jpeg, last }` travels on the `Screen`
channel. The teacher captures and JPEG-encodes the screen **once** and sends the same message to
every approved session with `send_droppable`; each extra student costs one AEAD seal, not another
encode. A frame with `last: true` (empty JPEG) closes the viewer window. One slow device only
causes its own frames to be dropped.

`CommandResult { id, ok, detail }` — `id` is the request id so replies pair with commands; every
command has a deadline on the console.

### Session and keepalive

* `Ping` every 15 s; if no frame arrives for 45 s the session is declared dead.
* Reconnect with exponential backoff and jitter (±20%) capped at 30 s; the counter resets after a
  successful connection. There is no tight infinite loop.
* An address change (DHCP/Wi-Fi) is corrected by the next discovery; devices are known by
  `device_id`, not by IP.

---

## 4. Priority and backpressure

1. authentication and security (always first)
2. remote-control input
3. screen frames
4. management commands
5. class messages
6. file transfer
7. background inventory/diagnostics

A large file transfer streams over `Files`/`Bulk`, and because those queues are bounded and
droppable they never block control.

---

## 5. Versioning and compatibility

* `PROTOCOL_VERSION` is announced in `Hello`/`HelloAck`.
* An unknown version during the handshake ⇒ `UnsupportedVersion` with a user-displayable message.
* Appending a new message at the end of the enum preserves backwards compatibility (postcard uses
  numeric tags). Changing the meaning of an existing message ⇒ bump the version.
* Discovery packets have their own version (`PACKET_VERSION`), because discovery is best-effort and
  an incompatible version is silently ignored.

---

## 6. Tests

`crates/netsupp-network/tests/handshake.rs` (real integration tests over loopback):

1. `wrong_enrollment_code_is_rejected` — a wrong code ⇒ `BadEnrollmentCode`.
2. `agent_accepts_handshake_and_serves_a_command` — full handshake, a `Ping` command and its reply
   over the encrypted session.
3. `pinned_peers_reconnect_without_a_code` — enroll, then a second connection with no code.
4. `changed_agent_key_is_refused` — a different pinned key ⇒ `TrustMismatch`.

`netsupp-protocol` unit tests: round-trips for every message, and rejection of bad magic, version
and length.