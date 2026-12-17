# Lensweft governance and documentation map

This layer summarizes the agreed R3 freeze and operating model and is the entry to every other document. It does not replace normative contracts or certify any gate. Adopted through PR #15 for issue #14; reorganized by the documentation consolidation recorded in [DOC_INVENTORY](DOC_INVENTORY.md).

Source archive: `Lensweft_Final_Production_Starter_Kit_R3.zip`, SHA-256 `7cf6a39fba449d1e3649fe24f39b2a82c8c58dc815078e8f5ee94e8a49a2a512`. R2 reliability/domain and R3 UX precedence. Keep the complete archive separately; promote reviewed excerpts as needed. The owner-approved freeze remains authoritative.

Owner-approved R3.1 staged intake, verified hashes, private recovery location and bounded task routing: [R3.1 reference](R31_REFERENCE.md). Original scope and existing governance remain authoritative.

## Start here

1. [AGENTS.md](../../AGENTS.md): the entrypoint, cold-start order and rules that never bend.
2. [Engineering checkpoint](../checkpoint.md): resume point; verify against live `main`.
3. The documents for your task, from the map below.

## Documentation map

| Need | Read |
|---|---|
| Scope, principles, gates | [Product](PRODUCT.md), [Principles](PRINCIPLES.md), [Roadmap](ROADMAP.md) |
| What "done" means; evidence levels | [Quality gates and Definition of Done](QUALITY_GATES.md) |
| How agents and people collaborate, N = 1 to 6+ | [Agent protocol and playbook](AGENT_PROTOCOL.md) |
| Architecture V2.1, crates, Studio modules, dependency map | [Architecture](../architecture/ARCHITECTURE.md) |
| Action Factory SDK contract and real consumers | [Action Factory](../architecture/ACTION_FACTORY.md) |
| UI V2.1; GPUI Kit, HeroGPUI and Lensweft reuse | [Studio UI](../architecture/STUDIO_UI.md) |
| Building an Action or a form | [Action recipes](../guides/ACTION_RECIPES.md) |
| Build, test, CI and integration | [Build and test](../guides/BUILD_TEST.md), [CI/CD runbook](CI_CD.md) |
| Recovery, cold start, public-source drill | [Recovery](../operations/RECOVERY.md) |
| Decisions | [ADR index](../decisions/README.md), [ADR template](../decisions/ADR-TEMPLATE.md), [G2 foundation](../decisions/G2-FOUNDATION.md) |
| R3.1 reference routing | [R3.1 reference](R31_REFERENCE.md) |
| Which document is current, proposed, superseded or historical | [Documentation inventory](DOC_INVENTORY.md) |
| Audit evidence | [Audit template](../audits/AUDIT-TEMPLATE.md) and the dated audits listed in the inventory |
| Live work | [Open issues](https://github.com/aa1skillz/lensweft/issues?q=is%3Aissue+is%3Aopen), [open PRs](https://github.com/aa1skillz/lensweft/pulls), [Actions](https://github.com/aa1skillz/lensweft/actions). #1 is native recovery; #2 native editor; #13 R3 design conformance; #14 governance adoption. |

Component procedures stay beside their code: [catalog](../../crates/lensweft-catalog/README.md), [runtime](../../crates/lensweft-runtime/README.md), [queue](../../crates/lensweft-queue/README.md), [journal](../../crates/lensweft-journal/README.md), [reconciliation](../../crates/lensweft-reconciliation/README.md), [Studio](../../studio/README.md), [test lab](../../test-lab/native-uia/README.md), [QA companion](../../qa/steward/README.md), [developer toolchain](../../devtools/README.md).

## Status legend

Documents and sections carry one of these classes in the [inventory](DOC_INVENTORY.md). Capability statements in architecture documents use the second set.

| Document class | Meaning |
|---|---|
| CURRENT | True for `main` at the stated SHA, or a standing procedure. Update it when behavior changes. |
| PROPOSED | Target direction awaiting review, ADR or acceptance. Never an implemented-capability claim. |
| SUPERSEDED | Replaced by another document; kept only with a pointer to its replacement. |
| HISTORICAL | A dated record or evidence snapshot. Immutable; not instructions. Negative and RED evidence is never removed. |

| Capability label | Meaning |
|---|---|
| MAIN | Present in this repository at the stated SHA. |
| PRIVATE SOURCE | Unmerged private candidate; not in this repository, not built or accepted here. Never cited as a capability. |
| PROPOSED | Design direction, not implemented. |

## Rules for this layer

Never duplicate live state in static governance documents. Update the checkpoint at integration boundaries and link existing records. Update the inventory when a document is added, moved or superseded. Keep all public data synthetic or redacted. No policy change by implication.
