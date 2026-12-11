# G2 schema-3 timing evidence and bounded reproduction

Schema-3 existing-run timing handoff received from Luna via owner; no rerun or raw-file inspection. BUILD_COMMIT 8094083583fb5eda1dede22af3465f5c09ec156a. Shared monotonic epoch, microseconds: worker ordinal 1 before_readback, last_match=1976328, refused=2333040 other_fixture_window, recheck=2333179 other_fixture_window. Fixture activated=695988, shown_ready=782069, deactivated=2272442, activated=2274701, deactivated=2331920, activated=2340424; truncated=false. Supervisor after_ready=797498 expected_window, before_dispatch ordinal1=1861652 expected_window, ready_binding_match=true, on_failure=2463483 expected_window. Supervisor event timeline/truncation NOT CAPTURED.

W0 expected; refused W1 and recheck W2 each differ from W0. W1==W2, parent/root/owner, visibility, handle lifecycle NOT CAPTURED. elapsed=2468.5361 ms, ack=0/1, uia_set=25.486 ms (unacknowledged item), progress=915.8191 ms worker ordinal1 uia_resolve, read_after_join/quiescent=true. Journal ms: spawn242.928, intent882.232, preflight1.131, prepare10.159, commit0.768, receipt0.121, close2.438. Reconciliation unchanged: 1 intent, zero rows/verified/duplicates/unexpected, 1 absent Attention.

Arithmetic verified: deactivation-to-activation observation intervals 2259 and 8504 us; refusal 1120 us after second deactivation, recheck +139 us. These bound event observations, NOT exact foreground dwell or cause; 50 ms sampling can miss them. Existing source matches tested native trees at main 2c11aee. Root cause remains NOT ESTABLISHED.

Selected single bounded reproduction slice (Astra owner; not implemented or run): extend existing synthetic one-item harness only, preserve unchanged SetValue sequence/guards. Capture foreground and window create/destroy/show/hide events scoped to the verified fixture process; fixed 64-event and 16-alias caps with explicit truncation/drop/unavailable flags, monotonic timestamps, no titles/PID/raw HWND. Snapshot equality/root/owner/visibility only for fixture-owned handles with separate lookup timestamps; never treat later queries as atomic state at event time. Include exact guard samples and fixture main HandleCreated/Destroyed, correlate with per-field SetValue start/return (control enums only). No unrelated desktop capture and no new sleeps/focus changes/admission behavior. Stop capture at worker completion and dispose hooks within existing teardown.

Hosted regression controls must distinguish (a) secondary owned form without main recreation, (b) explicit main handle recreation, and (c) unchanged normal three-SetValue baseline; injected faults are controls, not reproduction of the native cause. Verify first-sample refusal despite restoration, no Save Invoke/zero rows/retained intent, bounded overflow, unknown relationships on destroyed handle, redaction, hook teardown and unchanged required gates. Use same existing artifact workflow only after source review and exact revision checks. This slice must pass before one owner-approved isolated Luna run; no old-artifact rerun or corporate-session access. If no unexpected window event appears, report inconclusive rather than blaming provider; provider causation requires additional evidence. G2 open; #28 draft.

Validation: supplied-timeline arithmetic assertions PASS; `git diff --check` PASS.
Runtime reproduction, diagnostic implementation and new native artifact: NOT TESTED / not produced.
This records the specific reproduction plan permitted when evidence cannot establish cause.

## Native one-item arm control result and proposed default-path case

Reported by the independent native QA lane via the owner; sanitized summary only, raw files not inspected here. Revision: [PR #38](https://github.com/aa1skillz/lensweft/pull/38) head `d6fa0beb4147a53202829b4fa00dfd37216f43ec`, artifact `16500536089`, BUILD_COMMIT `cea8f7c304813bbfad7c2c754206b23b31e4204b`, [hosted run 48743487971](https://github.com/aa1skillz/lensweft/actions/runs/48743487971). Command: `.\run-native.cmd --arm-one-item`, one operator click on "Arm one item".

| Observation | Result |
| --- | --- |
| Exit code | 0 |
| Arm classification and pre-dispatch sample | both `expected_window`; bound HWND matched |
| Reconciliation | 1 durable intent, 1 row verified, 0 duplicate, 0 unexpected, 0 Attention |
| Verdict | **PASS, Windows 11, one operator-armed item only** |

What this does and does not show:

- It shows the strict guard, durable intent, SetValue and reconciliation complete for one item when the fixture is verified foreground at arm time and the click ordering is controlled.
- It does **not** pass the default path. The operator click is a controlled precondition absent from the default run, so the schema-3 one-item **FAIL stays the default-path verdict** (`foreground_mismatch`, `other_fixture_window`). Earlier INCONCLUSIVE arm outcomes stay INCONCLUSIVE; none is upgraded.
- Root cause remains NOT ESTABLISHED. Varied, 100 and 1,000 remain NOT TESTED / BLOCKED. Office and `#28` unchanged. G2 open.

### Proposed single default-path verification case (not run; needs owner approval)

One invocation of `.\run-native.cmd` (default one item, no flags, no click) from the same revision-pinned bundle (artifact `16500536089`, BUILD_COMMIT above, `SHA256SUMS` verified, schema 4 window-event capture on). Isolated owner-approved session only; no corporate-session access or network change; do not rerun the schema-3 artifact. The operator must not touch the fixture or change focus during the run.

Record: exit code, sanitized summary (`schema=4`, `capture.status`, `hooks_released`, truncation flags, foreground failure windows if any) and the reconciliation counts.

Stop criteria, applied after this one case regardless of outcome. No automatic retry and no other scenario in the session.

| Outcome | Action |
| --- | --- |
| Exit 0, 1 intent / 1 verified / 0 duplicate / 0 unexpected / 0 Attention | Record bounded one-item default PASS, noting a single PASS is not a fix or a cause. Stop. Varied needs a separate approval after review of the summary. |
| FAIL (any foreground or UIA failure) | Stop. Preserve the sanitized summary with window events. No rerun. Escalate to Astra with the schema-4 evidence for the next slice. |
| Capture `hook_unavailable`, truncated before the refusal, summary missing, or harness error | Record BLOCKED/INCONCLUSIVE. Stop. No retry. |

Varied amounts, 100 and 1,000 stay NOT TESTED until the default one-item case is PASS and reviewed. Then run them sequentially, each stopping on the first FAIL. 1,000 only after 100 passes.
