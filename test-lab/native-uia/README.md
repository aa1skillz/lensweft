# Windows x64 native UIA recovery lab

Download **native-uia-windows11-x64** from the Native UIA recovery workflow, extract the entire ZIP, and run the following in the extracted directory on an unlocked Windows 11 x64 desktop. Leave the fixture in the foreground. The bundle includes the .NET runtime, the journal and a synthetic WinForms target.

```cmd
.\run-native.cmd
```

The default processes one employee. For the independent Windows 11 revalidation, use fresh stores in order: `run-native.cmd`, `run-native.cmd --varied-amounts`, `run-native.cmd 100`, then `run-native.cmd 1000` **only after 100 passes**. Every invocation creates fresh synthetic stores. A failed prerequisite blocks the larger case. Each scenario creates a new temporary evidence directory. The interactive lab prints its location, the build commit and OS build. The two input columns project the exact employee ID and amount strings in the R3 employees-1000.csv. The last item in every run is the fault case. Run `run-native.cmd --varied-amounts` for a separate three-employee check using the first three amount strings from the Steward HR QA fixture. Both recovery passes compare the exact stored strings.

The lab commits each intent in SQLite WAL/FULL before sending its receipt and fields to a separate MTA UIA worker. The worker sets and reads the three ValuePatterns and invokes the Save button once. The fixture signals when the last handler enters, then waits to write. While it holds the store, fresh recovery must report every intent in Attention. The supervisor permits the append, waits for the target's post-flush signal, kills and joins the worker while the target is blocked before acknowledgement, and releases and closes the target. Two new journal processes exclusively open the existing store lock for read-only verification. The verifier compares the store ID, counts all rows by employee ID, compares the amount and receipt, and commits a one-based evidence row number. An ambiguous item retains its intent and cannot receive another dispatch grant.

Exit 0 and a final PASS line require both recovery reports to match the requested count with zero duplicates, unexpected rows and Attention items. Failure is exit 1. The journal's standalone `uia-recover` returns 2 for unresolved evidence. The supervisor gives each item 30 seconds and each run 20 minutes (35 minutes with `--hosted`, see Run budget below), and cleans up its worker and fixture on errors. The evidence directory survives for inspection. For a fresh read against a completed run:

```cmd
.\lensweft-journal.exe uia-recover "<evidence directory>" "<evidence directory>\store"
```

The hosted job runs the same three cases under a Windows Server runner, with PID-scoped UIA patterns and no foreground requirement. The default interactive command requires a Windows client build of at least 22000, a user session and the fixture in the foreground. Hosted output and interactive lab output carry different environment labels. An unavailable desktop, missing pattern, timeout or mismatched result fails the command. The bundle is published after targeted diagnostic regressions pass and before hosted stop and recovery, so an interactive lab can investigate a failure in those later steps. The ordinary recovery cases cover supervised worker crash. The opt-in stop suite below adds a bounded independent-stop proof; interactive emergency hotkey acceptance, session transitions, restore quarantine and soak remain G2 work.

### Target identity and restore limits

Use an isolated local NTFS lab directory. The intent pins the volume and physical file IDs of the directory, manifest and append log, plus the manifest GUID. Preflight rejects an existing employee before granting Save. A copied post-save snapshot can contain the expected GUID, amount and receipt. Moving that copy onto the live path still yields `wrong_store`. A duplicate already observed in this journal keeps the item in Attention even if a later read shows one row.

**Quarantine suspected restores.** Restoring bytes in place onto the same file objects, or rolling back the entire volume and journal together, can erase a duplicate that the verifier never observed. This slice has no independent rollback history. Keep such data offline for manual reconciliation using independent evidence. Automatic verification and replay are unsafe after a suspected in-place restore.

The one-employee command also kills a worker while its Save handler is waiting to write, lets the target commit after the worker exits and verifies the late record. It exercises refusals for a foreign process, a mismatched HWND and two visible windows in the owned fixture process. The ambiguous-window case requires zero saved rows and an unresolved journal intent.

### Interpreting a hosted run

