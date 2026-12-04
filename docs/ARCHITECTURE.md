# Architecture — NetSupp Classroom

This document describes the repository as it actually is, not an ideal design. Anything not
built is marked ⬜.

---

## 1. Design constraints that shaped every decision

| Constraint | Architectural consequence |
|---|---|
| Weak hardware (2 GB RAM, two cores) | no Electron; few threads; zero polling while idle; bounded queues |
| One interface, English and left to right | plain text layout everywhere: the native console paints with GPUI, the fallback dashboard with the system font |
| Local network without internet | local UDP discovery, no DNS or cloud service, no public PKI |
| Remote control with high privilege | cryptographic identity, explicit teacher action, audit log |
| Compatibility with older Windows | runtime detection + Desktop Duplication with a GDI fallback for screen capture |
| Secure Boot must not be disabled | optional signed driver, no undocumented hooks; its absence never breaks the program |

---

## 2. Layers and dependency map

```text
                    ┌──────────────────────┐   ┌──────────────────────┐
   GPUI window   →  │  netsupp-console     │   │  netsupp-agent       │ ← tray + windows
   (default)       │  (teacher)           │   │  (student/service)   │
                    └───────┬──────────────┘   └───────┬──────────────┘
                            │                          │
        ┌───────────────────┼──────────────┬───────────┴───────────┐
        │                   │              │                       │
   ┌────▼─────┐      ┌──────▼──────┐  ┌────▼─────┐          ┌──────▼────────┐
   │ storage  │      │  network    │  │  audit   │          │ windows-compat│
   │ (SQLite) │      │ (session/q) │  │ (JSONL)  │          │ (Windows FFI) │
   └────┬─────┘      └──────┬──────┘  └────┬─────┘          └──────┬────────┘
        │                   │              │                       │
        │            ┌──────▼──────┐  ┌────▼─────┐          ┌──────▼────────┐
        │            │  discovery  │  │ security │          │ localization  │
        │            │ (UDP)       │  │ (crypto) │          │ (catalogue)   │
        │            └──────┬──────┘  └────┬─────┘          └──────┬────────┘
        │                   │              │                       │
        └───────────────────┴──────┬───────┴───────────────────────┘
                                   │
                            ┌──────▼──────┐   ┌──────────────────┐
                            │  protocol   │──▶│      core        │
                            │ (binary)    │   │ (types/config)   │
                            └─────────────┘   └──────────────────┘
```

**Rule:** dependencies only point downwards. `core` has no internal dependencies; `protocol`
depends only on `core`; `security`/`discovery`/`storage`/`audit`/`windows-compat`/
`localization` depend on `core` (plus `protocol`/`security` where needed); `network` depends on
`protocol` + `security` + `core`. No crate depends on `windows-compat` unless it genuinely needs
FFI, and `windows-compat` compiles to an empty `cfg` on non-Windows so the logic tests still run.

### Crate responsibilities

| Crate | Responsibility | What it does **not** do |
|---|---|---|
| `netsupp-core` | device ids, configuration (JSON), Jalali calendar, number formatting, platform types, `AboutInfo` | network I/O, FFI |
| `netsupp-protocol` | 12-byte header, postcard encoding, message enumeration, channels | crypto, sockets |
| `netsupp-security` | Ed25519 identity, handshake transcript, X25519 ephemeral key, AEAD, DPAPI, rate limiter, `TrustStore` trait | durable storage (delegated to `TrustStore`) |
| `netsupp-discovery` | packet build/parse, periodic announcement, collection, peer table, interface list | deciding who connects |
| `netsupp-network` | TCP handshake, two-way session, priority queue, heartbeat, reconnect policy | message content |
| `netsupp-storage` | SQLite schema, devices/classes/sessions/settings | domain logic |
| `netsupp-audit` | SHA-256 chained records, chain verification | deciding what gets recorded |
| `netsupp-windows-compat` | detection, DXGI Desktop Duplication with a GDI fallback, foreground window, metrics, SCM, WTS, power commands | access policy |
| `netsupp-console::snapshot` | class snapshot: fresh frames, folder plus index, restore of watch settings | writes student screens to disk |
| `netsupp-localization` | UI catalogue, Jalali/Persian formatting helpers for reports | layout |

---

## 3. Execution model

### Console

