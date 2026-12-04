# File transfer — phase 5

Sending files from the teacher console to a student device over the `Files` channel of protocol
version 2 (and later). This document covers the contract, the limits and the tests that really
ran.

## 1. Flow

```text
console                                        agent
  ── FileOffer {id, name, size, sha256} ─────────▶  validate name/extension/size
  ◀────────────── FileAccept {accepted} ─────────  create <name>.part
  ── FileChunk {index, crc32, data} × n ─────────▶  per-chunk CRC + running SHA
  ── FileComplete {sha256} ──────────────────────▶  digest match, final rename
  ◀────────────── FileComplete {sha256} ─────────  delivery confirmed
```

* Fixed chunk size **256 KiB** (`FILE_CHUNK_SIZE`); the last chunk is shorter.
* `index` must be strictly sequential and the implied offset (`index × 256 KiB`) must equal the
  bytes received; anything else aborts the transfer immediately.
* Per-chunk CRC-32 is checked before writing; the whole-file SHA-256 is checked before `rename`.
  A half-written file never appears under its final name.
* Data is sent only after `accepted: true`; a refused executable moves not a single byte.
* A duplicate name never overwrites the existing file: `name (2).ext` is created.

## 2. Messages (`Files` channel)

| Message | Direction | Fields |
|---|---|---|
| `FileOffer` | console → agent | `id: u64`, `name`, `size`, `sha256: Vec<u8>` (32 bytes) |
| `FileAccept` | agent → console | `id`, `accepted`, `reason` (displayable text) |
| `FileChunk` | console → agent | `id`, `index: u32`, `crc32`, `data` (≤ 256 KiB) |
| `FileComplete` | both | `id`, `sha256` |
| `FileAbort` | both | `id`, `reason` |

`id` is chosen by the console and is unique for the session. After a disconnect the half-finished
transfer is cleaned up on the agent and recorded as "failed" on the console.

## 3. Console share folder

A browser cannot hand the program a local file path, and pushing 500 MiB through a file input
wastes memory. So the console owns a fixed folder:

```text
<data_dir>/share
```

The teacher drops a file there; `GET /api/share` lists it and
`POST /api/device/{id}/share {"name": "..."}` starts the transfer. The name comes from that listing
and is validated again with `sanitize_file_name`, so no arbitrary path from the browser ever
reaches disk.

Received files are stored in `<data_dir>/received`.

## 4. Policy and limits

| Item | Default | Where to change |
|---|---|---|
| Agent-side size limit | 512 MiB | `max_file_mb` in `agent.json` |
| Console-side size limit | 1 GiB | UI/API constant |
| Blocked extensions | `exe, msi, scr, dll, bat, cmd, ps1, vbs` | `blocked_file_extensions` |
| One concurrent transfer per device | — | `TransferProgress` state |

An empty `blocked_file_extensions` disables the filter (for an administrator distributing an
installer). The filter is one layer of defence, not a replacement for antivirus.

**Not built yet:** a shared file cache for fan-out without re-reading the disk, and a control in
the dashboard (collection is an API call today, see §5). The `transfer_chunks` table records
delivered chunks; resume works through an agent-side checkpoint.

## 4.1 Collecting assignments (teacher → student ← console)

The agent packs one folder from its assignments area into a ZIP bundle and streams it back on the
same `Files` channel, in the opposite direction:

```text
POST /api/device/{id}/command {"command":"collect","folder":"درس اول"}
  ── Command(CollectAssignments {folder}) ─────────▶  validate, read, pack
  ◀────────── FileOffer {name: "درس اول.zip", sha256}  console accepts implicitly
  ◀────────── FileChunk (256 KiB, CRC-32) × n ─────  write .part, check each chunk
  ◀────────── FileComplete {sha256} ─────────────  verify, rename under received/<device>/
```

* The agent only reads `<agent data dir>/assignments/<folder>`; the folder name is validated
  here (one component, no separators, no `..`, no leading dot), so a request cannot name an
  arbitrary directory. Symlinks are skipped and the walk is depth-limited.
