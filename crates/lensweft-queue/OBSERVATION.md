# Local queue observations · adapter boundary

This is an employee-queue read model for a trusted host, not a run controller.
It does not add a scheduler, dispatcher, recovery policy, UI, or new authority.
The existing [G2 decisions](../../docs/decisions/G2-FOUNDATION.md) govern
admission and recovery. R3 sources: `reliability/WORK_QUEUES.md`,
`design/reliability/WORK_QUEUE_UX.md` and `operations/SCHEDULER.md`.

## Read once, display as observed

Use the **existing** coordinator and a dedicated read-only connection to its
initialized store. Never start a new epoch to take a reading. Run this synchronous
query off the UI thread and discard out-of-order or stale responses. The caller
owns queue access, request correlation and refresh. Do not cache as authority.

`Coordinator::observe_queue` reads format, active epoch, restore barrier and
unresolved attempt in one deferred transaction. It returns no lease, epoch,
worker identifier, employee data, grant, target, profile or raw evidence.
Errors (including stale coordinator and ambiguous attempts) mean **unavailable**,
not an empty queue. Never render a raw storage error directly.

| Fact | Permitted interpretation | Not established |
| --- | --- | --- |
| No outstanding attempt | No unresolved generation returned for this queue | Queue exists, idle, all work succeeded, or worker stopped |
| BeforeDeadline | Current epoch and clock before exclusive deadline at sample | Worker connected, active, healthy, authorized or emitting |
| DeadlineReached | Current epoch reached or passed the stored deadline | Quiescence, failed effect or retry eligibility |
| OtherEpoch | Attempt from another epoch; clocks incomparable | Cancellation or authority to replay |
| needs_reconciliation | Recorded uncertainty, visible in Attention even before expiry | Terminal run state or confirmation of failure |
| restore_quarantined | Store-wide restore barrier, even without attempts | A cleared item can lift the barrier |

Timing and Attention are independent. A prior-epoch attempt can remain recorded
as processing **before** quarantine; show the epoch mismatch, not Running.
A false reconciliation flag never proves the effect. A verified checkpoint
requires the existing independent evidence path. Only the existing explicit
adjudication path can permit an eligible successor. This model never offers retry.

## Runtime and Operations Atlas handoff

- **Work Queues / Attention**: business items and attempts, not Run Queue.
  Preserve item ID and generation within their original queue and store.
  Synthetic employee intake pins workflow, revision and profile; a separate
  history reader is required for immutable run provenance and receipts.
- **Runs / controller / workers**: `lensweft-wait` latches stop and per-action
  cancellation. Those requests do not acknowledge worker termination or
  settle an effect. A worker lease renewal is not a session heartbeat.
  The native lab's `WorkerJob.cs`, `EmergencyStop.cs` and `CoordinatorLoss.cs`
  are fixtures, not a Studio broker. Keep Stop available independently. Do
  not display Cancelled from a request, timeout, disconnect or epoch change.
  Retire emitters, establish quiescence, disclose known effects and reconcile
  unknown ones before concluding. No automatic resume or replay.
- **Schedules**: a wake signal is not a run. The contract calls for durable
  deduplication by schedule/generation, occurrence UTC and trigger event, pinned
  revision/profile/inputs, local session preflight and explicit timezone.
  Default to skipping missed or overlapping occurrences. This projection
  supplies none of these capabilities; do not infer them from queue state.

## Portable verification

Run `cargo test --locked -p lensweft-queue`. The claims tests exercise
an admitted pair of synthetic employee records, the first lease, a restart
before expiry, a stale observer, explicit quarantine and blocked replacement.
They also cover live uncertainty, read-only SQLite, restore with no attempt,
an unknown format, and ambiguous history. The pure clock test fixes the
equality boundary without sleeping. These are not native acceptance tests.