```text
main
 ├─ ConsoleConfig::load_or_default(data_dir/console.json)   ← --config is data-directory based
 ├─ Identity::load_or_create(data_dir/identity.dpapi)       ← DPAPI, per user
 ├─ Store (SQLite, one connection behind a Mutex)  ── ConsoleTrust
 ├─ AppState (Arc<Inner>)
 │   ├─ Collector  ← UDP 47823 (listens to agent announcements)
 │   ├─ Announcer? ← only in search/relay mode
 │   ├─ connector loop: one task per approved device
 │   │     connect(addr, identity, trust, ClientOptions{ expected_device, … })
 │   │     → Session (reader/writer) → Health/ScreenFrame/CommandResult
 │   └─ broadcast::Sender<DashboardEvent>   ← feeds SSE
 ├─ axum on 127.0.0.1:47830  (guard_origin for POST)
 └─ native GPUI window (D3D11.1)  ← headless runs the server only; the default window is the dashboard
```

Each device gets its own connector: a connection task, exponential reconnect policy, and the
last frame/health kept in `DeviceRuntime`. One device failing never touches the others.

### Agent

```text
main
 ├─ AgentConfig::load(data_dir/agent.json)
 ├─ Identity (DPAPI)
 ├─ Announcer ← UDP broadcast/multicast to port 47823 (every 5 s)
 ├─ TcpListener on 47824  ← accepts consoles
 │     accept() → Established{role: Agent}
 │     └─ per-connection task: messages, heartbeat, commands, screen capture on request
 ├─ tray thread ← tray icon, read-only menu (no exit), status balloon
 ├─ overlay thread (on command) ← full-screen class-lock overlay (Win32 + DrawTextW)
 ├─ broadcast viewer thread (on broadcast) ← topmost window + StretchDIBits
 └─ watch command (SYSTEM watchdog) ← every 2 s; relaunch the agent with the user token
```

### Agent: why two processes?

Screen capture, the tray icon and the viewer windows only mean anything in an **interactive user
session**; a session-0 service has no visible desktop. So the agent runs in the user session and a
`SYSTEM` task (installed by `netsupp-setup.exe`) relaunches it there with `WTSQueryUserToken` +
`CreateProcessAsUserW`. That makes closing the agent in Task Manager pointless for a standard
student account — but a local administrator can still stop the watchdog (nothing short of a signed
driver prevents that).

### Concurrency model

* One tokio runtime (multi-thread) per program; the number of tasks follows connected devices,
  not time.
* Socket writes go through **one** writer task whose `select!` favours the `Control`/`Input`
  channels. The `Screen`/`Bulk` queues are bounded and **droppable**: when full, the oldest frame
  is discarded so control latency never climbs.
* No shared locks on the network hot path; every session owns its state.
* SQLite: one connection behind a `Mutex`, WAL. Writes are short and never happen on the
  screen-frame path.

---

## 4. End-to-end data path (what works today)

```text
agent: Announcer ──UDP 47823──▶ console Collector
        (name, id, version, session port, capabilities, key fingerprint)

console: unknown device → PeerTable (state: pending)
console: connector → TCP connect(ip:47824)
        Hello(device_id, nonce, pubkey, enrolled) ──────────────▶
        ◀────────────── HelloAck(console_id, nonce, salt, enrolled, enrollment_required)
        [enrollment needed?] Enroll(HMAC(code)) ⇄ EnrollAck
        [otherwise]          Auth(Ed25519 signature over the transcript) ⇄ AuthOk/AuthFail
        both: X25519 ephemeral → HKDF-SHA256 → (c2s, s2c)
        Session: AEAD framing with directional counters

console: RequestInventory / StartScreenWatch{width,fps,quality,monitor}
agent:  Health every 5 s + ScreenFrame(JPEG) at the requested rate
console: frame into DeviceRuntime, out over SSE, and /api/device/{id}/thumbnail
```

A real measurement from one run: a 400-pixel JPEG frame was about **11 KB** (source resolution
1920×1080).

---

## 5. Architectural decisions and why

### 5.1 UI: a native GPUI window plus a loopback web dashboard

* **Problem:** the console needs a real window with no browser engine on 2 GB machines, and the
  same state has to be reachable from a browser for debugging and for fallback.
* **Chosen:** the window is drawn natively with GPUI (D3D11.1) using Segoe UI; the axum server on
  **127.0.0.1 only** also serves the HTML dashboard the console window loads, so the browser path stays a thin
  client over the same API.
* **Evidence for native text:** GPUI lays glyphs out in the order it receives them, so the
  interface is strictly left-to-right English; rendering a Persian string produced mirrored or
  re-ordered output at every size, which is why the interface no longer contains Persian at all
  (see `DESIGN.md`).
* **Why not Electron:** a few hundred MB of RAM and a 100+ MB package contradicts the "2 GB RAM"
  target.

### 5.2 Security: no TLS/PKI

