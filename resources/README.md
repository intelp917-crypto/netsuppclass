# Resources

In this project every resource is **embedded in the binary** so an install can be a single
executable and a missing relative path can never happen.

| Resource | Real location | How it is loaded |
|---|---|---|
| dashboard page | `apps/netsupp-console/assets/index.html` | `include_str!` |
| stylesheet | `apps/netsupp-console/assets/styles.css` | `include_str!` |
| UI logic | `apps/netsupp-console/assets/app.js` | `include_str!` |
| logo image | `apps/netsupp-console/assets/logo.png` | served from the embedded asset set on `/assets/logo.png` |
| application icon | `resources/netsupp.ico` | used by the installer for shortcuts and the packaged icons |
| UI catalogue (English) | `crates/netsupp-localization/src/lib.rs` | Rust code |
| icons | inline SVG in `index.html`, vector drawing in GPUI | — |
| about / version / developer | `crates/netsupp-core/src/about.rs` | `AboutInfo` |

## No web font file any more

Until 1.5 the dashboard shipped a 50 KB subset webfont (`vazirmatn.woff2`) because the UI was
Persian. The interface is now English, so the font file, its `/assets/vazirmatn.woff2` route and its
`@font-face` block were removed; the CSS uses the system stack
(`"Segoe UI", Tahoma, sans-serif`). This removes a request per page load and keeps rendering
identical on every Windows machine, since Segoe UI ships with the OS.

The native GPUI windows (console and setup wizard) draw text through DirectWrite with the same Segoe
UI family, so the two surfaces share one typeface.

## Changing the typeface

Because nothing is embedded, changing the font means editing the stack in `styles.css` (dashboard)
and `theme.rs` (native windows). Keep it to fonts present on the target Windows versions; a webfont
would have to be re-embedded with `include_bytes!`.

## Application icon

`resources/netsupp.ico` is a real multi-size icon, it travels in the package, and it is compiled into
both executables: Tauri's own resource step puts it in the window, and `apps/netsupp/build.rs` compiles
it with the SDK's `rc.exe` into the agent together with the file's `VERSIONINFO` (name, description,
company, copyright and version). The installer uses the same icon for the Apps & features entry, the two
Start Menu shortcuts and the console's desktop shortcut; `tools/msi-e2e.ps1` reads the icon and the
version back after installing. A machine without the Windows SDK still builds: the agent then keeps no
icon and the build says so in a warning, instead of faking one.