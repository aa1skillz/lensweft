# CI baseline and increment A (CI/CD Foundation V2 proposal)

Scope: engineering delivery only. No product source, test, fault, repetition, timeout or required-check change. Base: main `cc184b1e4617320da68e7424d01b1c6160e5bb32`. Governance: [#14](https://github.com/aa1skillz/lensweft/issues/14).

## Live state reconciled (2026-12-11)

- Classic branch protection on `main`: none (`404 Branch not protected`); repository rulesets and `rules/branches/main`: both empty. **No check is currently required**, so nothing here migrates required checks. Any protection change needs separate owner authorization (increment D).
- Open PRs: #38 (G2 native UIA, touches no workflow file) and draft #28 (Studio Save As). Neither is modified by this lane.
- Four workflows, unchanged triggers: `reference.yml`, `windows.yml` (jobs `windows`, `fixture`), `windows-studio.yml`, `native-uia.yml`.

## Measured baseline (Actions API, `created_at`→`started_at` = queue, `started_at`→`completed_at` = execution)

57 job records from the 40 most recent runs. Medians with min–max; queue is the wait before a runner started.

| Workflow / job | n (success) | Execution median (min–max) | Queue median |
|---|---:|---:|---:|
| Native UIA recovery / recovery | 3 | 1573 s (1543–1657) | 2 s |
| Windows Studio / studio | 2 | 349 s (320–378) | 3.5 s |
| Windows development build / windows | 17 | 116 s (81–138) | 3 s |
| Windows development build / fixture | 17 | 38 s (27–44) | 3 s |
| Reliability reference / reference | 17 | 12 s (10–18) | 3 s |

One additional native run failed after 85 s (earlier head `1329433`, superseded). Samples are small: no p95 is claimed. Native phase detail, per run: build 84–125 s, diagnostics 10–15 s, bundle upload 13–14 s, 100x emergency-stop 725–777 s, varied+1/100/1000 recovery 685–747 s (see proposal §2 for run IDs). The two long suites are about 92% of the native job.

## Increment A changes

1. `concurrency` on `reference`, `windows`, `windows-studio`: group `${{ github.workflow }}-${{ github.event.pull_request.number || github.run_id }}`, `cancel-in-progress` only for `pull_request`. A superseded PR attempt is cancelled (incomplete, never PASS); a different PR, a push to `main` and a manual dispatch each get a distinct group and are never cancelled.
2. `Record tested revision identity` step after every checkout in those workflows: writes event, tested commit, tested tree, PR head/base and a "development build, not integration-verified" label to the job summary, and fails if `git rev-parse HEAD` differs from the expected SHA (merge result for `windows`/`reference`; PR head for Studio, preserving its existing deliberate checkout).
3. `ci/workflow_parity.py`: deterministic old-vs-new check that triggers/permissions/job headers are identical and every original step is an unchanged subsequence. Output is in the PR.
4. Static validation: `actionlint` 1.7.12 (linux/arm64 archive, SHA-256 matched the release's published checksum file) passes on old and new workflows. No CI lint job is added in A.

Deliberately **not** changed in A: `native-uia.yml` (a mid-run cancel would destroy active G2 hosted evidence for #38; its restructuring belongs to increment C), bundle contents, `BUILD_COMMIT`, `SHA256SUMS`, artifact names, retention, Studio's PR-head checkout, action pins.

## Rollback

Revert the A PR; no setting, secret or protection was changed. Removing the concurrency block restores independent runs.

## Limitations

Timing is hosted-runner wall time with n<=17 and no cache or concurrency experiment yet; improvements are NOT TESTED until B/C/E comparisons. Native acceptance and G2 gates are unaffected and not certified by this work.
