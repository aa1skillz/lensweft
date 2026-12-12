# G2 foundation decisions

Status: Accepted by Cris on 2026-12-11. Engineering owner: Astra. Related issue: #1.
Acceptance of these contracts leaves G2 open. The Windows 11 interactive session requires separate approval.

## A. Native effect admission and recovery

Commit the operation, immutable request digest, target identity, attempt and one-use grant before dispatch. All emitters must pass one authoritative admission boundary serialized with stop and epoch invalidation. Stop blocks new admission independently and within a deadline. An accepted UIA call can still commit after stop or worker death. Keep its effect unknown until old input authority is retired, the adapter independently establishes target-specific quiescence and reads trustworthy evidence of exactly one matching effect. Otherwise retain Attention and block replay. A lease expiry or consolidating stores cannot settle a queued external call.

Prove both stop/admission orders, a target commit held behind a barrier until after stop, lost acknowledgement and worker/coordinator death. Compare portable and native outcomes. A timeout preserves uncertainty. Rollback disables new native dispatch and preserves read-only recovery.

## B. Stable submission identity

Atomically bind a stable upstream submission ID to one logical operation at admission. Carry it through redelivery, restart and authorized retry. Keep business key, target identity, payload digest and per-attempt receipt distinct. Two monthly submissions for one employee may both verify. Reject a changed request under an existing identity. Correlate independent target evidence, including conflicting and legacy rows. Receipt-only filtering can conceal duplicates.

Prove two monthly effects, replay without another write, payload conflict, duplicate and uncorrelatable evidence. Legacy operations retain their original rules. Unsupported schema versions must refuse dispatch on rollback.

### B.1. Durable business batch reservation

Policy accepted 2026-12-12. In one authoritative queue store, reserve the exact tuple
`(target identity, business process, explicit business intent, explicit period)`
under the documented target contract. Keep the stable upstream submission ID
independent. Compare business keys as `exact_utf8`. Preserve leading zeros, case,
whitespace and Unicode composition. The display filename stays outside identity.
Keep the source byte digest and immutable request digest separate. Neither digest
defines the business operation.

Recheck complete history and unresolved effects under the coordinator writer
transaction. Commit the reservation, sealed membership, items and operation
mappings together. Redelivery of the same ID and request returns existing items
without another effect. Reject changed requests. Hold a different ID for an
occupied tuple for explicit review. Identical bytes can represent independent
periods or distinct legitimate intents within one period. Only a trusted business
source may distinguish those intents. Missing or ambiguous evidence and unknown
effects require reconciliation. Preview, reservation and review confer no
dispatch or retry authority. A and C still govern individual effects.

#### Portable employee fixture boundary

The opt-in [schema](../../crates/lensweft-queue/src/batch.sql) uses one local
coordinator, one authoritative database and coordinator-owned SQLite targets.
The caller pins the journal file identity, process, intent, period, source SHA-256
and complete decoded rows. It must attest their correspondence. The queue binds
`queue_id` to one ordered request of 1–1,000 distinct employee keys. The versioned
request digest covers the source digest, scope, submission, workflow, revision,
profile and exact row strings. Scope strings are supplied by the trusted caller.
There is no automatic normalization, canonical business metadata policy or split
manifest protocol. The file ID identifies the current local fixture file. It
does not establish ownership, independent business authority or continuity
across replacement, identity reuse or out-of-band restore.

Targets must be empty at first reservation. Activation checks the queue only.
For new admissions the target snapshot is read before the writer transaction
and compared against durable verification records inside it. This comparison
assumes exclusive coordinator ownership and cannot fence unrelated writers.
Unknown Saves hold new batches for that target. Same-request redelivery only
returns the original ordered IDs after checking epoch, quarantine, catalog,
file identity, immutable binding, complete membership and operation mappings.
It leaves effect certainty unchanged, including between target commit and
verification. Untracked copies and power loss require separate evidence.

