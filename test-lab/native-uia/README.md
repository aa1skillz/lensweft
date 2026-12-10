# Windows x64 native UIA recovery lab

Download **native-uia-windows11-x64** from the Native UIA recovery workflow, extract the entire ZIP, and run the following in the extracted directory on an unlocked Windows 11 x64 desktop. Leave the fixture in the foreground. The bundle includes the .NET runtime, the journal and a synthetic WinForms target.

```cmd
.\run-native.cmd
```

The default processes one employee. Use `run-native.cmd 100` and then `run-native.cmd 1000` for the longer runs. Each invocation creates a new temporary evidence directory and prints its location, build commit, OS build, session and result. The two input columns project the exact employee ID and amount strings in the R3 employees-1000.csv. The last item in every run is the fault case.

The lab commits each intent in SQLite WAL/FULL before sending its receipt and fields to a separate MTA UIA worker. The worker sets and reads the three ValuePatterns and invokes the Save button once. The fixture signals when the last handler enters, then waits to write. While it holds the store, fresh recovery must report every intent in Attention. The supervisor permits the append, waits for the target's post-flush signal, kills and joins the worker while the target is blocked before acknowledgement, and releases and closes the target. Two new journal processes exclusively open the existing store lock for read-only verification. The verifier compares the store ID, counts all rows by employee ID, compares the amount and receipt, and commits a one-based evidence row number. An ambiguous item retains its intent and cannot receive another dispatch grant.

Exit 0 and a final PASS line require both recovery reports to match the requested count with zero duplicates, unexpected rows and Attention items. Failure is exit 1. The journal's standalone `uia-recover` returns 2 for unresolved evidence. The supervisor gives each item 30 seconds and each run 20 minutes, and cleans up its worker and fixture on errors. The evidence directory survives for inspection. For a fresh read against a completed run:

```cmd
.\lensweft-journal.exe uia-recover "<evidence directory>" "<evidence directory>\store"
```

The hosted job runs the same three cases under a Windows Server runner, with PID-scoped UIA patterns and no foreground requirement. The default interactive command requires a Windows client build of at least 22000, a user session and the fixture in the foreground. Hosted output and interactive lab output carry different environment labels. An unavailable desktop, missing pattern, timeout or mismatched result fails the command. The bundle is published before the hosted UIA step so an interactive lab can investigate a hosted failure. This slice covers a supervised worker crash. Emergency hotkey, session transitions, restore quarantine and soak remain G2 lab work.
