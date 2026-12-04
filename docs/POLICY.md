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

## Limits, stated plainly

- **Not signed.** The list is a JSON file next to the agent's data; it is not signed with the
  console key (the roadmap row for that is still open). A user with administrator rights can edit
  it.
- **Access denied is normal.** A program running as another user or at a higher integrity level
  cannot be stopped by an agent running as the student; the violation is still reported, with
  «بسته نشد».
- **Two seconds, not instant.** A program started right after a tick runs for up to two seconds.
  The apply click is immediate.
- **Process names only.** There is no publisher or path check, so a renamed copy of the same
  program is not recognised. Per-program firewall rules and "only these sites" are separate
  phase 7 rows and are not built.

## Verified

With a temporary data folder on this machine, a headless console and a real agent:

1. a copy of `ping.exe` named `netsupp-policytest.exe` was running;
2. `POST /api/policy` with `netsupp-policytest` and `Telegram.EXE` returned the normalised list
   `["netsupp-policytest", "telegram"]` and reached the single connected device;
3. the copy was gone within a few seconds (`tasklist` found nothing) and the console showed
   «netsupp-policytest — بسته شد • همین حالا» with the pid;
4. the agent was restarted, and a fresh copy of the program was stopped again **without** the
   console sending anything, which is the persisted-policy check;
5. the card and the «تخلف‌های اخیر» list were opened in a browser and read back.