The hosted evidence artifact contains a transcript and a JSON summary for each attempted scenario. `BUILD_COMMIT` identifies the tested checkout, which can be GitHub's test merge commit for a PR. `SHA256SUMS` lists the bundle files relative to its root. Hosted summaries omit temporary paths, process IDs, receipts and business field values. The interactive lab writes the same summary in the scenario's local evidence directory.

The summary records sample counts and nearest-rank p50, p95 and p99 in milliseconds. The progress checkpoints include elapsed time and process counters at launch, every 100 acknowledgements and at the final acknowledgement. Journal process time includes the independently reported preflight, database preparation, commit, receipt and close phases. UIA Invoke can overlap fixture scan, write, flush and acknowledgement. The last item also includes the deliberate fault-gate waits. Child phase percentiles use acknowledged items with completed phase samples, and the summary marks the stages interrupted by worker termination.

Run budget. The whole-run budget bounds CI duration only. No recovery, fencing or durability property depends on it, and the 30-second per-item action budget is unchanged everywhere. Interactive Windows 11 keeps 20 minutes. Hosted runs (`--hosted`) get 35 minutes because hosted Windows Server runners differ about 4× in per-item cost, which tracks Windows process start. Measured from 81 hosted recovery jobs (Dec 13–23 2026): count=1000 took 378–1098 s when it passed, and count=1000 took 9.4–10.9× the count=100 time of the same job. The one failure, job 156745347361 (run 50791830802), ran count=100 in 158 s (passing range 37–108 s) and stopped with `deadline=total` at item 756 of 1000, quiescent, with no duplicate or Attention item. That rate needs about 26 minutes for 1000 items. 35 minutes is 1.3× that slowest observed runner and 1.9× the slowest passing run. A run that is uniformly about 2.1 s per item or slower still fails with `deadline=total`.

On a failure, the report records the supervisor stage, current ordinal, acknowledged count and, for a budget expiry, `total` or `action`. After the owned children exit, a separate bounded read-only journal command records the last durable intent ordinal and prior certainty alongside the authoritative observation counts. The reported certainty remains as recorded before inspection. The failed scenario keeps its original exit status, even if the observation confirms a save. The lab skips inspection when it cannot establish quiescence. Raw SQLite and fixture files stay in the local evidence directory.

### Bounded UIA diagnostics (summary schema 3; now schema 4, see below)

`failure` retains the supervisor exception type and HRESULT. `worker_diagnostics`
separately records each worker or refusal probe's terminal failure, including
one-based item ordinal (0 before a request), phase, reason, control role, exception
type and HRESULT. For example, `foreground_mismatch` means the foreground guard
itself refused; `root_properties` means a provider call failed while reading root
properties. An exception during pattern retrieval is `value_pattern_resolution`
or `invoke_pattern_resolution`, not proof of a missing pattern. Use the original
exception type/HRESULT to distinguish provider failures. Unknown exception types
map to `other`; exception messages and stacks are never serialized.

Guard reasons distinguish process start/session/image, visible-window absence or
ambiguity, HWND mismatch, target exit, foreground mismatch, root process/type/name/
enabled checks, ambiguous or incomplete fields, control process/type/enabled/
offscreen/password checks, read-only values, changed values and Save absence or
ambiguity. The control is a fixed role enum, never a provider-supplied string.
No diagnostic contains desktop titles, names, paths, PID/HWND, field values,
receipts, screenshots or other desktop metadata. Existing public summaries remain
synthetic; keep raw stores local.

Each worker has a separate 64-byte diagnostic map; a scenario retains at most
eight. The supervisor reads after joining children and preserves diagnostics in
the scenario JSON even when its own failure is `IOException`. A null failure means
no complete diagnostic was published (including deliberate kill, blocked provider
or failure before the channel opened); it is not proof of success. Reads are
skipped if quiescence is unproven. Refusal probes cannot overwrite the main worker's
record. This channel never acknowledges a Save or authorizes a retry. Existing
foreground checks, scope checks, fencing, deadlines and durability are unchanged.

