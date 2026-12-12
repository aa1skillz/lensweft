# Employee queue restore quarantine guard

`initialize` installs an additive restore-barrier table without rewriting admissions,
attempts or Save receipts. On an **offline staged restored database**, call
`Coordinator::quarantine_restore` before making it available to any coordinator or
worker. It commits a fresh epoch and the durable barrier together using the existing
FULL write transaction. An error means staging failed: do not expose the database.
The API operates on the supplied connection; it does not copy, restore or replace
any database, including a live database.

After success, `claim_next` and active-lease mutations (including Save preparation
and both dispatch fence checks) reject with `RestoreQuarantined`. An old coordinator
rejects with `StaleEpoch`. Ordinary startup, repeated initialization and repeated
quarantine do not clear the barrier. It covers every queue and every pending item,
including admissions made later. Admission still preserves stable IDs and dedup;
it grants no dispatch authority.

Existing attempts and intents remain intact. `quarantine_lost` and independent
`reconcile_employee_save` remain available: a verified receipt can complete an old
attempt, but cannot clear the database-wide barrier. No manual attestation,
force-success, retry-anyway or unquarantine API is added. Pending items with no
intent are still blocked and cannot be classified automatically by this slice.

## Offline queue restore preflight

Use `stage_queue_restore(snapshot, staged)` with a trusted, closed, consistent
queue snapshot and a new path in a caller-controlled private local directory. The
caller must keep the source stable and stage exclusively. The synthetic source
used here is a standalone SQLite snapshot produced by `VACUUM INTO`. The preflight
rejects WAL-mode files and SQLite sidecars and creates the staged copy without
overwriting any file. It validates the copy before enabling writes and calling
`Coordinator::quarantine_restore`. Success means the quarantine transaction
committed and the staged connection closed. Publication is caller-owned and may
only follow success and independent quiescence of the previous emitters. On any
error, discard only staging files created by the attempt. Retain the active
database and later ledger separately.

After independently quiescing emitters, use `publish_queue_restore(snapshot,
destination)` to run the same preflight, close SQLite, flush the quarantined
stage and publish to a fresh filename in an existing private directory. Unix
syncs that directory after publication. Windows uses a same-directory
write-through move and flushes the moved file handle. The destination and
its SQLite sidecars must be offline. An occupied name is never overwritten.
On `VisibleDurabilityUncertain`, retain and inspect the visible destination
in quarantine. Repeating publication to that name refuses the collision.

Preflight compares the complete SQLite catalog, `application_id` and
`user_version` against a fresh queue. It also recognizes exact historical
schemas from `fa71d33`, `ad6eb0e` and `3e8f2a7` with both metadata fields zero.
For a historical match, the queue initializer must produce the current catalog
on an in-memory reference before migration is allowed on the private copy.
Preflight checks file length, SQLite integrity and foreign keys before migration,
then rechecks the migrated catalog, integrity and foreign keys before quarantine.

Backup provenance and release/workspace identity verification are blocked by the
absence of a queue backup manifest and a trusted digest or equivalent identity
contract. A structurally valid alteration to payload data can pass SQLite checks.
The workflow/template bundle manifest is a separate contract. The preflight
accepts only caller-trusted queue snapshots and provides no workspace backup,
asset verification, later-ledger import, or operator release workflow. Access
isolation and emitter quiescence are caller responsibilities. A barrier cannot
retract an external request already authorized or in flight. There is no
scheduler/trigger integration here, and the standalone native UIA lab uses a
separate journal.

Restoring a pre-effect backup can lose evidence of later external effects. All
potentially replayable work, including pending items, needs external truth or an
imported later ledger, plus operator review before any future unquarantine. The
release/reconciliation workflow is still unimplemented. A marker inside a snapshot
cannot detect arbitrary in-place or whole-volume rollback, marker removal, or use of
an older binary. This guard assumes the trusted coordinator and explicit restore
entry point; it does not defend against arbitrary SQL or filesystem writes.

## Evidence

Run `cargo test --locked -p lensweft-queue --test employee_save restore_preflight`
to exercise the production staging API. Tests cover a valid snapshot, incompatible
format metadata and schema, truncated data, foreign-key corruption, unrelated
files, WAL/sidecar refusal and an occupied destination. The active database stays
byte-for-byte intact with its later verified Save, and the valid staged copy
refuses a claim after reopening.

Run `cargo test --locked -p lensweft-queue --test employee_save restore`. The
synthetic fixture uses `VACUUM INTO` to stage a snapshot before any intent, then
records one verified Save in the active database and independent target.

- On success, the fixture calls the production publication API with a closed
  snapshot and a separate destination before exiting with code 57. The published database has the new epoch
  and barrier before coordinator startup. Two fresh processes open only that
  path with a five-second deadline per child. Claims return
  `RestoreQuarantined`, with zero attempts or intents on the restored queue.
- On failure, a deferred foreign key rejects COMMIT with
  `SQLITE_CONSTRAINT_FOREIGNKEY`. The publication path stays absent. Reopening
  staging shows the original epoch and zero barrier rows.
- Both cases preserve the active database byte-for-byte, including its later
  verified ledger entry. The independent target still has exactly one row.
  The other restore cases cover preserved intent/dedup history, verified and
  unknown reconciliation without barrier release, stale permits, and repeated
  initialization.

