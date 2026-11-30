# Design tokens

Both native windows — the installer wizard and the console — draw from one
palette, defined once per program:

| Where | File |
|---|---|
| Setup wizard | `apps/netsupp-setup/src/theme.rs` |
| Console | `apps/netsupp-console/src/native.rs` (`const BG … const WARN`) |

The values are identical, so the two programs read as one product.

## Tokens

| Token | Value | Use |
|---|---|---|
| `BG` | `#FFFFFF` | Window, cards, header, footer — there is no tinted surface |
| `BAND` | `#FFFFFF` | Header/footer band; only its hairline shows |
| `INK` | `#171717` | Primary text, primary button fill, selection, progress fill |
| `INK_HOVER` | `#000000` | Hover of the primary button |
| `MUTED` | `#64748B` | Secondary text — 4.8:1 on white |
| `FAINT` | `#64748B` | Captions; never lighter than `MUTED` |
| `LINE`, `BORDER` | `#E5E5E5` | Hairlines and control outlines |
| `HOVER_LINE` | `#9CA3AF` | Outline of a hovered, unselected control |
| `HOVER_FILL` | `#F5F5F5` | Hover fill of a secondary button |
| `TRACK` | `#F1F5F9` | Progress track, disabled fill |
| `DISABLED_INK` | `#8A94A6` | Disabled label |
| `GREEN` | `#15803D` | Success (install finished, connected) |
| `RED` | `#DC2626` | Destructive action, error |
| `DANGER_LINE` | `#FCA5A5` | Destructive card outline |
| `RADIO_OFF` | `#CBD5E1` | Ring of an unselected choice |

## Rules

1. **One accent.** Selection, primary action and progress all use `INK`. A colour
   is only allowed for meaning: green = success, red = destructive/error, amber =
   warning. No decorative tints, no second blue.
2. **No colour literal outside the palette.** The setup app enforces this with a
   unit test (`theme::tests::drawing_code_uses_only_tokens`), which scans `ui.rs`
   for `0xFFRRGGBB` literals and fails. Add a token, never a hex value.
3. **Nothing below 12px.** Both windows clamp their smallest text size to 12px:
   Persian at 10px turns into noise at Windows DPI, which is what "the text is
   scrambled" looked like. Titles sit at 20–24px.
4. **White, hairline, ink.** Cards are white rectangles with a 1px `LINE` border;
   a selected card takes a 1.5px `INK` border and a filled `INK` check. No card
   fills, no shadows.
5. **RTL.** The installer draws through GDI+ with `StringFormatFlagsDirectionRightToLeft`
   (native Persian shaping). The console draws through GPUI, which has no bidi, so
   every string passes `netsupp_localization::rtl::visual` exactly once — in
   `fa()`, and nowhere else.
6. **Numbers** are converted to Persian digits by `fa_digits` in the installer.
   The bidi algorithm keeps digit runs left-to-right; verify any change with
   `netsupp-setup.exe --render-preview out.png --scene student --scale 2` and look
   at the enlarged frame.

## Reviewing a change

```powershell
# the wizard, all scenes, at 2× so text can be judged
foreach ($s in 'student','teacher','progress','success','uninstall') {
  .\target\debug\netsupp-setup.exe --render-preview ".tmp\$s.png" --scene $s --scale 2
}

# the console window
.\target\debug\netsupp-console.exe --config .tmp\shot --smoke-ms 60000 run
powershell -File tools\shot.ps1 -ProcessName netsupp-console -Out .tmp\console.png
```

Design direction follows the `ui-ux-pro-max` dataset (Minimalism & Swiss Style:
white ground, ink type, hairline rules, one accent), installed in this repository
at `.agents/skills/ui-ux-pro-max`.