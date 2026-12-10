# Performance lab · measurement before optimization

Canonical targets: R3 quality/PERFORMANCE.md (not observed measurements). Use Windows 11 x64 office-class physical machine (16 GB, SSD, iGPU; additionally 8 GB) and separately label VM/hosted Server results. Record exact artifact SHA-256, BUILD_COMMIT, source tree/merge status, release optimization, OS, CPU, RAM, GPU/driver, monitor Hz/DPI, power mode, storage, workload and sample count. Do not publish machine identifiers or private trace data. Keep same setup for before/after; run a repeatable baseline before adding regression thresholds. A >10% repeatable deterioration merits investigation, not automatic failure from noisy CI.

| ID | Target from R3 | Evidence method |
| --- | --- | --- |
| PERF-01 | Cold start <1s to first usable window | 10+ cold-policy and 20+ warm launches; record launch and first actionable UI separately (instrumented monotonic event or recorded input response). Visible window alone is not usable. Report p50/p95/p99, sample count and cache policy. |
| PERF-02 | Studio idle <150 MB private/working; idle CPU <1% total | Settle 60s, sample next 60s at 1s intervals, no interaction; report both bytes, final/peak and normalized CPU; GPU separate. |
| PERF-03 | Coordinator idle <30 MB private | Measure alone and with Studio/worker; no process-tree omissions. |
| PERF-04 | 500 nodes p95 frame <=16.67ms; 120Hz aspirational <=8.33ms | Use R3 stress fixture. Fixed pan/zoom/drag sequence; WPR/WPA or GPUI frame instrumentation, frame timestamps, dropped frames and input-to-visible latency. |
| PERF-05 | 2,000 nodes responsive, no freeze | Repeat navigation, selection, view switch; p95/p99 and longest stall, not promised 120Hz. |
| PERF-06 | Search p95 <50ms | Full registry, same fixed query set EN/VI including empty/no-match, 30+ warm queries; query-to-visible results. |
| PERF-07 | Data Lens and timeline 100k rows/events | Use R3 generated data, scroll/filter/zoom, event count, bounded memory and IPC. |
| PERF-08 | Library 1k workflows; files 10k | Incremental indexing and cancellation; no full parse at startup; bounded memory. |
| PERF-09 | Native 100/1,000 items and 100 repeats + 8h supervised soak | Use #1 lab, phase timing, p50/p95/p99, progress, queue age, unknown count, DB checkpoint backlog, handles/threads/memory. Separate fixture overhead from product. |
| PERF-10 | Stop receipt-to-dispatch latch p95 250ms target | Separate OS hotkey delivery, dispatch latch, in-flight effects, child cleanup; cannot retract already dispatched input. |
| PERF-11 | Adapter budgets | R3 Excel 100–1,000 (bulk COM vs cell, correctness first), browser 100 operations including child memory, image 1080p/4K + ROI and match errors, scripts cold/warm/limits/cleanup. |

Do not infer FPS, GPU memory, input latency, startup readiness or a gate PASS from process counters. Use Microsoft WPR/WPA for system/CPU/GPU analysis; manual sampling is a lightweight early baseline, not ETW. Official references:
https://learn.microsoft.com/en-us/windows-hardware/test/wpt/introduction-to-wpr
https://learn.microsoft.com/en-us/dotnet/api/system.diagnostics.process.privatememorysize64
https://learn.microsoft.com/en-us/dotnet/api/system.diagnostics.process.workingset64

## Attach-only process sampler

Open the intended verified EXE yourself, then use Task Manager Details to find its PID. Extract BUILD_COMMIT and SHA256SUMS from the same artifact; compare actual executable hash locally. In ordinary PowerShell (not admin unless normal access requires it; never bypass execution policy), run from repo root, replacing values:

    .\qa\steward\collect-process.ps1 -ProcessId 1234 -BuildCommit FULL_COMMIT_SHA -ArtifactSha256 FULL_EXE_SHA256 -HostClass physical -Scenario idle -OutDir .\scratch\idle-01

The collector verifies the on-disk executable hash at attach and the process start time while sampling; it cannot prove bytes already loaded in memory or that the supplied commit label is authentic. Capture after 60s settled. Use -DurationSeconds 28800 for supervised soak with -IntervalMs 5000, if safe to leave the synthetic lab running. Capture each relevant worker separately and align times; use ETW/system accounting for total with shared memory and GPU, not a naive working-set sum.

Writes samples.csv and summary.json to a new explicit directory. CPU percent = delta process CPU seconds / wall seconds / logical CPU count visible to collector ×100; also report one-core-equivalent percentage. Private bytes and working set are distinct (shared pages can appear in multiple processes). MB target is reported in bytes; report unit convention. Counter collection overhead, host noise, sampling gaps and process exit must be considered. A partial run is not a complete measurement. The tool never launches, injects, kills, modifies priority or changes target state. Do not upload raw system traces without review.

Status: PowerShell collector Windows execution NOT TESTED by steward; first native baseline pending. No synthetic benchmark results claimed.
