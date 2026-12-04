# Class assignment runs

One exercise, one clock, and a ranking of who finished first. This is the classroom part of a
programming assignment: the student's code and compiler stay on the student's own machine, and
nothing is compiled, uploaded for grading or sandboxed here.

## The run

`POST /api/assignment/start` with `{ "title": "…", "language": "python", "seconds": 1200 }`.

- `title` is trimmed, at most 120 characters.
- `language` is one of the ids the console offers (`python`, `gcc`, `gpp`, `clang`, `msvc`,
  `java`, `dotnet`, `node`, `go`, `rust`, `pascal`); anything else becomes `other`.
- `seconds` must be between 30 and 7200 (30 seconds to 2 hours).
- Only one run is open at a time: starting while a live run is open is refused, and an expired
  run is simply left behind. The run and its start time live in the database (schema 4,
  `assignment_runs`), so restarting the console does not lose the clock.

The console then sends `AgentCommand::AssignmentStart { run, title, language, seconds }` to every
authorised, connected device. `POST /api/assignment/close` closes it and sends `AssignmentStop`.
The run, the remaining seconds, the progress bar and the ranking are in the dashboard state
snapshot under `assignment`, so one event stream keeps the card current.

## The hand-in

The agent's tray menu shows «تکلیف را تمام کردم — <title>» only while a run is open. A press sends
`Message::AssignmentSubmit { run, ts_ms }` on the control channel; the agent forgets the run on
success so one click cannot produce two hand-ins.

The console accepts a hand-in when all of these hold, and otherwise refuses it with a toast and an
`assignment_refused` audit entry:

1. the run id is the latest run;
2. the run is not closed;
3. `started_ms ≤ ts_ms ≤ started_ms + duration`;
4. the device has not handed in for this run yet;
5. `ts_ms` is within five minutes of the console's clock.

Rule 5 is deliberate. `ts_ms` is the student's own clock, and a machine set an hour behind would
otherwise take first place by accident (or on purpose). The five-minute window is wide enough for
an unsynchronised classroom and narrow enough that the ranking still means something. It is a
classroom signal, not exam-grade proof: the console records the student's timestamp, and the audit
log records the place it earned.

## Places

`assignment_submissions` keeps `(run_id, device_id, submitted_ms)`. Places come from the whole
ranking, not from arrival order on the console:

- sorted by `submitted_ms`;
- two hand-ins less than one second apart share a place, so the next student moves to the
  following number (1, 1, 2);
- the dashboard shows the name (student name, else device name) and the time between the start
  and the hand-in.

The timer end is not a background job: once the window has passed, the stored run is past its
deadline, so the API and the card treat it as finished and further hand-ins are refused. Closing
it by hand writes `closed_ms` and stops the timer immediately.

## Not built

- A per-student view of their own place (the student only sees the tray balloon).
- A timer that freezes the student's machine when it ends; that is the overlay/exam mode, a
  separate feature.
- Compiling or running the submitted code. The toolchain list in the device card is presence only
  (see phase 9A in [`ROADMAP.md`](ROADMAP.md)).
