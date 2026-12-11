# G2 P1: independent Windows 11 UIA resolution failure

Owner: Astra, focused diagnostic lane for [issue #1](https://github.com/aa1skillz/lensweft/issues/1).
Base: `d8c286bbae5e17c0919358cf76bcdb5a7d996df6`; branch `fix/g2-uia-guard-diagnostics`.
No competing open PR or active implementation lane was found at task start.

## Independent finding (reported by the Windows QA lab)

Interactive Windows 11 Pro x64, build 26300.10075, local NTFS, synthetic WinForms fixture.
Tested BUILD_COMMITs:

- Baseline `5aeddd50fd9a639f4f19477495511f7914563dc9`.
- PR #23 `d95ad79db88fc06df0c9c22f2450e30ac1babf3d`.

One-item and varied-amount recovery eventually passed on both builds. Three
100-item attempts failed at ordinals 16, 6 and 3 during `uia_resolve`. Independent
reconciliation found 15, 5 and 2 saved records respectively, zero duplicates,
zero unexpected rows, and one absent item retained in Attention per failed run.
Worker: InvalidOperationException (0x80131509). Supervisor: IOException
(0x80131620). The report does not assign every attempt to a particular build;
no assignment is inferred here. Raw independent lab artifacts have not been
re-inspected in this engineering session. The supplied finding is retained as
reported, not claimed as a new engineering reproduction.

**100-item native acceptance: FAIL. 1,000-item native acceptance: BLOCKED.**
The exact failing guard is unknown. Foreground sampling does not establish root
cause. Hosted Windows Server passes do not override this finding. G2 remains open.

## Exact source inspection

Both tested commits were fetched explicitly. Their Adapter.cs blobs are
`1830ff268c6899d91ee8579708cc743d849f5fc6` and
`44710af51c76b1021ac1f30eb52606326c9a54ae`; the latter is identical to the file
on the task base. The only Adapter differences between tested builds are the
optional stop grant/stall fields, WorkerFence argument, Accept/Stall calls, and
checks before SetValue/Invoke. The UIA resolution guard predicates are unchanged.

The request protocol carries one JSON SaveRequest per line. ChildTimings retains
ordinal/phase but no guard cause. Worker stderr prints exception type/HRESULT;
Lab.Wait reports worker exit as IOException. The old scenario summary loses the
worker exception and has no supervisor HRESULT. Several unrelated guards throw
the same InvalidOperationException, so the old evidence cannot select a cause.

## Diagnostic change and invariants

Closed reason/control/phase/exception enums distinguish explicit guard refusal
from provider operations. Each worker gets a separate supervisor-created 32-byte
map, with a final publication marker and bounded validation; at most eight maps
per scenario. After children join, schema-2 JSON retains main-worker and refusal
probe diagnostics separately, including item ordinal, phase, reason, control
role, exception class and HRESULT. Supervisor failure remains separate, including
its HRESULT. Unpublished or incomplete records remain null; unproven quiescence
skips reads. Diagnostic publication failure does not replace the original error.

No exception message, stack, actual window title, PID/HWND, path, field value,
receipt or personal desktop metadata is collected. Unknown exception types map
to `other`. No desktop observation is added for diagnostics. Existing observations
are labeled without weakening their predicates. Scope exit codes, foreground,
identity, fencing, 30-second action/20-minute run budgets, durable intent,
independent verification and stop behavior remain intact. SetValue and Invoke
still run once. The existing bounded COM observation-only retry is unchanged.

## Verification and next proof

Linux aarch64, .NET SDK 8.0.428, commands from repository root:

```sh
dotnet build test-lab/native-uia/LensweftUiaLab.csproj -c Release -p:EnableWindowsTargeting=true -warnaserror
dotnet build test-lab/windows/LensweftQa.csproj -c Release -p:EnableWindowsTargeting=true -warnaserror
git diff --check
```

PASS: both Windows projects cross-build with zero warnings/errors; diff whitespace
check passes. This does not execute UIA or Windows named maps. Rust and Studio
sources are unchanged; no unrelated local suites were rerun.

The existing Native UIA recovery workflow now additionally runs:

```text
bundle/lab/LensweftUiaLab.exe --diagnostic-regressions <hosted-evidence-directory>
```

Eight real synthetic provider faults check root name, field ambiguity/missing,
disabled/password/read-only fields and Save absence/ambiguity. Each must retain
an absent intent with zero saves and the exact guard reason. A ninth fault checks
the full IOException supervisor → joined worker → JSON diagnostic route, including
partial reconciliation. Its `diagnostic-expected-supervisor-failure-1.json` must
have status `fail` by design; the regression command succeeds only if it verifies
that expected failure. Contract tests check map isolation/round-trip, invalid and
incomplete records, redaction, ordinal bounds, original type/HRESULT, foreground
refusal, pattern-provider error context and bounded read-only retries. Existing
scope/fence refusal probes now also assert reason/type. Existing hosted recovery
and stop checks remain enabled without acceptance changes.

At this commit: hosted runtime regressions and successful artifact publication
are PENDING CI. No success is claimed until the run and artifact are verified.
The workflow publishes `native-uia-windows11-x64` with the actual checkout's
BUILD_COMMIT and SHA256SUMS, plus `native-uia-hosted-evidence`. The test-merge
revision may differ from the PR head; pin the artifact's BUILD_COMMIT.

Next: verify successful CI and publish its exact run/artifact/revision on #1.
Independent Windows QA then uses the same laptop and fresh synthetic stores:
**1 → varied amounts → 100 → 1,000 only after 100 passes**. Retain schema-2 JSON
and transcripts. Diagnose a repeated failure from its exact guard/provider code;
do not infer root cause, retry mutations, weaken guards or close G2 from this
instrumentation change. Interactive stop/session/security/restore and soak
requirements also remain open.