The existing CI runs `lab/LensweftUiaLab.exe --diagnostic-regressions <evidence-dir>`:
eight real synthetic provider faults must yield their exact reason and zero saved
rows with the absent intent retained in Attention.
Two expected failures exercise the supervisor at `wait_ack`. The first uses a
wrong root name. The second recreates the fixture window after five ACKs on the
same worker, so item six must refuse the changed handle before mutation.
Both `diagnostic-expected-supervisor-failure-{1,6}.json` reports record `fail`.
The regression checks the worker exit before cleanup with the fixture alive,
then checks the joined worker phase and independent target evidence. Missing
exit or phase evidence fails the regression. This synthetic fault does not
identify the cause of a separate run. Protocol tests cover isolated
maps, original HRESULT/type, redaction, ordinal bounds, foreground guard refusal,
provider pattern error context, and the existing three-attempt read-only COM retry
limit. These are hosted regression proofs, not interactive Windows 11 acceptance.

### Interpreting a foreground refusal

A `foreground_mismatch` record identifies the first foreground sample that
refused the operation. `resolve_point` says whether the worker was before setting
fields, before reading them back, or before resolving Save. The sampled HWND has
already failed equality against the verified fixture HWND. The report contains
only its relationship to that HWND and its process:

- `no_foreground` means the sampled HWND was null.
- `other_fixture_window` means a different HWND still resolved to the fixture process.
- `other_process` means the sampled HWND resolved to another process.
- `owner_unavailable` means the nonzero HWND's owner could not be resolved after sampling.

The immediate `recheck` and `last_match_us` bound an observed transition when
available. A recheck matching the expected HWND still ends the run with refusal.
Ownership lookup comes after sampling, so a disappearing HWND can give an
unavailable owner. The fixed checks `window_missing`, `window_ambiguous` and
`window_handle_mismatch` still take precedence if the fixture binding fails.

Compare timings on the same run-relative monotonic clock. `activation.fixture`
holds up to 32 WinForms events for the synthetic form, including `shown_ready`,
`activated` and `deactivated`. The interactive supervisor samples foreground
after `ready`, before its latest main-worker dispatch (with ordinal), and on
failure before cleanup. `ready_window_matches_binding` compares the two fixture
HWNDs in memory. `unbound_window` means no HWND was available to compare, and a
null sample means unavailable or unobserved. `Shown` confirms the form lifecycle
reached the ready signal. Compare it with the guard sample and any activation
event to evaluate startup timing. A transition before cleanup can explain why
a coarse external sampler saw only the fixture. Samples and asynchronous form
events constrain the timing without establishing the source of every transition.
Exclude events after the supervisor failure sample when assessing the failure.

This diagnostic build does not wait for, request or restore foreground. Verify
the artifact revision/checksum with the issue handoff and wait for review before
the next independent same-laptop run. Start with one item and a fresh synthetic
store. If it fails, retain the transcript and schema-3 report and stop the sequence.
After one-item PASS, run varied amounts and then 100. Proceed to 1,000 only after
100 passes.

### Window-event capture (summary schema 4)

For the separate, default-off `READBACK_TRACE` build, see the
[offline six-item recorder review](../readback-trace/README.md#six-item-recorder--offline-review).
That build adds control marks, per-item BeforeReadback samples and observed
pre-cleanup exits. In its interactive 100-item case it includes child
foreground deliveries and extends SetValue evidence through item six.
The following describes the normal build.

Schema 4 adds `window_events` to every scenario summary and `foreground_windows` beside
each worker diagnostic. It is **diagnostic only**: it adds no sleep, focus request,
admission rule or retry, and the unchanged SetValue sequence and strict single-sample
foreground guard still decide. A failure to install or read it never fails a run.

- **Scope.** The supervisor starts one `SetWinEventHook` thread after the fixture is
  ready and before any dispatch, scoped to the verified fixture PID and delivered
  out of context (the fixture is not modified). It stops after the worker is joined
  and before fixture teardown, then releases both hooks on the installing thread.
  `hooks_released` records whether that completed. A hook thread that starts after a startup timeout sees the
  cancellation and exits without installing hooks; a deterministic delayed-start
  regression covers it. Only top-level windows are
  recorded (foreground, create, destroy, show, hide); child-control churn is not.
- **Bounds.** 64 events and 16 aliases. `truncated`, `dropped_events` and
  `dropped_alias_events` say what was lost; a destroyed or never-sighted handle is not
  invented. Alias 0 is the bound main window; `preexisting` aliases came from a
  PID-scoped top-level enumeration (hidden windows included) at start. Aliases are by
  handle value, so a recycled value is indistinguishable from the earlier window.
- **Time and state.** `observed_us` is hook **delivery** time on the run clock, not
  the exact event time. Each event's `lookup` (exists, visible, root and owner as
  `self`/`main`/`other_fixture`/`outside`/`none`/`unknown`) is a later, separately
  timestamped query (`lookup_us` is when it started), **not** atomic state at the
  event. A destroy event carries no lookup. Timestamps are not exact foreground dwell.
