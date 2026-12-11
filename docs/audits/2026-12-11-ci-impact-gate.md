# CI increment B: impact plan and shadow gate

Stacked on increment A ([#39](https://github.com/aa1skillz/lensweft/pull/39)). Shadow only: `Lensweft CI / Required CI Gate` is not a required check, aggregates only its own jobs (`plan`, `selftest`), and legacy workflows remain authoritative. `native-uia.yml`, branch protection and rulesets are untouched.

## Design (all stdlib Python + plain Actions, no new infrastructure)

- `ci/impact_rules.json`: closed job set `reference, windows, fixture, studio, native_uia`; baseline `reference, windows, fixture` always selected (they are unconditional legacy checks today). Path rules union their jobs. Docs allowlist covers prose only (`README/CONTRIBUTING/SECURITY`, `docs/checkpoint.md`, single-level `docs/audits/*.md`, `docs/decisions/*.md`); governance, `AGENTS.md`, evidence data and everything unmapped select `full`.
- `ci/impact.py`: NUL-delimited `git diff --name-status -M -C`, old+new path for renames/copies, deletes included; PR uses merge-result `HEAD^1..HEAD` and asserts `HEAD^2 == PR head`; unusable base/history => `full` (`diff-unavailable`); unsafe paths are unknown => full; invalid rules => exit 2; HEAD != expected SHA => exit 3. Plan records commit, tree, policy SHA-256, counts and rule IDs only (no raw paths).
- `ci/verify_gate.py`: gate passes only if `plan` and `selftest` are `success` and the plan is well-formed, bound to the run commit and this checkout's policy hash, within the closed job set, includes baseline, and a `full` plan selects every job.
- `ci/shadow_compare.py`: compares the plan with the legacy checks that actually ran for the PR head.

## Evidence (exact revisions)

- Unit and negative tests: 41, all pass locally and in `selftest`. They cover unknown/unsafe paths, shared contracts (journal/queue/wait reach native), cargo-metadata dependency closure for both workspaces, plan never narrower than the legacy `paths:` filters (parsed from the workflow files), rename/delete, newline filename, missing history, merge-parent and HEAD mismatch, malformed rules, and gate FAIL on failure/skipped/cancelled/timed-out/missing job, malformed or missing plan, policy-hash, commit, unknown-job, dropped-baseline and narrowed-full plans.
- Mutation check: removing `native_uia` from the journal rule fails 3 tests; removing it from queue fails 1.
- Live PR #41 head `127278b`: run 48740470542 `plan`/`selftest`/gate success; plan `full` (policy paths changed); compare vs legacy: reference/windows/fixture MATCH, studio/native WIDENED (legacy did not run). Gate run time about 12 s, selftest/plan about 5 s each.
- Disposable docs-only PR (closed, branch deleted), run 48741611944: plan `targeted`, jobs reference/windows/fixture, reason `docs-allowlist`; gate success; compare PASS, matches legacy exactly.

## Limitations

- Check name is the stable `Required CI Gate` already (shadow state is stated in its summary), so a later required-check cutover needs no rename. Nothing is required today.
- `RUSTUP_TOOLCHAIN: stable` in `selftest` (avoids installing the pinned toolchain for a `cargo metadata --no-deps` read) means a runner-image change to stable could redden the shadow gate for unrelated reasons.
- Steward to confirm mappings: `docs/decisions/*.md` allowlisted as prose although accepted ADRs govern implementation; `devtools/**`, `.claude/**`, `.codex/**` baseline-only.
- Evidence runs tested merges with the stacked A branch, not `main`; rerun and re-cite after #39 merges and #41 is retargeted.

- Shadow gate does not wait for or evaluate legacy checks; a green shadow gate is not an integration verdict. Required-check migration (D) needs A-C parity, Steward review and owner authorization.
- No runtime-path (journal/test-lab) live PR was exercised, to avoid a 26-minute native run; that mapping is covered by unit tests and the legacy-filter subsumption test only. `devtools/**`, `.claude/**`, `.codex/**` are mapped baseline-only (not exercised by any current CI job); Steward should confirm.
- Policy edits require full plan and independent review; PR-editable gate code is not a security boundary.

## Rollback

Delete `.github/workflows/ci.yml` (or revert the PR); nothing else depends on it.

## Steward hardening (policy version 2)

- Gate recomputes the plan from its own full-history checkout and event context and requires exact equality (tree, commit, event, PR head, base, jobs, reasons, counts). Internally consistent but narrowed plans, tree/commit/event/head/base mismatches and a failed recomputation all FAIL.
- `shadow_compare.py` now takes the workflow-runs listing as well and `--repo`. Evidence must match the expected head (PR head for `pull_request`, tested commit for `push`), repository, event, `github-actions` app, legacy workflow file and exact check name, resolved through the check's run ID. Any check/workflow run for another head, repository or event is a binding FAIL; unattributable or non-Actions checks are never counted; newest attempt decides.
- ADRs (`docs/decisions/**`), `AUDIT-TEMPLATE.md` and `qa/**` acceptance criteria are explicit `full` rules (`adr-and-contract-docs`); the allowlist no longer includes `docs/decisions`.
- Gate stays non-authoritative; no protection or legacy-check change.
