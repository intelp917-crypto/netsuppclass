# Class interaction (phase 6A)

Goal: in a real class the teacher can collect feedback from the room without paper and without
walking around. Four surfaces:

| Capability | What it does | Acceptance |
|---|---|---|
| Raise hand | a student raises a hand from the agent window or the tray menu | p95 < 300 ms on a LAN |
| Got it / Not yet | one tap, two options | vote < 1 s |
| Poll / quick test | up to 4 options, live counts, correct answer after closing | vote < 1 s |
| Ticker | one line of text pinned on screen | shown < 1 s |

## 1. Data path

```
console (interaction panel)  ──InteractiveRequest──▶  agent (topmost window)
        ▲                                                    │
        └──────────── InteractiveReply ◀─────────────────────┘
console  ──Ticker──▶  agent (bar at the bottom of the screen)
```

* One interaction at a time; starting a new one closes the previous.
* Each device's answer is recorded once (unique key `interaction_id + device_id`).
* Offline device: the request waits in the queue and is delivered after reconnect.

## 2. How latency is measured

Latency = console clock at reply − `sent_ms` of the request. For a free raise-hand the agent's own
`ts_ms` is used.

**Explicit assumption:** classroom computers share one LAN and have no large clock skew (a few
seconds is normal and does not move p95 noticeably). The number is "user-perceived latency", not a
hardware-accurate measurement; negative values are clamped to zero.

## 3. Student window

`apps/netsupp-agent/src/interactive.rs` builds two Win32 windows from standard controls (no
WebView, no custom GDI+):

* **Interaction panel** — question + option buttons + "Raise hand" + "Close". Topmost but not
  input-capturing; the student can close it.
* **Ticker** — a single line at the bottom centre of the screen.

Both windows are cleared when the session ends (`clear_session`).

## 4. Teacher view (native GPUI window)

The "Class interaction" panel:

* buttons for hand / got it-not yet / poll / quick test;
* a "Custom question" field (Enter starts the poll);
* live counts per option as bars, answered-of-invited, average and p95 latency;
* a list of raised hands with relative time;
* "End interaction";
* the ticker field with Enter.

## 5. Test performed

`tools/e2e.ps1` on this machine (console + one agent):

```
OK:   Poll: 1 answers from 1 devices, first option: 1, p95 latency: 6ms
OK:   Interaction closed, and a second close is rejected
OK:   The raise-hand request was answered
OK:   Class ticker updated (revision=3)
OK:   The interaction is logged on both sides
```

## 6. What is not tested

* **The real student window and clicking its buttons**: the test runs with
  `interactive_test_mode` so no window or input appears on the host. The window's look has not been
  checked by eye.
* **30 devices at once**: p95 has not been measured on a real LAN with 30 devices; only 6 ms over
  loopback.
* **Anonymous questions and private messages**: the `anonymous` flag exists in the protocol and
  storage, but no anonymous-question or private-message view is built.
* **Quick test with automatic grading**: the correct option is stored (`correct`), but no grading
  or result view exists.