- **Foreground refusal.** After both foreground samples and both classifications,
  the worker queries only fixture-owned handles: the expected window, the refused
  window and, if it differs, the recheck window. Handles of other processes are
  never stored. The supervisor projects them to aliases plus `refused_equals_recheck`;
  raw handles, titles, class names and PID are never serialized.
- **Fixture and SetValue.** The fixture adds `handle_created` and `handle_destroyed`
  for the main form to `activation.fixture`. `window_events.set_value` has the worker's
  start and return times for each field (closed control enum) for the first four
  ordinals; a null `return_us` means SetValue had not returned.

If no unexpected event appears in a native run, report it as inconclusive. An
unexpected window event does not by itself identify a provider or establish cause.

`--diagnostic-regressions` also runs hosted controls that are injected fixture
behavior, **not** a reproduction of the native cause: (c) the unchanged normal
three-SetValue baseline, (a) a visible owned secondary form shown during the third
SetValue (main handle untouched; refuses `window_ambiguous`), and (b) an explicit
main-handle recreation before dispatch (refuses `window_handle_mismatch`). Each asserts
the distinguishing event signature, zero rows and a retained absent intent. Hosted runs
do not require foreground, so a hosted control cannot end as `other_fixture_window`;
refusal despite a restored recheck is covered by injected-guard tests. Unit checks cover
overflow and alias caps, unknown relationships on a destroyed handle, redaction,
malformed diagnostic sections and repeated hook install/teardown.

### Startup foreground owner (`activation.startup_owner`)

Report-only observation added for the default-path `other_process` failure. It never changes admission, focus, timing or the strict HWND check. At four points (`launch` = just before the fixture process starts, `after_ready`, `before_dispatch` of item 1, `on_failure`) it records the owner class of the foreground window as a closed enum: `none`, `fixture`, `worker`, `supervisor_self`, `console_window` (the lab's own console window), `supervisor_ancestor` (a process in the lab's bounded parent chain, e.g. the shell or terminal that launched it; a parent younger than its child is rejected as PID reuse), `other`, `unavailable`. `context` adds `console_window_present`, `ancestor_count` (at most 8) and `same_session_as_fixture`. No PID, handle, image name or title is written.

How to read it: `launch = supervisor_ancestor` with `after_ready = supervisor_ancestor` means the launching terminal kept the foreground while the fixture appeared, so the fixture never received it (combine with the fixture `activated` events before `shown_ready`). `after_ready = other` points at an unrelated process. `after_ready = fixture` followed by `other` later means the foreground was lost after startup. Hosted runs only prove the report shape; they cannot reproduce a foreground-lock denial. This is evidence, not a fix or a cause.

### Opt-in default one item (`--default-one-item`)

```powershell
.\run-native.cmd --default-one-item
```

Interactive Windows 11 only. It runs **exactly one** scenario: the default after-flush, one item, fresh synthetic stores, through the same default path and the same pre-intent foreground admission as a plain run. It is not the arm control (no "Arm one item" button, no click). It ends after that scenario whatever the outcome, with no late-write and no ambiguous-window follow-on: PASS exits 0 after one scenario, INCONCLUSIVE (not ready) exits 7, FAIL exits 1, both before any larger case. No focus change, wait or retry is added. Combining it with `--hosted`, `--arm-one-item`, `--varied-amounts`, `--emergency-stop`, `--manual-hotkey`, `--stop-repeat` or a count (`1`, `100`, `1000`) is rejected before any scenario starts.

