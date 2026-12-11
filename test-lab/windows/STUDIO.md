# Lensweft Studio interactive Windows 11 lab

Status **NOT TESTED on interactive Windows 11**. The hosted Windows job builds the x64 executable, runs model and layout tests, inspects the PE and packages it. Use a standard signed-in Windows 11 x64 desktop session to test the actual native window.

Download the Studio ZIP for the requested PR head. Extract it to a new folder. Record the run URL, artifact name and ID, `BUILD_COMMIT`, and the local SHA-256 of `lensweft-studio.exe`. Compare the hash to `SHA256SUMS`. Record Windows build, graphics adapter, scaling, monitor resolution, theme and keyboard/IME. Use synthetic text and capture the app window only.

| Case | What to do | Expected result | Observed |
| --- | --- | --- | --- |
| Start | Double-click the executable. Open Properties if needed. | Native Studio window, sample `Intake review`, revision 0, no .NET or Rust tooling. Titlebar, taskbar icon and text render. | Pending |
| Pointer and cross-view undo | Click the **+** before Log acceptance in Then, enter `Branch check`, click **Add action**. Choose **Layout → Horizontal**, then **Steps**. Click Undo once. | Revision 1 and new action in Then before Log acceptance in every view. Revision 2 and the original body after undo. Orientation stays horizontal when returning to Flowchart. | Pending |
| Canvas Layout keyboard and accessibility | Tab to Layout and open with Enter or Space. Move with the arrow keys, cancel with Escape, then reopen and choose the other orientation. Repeat with Narrator and test Tab and click-away dismissal. | Visible focus, announced expanded and checked states, and focus back on Layout after Escape or selection. Tab closes the menu and advances focus. The draft revision and edit undo history stay the same when orientation changes. | Pending |
| Keyboard and cancellation | With Steps visible, tab to Else's first **Insert**, press Enter, type text and press Escape. Press Enter on the same target, submit a blank message, then enter text and submit. Try Shift+Tab within the picker and Ctrl+Z after submission. | Visible focus, context-specific picker, Escape returns focus to the same gap, blank text keeps revision, one insertion, one undo. No focus lands behind the open picker. | Pending |
| Drag and stale revision | Drag Log message to a Then or Else gap and complete one insertion. Start a new drag and hold the button over a gap. While holding, press Ctrl+Z to change the revision, then release. | Valid drag opens configuration without mutating until confirmed. The second drop is refused after undo bumps revision. No second insertion or picker. If Windows consumes Ctrl+Z before it reaches Studio, record the interactive stale case as blocked and keep the revision regression test as separate evidence. | Pending |
| Cancel drag | Drag onto a gap and press Esc before release. Repeat but release outside the window, then repeat with Alt+Tab before release. | Preview disappears or clears on release. No dialog and no revision change. | Pending |
| IME | In the message field type `Đã kiểm tra` using a Vietnamese IME and enter an emoji. Move the caret and edit text before pressing Enter. | Correct composition and caret/selection, one insertion after committed text, matching value in Properties. | Pending |
| DPI and adaptive layout | Repeat with 100%, 150%, and 200% scaling, including a move between differently scaled monitors. Resize, use Steps and open/close the side panels. | Clear text/icons and focus, reachable insert targets, scroll and popup placement. Note any clipping or focus loss. | Pending |
| Accessibility | With Narrator or Accessibility Insights, navigate the toolbar, an action, a nested slot, the picker and message field. Submit and undo. Check Contrast themes. | Names, roles, branch/slot descriptions, focus and resulting values can be determined without color. Record whatever the OS actually exposes and any missing semantics. | Pending |
| File commands and round-trip | Copy `crates/lensweft-editor/tests/fixtures/studio-v1.lwflow` into a scratch folder as `Cà phê.lwflow`. From a fresh sample, press Ctrl+S and cancel, then click **Open** and select the copy. Add a log in Then, choose **Layout → Vertical**, press Ctrl+Shift+S and choose a new `.lwflow` filename. Press Ctrl+O and reopen it. Use **Save** after another insertion. | Cancel leaves the sample in memory. Open shows the Unicode filename and horizontal orientation. The copy reopens with the new filename, vertical orientation, both branch logs, original labels and its exact revision. Save writes to the new filename. | Pending |
| Dirty draft and failed open | Add an insertion. Cancel the Open picker. Open another file then cancel the discard confirmation. Repeat with invalid JSON and confirm discard. Close the window and cancel the close confirmation. | The current filename, insertion, revision and Unsaved changes state survive every operation. Invalid JSON reports an Open error. Focus and shortcuts are available on return. | Pending |
| Read-only workflows | Open `advanced-v1.lwflow` and `future.lwflow` from the fixtures directory. Try editing and invoke Ctrl+S and Ctrl+Shift+S. Compare `Get-FileHash` before and after. | Each filename and reason is visible in read-only mode. Editing and file writes are unavailable. Both hashes match. | Pending |
| Save conflict | Open a writable scratch copy and add an insertion. Change the same file in another editor and save that edit. Press Ctrl+S. Then Save As to a fresh filename. | Save reports the external change. The external edit, current filename, unsaved insertion and undo history survive the refusal. Successful Save As updates the filename and clears the dirty indicator. | Pending |
| Save As to an occupied destination | Follow the [occupied-destination procedure](STUDIO-SAVE-AS.md) with synthetic copies on a local scratch volume. | After a picker cancellation or Studio refusal, both files and the dirty session remain intact, and one Undo removes only the latest edit. | NOT TESTED |

Attach sanitized screenshots or a short recording and the exact observed outcome for each case to the PR or issue. A Windows Server runner result supplies build evidence only.

## P1 Save As diagnostic retest (#2)

The failure reported on `73e68d88931802d93cde3b8fd292ca329e0b0ba7`
(run `48681840607`, artifact `16472686084`) has no stage-specific evidence yet.
Use the exact diagnostic PR artifact, verify `BUILD_COMMIT` and `SHA256SUMS`, and
repeat: open the synthetic Unicode fixture, insert a Then message, Save, insert
another message, Save As to a fresh filename in an existing local scratch directory.
Retain the earlier saved bytes and the new destination's presence/absence. On success,
verify the document retargets, the dirty marker clears, Undo removes only the last
insertion, and Save changes the new file while the source stays intact. On failure,
verify the source, draft, dirty marker and Undo survive. Also check an occupied
Save As destination remains unchanged.

Report the complete status (available as the status accessibility label if clipped):
`absolute_destination` means parent resolution; `stage` means temporary file
creation/write/flush; `persist_noclobber` means publishing the staged file.
`picker AVST=1000` describes only the picker-returned path: Absolute, Verbatim
(`\\?\`), forward Slash, Trailing dot/space, each as 0/1. No path text or workflow
contents are included. Supply the synthetic filename exactly, including trailing
spaces/dots, Windows build and filesystem type; redact any personal directory.
A missing destination is expected before publication and alone does not identify
which operation failed. Do not infer root cause from OS error 2 alone.

P2 Zoom/Fit and initial horizontal cropping remain under #13. P3 dark content with
a light Windows title bar remains an observation pending authoritative R3 comparison.
This retest does not certify G3 completion.
