# Design — one system, Persian and right to left

2.0 has exactly one design system. The 1.19 tree had two: a Persian dashboard
in WebView2 and an English native window, with `README.md` promising Persian
right-to-left and `DESIGN.md` promising English left-to-right. A screenshot
could show either promise, so neither was true.

## The product decisions

- **Persian and right to left**, everywhere, in every window.
- **Windows conventions**, not custom ones: a normal title bar, normal
  keyboard behaviour, normal DPI, normal high-contrast support.
- **One source of truth**: `resources/design-tokens.json`. The interface
  links the CSS generated from it (`apps/netsupp-ui/web/tokens.css`), and a
  test fails when the checked-in CSS differs from the generated one, so a hand
  edit cannot make two designs.
- Nothing below 12.5 px; no shadows; hairline borders; one accent colour
  used only for selection, the primary action and progress. Green means
  success and red means destructive or error, and nothing else.
- Text contrast is at least 4.5:1 on every surface, in both themes, and the
  test fails if a colour drops below that (`netsupp-design-tokens`).

## Persian text rules

1. Persian digits for numbers the reader looks at; Latin digits inside a
   left-to-right span for anything the reader types or copies (an address, a
   port, the room label).
2. No `letter-spacing` and no `word-break: break-all` on Persian text: a gap
   between letters breaks the cursive joins and turns «اینجوری» into «این ج
   وری». The digit rule is held by the tests in
   `crates/netsupp-core/src/fa.rs`.
3. `U+200C` (ZWNJ) is written where the letters must not join.

## Type and layout

| Token | Value |
|---|---|
| Face | Vazirmatn, bundled with the program (`apps/netsupp-ui/web/fonts`) |
| Caption | 12.5 px |
| Body | 13 px |
| Title | 15 px |
| Window title | 20 px |
| Display | 24 px |
| Touch target | at least 44 px |

## The interface stack: Tauri 2, after measuring Rune

Rune (`anomalyco/rune`) was the first candidate: a native Rust interface
framework with windows, a system tray, overlays and DirectWrite text, MIT.
Two measurements decided against it for 2.0:

1. **It could not be fetched here.** `git clone --depth 1 --branch dev`
   did not finish in 295 seconds (33 MB with no `HEAD`), so a one-day spike
   could not even start its build.
2. **It is pre-release.** It has no releases; a consumer must pin a `dev`
   commit and add workspace patches for winit, wgpu, naga and accesskit. A
   classroom program that must install on every lab machine cannot pin an
   unreleased framework and its patched windowing stack.

Tauri 2 was built and measured instead:

- `cargo build -p netsupp-ui` passes, and the window drew its first frame in
  **136–173 ms** (debug) with **0 console errors**.
- It needs no bundled browser engine: WebView2 is part of Windows 10/11.
- The same window is what M5 packages as the MSI.

If the school later wants a pure-Rust interface, Rune remains a candidate for
a spike of its own; nothing in the product depends on the choice today,
because the interface lives in `apps/netsupp-ui/web` and is plain HTML, CSS
and JS that any shell can draw.

## Guarding the tokens

```bash
# regenerate the CSS after a token change
cargo run -p netsupp-design-tokens --bin netsupp-tokens -- apps/netsupp-ui/web/tokens.css

# the tests fail on a drifted CSS or a contrast under 4.5:1
cargo test -p netsupp-design-tokens
```