Plain `.\run-native.cmd` with no flags is unchanged: after-flush, then the late-write and ambiguous-window follow-ons for count 1. Hosted pipelines never pass the new flag. A single PASS is a bounded one-item record, not a fix, and does not authorize varied/100/1,000.

### Pre-intent foreground admission (interactive path)

Owner-approved lab precondition for the interactive Windows 11 path, including the armed path after the click. Immediately before each durable `uia-intent` the supervisor takes **one** foreground sample and classifies it against the exact bound fixture HWND. Only `expected_window` admits. `no_foreground`, `other_fixture_window` (another window of the same process), `other_process`, `owner_unavailable`, an unbound window or a failed sample end the run as **INCONCLUSIVE (exit 7)** with stderr `INCONCLUSIVE foreground_admission=not_ready relation=<class>`, summary `status=inconclusive` and `admission.outcome=not_ready`. Nothing durable has happened yet: zero intent, zero SetValue, zero dispatch. This is a not-ready result, not a FAIL, and it does not turn the earlier default-path FAIL into a PASS.

There is no focus request, sleep, debounce, polling or retry, and the existing action/run deadlines are unchanged. Admission authorizes no later mutation: the worker's strict first-refusal HWND check, fencing, deadlines and reconciliation run unchanged afterwards, so a foreground loss after admission is still a worker refusal with the durable intent reconciled as uncertain. `admission` in the summary records `mode` (`interactive`, `injected`, `off_hosted`), `outcome`, `relation`, `ordinal`, `sample_us` and `admitted`.

Hosted runs do not require foreground and keep `mode=off_hosted`; they are not foreground acceptance. Hosted regressions inject deterministic observations (exact match admits once; no foreground, another same-process window, another process and an unavailable owner leave no intent or SetValue). Those injected cases prove the admission rule only, **not** native Windows 11 behavior. `RejectAmbiguous` (a scope-refusal check that never reaches SetValue) remains a read-only scope probe.

### Opt-in one-item arm control (`--arm-one-item`)

Interactive Windows 11 only, exactly one synthetic item; the default commands are unchanged
and nothing here runs unless the option is given. It does not run varied, 100/1000,
late-write or ambiguous follow-ons and never clicks for the operator.

```cmd
.\run-native.cmd --arm-one-item
```

The fixture shows an **Arm one item** button, disabled. It is enabled only after the window
hook is installed and the exact HWND binding has been given to the worker (recorded as
`hooks_ready_us` <= `binding_ready_us` <= `enabled_us`). When the console prints
`arm_waiting=true`, click it once while the fixture is in the foreground. The fixture takes
**one** foreground sample at that click; the supervisor classifies it against the exact bound
HWND and the run proceeds only for `expected_window`. There is no foreground wait loop,
retry, re-arm, focus request, sleep or debounce, and the button disables after one click.

Anything else ends the run as **INCONCLUSIVE** (exit code 7, summary `status=inconclusive`)
before the durable intent, any SetValue or any dispatch: `not_matching` (with the
`relation` enum), `arm_timeout`, `hook_unavailable`, `binding_unavailable` or `not_enabled`.
The click wait uses the remaining existing 30-second action budget from fixture launch and
the 20-minute run budget; neither is reset or extended. After a qualifying click the
unchanged intent -> dispatch path runs and the worker's strict first-sample foreground
refusal still applies, so a later focus loss still fails the run. The `arm` evidence
holds only enums, booleans and run-clock microseconds (no HWND, PID or titles).

Hosted regressions exercise this path with a supervisor-injected click, a disabled-button
probe, injected no/other-process foreground, a capped no-click timeout and an unavailable
hook. They are **controls, not native proof**: a hosted pass says nothing about a
Windows 11 corporate session.

### Independent emergency-stop proof (bounded lab slice)

From the extracted bundle, run:

```cmd
.\run-native.cmd --emergency-stop
.\run-native.cmd --emergency-stop --stop-repeat=100
.\run-native.cmd --emergency-stop --manual-hotkey
```

