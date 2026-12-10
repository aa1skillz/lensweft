# Evidence and acceptance

PASS requires exact test ID, commit, environment, command/fixture, observed result and artifact/log link. FAIL = observed failure; BLOCKED = missing prerequisite; NOT TESTED = absent evidence. Report per-test and gate separately. Linux/headless/reference/hosted Windows Server/interactive Windows 11/Office are distinct. CI build and PE metadata do not prove interactive UX or effect recovery. A PR head result does not by itself prove integration with latest main. Root cause requires evidence; record uncertainty. Use original quality/GATES.md, R2 reliability and R3 interaction/UX acceptance for normative details.

## Performance targets, not measurements

Cold launch <1s; Studio idle <150 MB; coordinator <30 MB; idle CPU <1%; 500 nodes p95 <=16.67ms; 120Hz aspirational; 2k stress; search p95 <50ms; 100k table/timeline; 8h/100 repeats. Record hardware, GPU/driver/Hz/DPI, OS/power, release config, warm/cold, memory definition, sample count/p50/p95/p99 and total process/worker costs. Baseline and investigate repeatable regression, no invented result. Original quality/PERFORMANCE.md defines method. Distinguish stop receipt-to-dispatch latch from cleanup and in-flight effects; never infer external effects were undone.

No release with missing required evidence or unresolved critical unsafe effects. Owner owns release/signing/licensing decisions. Do not use real business data or secrets in public records.
