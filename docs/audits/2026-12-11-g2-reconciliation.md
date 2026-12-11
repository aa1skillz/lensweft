# G2 integration evidence reconciliation

Date: 2026-12-11. Owner: engineering integration lead. Gate: G2 **OPEN**.

## Revisions and adopted instructions

`git fetch origin` confirmed main `268d8bb4b8d6584df5e51d89ee40422776e4c623`.
The clean local main was fast-forwarded from `766177c`. No open PRs or running
prior delegated tasks were found at reconciliation start. #5 and #18 are merged;
issues #1, #2 and #13 remain open.

[PR #17](https://github.com/aa1skillz/lensweft/pull/17) states both owner-provided
instruction files were verified byte-for-byte. Its `3669f386d95ea0f63ee2b0c4e2c23ead270ee6a4`
persists them in [AGENTS.md](../../AGENTS.md) and
[AGENT_PROTOCOL.md](../governance/AGENT_PROTOCOL.md). Both were read and reused;
no additional protocol copy was created. Quota data is not available from the
current harness capability listing: use bounded resumable tasks, preserve review
capacity and keep private operating data out of the repository.

## Hosted evidence recovered and verified

[PR #5](https://github.com/aa1skillz/lensweft/pull/5) head:
`315786a3b1c3b7e8bb4b4899a5b55c08065a5b4c`. Four checks passed: recovery,
reference, windows and fixture. The [recovery run](https://github.com/aa1skillz/lensweft/actions/runs/48615902615)
tested merge checkout `5aeddd50fd9a639f4f19477495511f7914563dc9`.
`gh api repos/aa1skillz/lensweft/commits/5aeddd5` returns tree
`5f26d93041cabeb35fa56a55261797bc6d33a8cb`; `git rev-parse '268d8bb^{tree}'`
returns the same tree. Thus the tested source equals main, despite differing
commit IDs. No source integration gap requires a duplicate native run.

Environment: GitHub-hosted Windows Server 2025 x64, reported OS `10.0.26100.0`.
Commands from `.github/workflows/native-uia.yml`, after locked release Rust build
and self-contained .NET publish:

```powershell
./bundle/lab/LensweftUiaLab.exe --hosted --varied-amounts $evidenceArg
./bundle/lab/LensweftUiaLab.exe --hosted 1 $evidenceArg
./bundle/lab/LensweftUiaLab.exe --hosted 100 $evidenceArg
./bundle/lab/LensweftUiaLab.exe --hosted 1000 $evidenceArg
```

`$evidenceArg` is `--evidence-dir=<hosted-evidence directory>`.
The artifact was downloaded using
`gh run download 48615902615 -R aa1skillz/lensweft -n native-uia-hosted-evidence`.
Sanitized original summaries and transcripts are preserved [here](evidence/48615902615/),
with per-file SHA256SUMS, before hosted retention expires.

| Scenario | Expected / observed | Outcome |
| --- | --- | --- |
| after-flush 1, 100, 1,000 | Two fresh recovery processes each report count matching intents/rows/verified, zero duplicates, unexpected rows and Attention. All three match. | PASS |
| varied amounts, 3 | Exact fixture amount strings, two matching clean recovery reports. | PASS |
| worker loss before late target write | Worker exits, target remains alive, commits later; both recovery reports verify one row, no duplicate. | PASS |
| ambiguous window | Worker refuses; zero rows and unresolved `absent` intent retained. | PASS |

All six summaries report quiescence. The 1,000-item scenario elapsed
738900.9482 ms; this is one observed run, not a throughput guarantee.
These scenarios do not establish stop latency or 100 repetitions.

- [Evidence artifact 16439990872](https://github.com/aa1skillz/lensweft/actions/runs/48615902615/artifacts/16439990872), published digest `85d858d636d21f02301d4799b148cc9f43713c1bcc3f6646c4734f9741595215`.
- [Executable Windows 11 lab bundle 16438771208](https://github.com/aa1skillz/lensweft/actions/runs/48615902615/artifacts/16438771208), published digest `a7cb77c79cd19ebf85d532859d97d2c588aaca1348bbc7d3dd5942791af7d642`. Follow its BUILD_COMMIT/SHA256SUMS and [operator instructions](../../test-lab/native-uia/README.md); do not mix binaries across builds.

Prior FAIL evidence remains valid for its revisions: [48560735319](https://github.com/aa1skillz/lensweft/actions/runs/48560735319)
hit the 1,000-item deadline; [48611960566](https://github.com/aa1skillz/lensweft/actions/runs/48611960566)
stopped at item 243 and [48614695690](https://github.com/aa1skillz/lensweft/actions/runs/48614695690)
at item 119 during UIA observation. The final implementation batches discovery
per phase and bounds read-only retries for HRESULT 0x80010100 to three attempts.
SetValue and Invoke remain single-dispatch. The [Steward findings](https://github.com/aa1skillz/lensweft/pull/5#issuecomment-7590568156)
remain relevant to later native stress and performance work.

## Local integration verification

Source revision `268d8bb4b8d6584df5e51d89ee40422776e4c623`, Linux aarch64,
Rust `1.99.1 (58cf8f9c3 2026-10-13)`. Only documentation changed while testing.

| Command | Expected / observed | Outcome |
| --- | --- | --- |
| `cargo test --workspace --locked` | 49 tests, zero failures. | PASS |
| `cargo fmt --all -- --check` | No formatting differences. | PASS |
| `cargo clippy --workspace --locked --all-targets -- -D warnings` | No warnings/errors. | PASS |
| `python3 reliability/reference/test_reliability.py` | 17 tests including crash, duplicate, stale worker and restore model cases. | PASS |
| `python3 reliability/reference/test_safety_model.py` | 7 model tests. | PASS |
| `python3 qa/steward/fixtures.py self-test` | Determinism, counts, Decimal totals, strict comparison and no-clobber. Product NOT TESTED by this fixture check. | PASS |

## Remaining acceptance and ownership

1. G2 implementation lane: independent stop while Studio/control thread or adapter
   is blocked; latched stop invalidates grants, stale requests cannot dispatch,
   owned worker teardown has deadlines, uncertain effects remain reconcilable.
   Engineering lead independently reviews the critical change before integration.
2. Follow-on G2: restore quarantine (including in-place/volume rollback), focus and
   session changes, ambiguous selectors, uncertain effects, bounded import,
   secrets disclosure, authenticated local IPC and cross-workspace/session locks.
   Reference-model PASS is not implementation acceptance.
3. Native repeats/soak: reproducible 100 repetitions, then supervised eight-hour
   Windows 11 run with process/resource/latency counters and independent evidence.
   These are **NOT TESTED**. Actual interactive Windows 11 access and licensed
   Office prerequisites are **BLOCKED** in this session; no credential workaround.
4. Independent Studio lane: functional command consistency/keyboard accessibility
   under #2/#13; follow R3 shared model, typed commands, stable IDs and one undo.
5. Toolchain lane: inspect/reuse local `agent/devtools-toolchain@6196a76`, validate
   on current main and submit a reviewed optional development-only integration.

Each lane must carry the adopted protocol into its exact-SHA handoff. No G2,
production readiness, licensing or release decision is implied by this audit.