The first two commands **inject a message**, not keyboard input, into a dedicated Win32 thread that registers Ctrl+Alt+F10. The manual command requires the operator to press that chord at each `coordinator_waiting=true` prompt (four times, within the remaining action deadline, at most 20 seconds). Keep the synthetic fixture foreground while UIA prepares the request; the chord must work when the fixture owns focus. The fifth, worker-loss case requires no key press. Do not launch two suites concurrently: failure to register the chord is fatal before dispatch. The test deliberately verifies that a second registration fails visibly. The fixed chord is a lab choice, not the configurable production shortcut.

Each repetition runs five isolated one-item scenarios: stop before dispatch, stop while the target waits to write, stop after target flush but before acknowledgement, a worker deliberately blocked before UIA mutation, and worker loss before dispatch. The blocked-worker fault gate ignores cooperative cancellation for 40 seconds, so the stop service must terminate it; this is a controlled surrogate for an uninterruptible provider call. The coordinator blocks waiting for the stop service; it does not process stop, call UIA or kill the worker during that wait. The service serializes grant issuance and latch under a short gate. Worker redemption waits atomically on stop and the single-use token. Stop advances the epoch and sets a manual-reset cancellation event. A request redeemed before the latch is in-flight, even if its UIA call races stop; stop cannot retract it. The worker consumes one grant bound to the run, worker incarnation, epoch and durable intent receipt, and checks the latch immediately before each SetValue/Invoke. No grant can be admitted after latch, and this service has no re-arm API. Fresh test runs get fresh identities and stores.

The service allows 100 ms for cooperative exit, then terminates only its owned fixed-purpose worker and waits up to 4.9 seconds. This worker creates no descendants. `WaitForExit` proves that worker's exit only; it does not certify arbitrary process-tree containment. A 50 ms message-loop timer detects worker exit and latches independently. Startup, coordinator wait, teardown and each scenario have finite bounds; the suite stops admitting scenarios after 25 minutes (a final scenario may use its remaining 30-second action budget plus cleanup). The hosted step has an outer 27-minute limit. Original 30-second action and 20-minute run budgets remain unchanged.

Suite admission budget. Until the durable grant change this admission clock was 20 minutes. It bounds CI duration only; no stop, fencing or recovery property depends on it. Measured from hosted logs on Dec 11–12 2026: 15 `main`-lineage runs took 549–1202 s for the 500 stop scenarios, a 2.2× spread that tracks the per-process spawn cost of the runner (one refusal probe, two process starts, took 0.10–0.40 s). On the slowest runner `main` (a99fca1) admitted its 500th scenario 1199 s in, one second inside the old clock. The durable grant adds 50–170 ms per scenario (2–8%): the mean scenario took 1.756 s against 1.626 s on a fast runner and 2.449–2.567 s against 2.398 s on a slow one. Most of it is about 43 ms per redeeming dispatch (one `uia-redeem` process) and about 45 ms per unredeemed reconciliation (two `uia-retry` processes); `--durable-grant` intent and fixture start are unchanged. The SQLite work itself is 2–5 ms per command on Linux; the rest is Windows process start. 25 minutes leaves about 20% above the slowest observed baseline; the stop suite on 27ea3e9 took 1284 s, 86% of it. The per-scenario bounds are unchanged: 30-second action budget, 6-second stop wait (20 seconds manual), 5.5-second worker teardown and 250 ms p95 receipt-to-latch.

Tests submit stale epoch, foreign worker incarnation and mismatched receipt grants to disposable probes, then submit the original queued grant after stop. All must exit with refusal code 6. Post-stop admission must also fail. The target must remain alive after worker termination; fresh recovery while it holds the store must leave the intent in Attention. In the before-write case, the target commits **after** the worker exits. Only after target acknowledgement and clean exit may fresh recovery verify one matching record. Two independent recovery processes must agree, with zero duplicates. Before-dispatch, blocked-worker and worker-loss cases retain one absent intent in Attention; zero rows alone never authorize retry. Each of them then proves its durable grant was never redeemed and authorizes exactly one successor; a second request is refused. The before-write and after-flush cases redeemed their grant, so a successor is refused. The existing durable intent survives even if stop occurs before evidence can be written.