Details in `SECURITY_MODEL.md`. Summary: certificates and public PKI make no sense on an
internet-less network without a central server; instead a stable Ed25519 identity + key pinning
on both sides + an X25519 ephemeral key for forward secrecy + directional counters as nonces
(anti-replay).

### 5.3 Protocol: binary `postcard` over TCP, not JSON/gRPC

* Schema-less encoding with no extra allocation; a `Ping` is about 2 bytes of payload.
* Fixed 12-byte header, 4 MB maximum payload.
* Logical channels over one TCP connection, prioritised in the writer layer (TCP already
  head-of-line blocks, so one connection per channel was more expensive).

### 5.4 Screen capture: Desktop Duplication first, GDI as the floor

Two backends, one output type (`Thumbnail`), so callers never learn which ran:

* **DXGI Desktop Duplication** (`dxgi_capture.rs`) — the compositor hands over the finished frame;
  the grab is one `CopyResource` into a staging texture plus one `Map`. The frame is downscaled with
  a box filter (an average over the source rectangle, which keeps thin text from disappearing) and
  encoded to JPEG. Used on Windows 8+ with a WDDM driver.
* **GDI `StretchBlt`** — the compatibility floor: Windows 7 to 11, no desktop composition needed, any
  driver including the Microsoft Basic Display Adapter, and RDP sessions. It downscales in the
  driver, which at 960 px is actually slower end to end than a duplication grab, but it always works.

Rules that keep this safe in a classroom:

1. Any DXGI failure falls through to GDI for that frame; after three consecutive failures the
   accelerated backend is left off for the life of the process.
2. `DXGI_ERROR_ACCESS_LOST` (resolution change, secure desktop, driver reset) drops the duplicator so
   the next frame builds a fresh one; it does not count as a failure.
3. A frame whose `LastPresentTime` is zero carries only pointer metadata, so it is treated as "no new
   frame" — copying it yields a black image.
4. The agent reuses the last encoded frame while the desktop is unchanged (same width and quality),
   which is what makes a static screen free. The pointer is drawn into the scaled frame by a shared
   helper, so both backends show it.
5. The frame's own `backend` field — not the startup detection list — is what the UI can trust;
   "detected" is not "used".

Windows.Graphics.Capture is still only **detected** and reported, not used: it captures a window
rather than the desktop and needs a frame pool that this pipeline does not have yet.

### 5.5 Storage: SQLite with a single connection

* `rusqlite` with the `bundled` feature → no dependency on a SQLite install on the target.
* WAL for reading while writing; every write is transactional.
* The data set is small (hundreds of devices, thousands of audit rows), so one connection is
  enough, simpler than a pool, and removes lock contention entirely.

### 5.6 Audit: chained JSONL

Each record keeps `sha256(seq ‖ ts ‖ actor ‖ action ‖ device ‖ detail ‖ prev_hash)`. Editing or
removing a record breaks the chain and `verify()` reports it. That is tamper-*evident*, not
tamper-*proof*: an administrator with full access can discard the whole file, which would need
periodic export to an external destination (⬜ phase 9).

---

## 6. Data schema

```text
meta(key, value)                     schema_version, console_id
classrooms(id, name UNIQUE, description, created_at)
devices(device_id PK, display_name, public_key BLOB, os_name, os_build, arch,
        profile, authorized, blocked, classroom_id → classrooms, student_name,
        last_ip, last_seen, agent_version, created_at, updated_at)
sessions(id, device_id, actor, started_at, ended_at)   -- monitoring/control sessions
settings(key, value)
```

The device public key is exactly what gets pinned during enrollment; if the agent's key changes
(reinstall or impersonation), the handshake is rejected with `TrustMismatch` and the device has to
enroll again.

---

## 7. Error handling

* Every crate defines its own error with `thiserror`; `core::Error` covers domain errors.
* Network errors become device **state** (`error: Option<String>` in the device view), never a
  panic. One broken device never breaks the dashboard.
* `panic = "abort"` in release: no unwinding in the shipped binary, so code must return errors
  instead of relying on unwind.
* Network input never reaches a privileged operation directly: every message is checked for
  length, type and permission, and commands are only accepted from an authenticated session on an
  approved device.

---

## 8. Versioning

* `PROTOCOL_VERSION = 4`, `MIN_SUPPORTED_VERSION = 1`. The handshake announces the version and an
  incompatible peer is rejected with an explicit error (never undefined behaviour).
* Product version `1.5.0` with build number `YYYYMMDD.N`.
* The database schema is tracked in `meta.schema_version`; migrations are added in
  `netsupp-storage`.