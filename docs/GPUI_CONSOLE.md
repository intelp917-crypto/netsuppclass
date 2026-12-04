# Native console window (GPUI)

Since this release the teacher console is a **native GPUI window**, not a WebView2 page.

## 1. Why it changed

The previous version showed an HTML page inside WebView2. On lab machines that had two real
problems:

1. **The desktop icon did not open the program.** If WebView2 was missing or broken (Windows 7/8,
   Server, N editions, or a damaged runtime), window creation failed and the process exited
   silently — from the user's point of view, nothing happened.
2. **A browser engine dependency** added size and attack surface to a native classroom program.

The window is now drawn with GPUI (Direct3D 11 renderer). On this machine the startup log reads:

```
Using GPU: NVIDIA GeForce RTX 4050 Laptop GPU
Created device with Direct3D 11.1 feature level.
Use Segoe UI as UI font.
```

Direct3D 11.1 is the same hardware family as Windows 7 through 11; no Vulkan or new driver is
required.

## 2. Architecture

```
┌──────────────── main thread ────────────────┐
│ Application::new().run(...)  ← GPUI window  │
│   NativeConsole (Render)                    │
│     reads  ──▶ LiveStore { Snapshot, thumbs }│
│     writes ──▶ HTTP POST 127.0.0.1:47830    │
└─────────────────────────────────────────────┘
┌──────────── runtime threads ────────────────┐
│ axum API + discovery + sessions + SQLite     │
│ publisher: Snapshot + JPEG thumbs, 4 Hz      │
└─────────────────────────────────────────────┘
```

* **Reads:** a publisher thread writes a full `Snapshot` plus thumbnails for connected devices
  into `LiveStore` every 250 ms; the UI repaints every 200 ms.
* **Writes:** every button is a `POST` to the same local API. Class rules (device approval, audit,
  offline queue, file-name validation) therefore live in one place and the web view and the native
  view can never drift apart.
* **Images:** thumbnails are JPEG drawn through `ImageSource::Image` (no WebView).

## 3. Parts of the native view

| Area | Content |
|---|---|
| Header | name, class code, online count, discovery state, broadcast button |
| Bulk action bar | class lock, unlock, view all, clear hands, attendance CSV, group message, shut down all |
| Device grid | card with live image, name, student, state, IP, transfer progress; filter all/online/offline/awaiting |
| Interaction panel | hand, got it / not yet, poll, quick test, custom question, live counts, p95, end interaction |
| Ticker | single-line field with Enter |
| Device panel | view/stop, message, overlay, remove overlay, mute, lock Windows, inventory, approve/block, shut down/restart/sign out, send file from the share folder, rename device and student |
| Footer | session start, version/build, short toast messages |

## 4. Running it and its modes

```powershell
# default: the Persian dashboard in WebView2
.\netsupp-console.exe

# native GPUI window (fallback for a computer without WebView2)
.\netsupp-console.exe --native

# headless (development/testing)
.\netsupp-console.exe --headless --config .\.tmp\console

# window smoke test: open, draw, close after 4 seconds
.\netsupp-console.exe --smoke-ms 4000 run

# render the wizard/dashboard scenes to PNG for review
.\netsupp-console.exe --render-preview out.png --scene student --scale 2
```

If GPUI cannot create a graphics device, the console falls back to WebView2 and then (with an
error message) to the default browser; no path ends silently.

## 5. Testing performed, and what was not checked

**Done**

* `cargo build --workspace` and `cargo test --workspace` green.
* `--smoke-ms 4000 run`: a real window was created, a D3D11.1 device chosen, Segoe UI loaded, the
  render loop ran and the process exited with code 0.
* The console's whole data path (discovery, connection, interaction, files, broadcast) is green in
  `tools/e2e.ps1` through the same local API.
* The window was captured with `tools/shot.ps1` after the layout and language change and inspected.

**Not checked**

* Pixel-level inspection of every panel at several DPI settings; one screenshot per revision was
  reviewed, not a full click-through.
* Real mouse/keyboard interaction inside the window (this environment must not drive the host's
  mouse). Button wiring is exercised through the API by E2E, not by clicking.
* Remote control by dragging on the preview image does not exist in the native view (starting and
  stopping a session does); the default dashboard window has it.

## 6. Text in GPUI: why the interface is English

GPUI 0.2 lays text out left to right in **logical** order and has no bidi pass. Rendering a
Persian title at 44 px made this visible: the string came out mirrored or with its words in
reverse, at every size, because the painter received glyphs in logical order and placed them
left to right.

Two options followed: ship a shaping/bidi layer, or stop drawing Persian in the window. The first
was tried (`netsupp-localization::rtl`, with unit tests), and it worked for simple lines while
adding a conversion step that had to be applied exactly once to every string — one missed call was
enough to produce a mirrored label, which is what kept happening.

The release takes the second option: the window is English, left to right, and `fa()` — the single
entry point every visible string passes through — is now a passthrough. The shaping code stays in
the crate, unused by the window, for the Persian report formatters and any future Persian surface.

### Visual review

The window is captured to PNG with `PrintWindow` and inspected:

```powershell
.\target\release\netsupp-console.exe --config .tmp\shot --smoke-ms 60000 run
powershell -File tools\shot.ps1 -ProcessName netsupp-console -Out window.png
```