* One bundle is capped at **64 MiB** and 500 files, on both sides; the files are packed in
  memory and written with the store method (no compressor dependency).
* The console writes to `received/<device>/.parts/<id>.part` and only renames after the
  whole-bundle SHA-256 matches, so a half-written bundle never appears under its final name.
* `GET /api/assignments` lists what was collected; `GET /api/assignments.zip` returns every
  bundle in one archive, grouped per device, packed by the same writer.
* `POST /api/group/command {"command":"collect","folder":…}` collects the same folder from
  every selected device (or the whole class with an empty `ids`).

The teacher does this from the «تکالیف کلاس» card at the top of the devices view: type the folder
name, press «جمع‌آوری از کلاس», and the list below fills as bundles arrive; «دانلود همه» saves the
class archive. The same actions are available over the API for scripting.

## 4.2 Bulk send

`POST /api/group/share {"name": ..., "ids": [...]}` sends the same file to every selected device
(or, with an empty `ids`, to every approved device) and returns `sent` / `queued` / `failed`
counts. Each device has its own transfer and progress; the file is read once and streamed per
session.

## 4.2 Offline queue

If a device is not connected, the send is recorded in the `transfers` table as `queued` instead of
failing, and shows up with that name in the device view. On reconnect the console automatically
starts the oldest queued delivery and moves to the next one when it finishes. The queue lives in
SQLite, so closing the console does not lose it. If the file has been removed from the share folder
in the meantime, that delivery is recorded as failed and the next one proceeds. The queue has no
expiry; an administrator should review old deliveries in `transfers`.

## 4.3 Resume after a disconnect

If the connection drops mid-transfer the console does not mark the delivery failed: the same row
goes back to `queued` and shows "resumes after reconnecting". On the next connection the offer is
sent again and, if the agent has a valid prefix, it answers `FileResume { received }`; the console
continues with `seek(received)` and sends from the next chunk. If the agent has no prefix (or the
hash/size changed) it starts from zero.

Agent side: data lives in `.parts`, keyed by "hash + size", with an atomic checkpoint every 8
chunks; on restart the prefix is re-read and re-hashed and bytes past the last checkpoint are
truncated. `FileAbort` and a successful finish delete the temporary file; a disconnect keeps it for
the resume. Temporary files older than 24 hours are removed when the agent starts. Full rules:
[`PROTOCOL_V3.md`](PROTOCOL_V3.md).

## 5. Performance and safety

* Reads and writes are streaming; memory use is independent of the file size and stays around one
  chunk (plus the network buffer).
* `Files` has an 8-slot queue; when the network is slow `send().await` holds the console back and
  screen frames travel at lower priority (control and input first).
* The destination path is always inside `<data_dir>/received`; the name is cleaned with
  `sanitize_file_name` (no path, no forbidden characters, no Windows reserved names, length ≤ 120).
* Every transfer is recorded in the audit log on both sides (start, finish, failure with a reason).

## 6. Tests

* `netsupp-core`: standard CRC-32, name sanitising (traversal, forbidden characters, reserved
  names, length, extension).
* `netsupp-agent::files`: a two-chunk receive with SHA verification, a bad CRC refused, a blocked
  extension and an oversized file refused, no overwrite of an existing file, and `.part` staying
  invisible.
* `netsupp-storage`: start/finish rows in `transfers`.
* `tools/e2e.ps1`: a 700 KiB file (three chunks) travels from the share folder to
  `agentdata/received` with matching SHA-256; `blocked.exe` is refused with a reason that reaches
  the agent's audit log.
* The same test: a bulk send reaches every approved device; then the agent is closed, the file is
  queued, the agent is started again and the file is delivered with no teacher action (hashes
  match).
* The same test: a 12 MiB file is sent with the receiver artificially slowed, the agent is closed
  after a checkpoint is written and started again, and the transfer continues from that point; the
  agent audit contains the resume and both SHA-256 values match.
* `crates/netsupp-agent/src/files.rs`: unit tests for resume, a prefix with a different hash, a
  prefix shorter than the checkpoint, a bad CRC, and the extension/size policy.