# Performance and measurements — NetSupp Classroom

> The numbers here are **measured**, not targets. Every figure carries its date, build
> (debug/release) and test conditions. Where nothing was measured, this document says so.

---

## 1. Engineering targets

| Component | Target | Basis |
|---|---|---|
| agent, idle | < 0.5% of one core | two-core lab hardware |
| agent memory | < 35 MB working set | 2 GB total RAM |
| console with 100 devices | responsive UI, never blocking | "tens to hundreds of devices" |
| thumbnail frame | < 25 KB | 100 devices × 1 fps must not saturate the network |
| command | < 100 ms latency on a LAN | instant teacher feedback |
| discovery | < 10 KB/s at 100 devices | never the bottleneck |

---

## 2. Measured results

### 2.1 Resource use (25 November 2026)

Environment: Windows 11 build 26300, 12 cores, **debug** build (`cargo build`), headless console,
one connected agent, the agent **streaming a 400-pixel screen at 1 fps** (the normal worst case,
not idle).

| Process | Working set | Private bytes | Threads | Handles | CPU over 10 s |
|---|---|---|---|---|---|
| `netsupp-agent` | 23.2 MB | 3.7 MB | 9 | 207 | 0.34% of one core |
| `netsupp-console` | 18.7 MB | 3.4 MB | 6 | 226 | 0.07% of one core |

Method: two `Get-Process` samples 10 s apart; CPU = (ΔCPU / 10) × 100 ÷ core count. Working set
includes shared pages; **private bytes are the real measure** and both processes stay under 4 MB.

### 2.1.1 The cost of a browser engine

Measured separately on the same machine with the WebView2 dashboard:

| Process | Working set |
|---|---|
| `netsupp-console.exe` (main) | 30 MB |
| `msedgewebview2.exe` (three helpers) | 138 + 65 + 20 = ~223 MB |

⇒ the web path costs about **250 MB**, most of it the browser engine rather than our code. That is
acceptable on a **teacher** machine, but it is exactly why the console's own window is now native
GPUI (Direct3D 11.1, no browser engine): the shippable window adds no engine at all. `--headless`
plus a browser remains the light option for very weak machines and for Windows 7/8 where WebView2
does not exist. **No claim is made that the web dashboard is light.**

### 2.2 Binary size (release, LTO fat, strip, panic=abort)

| File | Size |
|---|---|
| `netsupp-agent.exe` | **3.99 MiB** (4,181,504 bytes) |
| `netsupp-console.exe` | **11.28 MiB** (11,825,664 bytes) |
| `netsupp-setup.exe` (the wizard) | **0.48 MiB** (504,320 bytes) |
| `NetSuppClassroom-Setup.exe` (single file, IExpress) | **6.40 MiB** (6,709,248 bytes) |
| `NetSupp-Setup-<version>.zip` (agent + console + wizard + guide) | **7.67 MiB** (8,044,163 bytes) |

The console is the largest binary because it links the GPUI/Direct3D window stack and the WebView2
path; the agent, which runs on every student machine, stays near 4 MiB.

No external runtime is required (no .NET, Electron or Java). The console window draws with GPUI on
top of the OS's Direct3D 11.

### 2.3 Image bandwidth

| Mode | Sent resolution | Rate | Quality | Observed frame size |
|---|---|---|---|---|
| Network thumbnail | 400 px | 1 fps | 45 | **~11 KB** (source 2560×1440) |
| Detailed view | 960 px | 10 fps | 65 | **~62 KB** (≈620 KB/s for the one watched device) |

### 2.3.1 Capture backend: Desktop Duplication against GDI (30 November 2026)

Same machine, **release** build, `cargo test --release -p netsupp-windows-compat -- --ignored --nocapture`,
ten grabs per row; each row is the whole path (grab → downscale → pointer → JPEG):

