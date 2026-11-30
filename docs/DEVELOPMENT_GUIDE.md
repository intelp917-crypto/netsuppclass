# Development guide — NetSupp Classroom

---

## 1. General rules

1. **No heavy dependencies.** Every new crate needs a reason; Electron, server-side JavaScript
   runtimes and heavy GUI frameworks are out.
2. **One language in the code.** Identifiers are English; every user-visible string is English and
   lives with the view that draws it, or in `netsupp-localization`. A new Persian literal in
   product code is a bug — the localization guard test fails on it.
3. **Every Windows API sits behind detection.** If an API may be missing, provide a fallback and
   report it in the compatibility output; never `unwrap` an FFI call.
4. **No `panic` on the network path.** Errors are returned; `panic = "abort"` in release means
   every panic is a full exit.
5. **No polling.** Use a timer or an event; if you must poll, document the interval.
6. **Every privileged command goes through one door** (`agent::execute_command`) where permission
   and confirmation are checked.

---

## 2. Code style

* `cargo fmt` before every commit.
* `cargo clippy --workspace -- -D warnings` must be clean (existing warnings are being cleared).
* Group imports: std, external crates, internal crates.
* Public functions get an English doc comment explaining **why**, not a restatement of the
  signature.
* `unsafe` only in `netsupp-windows-compat`, always with a `// SAFETY:` comment explaining why it
  is sound.
* Errors use `thiserror`; user-facing message text is composed in the view layer.
* Text sizes come from the design scale (12.5 px floor); colours come from the theme tokens. The
  `theme::tests::drawing_code_uses_only_tokens` guard fails a raw `0xFFRRGGBB` in `ui.rs`.

---

## 3. Adding a protocol message

1. Define the struct in `crates/netsupp-protocol/src/messages.rs`.
2. Add a variant to `Message` (at the **end** of the enum, for backwards compatibility).
3. Add a round-trip test in the same file (copy the existing pattern).
4. If the message is used in a session, pick its channel (`Channel::…`).
5. If the protocol version must move (an existing message changes meaning), bump
   `PROTOCOL_VERSION` and review `MIN_SUPPORTED_VERSION`.
6. Document it in `NETWORK_PROTOCOL.md` (and the relevant `PROTOCOL_V*.md`).

## 4. Adding a management command

1. A new variant in `AgentCommand` (end of the enum).
2. Implement it in `apps/netsupp-agent/src/main.rs::execute_command`, checking permission
   (`allow_admin_commands`) and returning an English result sentence.
3. If the action is destructive, add a confirmation dialog in the view (`confirmAction()` in
   `native.rs`, `confirm()` in `app.js`).
4. Record it in the audit log from the console side (`AuditAction`) — a new variant plus its
   English label.
5. Test: at least one test that the command runs through the session and returns a reply, and an
   E2E assertion in `tools/e2e.ps1` if it is user-visible.

## 5. Adding a Windows capability

1. Detection function in `netsupp-windows-compat/src/caps.rs` + a field in `Capabilities`.
2. Implementation under `#[cfg(windows)]` with a non-Windows fallback (so tests still run).
3. If the API may be absent: `module_available` / dynamic `GetProcAddress`.
4. Add it to the `diagnostics` report and to `Capability::as_str`.
5. Document it in `WINDOWS_COMPATIBILITY.md` and say whether it is "detected" or "used".

---

## 6. Map of key files

| Work | File |
|---|---|
| Configuration and default ports | `crates/netsupp-core/src/config.rs` |
| Jalali calendar and number formatting | `crates/netsupp-core/src/{jalali,persian}.rs` |
| Frame and message format | `crates/netsupp-protocol/src/{lib,messages}.rs` |
| Identity, signature, HMAC, AEAD, DPAPI | `crates/netsupp-security/src/{identity,session,keystore,ratelimit}.rs` |
| Packets and peer table | `crates/netsupp-discovery/src/{packets,lib}.rs` |
| Handshake and session | `crates/netsupp-network/src/{handshake,session}.rs` |
| Screen capture, metrics, SCM, WTS | `crates/netsupp-windows-compat/src/*.rs` |
| Console state and connections | `apps/netsupp-console/src/state.rs` |
| HTTP routes and SSE | `apps/netsupp-console/src/api.rs` |
| Native console window | `apps/netsupp-console/src/native.rs` |
| Web dashboard | `apps/netsupp-console/assets/{index.html,styles.css,app.js}` |
| Agent loop and commands | `apps/netsupp-agent/src/main.rs` |
| Console pinning in the agent | `apps/netsupp-agent/src/trust.rs` |
| Installer wizard | `apps/netsupp-setup/src/{ui,install,theme,sys}.rs` |

---

## 7. Working with test data

All test data lives in `.tmp/` and is git-ignored:

```text
.tmp/console/console.json      console configuration
.tmp/console/console.db        database
.tmp/console/identity.bin      console identity (DPAPI)
.tmp/console/audit.jsonl       audit log
.tmp/agent/agent.json          agent configuration
.tmp/agentdata/…               agent data
```

**Never** create test data in `%PROGRAMDATA%` or `%LOCALAPPDATA%`; point `--config` at `.tmp`
instead. (That bug happened once and was fixed: `--config` now forces the data directory.)

---

## 8. Pre-commit checklist

- [ ] `cargo fmt`
- [ ] `cargo build --workspace`
- [ ] `cargo test --workspace`
- [ ] if network or security behaviour changed: the related integration test is green
- [ ] if a new user-visible feature was added: the strings are English and the layout was checked
- [ ] the documentation was updated (ROADMAP and the technical document)
- [ ] no keys, class codes or personal paths in code or logs