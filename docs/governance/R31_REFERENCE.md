# R3.1 staged reference intake

Owner-approved distribution: `Lensweft_R3.1_Final_Master_Kit.zip`, SHA-256
`718cc3d8deba20e82950754bdb95eaf21899d59e0c97f8750301d4622d128cc3`.
Verified original R3: `Lensweft_Final_Production_Starter_Kit_R3.zip`, SHA-256
`7cf6a39fba449d1e3649fe24f39b2a82c8c58dc815078e8f5ee94e8a49a2a512`.

## Recovery location and validation

Private engineering workspace: `$HOME/.t3/references/lensweft/R3.1/` (outside the repository).
Both distributions are retained there; the unchanged master is extracted under
`extracted/Lensweft_R3.1_Final_Master/`. `INTAKE.json` records verification.
Do not commit archives, complete extracted content, research or private intake records.
If moved to another machine, recover these exact distributions by hash and update
this location pointer; do not reconstruct requirements from chat or a mockup.

Intake on Linux aarch64: master SHA-256 PASS; ZIP CRC/path/symlink/duplicate/size
prechecks PASS (260 entries, 19,673,097 expanded bytes). Private root mode 0700;
archive copies mode 0600. From the extracted master root,
`python3 tools/validate_master.py` exited 0: original R3 hash/source paths,
212 mapped source files, 259 manifest files, action metadata, task routes and
reference vectors PASS. This validates the distribution, not product/native gates.
Original R3 is preserved both embedded and as a separate archive copy.

## Authority and bounded routing

Owner-approved scope and original R3 `PRODUCT_FREEZE.md` remain authoritative.
Original R2 controls execution, reliability, security, persistence and action
contracts; original R3 UX supersedes historical screens. Accepted ADRs operate
within these boundaries. R3.1 is the consolidated staged reference, not a replacement
freeze, permission for dependencies or a new gate. Existing AGENTS, protocol,
engineering ownership and independent Steward/QA process remain in force.

Read `START_HERE.md` then `ASTRA_HANDOFF.md` once. For each task, select only the
relevant route in `PRODUCT_KNOWLEDGE_INDEX.md` / `00-entrypoint/topics.json`,
then consult `00-entrypoint/REUSE_MAP.md` and `00-entrypoint/DECISIONS.md`.
Original paths resolve within `baseline/Lensweft_Final_Production_Starter_Kit_R3.zip`.
Do not load the full kit into workers or import prototypes as production code.

- BASELINE / INVARIANT: retain existing contracts; definitions do not prove implementation.
- REFINEMENT: adopt at its engineering gate after relevant source/UX review and evidence;
  no implied schema, dependency or scope change.
- PROPOSAL: requires approval; do not implement from the reference alone.
- FUTURE: research only; no AI/MCP runtime, remote robot sessions or provider dependency.

G2 route: `01-foundation/GUARDRAILS.md`, relevant `RUNTIME_AND_SAFETY.md` /
`LIFECYCLE.md`, then exact original safety/storage contracts. Reuse journal,
queue, wait and native lab; no second runtime or registry. D12 and D16 preserve
unknown-effect reconciliation, one deadline, foreground guards and independent stop.
G3 route: `04-design/FINAL_DESIGN_CONTRACT.md`, `04-design/SURFACE_MAP.md`,
matching original R3 UX references/acceptance, and existing issues #2/#13.
D06/D08/D10/D14/D19/D21 remain deferred proposals/research, not assigned work.
Exclude `09-traceability/superseded/` and `input-manifests/` from ordinary routing.

## Bounded compatibility findings

SATISFIED at contract level: queue/journal/wait ownership, durable intent, fencing,
unknown-effect handling and native diagnostic refusal align with the relevant
foundation invariants. Existing proofs remain revision/environment bounded.
PASS, bounded: [PR #32](https://github.com/aa1skillz/lensweft/pull/32) adds actual
SQLite page-exhaustion proof at Save boundaries using existing verifier/ledger APIs,
without filling the host filesystem. It complements the deferred-FK regression.
GAP: filesystem ENOSPC, COMMIT/fsync faults and power loss remain unproven.
End-to-end restore, package import and production containment remain incomplete;
this test-only slice does not claim to deliver them. See the checkpoint for evidence.
FAIL (reported): schema-3 independent Windows 11 one-item QA; see checkpoint and
issue #1 for bounded evidence and missing diagnostics. Hosted CI does not substitute.
DEFERRED: G3 refinements and all proposals/future features outside this task.
No normative conflict found in the G2 sources read; no full-kit architecture audit claimed.

Provenance discrepancy: the reuse map's historical closing paragraph says original
R3 is not bundled and #28 native retest is untested. The verified embedded archive,
START_HERE and current owner-supplied bounded QA record supersede those factual
snapshot statements. Preserve the kit unchanged; do not treat stale status prose
as a new requirement. Current state and next proof belong in the checkpoint.
