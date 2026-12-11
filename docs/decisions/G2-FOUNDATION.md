# G2 foundation decisions

Status: Accepted by Cris on 2026-12-11. Engineering owner: Astra. Related issue: #1.
Acceptance of these contracts leaves G2 open. The Windows 11 interactive session requires separate approval.

## A. Native effect admission and recovery

Commit the operation, immutable request digest, target identity, attempt and one-use grant before dispatch. All emitters must pass one authoritative admission boundary serialized with stop and epoch invalidation. Stop blocks new admission independently and within a deadline. An accepted UIA call can still commit after stop or worker death. Keep its effect unknown until old input authority is retired, the adapter independently establishes target-specific quiescence and reads trustworthy evidence of exactly one matching effect. Otherwise retain Attention and block replay. A lease expiry or consolidating stores cannot settle a queued external call.

Prove both stop/admission orders, a target commit held behind a barrier until after stop, lost acknowledgement and worker/coordinator death. Compare portable and native outcomes. A timeout preserves uncertainty. Rollback disables new native dispatch and preserves read-only recovery.

## B. Stable submission identity

Atomically bind a stable upstream submission ID to one logical operation at admission. Carry it through redelivery, restart and authorized retry. Keep business key, target identity, payload digest and per-attempt receipt distinct. Two monthly submissions for one employee may both verify. Reject a changed request under an existing identity. Correlate independent target evidence, including conflicting and legacy rows. Receipt-only filtering can conceal duplicates.

Prove two monthly effects, replay without another write, payload conflict, duplicate and uncorrelatable evidence. Legacy operations retain their original rules. Unsupported schema versions must refuse dispatch on rollback.

## C. Ordered recovery and one successor

Block the affected queue by default. Authorize at most one generation-2 attempt for the same operation. A conditional durable transition must prove the previous grant exists and was never redeemed, fence every old emitter and bind the successor to the same target and immutable request. Every emitter must redeem before any possible effect. Spent, missing, bypassable or ambiguous authority stays in Attention. Zero observed rows, elapsed time or worker exit alone cannot authorize a retry.

Test stale grants, both race orders, concurrent resolvers, crash before and after successor commit, spent/no-ack, delayed writes and queue isolation. Preserve attempt history. Operator resolution may record completion backed by independent target evidence or explicit abandonment with unresolved effect. Record actor, time, operation, prior state, decision, reason and evidence. Neither resolution emits Save. Rollback disables retry transitions and preserves audit records.

## Partial evidence and durability

Preserve readable JSONL evidence and identify the damaged boundary. A valid prefix cannot rule out another write in the unreadable suffix. Verify only with sufficient independent evidence of uniqueness. Exercise incomplete UTF-8, missing newline, malformed interior records and a possible hidden duplicate. Distinguish inaccessible stores.

Treat staging sync, transactional quarantine, publication and persistence of the directory entry as separate boundaries for restore and editor save. Report publication followed by a durability error distinctly. Document each tested filesystem/platform and keep power-loss claims tied to evidence.
