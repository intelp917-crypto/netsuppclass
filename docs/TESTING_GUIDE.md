# Testing guide — NetSupp Classroom

---

## 1. Automated tests that exist

```powershell
cargo test --workspace
```

| Crate | What is tested |
|---|---|
| `netsupp-core` | Jalali calendar (both directions, leap years, boundaries), number formatting, LTR isolation, configuration (defaults/JSON round-trip), ids |
| `netsupp-protocol` | round-trip for every message, bad magic, incompatible version, oversize length, truncated frame |
| `netsupp-security` | identity generate/export/import, signature and transcript verification, enrollment-code HMAC, constant-time compare, rate limiter, identity storage |
| `netsupp-discovery` | packet build/parse, peer table (update, offline, duplicates), jitter, loopback collection |
| `netsupp-network` | **4 real integration tests** over TCP loopback: wrong code, full handshake + command, reconnect without a code, changed key refused |
| `netsupp-windows-compat` | OS detection, support classification, **real screen capture producing a valid JPEG**, metrics, inventory |
| `netsupp-localization` | the UI catalogue is English (guard test), Jalali/Persian formatting helpers |
| `netsupp-storage` / `netsupp-audit` | database schema, hash chain and tamper detection |

Running one crate:

```powershell
cargo test -p netsupp-network -- --nocapture
```

### Important tests that must stay green

1. `pinned_peers_reconnect_without_a_code` — guarantees no code is needed after enrollment.
2. `changed_agent_key_is_refused` — guarantees a swapped device key is rejected.
3. `agent_accepts_handshake_and_serves_a_command` — guarantees AEAD frames are correct in both
   directions (this test caught a real bug where both sides wrote with the `c2s` key).
4. Real screen capture — the output must be a JPEG starting with `FF D8` and of a sane size.
5. `user_facing_strings_are_english` — fails if Persian text reappears in the UI catalogue.

---

## 2. Manual end-to-end test (the procedure that was actually run)

```powershell
# clean slate
Remove-Item -Recurse -Force .tmp -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force .tmp\console, .tmp\agent, .tmp\agentdata | Out-Null

# console
Start-Process .\target\debug\netsupp-console.exe -ArgumentList '--headless','--config','.\.tmp\console'
Start-Sleep 2
$state = Invoke-RestMethod http://127.0.0.1:47830/api/state
$code = $state.snapshot.enrollment_code
"Class code: $code"

# agent
'{ "device_name": "Lab computer 1", "session_port": 47824, "data_dir": "' + (Resolve-Path .tmp\agentdata) + '" }' |
  Set-Content .tmp\agent\agent.json -Encoding utf8
.\target\debug\netsupp-agent.exe --config .\.tmp\agent enroll --code $code
Start-Process .\target\debug\netsupp-agent.exe -ArgumentList '--config','.\.tmp\agent','run'
Start-Sleep 6

# in class mode (the default) the device is approved automatically, so this block is optional.
# For manual approval set `require_approval: true` in console.json.
$s = Invoke-RestMethod http://127.0.0.1:47830/api/state
$dev = $s.snapshot.devices[0]
Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:47830/api/device/$($dev.id)/authorize" `
  -ContentType 'application/json' -Body '{"authorized":true}'
Start-Sleep 5

# verification
$s = Invoke-RestMethod http://127.0.0.1:47830/api/state
$s.snapshot.devices[0] | Format-List name,presence_fa,connected,watching,cpu_fa,memory_fa,user,screen
Invoke-WebRequest "http://127.0.0.1:47830/api/device/$($dev.id)/thumbnail" -OutFile .tmp\thumb.jpg
(Get-Item .tmp\thumb.jpg).Length   # must be > 0 (about 11000 in the test run)
```

The same path runs automatically in `tools\e2e.ps1` (discovery, automatic approval, health,
thumbnail, broadcast, bulk class lock, attendance report, control, files, resume, interaction,
exam mode).

### Acceptance criteria for that test

- [x] the device is found without typing an IP (< 7 s)
- [x] the device joins the class with no approval click (class-code proof): `authorized = true`
- [x] immediately after: `connected = true`, `watching = true`
- [x] `cpu_fa`, `memory_fa`, `user`, `screen` are filled in
- [x] `/thumbnail` returns 200 with a valid JPEG
- [x] after a console restart the device reconnects **with no code**
- [x] the interface is English, left to right, with Latin digits everywhere
- [x] the About view shows the developer/supervisor/institute exactly
- [x] teacher broadcast: `broadcast.active = true` and `viewers ≥ 1` (8 frames in 4 s in E2E)
- [x] the bulk class lock runs on the agent and is logged on both sides
- [x] `/api/attendance.csv` returns a CSV with a BOM and the English header
- [x] the class interaction, ticker and exam-mode timer work end to end

---

## 3. Security tests that should be run (and their state)

| Test | State |
|---|---|
| Wrong class code | ✅ automated |
| Changed device key | ✅ automated |
| Replaying an old Hello | 🟡 the design covers it (nonce); no dedicated test |
| Malformed message / bad length | ✅ in `netsupp-protocol` |
| Command without an authenticated session | 🟡 no session exists without auth; no explicit test |
| POST with a foreign Origin (CSRF) | 🟡 implemented (`guard_origin`); no automated test |
| Malicious file path (folder traversal) | ✅ unit tests in `netsupp-core` and `netsupp-agent::files` |
| Privilege escalation through the protocol | ⬜ needs a fuzz test on the decoder |
| fuzz / proptest | ⬜ phase 9 |

---

## 4. Tests that have **not** been done (explicit limits)

* ❌ install and run on Windows 7, 8, 8.1, 10 (only Windows 11 build 26300 was tested).
* ❌ x86 and ARM64 (x64 only).
* ❌ a test with 10 to 200 simultaneous devices.
* ❌ packet loss, latency and network saturation tests.
* ❌ the Windows service (`install-service`) on a real machine.
* ❌ a driver load test (no WDK).
* ❌ a test on weak hardware (2 GB RAM, HDD).

None of these is assumed "accepted"; they are listed as remaining work in
`WINDOWS_COMPATIBILITY.md` and `ROADMAP.md`.

---

## 5. Testing rules for contributors

1. Every behavioural bug ⇒ first a test that fails, then the fix.
2. Network tests must bind `127.0.0.1:0` (a random port) so they never collide with a running
   instance.
3. Tests must not depend on the real network, the internet or user data.
4. Every screen-capture test must validate the output (magic + length), not just "it did not error".
5. Tests that need real Windows must be guarded with `#[cfg(windows)]`.