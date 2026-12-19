# Queue Format 5: deployment, migration and rollback

Status: **Engineering accepted; release and activation conditional.** This is the proposed operating contract for the F4 production port (`lensweft-queue::format5`). No Runtime component calls this module. The historical PR #88 is not an activation or merge path. Physical durability, applicable Windows qualification, and separate Owner decisions remain required.

Format 5 keeps the queue strict. Every decision still checks the whole store, and failures still refuse the action. The store is a directory, not one file. It holds a bounded active database and sealed history segments that are checked by SHA-256 at every epoch start. Format 4 code and stores are unchanged.

## 1. What a Format 5 store is

| Item | Value |
|---|---|
| Layout | `<queue dir>/active.sqlite`, `<queue dir>/segments/`, and `<queue dir>/keys.archive.sqlite` once the first rotation runs |
| Identity | `application_id = 1280788021`, `user_version = 5`. `supported()` refuses any other catalog. |
| Profile | `format5::profile::PRODUCTION`: WAL journal, incremental auto-vacuum, 2048-byte pages, lineage binding, write-ahead anchor intent, authenticated checkpoint fence with a mandatory freshness witness, 5% live-WAL bound, zstd level 9 sealed images, key archive with key audit v2, incremental admission observation, one-read epoch pipeline with 4 hash and 4 relational threads |
| Epoch check | `EpochCheck::FullRelational` is the approved strict reference for qualification and the required mode for any future activation. The API requires the caller to supply a check and has no production caller. `Bound` and `HashOnly` are not substitutes for the strict reference. |
| Lab switches | A production build never reads `F4D_*` from the environment. Only builds with the `format5-lab-env` feature (tests and the qualification harness) do. Fault injection is refused outside lab builds. |

## 2. Deployment requirements

1. **Deployment paths, once per process, before the first store is opened.** Call `format5::profile::install_deployment(Deployment { fence_key_file, fence_witness_dir })` with absolute paths.
   - `fence_key_file`: at least 32 bytes of secret key material, readable by the coordinator account only. Keep it outside every queue directory and outside every backup of a queue directory. A copied queue must not carry its own authority.
   - `fence_witness_dir`: a directory the coordinator writes. It holds one freshness witness per store, named from the first 32 hex digits of SHA-256 of the store directory's canonical path. It must not be inside any store directory; `open` refuses that. Several stores in one process may share it.
2. **CPUs.** At least four CPUs available to an epoch start (Owner decision D26). On one CPU the strict reference epoch fails the 500 ms gate at 200k (Rounds 6 to 9). The 1-CPU result is reported separately in the qualification package.
3. **Targets.** Create or open each employee target with `format5::initialize_target`. It adds the target journal that the incremental admission observation reads. A target without the journal is still served correctly, by a full observation at every admission, at a higher admission cost.
4. **Anchor.** Provision the external anchor with `provision_anchor` and pass it to every `DCoordinator::start_epoch`. The anchor lives in its own trust domain, not in the queue directory.
5. **Windows 11.** NOT TESTED. All evidence is from Linux. The Linux-only paths (read-ahead hints, thread CPU timing) are `cfg`-gated with portable fallbacks, but no Windows build has run. Directory `fsync` is a no-op on non-Unix targets, so rename durability on Windows is unproven. Windows CI on the PR would be the first Windows evidence, and Windows 11 interactive acceptance stays open.

## 3. Migration from Format 4

There is **no in-place upgrade** of a Format 4 file. This follows ADR G2-FOUNDATION B.1: activation happens only on an offline, initialized, empty current-format queue, and nobody may create a fresh store to bypass uncertain history.

1. Stop admission to the Format 4 queue and let it drain under its original rules. A populated Format 4 queue keeps those rules until it is empty. Its history is kept for inspection.
2. With the coordinator offline, create the Format 5 queue in a **new directory** with `format5::create` (or `create_with`). `create` refuses a directory that already has an active store. At the first epoch start, a file in `segments/` that the manifest does not list is refused (`not in the manifest`, or `newer than the manifest`). The one exception is a file with the next sequence number, which is treated as crash debris and removed only after every other check passes.
3. Under separate activation approval only, provision the anchor and start the first epoch with `EpochCheck::FullRelational`. A cheaper check does not qualify the store for admission.
4. Point emitters at the new queue only after step 3 passes.

Never copy rows from a Format 4 file into a Format 5 store, and never rename a Format 4 file to `active.sqlite`. `supported()` refuses both.

## 4. Rollback

Rollback stops the queue safely. It does not go back to Format 4 for the same store, and there is no downgrade.

1. Stop admission and retire every emitter of the queue.
2. Call `format5::quarantine_restore(<queue dir>)`. In one transaction it sets the permanent restore barrier and rotates the coordinator epoch, so stale workers are fenced out. From then on, admission, claims, dispatch and retry are refused across restarts (`ClaimError::RestoreQuarantined`). Sealed history and audit records stay in place, and the store still passes a `FullRelational` start, so reconciliation can read everything. There is no release API. This is the Format 5 counterpart of `Coordinator::quarantine_restore`.
3. Reconcile pending items against the targets, using the targets' own evidence.
4. To restore from a backup, use `format5::restore_store(backup, <new dir>)`. It verifies the whole backup, stages it, sets the same barrier and a fresh epoch, and publishes it atomically. With an anchor, the Owner must also call `Anchor::authorize_restore` in the anchor's trust domain before an epoch can start.
5. If the Format 5 code itself must be withdrawn, new work goes to a new Format 4 queue created by the older binary in its own new location. The Format 5 directory stays in place, quarantined, for inspection.

### Older binaries refuse a Format 5 store

`ci/queue-rollback/run.sh` builds the client from each pinned historical revision and runs `tests/format5_rollback.rs::historical_binaries_refuse_a_format5_store`. The client opens the Format 5 `active.sqlite` as its queue database. The test then requires that it refused, that every store file is byte-identical, and that the store still passes a full relational start.

Result on this host, 2026-12-18:

| Historical revision | `initialize` | `start_epoch` | Store bytes | Result |
|---|---|---|---|---|
| `fa71d331` (PR #61 merge) | accepted | refused | unchanged | PASS |
| `ad6eb0ef` | accepted | refused | unchanged | PASS |
| `24894c59` | refused | not reached | unchanged | PASS |
| `3e8f2a7d` | accepted | refused | unchanged | PASS |

Three of the four older revisions open the file but refuse to start an epoch, so they cannot claim or admit. This was not proven before this test.

**Hazard.** An older binary opens one file path. If it is pointed at a new, absent path, for example `<Format 5 dir>/queue.sqlite3`, it creates a new empty Format 4 queue. That is the "fresh store that bypasses history" the ADR forbids. Operators must never configure an older binary with a path inside a Format 5 directory. Steps 4.2 and 4.5 above avoid this.

## 5. What is not covered

- No Runtime caller exists. Wiring Format 5 into the Runtime is a separate, authorized change.
- The strict reference qualification is 1k, 10k and 200k items on four CPUs. Total live storage includes the DB, WAL and SHM: at most +11% at 1k and +10% at 10k and 200k. Existing latency, integrity, durability, recovery and correctness gates are unchanged. One- and two-CPU results are diagnostic. The 1M profile is separate research, not a release gate.
- The separate verified-checkpoint experiment remains default off. This does not remove the required authenticated checkpoint fence and freshness witness from the strict profile.
- The persisted admission observation cache (D38) stays lab-only. The production profile does not use it.
- Windows 11 is NOT TESTED.
