# Lensweft Studio development build

Download **lensweft-studio-dev-windows-x64** from the Windows Studio development build workflow, extract the ZIP, and launch `lensweft-studio.exe` in a signed-in Windows 11 x64 desktop session. The build is unsigned and portable. It uses the Windows graphics stack and embeds its artwork. Verify the executable against `SHA256SUMS` with `Get-FileHash .\lensweft-studio.exe -Algorithm SHA256`. `BUILD_COMMIT` identifies the exact source and `PE-IMPORTS.txt` lists its imported DLLs.

## Edit the sample

- Click **+** at a gap in Main, Then, or Else. In **Steps**, use the corresponding **Insert** row. Enter a message and choose **Add action**.
- Select a node and press **A** or activate **Log message** in the Action library to insert after the selection. You can also drag **Log message** from the library to a **+** or **Insert** target and configure it there.
- **Tab / Shift+Tab** moves focus, **Enter / Space** activates focused controls, and **Enter** in the message field confirms the insertion. **Esc** cancels the picker or drag.
- **Ctrl+Z** reverses one insertion. **Alt+1**, **Alt+2** and **Alt+3** switch to vertical Flowchart, horizontal Flowchart and Steps. All three read the same draft. Revision advances only on a successful edit or undo.
- **Actions** and **Properties** toggle the panels. On narrow windows the toolbar opens either side panel on demand. In horizontal Flowchart, use the trackpad or Shift+wheel to scroll sideways.

This build edits one in-memory synthetic workflow and supports inserting `system.log` v1 with a literal message. It includes the sample's If/Else structure, selection, Outline, read-only Properties and Light/Dark switching. The draft resets on exit. Workflow persistence, runtime execution, general action search, node reordering, redo, zoom and free layout are future work.

## Build and inspect

From the repository root:

```text
cd studio
cargo fmt --all -- --check
cargo test --release --locked
cargo build --release --locked
```

The nested workspace uses Rust 1.100.0, the toolchain pinned by GPUI 0.3.0 upstream. On Windows the build needs MSVC and Windows SDK `fxc.exe`; the dedicated hosted workflow discovers it and links the MSVC runtime statically. The core workspace keeps its own lockfile and toolchain. Linux/X11 is available for local engineering checks.

The Windows lab procedure is in `test-lab/windows/STUDIO.md` in the source repository. Hosted compilation, tests and PE inspection are recorded independently of interactive Windows 11 QA.

## Provenance

GPUI and its platform crate are pinned to crates.io 0.3.0, corresponding to upstream commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`. `Cargo.lock` records the distribution checksums and pins the Windows and Direct3D 11 backend crates. GPUI is Apache-2.0. The native message input adapts GPUI's Apache-2.0 `examples/input.rs` from that release. The portable package includes its license and Windows dependency notices.

The logo, icon, UI glyphs and `system.log` definition are from the R3 kit identified in the engineering checkpoint. The shipped glyphs use the original Lensweft Line vectors and the UI uses R3 visual tokens with theme-specific focus borders. No OS font files are redistributed.
