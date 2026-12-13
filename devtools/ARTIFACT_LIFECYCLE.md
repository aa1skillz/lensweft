# Engineering artifact lifecycle (V1, opt-in)

`devtools/lw-artifacts` keeps multi-gigabyte Rust/GPUI build output from accumulating, without touching sources, Git metadata or evidence. It is a single standard-library Python file. There is no daemon, no unit and no scheduled job. Nothing is deleted unless a run was created by `begin` under the managed root and passes every check below. Existing directories are never enrolled.

## Why it exists

Verification runs used to point `CARGO_TARGET_DIR` at a directory inside their evidence folder, so 2-6 GB of regenerable debug output sat next to logs and patches that must be kept. Cleanup then had to guess from timestamps and process scans. The managed root separates the two at creation time: `artifacts/` is regenerable, `evidence/` is durable and never deleted.

## Managed root

`${LENSWEFT_ARTIFACT_ROOT:-<tools root>/runs}`, where `<tools root>` is the existing `LENSWEFT_TOOLS_HOME` default used by `devtools/common.sh`. The root carries a marker file, must be a canonical (non-symlink) directory owned by the current user, not group/world writable, inside the allowlist (`LENSWEFT_ARTIFACT_ALLOW`, default the home directory), and outside protected locations (Cargo registry, rustup, SSH and tool configuration, T3 state, infrastructure, Docker data). It must stay outside any other cleanup mechanism's scan scope, otherwise that mechanism could delete a leased artifact without taking these locks.

```text
<root>/<run-id>/manifest.json   run identity, revision, owner, environment, artifact classes, outcome, handoff, evidence checksums, self-hash
<root>/<run-id>/artifacts/      regenerable-build / scratch (CARGO_TARGET_DIR lives here)
<root>/<run-id>/evidence/       durable copies + SHA256SUMS (never deleted by this tool)
<root>/<run-id>/{lease,gate}    lock files
<root>/<run-id>/receipt.json    written after cleanup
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

`run` exports `CARGO_TARGET_DIR` for the run and holds a shared lease on the run's lock file. The command inherits the lock descriptor, so the lease lasts until every descendant exits, even if the wrapper is killed. A background daemon that inherits it (for example Kache's on-demand daemon) keeps the lease for up to its idle timeout; that fails closed.

## Cleanup eligibility (all must hold, re-checked under the locks)

1. Run directory is a direct child of the root, matches the run-id pattern, is on the root's filesystem and owned by the current user.
2. Manifest exists, parses, matches the run id and project, and its self-hash is intact.
3. State is `finalized` (or `cleaning`, to resume), outcome is `PASS`, and a handoff reference is recorded. Any other outcome (`FAIL`, `BLOCKED`, `NOT TESTED`) stays protected until `review` records an explicit decision. A run that was interrupted or abandoned is still `active`: it is never eligible and never counted as a running lane; close it with `finalize --outcome "NOT TESTED"` (or `BLOCKED`) and then `review` once someone has decided it can go.
4. At least one evidence file exists, `evidence/SHA256SUMS` exists, and every file matches both the manifest and the sums. CI artifact URLs are informational only; they expire and never satisfy this check.
5. Every deletable artifact path is relative, stays inside `artifacts/`, has no symlink component, is on the root's filesystem, is owned by the current user, resolves outside any repository, and contains no `.git` entry within four levels.
6. The exclusive lease and the gate lock can be taken without waiting, and no Cargo lock (`.cargo-lock`, `.package-cache`) is held.

Deletion renames each artifact to a tombstone inside the run directory, then removes it with `nice`/`ionice -c3` and `rm -rf --one-file-system`, then writes the receipt. A crash leaves a `cleaning` manifest and tombstones; the next `cleanup` finishes the job. Repeating cleanup on a cleaned run does nothing. Dry run is the default and mutates nothing. Anything unregistered in the root is listed and preserved.

Consumers and cleanup share one protocol: acquire the gate (never blocking cleanup for more than the short wait), check the state, take the lease, release the gate. A run that is being cleaned cannot gain new consumers.

## Resource policy

Usage is read from the filesystem (same arithmetic as `df`), with PSI `full avg10/avg60` from `/proc/pressure/io`. All thresholds are environment-configurable (`LENSWEFT_ARTIFACT_*`).

| Condition | Decision |
| --- | --- |
| usage < 80% | admit, up to 2 heavy lanes |
| >= 80% | warn |
| >= 85% | reclaim eligible runs, 1 heavy lane |
| >= 90%, or free < next build + 10 GiB reserve | refuse new heavy runs unless `--authorize-heavy` (recorded in the manifest) |
| I/O pressure (full avg60) above 10 | 1 heavy lane; `cleanup --apply` defers unless usage >= 90% |
| free < 50 GiB | noted as below target |

Nothing is ever killed because a threshold is crossed. `--if-needed` makes cleanup a no-op below 85%.

## Cache reuse and budget

Warm compilation reuse is Kache (`devtools/kcargo`, one local store shared by all checkouts); this tool does not create shared target directories. Each run records a cache key (toolchain channel, machine, profile, workspace, `Cargo.lock` hash, `RUSTFLAGS`) so lanes are comparable; the root workspace and `studio/` pin different toolchains and therefore never share a key. Benchmarks and isolation proofs use `--cache isolated` and a private target.

Measured on the development host (192.7 GiB filesystem): debug targets were 2.4-6.5 GiB per lane, the Kache store 0.3 GiB. Initial budget for managed runs: at most 2 active lanes at 8 GiB each (16 GiB, `LENSWEFT_ARTIFACT_BUDGET_GIB`). `bytes_est` is recorded at `finalize`, so the budget counts finalized, not-yet-cleaned runs: `cleanup --apply --if-needed` also acts when they exceed it, removing the oldest eligible run first, and `preflight` warns. Running lanes are not counted until finalized. Proposal for the owner, not applied: lower the shared Kache store cap in `kache.toml` from 20 GiB to 10 GiB, since the measured store is far below either figure; it is shared by every checkout, so it is an owner decision. Worst case with both at cap is 26 GiB; with finalized runs reclaimed at handoff the steady state is the active lanes only.

## Integration points

- Before a heavy local build: `preflight` (or `begin --heavy`, which runs admission itself).
- Inside the task worktree: `run <id> -- devtools/kcargo ...`.
- At handoff, next to the commit and the evidence list: `finalize`. A cleanup failure is reported separately from the test outcome and never changes it.
- T3: no hook is assumed. A project script with `runOnWorktreeCreate` could call `preflight`; that is an owner decision and is not applied.

## Rollback and disable

Stop calling the tool. Removing the managed root deletes only its own state; evidence copies live inside it, so keep any evidence you still need first. Nothing else depends on it.

## Tests

`python3 devtools/test-artifact-lifecycle.py` (20 tests, synthetic fixtures, no builds).
