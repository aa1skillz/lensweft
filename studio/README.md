# Lensweft Studio development build

Download **lensweft-studio-dev-windows-x64** from the Windows Studio development build workflow, extract the ZIP, and launch `lensweft-studio.exe` in a signed-in Windows 11 x64 desktop session. The build is unsigned and portable. It uses the Windows graphics stack and embeds its artwork. Verify the executable against `SHA256SUMS` with `Get-FileHash .\lensweft-studio.exe -Algorithm SHA256`. `BUILD_COMMIT` identifies the exact source and `PE-IMPORTS.txt` lists its imported DLLs.

## Open and save workflows

Open **File** for document commands. Choose **View → Appearance…** to stage theme, density or language changes, then choose **Apply** or **Cancel**. Use Enter or Space to open menus, arrow keys to move and Escape to cancel. The native titlebar carries the product name. The status bar shows the build label. A dot on the document tab and the accessible “unsaved changes” label indicate pending edits.

- **Open** (**Ctrl+O**) chooses a local `.lwflow` file. Supported drafts open in the saved Flowchart orientation. For an unsupported draft, Studio shows the filename and the reason it opened read-only.
- **Save** (**Ctrl+S**) saves to the current file. For the sample, it first opens the **Save As** dialog. **Save As** (**Ctrl+Shift+S**) creates a new file and makes it the current file. Keep the `.lwflow` suffix when naming the file.
- Studio asks before replacing or closing a draft with unsaved changes. Cancelling the dialog keeps the current draft. If the file changed on disk, use **Save As** with a new filename to keep your edits. When a **Save As** destination exists, Studio keeps both that file and your draft.

## Edit a draft

- Click **+** at a gap in Main, Then, or Else. In **Steps**, use the corresponding **Insert** row. Search for **Log message** by name, alias or ID, select the result, enter a message and choose **Add action**.
- Use **All groups →** to cycle through System, Desktop and Browser. **EN → VI** switches action and group labels without clearing the query. Search **Wait for element** to compare the desktop and web actions. Search `browser/navigation` or `Tự động hóa trình duyệt / Navigation` for Navigate, Back, Forward and Reload. Wait and navigation results are view-only. Only **Log message** can be inserted.
- Select a node and choose **Insert**, press **A** or activate **Log message** in the Action library to open the picker after the selection. Drag **Log message** from the library to a **+** or **Insert** target to open its message form directly.
- **Tab / Shift+Tab** moves focus and **Enter / Space** activates focused controls. From the search field, **Enter** selects a matching insertable action. From the message field, **Enter** confirms the insertion. **Esc** cancels the picker or drag.
- Select a Log step and choose **Edit message** in **Properties**. **Shift+Enter** inserts a line break. **Enter** or **Apply** commits the draft. **Esc** or **Cancel** discards it. Apply or cancel before saving, changing steps or switching views. A message must contain a non-whitespace character. Surrounding whitespace and line breaks are preserved.
- **− / +** change Flowchart zoom by ten percentage points (40–200%). **Fit** (**F**) follows the visible canvas as you resize. It stops at 100% for small workflows. Large workflows may still need scrolling at 40%. The camera stays in this session and never affects Undo or the saved file.
- **Layout** at the bottom right of the Flowchart canvas switches between Vertical and Horizontal. Use **Tab** to reach it, **Enter / Space** to open it, **↑ / ↓** to move, and **Enter / Space** to choose. **Esc** closes the menu and returns focus to Layout.
- **Ctrl+Z** reverses one insertion or property edit. **Alt+1**, **Alt+2** and **Alt+3** switch to vertical Flowchart, horizontal Flowchart and Steps. All three share one draft. The saved workflow includes the Flowchart orientation. Insertions, changed bindings and undo advance the revision.
- **View** offers **Actions**, **Properties** and **Focus** even when toolbar labels or Focus move off the row. On narrow windows the toolbar opens either side panel on demand. In horizontal Flowchart, use the trackpad or Shift+wheel to scroll sideways.

Studio starts with the synthetic Intake review sample. The editor supports inserting `system.log` v1 with a literal message in Main, Then and Else. It includes selection, Outline, Properties with literal Text editing and Light/Dark switching.

## Workspace preferences

Drag the inside edge of **Actions** or **Properties** and release inside Studio to keep the width. **Esc** cancels. With the separator focused, **← / →** moves it by 8 DIP or **Shift+← / →** by 32 DIP. **Enter** or double-click restores the default width.

Studio remembers dock widths, explicit dock opens and closes, and theme and density changes confirmed with **Apply**. Language stays in this session. Narrow layouts, drawers and Focus leave those dock preferences intact.

Studio stores these choices separately from workflows in `%LOCALAPPDATA%\Lensweft\ui-prefs.json` on Windows. Linux review builds use `$XDG_DATA_HOME/Lensweft` or `~/.local/share/Lensweft`. The version 1 JSON array holds the version, left and right pairs of open flag and preferred width, then either null or a pair of dark theme and comfortable density flags. The read limit is 1 KiB.

Studio uses a sibling lock and compares the last loaded bytes before same-directory publication. This assumes a stable local directory and cooperating Studio writers. A busy lock, conflicting edit or failed save stops further saves for this session. Check the status bar and reopen Studio to reload. An invalid, unsupported or read-only file is left in place. A flush failure can leave the new file visible with durability unconfirmed.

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

The logo, icon, UI glyphs and `system.log` definition are from the R3 kit identified in the engineering checkpoint. The shipped glyphs use the original Lensweft Line vectors and the UI uses R3 visual tokens with theme-specific focus rings. No OS font files are redistributed.
