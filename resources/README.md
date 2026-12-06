# Resources

| Resource | Real location | How it is loaded |
|---|---|---|
| teacher window | `apps/netsupp-ui/web/index.html`, `app.js`, `styles.css` | embedded by Tauri's `frontendDist` |
| design tokens | `resources/design-tokens.json` | generated into `apps/netsupp-ui/web/tokens.css`; a drift test fails |
| student reader page | `apps/netsupp/web/reader.html` | `include_str!` in `apps/netsupp/src/reader.rs` |
| application icon | `resources/netsupp.ico` | installer shortcuts and both executables |
| uninstaller | `resources/uninstall.cs`, `resources/uninstall.xaml` | compiled to `NetSuppUninstall.exe` by `tools/build-uninstaller.ps1` and shipped by the MSI |
| about / version / developer | `crates/netsupp-core/src/version.rs` | `AboutInfo` |

## Typeface

The interface is Persian and right-to-left. It uses the Windows system stack
(`"Segoe UI", Tahoma, sans-serif`); no web font is shipped, so there is no
extra request and the text renders with the font every supported Windows
machine already has. Changing the stack means editing
`apps/netsupp-ui/web/styles.css` (and the generated token source if the token
file owns it); a font file would have to be embedded with `include_bytes!`.

## Application icon

`resources/netsupp.ico` is a real multi-size icon. Tauri's resource step puts
it in the window, and `apps/netsupp/build.rs` compiles it with the SDK's
`rc.exe` into the agent together with the file's `VERSIONINFO` (name,
description, company, copyright and version). The installer uses the same icon
for the Apps & features entry, the two Start Menu shortcuts and the console's
desktop shortcut; `tools/msi-e2e.ps1` reads the icon and the version back after
installing. A machine without the Windows SDK still builds: the agent then
keeps no icon and the build says so in a warning, instead of faking one.
