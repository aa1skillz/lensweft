# F4 / PR #88 qualification of queue Format 5

Status: **PROPOSED**. This harness qualifies the F4 production-port candidate (`crates/lensweft-queue/src/format5`) against the original PR #88 contract. It is a standalone crate with its own workspace and lock file. It is not a member of the root workspace, and no CI job runs it. An implementer's run is evidence for review, not certification: an independent party must reproduce it (AGENTS.md).

The deployment, migration and rollback contract is in [`docs/operations/QUEUE_FORMAT5.md`](../../docs/operations/QUEUE_FORMAT5.md).

## Contract measured

The analyzer reports the historical PR #88 / R30 gates below, not the current
release decision. Current release qualification uses strict `FullRelational`
on four CPUs at 1k, 10k and 200k. The whole live store (including DB, WAL and SHM)
may grow by at most +11%, +10% and +10% respectively; the epoch gate remains
500 ms. Single- and two-CPU and 1M results are diagnostic only. Do not rescore or
discard historical results. Percentiles are nearest-rank p95 over every sample. Failed calls are never dropped: each one counts as over its gate and fails its configuration.

| Gate | Busy layout | Spread layout |
|---|---|---|
| First claim p95 | 15 ms | 10 ms |
| Prepare p95 | 15 ms | 10 ms |
| Admit 1,000 rows p95 | 400 ms | 100 ms |
| Epoch start p95 | 500 ms | 500 ms |
| Storage growth over the Format 4 baseline | 10% | 10% |

Scales are 1,000, 10,000 and 200,000 historical records. 200,000 is the primary target. 1M is not part of this contract.

The workload follows PR #88. Each sample uses a fresh copy of a seeded store in a fresh process and runs epoch start, then admit 1,000, then first claim, then prepare. For each scale there are 8 shapes: busy or spread layout, small or large rows, in-order or out-of-order history.

For each shape and repetition, these rows run:

| Row | Pending before | Cache | Epoch check | Purpose |
|---|---|---|---|---|
| bound | 0, 1,000, 2,000 | warm | `Bound` | historical comparator |
| bound | 1,000 | cold | `Bound` | historical comparator after a cold page cache |
| hash | 1,000 | warm | `HashOnly` | diagnostic |
| full | 1,000 | warm and cold | `FullRelational` | strict release mode; historical scoring shown separately |
| Format 4 | n/a | warm and cold | n/a | baseline for storage and comparison |

"Cold" drops each store file from the page cache with `posix_fadvise(DONTNEED)` before the run, so it needs no privileges.

Operation gates apply to every epoch mode at 1,000 pending. The epoch gate applies to every row.

Storage is measured as the whole store directory, including the live `-wal`, against the Format 4 baseline of the same shape (Owner decisions D9/D16). The live WAL is bounded at 5% (D31).

The harness runs the production table itself (`format5::profile::PRODUCTION`, with `F4D_PROFILE=production`) plus the two deployment paths. Every other `F4D_*` variable is unset first. The persisted observation cache (D38) is lab-only and stays off, so every admission is measured with a full target observation the first time. `host.txt` in each results directory records the exact environment.

## Docker procedure (Steward)

Run these from the root of the candidate checkout, a full clone with the patch applied:

```sh
docker build -f qa/f4-qualification/docker/Dockerfile -t lensweft-f4q .
mkdir -p out work
# 1. Formatting, clippy, both regression profiles and the workspace tests
docker run --rm --cpus=4 -v "$PWD/out:/out" -v "$PWD/work:/work" lensweft-f4q suites
# 2. 4-CPU qualification at 1k, 10k and 200k, 5 repetitions
docker run --rm --cpuset-cpus=0-3 -v "$PWD/out:/out" -v "$PWD/work:/work" lensweft-f4q qual
# 3. 1-CPU rows at 200k, reported separately (the D26 floor is 4 CPUs)
docker run --rm --cpuset-cpus=0-3 -v "$PWD/out:/out" -v "$PWD/work:/work" lensweft-f4q qual1
# 4. Analysis: out/analyze_qual-*.txt and out/qual-*/summary.md, gates.csv, slow_ops.csv
docker run --rm -v "$PWD/out:/out" -v "$PWD/work:/work" lensweft-f4q analyze
# 5. Rollback: historical binaries must refuse a Format 5 store (needs network and the clone)
docker run --rm -v "$PWD:/repo" -v "$PWD/out:/out" --entrypoint /bin/bash lensweft-f4q /src/qa/f4-qualification/docker/qualify.sh rollback
```

The image builds against the committed lock files, so the suite and qualification stages need no network. The rollback stage builds four pinned historical revisions from their own lock files, so it needs network access. It writes `target/` directories inside the mounted clone.

Every step writes its full output to `out/<step>.txt` and ends it with an `EXIT` line. `out/exit_codes.txt` lists every exit status. Keep the whole `out/` directory: the raw CSVs are the evidence, and the summary is derived from them.

The `work/` directory needs about 1.5 GB for 200k and must be on the disk being qualified. The qualification stage pins its timed calls with `taskset` to CPUs 0-3 (`CPU=0` for the 1-CPU rows), so give the container at least those CPUs. Avoid other load on the host during timing. The scripts record load, steal time, I/O pressure and device writes per sample in `trace.csv`, so tail latencies can be attributed rather than dismissed.

## Running without Docker

```sh
cargo build --release --locked --manifest-path qa/f4-qualification/Cargo.toml
CPU=0-3 bash qa/f4-qualification/scripts/run_qual.sh /path/to/work /path/to/results 5
python3 -I qa/f4-qualification/scripts/analyze.py /path/to/results /path/to/work
```

`F4Q_BIN` selects another `f4q` binary. `SIZES`, `SHAPES` and `REPSTART` narrow or interleave runs. `KEY_FILE` names the fence key, which is created if absent.

## Outputs

The qualification wrapper records each child exit in `exit_codes.txt` and exits
nonzero if any selected step fails. A zero process exit does not replace review
of the reported qualification gates in `gates.csv`.

| File | Content |
|---|---|
| `d_runs.csv` | one line per Format 5 call, with phase timings and store sizes; failed calls are `ERROR` lines |
| `f4_runs.csv` | Format 4 baseline calls |
| `d_storage.csv` | storage per seeded shape |
| `cycles.csv` | per-operation timings of the first 1,000-pending rows |
| `trace.csv` | per-operation wall and CPU time, I/O, WAL frames, checkpoint, steal and pressure |
| `summary.md`, `gates.csv`, `slow_ops.csv` | analysis: per-configuration p95 against each gate, every sample over a gate, every slow operation with its attribution |
