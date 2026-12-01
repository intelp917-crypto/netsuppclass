# Security model — NetSupp Classroom

This system grants screen viewing and management commands, so security is not an add-on: it is part
of the architecture. This document says plainly what is protected, how, and where protection is still
missing.

---

## 1. Assets

| Asset | Sensitivity |
|---|---|
| student screen image | high — may contain personal data |
| ability to run commands (shut down / sign out / lock) | high |
| device identity private key | high |
| six-character class code | medium — single-use, short-lived |
| audit log | medium — must stay intact |
| device metadata (name, OS, IP) | low |

---

## 2. Identity

* Every installation (console and agent) has a stable **Ed25519** key pair. `device_id` is derived
  from the public key (16 bytes), so identity and key cannot be separated.
* The private key lives in `identity.bin` inside the data folder and is sealed with **DPAPI**
  (`CryptProtectData`) in the user or machine scope.
* ⚠️ **Explicit limit:** if DPAPI is unavailable (a non-Windows environment or an API failure) the
  key is stored unprotected with a `SCOPE_PLAIN` marker so the program still runs. That state is
  shown in the diagnostics report and should be zero in a production deployment.
* ⚠️ A user-scope DPAPI key cannot be read by another account. If the agent ever ran as a
  `LocalSystem` service with a user-session UI, those would be **two identities**; that must be
  resolved in phase 9 (service/UI unification) and is documented as a limit today.

---

## 3. Enrollment

Goal: the teacher can add the right device to the class once with a short code, without a PKI.

```text
console: six characters from 0123456789ABCDEFGHJKMNPQRSTVWXYZ (no I/O/L/U)
         the code is kept in the database and shown in the UI
agent:   the teacher reads the code and types it into the agent
handshake: Enroll{ HMAC-SHA256(code, T ‖ "console") } → console compares in constant time
           EnrollAck{granted} → then AuthOk carrying HMAC(code, T ‖ "agent")
```

* Both sides prove knowledge of the code (mutual proof), so a listener cannot enroll by watching one
  message.
* `T` is the handshake transcript including both nonces ⇒ replay is useless.
* HMAC comparison is **constant time**.
* The code is cleared on the agent after a successful enrollment, so an old screenshot of it is
  worthless.
* The console can rotate the code (`POST /api/enrollment/rotate`).

### Key pinning (TOFU with a human step)

After enrollment the console pins the agent's public key in its database and the agent pins the
console's key in its configuration. From then on:

* no code is needed; the connection is proven by the Ed25519 signature over the transcript;
* if the agent key changes (reinstall or impersonation) the console rejects with `TrustMismatch` and
  re-enrollment with a code is required;
* if the address the console connects to answers with a different `device_id` (`expected_device`),
  the connection is refused — protection against stale DHCP and impersonation.

---

## 4. Sessions

* Key exchange: ephemeral X25519 on both sides ⇒ forward secrecy (leaking the long-term key does not
  open past sessions).
* Derivation: HKDF-SHA256 with the handshake transcript as salt, two directional keys.
* Encryption: ChaCha20-Poly1305, nonce = a monotonic per-direction counter ⇒ tampering, reordering
  and replay all fail authentication.
* Any authentication or decryption error ⇒ close the session (fail closed) and log it.
* Rate limiting: `FailureLimiter` with a time window and a failure cap per IP; after repeated
  failures further attempts are refused until the window ends (defence against code guessing).

---

## 5. Authorisation

* **Class mode (default): the class code is the permission.** A newly discovered device has no
  access at all (no image, no command) until it proves the six-character code with a mutual HMAC;
  after that it joins the class **with no approval click** and the acceptance is recorded as
  `device_auto_authorized` in the audit log. For labs where the teacher wants to review each device,
  `require_approval: true` in `console.json` restores manual approval.
* A device that is not yet approved only shows the name/OS/IP from the announcement packet (which is
  itself unauthenticated) and no session is ever opened with it.
* A "blocked" device opens no connection at all.
* Commands are accepted only on an authenticated session with an approved device; the agent also
  checks its own permissions (`allow_admin_commands`, `allow_screen_monitoring`) and the message's
  own validation.
* ⚠️ **Roles are not implemented yet.** Today there is one local teacher whose identity is the
  Windows user running the console; there is no username/password login and no separation between
  "observer" and "controller" at the permission level. The proposed design is in section 9.

---

## 6. Privacy and transparency

* **No keylogger.** There is no global key capture. Keyboard input is forwarded only for remote
  control inside an explicitly started session (phase 4).
* **No window, no interruption of the student.** The agent is one tray icon and deliberately shows
  **no message, warning or confirmation** for teacher actions (`activity_notifications = false` is the
  class default). Transparency comes from the tamper-evident log on that device and from the tray
  state; the teacher UI shows each action's result immediately. An administrator can turn the older
  notifications back on with `activity_notifications: true`.
* **No credential collection.** No browser files, cookies, passwords or history are read.
* The "system inventory" command returns only: computer name, OS version, architecture, session
  user, memory, CPU, resolution, agent version — never file contents.
* **The foreground window is sampled, not recorded.** One read per health report (every 5 seconds):
  the process file stem (`winword`, never a path) and the window title, flattened, control characters
  removed and capped at 80 characters. There is no history, no event stream, no keystroke and no
  window list. The console keeps only the latest value, never writes it to the audit log, and never
  makes a decision with it — reacting to a banned program is phase 7 and is not implemented.

### 6.0 Receiving files (phase 5)

