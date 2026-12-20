# Private Studio-only qualification rollout proposal

Base: main 7a0b9c2b2b992a3637083f944d3e27d2e2e54b5e. No activation or remote changes. Production ci.yml, Required CI Gate, permissions, test invocations and inventory remain unchanged. Default profile is still shadow. Existing general selective profile is not enabled by this proposal.

New explicit opt-in profile `studio-only` accepts only a nonempty diff entirely composed of normalized studio/src/**/*.rs paths. Shared Cargo/toolchain/build inputs, non-Rust assets, docs mixed with Studio, other crates, unknown paths, unavailable diff/graph, nonregular Git entries and non-PR events take FULL fallback. Identity/parent errors and expected-but-missing F4 Oracle still fail closed. Full fallback includes all applicable root/Studio/native groups and F4 Oracle. Eligible selective does not run Oracle in qualification; Production still supplies its applicable Oracle proof. Never report omitted proof as passed.

Future admission requires separate approval: verify current base/profile and unchanged required Production protection; opt only qualification into studio-only. The implementation supports the existing explicit profile input/variable, but no value was changed. Dispatch has no PR diff and therefore runs full. Invalid profile errors are not healed. Shared/mixed fallback is full (without the shadow baseline comparator); default shadow still runs full plus baseline. This rollout patch itself touches CI, so its own PR must run full.

Local validation: 143 CI policy tests with ResourceWarning as error; actionlint and diff-check PASS. Positive single/multiple Studio Rust paths, negative docs/shared/dependency/unknown/mixed/empty/unavailable/dispatch/parent cases, nonregular Git entry and missing Oracle controls included. Existing inventory/outcome/identity negative controls retained. This is a private successor to the #192 general-selective experiment, not a hosted test of this new restricted profile.

Measured #192 paired experiment: signed test base 3d23f99de54b10eef6f7e93778cba91500a677d3, child df1ae6e19db49b9e302f8840dad6262adde9e572, provider56e5483cd1550280ffa5cea16601af7e2ab13828/tree76e816f6326ffc252109e128c22a23f29dbdff51. Child changed only a comment in Studio adaptive.rs. All44 checks passed. Full Shadow50630121945 and selective50630122325 receipts have identical Studio harnesses/features/case names/results/ignored inventory/docs/target: 3 harnesses,517 PASS,1 ignored. Both evidence gates PASS. Full baseline846 PASS/6 ignored,109 harnesses; F4 Oracle2/2. Selective admits only Studio receipts; it does not establish whole-workspace equivalence by itself.

Actual timing from complete jobs API snapshots, one sample, excluding skipped jobs. Wall is first job started to last completed (includes internal scheduling waits, excludes initial queue before first job). Runner minutes are sum job elapsed/60, not billed/OS-multiplied usage:

| Run | Wall seconds | Runner minutes | Studio job seconds |
| --- | ---: | ---: | ---: |
| Production50630121896 |3075|78.90|433|
| Full Shadow50630121945 |3689|189.00|606|
| Selective50630122325 |1169|13.02|518|

Selective was2520s shorter than full Shadow in this sample. Against Production, the workflow wall difference was1906s, but Studio job itself was85s slower. Production ran separate workspace/Oracle proofs while selective omitted unaffected qualification groups. These are different proof sets and runner/cache/scheduling conditions; no general speedup claim or Production replacement. Studio test-harness elapsed selective177.265s versus shadow214.984s; both Studio dependency-cache exact hits, while root Shadow shard/baseline caches missed. Full Production remains required, so end-to-end PR readiness can remain bounded by Production. No timing estimate is substituted for a missing hosted restricted-profile sample.

Evidence URLs: https://github.com/aa1skillz/lensweft/pull/192 ; https://github.com/aa1skillz/lensweft/actions/runs/50630121896 ; https://github.com/aa1skillz/lensweft/actions/runs/50630121945 ; https://github.com/aa1skillz/lensweft/actions/runs/50630122325 . Raw jobs, summary/coverage ZIPs and comparison outputs are in the private handoff package.

Gaps: one comment-only sample on a custom test base, not a behavioral Studio change; custom base does not prove main protection configuration. Production Studio has no directly compared inventory receipt here. No hosted new studio-only profile, cache distribution, cold/warm repeated samples, native Windows11 or product QA. GO private review/local proof only; HOLD rollout/activation until independent review and authorized exact-head hosted evidence.

Rollback: unset the opt-in or restore shadow, retaining Production; revert the isolated patch if desired. Full alone does not restore baseline comparison. No automatic rerun or cleanup of remote refs. No permission, protection, repetition, deadline or safety-proof reduction.
