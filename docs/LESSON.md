# Lesson sessions (M1)

A lesson is one object the teacher starts and ends, instead of five separate
switches. Around it the console answers the two questions that decide whether a
lesson goes well: *is the room ready?* and *what happened?*

## 1. The lesson object

- `POST /api/lesson/start { title, note? }` — opens a lesson. Only one can be
  open; a second start is refused with «یک درس باز است؛ اول آن را ببندید».
- `POST /api/lesson/close` — closes it and freezes the duration.
- Stored in SQLite (schema 5): `lessons(id, title, note, started_ms, ended_ms)`
  and `lesson_events(lesson_id, kind, device_id, ts_ms, detail)`. The teacher's
  database is on the teacher's machine, so it is not affected by a frozen
  student image.
- Every event that matters while a lesson is open is appended with its offset:
  `lesson_started`, `device_joined`, `assignment_started`,
  `assignment_submitted`, `assignment_closed`, `policy_applied`,
  `policy_violation`, `broadcast_started`, `broadcast_closed`, `lesson_closed`.
  A lesson that is not open gets no events; starting an assignment without a
  lesson still works (the two features stay independent).

## 2. Workshop readiness («آمادگی کارگاه»)

`GET /api/readiness` returns one verdict per known device, computed from what the
console already receives (`apps/netsupp-console/src/readiness.rs`):

| Check | Level |
|---|---|
| not connected / not authorised | ایراد |
| free disk below 2 GB | ایراد |
| agent version different from the console | هشدار |
| clock more than 2 minutes away from the console | هشدار |
| no health report for more than 2 minutes | هشدار |
| no programming toolchain found | هشدار |

`POST /api/readiness/refresh` sends `RequestInventory` to every device and
returns the new rows, which is what the «بررسی همه» button does after the
teacher installed a toolchain.

The dashboard shows the counts in the lesson card and one chip per device; the
device panel repeats the verdict and the reasons.

## 3. The report

- `GET /api/lesson/report.html` — a self-contained Persian, right-to-left page
  (the console's own Vazirmatn, inline CSS, print styles) with the day, the
  duration, the readiness counts, one row per device (student, verdict, reason,
  toolchains, top three foreground apps), the assignment ranking, the
  banned-program violations and the event timeline with offsets.
- `GET /api/lesson/report.csv` — the same facts as CSV with a UTF-8 BOM, so
  Excel shows the Persian text correctly.
- Both return 404 until a lesson exists. The HTML escapes every device-supplied
  string; the dashboard never inserts them as markup either.

Only the newest lesson is reported: a lesson is the unit of the report, not the
term. Keeping every lesson and listing them is the next step if teachers ask for
it.

## 4. Tested

- `cargo test --workspace` green, including: the lesson timeline is time-ordered
  and never re-closes; events belong to their own lesson; the HTML escapes a
  `<script>` title and carries the device, the ranking and the readiness line;
  the CSV starts with a BOM and quotes a comma; offsets read «۱:۰۲:۰۳».
- **End to end on this machine** with the real console and a real agent:
  start a lesson, start an assignment inside it, read `/api/state` (lesson open,
  events «۰:۰۰ شروع درس», «۰:۰۰ شروع تکلیف», «۰:۰۲ ورود دستگاه»), readiness
  «آماده», report HTML 200 (2 645 bytes, `dir="rtl"`, title and device present),
  CSV 200 with a BOM, then close both and see «پایان یافته» with five events.
- The screenshot in the README is the dashboard of that run.

## 5. Not tested / open

- A real hand-in from a student's tray was not performed in this run, so the
  ranking table of a real report stayed empty; the ranking rendering is covered
  by the unit test with seeded data.
- The report is not sealed or signed; an auditor can tell it was produced by the
  console only by where it came from. Signing reports belongs with the phase 8
  delivery work.
- Lesson history (a list of past lessons, export of the term) and the student
  HUD are the next milestone (M2).
