# Evidence and acceptance

PASS requires exact test ID, commit, environment, command/fixture, observed result and artifact/log link. FAIL = observed failure; BLOCKED = missing prerequisite; NOT TESTED = absent evidence. Report per-test and gate separately. Linux/headless/reference/hosted Windows Server/interactive Windows 11/Office are distinct. CI build and PE metadata do not prove interactive UX or effect recovery. A PR head result does not by itself prove integration with latest main. Root cause requires evidence; record uncertainty. Use original quality/GATES.md, R2 reliability and R3 interaction/UX acceptance for normative details.

## Performance targets, not measurements

Cold launch <1s; Studio idle <150 MB; coordinator <30 MB; idle CPU <1%; 500 nodes p95 <=16.67ms; 120Hz aspirational; 2k stress; search p95 <50ms; 100k table/timeline; 8h/100 repeats. Record hardware, GPU/driver/Hz/DPI, OS/power, release config, warm/cold, memory definition, sample count/p50/p95/p99 and total process/worker costs. Baseline and investigate repeatable regression, no invented result. Original quality/PERFORMANCE.md defines method. Distinguish stop receipt-to-dispatch latch from cleanup and in-flight effects; never infer external effects were undone.

No release with missing required evidence or unresolved critical unsafe effects. Owner owns release/signing/licensing decisions. Do not use real business data or secrets in public records.

## Definition of Done

Report each applicable evidence level separately. These labels organize evidence and have no effect on the release gates. Record missing evidence and the next proof. A result at one level never transfers to another revision, environment or level.

| Level | Name | Established by | Does not establish |
|---|---|---|---|
| L1 | Source reviewed | Someone other than the author read the exact diff against the contract. | Any test result. |
| L2 | Producer PASS | The author ran the named tests at the exact revision and recorded command, environment and result. | Independent confirmation. The producer cannot certify its own work. |
| L3 | Independent QA PASS | A different qualified party reproduced the result from exact pinned inputs and recorded their own command, environment and result. | Mounted UI, hosted CI or native behavior. |
| L4 | Mounted GPUI PASS | The real Studio code path was exercised in a GPUI test (headless or interactive) at the exact revision. | Windows 11 interaction. |
| L5 | Hosted CI PASS | The tested merge commit and tree passed every applicable job including `CI V2 Qualification Evidence`. | Interactive Windows 11, Office or any gate. |
| L6 | Interactive Windows 11 | An approved isolated session on the reviewed build recorded keyboard, pointer, accessibility, IME and DPI behavior. | Office behavior. |
| L7 | Office / licensed application | Real application behavior in an approved session. | Release approval. |

Merge to `main` requires the Owner's approval where the change needs it, independent applicable acceptance, and a hosted result on the exact tested identity. No merge on stale checks, no squash or rebase that changes the tested tree, no admin override.

### Checklist for every change

- [ ] Scope, base SHA and owner stated; paths disjoint from other open work; open PRs on the same paths checked.
- [ ] The governing contract named (R2/R3/R3.1 reference, ADR, or an explicit Owner decision); no scope reduction by omission.
- [ ] Positive, negative and refusal cases tested; originals of any RED or failing result preserved and cited, never overwritten or relabeled.
- [ ] No test, deadline, retry, fixture or gate weakened to get green.
- [ ] Evidence record: exact revision, environment, command, expected and observed result, limitations, status at each applicable level (L1–L7), what is NOT TESTED.
- [ ] No claim of capability beyond the evidence: catalog membership, form authoring, backend availability, simulation and run eligibility reported separately; unmerged or unaccepted work never described as merged, built or accepted.
- [ ] Public-hygiene scan clean (synthetic or redacted evidence; no secrets, identifiers, private locations or unpublished pins).
- [ ] Documentation updated with the change: [checkpoint](../checkpoint.md), [inventory](DOC_INVENTORY.md), affected guide or contract, ADR if a boundary changed.
- [ ] Holds respected; rollback or revert path stated.

### Additional criteria by change type

- **Action or form**: directed-field identity tests, exact value preservation, one Apply = one Undo, Cancel and stale-session refusal, EN and VI strings, Factory wiring test if routed. See [recipes](../guides/ACTION_RECIPES.md).
- **Studio surface**: mounted test for the real path, focus and keyboard behavior, both locales and compact width; native accessibility, IME and DPI stay NOT TESTED until L6.
- **Runtime or reliability**: durable intent, fencing, independent verification, unknown-effect reconciliation, bounded waits and independent stop preserved ([G2 foundation](../decisions/G2-FOUNDATION.md)); portable or Linux results never stand in for native.
- **CI or tooling**: reviewed PR only; policy tests pass; selection may widen, never narrow silently; see the [CI/CD runbook](CI_CD.md).
- **Documentation**: links and anchors resolve, claims match source at the stated SHA, labels (MAIN, PRIVATE SOURCE, PROPOSED) correct, disclosure review done, only documentation paths changed.
