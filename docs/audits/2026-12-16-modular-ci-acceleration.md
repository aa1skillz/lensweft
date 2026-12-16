# Modular CI acceleration: Studio GPUI test dependency cache and offline timing evidence

Scope: engineering delivery only. No product source, scenario, repetition, deadline, retry, expected-outcome, required-job-name, permission or action-pin change; no planner, gate or `ci/impact_rules.json` change. Base: main `842c4f231d363d669bf1732426296980dfdbfdff`, tree `e1233732a5723198ca737873dd6f8c582d84c673`.

## Evidence (public Actions API and logs; 71 `Lensweft CI` and nightly runs, 2026-12-14 to 2026-12-16)

Queue is `created_at` -> `started_at`, job time is `started_at` -> `completed_at`. Raw inputs and the derived file are hash-listed in the handoff manifest produced by `ci/run_metrics.py`.

- **Queue is not the problem.** Median queue 3 s; the worst job wait in the sample was 48 s. Runs 49756172586 (11 jobs, 26 m 29 s) and 49758507021 (nightly, 10 jobs): queue 2-4 s on every job.
- **Full runs** (native proofs selected; n=48, wall median 21.6 min, max 26.4): critical chain `plan` -> native build (2.2-2.8 min) -> emergency stop, 100 repetitions (18.5-23.1 min job, 1068-1358 s for the repetition step alone) -> `recovery`. The repetitions are the required proof; this change does not touch them. No speedup is claimed for full runs.
- **Studio-only runs** (n=21, wall median 8.9 min, 6.0-17.1): the Studio job is the last job to finish in 21 of 21.
- **Studio job regression.** Commit `32aabd6` moved the GPUI test build to `--target-dir "$env:RUNNER_TEMP\studio-gpui-tests"` (required to keep `debug-assertions` out of the shipping build). `rust-cache` only saves `studio/target`, so that directory is never cached. Same-sample comparison by step name:

  | | n | `cargo test` step median (min-max) | Studio job median (min-max) |
  |---|---:|---:|---:|
  | before `32aabd6` (tests in `studio/target`) | 52 | 150 s (97-191) | 476 s (327-581) |
  | after (uncached target dir) | 13 | 537 s (375-655) | 860 s (604-1004) |

  Logs of 49756172586 and 49758507021 confirm the mechanism: the Studio cache is an exact hit (1177 MB, 60-71 s to restore) yet the test step compiles **450** crates, while the following `cargo build --release` compiles 11. The `windows` job cache is also an exact hit (137 MB, 21-24 s) and compiles 9 crates in `cargo test`.

## Change

`windows-studio.yml`: the test target directory becomes `studio/target-gpui-tests` (relative, because `rust-cache` joins the target onto the workspace root) and a second pinned `Swatinem/rust-cache` step caches it under its own key `gpui-tests-v1`, with the same `save-if: main only` rule. The existing `studio` cache entry and its key are untouched, so nothing regresses while the new entry is cold. The `--config profile.release.package.gpui*.debug-assertions=true` overrides stay on the test invocation only; the shipping `cargo build` and package steps are unchanged. The directory is ignored by the root `.gitignore`. Bump the key suffix when those overrides change.

Cache metadata: `rust-cache` steps gain `id:` and a final `if: always()` step writes the exact-hit result of each cache to the job summary (`windows.yml`, `windows-studio.yml`). It only appends to `$GITHUB_STEP_SUMMARY` and cannot affect the job result.

`ci/run_metrics.py` (offline, never a gate, not called by CI): turns a run's jobs JSON and optional log into queue/job times, long steps, an inferred critical chain, cache exact-hit/partial/miss with size, and compiled-crate counts per `cargo` step, plus a SHA-256 manifest over the raw inputs and the derived file; `verify` re-checks a bundle; credential-like input is refused. The jobs API needs `actions: read`, which the workflows deliberately do not have, so an operator fetches the public data. Capturing it inside CI would need that permission or per-job outputs and is left to an owner decision.

Guards: `ci/test_workflow_policy.py` now fails if any `rust-cache` step can write outside `main`, or if the Studio test target directory is not covered by a distinct-key cache entry or the override leaks into the shipping build.

## Not done, with reasons

- **Merging the Studio test and build target directories:** the overrides change the metadata hash of `gpui` and everything above it, so both profiles would churn one directory, and the step's own comment makes keeping the shipping build separate an explicit requirement. Separate directories are the existing, deliberate design.
- **Sharing a `lensweft-journal` release build between the `windows` job and the native bundle:** different target layout (`CARGO_BUILD_TARGET` set vs unset) and the bundle producer is a trust boundary. A cache on the native build would save about 40 s of a 41 s compile, roughly the restore cost.
- **Splitting or shortening the 100 repetitions, relaxing recovery, skipping jobs on partial matches:** coverage and fail-closed semantics are out of scope.
- **Module-aware supplemental scheduling:** the planner is already conservative and the evidence shows the cost is a cache gap, not over-selection.

## Cache budget risk

Repository cache usage is 8.09 GB in 22 entries before this change (limit presumed 10 GB, to be confirmed in repository settings). The new entry is expected near the size of the existing Studio entry (about 1.2 GB) and also carries a copy of the registry cache. Expect LRU eviction of older Studio/windows keys; if a current key is evicted the job falls back to today's cold behavior, not to a failure.

## Measurement protocol (after state NOT MEASURED)

A PR run cannot save caches and restores nothing for the new key, so it behaves as today. After merge: first `main` run saves the new entry (cold); a second `main` run, nightly or PR then shows the effect. Collect with `ci/run_metrics.py` and compare: `cargo test` crate count (450 now; expected a small number for workspace members), the `cargo test` step and Studio job time against the table above, and `Cache hit for: v0-rust-gpui-tests-v1-studio-...` in the log. Do not claim a speedup before that second run.
