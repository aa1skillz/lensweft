# Windows x64 native UIA recovery lab

Download **native-uia-windows11-x64** from the Native UIA recovery workflow, extract the entire ZIP, and run the following in the extracted directory on an unlocked Windows 11 x64 desktop. Leave the fixture in the foreground. The bundle includes the .NET runtime, the journal and a synthetic WinForms target.

```cmd
.\run-native.cmd
```

The default processes one employee. Use `run-native.cmd 100` and then `run-native.cmd 1000` for the longer runs. Each scenario creates a new temporary evidence directory. The interactive lab prints its location, the build commit and OS build. The two input columns project the exact employee ID and amount strings in the R3 employees-1000.csv. The last item in every run is the fault case. Run `run-native.cmd --varied-amounts` for a separate three-employee check using the first three amount strings from the Steward HR QA fixture. Both recovery passes compare the exact stored strings.

The lab commits each intent in SQLite WAL/FULL before sending its receipt and fields to a separate MTA UIA worker. The worker sets and reads the three ValuePatterns and invokes the Save button once. The fixture signals when the last handler enters, then waits to write. While it holds the store, fresh recovery must report every intent in Attention. The supervisor permits the append, waits for the target's post-flush signal, kills and joins the worker while the target is blocked before acknowledgement, and releases and closes the target. Two new journal processes exclusively open the existing store lock for read-only verification. The verifier compares the store ID, counts all rows by employee ID, compares the amount and receipt, and commits a one-based evidence row number. An ambiguous item retains its intent and cannot receive another dispatch grant.

Exit 0 and a final PASS line require both recovery reports to match the requested count with zero duplicates, unexpected rows and Attention items. Failure is exit 1. The journal's standalone `uia-recover` returns 2 for unresolved evidence. The supervisor gives each item 30 seconds and each run 20 minutes, and cleans up its worker and fixture on errors. The evidence directory survives for inspection. For a fresh read against a completed run:

```cmd
.\lensweft-journal.exe uia-recover "<evidence directory>" "<evidence directory>\store"
```

The hosted job runs the same three cases under a Windows Server runner, with PID-scoped UIA patterns and no foreground requirement. The default interactive command requires a Windows client build of at least 22000, a user session and the fixture in the foreground. Hosted output and interactive lab output carry different environment labels. An unavailable desktop, missing pattern, timeout or mismatched result fails the command. The bundle is published before the hosted UIA step so an interactive lab can investigate a hosted failure. This slice covers a supervised worker crash. Emergency hotkey, session transitions, restore quarantine and soak remain G2 lab work.

### Target identity and restore limits

Use an isolated local NTFS lab directory. The intent pins the volume and physical file IDs of the directory, manifest and append log, plus the manifest GUID. Preflight rejects an existing employee before granting Save. A copied post-save snapshot can contain the expected GUID, amount and receipt. Moving that copy onto the live path still yields `wrong_store`. A duplicate already observed in this journal keeps the item in Attention even if a later read shows one row.

**Quarantine suspected restores.** Restoring bytes in place onto the same file objects, or rolling back the entire volume and journal together, can erase a duplicate that the verifier never observed. This slice has no independent rollback history. Keep such data offline for manual reconciliation using independent evidence. Automatic verification and replay are unsafe after a suspected in-place restore.

The one-employee command also kills a worker while its Save handler is waiting to write, lets the target commit after the worker exits and verifies the late record. It exercises refusals for a foreign process, a mismatched HWND and two visible windows in the owned fixture process. The ambiguous-window case requires zero saved rows and an unresolved journal intent.

### Interpreting a hosted run

The hosted evidence artifact contains a transcript and a JSON summary for each attempted scenario. `BUILD_COMMIT` identifies the tested checkout, which can be GitHub's test merge commit for a PR. `SHA256SUMS` lists the bundle files relative to its root. Hosted summaries omit temporary paths, process IDs, receipts and business field values. The interactive lab writes the same summary in the scenario's local evidence directory.

The summary records sample counts and nearest-rank p50, p95 and p99 in milliseconds. The progress checkpoints include elapsed time and process counters at launch, every 100 acknowledgements and at the final acknowledgement. Journal process time includes the independently reported preflight, database preparation, commit, receipt and close phases. UIA Invoke can overlap fixture scan, write, flush and acknowledgement. The last item also includes the deliberate fault-gate waits. Child phase percentiles use acknowledged items with completed phase samples, and the summary marks the stages interrupted by worker termination.

On a failure, the report records the supervisor stage, current ordinal, acknowledged count and, for a budget expiry, `total` or `action`. After the owned children exit, a separate bounded read-only journal command records the last durable intent ordinal and prior certainty alongside the authoritative observation counts. The reported certainty remains as recorded before inspection. The failed scenario keeps its original exit status, even if the observation confirms a save. The lab skips inspection when it cannot establish quiescence. Raw SQLite and fixture files stay in the local evidence directory.