A Format 4 attempt occupies its target from claim insertion under the queue
writer lock. Another queue cannot claim that target while the attempt remains
outstanding, even before prepare or after restart. Prepare rechecks occupancy.
All fixture emitters require a committed Save permit and must redeem it before
writing. A trigger records preparation on the attempt in the same transaction.
Only an intact guarded catalog, a clear preparation marker and no Save together
support an unprepared finding. Retain the attempt. Explicit abandonment
releases an unprepared attempt without success. Before final abandonment,
the coordinator may instead authorize the single successor under C.
Verify a prepared effect against matching evidence before considering
abandonment. Abandoning an unresolved prepared or spent permit permanently
retires that target for batch admission. Other targets remain independent.

Invalid scope identifiers return `InvalidBinding`. `ReviewDuplicate`,
`HoldIncomplete` and `HoldUnresolved` persist nothing. Upstream owns the
review record and may recheck admission after reconciling the evidence.
A hold gives no permission to repeat an effect.

The trusted writer enables recursive triggers and enforces append-only history
and one-way permit use. This boundary excludes arbitrary schema edits, raw file
tampering and other emitters. Writer protocol 6 requires the exact guarded
Format 4 catalog. The reservation table has no hidden row ID. A BEFORE INSERT
guard rejects reuse of either key even with nonrecursive REPLACE. Earlier
experimental Format 4 catalogs are refused, including during staged restore. Preserve them for
inspection. Never infer a clear marker or reset the version to admit them.

[Activation](../../crates/lensweft-queue/src/batch.rs) is explicit on an offline,
initialized, empty current-format queue. Format 4 fences stale writers and
invalidates the prior epoch. A populated legacy queue retains its original rules.
Do not infer a period or create a fresh store to bypass uncertain history.
For rollback, stop admission and retire emitters, then use the existing durable
`Coordinator::quarantine_restore` barrier with the compatible binary. Keep the
format, audit, attempt and resolution history for inspection and reconciliation.
The barrier blocks claims, dispatch, batch admission and retry across restart.
Older binaries must refuse the upgraded store. There is no downgrade or release
transition. This fixture enables neither CSV execution nor native dispatch.

## C. Ordered recovery and one successor

Block the affected queue by default. Authorize at most one generation-2 attempt for the same operation. The normal conditional durable transition must prove the previous grant exists and was never redeemed, fence every old emitter and bind the successor to the same target and immutable request. Every emitter must redeem before any possible effect. Spent, missing, bypassable or ambiguous authority stays in Attention. Zero observed rows, elapsed time or worker exit alone cannot authorize a retry.

**Exception for a witnessed stop before prepare (Format 4 only).** In one
`BEGIN IMMEDIATE` transaction require a current coordinator, enabled dispatch,
the exact protocol 6 catalog, complete history, a mapped quarantined generation 1
with no resolution, `prepared=0` and no Save. All emitters require the guarded
permit boundary. Only an explicit coordinator decision may record
`retry_unspent` with the same operation, actor `coordinator` and evidence
`no permit issued (prepared=0)`. Missing or contradictory evidence stays in
Attention. Never reopen abandonment or automatically schedule a successor.
An unclaimed slot with no prior permit leaves the target available subject
to other blockers. A prepared unspent predecessor keeps its fence. Claim
acquires occupancy atomically and prepare rechecks the operation, immutable
item and target. A lost unprepared generation 2 can only be abandoned.

Test stale grants, both race orders, concurrent resolvers, crash before and after successor commit, spent/no-ack, delayed writes and queue isolation. Preserve attempt history. Operator resolution may record completion backed by independent target evidence or explicit abandonment with unresolved effect. Record actor, time, operation, prior state, decision, reason and evidence. Neither resolution emits Save. Rollback disables retry transitions and preserves audit records.

## Partial evidence and durability

Preserve readable JSONL evidence and identify the damaged boundary. A valid prefix cannot rule out another write in the unreadable suffix. Verify only with sufficient independent evidence of uniqueness. Exercise incomplete UTF-8, missing newline, malformed interior records and a possible hidden duplicate. Distinguish inaccessible stores.

Treat staging sync, transactional quarantine, publication and persistence of the directory entry as separate boundaries for restore and editor save. Report publication followed by a durability error distinctly. Document each tested filesystem/platform and keep power-loss claims tied to evidence.
