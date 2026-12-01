# Protocol version 4 — class interaction

Version 4 sits on top of protocol 3 and adds three messages and one concept: "the class's active
interaction" and "the ticker". Nothing structural changed on the wire: same length-prefixed framing,
same ChaCha20-Poly1305, same Ed25519 signatures.

| Value | Version |
|---|---|
| `PROTOCOL_VERSION` | `4` |
| `MIN_SUPPORTED_VERSION` | `4` |

> The current protocol is 5 ([`PROTOCOL_V5.md`](PROTOCOL_V5.md)). Version 4 is documented here
> because it introduced the interaction messages; a version 4 peer is refused by a 5 console and
> vice versa.

> Agent and console must both be version 4; version 3 is deliberately not supported so the
> "missing answer" behaviour of older classes cannot happen. Upgrading is done by installing the new
> package (reinstalling keeps the data).

## 1. Channel

All three new messages travel on the **Control** channel — the same channel as management commands —
so they are never stuck behind a screen or file stream.

## 2. Messages

### `InteractiveRequest` (console → agent)

| Field | Type | Meaning |
|---|---|---|
| `id` | `u64` | unique interaction id |
| `kind` | `Hand` \| `Understood` \| `Poll` \| `Quiz` | kind |
| `prompt` | text | the question shown |
| `options` | list of text | up to 4 options; empty for `Hand`/`Understood` |
| `anonymous` | `bool` | answer without a name in the teacher view |
| `sent_ms` | `u64` | console clock at send (for latency) |
| `revision` | `u64` | monotonic class-state revision |
| `closed` | `bool` | when true, the agent closes the window for that `id` |

### `InteractiveReply` (agent → console)

| Field | Type | Meaning |
|---|---|---|
| `id` | `u64` | same id; `0` = a raise-hand with no request |
| `kind` | type | repeats the request kind |
| `choice` | `Option<u8>` | option index (zero-based) |
| `text` | text | free-text answer (empty today) |
| `ts_ms` | `u64` | agent clock at reply |

### `Ticker` (console → agent)

| Field | Type | Meaning |
|---|---|---|
| `text` | text | one line of class text; empty = hide |
| `revision` | `u64` | detects a stale ticker after reconnect |

## 3. Behavioural rules

1. **One active interaction at a time.** Starting a new one closes the previous one (a `closed =
   true` message is sent for it).
2. **Answers after closing are refused.** The console matches replies by `id` and discards replies
   for a closed interaction; they are not audited either.
3. **An invalid choice is discarded.** A `choice` beyond the option count is not stored (the
   got-it/not-yet kind treats two options).
4. **Latency** = console `now_ms()` − the interaction's `sent_ms`. For a free raise-hand (`id = 0`)
   the agent's own `ts_ms` is used, because there was no request. Assumption: every device on the
   LAN is within a few seconds of the others (documented in [`INTERACTION.md`](INTERACTION.md)).
5. **Raising a hand is always allowed.** Even with no open interaction the agent may send
   `InteractiveReply { id: 0, kind: Hand }`.

## 4. Storage

Database schema version 3 (automatic migration from 2):

* `interactions` — one row per interaction (`kind`, `prompt`, `options_json`, `anonymous`, `correct`,
  `sent_ms`, `revision`, `opened_at`, `closed_at`).
* `interaction_targets` — devices the request went to (`delivered`, `sent_ms`); this table is also
  the offline queue.
* `interaction_responses` — one row per answer (`interaction_id`, `device_id`, `choice`, `text`,
  `latency_ms`, `at`), with a unique key enforcing one answer per device.

An offline device stays in `interaction_targets` and the open request is re-sent when it reconnects
(`deliver_pending_interactive`).

## 5. Tests

`tools/e2e.ps1` ("class interaction" section) with `interactive_test_mode = true` on the agent:

* a three-option poll opens, an automatic answer is recorded, `counts[0] >= 1`, `latency_p95_ms` is
  present;
* closing the interaction succeeds and closing it again is rejected with 409;
* the "raise hand" request gets an answer;
* the ticker is stored with a `revision`;
* the audit on both sides is checked (`interactive_requested` on the console and "Automatic quiz
  answer" on the agent).

`interactive_test_mode` exists for tests only and opens no student window, so the test host is never
disturbed.