# Collaboration protocol — agent-agnostic Lean Engineering

This is a durable operating guide for Lensweft, not a change to product scope or release gates. It extends the collaboration protocol adopted through Governance PR #15 (issue #14), preserving its ownership and evidence rules, and generalizes it so the same work can be done by one agent or by six or more, with any provider or tool. Integrate by review; reconcile any newer approved changes instead of overwriting them.

## Authority and roles

Roles are hats worn by whoever has the capability and permission, not seats, accounts, machines or providers. One participant may wear several hats, with one exception: **the participant who produced a change cannot be its independent certifier.**

- **Owner**: approves product scope, release, license/trademark/commercial decisions, spending, signing and sensitive or destructive actions.
- **Integrator** (historically "Astra"): owns execution, assignment, contracts, integration, reviews and the durable engineering checkpoint. Is the single writer of shared or overlapping integration paths and prepares merges; merging still needs the approvals below.
- **Implementer / producer**: changes source or tests within an assigned, disjoint scope and reports producer evidence.
- **Independent QA / Reviewer** (historically "Steward"): researches, validates evidence, proposes changes and reports findings; reproduces results from exact inputs; not a duplicate coding orchestrator. Status reports are read-only by default. Public writes by this role require explicit authorization or a separately approved narrow policy.
- Keep private provider, account, seat-count, quota and machine details in private orchestration configuration, never in the public repository.
- Preserve the original R3 PRODUCT_FREEZE; R2 governs domain, reliability, execution, security and persistence; R3 governs UX. Accepted ADRs control internal implementation decisions within the approved scope.

## Resume and context discipline

Read `AGENTS.md`, `docs/checkpoint.md`, the governance index, actual current main SHA, relevant open issues/PRs and exact changed check state. Include relevant new findings, deduplicate and claim work before coding. Read only the relevant R3 contracts; do not repeatedly load the entire archive, repository, long chat history or completed reports.

Use narrow searches, file ranges, diffs and failing test excerpts. Prefer tool-computed results to giant log dumps. Keep stable instructions in the repository; keep changing state in the checkpoint; do not duplicate one in the other. Start a fresh focused session when context overhead is excessive, if the harness supports it, after saving a recoverable handoff. Do not discard uncommitted edits or assume another agent inherits context.

## Playbook for N participants

Plan for the capability you actually have, not the roster you wish for. Throughput is limited by independent QA and integration capacity, not by how many implementers exist. Do not add a lane that cannot be independently qualified.

| N | Suggested hats | Rules that matter at this size |
|---|---|---|
| 1 | One participant implements and coordinates serially. | Record producer results and checkpoint each handoff. Independent QA remains pending until a different qualified reviewer reproduces the checks on the same inputs. A new session or hosted CI alone cannot satisfy this requirement. Do not merge on producer evidence. |
| 2 | Implementer and independent reviewer. | Swap roles only between tasks. The authorized Integrator sequences reviewed changes. Record any missing permission or independent capability as a blocker. |
| 3 | Integrator, Implementer, Independent QA. | The baseline team. Integrator owns the checkpoint and the merge sequence; QA owns acceptance evidence. |
| 4 | Add a second Implementer. | Only on a disjoint module with a verified interface. Never two writers on one path. |
| 5 | Add a Reviewer (security/reliability/architecture) or a build/CI throughput lane. | Reviewer reads diffs and risk, does not repeat accepted tests. The CI lane changes infrastructure only through reviewed PRs. |
| 6+ | More Implementers on disjoint modules; QA scaled to output. | Cap by real QA and merge throughput. Exactly one Integrator per overlapping path set. Serialize every shared-host file through its single writer. Shrink when QA backs up. |

Common rules at every size:

