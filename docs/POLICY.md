# Banned-program policy

The teacher keeps one list of programs for the class; every agent stops any matching program and
reports it. This is the classroom's "please close the game" made automatic — it is not a security
boundary and it is honest about that.

## The list

`POST /api/policy` with `{ "banned": ["telegram", "steam", "notepad++"] }`, or the «برنامه‌های
ممنوع» card in the devices view (one name per line). The console normalises and stores the list in
its own database (`settings.process_policy`) and sends `AgentCommand::SetProcessPolicy` to every
authorised, connected device. A device that connects later receives the saved list as soon as it
is authorised, so the teacher does not have to press «اعمال» again.

Normalisation, on both sides:

- case is ignored and a trailing `.exe` is dropped, so `Telegram.EXE` becomes `telegram`;
- empty names, paths (`C:\…`, `a/b`) and names longer than 40 characters are dropped;
- at most 32 names, duplicates removed;
- a few programs are never stopped: the agent, the watchdog, the console, `explorer`, `csrss`,
  `wininit`, `winlogon`, `services`, `lsass`, `svchost` and `dwm`. Stopping any of them would take
  the machine or the classroom down.

An empty list turns the policy off.

## Enforcement

The agent keeps the list in `policy.json` next to its own files, so it survives a restart, and
applies it:

- **immediately** when the command arrives;
- **every two seconds** afterwards, so a program the student starts mid-lesson is caught.

A match is terminated with `OpenProcess(PROCESS_TERMINATE)` + `TerminateProcess`. Every stop is
written to the agent's audit log and sent to the console as
`Message::PolicyViolation`, which the console records in its own audit log, shows as a toast and
lists per device under «تخلف‌های اخیر» (program, pid and «بسته شد» / «بسته نشد»).

## Signature

Every list is signed with the console's Ed25519 key before it leaves:

- the signed bytes are `netsupp-policy-v1
<issued_ms>
<name>
<name>…` — the domain, the issue
  time and the list in order (`netsupp_protocol::policy_payload`);
- the agent checks the signature against the **console key it pinned at enrollment**; a missing or
  foreign signature is refused and audited as `policy_rejected`, and nothing is enforced;
- an issue time older than the one already stored is a replay and is refused too, so an old
  `policy.json` cannot be paired with an old signature to bring a lifted list back.

## Modes

The console sends one policy: a mode and a list.

| Mode | What the agent does |
|---|---|
| `off` | nothing; the list is kept but not applied |
| `deny` | stops every listed program (the original banned list) |
| `allow_preview` | reports the programs `allow` *would* stop, stops nothing |
| `allow` | stops every program that is **not** listed |

An allow-list that could reach `explorer` or the agent would take the lab down, so the agent keeps a
**base list** that no policy can include and every mode always leaves running: Windows' own shell and
services (`explorer`, `csrss`, `wininit`, `winlogon`, `services`, `lsass`, `svchost`, `dwm`, `smss`,
`fontdrvhost`, `ctfmon`, `sihost`, `taskhostw`, `runtimebroker`, `searchhost`,
`startmenuexperiencehost`, `textinputhost`, `shellexperiencehost`, `applicationframehost`,
`widgetservice`, `systemsettings`, `consent`, `lockapp`, `backgroundtaskhost`, `dllhost`, `taskmgr`,
`mmc`, `conhost`, `wudfhost`, `lsaiso`, `registry`, `secure system`, `system`, `memcompression`,
`idle`) and the classroom's own programs (`netsupp-agent`, `netsupp-watchdog`, `netsupp-console`,
`netsupp-setup`).

Two more rules keep `allow` from breaking a machine: it only considers a process in a **user session**
(services run in session 0) that owns a **visible window**, and it never targets itself. `deny` still stops
a listed program whatever its session or window, because a teacher asked for exactly that name.

An **empty `allow` list is refused** by both the console (as a 400 before anything is sent) and the agent
(as `policy_rejected`), because it would stop everything that is not on the base list.

The mode is part of the signed payload (`netsupp-policy-v2` + mode + issue time + list), so an old `deny`
signature cannot be replayed to lift a `allow` policy. The policy is stored in the agent's SQLite
(`agent.db`), so it survives a restart; a `policy.json` from an older version is moved into the database on
the first start and renamed `policy.json.migrated`. A user with administrator rights can still edit that
database — the signature means the console would see a mismatch on the next list, not that the database is
tamper-proof.

## Limits, stated plainly

- **Administrator can still edit the file.** The signature makes a hand-edited list detectable
  (the next signed list replaces it, and the file itself carries no valid signature for its own
  contents), but it does not stop a local administrator from removing the agent's protection.
- **Access denied is normal.** A program running as another user or at a higher integrity level
  cannot be stopped by an agent running as the student; the violation is still reported, with
  «بسته نشد».
- **Two seconds, not instant.** A program started right after a tick runs for up to two seconds.
  The apply click is immediate.
- **Process names only.** There is no publisher or path check, so a renamed copy of the same
  program is not recognised. Per-program firewall rules and "only these sites" are separate
  rows and are not built yet (next: internet and USB policy).
- **`allow` is about windows.** A program that keeps running without a window (a helper, a tray
  service started in the user session) is outside an allow-list; that is deliberate safety, not a bug.
- **No input lock, media or kernel driver.** Full mouse/keyboard lock, webcam/audio, USB policy and
  the signed driver remain phase 8 rows; the only input lock today is the full-screen overlay.

## Verified

With a temporary data folder on this machine, a headless console and a real agent:

1. a copy of `ping.exe` named `netsupp-policytest.exe` was running;
2. `POST /api/policy` with `netsupp-policytest` and `Telegram.EXE` returned the normalised list
   `["netsupp-policytest", "telegram"]` and reached the single connected device;
3. the copy was gone within a few seconds (`tasklist` found nothing) and the console showed
   «netsupp-policytest — بسته شد • همین حالا» with the pid;
4. the agent was restarted, and a fresh copy of the program was stopped again **without** the
   console sending anything, which is the persisted-policy check;
5. the card and the «تخلف‌های اخیر» list were opened in a browser and read back;
6. with the signature in place the same flow still worked end to end: the console signed the list,
   the agent verified it against the pinned key, stopped the program and replied
   `1 banned, 1 running handled`; the stored file carried `issued_ms` next to the names.

## Verified for the modes

With the modes built, the same temporary console and agent:

1. `POST /api/policy {mode:"allow", banned:[]}` was refused with «فهرست برنامه‌های مجاز نمی‌تواند خالی باشد»
   and nothing was sent;
2. `{mode:"allow_preview", banned:["explorer"]}` reached the device (`sent: 1`) and `/api/state` showed
   `allow_preview | فقط گزارش`; every violation in the panel said «فقط گزارش», and a running `ping.exe`
   was still running a few seconds later — a preview stops nothing;
3. `{mode:"deny", banned:["ping"]}` stopped that same `ping.exe` within two seconds and the panel said
   «بسته شد»;
4. the agent was restarted with the policy database as its only copy — `policy.json` did not exist — and a fresh
   `ping.exe` was stopped again with no console action, so the mode and list came back from SQLite;
5. `{mode:"off", banned:["ping"]}` applied and a fresh `ping.exe` was **not** stopped (`off` really turns the
   policy off, rather than falling back to the deny list).

The preview list named `firefox`, `freebuff`, `fdm`, `openconnect-gui` and `nvidia overlay` — the windows a
student can switch to — and not the session's services, driver hosts or the windowless `ping.exe` a script ran.
