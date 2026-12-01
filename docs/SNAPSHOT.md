# Class snapshot

A live grid answers "what is happening now"; a snapshot answers "what was on every desk at 10:32".
It is one button, one folder and one JSON index, and it needs no new protocol message.

- Console window: **Snapshot** in the class bar.
- Dashboard: **Snapshot class** next to Attendance.
- API: `POST /api/snapshot` (no body) → the report below, or `400` with a message when no device is
  connected.

---

## 1. What happens when it runs

1. Every **approved and connected** device is selected. Offline, blocked and unapproved devices are
   not contacted and do not appear in the result.
2. The console remembers, per device, the thumbnail version it already had and the watch settings
   that were in force.
3. It sends the ordinary `StartScreenWatch` command with `1280 px, 1 fps, quality 72` — the same
   message a "Live view" uses, understood by every agent since 0.3.
4. It polls its own thumbnail store every 150 ms for up to **3.5 s**, and accepts a frame only when
   its version is **newer than the baseline**. An old frame is never passed off as this snapshot.
5. It writes the folder and the index, then puts every device back: devices that were being watched
   keep their settings, everything else returns to the grid rate (400 px, 1 fps, quality 45).

The call is synchronous and answers when the folder is written, so a script gets the truth instead
of an acknowledgement.

## 2. What lands on disk

```text
<data_dir>/snapshots/2026-12-01_00-26-57/
├── 01-Lab-1.jpg
├── 02-Lab-2.jpg
└── index.json
```

`index.json`:

```json
{
  "created_unix": 1796084817,
  "folder": "...\\snapshots\\2026-12-01_00-26-57",
  "captured": 1,
  "missing": 0,
  "entries": [
    {
      "device": "58d927ddf58ba29eb8665b8ad3a5c7c3",
      "name": "Lab 1",
      "student": "",
      "ip": "127.0.0.1",
      "os": "Windows 11",
      "foreground": "freebuff — Freebuff: The free coding agent",
      "file": "01-Lab-1.jpg",
      "bytes": 138241,
      "note": null
    }
  ]
}
```

Rules that the code enforces:

* **The folder name is UTC** (`YYYY-MM-DD_HH-MM-SS`), so two consolas in different time zones name
  the same moment the same way.
* **File names are sanitised**: ASCII letters and digits are kept, every other run becomes one dash,
  40 characters maximum, and an ordinal prefix keeps them unique. `../../etc/passwd` becomes
  `etc-passwd`, so a device name can never write outside the folder.
* **A missing device is recorded, not hidden**: `file: null` and a `note`. "18 of 20" stays visible.
* **Nothing is deleted or uploaded.** Snapshots accumulate in the data folder until the teacher
  removes them.

## 3. Privacy

A snapshot is a copy of student screens, so it is treated as sensitive:

* It is written **only** on the teacher's machine, inside the console data folder. No snapshot is
  sent to a device or to any server.
* The console audits the action as `snapshot_saved` with the count and the folder, and shows the
  folder in a toast.
* The console does not read, analyse or upload the images afterwards; it only writes them.
* A teacher who takes snapshots is doing so with their own account and their own session, and the
  audit row exists so that is visible later.

## 4. Limits, stated plainly

* **No contact sheet.** The images are separate files; there is no combined image and no ZIP in this
  version.
* **A device that is asleep or offline cannot be photographed** — it is listed with a note instead.
* **3.5 s is a classroom assumption**, not a network guarantee: a device whose link is saturated can
  miss the window. The report says so rather than pretending it captured everything.
* **The frame is the desktop, not a specific window.** Window capture through
  Windows.Graphics.Capture is still only detected, not used.
* **Verified on one device** (this machine): one device captured, JPEG valid, index correct, devices
  restored to the grid rate. A 30-device run is still a field test.

## 5. Tests

* `apps/netsupp-console` — `civil_from_unix` against the epoch, a leap day and a known date;
  `snapshot_folder` path shape; `safe_name` against path traversal, non-ASCII names and length.
* Manual end-to-end run: headless console + one agent → `POST /api/snapshot` returned
  `captured: 1, missing: 0`, wrote `snapshots/2026-12-01_00-26-57/01-Lab-1.jpg` (138,241 bytes,
  JPEG `FF D8`) and an `index.json` naming the device, its OS, its address and the window in front;
  the image was opened and shows the real desktop with the pointer.