* The agent only accepts files from an authenticated console and only writes inside
  `<data_dir>/received`. Names arriving from the network are sanitised (no paths, forbidden
  characters, Windows reserved names, length limit); no path from a browser or message ever reaches
  disk.
* Size and extension are checked before acceptance (default 512 MiB and blocking
  `exe/msi/scr/dll/bat/cmd/ps1/vbs`). That filter is not a substitute for antivirus.
* Each chunk carries a CRC-32 and the whole file a SHA-256; the file stays `.part` until the digest
  matches and is renamed only at the end. An existing file with the same name is never overwritten.
* Start, finish and failure are recorded in the audit log on both sides. Queued deliveries (offline
  device) stay in the console's SQLite and go out automatically on connect; name and size are
  validated again at queue time.
* A partial file's prefix is kept in `.parts`, keyed by "SHA-256 + size", and a resume is accepted
  only when the prefix is re-read from disk and re-hashed. Bytes past the last checkpoint are
  truncated, so unhashed data never enters the final file. Prefixes older than 24 hours are removed
  and never appear in the received list.

### 6.1 Remote control (version 2)

* Control opens only inside an **explicit session**: the teacher presses "Start control", picks the
  mode (full/shared), and the start is recorded on the student device and in the audit log at that
  moment. No input is accepted in View mode.
* Input is **only scan codes and coordinates**; no characters, text or clipboard contents are
  transferred, and no key is ever written to disk.
* The session ends with the Stop button, Escape, closing the panel, a disconnect, or **60 seconds of
  inactivity**. In all three cases the agent releases every held key and button so nothing stays
  stuck.
* Input after the session closes is rejected by the console (E2E test); a repeated or stale `seq` is
  refused too, so an old tab cannot inject after a new session starts.
* Real limits: elevated windows and the UAC screen cannot be controlled under UIPI, and
  `Ctrl+Alt+Del` cannot be injected. "Full" mode today means "teacher input takes precedence over
  student input", not a hardware input lock; a real lock needs a signed driver (phase 8).
* `input_test_mode` exists for automated tests: it validates and acknowledges input without injecting
  it into the desktop. It is off by default in a class install.

---

## 7. Audit log

Every record in `audit.jsonl`:

```json
{"seq":12,"ts":1764...,"actor":"Teacher","action":"device.authorize",
 "device":"55421a18…","detail":"…","prev":"<hex>","hash":"<hex>"}
```

`hash = SHA-256(seq ‖ ts ‖ actor ‖ action ‖ device ‖ detail ‖ prev_hash)`.

* Editing or removing one record breaks the chain and `verify()` reports it.
* Events recorded today: device enrollment, approval, blocking, rename, class assignment, view
  request, commands, class-code rotation, authentication failures, and control start/stop/reject (on
  both console and agent).
* ⚠️ Tamper-*evident*, not tamper-*proof*: an administrator with full access can take the whole file.
  Covering that needs periodic export of the chain hash to an external destination (⬜ phase 9).

---

## 8. Threat model (summary)

| Threat | Current mitigation | State |
|---|---|---|
| Unauthorised listener on the network | AEAD with an ephemeral key; content is encrypted | ✅ |
| Replaying a handshake or frame | nonces + per-direction counter in the nonce | ✅ |
| Forging a discovery announcement | announcements are only hints; identity is proven over TCP | ✅ |
| Guessing the class code | 6 characters from a 32-symbol alphabet (~1 billion) + rate limiter | ✅ (no account lockout, but rate limited) |
| A fake device at a real device's address | `expected_device` + Ed25519 signature | ✅ |
| Reinstalling / swapping the device key | key pinning ⇒ refused until re-enrollment | ✅ |
| A standard student closing the agent in Task Manager | the SYSTEM watchdog restarts it in the same session within 2 s; stopping the watchdog needs an administrator | ✅ (automatic restart) |
| A student with an **Administrator** account | can stop the agent, the watchdog or the task | ⚠️ only a signed driver / GPO helps |
| A malicious teacher | ⚠️ no role separation or second confirmation | ⬜ phase 9 |
| Tampering with the audit log | hash chain | 🟡 no external export |
| Theft of the identity file | DPAPI | ✅ (except the fallback mode) |
| Privilege escalation through the protocol | length/type/version validation; commands from a closed list; no direct deserialise into an operation | ✅ |

---

## 9. Proposed roles (⬜)

```text
Admin      : install, enroll, policy, remove devices
Teacher    : view, command, broadcast, exams — within their own classes
Assistant  : a teacher without destructive commands (shut down / sign out)
Supervisor : view only, no control
Student    : agent-side features only
```

Principle: "seeing" and "controlling" are separate permissions. Implementing it needs a login, a
role table and the real actor in the audit log (today `actor` is the constant `Teacher`).

---

## 10. Deployment hardening

1. The console listens on `127.0.0.1` only; it is not reachable remotely.
2. `guard_origin` rejects any `POST`/`DELETE` whose `Origin` is not same-origin (anti-CSRF, so a
   malicious page cannot send commands).
3. Firewall: only UDP 47823 (announce) and TCP 47824 (session) on the domain/private profile.
   **Console port 47830 must never be opened.**
4. The agent runs in the user session (not session 0) so screen capture and the tray icon work; the
   watchdog runs as `SYSTEM` with `SeTcbPrivilege` to relaunch it. `%ProgramData%\NetSupp` is
   writable by users (identity/logs/pin), so a local administrator or student can replace the
   identity file and knock the device out of the class; that is a denial, not an escalation, and it
   is visible in the audit log.
5. Keys and the class code are never written to logs (the end-to-end test checks the log output).