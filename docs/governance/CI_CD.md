# CI/CD foundation runbook

Engineering delivery infrastructure only. It does not change the R3 Product Freeze, R2 contracts, R3.1 staging or any G0-G7 gate, and a green CI result is never a gate verdict. Rationale and measurements: `docs/audits/2026-12-11-ci-baseline.md`, `...-ci-impact-gate.md`, `...-ci-cutover-plan.md`.

## Workflows (GitHub-hosted runners, plain Actions, pinned SHAs, `contents: read`, no secrets)

| Workflow | Role |
|---|---|
| `reference.yml`, `windows.yml`, `windows-studio.yml` | Per-PR/main component proofs (unchanged coverage). Also callable (`workflow_call`). |
| `native-uia.yml` | Build the native bundle once; verify it (`ci/verify_bundle.py`); run emergency-stop (500 cases) and recovery (varied, 1, 100, 1000) on separate fresh runners; `recovery` aggregates all and verifies evidence completeness (`ci/verify_native_evidence.py`). Hosted Windows Server evidence only, never native Windows 11 acceptance. |
| `ci.yml` | Impact plan (`ci/impact.py`, rules in `ci/impact_rules.json`), `selftest` (unit/negative tests, workflow policy test, actionlint), `Required CI Gate`. Shadow on PR/push; `orchestrate=true` dispatch evaluates real called-workflow results. |
| `nightly.yml` | Trusted `main` full regression plus RustSec advisories for both lockfiles; writes `nightly-evidence` with the exact SHA. Does not replace PR checks. |

## Invariants

- Selection can widen, never silently narrow; unknown, policy, toolchain, reliability, ADR and acceptance paths run everything. Malformed plan, policy or evidence fails closed.
- Acceptance binds to the tested merge commit and tree (`github.sha`); jobs assert `HEAD == github.sha`; bundles carry it in `BUILD_COMMIT`; the gate recomputes the plan and rejects a stale merge base.
- Never change scenarios, repetitions, deadlines, retry policy or expected outcomes to improve CI speed. Evidence is synthetic/redacted. Retention: 7 days (diagnostic and PR artifacts), 14 days (Studio build), 30 days (nightly evidence); preserve anything needed longer for release or audit explicitly.
- Evidence classes stay separate: reference, hosted Windows Server, interactive Windows 11, Office, GPU/DPI/IME, soak. The eight-hour soak exceeds hosted job limits and remains a supervised session.

## Local equivalents

- `python3 -I -m unittest discover -s ci -p 'test_*.py'` (needs `cargo` for the dependency-closure test).
- `python3 -I ci/impact.py --event push --expected-sha $(git rev-parse HEAD) --base <sha> --out plan.json`.
- `python3 -I ci/shadow_compare.py plan.json check-runs.json workflow-runs.json --repo owner/name`.

## Promotion states and release foundation (design only; no release workflow exists)

`BUILT/DIAGNOSTIC_READY` (development bundle as uploaded by CI) -> `INTEGRATION_VERIFIED` (all applicable required jobs pass at one tested tree, independent review) -> `QA_CANDIDATE` (reviewed bundle, isolated interactive native QA) -> `RELEASE_CANDIDATE` (trusted-main build, G0-G7 evidence, installer/update/rollback checks, SBOM and notices, provenance; built once, signed bytes re-verified) -> `PUBLISHED` (explicit owner approval, protected signing context).

Deferred and owner-controlled: signing provider/certificate and spending, release publication, artifact attestation and SBOM generator choice, installer work, native Windows 11 and Office acceptance. A release workflow is created only when G7 needs it and these are authorized; it would receive `id-token`/`attestations`/release-write permissions only in its own trusted job, never in PR workflows.

## Rollback

Each increment is a separate PR; revert it. `nightly.yml` and `dependabot.yml` can be removed without effect on PR checks. No repository setting is managed from this repository.
