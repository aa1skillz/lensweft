# Lensweft brand in Studio

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/lockup-horizontal_color-on-dark.svg">
  <img alt="Lensweft" width="202" src="assets/lockup-horizontal_color-on-light.svg">
</picture>

The logo is a small bird, drawn for Lensweft. The lettering comes from the font Outfit (SIL OFL 1.1), converted to outlines. No font file is bundled. Trademark search: **NOT DONE**.

| Part | On light | On dark |
| --- | --- | --- |
| Body and lettering | `#151719` | `#f6f7f5` (in the bar the ink of the theme, `#eef0ec`) |
| Wing | `#087f5b` | `#4fc99b` |

The wing colour is the token `wing` in `src/style.rs`. Use it for the logo only.

| File in `assets/` | Where it shows |
| --- | --- |
| `mark-body.svg`, `mark-wing.svg` | Left end of the bar, 20 DIP. Two masks of one size lie on each other, because GPUI tints a mask with one colour. |
| `lockup-horizontal_color-on-*.svg` | **Ctrl+K → About Lensweft**, 40 DIP high and 202 wide. Loaded only while About is open. |
| `lensweft.ico` | The program. 15 PNG frames from 16 to 256 px, embedded as icon group 1 through `studio.rc`. GPUI 0.3.0 loads ID 1 for the window class. |

Studio has no high contrast theme yet. When it gets one, `wing` takes the text colour there.

## Windows 11 x64: NOT TESTED

Record BUILD_COMMIT, executable hash, OS build, scale and screenshots per case. Use a fresh extraction to tell cached shell icons apart.

| Surface | Cases | Expected |
| --- | --- | --- |
| Caption and Alt+Tab | Light and dark, 100/125/150/200%, move between monitors | The bird on its dark plate, wing and body apart, nothing clipped, correct product name |
| Taskbar | Light, dark, tinted, high contrast, pinned and running | The same icon, legible on each ground |
| Explorer and Start | Small to extra large, including 256 px | The same drawing with clean edges and round corners |
| Studio window | Both themes and high contrast | Bird at the left end of the bar with ink body and green wing; status colours and layout unchanged |
