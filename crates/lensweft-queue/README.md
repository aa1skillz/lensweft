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

## Boundaries

This is the queue coordinator's missing durable guard, **not a complete restore
workflow**. A future importer must verify backup integrity, app/schema compatibility
and referenced asset hashes, create a separate staging destination without replacing
the live database, and retain the original and any later ledger. It must keep staging
inaccessible until quarantine commits and stop/join previous emitters independently.
A barrier cannot retract an external request already authorized or in flight. There
is no scheduler/trigger implementation here; future entry points must respect this
barrier. The standalone journal/native UIA lab is not wired to this queue guard.

Restoring a pre-effect backup can lose evidence of later external effects. All
potentially replayable work, including pending items, needs external truth or an
imported later ledger, plus operator review before any future unquarantine. The
release/reconciliation workflow is still unimplemented. A marker inside a snapshot
cannot detect arbitrary in-place or whole-volume rollback, marker removal, or use of
an older binary. This guard assumes the trusted coordinator and explicit restore
entry point; it does not defend against arbitrary SQL or filesystem writes.

## Evidence

Run `cargo test --locked -p lensweft-queue --test employee_save restore`. The
synthetic fixture uses `VACUUM INTO` to stage a snapshot before any intent, then
records one verified Save in the active database and independent target.

- On success, the fixture caller checks FULL synchronous mode, closes the
  quarantined rollback-journal database, and renames it to a separate published
  path before exiting with code 57. The published database has the new epoch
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

The fixture caller controls publication. The API commits the epoch and barrier
on the supplied connection. Filesystem access control, production emitter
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
