# Design — one system, Persian and right to left

2.0 has exactly one design system. The 1.19 tree had two: a Persian dashboard
in WebView2 and an English native window, with `README.md` promising Persian
right-to-left and `DESIGN.md` promising English left-to-right. A screenshot
could show either promise, so neither was true.

## The product decisions

- **Persian and right to left**, everywhere, in every window.
- **Windows conventions**, not custom ones: a normal title bar, normal menus,
  normal keyboard behaviour, normal DPI, normal high-contrast support.
- **One source of truth** for colours, type and spacing:
  `resources/design-tokens.json`, generated into the interface and asserted by a
  test, so two files cannot drift apart (milestone M1).
- Nothing below 12.5 px; no shadows; hairline borders; one accent colour used
  only for selection, the primary action and progress. Green means success and
  red means destructive or error, and nothing else.

## Persian text rules

1. Persian digits for numbers the reader looks at; Latin digits inside a
   left-to-right span for anything the reader types or copies (an address, a
   port, the class code).
2. No `letter-spacing` and no `word-break: break-all` on Persian text: a gap
   between letters breaks the cursive joins and turns «اینجوری» into «این ج
   وری». The tests in `crates/netsupp-core/src/fa.rs` hold the digit rule.
3. `U+200C` (ZWNJ) is written where the letters must not join.

## Type and layout

| Token | Value |
|---|---|
| Face | Vazirmatn, bundled with the program |
| Caption | 12.5 px |
| Body | 13 px |
| Card title | 15 px |
| Window title | 20 px |
| Touch target | at least 44 px |

## The interface milestone (M1) and the UI spike

The interface layer is chosen in M1 with a one-day spike. `Rune`
(`anomalyco/rune`) is a native Rust interface framework that supports Windows,
a system tray, overlays and DirectWrite text; it is `pre-release`, has no
release and must be pinned to a `dev` commit. If the spike shows the Persian
shaping or the build is not steady enough, the interface uses Tauri 2 (WebView2,
which is present on every supported Windows 10/11 machine) instead, because the
letters must shape correctly and that is the product's core requirement.

Until M1 lands, there is no interface to look at: `apps/netsupp` prints its
state and says so.