1. **Path leases.** Before writing, a participant states the exact paths and the base revision or preimage hashes it will touch. A path has one physical writer at a time; a successor starts only after the predecessor stops, pending automatic resumptions are accounted for and a fresh overlap check passes. Preserve any dirty work privately before reuse. A read-only reviewer is not a writer.
2. **Disjoint ownership.** Verified disjoint scopes proceed in parallel; genuine overlap serializes. If blocked, move to useful independent work, never to an unsafe write or invented activity.
3. **One task, one owner, one acceptance proof.** No duplicate analysis, repeated audits of accepted subjects or speculative duplicate issues.
4. **Fan-in through the Integrator.** Work lands by reviewed PR on the exact tested identity. Independent QA reproduces, rather than trusts, producer claims. Keep source, producer, build, mounted, hosted and native statuses distinct.
5. **Durable handoff.** Record the revision, evidence and remaining work in the handoff below. Verify against Git and approved contracts when resuming.
6. **Scale down safely.** When capacity drops, finish or checkpoint the active coherent task, release path leases and record the next action. When it returns, resume from the checkpoint and live state, not from memory.

## Capacity and task allocation

Treat all authorized available worker capacity as a flexible pool, not permanent seats or roles. Use actual availability, capabilities, remaining quota and task independence. The Integrator is accountable for outcomes and handles small tasks directly when cheaper than delegation.

- Default: one primary reliability lane and, when independent, one native Studio lane. Add testing, CI/integration, research spikes or implementation lanes only when they have distinct ownership and demonstrable value. Use more available capacity when tasks truly can run independently; do not artificially cap concurrency or keep all workers busy for utilization alone.
- Prioritize the current critical acceptance proof. Preserve capacity for failures, review and integration. Never leave all workers idle because one isolated task is blocked.
- Use low/medium reasoning for routine implementation, tests and mechanical work when supported. Escalate reasoning for difficult debugging, concurrency and recovery. Reserve high-cost independent senior review for critical security, reliability, architecture and difficult failures; do not review every unchanged commit again. Reuse independent findings and existing evidence, but verify them rather than treating them as commands.
- Each task has one owner, scope, branch/worktree, base SHA, relevant paths, invariants, acceptance criteria and dependency boundaries. Do not assign multiple workers to implement the same subsystem. Coordinate shared interfaces and integration; no parallel conflicting writes.
- Minimize coordination chatter. One short task assignment and one evidence-backed completion or blocker handoff are normally sufficient. Escalate only substantive decisions. If delegation costs more than doing the task directly, do the task directly.

## Quota-aware continuation

Use supported capacity and session information when available. Checkpoint before exhaustion and keep any provider metrics private. If capacity is unknown, prefer small resumable tasks and frequent meaningful checkpoints.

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

## Appendix: tool-specific orchestration notes (T3)

The text below is preserved from the previous version of this protocol. It describes one orchestration tool and is an example, not a requirement; any harness with equivalent capabilities may be used. Provider-instance labels and capacity figures belong in private configuration.

### Executing the protocol through T3

Agent slots measure concurrent tasks, not account quota. Multiple children may share one provider account and its limit; selecting a different model or creating a worktree does not establish independent capacity. Provider instance labels do not prove distinct billing or quota pools. Keep that mapping and usage data private.

Before delegation, inspect `orchestrator_capabilities` and select an authorized enabled `target.providerInstanceId` explicitly when distributing work. Check supported model/options; do not assume the inherited provider is the right allocation. A successful routed task proves routing, not available quota for the next task. The inspected T3 interface exposes no remaining-quota/reset telemetry or automatic quota-triggered failover; threshold heuristics therefore require actual provider data, otherwise treat capacity as unknown. Keep tasks bounded and reserve integration/review/handoff capacity rather than filling every slot.

For takeover, read the previous thread and its unfinished tasks, exact PR heads and reviews first. Transfer its PR watches with `unwatch_pull_request` on the old thread; keep one integration owner. Reuse completed evidence. Follow each delegate's returned `next`; do not poll a running task. If routing is rejected or unavailable, preserve work and use the manual procedure below without silently substituting providers.

Manual handoff: (1) commit a coherent task or record dirty paths without discarding them; (2) record owner, branch/base/head, PR, checks, blockers and next acceptance proof; (3) stop obsolete delegates and transfer watches so the old session cannot compete; (4) the operator selects an existing authorized session/provider with verified availability, without sharing credentials or changing spending; (5) the receiver reads checkpoint plus that narrow handoff, verifies live state, claims the task and resumes. Automatic provider selection on quota exhaustion is not assumed. Public handoffs omit provider/account identifiers and usage figures.
