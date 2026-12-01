# Installer and desktop shortcut

`netsupp-setup.exe` is a native Win32 program: no PowerShell, no `cmd`, no console window. The
same file installs either role.

## 1. Normal use

```
netsupp-setup.exe                               # graphical wizard
netsupp-setup.exe --role teacher --silent       # silent install (teacher)
netsupp-setup.exe --role student --code ABC123 --silent
netsupp-setup.exe --uninstall [--purge] [--silent]
netsupp-setup.exe --dir "D:\NetSupp"            # custom folder
netsupp-setup.exe --per-user                    # no UAC prompt
```

## 2. Two install modes

| Mode | Path | What gets registered |
|---|---|---|
| Machine (with UAC) | `C:\Program Files\NetSupp` | firewall rule, system watchdog (Task Scheduler, SYSTEM), `HKLM` registration, shortcut in the public Desktop |
| Per-user (no UAC) | `%LOCALAPPDATA%\Programs\NetSupp` | program + shortcut in the user's Desktop + `HKCU` registration; no firewall rule and no watchdog |

If the user declines the UAC prompt the installer **does not stop**: it shows a short message and
continues in per-user mode. That path exists for computers where the teacher has no administrator
rights.

## 3. Fixing "the icon does not open the program"

Possible causes and what this version does about them:

| Cause | Current behaviour |
|---|---|
| The old shortcut pointed at a deleted file | every legacy name (English, the previous Persian name, `?????? ????`) is removed from the public Desktop, the user's Desktop and the Start menu, then recreated |
| The console process died silently at startup (no WebView2) | the native GPUI window replaced WebView2; if that is unavailable too, WebView2 and then the default browser are tried |
| The startup error was only visible in a vanishing console | every startup failure shows a **MessageBox** with the path of `console.log` |
| Double-click while an instance is already running | if the local port belongs to the running instance, that window is brought forward (`FindWindow` + `SetForegroundWindow`) instead of exiting silently |
| A `.lnk` without `ShowCmd` | `SetShowCmd(SW_SHOWNORMAL)` is now set explicitly |

Manual diagnosis:

```powershell
Get-Content "$env:LOCALAPPDATA\NetSupp\Console\console.log" -Tail 40
Get-Content "$env:ProgramData\NetSupp\setup.log" -Tail 40
```

## 4. The colours were wrong, and why

The off-screen bitmap was created with `CreateCompatibleBitmap`, given the
**memory DC** as its reference. A memory DC has no colour bitmap selected, so
Windows returned a one-bit monochrome bitmap: every frame of the wizard was
drawn in black and white, with anti-aliased text coming out as dithering. The
preview PNG (`--render-preview`, which always used a real DIB section) looked
correct, which is why the bug only showed in the running window.

The surface is now a 32-bit **DIB section** (`CreateDIBSection`, `biBitCount =
32`), and `the_frame_surface_is_a_colour_bitmap` in `ui.rs` renders a frame into
it and reads three pixels back, so a monochrome surface cannot come back.

`rounded()` with a radius of 0 built an empty path and drew nothing, so bands and
hairlines now go through `fill_rect()`, and captions wrap instead of being
clipped at the edge of their card.

## 5. The wizard layout

Every screen is in the gallery in [`../README.md`](../README.md) §0.1; the images are rendered by
`--render-preview` from the source, not hand-made.

One 900×620 window, two halves:

* an indigo brand rail (`#1E1B4B`) with the product mark, the name and the three
  steps; it replaces the floating "SETUP STEPS" list that used to sit in the
  middle of the white page;
* a white work area with the title, two role cards, the class-code field (a real
  `EDIT` control positioned over a drawn frame) and the action row;
* the success screen owns the page: no title block, just the check, the message
  and Finish.

Every rectangle is a `const` used by both the painter and the hit test, so a
click can never land on something other than what is drawn.

## 6. No flicker in the installer window

The wizard draws with GDI+ but no longer paints **directly onto the window**:

* every frame is drawn into an offscreen bitmap the size of the window and blitted once;
* `WM_ERASEBKGND` is consumed and the window class does not use `CS_HREDRAW|CS_VREDRAW`, so
  resizing does not wipe the whole frame;
* during installation `InvalidateRect` is called only when the percentage or the status line
  changes (previously the whole window was redrawn every 60 ms).

## 7. Building the package

```powershell
.\installers\build-setup.ps1           # folder + ZIP
.\installers\build-setup.ps1 -Exe      # + IExpress single file
```

Output lands in `dist\NetSupp-Setup-<version>\` and `dist\NetSupp-Setup-<version>.zip`.

## 6. Tests performed

* `netsupp-setup.exe --self-test <dir>`: writes and reads `agent.json` and creates a shortcut
  with the product name.
* `cargo test --workspace` and `tools/e2e.ps1` green.
* **A real install with UAC has not been done on this machine** (it needs an administrator
  decision); the machine install path, firewall registration and watchdog should be confirmed once
  on a test device.

## 7. Application icon

The product icon is one `.ico` file with seven sizes (16, 24, 32, 48, 64, 128 and 256):

- `build.rs` and `embed-resource` compile it into all three executables (`netsupp-setup.exe`,
  `netsupp-console.exe`, `netsupp-agent.exe`), so Explorer and the taskbar show the right icon even
  when `netsupp.ico` is not next to the program;
- it is set on the desktop and Start menu shortcuts with `SetIconLocation`;
- it is drawn in the installer header;
- the student's tray icon falls back to the embedded copy when the file is missing.

## 8. No cmd window

All three programs link with the `windows` subsystem, so double-clicking a shortcut opens no black
window. To keep command-line output usable, the console calls
`AttachConsole(ATTACH_PARENT_PROCESS)` at startup: started from PowerShell or cmd it prints there;
started from Explorer it creates no console at all.

## 9. Wizard layout

The wizard uses a standard installer layout: a header with the icon and version, a "setup steps"
column, role cards, the class-code field, and a footer with the primary button on the right and
"Cancel" beside it. Every screen can be rendered without opening a window:

```
netsupp-setup.exe --render-preview ui.png --scene student|teacher|progress|success|uninstall [--scale 2]
```