The caller controls the offline restore boundary. Filesystem access control, production emitter
quiescence, a complete importer, power-loss durability, and Windows 11/UIA/Office
are **NOT TESTED** by this proof.

## Cross-process epoch loss during target lock contention

`epoch_lost_to_fresh_process_while_waiting_for_target_writer_cannot_save_late`
in `tests/employee_save.rs` holds the synthetic target writer lock until the old
worker's `permit_spent_at` is visible on another queue connection. A fresh child
process commits a coordinator epoch via ordinary `start_epoch`; its successful
exit is checked with a bounded wait before releasing the target lock. The old
dispatch must return `StaleEpoch`, with zero target rows and the original intent,
receipt, request digest, target identity and spent permit retained. Two recovery
reopens retain Attention, reject replacement preparation and block the next claim
without creating another attempt.

Run `cargo test --locked -p lensweft-queue --test employee_save epoch_lost_to_fresh_process_while_waiting_for_target_writer_cannot_save_late -- --exact`.
This portable synchronous-target proof does not call `quarantine_restore`, exercise
a restore importer or prove production emitter quiescence. Native Windows 11/UIA,
Office and power-loss behavior require separate evidence.

## SQLite page exhaustion during Save

The two `sqlite_full_*` tests in [employee_save.rs](tests/employee_save.rs) cap
`max_page_count` at the current page count on a disposable queue writer with
zero free pages. Test triggers request a bounded 128 KiB allocation in the intent
insert or the terminal attempt update. Both paths require the SQLite engine's
`SQLITE_FULL` code (13) from the queue writer.

- Intent failure leaves zero intent rows after reopen, zero target rows and the
  original claim outstanding.
- Completion failure after the external Save preserves the original spent
  intent and leaves the checkpoint and verification unset. The queue blocks
  both replay and the next claim. A fresh connection restores page capacity.
  A new coordinator epoch quarantines the old attempt and independently verifies
  exactly one target row. The completion remains durable after reopen and only
  then can the next item be claimed.

Tested code revision `c408112057e49d5a8178ae49bab056105e181f8f` on Ubuntu
24.04.5 LTS aarch64, Rust 1.99.1, bundled SQLite 3.51.3.

| Command | Observed result |
| --- | --- |
| `cargo test --locked -p lensweft-queue --test employee_save sqlite_full_` | PASS, 2 tests |
| `cargo test --locked -p lensweft-queue` | PASS, 25 tests |
| `cargo test --workspace --locked` | PASS, 56 tests |
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --workspace --locked --all-targets -- -D warnings` | PASS |

Coverage is for statement-time page exhaustion on the portable queue and its
synchronous SQLite target. Filesystem ENOSPC, errors from COMMIT or fsync,
power loss, native Windows 11/UIA and Office were not tested by these cases.

## Portable submission identity

The employee import source must reuse its immutable batch ID as `queue_id` on
redelivery. Within that batch an employee ID identifies one submission. The
operation ID is the JSON pair of those exact strings. A new monthly batch has
its own ID. Changing publication or employee data on redelivery conflicts and
rolls back the batch. The insert trigger commits the mapping with the work item.

Preparation binds the admitted payload digest and local file identity. Each new
target record carries the operation ID, business key and attempt receipt. Verification
counts collisions on operation or receipt and untagged rows with the same employee
key. Existing queue items keep their legacy business-key multiplicity rule. An
older dispatcher cannot prepare a mapped item with its unversioned receipt.

## Portable resolution and generation 2

After an attempt enters Attention, the coordinator can schedule one successor
with `retry_unspent_employee_save`. Under the same durable queue writer lock
used for redemption, the normal path requires the original mapped portable
grant and proves it was never spent. The committed resolution fences the old lease and reserves
generation 2 on the same item. The normal claim path takes this item before its
siblings. Preparation checks the original target identity and payload digest,
and issues a fresh receipt. Restore quarantine blocks scheduling and dispatch.

In the opt-in Format 4 fixture, start with an empty target at first reservation.
Protocol 6 also allows an explicit coordinator decision **before** abandonment
when an intact catalog and complete history prove a quarantined generation 1
never issued a permit (`prepared=0` and no Save). Its pending successor takes
target occupancy on claim. A prepared unspent predecessor holds the target
even while pending. Missing evidence, spent permits and lost generation 2
attempts cannot authorize a successor.

Verify before abandoning. With matching independent evidence,
`operator_verify_employee_save` commits verified completion. Final
`abandon_employee_save` releases the queue but permanently retires a target
with an unresolved prepared effect. There is no later verify or retry of an
abandoned attempt. Neither decision sends Save. Resolution history retains the
operation, generation, actor, timestamp, prior state, decision, evidence and reason.

For read-only status, inspect the latest attempt per item and join Save and
resolution on both item and generation. A succeeded attempt with a verified
Save is complete. `abandoned_unresolved` remains distinct even when no more
items are claimable. Redelivery returns the same IDs in either case.
Record duplicate reviews and holds upstream. They write nothing locally.
Recheck admission only after resolving the hold. Correct invalid identifiers
(`InvalidBinding`) at the source.

Persisted triggers require the connection's writer protocol before changing
Save or attempt state, including reconciliation by a rolled-back process.
The pre-fence schemas are preserved byte-for-byte under tests/fixtures by Git
revision for restore identification.
