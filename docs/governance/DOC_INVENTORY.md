# Documentation inventory

Every tracked documentation file (Markdown plus legal and provenance text) with its class. Classes are defined in the [documentation map](README.md#status-legend). Verified against the tree at `main` `9236017ab5a10a07ceeb9694996f8f8d47a33593` plus this consolidation. Keep this file in step with the tree: a document that is added, moved or superseded changes this table in the same PR.

Counts: **68** documentation files on `main` before; **77** after (the renamed checkpoint history file is one of them). The documentation consolidation changed no product source, CI, configuration, runtime, fixtures or evidence.

## Replacement mapping

| Previous document or section | Now | How history is preserved |
|---|---|---|
| `docs/checkpoint.md` (405 lines of layered 2026-12-10..14 evidence) | Short resume point in [`docs/checkpoint.md`](../checkpoint.md); full previous content in [`docs/checkpoint-history-2026-12-14.md`](../checkpoint-history-2026-12-14.md) | Byte-identical archive in the same directory, so relative links stay valid. Use `git log -- docs/checkpoint.md` to trace the earlier revisions. |
| `AGENTS.md` (role names tied to two people, scattered reading order) | Agent-agnostic [`AGENTS.md`](../../AGENTS.md) with capability roles and a cold-start order; older names kept as aliases | In place (`git log -p AGENTS.md`). Authority, G2 critical-path and evidence rules retained. |
| `docs/governance/AGENT_PROTOCOL.md` (two fixed roles; T3-specific section inline) | [`AGENT_PROTOCOL.md`](AGENT_PROTOCOL.md) with the N = 1..6+ playbook; the T3 section preserved verbatim as a tool-specific appendix | In place. Roles, capacity, stop conditions and independent evidence are clarified. The earlier text remains in Git. |
| `docs/governance/README.md` (short link list) | Documentation map and status legend | In place. All prior links retained. |
| `docs/governance/QUALITY_GATES.md` | Same content plus the [Definition of Done](QUALITY_GATES.md#definition-of-done) | In place; appended only. |
| `README.md` | Same text plus a navigation section | In place. |
| Scattered Action and UI guidance (`studio/README.md` "Adding a comparable binding form", crate READMEs, checkpoint prose) | New [Action Factory](../architecture/ACTION_FACTORY.md), [Studio UI](../architecture/STUDIO_UI.md) and [recipes](../guides/ACTION_RECIPES.md) link to them; the originals stay authoritative for their procedures | Nothing removed. |

No document was deleted. No audit, evidence file, ADR or normative contract was moved or altered.

## Inventory

### Entrypoints and governance

| Path | Class | Role and notes |
|---|---|---|
| [`AGENTS.md`](../../AGENTS.md) | CURRENT | Agent-agnostic entrypoint: authority, cold start, non-negotiable rules. Rewritten in this consolidation; earlier role names kept as aliases. |
| [`README.md`](../../README.md) | CURRENT | Project overview and navigation. |
| [`CONTRIBUTING.md`](../../CONTRIBUTING.md) | CURRENT | Contribution rules; unchanged. |
| [`SECURITY.md`](../../SECURITY.md) | CURRENT | Vulnerability reporting; unchanged. |
| [`LICENSE`](../../LICENSE) | CURRENT | Apache-2.0 text; legal, unchanged. |
| [`NOTICE`](../../NOTICE) | CURRENT | Project notice; legal, unchanged. |
| [`docs/checkpoint.md`](../checkpoint.md) | CURRENT | Short resume point, rewritten; verify against live main. |
| [`docs/checkpoint-history-2026-12-14.md`](../checkpoint-history-2026-12-14.md) | SUPERSEDED (kept as HISTORICAL) | Byte-identical copy of the previous 405-line checkpoint. Holds all detailed evidence through Preview 9. |
| [`docs/governance/README.md`](README.md) | CURRENT | Documentation map and status legend. |
| [`docs/governance/DOC_INVENTORY.md`](DOC_INVENTORY.md) | CURRENT | This inventory. |
| [`docs/governance/PRODUCT.md`](PRODUCT.md) | CURRENT | Scope summary; original PRODUCT_FREEZE remains authoritative. |
| [`docs/governance/PRINCIPLES.md`](PRINCIPLES.md) | CURRENT | Engineering invariants. |
| [`docs/governance/ROADMAP.md`](ROADMAP.md) | CURRENT | G0–G7 outcome gates (not status). |
| [`docs/governance/QUALITY_GATES.md`](QUALITY_GATES.md) | CURRENT | Evidence rules and performance targets; now also the Definition of Done. |
| [`docs/governance/AGENT_PROTOCOL.md`](AGENT_PROTOCOL.md) | CURRENT | Agent-agnostic collaboration protocol with the N=1..6+ playbook. The T3 section is preserved as a tool-specific appendix. |
| [`docs/governance/CI_CD.md`](CI_CD.md) | CURRENT | CI/CD foundation runbook; workflow table updated 2026-12-23 for the CI V2 gate. |
| [`ci/v2/README.md`](../../ci/v2/README.md) | CURRENT | CI V2 shadow qualification, evidence and cutover criteria. |
| [`docs/governance/R31_REFERENCE.md`](R31_REFERENCE.md) | CURRENT | R3.1 staged reference intake and task routing. |

### Architecture, guides, operations and decisions

| Path | Class | Role and notes |
|---|---|---|
| [`docs/decisions/README.md`](../decisions/README.md) | CURRENT | ADR index. |
| [`docs/decisions/ADR-TEMPLATE.md`](../decisions/ADR-TEMPLATE.md) | CURRENT | ADR template; unchanged. |
| [`docs/decisions/G2-FOUNDATION.md`](../decisions/G2-FOUNDATION.md) | CURRENT | Accepted ADRs G2-A, B, B.1, C; unchanged. |
| [`docs/architecture/ARCHITECTURE.md`](../architecture/ARCHITECTURE.md) | CURRENT | Architecture V2.1 map, crate dependency graph, Studio module map, boundaries, PROPOSED direction. |
| [`docs/architecture/ACTION_FACTORY.md`](../architecture/ACTION_FACTORY.md) | CURRENT | Action Factory SDK contract, real consumers, PROPOSED V2.1 additions. |
| [`docs/architecture/FORM_CONTROLS.md`](../architecture/FORM_CONTROLS.md) | PROPOSED | Exact input control inventory and admission sources. |
| [`docs/architecture/STUDIO_UI.md`](../architecture/STUDIO_UI.md) | CURRENT | UI V2.1, actual GPUI Kit and Lensweft reuse and pins; future adoption marked PROPOSED. |
| [`docs/architecture/UX_REDESIGN.md`](../architecture/UX_REDESIGN.md) | PROPOSED | Verdict for every Studio screen, main journeys, ranked functions and work packages. Nothing in it is built or accepted. |
| [`docs/guides/ACTION_RECIPES.md`](../guides/ACTION_RECIPES.md) | CURRENT | Action development recipes. |
| [`docs/guides/BUILD_TEST.md`](../guides/BUILD_TEST.md) | CURRENT | Build, test and integration guide for contributors. |
| [`docs/operations/RECOVERY.md`](../operations/RECOVERY.md) | CURRENT | Disaster recovery, cold-start checklist and the public-source read-only drill. |
| [`docs/operations/QUEUE_FORMAT5.md`](../operations/QUEUE_FORMAT5.md) | PROPOSED | Queue Format 5 (F4 candidate) deployment, migration and rollback contract; not merged or activated. |

### Audits and hash-pinned evidence

| Path | Class | Role and notes |
|---|---|---|
| [`docs/audits/AUDIT-TEMPLATE.md`](../audits/AUDIT-TEMPLATE.md) | CURRENT | Audit template; unchanged. |
| [`docs/audits/2026-12-11-ci-baseline.md`](../audits/2026-12-11-ci-baseline.md) | HISTORICAL | CI baseline and increment A rationale. Cited by CI/CD runbook. |
| [`docs/audits/2026-12-11-ci-impact-gate.md`](../audits/2026-12-11-ci-impact-gate.md) | HISTORICAL | Impact plan and shadow gate evidence (increment B). |
| [`docs/audits/2026-12-11-ci-cutover-plan.md`](../audits/2026-12-11-ci-cutover-plan.md) | HISTORICAL | Cutover plan (increment D); executed, kept for rollback order. |
| [`docs/audits/2026-12-11-g2-foreground.md`](../audits/2026-12-11-g2-foreground.md) | HISTORICAL | G2 foreground refusal on Windows 11 (negative evidence; preserved). |
| [`docs/audits/2026-12-11-g2-reconciliation.md`](../audits/2026-12-11-g2-reconciliation.md) | HISTORICAL | G2 integration evidence reconciliation. |
| [`docs/audits/2026-12-11-g2-stop.md`](../audits/2026-12-11-g2-stop.md) | HISTORICAL | Independent stop hosted evidence. |
| [`docs/audits/2026-12-11-g2-uia-diagnostics.md`](../audits/2026-12-11-g2-uia-diagnostics.md) | HISTORICAL | Independent Windows 11 UIA failure (negative evidence; preserved). |
| [`docs/audits/2026-12-11-g2-window-reproduction.md`](../audits/2026-12-11-g2-window-reproduction.md) | HISTORICAL | Schema-3 timing evidence and reproduction slice. |
| [`docs/audits/2026-12-11-t3-orchestration.md`](../audits/2026-12-11-t3-orchestration.md) | HISTORICAL | Orchestration execution audit for one tool. |
| [`docs/audits/2026-12-16-modular-ci-acceleration.md`](../audits/2026-12-16-modular-ci-acceleration.md) | HISTORICAL | Studio GPUI test cache and offline timing evidence (PR 170). |
| [`docs/audits/evidence/`](../audits/evidence) | HISTORICAL | Hash-pinned hosted-native logs (3 runs, 50 files). Immutable; never edit. |

### Crates

| Path | Class | Role and notes |
|---|---|---|
| [`crates/lensweft-catalog/README.md`](../../crates/lensweft-catalog/README.md) | CURRENT | Catalog crate contract and regeneration; records the date-boundary Owner decision. |
| [`crates/lensweft-journal/README.md`](../../crates/lensweft-journal/README.md) | CURRENT | Durable recovery spike commands. |
| [`crates/lensweft-queue/README.md`](../../crates/lensweft-queue/README.md) | CURRENT | Restore quarantine guard. |
| [`crates/lensweft-queue/OBSERVATION.md`](../../crates/lensweft-queue/OBSERVATION.md) | CURRENT | Read-model boundary for a trusted host. |
| [`crates/lensweft-reconciliation/README.md`](../../crates/lensweft-reconciliation/README.md) | CURRENT | Invoice reconciliation projection. |
| [`crates/lensweft-reconciliation/examples/b01/README.md`](../../crates/lensweft-reconciliation/examples/b01/README.md) | CURRENT | Supplemental B01 HR preflight example. |
| [`crates/lensweft-runtime/README.md`](../../crates/lensweft-runtime/README.md) | CURRENT | Runtime overview. |
| [`crates/lensweft-runtime/ACTION_MATRIX.md`](../../crates/lensweft-runtime/ACTION_MATRIX.md) | CURRENT | Action evidence matrix; reproduces catalog, authoring and portable-adapter probes separately. |
| [`crates/lensweft-runtime/PORTABLE_TEXT.md`](../../crates/lensweft-runtime/PORTABLE_TEXT.md) | CURRENT | Bounded portable Text, JSON and Split adapters. |
| [`crates/lensweft-runtime/PORTABLE_BUSINESS.md`](../../crates/lensweft-runtime/PORTABLE_BUSINESS.md) | CURRENT | Isolated business exceptions adapter. |
| [`crates/lensweft-runtime/TABLES.md`](../../crates/lensweft-runtime/TABLES.md) | CURRENT | Text table projection. |
| [`crates/lensweft-runtime/examples/draft_preview/README.md`](../../crates/lensweft-runtime/examples/draft_preview/README.md) | CURRENT | Draft preview example. |

### Studio

| Path | Class | Role and notes |
|---|---|---|
| [`studio/README.md`](../../studio/README.md) | CURRENT | Studio build, preview procedures and samples. Lags the newest merges (typed destinations); not edited here because open PRs touch it. |
| [`studio/BRAND.md`](../../studio/BRAND.md) | CURRENT | Logo, program icon and where the drawings come from. |
| [`studio/kit/README.md`](../../studio/kit/README.md) | CURRENT | GPUI Kit pin, preparation and inspection/authoring fixtures. |
| [`studio/kit/license.patch`](../../studio/kit/license.patch) | CURRENT | Kit license patch (legal/provenance data). |
| [`studio/GPUI-LICENSE-APACHE`](../../studio/GPUI-LICENSE-APACHE) | CURRENT | GPUI Apache-2.0 text. |
| [`studio/docs/command-routing.md`](../../studio/docs/command-routing.md) | CURRENT | Shared command routes. |
| [`studio/docs/invoice-exceptions.md`](../../studio/docs/invoice-exceptions.md) | CURRENT | Invoice demo filtering and notes. |
| [`studio/docs/structural-linux/README.md`](../../studio/docs/structural-linux/README.md) | CURRENT | Structural editing procedure on Linux. |

### QA, test lab, reliability and tooling

| Path | Class | Role and notes |
|---|---|---|
| [`qa/steward/README.md`](../../qa/steward/README.md) | CURRENT | Independent QA companion index. |
| [`qa/steward/BUSINESS.md`](../../qa/steward/BUSINESS.md) | CURRENT | Business scenario library and fixtures. |
| [`qa/steward/PERFORMANCE.md`](../../qa/steward/PERFORMANCE.md) | CURRENT | Performance lab method; first native baseline pending. |
| [`qa/steward/WINDOWS11.md`](../../qa/steward/WINDOWS11.md) | CURRENT | Native Windows 11 operator acceptance pack (NOT TESTED). |
| [`qa/steward/EVIDENCE.md`](../../qa/steward/EVIDENCE.md) | HISTORICAL | Companion validation dated 2026-12-10. |
| [`qa/steward/REPORT_TEMPLATE.md`](../../qa/steward/REPORT_TEMPLATE.md) | CURRENT | Native QA report template. |
| [`qa/xlsx-proof/README.md`](../../qa/xlsx-proof/README.md) | CURRENT | B02 synthetic XLSX proof (I0 only). |
| [`qa/f4-qualification/README.md`](../../qa/f4-qualification/README.md) | PROPOSED | F4 / PR #88 Format 5 qualification harness and Docker procedure. |
| [`reliability/reference/README.md`](../../reliability/reference/README.md) | CURRENT | Pointer to the portable executable reliability specification. |
| [`test-lab/native-uia/README.md`](../../test-lab/native-uia/README.md) | CURRENT | Native UIA recovery lab; hosted Windows Server evidence only. |
| [`test-lab/readback-trace/README.md`](../../test-lab/readback-trace/README.md) | CURRENT | Offline readback QA; native BLOCKED. |
| [`test-lab/csv-read/README.md`](../../test-lab/csv-read/README.md) | CURRENT | CSV read and binding proof. |
| [`test-lab/b06-read/README.md`](../../test-lab/b06-read/README.md) | CURRENT | B06 read-only snapshot proof. |
| [`test-lab/log-trace/README.md`](../../test-lab/log-trace/README.md) | CURRENT | Single-node run trace proof. |
| [`test-lab/windows/STUDIO.md`](../../test-lab/windows/STUDIO.md) | CURRENT | Interactive Windows 11 Studio lab procedure (NOT TESTED). |
| [`test-lab/windows/STUDIO-SAVE-AS.md`](../../test-lab/windows/STUDIO-SAVE-AS.md) | CURRENT | Save As to an occupied destination procedure (NOT TESTED). |
| [`test-lab/windows/DURABLE_FIXTURE.md`](../../test-lab/windows/DURABLE_FIXTURE.md) | CURRENT | Durable WinForms target for native acceptance. |
| [`devtools/README.md`](../../devtools/README.md) | CURRENT | Optional developer toolchain (not in CI). |
| [`devtools/THIRD_PARTY.md`](../../devtools/THIRD_PARTY.md) | CURRENT | Third-party provenance for devtools. |
| [`devtools/VERIFICATION.md`](../../devtools/VERIFICATION.md) | HISTORICAL | Developer-toolchain integration evidence at one base revision. |

## PROPOSED content inside current documents

No standalone document is PROPOSED. Prospective direction lives in clearly labeled sections: [Architecture: target direction](../architecture/ARCHITECTURE.md#target-direction-proposed), [Action Factory: proposed V2.1 additions](../architecture/ACTION_FACTORY.md#proposed-v21-contract-additions) and [Studio UI: V2.1 direction](../architecture/STUDIO_UI.md#proposed-v21-ui-direction). The ADR index lists [candidates that need an ADR](../decisions/README.md#candidates-that-need-an-adr-before-implementation).

## Conflicting or duplicate contracts found

| Finding | Resolution |
|---|---|
| The checkpoint mixed a resume point with dated historical evidence (405 lines). It already cited #118 but omitted later merges through #171, so a cold reader would take a stale SHA as current. | Short checkpoint refreshed against live `main`; history preserved. |
| `AGENTS.md`, `AGENT_PROTOCOL.md` and the checkpoint each restated roles and the start order. | `AGENTS.md` owns authority, cold start and never-bend rules; the protocol owns allocation, playbook and handoff; the checkpoint owns state only. |
| "Astra" and "Steward" appeared as if fixed people or seats. | Roles by capability; the names are noted as historical aliases. |
| The counts "152 actions" appear as capability in places. | The architecture map separates descriptor counts from backend coverage. |
| Toolchain: root Rust 1.99.1 versus Studio 1.100.0 is easy to confuse. | Stated once in the architecture map and build guide; both match the two `rust-toolchain.toml` files. |
| The Studio "adding a comparable binding form" procedure and the Factory routing were documented separately and could not be found together. | [Action recipes](../guides/ACTION_RECIPES.md) sequences them and defers to the Studio README for procedure details. |

## Findings not fixed here (outside the permitted scope)

- `studio/README.md` lags the newest merges (typed destinations, Single input modes). Open PRs touch that file; update it after they land.
- `ci/impact_rules.json` allowlists `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `docs/checkpoint.md` and `docs/audits/*.md` as prose, so the new documentation paths select the full CI set. Widening is the safe direction; narrowing is a CI policy change that was out of scope.
