# Architecture decision records

Accepted ADRs govern implementation within the approved scope: the original R3 PRODUCT_FREEZE (scope), R2 (domain, execution, reliability, security, persistence) and R3 (UX). An ADR never widens scope. Use [ADR-TEMPLATE.md](ADR-TEMPLATE.md) for a new one. An ADR stays **Proposed** until the appropriate authority accepts it; an implementation PR must not treat a proposal as accepted.

Do not invent decisions to fill this index. If a boundary below changes, write an ADR first (or an Owner decision recorded in the PR), then change the code.

## Index

| ID | Title | Status | Source |
|---|---|---|---|
| G2-A | Native effect admission and recovery | **Accepted** 2026-12-11 | [G2-FOUNDATION.md §A](G2-FOUNDATION.md#a-native-effect-admission-and-recovery) |
| G2-B | Stable submission identity | **Accepted** 2026-12-11 | [§B](G2-FOUNDATION.md#b-stable-submission-identity) |
| G2-B.1 | Durable business batch reservation | **Accepted** policy, 2026-12-12 | [§B.1](G2-FOUNDATION.md#b1-durable-business-batch-reservation) |
| G2-C | Ordered recovery and one successor | **Accepted** 2026-12-11 | [§C](G2-FOUNDATION.md#c-ordered-recovery-and-one-successor) |
| — | Partial evidence and durability (limits that stay open) | Part of the accepted record | [G2-FOUNDATION.md](G2-FOUNDATION.md#partial-evidence-and-durability) |

Accepting G2-A to G2-C leaves **G2 open**: the interactive Windows 11 session needs separate Owner approval and no gate is certified by these records.

## Owner decisions recorded outside this folder

These are in force but live next to the artifact they govern. They are not ADRs; they are listed so they are not lost.

| Decision | Where recorded |
|---|---|
| The two `date.boundary@1.which` choices (`start_of_month`, `end_of_month`) added to the generated catalog snapshot; other choice vocabularies stay unconfirmed | [catalog README](../../crates/lensweft-catalog/README.md) |
| Original R3 PRODUCT_FREEZE, R2 and R3 precedence; R3.1 as a staged reference, not a replacement freeze | [R3.1 reference](../governance/R31_REFERENCE.md), [governance index](../governance/README.md) |
| CI/CD foundation increments A–F and cutover | [CI/CD runbook](../governance/CI_CD.md) and its cited audits |

## Candidates that need an ADR before implementation

Listed so they are not started by implication. None is accepted.

- An Action extension ABI or metadata-driven execution (explicitly deferred; needs an isolated security and compatibility review).
- A new Action definition outside the 152 preserved by the freeze (a scope change; Owner decision first).
- Any change to the descriptor wire format, binding modes or the catalog regeneration inputs.
- A release workflow, signing, publication or SBOM generator choice (Owner-controlled).
