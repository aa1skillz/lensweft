# Lensweft 3.1 A2 Optical · desktop preview

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/lockup-horizontal_color-on-dark.svg">
  <img alt="Lensweft" width="218" src="assets/lockup-horizontal_color-on-light.svg">
</picture>

Private preview only. The three desktop assets are byte-for-byte copies
from the owner-supplied `Lensweft-31-Desktop.zip`. These brand assets contain no font files.
The archive contains no license grant. Trademark clearance remains pending.

- ZIP SHA-256 `d0dd5d3e938acd57fb1de36b253c15c68f6affd77f93f81c1746f13934ca3cce`
- `SHA256SUMS.txt` SHA-256 `fe67737683767c05d533a41066254633f6d2c5bf1fd93b4d65ff2828b094c9a3`

The two horizontal SVGs use three vermilion strokes (#EA361B) and outlined
lettering in ink (#151719) on light or paper (#F6F7F5) on dark. Keep the
lockups separate from tinted command glyphs and R3 status colors.

The Windows build embeds the 15-frame `assets/lensweft.ico` as icon group 1
via `assets/studio.rc`. GPUI 0.3.0 loads
ID 1 with LoadImageW and registers the window class icon. The native caption
keeps its accessible product name. Windows controls small-icon scaling.
The on-demand **Ctrl+K → About Lensweft** dialog uses the matching embedded
horizontal lockup at 218 × 40 DIP, preserving its aspect ratio and colors.
It shows the Studio package version, not a release or acceptance claim.
No lockup is loaded at startup or repeated on the workbench.

## Luna · Windows 11 x64 · NOT TESTED

Record BUILD_COMMIT, executable hash, OS build, scale and screenshots per case.
Use a fresh extraction to distinguish cached shell icons.

| Surface | Cases | Expected |
| --- | --- | --- |
| Caption and Alt+Tab | Light/dark, 100/125/150/200%, move between monitors | Three distinct strokes, no clipping or cached artwork, correct product name |
| Taskbar | Light, dark, tinted, high contrast, pinned and running | Transparent A2 Optical icon, legible against each background |
| Explorer and Start | Small through extra large, including 256 px | Same artwork, clean edges and no opaque plate |
| Studio client | Switch both themes and inspect focus and status | Existing blue accents, status colors and layout preserved |

## Interface typeface

Studio embeds Be Vietnam Pro Regular, Medium and SemiBold separately from the
desktop artwork. The [SIL Open Font License 1.1](assets/fonts/OFL.txt) covers
the unmodified fonts. Segoe UI is the Windows fallback. No network is needed.
