# Studio Save As to an occupied destination

**NOT TESTED on interactive Windows 11.** Use Windows 11 x64 and the
[diagnostic Studio artifact](https://github.com/aa1skillz/lensweft/actions/runs/48693417163/artifacts/16476663902)
for [draft PR #28](https://github.com/aa1skillz/lensweft/pull/28). Check the
extracted `BUILD_COMMIT` is `556828b727ea49e3014dadee22c69694f22a9109` and
the executable SHA-256 is
`d5f7b6654824c2c96c55dc1b9f258e87d80703941ac1caa8a8d1b40521710367`.

1. Make two new scratch folders on a writable local NTFS volume. In each, copy
   `crates/lensweft-editor/tests/fixtures/studio-v1.lwflow` to
   `QA-source.lwflow` and `crates/lensweft-editor/tests/fixtures/future.lwflow`
   to `QA-occupied.lwflow`. Use only these disposable files.
2. Start a fresh Studio session for each folder. Open `QA-source.lwflow`, show
   **Steps**, add a **Log message** in **Then** with `QA-FIRST` and choose
   **Save**. Verify the source on disk contains `QA-FIRST`. Run these
   PowerShell commands from that scratch folder and record both baselines.

   ```powershell
   (Get-FileHash -LiteralPath .\QA-source.lwflow -Algorithm SHA256).Hash
   (Get-FileHash -LiteralPath .\QA-occupied.lwflow -Algorithm SHA256).Hash
   ```

3. Add a second **Then** log with `QA-SECOND`. Verify **Unsaved changes**,
   both logs and the current filename. Record the draft revision and verify
   **Undo** is available. Open **Save As**, choose the same scratch folder and
   enter `QA-occupied.lwflow` exactly.
   - **Cancel pass.** Cancel the picker. If submitting the name first produced
     a replacement prompt, decline it and cancel any picker that remains open.
     Record the actual dialog sequence and Studio status.
   - **Collision pass.** Submit the occupied name. If the picker offers a
     confirmation, accept it on the disposable target so Studio has a chance
     to receive the path. Studio's expected collision status is
     `That file already exists · Choose a new name with Save As`. If the picker
     blocks submission, cancel it and record what it displayed. This tests
     picker behavior. Mark Studio's collision refusal **NOT TESTED** unless its
     collision status is observed.
4. Immediately after each pass, before Undo or further writes, rerun the hash
   commands. Both hashes must match their baselines and the scratch folder must
   still contain exactly the two original files. Studio must still show
   `QA-source.lwflow`, the same revision, both logs and **Unsaved changes**.
   Click **Undo** once. Only `QA-SECOND` should disappear, with `QA-FIRST`
   still visible. The filename stays on the source and the draft stays dirty.
5. To verify the session still writes to the original path, add a **Then** log
   with `QA-WRITE` and choose **Save**. The source hash must now change and the
   saved source must contain `QA-FIRST` and `QA-WRITE` with `QA-SECOND` absent.
   The occupied hash must still match its baseline. **Unsaved changes** clears.

Report the Windows build, filesystem, artifact ID, `BUILD_COMMIT`, exact
synthetic filename, picker outcome, full Studio status, hash comparisons and
session checks. A changed occupied hash is **FAIL**. If the picker reaches
Studio but Studio returns a different error, record it verbatim and mark the
expected collision refusal **FAIL**, with the byte-preservation result recorded
separately. Redact local paths and machine details. Report the two passes under
[issue #2](https://github.com/aa1skillz/lensweft/issues/2).
