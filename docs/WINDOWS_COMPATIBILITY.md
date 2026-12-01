# Windows compatibility — NetSupp Classroom

> **Rule of this document:** no version is called "supported" unless it was built and actually run
> there. Anything untested is written as "untested", not "supported".

---

## 1. Status matrix

| OS | Version/build | Architecture | Profile | Real state |
|---|---|---|---|---|
| Windows 11 | 22000+ (tested: 26300) | x64 | Modern | ✅ **built and run** (console + agent + screen capture) |
| Windows 10 | 1809+ (17763+) | x64 | Modern | 🟡 same profile and code path; **no field test** |
| Windows 10 | 1507–1803 (10240–17762) | x64 | Reduced | ⬜ untested |
| Windows Server 2019/2022 | — | x64 | Modern | ⬜ untested (no interactive-session features such as screen capture in session 0) |
| Windows 8.1 / 8 | 6.3 / 6.2 | x86/x64 | Legacy | ⬜ untested — needs the compatibility package and either WebView2 or headless mode |
| Windows 7 SP1 | 6.1.7601 | x86/x64 | Legacy | ⬜ untested — same limits plus no WebView2 |
| Windows Vista / XP | 6.0 / 5.1 | — | Unsupported | ❌ not supported (missing crypto and APIs) |
| ARM64 | — | arm64 | — | ⬜ build untested |

**Honest summary:** today only "Windows 11 x64" has actually been tested. Windows 10 very likely
works (same APIs, same code path), but that is an inference, not a measurement.

---

## 2. Automatic classification (real code)

`netsupp_windows_compat::caps::classify(major, minor, build)`:

```rust
(10, _) if build >= 17_763 => Modern,      // Win10 1809+, Win11, Server 2019+
(10, _) if build >= 10_240 => Reduced,     // Win10 RTM..1803
(6, 1) | (6, 2) | (6, 3)   => Legacy,      // Win7 SP1, Win8, Win8.1
_                          => Unsupported, // Vista and older
```

The version is read with `RtlGetVersion` (not `GetVersionEx`, which lies under compatibility mode)
plus `CurrentBuildNumber` from the registry. Display names come from `os_name_for`: `10.0.22000+` ⇒
"Windows 11", `10.0.x` ⇒ "Windows 10", `6.3` ⇒ "Windows 8.1", `6.2` ⇒ "Windows 8", `6.1` ⇒
"Windows 7".

---

## 3. Capabilities detected at runtime

| Capability | Detection | Used today |
|---|---|---|
| `gdi_screen_capture` | always present | ✅ **used** (the main capture path) |
| `dxgi_desktop_duplication` | `dxgi.dll` + version check | ✅ **used** (first capture backend, GDI fallback) |
| `wgc_screen_capture` | `Windows.Graphics.Capture` check | ⬜ detected only |
| `hardware_video_encode` | `mfplat.dll`/`msmpeg2vdec` check | ⬜ detected only |
| `audio_playback` | `audioses.dll` check | ⬜ detected only |
| `input_injection` | `SendInput` present | ✅ used by remote control |
| `multicast_discovery` | multicast socket creation | ✅ used |
| `ipv6` | IPv6 stack present | 🟡 detected; IPv6 discovery not implemented |
| `wake_on_lan` | Ethernet adapter present | ⬜ detected; magic packet not implemented |

**This table is the most important part of this document:** "detected" is not "used". The startup
chain says what this machine *can* do; the `backend` field on every captured frame says what actually
ran. Desktop Duplication is in use since 1.6.0, with an automatic fallback to GDI.

---

## 4. Per-device compatibility report

Every device in the UI, and both programs through `GET /api/diagnostics` and
`netsupp-console diagnostics`, produce a report like this:

```text
OS              : Windows 11 (x86_64, build 26300)
Support level   : Fully supported
Screen capture  : DXGI active (grab 0.9 ms); GDI fallback available
Hardware encode : detected (not used)
Input injection : supported (implemented)
Network discovery: on (UDP 47823 / TCP 47824)
Kernel driver   : not loaded — core features active
Agent service   : not installed / running
```

Levels: **fully supported** (Modern) · **reduced support** (Reduced) · **legacy, experimental**
(Legacy) · **not supported** (Unsupported).

---

## 5. Real limits per version

### Windows 10/11
* The console window needs Direct3D 11.1 (the same family as Windows 7 hardware). Without a usable
  device it falls back to the web dashboard; `--headless` works regardless.
* Screen capture happens in the interactive user session; in session 0 (a service) there is no
  desktop to capture. If the agent ran as a service, capture would have to happen in the user
  session (⬜ phase 9 — today the agent runs as a process in the user session).
* UAC/UIPI: input cannot be injected into windows running above the agent's level (a Windows
  design limit, not a bug). Secure desktops (Ctrl+Alt+Del, sign-in) cannot be captured or
  controlled.

### Windows 8.1 / 8
* No WebView2 ⇒ the console must use `--headless` plus a browser, or a native fallback (⬜).
* The `windows` crate lacks some newer APIs; the paths in use are isolated with `cfg` and
  fallbacks, but **untested**.

### Windows 7 SP1
* Needs SP1 + the SHA-2 updates + the VC++ runtime.
* No WebView2 ⇒ the same console limit.
* Some `windows` 0.62 APIs do not exist on 7; calls would have to be dynamic (`LoadLibrary` +
  `GetProcAddress`). Today only `module_available` does that; the rest assumes the API exists ⇒
  **must be reviewed before any Windows 7 claim**.

---

## 6. Several binaries, not one universal binary

Decision: **one x64 binary for Windows 10/11** (Modern/Reduced profiles), and later separate
packages for Legacy (x86/x64) with:
* the `i686-pc-windows-msvc` target,
* a GDI-only capture path,
* a console without WebView2 (headless plus browser, or a light native view).

Reason: a binary that runs everywhere has to avoid newer APIs or call them dynamically and check
existence on every hot path. Splitting is both simpler and faster.

---

## 7. Work required before claiming support for a version

- [ ] build on Windows 10 22H2 and run the end-to-end test (console + agent + capture).
- [ ] build x86 and test on 32-bit Windows 10.
- [ ] build ARM64 and test on a Snapdragon device or VM.
- [ ] Windows 8.1: build the Legacy package, test discovery/enrollment/capture, document limits.
- [ ] Windows 7 SP1: review every API call for dynamic loading, then test.
- [ ] Windows Server: test with session 0 and the service role.
- [ ] update this document with real results, not predictions.