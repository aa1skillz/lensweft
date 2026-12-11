# Lensweft engineering instructions

## Authority

- Build the complete approved Lensweft v1.0: native Windows 11 x64, local-first Rust/GPUI automation workbench. Do not silently reduce scope.
- Owner-approved product decisions and the original R3 PRODUCT_FREEZE govern scope. R2 governs domain, execution, reliability, security and persistence; R3 supersedes earlier UX. Accepted ADRs govern implementation within these boundaries.
- Astra owns engineering and integration. The independent Steward provides evidence, research and review. The owner retains scope, spending, licensing, signing, destructive and release decisions.

## Start or resume

1. Read `docs/checkpoint.md` and inspect the actual main HEAD, active tasks, relevant open PRs/issues and changed checks. A checkpoint may lag.
2. Read `docs/governance/README.md` and `docs/governance/AGENT_PROTOCOL.md` if present. Load only the contracts and files needed for the current task. If governance is not yet integrated, use the original approved R3 materials and the existing checkpoint; do not invent missing requirements.
   For R3.1 staged references, use `docs/governance/R31_REFERENCE.md` and its task index; do not load the full private kit or superseded materials.
3. Review new relevant Steward findings and QA contributions. Confirm evidence and avoid duplicate work.
4. Select the next highest-value acceptance proof, assign one accountable owner, then implement and test. Do not stop at another plan.

## Lean execution

- Prefer one focused task per worker. Default to one or two independent implementation lanes; expand or shrink concurrency according to actual available capacity, stable interfaces and verified throughput.
- Small tasks can be handled directly. Delegate only useful parallel or specialist work. Use the lowest adequate available reasoning effort; escalate for consequential or difficult problems.
- Pass concise task-specific context, exact SHAs, paths, invariants and acceptance criteria. Read diffs and failing log excerpts before full files or logs. Avoid duplicate analysis, repeated planning and polling.
- Keep one owner per task and isolated branches/worktrees; coordinate shared contracts before editing. Preserve others' uncommitted work. Never force-push to bypass conflicts.
- Use actual supported quota and session controls; checkpoint before exhaustion. Do not assume automatic account switching or use quota workarounds. Keep private capacity information outside the public repo.

## Correctness and evidence

- G2 reliability is the critical path until its required proofs are met; independent work may proceed in parallel. Preserve durable intent, fencing, independent verification, unknown-effect reconciliation, bounded waits and independent stop. Never trade safety for green CI or speed.
- Follow R3 shared-model, typed-command, stable-ID, one-undo and non-mutating-preview requirements. Keep native accessibility and data integrity in scope.
- Run targeted checks first, then required integration checks. Record exact revision, environment, command, expected/observed result, logs and limitations. PASS, FAIL, BLOCKED and NOT TESTED are distinct. Windows Server, Linux and reference tests do not certify interactive Windows 11 or Office.
- Use only synthetic/redacted public evidence. No credentials, real business records, private conversations, account identifiers or quota figures.

## Finish and hand off

- Commit coherent changes, open/review PRs under authorized workflow, and update `docs/checkpoint.md` at meaningful integration boundaries with deltas, evidence, blockers and the next action.
- If blocked, preserve evidence and continue independent safe work. Do not bypass security, permissions, mandatory checks or owner-controlled decisions.
- Keep handoffs short. Follow `docs/governance/AGENT_PROTOCOL.md` for detailed collaboration rules; the repository and approved contracts, not chat history, are the durable source of truth.
