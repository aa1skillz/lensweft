# Engineering artifact lifecycle (V1, opt-in)

`devtools/lw-artifacts` keeps multi-gigabyte Rust/GPUI build output from accumulating, without touching sources, Git metadata or evidence. It is a single standard-library Python file. There is no daemon, no unit and no scheduled job. Nothing is deleted unless a run was created by `begin` under the managed root and passes every check below. Existing directories are never enrolled.

## Why it exists

Verification runs used to point `CARGO_TARGET_DIR` at a directory inside their evidence folder, so 2-6 GB of regenerable debug output sat next to logs and patches that must be kept. Cleanup then had to guess from timestamps and process scans. The managed root separates the two at creation time: `artifacts/` is regenerable, `evidence/` is durable and never deleted.

## Managed root

`${LENSWEFT_ARTIFACT_ROOT:-<tools root>/runs}`, where `<tools root>` is the existing `LENSWEFT_TOOLS_HOME` default used by `devtools/common.sh`. The root carries a marker file and must be a canonical (non-symlink) directory owned by the current user, not group/world writable, inside the home directory, outside protected locations (Cargo registry, rustup, SSH and tool configuration, T3 state, infrastructure, Docker data) and outside any Git checkout. It must stay outside any other cleanup mechanism's scan scope, otherwise that mechanism could delete a leased artifact without taking these locks. A refused location creates nothing.

```text
<root>/<run-id>/manifest.json   run identity, revision, owner, environment, artifact classes, outcome, handoff, evidence checksums, self-hash
<root>/<run-id>/artifacts/      regenerable-build / scratch (CARGO_TARGET_DIR lives here)
<root>/<run-id>/evidence/       durable copies + SHA256SUMS (never deleted by this tool)
<root>/<run-id>/{lease,gate}    lock files, created by `begin`; a missing lock file fails closed
<root>/<run-id>/receipt.json    written after cleanup
<root>/.admission               serialises lane counting
```

## Workflow

```sh
devtools/lw-artifacts preflight --heavy --need-gib 8        # admission decision, exit 3 = refuse
devtools/lw-artifacts begin --repo . --owner <name> --task <text> --heavy   # prints run_id, CARGO_TARGET_DIR
RID=<run_id from begin>
devtools/lw-artifacts run "$RID" -- devtools/kcargo test --workspace --locked
devtools/lw-artifacts finalize "$RID" --outcome PASS --handoff <PR-or-commit> --evidence <log> <patch> ...
devtools/lw-artifacts plan-cleanup                          # read-only
devtools/lw-artifacts cleanup --apply --if-needed           # bounded, low priority
```

`python3 devtools/test-artifact-lifecycle.py` or `devtools/test-all.sh` runs the offline tests (about 25 s, no builds). They are not part of CI.

## Process lifetime

`run` takes a shared lease and passes the descriptor to the command, so the lease normally lasts until the last descendant exits, even if the wrapper is killed. A descendant can close inherited descriptors and detach, so the lease alone is not trusted. Before `finalize` and before any cleanup, every other process of the same user is scanned (`/proc`): working directory, open files, memory maps, argument vector, and the `LENSWEFT_ARTIFACT_RUN` marker in the environment. Any hit blocks the operation. A same-user process that cannot be inspected and started after the run was created blocks it too, unless a user other than ours sits in its parent chain (for example an SSH helper started by a service). The process that invoked the tool and its ancestors are ignored.

