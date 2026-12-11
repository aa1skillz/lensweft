# CI gate cutover (increment D)

Status: **code prepared in the cutover PR; repository settings unchanged.** `main` has no branch protection and no rulesets today. Branch protection and required checks are owner decisions.

## What the cutover PR changes

- `ci.yml` (`Lensweft CI`) becomes the single PR/push entry. `plan` computes the impact set for the tested merge commit; selected workflows run as called workflows (`reference`, `windows` incl. `fixture`, `windows-studio`, `native-uia`); `Required CI Gate` evaluates their real results.
- The four called workflows lose their `pull_request`/`push` triggers (manual dispatch and `workflow_call` remain), so nothing runs twice.
- Studio is called with `ref: ${{ github.sha }}`: every caller tests the intended merge commit, and the commit/tree in the plan is recomputed and compared by the gate.
- Gate rules (tested): selected job must be `success`; unselected must be `skipped`; failure, cancelled, timed out, missing or unexpectedly-run jobs fail; the plan must equal the gate's own recomputation (commit, tree, event, PR head, base); for pull requests the plan's merge base must equal the current base-branch tip, otherwise `stale merge base ... re-run on the current base`.

## Check names after cutover

`plan`, `selftest`, `Required CI Gate`, and `<caller> / <job>` (for example `windows / windows`, `native_uia / recovery`). Legacy names (`reference`, `windows`, `fixture`, `Studio GPUI / Windows x64`, `recovery`) disappear as top-level checks.

## Final owner action (settings; not performed)

1. After the cutover PR is merged and one green PR and one green `main` push run exist, require the status check **`Required CI Gate`** (GitHub Actions) on `main` and enable "Require branches to be up to date before merging". Use one required check only; do not require the per-job names.
2. Decide bypass/admin policy and whether to require reviews; this repository does not manage settings.
3. No merge queue is available for a personal-account repository: concurrent PRs rely on the strict up-to-date setting plus the stale-base check, so a busy `main` may require re-runs.

## Rollback

Revert the cutover PR: the four workflows regain their triggers and `ci.yml` returns to its previous shadow behavior (revert to commit `8203bc9`). If protection was set, remove the required check first so merges are not blocked on a check that no longer reports. Reverting C instead restores the single-job native workflow.

## Known limits

- A superseded PR run is cancelled (including a running native proof); the newest merge commit is the only accepted revision. Owners of long-running native PRs (for example G2) should expect this.
- A green gate is a CI verdict, never a G0-G7 gate or native Windows 11/Office acceptance.