Per-scenario JSON includes source, receipt-to-latch and receipt-to-worker-exit timings, worker/target quiescence observations and refusal results. The suite checks p95 receipt-to-latch <=250 ms across stop messages and each worker teardown <=5.5 seconds (including scheduling overhead). These timings start when the stop thread receives a message; they **do not measure physical key-to-message latency**. A posted-message success or Windows Server result is not interactive Windows 11 acceptance. Hosted evidence is preserved even when the stop step fails; the workflow still attempts the existing recovery cases and ultimately fails if stop failed.

For supervised Windows 11 acceptance, retain BUILD_COMMIT, OS/session details, transcripts and JSON from both injected and manual commands. Observe the four actual chord presses with the coordinator waiting and fixture in focus, target survival and late-save reconciliation. Record actual key-to-message latency with independent input/video instrumentation separately; without it that latency remains NOT TESTED. A deliberately blocked coordinator here is a lab surrogate, not evidence of an actual frozen GPUI Studio.

Production broker IPC/authentication/ACLs, durable production stop/re-arm state, tray/Studio stop UI, configurable hotkeys, session/desktop transitions and physical input remain open. No SendInput, held-key/drag cleanup, partial injection, locked-session, focus/popup matrix, restore quarantine or soak acceptance is claimed. Those remain G2 requirements. Ordinary recovery and the opt-in fault suite share the dispatcher.

### Native admission and coordinator loss (ADR A)

Every mutating lab worker now redeems a single auto-reset token before its first
SetValue. The dispatcher issues it after durable intent and assignment to a
kill-on-close Windows Job. The binding includes run, epoch, worker incarnation,
owned PID, receipt and payload. A kernel wait gives the stop latch priority
over a pending token. The coordinator owns the only job handle. Its death
retires the emitter even inside a provider call. The fixture lives outside
that job. These kernel objects assume a trusted synthetic session.

The existing hosted stop command also runs one coordinator-death case on either
side of admission. The outer harness kills only the coordinator and checks the
worker exits within five seconds. The accepted case holds the target before
write until after worker exit and live reconciliation. A bounded target wait
expires, live recovery retains Attention, and releasing the fixture permits one
late commit. After a clean fixture exit, two fresh recoveries must agree on the
exact count (zero before admission, one after acceptance). A new intent request
for the same operation must fail. Before admission the lost grant was never
redeemed, so the harness authorizes the one successor, runs it end to end
against a fresh fixture on the same store and requires two fresh recoveries to
verify exactly one row bound to the successor receipt; a further successor is
refused. After acceptance the grant was redeemed and a successor is refused.
Those two extra cases run once per hosted suite. Hosted triggers measure
injected-message latency.

### Durable grant and one successor (ADR C)

Every lab intent now commits a durable one-use grant in the same SQLite
transaction (`uia-intent ... --durable-grant`). The worker spends it with
`lensweft-journal uia-redeem` after the kernel token, the stall gate and field
validation, immediately before the first SetValue of the attempt, and checks
the stop latch both before and after. Only exit 0 admits. A refusal, a missing
journal binding, a failed start or the 10-second deadline refuse with code 6
and diagnostic reason `GrantRedeem`. Redemption requires that the grant was
never fenced and that its intent is still outstanding, so any recovery that
classifies the intent first also prevents a late redemption.

`lensweft-journal uia-retry <journal> <store> <employee> <actor> <reason>`
authorizes at most one generation-2 attempt. It requires a generation-1 grant
that was never redeemed, a recovery classification of `absent`, no duplicate or
partial history, and a fresh read of the bound store under its ownership lock
showing no row for the employee. In one IMMEDIATE transaction it fences the old
grant, rebinds the intent to a new receipt, issues the successor grant and
records actor, time, prior state, decision, evidence and reason. A redeemed,
fenced, legacy or second-generation grant is refused with exit 3. The verifier
is unchanged: a late generation-1 row after a retry shows as
`receipt_mismatch` or `duplicate_key` and stays in Attention.

The redemption is a journal write from the worker, not a coordinator round
trip. The authority is the conditional SQLite update; no new IPC channel was
added. Operation identity is still the employee key (ADR B is not implemented
for the native path).

Set `LENSWEFT_DISABLE_NATIVE_DISPATCH=1` to refuse fresh grants. The journal
honours the same variable: it refuses grant intents, redemption and retry.
Existing journal evidence remains readable with `lensweft-journal uia-recover`.
