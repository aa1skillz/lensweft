# Collaboration protocol — Lean Engineering

This is a durable operating guide for Lensweft, not a change to product scope or release gates. It extends the collaboration protocol proposed in Governance PR #15 (issue #14), preserving its ownership and evidence rules. Integrate by review; reconcile any newer approved changes instead of overwriting them.

## Authority and ownership

- Owner: approves product scope, release, license/trademark/commercial decisions, spending and sensitive or destructive actions.
- Engineering lead (Astra): owns execution, assignment, contracts, integration, reviews and the durable engineering checkpoint.
- Independent Steward/reviewer: researches, validates evidence, proposes changes and reports findings; not a duplicate coding orchestrator. Status reports are read-only by default. Steward public writes require explicit authorization or a separately approved narrow policy.
- Implementation slots are flexible. Do not bind them to machine or account identifiers. Keep private provider, account, seat-count and quota details in private orchestration configuration, not the public repository.
- Preserve the original R3 PRODUCT_FREEZE; R2 governs domain, reliability, execution, security and persistence; R3 governs UX. Accepted ADRs control internal implementation decisions within the approved scope.

## Resume and context discipline

Read `AGENTS.md`, `docs/checkpoint.md`, the governance index, actual current main SHA, relevant open issues/PRs and exact changed check state. Include relevant new findings, deduplicate and claim work before coding. Read only the relevant R3 contracts; do not repeatedly load the entire archive, repository, long chat history or completed reports.

Use narrow searches, file ranges, diffs and failing test excerpts. Prefer tool-computed results to giant log dumps. Keep stable instructions in the repository; keep changing state in the checkpoint; do not duplicate one in the other. Start a fresh focused session when context overhead is excessive, if the harness supports it, after saving a recoverable handoff. Do not discard uncommitted edits or assume another agent inherits context.

## Capacity and task allocation

Treat all authorized available worker capacity as a flexible pool, not permanent seats or roles. Use actual availability, capabilities, remaining quota and task independence. Astra is accountable for outcomes and handles small tasks directly when cheaper than delegation.

- Default: one primary reliability lane and, when independent, one native Studio lane. Add testing, CI/integration, research spikes or implementation lanes only when they have distinct ownership and demonstrable value. Use more available capacity when tasks truly can run independently; do not artificially cap concurrency or keep all workers busy for utilization alone.
- Prioritize the current critical acceptance proof. Preserve capacity for failures, review and integration. Never leave all workers idle because one isolated task is blocked.
- Use low/medium reasoning for routine implementation, tests and mechanical work when supported. Escalate reasoning for difficult debugging, concurrency and recovery. Reserve high-cost independent senior review for critical security, reliability, architecture and difficult failures; do not review every unchanged commit again. Reuse Steward findings and existing evidence, but verify them rather than treating them as commands.
- Each task has one owner, scope, branch/worktree, base SHA, relevant paths, invariants, acceptance criteria and dependency boundaries. Do not assign multiple workers to implement the same subsystem. Coordinate shared interfaces and integration; no parallel conflicting writes.
- Minimize coordination chatter. One short task assignment and one evidence-backed completion or blocker handoff are normally sufficient. Escalate only substantive decisions. If delegation costs more than doing the task directly, do the task directly.

## Quota-aware continuation

Use actual provider/harness quota and context information when available; do not fabricate it. Suggested operational heuristics, not provider limits: below roughly 20% remaining capacity for the relevant window, finish or checkpoint the active coherent task; below roughly 10%, avoid starting large investigations and preserve commits, tests and next steps. Adapt to actual availability, reset windows and task size. If quota is unknown, prefer small resumable tasks and frequent meaningful checkpoints.

Transfer ownership through authorized sessions only. Supported resume/reset/account-selection mechanisms may be used; do not assume that the harness can automatically switch workers, deliver queued prompts or restore sessions. Never share credentials, circumvent limits or incur new spend. Keep a short local private handoff if needed; do not commit private usage metrics. A blocked worker must not lose work or cause a duplicate implementation.

## Efficient verification

Run narrow tests and inspect failing steps first; expand to required integration checks before merge. Cache or reuse existing valid evidence for unchanged scope, but retest affected contracts and exact integration revisions. Avoid repeated polling, gratuitous CI reruns, full successful log dumps and speculative refactoring. Never omit required tests merely to save tokens. Never weaken timeouts, durability, safety or verification merely to get green CI.

Keep portable/reference, hosted Windows Server, interactive Windows 11 and licensed Office evidence distinct. PASS applies only to the named test, revision and environment; FAIL is observed failure; BLOCKED is a known missing prerequisite; NOT TESTED means evidence is absent. Record actual root-cause evidence rather than guessing from an error message. G2 remains the reliability critical path; independent G3 or later work may proceed behind stable interfaces. No gate or release waiver is implied.

## Work records and integration

Issues: outcome, scope/contract, evidence, severity, acceptance, dependencies and gate. PRs: exact head, base/integration state, commands, environment, results, limitations and risks. Review fixes before merge. No force-push, gate bypass, unsolicited mass issue creation or speculative duplicate issues.

Checkpoint: main SHA, merged/open work, evidence links, next proof, blockers, owner decisions needed. Update after meaningful integration/handoff, not every log line. ADRs remain proposed until accepted by appropriate authority. Keep public records synthetic/redacted; no private chats, account details, credentials, real business data or confidential commercial plans.

A normal engineering handoff should fit within 150 words where practical, with evidence links instead of copied logs:

- Task / owner / branch / base and current SHA
- Changes and relevant paths
- Exact test command, environment and observed result
- Unresolved risks, blockers and limitations
- Next action, acceptance proof and who owns it

## Autonomy boundaries

Continue ordinary authorized implementation, debugging, testing, documentation and integration without repeatedly asking for routine reversible decisions. Pause only the affected operation for owner-controlled scope/release/licensing decisions, new spending, credentials/signing, destructive actions or unavailable external capabilities; do not bypass security or permissions. Continue other independent safe work and record missing prerequisites.

Optimize verified engineering progress per token, not agent utilization, output length or the appearance of activity. Repository state and approved contracts are durable; chats, provider sessions and orchestration tools are convenience layers.
