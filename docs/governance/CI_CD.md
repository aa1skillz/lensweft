# CI/CD foundation runbook

Engineering delivery infrastructure only. It does not change the R3 Product Freeze, R2 contracts, R3.1 staging or any G0-G7 gate, and a green CI result is never a gate verdict. Rationale and measurements: `docs/audits/2026-12-11-ci-baseline.md`, `...-ci-impact-gate.md`, `...-ci-cutover-plan.md`.

## Workflows (GitHub-hosted runners, plain Actions, pinned SHAs, `contents: read`, no secrets)

| Workflow | Role |
|---|---|
| `reference.yml`, `windows.yml`, `windows-studio.yml` | Component proofs (unchanged coverage), called by `ci-v2.yml` (and by `ci.yml` when it is dispatched); manual dispatch for standalone runs. Rust dependency caches restore on every run and are written only on `main` (Studio has a second entry for its GPUI test target directory, key `gpui-tests-v1`); each job summary records the exact-hit result. |
| `native-uia.yml` | Build the native bundle once; verify it (`ci/verify_bundle.py`); run emergency-stop (500 cases) and recovery (varied, 1, 100, 1000) on separate fresh runners; `recovery` aggregates all and verifies evidence completeness (`ci/verify_native_evidence.py`). Hosted Windows Server evidence only, never native Windows 11 acceptance. |
| `ci-v2.yml` | Authoritative PR and push entry since 2026-12-23: plan (`ci/v2/policy.py`), `selftest`, the called component workflows, the root Rust groups in `ci-v2-rust.yml` (foundation, Journal, Runtime, three Queue shards, Oracle, shadow baseline), advisories, and the `CI V2 Qualification Evidence` gate (`ci/v2/gate.py`), the only required check on `main`. Profile and shard details: `ci/v2/README.md`. |
| `ci.yml` | Legacy entry, on demand only (`workflow_dispatch`): impact plan (`ci/impact.py`, `ci/impact_rules.json`), `selftest`, the called workflows and `Required CI Gate`. It is the rollback for CI V2: restoring its `pull_request`/`push` triggers and requiring `Required CI Gate` again is an Owner action. |
| `nightly.yml` | Trusted `main` only (every job guarded by `github.ref == refs/heads/main`): full regression plus RustSec advisories for both lockfiles; `nightly-evidence` records the tested SHA, the `main` tip at completion and `is_current`; a superseded run is `PASS_NOT_CURRENT`, never PASS. Does not replace PR checks. |

## Invariants

- Selection can widen, never silently narrow; unknown, policy, toolchain, reliability, ADR and acceptance paths run everything. Malformed plan, policy or evidence fails closed.
- Acceptance binds to the tested merge commit and tree (`github.sha`); jobs assert `HEAD == github.sha`; bundles carry it in `BUILD_COMMIT`; the gate recomputes the plan and rejects a stale merge base.
- Never change scenarios, repetitions, deadlines, retry policy or expected outcomes to improve CI speed. Evidence is synthetic/redacted. Retention: 7 days (diagnostic and PR artifacts), 14 days (Studio build), 30 days (nightly evidence); preserve anything needed longer for release or audit explicitly.
- Evidence classes stay separate: reference, hosted Windows Server, interactive Windows 11, Office, GPU/DPI/IME, soak. The eight-hour soak exceeds hosted job limits and remains a supervised session.

## Local equivalents

- `python3 -I -m unittest discover -s ci -p 'test_*.py'` (needs `cargo` for the dependency-closure test).
- `python3 -I ci/impact.py --event push --expected-sha $(git rev-parse HEAD) --base <sha> --out plan.json`.
- `python3 -I ci/shadow_compare.py plan.json check-runs.json workflow-runs.json --repo owner/name`.
- `python3 -I ci/run_metrics.py collect RUNDIR... --out OUT` then `... verify OUT`: offline queue/job timing, inferred critical chain, cache hit/miss and compiled-crate counts with a SHA-256 manifest, from a run's jobs JSON (`gh api repos/OWNER/REPO/actions/runs/RUN/jobs --paginate`) and optional log. Evidence only; see `docs/audits/2026-12-16-modular-ci-acceleration.md`.

## Promotion states and release foundation (design only; no release workflow exists)

`BUILT/DIAGNOSTIC_READY` (development bundle as uploaded by CI) -> `INTEGRATION_VERIFIED` (all applicable required jobs pass at one tested tree, independent review) -> `QA_CANDIDATE` (reviewed bundle, isolated interactive native QA) -> `RELEASE_CANDIDATE` (trusted-main build, G0-G7 evidence, installer/update/rollback checks, SBOM and notices, provenance; built once, signed bytes re-verified) -> `PUBLISHED` (explicit owner approval, protected signing context).

Deferred and owner-controlled: signing provider/certificate and spending, release publication, artifact attestation and SBOM generator choice, installer work, native Windows 11 and Office acceptance. A release workflow is created only when G7 needs it and these are authorized; it would receive `id-token`/`attestations`/release-write permissions only in its own trusted job, never in PR workflows.

## Measurements (hosted windows-2025; small samples, not distributions)

Native critical path: serial 1315-1655 s (n=4) -> split 827-957 s (n=3; main dispatch on `543c2df`: 879 s); runner-minutes about +32%. Studio job 349 s -> 140 s warm; root `windows` job 118 s -> 69 s warm (caches written only by `main`; hit rate and eviction not measured). First actionable reference/targeted signal is seconds. Queue waits were 2-4 s.

## Residual risks

Single-sample timings; cache effectiveness over time is measured only by running `ci/run_metrics.py` on later runs (the Studio GPUI test cache effect is NOT MEASURED until a second `main` run follows the change); the 10 GB repository cache budget is nearly used, so entries can be evicted; stale merge refs after retargeting were observed (the stale-base check exists for this); a cancelled superseded PR run loses an in-flight native proof by design; RUSTSEC-2026-0459 makes the nightly advisory job red until issue #47 is resolved by the core owner; signing, publication, SBOM/attestation and native Windows 11/Office acceptance are deferred.

## Rollback

Each increment is a separate merged PR (A `7b18129`, B `3c216cc`, E `9f9dc0f`, C `543c2df`, D `5f7d452`, F `8203bc9`, cutover #51 `42c70c6`; first main run 48771116871 green in 13 m 18 s, gate 4 s); revert the corresponding merge. See the cutover plan for the settings-order rule. `nightly.yml` and `dependabot.yml` can be removed without effect on PR checks. No repository setting is managed from this repository.