Limits: a detached descendant that scrubs its environment, changes directory, closes every file under the run and holds no mapping is not detectable by any host-local scan; the same applies to an uninspectable process of foreign lineage. A daemon that keeps the lease fd (for example Kache's on-demand daemon) keeps the run busy until it exits. The second limit fails toward keeping files; the first does not.

## Cleanup eligibility (all must hold, read only after both locks are taken)

1. Run directory is a direct child of the root, matches the run-id pattern, is on the root's filesystem and owned by the current user.
2. The gate and the exclusive lease are taken first, without waiting. Only then is the manifest read: it must parse, match the run id and project, and its self-hash must be intact.
3. State is `finalized` (or `cleaning`, to resume), outcome is `PASS`, and a handoff reference is recorded. Any other outcome (`FAIL`, `BLOCKED`, `NOT TESTED`) stays protected until `review` records an explicit decision. A run that was interrupted or abandoned is still `active`: it is never eligible and never counted as a running lane; close it with `finalize --outcome "NOT TESTED"` (or `BLOCKED`) and then `review` once someone has decided it can go.
4. At least one evidence file exists, `evidence/SHA256SUMS` exists, and every file matches both the manifest and the sums. CI artifact URLs are informational only; they expire and never satisfy this check.
5. Every deletable artifact path is relative, stays inside `artifacts/`, has no symlink component, is a directory on the root's filesystem, is owned by the current user and resolves outside any repository. The run directory is not inside a Git checkout. The whole tree is walked without following symlinks: no `.git` entry at any depth, no nested filesystem or mount, no foreign-owned entry. A `regenerable-build` artifact must be recognisable cargo output (`CACHEDIR.TAG`, `.rustc_info.json` or a profile `.fingerprint`).
6. No process uses the run (see above) and no Cargo lock (`.cargo-lock`, `.package-cache`) is held.

## Cleanup transaction

Before anything moves, the manifest moves to `cleaning` and records the exact tombstone names, which must equal the names derived from the registered artifacts. Each artifact is renamed to its recorded tombstone and removed with `nice`/`ionice -c3` and `rm -rf --one-file-system`. Only recorded names are ever removed; any other directory in the run, even one named like a tombstone, is left alone. After removal the receipt is written atomically and the manifest becomes `cleaned`. A crash leaves a `cleaning` manifest; the next `cleanup` validates the record again and finishes. Repeating cleanup on a cleaned run does nothing. Dry run mutates nothing and creates no lock files. Anything unregistered in the root is listed and preserved.

## Evidence publication

`finalize` copies evidence into `evidence.staging`, fsyncs each file, `SHA256SUMS` and the directory, then renames it to `evidence/` and only then rewrites the manifest. A crash before the manifest write leaves the run `active` and therefore protected; a retry rebuilds the staging directory. Cleanup re-hashes the evidence under the locks before deleting anything.

## Resource policy

Usage is read from the filesystem (same arithmetic as `df`), with PSI `full avg10/avg60` from `/proc/pressure/io`. Thresholds are environment settings (`LENSWEFT_ARTIFACT_*`); numbers are validated (finite, in range, `warn <= reclaim <= refuse`, at least one lane) and an invalid value is refused. The fake filesystem, fake pressure, crash points and the allowlist override exist for tests only and are ignored unless `LENSWEFT_ARTIFACT_TEST_MODE=1`.

| Condition | Decision |
| --- | --- |
| usage < 80% | admit, up to 2 heavy lanes |
| >= 80% | warn |
| >= 85% | reclaim eligible runs, 1 heavy lane |
| >= 90%, or free < next build + 10 GiB reserve | refuse new heavy runs unless `--authorize-heavy` (recorded in the manifest) |
| I/O pressure (full avg60) above 10 | 1 heavy lane; `cleanup --apply` defers unless usage >= 90% |
| free < 50 GiB | noted as below target |

Heavy admission and lane capacity are decided again when a heavy run's consumer actually starts (`run`), under an exclusive admission lock, so pre-created runs cannot start past the lane limit. Nothing is ever killed because a threshold is crossed. `--if-needed` makes cleanup a no-op below 85% unless finalized artifacts exceed the budget.

## Cache reuse and budget

Warm compilation reuse is Kache (`devtools/kcargo`, one local store shared by all checkouts); this tool does not create shared target directories. Each run records a cache key (toolchain channel, machine, profile, workspace, `Cargo.lock` hash, `RUSTFLAGS`). With `--cache isolated`, `run` sets `KACHE_DISABLED=1`, points `KACHE_CACHE_DIR` at a private directory inside the run (registered as scratch and removed with it) and drops a Kache `RUSTC_WRAPPER`, so benchmarks and isolation proofs do not use the shared store. This relies on Kache honouring `KACHE_DISABLED`, as documented in `devtools/README.md`; the private store is the second barrier. It was verified with a stub environment, not with a real Kache build.

Measured on the development host (192.7 GiB filesystem): debug targets were 2.4-6.5 GiB per lane, the Kache store 0.3 GiB. Initial budget for managed runs: at most 2 active lanes at 8 GiB each (16 GiB, `LENSWEFT_ARTIFACT_BUDGET_GIB`). `bytes_est` is recorded at `finalize`, so the budget counts finalized, not-yet-cleaned runs: `cleanup --apply --if-needed` also acts when they exceed it, removing the oldest eligible run first, and `preflight` warns. Running lanes are not counted until finalized. Proposal for the owner, not applied: lower the shared Kache store cap in `kache.toml` from 20 GiB to 10 GiB; it is shared by every checkout, so it is an owner decision.

## Integration points

- Before a heavy local build: `preflight` (or `begin --heavy`, which runs admission itself).
- Inside the task worktree: `run <id> -- devtools/kcargo ...`.
- At handoff, next to the commit and the evidence list: `finalize`. A cleanup failure is reported separately from the test outcome and never changes it.
- T3: no hook is assumed. A project script with `runOnWorktreeCreate` could call `preflight`; that is an owner decision and is not applied.

## Rollback and disable

Stop calling the tool. Removing the managed root deletes only its own state; evidence copies live inside it, so keep any evidence you still need first. Nothing else depends on it.
