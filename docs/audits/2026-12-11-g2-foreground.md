# G2 foreground refusal on Windows 11

Independent one-item QA on BUILD_COMMIT
`cc3c13d35033f08717c18fb343ff1d0ac7fcbec1` failed with exit 1.
The worker recorded ordinal 1, `uia_resolve`, `root`, `foreground_mismatch`,
InvalidOperationException (0x80131509). The supervisor recorded `wait_entered`,
IOException (0x80131620). Independent reconciliation after quiescence found one
durable intent, zero rows, duplicates or unexpected records, and one absent item
in Attention. The independent 50 ms sampler observed 35 fixture samples and zero
other samples. It could miss a shorter transition.

The tested Adapter first enumerated a single visible window owned by the
fixture process, required equality with the bound HWND and checked that the
target had not exited. It then compared one GetForegroundWindow sample against
that HWND. The reported reason establishes that the foreground equality failed
after those checks. It leaves the returned value and the position among the
three resolution checks unknown. Zero rows confirms the Save effect was absent.
A window check can also occur after the worker has populated edit fields.

The WinForms fixture signals ready from Shown. The supervisor observes ready,
binds the worker, durably commits an intent and dispatches. The tested ready
signal has no foreground confirmation. The supervisor and worker could
therefore run before activation, during a transition, or after loss of foreground.
GetForegroundWindow can return null during a transition. A different HWND
could belong to the same fixture or another process. The existing failure
record cannot distinguish those cases. See [Win32 foreground semantics](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getforegroundwindow)
and [WinForms event order](https://learn.microsoft.com/en-us/dotnet/desktop/winforms/order-of-events-in-windows-forms).

The follow-up labels the exact failing sample and resolution checkpoint and
records the last guard match and one immediate read on the refusal path. A
return to the expected window on that read still refuses. The guard checks
window identity and foreground at the same points. A supervisor-only sample
after ready uses a separate Process object to avoid changing the binding cache.
Schema 3 aligns this sample, the latest dispatch and a failure sample before
cleanup with fixture Shown/activation events on one monotonic clock. Only
closed enums, booleans and run-relative microseconds are added. The fixed map
has 64 bytes per worker and admits at most eight workers per scenario. Fixture
events cap at 32 and expose truncation. No raw HWND, PID, title, desktop text,
or window owner identity is serialized. Activation events can be delivered
after the corresponding OS transition, and events after failure can reflect
cleanup. A brief restoration can be observed, but an unobserved transition
cannot be ruled out.

Scope is evidence collection. Fencing, startup and action deadlines, durable
intent, exact target identity, and Save semantics are preserved. No focus
stealing or mutation retry is used. Targeted regression tests cover all four
refusal sample classes, observation of a transient restoration with continued
refusal, null before any prior match, transport round-trip, bounded lifecycle
and the fixture Shown marker. The existing Windows CI runs those tests before
publishing the revision-pinned QA bundle. Existing gates stay enabled.

Both Windows projects cross-built with Linux aarch64/.NET SDK 8.0.428 via
`dotnet build -c Release -p:EnableWindowsTargeting=true -warnaserror`, zero
warnings/errors. `git diff --check` passed. All four checks passed on PR #27
head `a89bd5cbb5fe2029e77aab278ad4b81a03339086`. Independent review found
no blocker for the diagnostic scope. After artifact handoff and independent source review, the integration lead lifted the temporary hold and merged #27 as `d95046f49ebcdf14bf2669b6b3768de82be44829`. This accepts instrumentation only, not a behavioral fix or G2 closure.

[Hosted run 48696831064](https://github.com/aa1skillz/lensweft/actions/runs/48696831064)
executed on Windows Server 2025, build 10.0.26100.0. Its test merge
`8094083583fb5eda1dede22af3465f5c09ec156a` contains the reviewed PR head and
main `de3586ed7631f1ba3ccac39aebfc9aae3e5e0973`. The only changes from the
reviewed tree are the portable queue test and README introduced by #29. QA
bundle sources and workflow match the reviewed head.

- [Windows QA bundle](https://github.com/aa1skillz/lensweft/actions/runs/48696831064/artifacts/16479252228)
  ZIP SHA-256 `f125a42702dbf61edf76ac0d01a12f5bc81419937ea98759ed6e126731f9aada`.
- [Hosted evidence](https://github.com/aa1skillz/lensweft/actions/runs/48696831064/artifacts/16481180836)
  ZIP SHA-256 `fc1484183ec77e6c336aa2960b74defa3f67985c8bf6dd71f841c5a686dd535d`.

Downloaded both ZIPs from the artifact API and verified both digests.
The bundle and evidence BUILD_COMMIT and SHA256SUMS match. Verified all
933 listed bundle file hashes and checked for unlisted files. Confirmed both
targeted PASS markers, 500 passing stop cases, and passing hosted 1/varied/100/1,000
recovery. The sole intentional failure among 516 reports retains the worker
and supervisor failure, Shown marker, and one absent intent with zero saves.

A fresh independent one-item run on the same laptop is needed to identify the failure subtype and correlate activation. After one-item PASS
continue varied amounts and 100, then 1,000 only after 100 passes. G2 remains open.

Integration check: `git diff --exit-code 8094083583fb5eda1dede22af3465f5c09ec156a d95046f49ebcdf14bf2669b6b3768de82be44829` PASS (empty): the entire tested and integrated trees match. Reused verified hosted results; no redundant runtime rerun. Owner classification is queried after the HWND sample and is not an atomic ownership snapshot; it cannot alone establish causal focus theft.

Latest follow-up: schema-3 independent one-item FAIL and supplied timing evidence supersede the pending native retest above. See [bounded reproduction record](2026-12-11-g2-window-reproduction.md). The failure cause is still unproven; do not rerun the old artifact.