| Target | DXGI average | DXGI best | GDI average | GDI best | Frame size (DXGI / GDI) |
|---|---|---|---|---|---|
| 1280 px, q70 | 59.4 ms | 30.5 ms | 52.8 ms | 47.6 ms | 133 KB / 165 KB |
| 960 px, q65 | **21.7 ms** | 20.7 ms | 40.5 ms | 38.3 ms | 63 KB / 75 KB |
| 640 px, q60 | **12.9 ms** | 12.6 ms | 39.7 ms | 33.8 ms | 31 KB / 36 KB |
| 400 px, q45 | **0.9 ms** | 0.01 ms | 32.5 ms | 26.2 ms | 12 KB / 13 KB |

Read it carefully:

* At 1280 the accelerated path is **not** faster: the JPEG encoder dominates, and GDI's driver-side
  `StretchBlt` is cheaper than the box filter in our code. That is why the detailed view is 960 px
  rather than 1280 — 21.7 ms there is 22 % of one core at 10 fps, against 32 % for GDI at 6 fps.
* At 960 and below DXGI wins clearly (1.9× to 2.9×); at 400 px the average is dominated by cache hits
  on an unchanged desktop (0.01 ms best), which is the real steady state of a quiet classroom.
* The best-case 30 ms at 1280 is the GPU-only cost; the average includes the encoder.
* These are single-machine numbers on one 2560×1440 laptop; a lab desktop at 1920×1080 is cheaper to
  read and encode. Nothing here is a claim about a field machine.

⇒ 30 devices at thumbnail rate is roughly **330 KB/s** in total — tolerable on 100 Mbit Ethernet or
ordinary Wi-Fi, which is exactly why thumbnails are small and slow and quality is raised only for
the selected device.

### 2.4 Timings

| Event | Observed |
|---|---|
| console start until `/api/state` answers | ≈ 1 s (debug) |
| agent discovery after launch | < 7 s (15 s announce cycle, immediate first announce) |
| enrollment + session connect | < 1 s after approval |
| reconnect after a console restart | automatic, no code, < 10 s |
| first screen frame after approval | ≈ 1 s |

---

## 3. What has **not** been measured

Honesty beats a nice number:

* ❌ resource use in a **release** build (it should be lower; not measured).
* ❌ tests with 10/30/50/100/200 devices — they need many VMs or a simulated agent that does not
  exist yet.
* ❌ tests on weak hardware (two cores, 2 GB RAM, HDD).
* ❌ command latency on a real LAN with a switch and Wi-Fi (only loopback measured).
* ❌ detailed-view frame rate and its bandwidth.
* ❌ packet loss, high latency and network saturation tests.

Suggested tools for closing these gaps: `tools/bench.ps1` (resource sampling) and a "simulated
agent" that opens n connections (⬜).

---

## 4. Performance decisions and why

| Decision | Why |
|---|---|
| zero polling while idle | the agent only has an announce timer (15 s) and a heartbeat (15 s); the console is event-driven |
| 400 px / 1 fps thumbnails instead of video | 30 video streams would make the network unusable |
| droppable screen queue | control latency never queues behind stale frames |
| GDI `StretchBlt` kept as the fallback | it downscales in the driver and works without WDDM, RDP or on the Basic Display Adapter |
| DXGI first, box-filter downscale on the CPU | the composited frame costs one GPU copy; the box average keeps thin text readable |
| Detailed view at 960 px, not 1280 | at 1280 the JPEG encoder dominates and the accelerated path stops winning |
| Last encoded frame reused while nothing changes | a static screen costs no capture and no encode at all |
| JPEG instead of PNG | better ratio and speed for desktop images with text |
| `postcard` + 12-byte header | near-zero message overhead; a `Ping` is two bytes |
| one SQLite connection behind a `Mutex` | removes lock contention and pooling; the data set is small |
| `panic = "abort"` + LTO fat + strip | the agent stays at 4 MiB with no unwinding code |
| native GPUI window instead of a browser engine | no engine in the shipped window; the dashboard is the default window |

---

## 5. Reproducing a measurement

```powershell
# 1) release build
cargo build --release -p netsupp-console -p netsupp-agent

# 2) run the console and one agent (see the README quick start)

# 3) sample resources
.\tools\bench.ps1 -Seconds 30
```

`tools/bench.ps1` automates that method and writes a CSV so releases can be compared.