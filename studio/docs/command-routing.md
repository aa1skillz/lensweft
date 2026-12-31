# Shared command routes

For #2 / #13, File, View, edit and Layout commands share the typed Studio dispatcher with keyboard actions and command search. The slot-specific picker keeps its captured target and revision checks. Undo focuses the surviving selection or the Studio root if the selected node disappeared. This follows R3 `ux-r3/contracts/commands.json` and the Unified command registry section of `ux-r3/INTERACTION_CONTRACT.md` in the approved starter kit.

| Surface | Typed action | Keyboard |
| --- | --- | --- |
| File, View, Layout | `OpenFileMenu`, `OpenView`, `OpenLayout`, `ChooseMenu` | Enter or Space, arrows, Home or End, Escape to dismiss |
| View → Appearance | Staged Settings | Apply or Cancel returns to View |
| View → Actions, Properties, Focus | `view.actions`, `view.inspector`, `view.focus` | View or Ctrl+K |
| Flowchart, Steps | `view.flowchart`, `view.steps` | Alt+3 for Steps |
| Layout → Down, Rows, One line | `view.vertical`, `view.horizontal`, `view.one_line` | Alt+1, Alt+2, Alt+4 |
| Layout → Threads of the chosen step, Threads of every step, No threads | `view.threads_of_step`, `view.all_threads`, `view.no_threads` | T in Flowchart goes through the three |
| Fit workflow | `view.fit` | F in Flowchart |
| Zoom out, Zoom in | Session actions `ZoomOut`, `ZoomIn` | Tab then Enter or Space |
| Open | `Open` | Ctrl+O |
| Save | `Save` | Ctrl+S |
| Save As | `SaveAs` | Ctrl+Shift+S |
| Move earlier / later | `edit.move_up` / `edit.move_down` | Alt+Up / Alt+Down |
| Delete action | `edit.delete` | Delete |
| Action context menu | `NodeMenu` | Shift+F10 or right-click, arrows, Home, End, Enter, Escape |
| Undo | `Undo` | Ctrl+Z |
| Action library: Log message | `InsertAfter` | A |
| Picker group and language controls | `NextGroup`, `SwitchLanguage` | Enter or Space on the focused button |
| Action search and message input | `ChooseResult`, `Submit` | Enter in the corresponding field |
| Properties → Edit message | `EditMessage`, `ApplyMessage`, `Dismiss` | Enter on Edit message, Enter to apply, Shift+Enter for a new line, Escape to cancel |

In Steps and either Flowchart orientation, earlier and later refer to execution order within one sequence. The move gaps for source index i are i−1 and i+2 before removal. If blocks can be siblings but cannot be moved or deleted. Move keeps the selected ID. Delete selects the next sibling, previous sibling, enclosing If or the Studio root, in that order. Tab changes focus independently. Shift+F10 targets the focused action. A direct edit shortcut cannot change another selected action when a gap or a different node has focus.

The action menu and Ctrl+K palette capture the target at open and recheck selection, workflow, branch and revision before dispatch. Escape or an outside click dismisses the menu without editing. A stale target stays invalid after Undo even when the previous order is restored.

Properties captures the workflow ID, revision and selected node ID when editing starts. Apply dispatches R3 `edit.set_binding` through `Command::SetBinding` with `Binding::LogMessage` for the literal Text input `system.log@1/inputs.message`. Invalid or stale values leave the draft open. An unchanged value and cancellation leave revision, selection and history untouched. Binding edits and insertions use the same editor Undo history. Save persists the value, and reopening starts a new session with empty history.

The file forms use the catalog titles and aliases for `file.checksum@1`, `file.read_text@1` and `csv.read@1`. Enter or Space on a focused choice routes to `ActivateChoice`. The picker commits one typed `InsertAction`. Properties commits one `Binding::Field` per Apply using the same selection and revision guard. The forms only reference declared variables by ID. Read CSV uses the same controls under Excel & CSV, with a writable DataTable destination. None of these actions has a runtime route.

The picker filters a Studio-only projection of nine R3 actions. The two Wait entries share an alias but have distinct field bindings. Wait and the four Browser navigation entries are view-only. An empty picker browses the group. A slash-only or unmatched query shows no results. Search selection and direct Log drop retain the original slot and validate the action ID, version and message input before `Command::InsertAction`. Changing the result language or group leaves the document untouched.

The existing handlers retain file-busy, pending-picker and read-only checks. The picker still produces a revision-checked insertion through the shared editor API; opening or cancelling it does not mutate the draft. Slot-specific insertion and drag retain their explicit stable target. Unsupported files have no graph projection. Layout shows the read-only reason and disables orientation. Camera controls require a rendered Flowchart.

## Verification

Base: `268d8bb4b8d6584df5e51d89ee40422776e4c623`. See the PR head for the exact change revision. Local environment: Linux aarch64, Rust 1.100.0, GPUI 0.3.0; Xvfb, X11 and Mesa software rendering for native input.

From `studio/`, with `CARGO_PROFILE_DEV_DEBUG=0` and a reused build cache selected by `CARGO_TARGET_DIR`:

```sh
cargo test --locked model::tests
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
```

Targeted model tests: PASS (6). Full Studio tests: PASS (7). Formatting, clippy and development build: PASS. Existing tests cover cross-view one-step undo, stale drop rejection, stable-ID collisions, read-only drafts, file round trips and failed writes.

Native regression procedure, using the synthetic Intake review sample:

1. Activate Log message with the pointer. Enter a message and submit. Confirm revision 1 and one added node. Click Undo: confirm the original nodes and revision 2.
2. Switch to Steps with Alt+3. Press A, enter another message and submit. Confirm revision 3. Press Ctrl+Z: confirm the original nodes and revision 4.
3. Press A and enter pending text. Press Ctrl+Z while the picker owns input, then Escape. Confirm the picker closes, original nodes remain and revision stays 4.
4. Compare the Open, Save and Save As buttons with Ctrl+O, Ctrl+S and Ctrl+Shift+S. Each pair must invoke the same operation and retain the draft if the native dialog fails or is cancelled.

Before the focus fix, clicking the last Undo button left the keyboard without a Studio dispatch path: Alt+3 and A did nothing. Linux/X11 after the fix: steps 1–3 PASS, confirmed from native window captures. For step 4, both routes for each operation reached the same error handler and preserved revision 4. Successful file-dialog selection is BLOCKED in this Xvfb environment: the desktop portal service `org.freedesktop.portal.Desktop` is absent. Storage behavior is covered separately by the model tests, not certified by this native smoke check.

Hosted Windows release tests/build/packaging: consult the PR's Studio check; no local Windows result is claimed. Interactive Windows 11, Narrator, IME, DPI and native file-dialog success: NOT TESTED. Full G3 conformance remains open.
