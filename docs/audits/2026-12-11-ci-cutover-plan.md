# CI gate cutover preparation (increment D)

Status: **prepared, not executed.** This file changes no repository setting. Branch protection, rulesets and required checks are owner decisions; today none exist (`main` is unprotected, rulesets empty).

## What D adds (code, reviewable, reversible)

- `ci.yml` can run the selected legacy workflows as called workflows (`workflow_call` added to `reference`, `windows`, `windows-studio`, `native-uia`; their own triggers are unchanged) and the gate then evaluates **real** `needs.<caller>.result` values. This mode is manual (`workflow_dispatch`, `orchestrate=true`) so normal PRs do not run anything twice.
- Orchestrated gate rules (`ci/verify_gate.py`, tested): selected caller jobs must be `success`; callers the plan does not select must be `skipped`; failure, cancelled, timed-out, missing or unexpectedly-run callers fail; the plan must equal the gate's own recomputation from its checkout (commit, tree, event, PR head, base); for pull requests the plan's merge base must equal the current tip of the base branch (stale merge refs fail with "re-run on the current base"). Observed during integration: a retargeted PR's first re-run tested a merge with the *old* base; this check turns that into a failure instead of a false PASS.
- Acceptance is bound to the tested merge commit/tree (`github.sha`), which every called job checks out and asserts (`HEAD == github.sha`); the native bundle records the same commit in `BUILD_COMMIT`, and consumers verify it.

## Proposed owner steps (not performed)

1. Validation: run `Lensweft CI` via `workflow_dispatch` with `orchestrate=true`, confirm `Required CI Gate` PASS and that all called jobs ran (evidence in the D PR).
2. Cutover PR (separate, after owner approval): remove `pull_request`/`push` triggers from the four called workflows (keep `workflow_call` and `workflow_dispatch`) and make `ci.yml` run orchestrated on `pull_request` and `push: main` (set the orchestrate default to true or replace the input condition). Check names then become `Required CI Gate`, `plan`, `selftest` and `<caller> / <job>`.
3. Owner settings: require status check `Required CI Gate` (app: GitHub Actions) on `main`; enable "require branches to be up to date" (strict); keep admins' bypass policy as the owner decides. Apply only after steps 1–2 are merged, and in this order so there is no unprotected-merge gap beyond today's state.
4. Rollback: revert the cutover PR (restores the four workflows' triggers) and, if set, remove the required check. Legacy check names (`reference`, `windows`, `fixture`, `Studio GPUI / Windows x64`, `recovery`) remain defined in the workflows throughout.

## Known limits

- Personal-account repository: no merge queue; concurrent PRs rely on the strict up-to-date setting and the stale-base check, so a busy `main` may require re-runs.
- Owner must inspect actual runner concurrency and settings; they were not accessible to this lane.
- A green gate is a CI verdict, not G2/G3 or native acceptance.
