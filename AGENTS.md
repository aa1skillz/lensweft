# Lensweft engineering instructions

Entrypoint for every contributor, human or agent, whatever tool or provider they use. This file is short on purpose: it fixes authority, the cold-start order and the rules that never bend. Everything else is reached through the [documentation map](docs/governance/README.md).

## Authority

- Build the complete approved Lensweft v1.0: native Windows 11 x64, local-first Rust/GPUI automation workbench. Do not silently reduce scope.
- Owner-approved product decisions and the original R3 PRODUCT_FREEZE govern scope. R2 governs domain, execution, reliability, security and persistence; R3 supersedes earlier UX; since 2026-12-23 its visual design is a reference, not a requirement ([checkpoint](docs/checkpoint.md)). Accepted [ADRs](docs/decisions/README.md) govern implementation within these boundaries.
- The **Owner** retains scope, spending, licensing, signing, destructive and release decisions. The **Integrator** owns engineering and integration. **Independent QA/Review** provides evidence, research and review. These are roles filled by whoever has the capability and permission, not fixed people, providers or seat counts. Older records call the Integrator "Astra" and Independent QA/Review "Steward"; the names are aliases for the roles.

## Cold start (do in this order)

1. `git fetch`, record the exact `origin/main` SHA and work in a clean worktree or clone. Never pull, merge or rebase over someone else's uncommitted work.
2. Read this file, then the [documentation map](docs/governance/README.md), then the [checkpoint](docs/checkpoint.md). The checkpoint can lag `main`: confirm against the live SHA, open PRs/issues and the latest Actions result for `main`.
3. Read only what your task needs: the [architecture map](docs/architecture/ARCHITECTURE.md), the [Action Factory contract](docs/architecture/ACTION_FACTORY.md), the [Studio UI reference](docs/architecture/STUDIO_UI.md), the [recipes](docs/guides/ACTION_RECIPES.md) and the [build and test guide](docs/guides/BUILD_TEST.md). For R3.1 staged references use [R31_REFERENCE](docs/governance/R31_REFERENCE.md); never load a full private kit.
4. Read the [agent protocol](docs/governance/AGENT_PROTOCOL.md). Check live task ownership, pending resumptions, PR paths and relevant independent findings. Claim one task with an owner, exact paths, base SHA and acceptance proof once previous writers have stopped.
5. Run the baseline for your area (both toolchains are pinned; see the build guide) before editing.
6. Implement, run targeted checks, then the integration checks, and hand off with the [Definition of Done](docs/governance/QUALITY_GATES.md#definition-of-done) evidence.

The [read-only recovery drill](docs/operations/RECOVERY.md#public-source-only-read-only-drill) covers public orientation and baseline checks. Claiming work, private custody and integration require their own authorization.

## Rules that never bend

- G2 reliability is the critical path: durable intent, fencing, independent verification, unknown-effect reconciliation, bounded waits and independent stop. Never trade safety for green CI or speed.
- Follow R3 shared-model, typed-command, stable-ID, one-undo and non-mutating-preview requirements. Keep native accessibility and data integrity in scope.
- PASS, FAIL, BLOCKED and NOT TESTED are distinct. A result applies to the named test, revision and environment only. Source review, producer test, independent QA, mounted GPUI, hosted CI and interactive Windows 11/Office are different levels; none transfers to another. Linux, Windows Server and reference tests do not certify interactive Windows 11 or Office.
- The agent that implemented or produced a change may run producer tests but cannot certify it independently. A qualified independent party does that.
- Catalog presence, form authoring, backend availability, simulation and run eligibility are different questions. A descriptor, form or badge never grants execution.
- Check the [current holds](docs/checkpoint.md#open-gates-and-holds) and live review state before acting. Preserve historical failures. Only the Owner can lift a hold.
- Keep one owner per task, isolated branches or worktrees, exact revision evidence, no merge on stale checks and no force-push to bypass conflicts. If blocked, preserve evidence and continue independent safe work. Do not bypass security, permissions, mandatory checks or Owner-controlled decisions.

## Public repository hygiene

Public records use synthetic or redacted evidence only. No credentials, real business records, private conversations, account or seat identifiers, infrastructure identifiers, quota figures, private storage locations or unpublished code and revision pins. Mark prospective direction as PROPOSED and never describe unmerged work as merged, built or accepted. Keep private custody and recovery detail in an Owner-private location outside this repository.

## Working agreements

- Prefer one focused task per worker; add parallel lanes only when ownership and interfaces are disjoint. The [agent playbook](docs/governance/AGENT_PROTOCOL.md) scales from one agent to six or more.
- Pass concise task context: exact SHAs, paths, invariants, acceptance criteria. Read diffs and failing excerpts before whole logs. Avoid duplicate analysis and polling.
- Update the [checkpoint](docs/checkpoint.md) at meaningful integration boundaries with deltas, evidence, blockers and the next action; update the [documentation inventory](docs/governance/DOC_INVENTORY.md) when a document is added, moved or superseded. Repository state and approved contracts, not chat history, are the durable source of truth.
