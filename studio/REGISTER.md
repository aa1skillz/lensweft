# Register Vermilion · desktop preview

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/lockup-horizontal_color-on-dark.svg">
  <img alt="Lensweft" width="218" src="assets/lockup-horizontal_color-on-light.svg">
</picture>

Owner-selected preview only. Dot drew Register and the custom Lensweft letters.
Claude Duet refined the outlines and spacing, fitted the small sizes and built
the Windows icon. The source identifies project artwork with contributor
assignment to be confirmed by the owner. Trademark clearance is pending.
No font binaries, mockups or generators are shipped.

## Source

Brand Identity V2 Final Candidate v1, 2026-12-13. SHA-256 values for the
owner-supplied archive and its internal manifest follow.

- ZIP (4,551,353 bytes) `ac4c6bd2ab35dd50491afc8876a8cb2c1607ec5a1c97cd92576314d98e763f80`
- `MANIFEST.sha256` (564 files) `3c7f6e55b0d1c274a8a6d297680645e42cf3eb92130b377557587b39e02f0070`

All files are unchanged from the archive's `final/` directory. The
`lockup/` pair uses outlined ink (#151719) or paper (#F6F7F5) lettering.
The optical `symbol/pixel-fitted/` pair below uses Register Vermilion
(#EA361B) on both surfaces. These SVGs are available through Studio's asset
source. Keep them separate from tinted command glyphs and R3 status colors.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/symbol_16px_color-on-dark.svg">
  <img alt="Register at 16 px" width="16" height="16" src="assets/symbol_16px_color-on-light.svg">
</picture>

`app-icon/Lensweft.ico` is stored as `assets/lensweft.ico`. The Windows
build embeds it as icon group 1 via `assets/studio.rc`. GPUI 0.3.0 loads
ID 1 with LoadImageW and registers the window class icon. The native caption
keeps its accessible product name. Windows controls small-icon scaling.
Studio has no in-client logo slot or About dialog at this revision.

## Luna · Windows 11 x64 · NOT TESTED

Record BUILD_COMMIT, executable hash, OS build, scale and screenshots per case.
Use a fresh extraction to distinguish cached shell icons.

| Surface | Cases | Expected |
| --- | --- | --- |
| Caption and Alt+Tab | Light/dark, 100/125/150/200%, move between monitors | Clear slots, no clipping or stale blue mark, correct product name |
| Taskbar | Light, dark, tinted, high contrast, pinned and running | Single transparent Register, legible against each background |
| Explorer and Start | Small through extra large, including 256 px | Same artwork, clean edges and no opaque plate |
| Studio client | Switch both themes and inspect focus and status | Existing blue accents, status colors and layout preserved |
