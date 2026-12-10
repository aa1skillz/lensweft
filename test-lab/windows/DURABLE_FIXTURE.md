# Durable WinForms target for native acceptance

This test-only fixture uses synthetic employee records. Each Save appends a JSONL row with string fields `EmployeeId` and `Amount`. Employee IDs and amounts retain leading zeros and whitespace. Repeated saves for the same ID intentionally produce duplicates. Save validates the existing log, writes a newline-terminated row, and calls `Flush(true)` before reporting success. A malformed or incomplete row makes the query fail for every ID and prevents further saves to that store.

## GitHub-hosted Windows smoke

Run from the repository root in a `pwsh` step on a GitHub-hosted Windows runner with the .NET 8 SDK and Windows Desktop Runtime available.

```powershell
dotnet build test-lab/windows/LensweftQa.csproj -c Release
pwsh -NoProfile -File test-lab/windows/smoke-headless.ps1
```

The script creates and cleans up an isolated temporary store. It runs the fixture as a fresh process for each operation and checks exit code 57 after flushing, exact ID and amount after reopening, duplicate counts, and rejection of malformed records without changing the log. A passing smoke ends with `PASS WinForms fixture headless smoke`. It exercises the same save and query implementation as the form. Interactive Windows 11 QA still covers app launch, real UIA selectors and actions, image matching, modal and focus behavior, DPI, and password exclusion. The process-exit check provides no evidence about power loss or the Lensweft worker lifecycle.

## Interactive Windows 11 lab

```powershell
$store = Join-Path ([IO.Path]::GetTempPath()) "LensweftQa-$([Guid]::NewGuid())"
& ./test-lab/windows/bin/Release/net8.0-windows/LensweftQa.exe --store $store
```

Use a new, empty store per test and reuse that directory when reopening to inspect crash outcomes. The fixture holds an exclusive lock per store. To query a running fixture, enter the ID and click **Query saved record**. For one match, the status includes the exact amount as a JSON string. For zero or multiple matches it reports the count. Verify the expected ID, a count of one, and the exact amount before treating a save as confirmed.

**Crash after durable save** exits the target with code 57 after flushing the row and before updating Save status. For a worker-only crash, have the native harness terminate the Lensweft worker after observing the saved row and leave the target open.

With the GUI closed, the same store can be queried from PowerShell. The command returns JSON with `Count` and `Amounts` in append order. It may create the directory and lock file on first use. It leaves the record file untouched.

```powershell
dotnet ./test-lab/windows/bin/Release/net8.0-windows/LensweftQa.dll --store $store --query-record 00123
```

The target also accepts `--save-record <id> <amount> [--crash-after-save]` after `--store <absolute directory>` for synthetic headless writes. A failed read or write exits with code 1. Inspect durable state after a failed or interrupted write. The fixture makes no automatic repair or retry.
