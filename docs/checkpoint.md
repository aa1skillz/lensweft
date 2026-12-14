# Engineering checkpoint · 2026-12-14

## Resume here

Cris accepted [G2 ADR A, B and C](decisions/G2-FOUNDATION.md) on baseline `fa71d33`. The three Linux review probes reproduced the supplied failures. Astra owns implementation and Steward reviews the PR evidence before merge. G2 remains open. Luna’s Windows 11 session requires separate approval.

### W61 · local integration and Text repair · 2026-12-14

Astra owns `local/w61-integrated-product-current`. Base [main after #118](https://github.com/aa1skillz/lensweft/pull/118)
`523b8c0fc0c6d39b8b0f30674a97248f6ac7f8df`, tree `12541e16e380c65c0d4f9ad04baed25cf4a2641e`.
Source `cc6840d2ce8aa8fa1851a243dd376b7faee005ce`, tree `3a78ea7be9f3ba22485c70eb4c5441fdf14e0e0d`.
Local only. G2 and G3 remain open.

- Replayed [#72](https://github.com/aa1skillz/lensweft/pull/72) `7fdda237`,
  [#73](https://github.com/aa1skillz/lensweft/pull/73) `b912f9c5`, W58 `0fe2522`
  and W59 `021f3c0` on `8d204f4`. Tree `752aec57868f6347726b2f915053fa365a52b438`
  matched W60. Added W56 `a2bbd4e`, retaining both evidence records below.
  Replayed the series on current main after #118 superseded #115–117.
  B02 came from main. No second application of the drafts.
- **PASS** on Ubuntu 24.04.5 aarch64, ext4, Python 3.15.2, Rust 1.99.1
  (Studio 1.100.0), `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0`.
  `cargo test --workspace --locked --offline` passed 266 top-level tests,
  four ignored. `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`
  and editor/runtime all-target Clippy for `x86_64-pc-windows-msvc` passed.
  In Studio, `cargo test --locked --offline` passed 136 Studio, 22 authoring
  and 13 inspection tests, one ignored. Studio all-target Clippy passed
  with warnings denied. Both workspaces passed `cargo fmt --all -- --check`.
  CI policy 116 passed using the W56 command below. `python3 -B devtools/test-r3-lookup.py "$KIT"`
  passed six using the [external pinned master root](governance/R31_REFERENCE.md).
- [Text repair walkthrough](../studio/README.md#repair-a-text-draft-locally).
  Replace, Sanitize filename and Trim support typed authoring and one Undo
  for all bindings. Blank source and empty Find literals block new edits.
  Space patterns and empty replacement are preserved. Existing v1 drafts
  stay repairable, including inactive branches. F5 still refuses all three.
  The separate portable Text adapter on main is unchanged. The draft preview
  oracle passed 64 comparisons and eight refusals. The repair sample refused
  with empty stdout.
- **G2 offline PASS** on the [recorder](../test-lab/readback-trace/README.md#six-item-recorder--offline-review).
  Identical test-lab sources before and after replay. Python 16 passed.
  Both ordinary and synthetic RPC cases passed 19 recorder and five projection
  checks each. Retry decisions only observe existing read-only RPC handling.
  Item six refused at 65 µs after two such decisions, rechecked at 66 µs,
  no return, incomplete. Three .NET 8.0.428 cross-builds passed with the W56
  flags below. Use matching fixture, worker and checker builds.
- **B02 PASS on ext4** at `df6807876f0bfe4fa893c7e8230992392eec57e3`.
  Three invoice, nine Studio CSV, five reconciliation tests and the normalized
  edge oracle passed. **FAIL** reported on tmpfs root. In a scratch copy,
  substituting only the receipt filesystem query with tmpfs reproduced four
  failures. A separate `TMPDIR=/dev/shm` run crosses a mount and failed seven
  Studio CSV and four reconciliation tests. The canonical example returned
  `EXDEV` at `openat2`. No actual tmpfs-root run here. Keep both guards.

**Next:** independent review of the local series, then owner approval before
publication or hosted checks. Hosted W61, interactive Windows 11, accessibility,
IME and Office **NOT TESTED**. Native rerun and nonblocking CSV publication
**BLOCKED**. Historical D100 **FAIL**, cause **INCONCLUSIVE**. Preserve
Attention and the original store. No uncertain retry. Keep #88 and #83 on
hold. Never merge #28.

### CSV delivery · local tests only · 2026-12-14

Astra, base `8d204f4c918e956224e85f26357a09142e7d91bc`, test source `e0626894c6f38e826a4f7ffebcbd03c58624fed9`, tree `df7f238f8c9ad3a028d26bba3a990d34402d0814`. No activation. The [GPUI tests](../studio/src/csv_step_test.rs) defer delivery past a parent swap with unchanged held inode and bytes, a same-length rewrite, Stop, read revocation or session replacement. The [runtime consumer](../crates/lensweft-runtime/tests/reads.rs) also checks cancellation, display revocation and the original deadline.

- **PASS** on Ubuntu 24.04.5 aarch64, ext4. Rust 1.99.1 `cargo test --workspace --locked --offline` passed 227 top-level tests, four ignored. In Studio with Rust 1.100.0, `cargo test --locked --offline --bin lensweft-studio` passed 122, one ignored, including 14 CSV step tests. Formatting and all-target Clippy with warnings denied passed for runtime and Studio.
- **FAIL** for UI responsiveness under injected delay. Run `studio::csv_step::tests::unchanged_delivery_reaches_inspection` alone with `--exact --nocapture --test-threads=1`. With `strace -f -s 0 -tt -T -e trace=pread64` on that test binary the deferred callback took 1.49 ms. Adding `-e inject=pread64:delay_enter=200ms:when=4` gave 202.37 ms. Confirm the syscall ordinal per thread first. The timed six-byte read followed worker exit. One headless pair, no native timing claim.
- **BLOCKED** for nonblocking publication. A local early-release probe delivered a sentinel after all seven invalidations. Release at consumption refused parent replacement, rewrite, Stop, cancellation, either revocation and expiry. A shared mapping changed bytes with unchanged stamp and no immediately readable inotify event. Keep the final comparison and Linux test guard. W60 independently reproduced the blocking read, pre-faulted mapping counterexample and early-release failures. Protect both name and contents through UI receipt. No changes to receipts, retry, fencing or Protocol 6. Windows 11 and Office **NOT TESTED**.

### G2 · W56 local diagnostic candidate · 2026-12-14

Astra owns this offline candidate. Base `8d204f4c918e956224e85f26357a09142e7d91bc`
([main CI passed](https://github.com/aa1skillz/lensweft/actions/runs/49200244786)).
Source `232a0c3ea1840d7d66905c016eff5df75723a3c9`, tree
`f4c6d64a18964f6a1c7ea1976ad2bd18fff12856`. Local only. G2 stays open.

- **PASS** on Ubuntu 24.04 aarch64, Python 3.15.2 and .NET SDK 8.0.428.
  [Offline commands and limits](../test-lab/readback-trace/README.md) cover
  16 baseline tests, 13 recorder checks and four projection tests. Synthetic
  resolve started at 58 µs, refusal at 59, matching recheck at 60, return
  unknown. Delivery at 3 stayed unmapped despite lookup at 5 after alias reuse.
  Separate pinned W44 replay still incomplete, 24,850 µs after observed Destroyed.
- **PASS** cross-build only. Ran `dotnet build` on `test-lab/windows/LensweftQa.csproj`
  and `test-lab/native-uia/LensweftUiaLab.csproj` with
  `-c Release -r win-x64 --self-contained true -p:EnableWindowsTargeting=true -warnaserror`
  using the local package cache (`-p:RestoreSources="$HOME/.nuget/packages" -p:NuGetAudit=false`).
  Rebuilt the lab with `--no-restore -p:DefineConstants=READBACK_TRACE`.
  `RUSTUP_TOOLCHAIN=stable python3 -IB -W error::ResourceWarning -m unittest discover -s ci -p 'test_*.py'`
  passed 116. Hosted checks on this candidate, Studio, interactive Windows 11
  and Office **NOT TESTED**.
- **FAIL** historical D100 at item six. Trigger **INCONCLUSIVE**. Native
  **BLOCKED** pending native readiness review and separate owner approval. The
  recorder bounds evidence only. Cleanup can leave an open generation.
  Preserve the store, Attention, exact guard, independent Stop, fencing,
  durable intent, deadlines and Protocol 6. No uncertain-effect retry.
- Earlier CSV baseline before the delivery tests above. Rust 1.99.1 `cargo test --locked --offline -p lensweft-runtime`
  passed 31 including both queued delivery cases. Studio's Linux test-only
  consumer still compares the file on the UI thread. Keep publication-time
  identity, original deadline, Stop and both revocations until a supervised
  design proves the same guarantees without blocking. No CSV/XLSX activation.

**W60 independent offline acceptance PASS.** Cross-build and synthetic tests
reproduced. Default-off behavior on Windows remains untested. A repeated
read-only RPC observation invalidated the W56 single-sample projection.
W61 records each existing attempt separately as described above.
Review loss handling before a separately scoped native proposal. Keep #88 and
#83 on hold and #28 unmerged.

### Studio Preview 9 · 2026-12-14

[PR #113](https://github.com/aa1skillz/lensweft/pull/113) head `4d7971bdda88e9ac543e3445c4a69ee4e251fb47` passed [PR CI](https://github.com/aa1skillz/lensweft/actions/runs/49194295318) 11/11. Merge `7bfd96b1137f4f007ebd8d3c89c4f3cd03128897` has the tested tree `bba326c76b43660c47a84dca65613d9e93219906`. Only the checkpoint changed after reviewed source `3dc0d8d75dbf920d803907f07ae7d16526d4bcd3`.

[Main CI](https://github.com/aa1skillz/lensweft/actions/runs/49196585214) passed 11/11, including [Required CI Gate](https://github.com/aa1skillz/lensweft/actions/runs/49196585214/job/151352651154). It produced the [internal unsigned Windows x64 ZIP](https://github.com/aa1skillz/lensweft/actions/runs/49196585214/artifacts/16710099247). Verified 10,926,676 bytes against hosted SHA-256 `accdc80e7cd86a38d2569f0a00df734233980e468c10fd9cf964b25a470e1b6b`, all seven entries and CRCs, exact BUILD_COMMIT, README, license, notices, 27/27 static DLL imports, PE32+ AMD64 GUI, PerMonitorV2 and 15 icons. EXE SHA-256 `1da7b1d6b5f003db09b90c9e62f70c869a39ff056b4341edeb506859a71c3972` matches SHA256SUMS. The separate manifest (sorted filenames, SHA-256, two spaces, filename, LF) has SHA-256 `b7dc4d62b84b5c83144678f1ad7e9af6637fefe47c5c3d0320c220aa4bd6e118`. Interactive Windows 11 and Office **NOT TESTED**.

[Try inspection](../studio/README.md#preview-9--inspect-problems-and-results). F5 collects problems across both branches in one traversal up to the first exceeded limit. Click a problem or use ↑/↓ and Enter to select its stable ID in the current view. The same works on completed results after Stop or completion. Esc preserves the selection. Log masking and the original budgets still apply.

- The separate internal examples ZIP (SHA-256 `bea9d9176ae543876fde65b5d040a32f32bec6c01cb0ffffceba6363dc7f2853`) includes a Vietnamese guide and two synthetic drafts. Two additional headless GPUI checks on a test-only copy of the merge passed. `repair_log.lwflow` covers two blank messages, repairing the inactive branch first and undoing one edit across views. `inspect_stop.lwflow` covers Stop → Home → Enter on a partial trace. Both files remained byte-identical.
- Ubuntu aarch64, Rust 1.99.1. `cargo test --locked --offline -p lensweft-runtime -p lensweft-editor -p lensweft-reconciliation` passed 86 tests. Runtime Clippy passed on Linux and for `x86_64-pc-windows-msvc`. Root and Studio formatting passed.
- From `studio/`, Rust 1.100.0. `cargo test --locked --offline --bin lensweft-studio` passed 117 with one manual benchmark ignored. `cargo clippy --locked --offline --all-targets -- -D warnings` passed. The three-blocker Steps fixture selected the second CSV node without a picker, history change or file modification. The 352 × 320 Vietnamese test covered stopped result clicks. Xvfb at 640 × 430 on `8a6a4ac` confirmed End and Enter return to the accepted Flowchart step. A separate Stop → Home regression on eight results reproduced a 262 px jump. The pending tick now exits before scrolling and the regression passes.
- [Offline G2](../test-lab/readback-trace/README.md) passed 16/16 after extracting the synthetic QA bundle from this source. ZIP SHA-256 `ac1de35b4d453d77226e9713bd93e12fa46b219b84812e51759d1bb5bb333e04`, SHA256SUMS digest `c435f3ba68a14be0b4122efdc7693e23e10a4be1243db1c72caf5e097ef1b1be`. Adjacent item 5/6 checks reject cross-item pairing, gaps, excess records and mismatched refusal timing. The interrupted resolve stays incomplete after recheck. Pinned W44 replay separately reports `incomplete=true` and delivery 24,850 µs after observed destruction. D100 **FAIL**, trigger **INCONCLUSIVE**, native **BLOCKED**.

The local item-six recorder above needs native readiness review before any separately authorized native session. CSV Test Step stays Linux test-only. Moving `QueuedDisplay::release` before an unchecked UI queue would lose publication-time identity, Stop, original deadline and both revocation checks. Blocking I/O at UI delivery remains unresolved. G2 and G3 stay open. Keep #88 and #83 on hold. Do not merge #28.

### Studio Preview 8 · 2026-12-14

[PR #112](https://github.com/aa1skillz/lensweft/pull/112) head `e4a03610813c8b437f1a4dc500f5b72f2a518602` passed [PR CI](https://github.com/aa1skillz/lensweft/actions/runs/49189251968) 11/11. Merge `a333795346872acea14b1323abcc5650f9850a9b` has the tested tree `12348f41012ef06a01608ae8edc682f3fb618025`. [Try the sample](../studio/README.md#preview-8--test-the-sample).

[Main CI](https://github.com/aa1skillz/lensweft/actions/runs/49192114263) passed 11/11, including [Required CI Gate](https://github.com/aa1skillz/lensweft/actions/runs/49192114263/job/151335571133), and produced the [unsigned Windows x64 ZIP](https://github.com/aa1skillz/lensweft/actions/runs/49192114263/artifacts/16709127520). Independently checked all 10,919,562 bytes against hosted SHA-256 `a24c1f69841b1006a059f4ae205f52a3f371d054d4427798058da75856a519db`. All seven entries, CRCs, exact BUILD_COMMIT, notice, license, README, DLL imports, PE32+ AMD64 GUI, PerMonitorV2 and 15 icons verified. EXE SHA-256 `b864711fe5465759a4d0ea82f42a69b012a53992332b1273478af84e56875483` matches SHA256SUMS. The separate sorted manifest of all seven entries has SHA-256 `1dc83d609d7658f9822baacb0ac731e55cce2dfea56672274ce7a8c6041e4d7e`.

- Studio creates local Boolean, Text and DataTable variables for compatible outputs via one editor command. F5 validates the entire draft before a separate simulation. Only literal Log and If can enter the bounded runtime plan. Only three public sample messages can appear in results. Stop retains the completed prefix. No grants, live Run, external log or workflow mutation.
- [Office proof](../qa/xlsx-proof/README.md) stays in a separate test workspace. Private pack and action map verified. Linux test with pinned input passed both cases including all three Ledger pairs and the negative fixtures. Existing Decimal B02 and CSV acquisition cap unchanged. XLSX acquisition and disclosure remain **BLOCKED**.
- [Offline QA](../test-lab/readback-trace/README.md) passed 10/10 with `python3 -B -m unittest discover -s test-lab/readback-trace -v`. Pinned W44 replay remains incomplete. Late delivery does not establish the cause of the D100 failure. No native rerun. CSV delayed consumption rejected timeout, replacement, Stop and either revocation. Final UI comparison may still block. No live command until supervised publication preserves all checks.

Ubuntu aarch64, locked offline. Root Rust 1.99.1 `cargo test --workspace --locked --offline` on the pre-masking candidate passed 225 top-level tests, four historical tests ignored. Workspace Clippy and MSVC cross-Clippy for runtime/editor passed. On reviewed source `034bd12fb4faf74bbac5537a08f8bd4870f6ca7c`, `cargo test --locked --offline -p lensweft-runtime -p lensweft-editor -p lensweft-reconciliation` passed 84. Studio Rust 1.100.0 `cargo test --locked --offline --bin lensweft-studio` passed 114 with one manual benchmark ignored. Authoring 19 and inspection 11 passed before the command-order correction. Formatting, Clippy with warnings denied and Studio debug build passed. Xvfb at 940 × 620 confirmed F5, Enter, Stop and three results. At 640 × 430, Ctrl+K opened Variables, created a Boolean and one Undo cleared the dirty marker. This supersedes a failed keyboard test caused by palette reordering and a double activation reproduced with X11 key press and release events.

Windows 11 interactive and Office **NOT TESTED**. Require reviewed resource acquisition and separate disclosure before connecting XLSX.

### Studio Preview 7 · 2026-12-14

Astra integrated W47–W50 on main through `5f49d927e3d6d440676ba0b44d546741bb57eb55`, tree `6d744fcc660d2fc373d24d7b59a33eaf3c666c9e`. G2 and G3 remain open. F4 stays on hold.

**Windows x64 development build.** [Main CI](https://github.com/aa1skillz/lensweft/actions/runs/49147371569) passed 11/11. [Unsigned ZIP](https://github.com/aa1skillz/lensweft/actions/runs/49147371569/artifacts/16690052909) SHA-256 `993021508fab8b556050fb2537f7e6dd6ef01532d09c4275a5566b65ffea9952`. Rechecked 10,878,298 bytes against the hosted digest, all seven entries and CRCs, exact BUILD_COMMIT, notice, README, DLL list, PE32+ AMD64 GUI, PerMonitorV2 and 15 icon sizes. EXE SHA-256 `e184cb7040b8ba1f9b7f36ce2e86637e761820f0c8eacdd79c1044634b67dd98` matches SHA256SUMS. This completes the missing handoff for the already merged changes.

**[Changelog and synthetic walkthrough](../studio/README.md#try-the-invoice-demo).** Launch `lensweft-studio.exe --invoice-demo`. F5 runs B02 on two embedded eight-row CSV tables. Inspect the three matches and five exceptions. Invoice total 321.00 less payment total 349.97 gives −28.97. On I04 the two invoice rows on lines 5 and 6 share one payment on line 5. F2 edits a JSON note. Ctrl+Enter applies it as literal Text. Ctrl+Z outside the editor undoes it. Exception review is simulated and notes are discarded on close. No script, Log action or payment is executed.

Regular Studio supports authoring `file.exists` with a writable Boolean and editing a literal If condition. Neither operation executes the draft. Loop still needs a typed editor model and persistence contract. CSV Test step remains confined to the Linux test harness.

#### Integration evidence

Each PR received independent review. The tested merge tree matched the integrated tree at each step. Every Required CI Gate passed.

| PR | Head | Main merge | Hosted evidence |
| --- | --- | --- | --- |
| [#106](https://github.com/aa1skillz/lensweft/pull/106) · K01 inspection and authoring fixtures | `c8f0c92` | `abe9ea4` | [11 passed](https://github.com/aa1skillz/lensweft/actions/runs/49131295819) |
| [#107](https://github.com/aa1skillz/lensweft/pull/107) · B02 reconciliation | `fda407c` | `8282d69` | [11 passed](https://github.com/aa1skillz/lensweft/actions/runs/49134166951/job/151150748326) |
| [#108](https://github.com/aa1skillz/lensweft/pull/108) · CSV receipt and Linux test isolation | `1b6b9bc` | `65466cb` | [11 passed](https://github.com/aa1skillz/lensweft/actions/runs/49138530844/job/151166538153) |
| [#109](https://github.com/aa1skillz/lensweft/pull/109) · Consent and independent receipt verification | `eeb56c3` | `206c602` | [11 passed](https://github.com/aa1skillz/lensweft/actions/runs/49141436027/job/151172725039) |
| [#110](https://github.com/aa1skillz/lensweft/pull/110) · Action Library, dialogs and keyboard focus | `a049c6b` | `6930d38` | [7 passed](https://github.com/aa1skillz/lensweft/actions/runs/49143721294/job/151177209668), [native UIA skipped](https://github.com/aa1skillz/lensweft/actions/runs/49143721294/job/151174444463) |
| [#111](https://github.com/aa1skillz/lensweft/pull/111) · Data Lens demo and typed authoring | `c34c61a` | `5f49d92` | [11 passed](https://github.com/aa1skillz/lensweft/actions/runs/49144927667/job/151185275126) |

Earlier CSV heads **FAIL** on hosted Windows. On `511f079` eight [B02](https://github.com/aa1skillz/lensweft/actions/runs/49136490369/job/151151402833) and seven [Studio](https://github.com/aa1skillz/lensweft/actions/runs/49136490369/job/151151402868) tests rejected fixture pinning. After correcting directory options, [one snapshot test](https://github.com/aa1skillz/lensweft/actions/runs/49137390363/job/151154499289) still failed at `51c3537`. The logs reported UnverifiedPath without identifying the system call. The final Windows implementation reopens the held leaf after consent with an empty relative NT name, verifies identity and stamp, and retains no-recall and no-reparse. Both jobs passed on the final head.

#### Linux checks · PASS

The combined candidate and integrated tree differ only in the Windows implementation above. Ubuntu aarch64 with locked offline dependencies, root Rust 1.99.1 and Studio Rust 1.100.0.

| Scope | Evidence |
| --- | --- |
| Combined candidate | Root `cargo test --workspace --locked --offline` passed 218 top-level tests with four ignored historical cases. Three additional child summaries are excluded. Studio `cargo test --locked --offline` passed 110 Studio, 19 authoring and 11 inspection tests, with one manual benchmark ignored. Both workspaces passed formatting and all-target Clippy with warnings denied. |
| CI policy | `RUSTUP_TOOLCHAIN=stable python3 -IB -W error::ResourceWarning -m unittest discover -s ci -p 'test_*.py'` passed 116. Journal changes select Studio. |
| W48 | `cargo test --locked --offline -p lensweft-runtime` passed 25. `cargo test --locked --offline -p lensweft-journal --lib read_step -- --test-threads=5` passed five, including child exits after admission and terminal commit. Recovery checks the original identity, revision and approval on a separate read-only connection. Unknown completion never authorizes replay. |
| W49 and W50 | Eight GPUI focus and adaptive cases passed on W49. W50 passed 12 editor cases, 12 reconciliation cases, both invoice tests and the cross-view keyboard test. The [B02 edge comparison](../crates/lensweft-reconciliation/README.md) matched the independent oracle. |
| Integrated source | `cargo build --locked --offline --bin lensweft-studio` in Studio, then `--invoice-demo` under Xvfb at 940 × 620. Inspected both inputs, rejected invalid JSON, applied a note to I04 and returned to the identical image after one Undo. A separate local GPUI probe at 640 × 512 reached If and its Boolean using keyboard events, toggled it and restored a clean draft with one Undo. |

#### Reliability limits and next work

- **FAIL** on historical Windows 11 D100, build `08787f7b02aea58a42860bb6cf67f272a155e1dc`. Foreground refusal before readback at item six. Six intents, five verified, one absent Attention, zero duplicate or unexpected rows. Preserve the original store, exact foreground guard and fencing. No retry.
- **INCONCLUSIVE** trigger. W43 refused startup before intent. W44 operator-click one-item on separate diagnostic `8e915e1f20200adb8f4046b7662a18b1bc528134` **PASS** with 1/1 ACK, quiescence and two consistent recoveries. Offline verification covered 933 manifest entries. One foreground callback arrived 24,850 µs after the recorded main control destruction. Two later focus marks lacked aliases. Keep the trace classified incomplete. Delivery time cannot establish HWND lifetime or transfer identity to D100.
- **BLOCKED** for further native QA until separately authorized with reachable isolated infrastructure and a reviewed diagnostic revision. Next, test late delivery, alias reuse and overflow offline. The one-item diagnostic cannot attribute item six.
- **BLOCKED** for general CSV delivery. The final UI comparison can still stall. Preserve validation at publication while moving blocking work under supervision. Independent Stop and trusted Windows acquisition and journal storage remain prerequisites.
- **NOT TESTED** on Preview 7 for interactive Windows 11, mixed DPI, IME, Narrator, Office, power loss or unattended foreground acceptance. Hosted Windows Server evidence is limited to the named CI jobs.

### B02 portable invoice candidate · 2026-12-13

Astra owns `agent/w46-b02-data-reconciliation`, base `068fac6`, reviewed code
`46ee90243eab9bc969a2bf4121623f78cff0ad62`. Main observed at `5aa2e55`.
The [demo and contract](../crates/lensweft-reconciliation/README.md) cover
the exact R3 pair and Steward edge variant via bounded granted CSV reads.
Independent review reproduced an order-dependent overflow on `8b4f155`.
Widened sums passed re-review, including true overflow and signed cancellation.

Ubuntu 24.04 aarch64, Rust 1.99.1 PASS for
`cargo test --locked --offline -p lensweft-reconciliation` (12),
`cargo test --workspace --locked --offline` (205 top-level, 4 ignored),
`cargo clippy --workspace --locked --offline --all-targets -- -D warnings`,
`cargo fmt --all -- --check`, `cargo audit` and the strict edge comparator.
MSVC cross-check only. Integration owner to verify the combined head before
connecting authorized workflow input and report publication. Studio, interactive
Windows 11 and Office NOT TESTED. G2 remains the critical path. No gate change.

### Batch reservation candidate · 2026-12-12

Base `2109c36`. [ADR B.1](decisions/G2-FOUNDATION.md#b1-durable-business-batch-reservation)
adds an opt-in reservation for the portable employee fixture. Run
`cargo test --locked --offline -p lensweft-queue --lib batch::tests` for two-connection
races, commit-boundary process exits, stale evidence, old-writer refusal, rollback
and quarantined restore. Linux aarch64 passed all 12 focused tests. Independent
synthetic reimport observed 50 expected effects, zero missing or duplicated.
Review the empty-store transition and single-owner target assumption before
integration. Existing populated stores stay on legacy rules. G2 remains open.

### Batch correction under review · 2026-12-12

[Draft #76](https://github.com/aa1skillz/lensweft/pull/76) remains on integration
hold pending independent follow-up. The earlier 12-test result above describes
the initial candidate. Three new regressions failed on `89c4422` and pass after
the correction on main `05a45d4`. Unprepared abandonment, claim-time target
exclusion and in-flight redelivery now have separate assertions. All 25 focused
batch tests passed on Linux aarch64. See [B.1](decisions/G2-FOUNDATION.md#b1-durable-business-batch-reservation)
for the guarded catalog and restore boundary.

Protocol 6 follow-up on `b720bb8` adds the [ADR C](decisions/G2-FOUNDATION.md)
never-issued exception and guards both reservation keys against replacement.
All 36 focused tests passed on Linux aarch64, including the resolution race,
both commit boundaries, claim-time occupancy and quarantined restore. A local
synthetic probe lost the first claim before prepare and explicitly scheduled
one successor. Independent target comparison found all 1,000 expected records
with matching amounts and no extras or duplicates. Prior experimental Format 4
catalogs are inspection-only. Independent targeted review remains required.

In a local release probe with synthetic verified history, median single-row
admission over three samples increased from 11.8 ms at 1,000 records to
1,072.1 ms at 200,000. Single claim and prepare samples went from 8.5 ms each
to 545.5 and 545.0 ms. These fixture timings include full history checks.
Next compare indexed target and item checks against the full scan with the
same corruption, restart and concurrency cases before optimizing. No timing
gate or production throughput claim.

### Foundation integration · 2026-12-12

Six reviewed PRs reached main at `922d5f0`: #65 `24894c5`, #66 `ec4a300`, #68 `dbf6e63`, #67 `8a527f0`, #70 `d178649` and #64 `d71d8ec`. Each passed Required CI Gate. #66 and #68 preserve the same publication commit `beafd1d`. The final layer is [#69](https://github.com/aa1skillz/lensweft/pull/69), retargeted to main after #65 merged. Its integration commit `340cef4` has the exact combined test tree `68b7ec3fd66786b7584ff955b5a6f9798b0a8b3a`. Check its live gate and merge status on resume.

Steward cleared the old-writer verification and abandoned-effect fences, staged restore of four historical catalogs, torn-tail recovery under rollback and the isolated historical-client proof at `9475520`. On Linux aarch64, Rust 1.99.1, the combined tree passed 76 workspace tests, fmt and Clippy with warnings denied. Three harness-only tests are ignored by the default Cargo invocation. The isolated queue rollback harness ran all four historical writers, and the journal rollback test ran the real `fa71d33` binary separately. For an intermediate `efae4ed` journal, run updated recovery before rolling back as described in the journal README.

G2 remains open. Native UIA retry stays disabled. The synthetic lab does not durably prove that an old native grant was never redeemed. Interactive Windows 11, Office and actual power loss remain NOT TESTED. Luna's session requires separate owner approval.

### Earlier candidate review

Steward review set (all based on `fa71d33`, except #69 stacked on #65):

| Scope | PR | Reviewed candidate |
| --- | --- | --- |
| Native grant/stop and coordinator loss | [#67](https://github.com/aa1skillz/lensweft/pull/67) | `8a527f0` |
| Submission identity and monthly regression | [#65](https://github.com/aa1skillz/lensweft/pull/65) | `ad6eb0e` |
| Fenced generation 2 and audited resolution | [#69](https://github.com/aa1skillz/lensweft/pull/69) | `3e8f2a7` |
| Torn-tail evidence, truncation and append completion | [#70](https://github.com/aa1skillz/lensweft/pull/70) | `efae4ed` |
| Restore publication | [#66](https://github.com/aa1skillz/lensweft/pull/66) | `2f1162b` |
| Editor Save and Save As | [#68](https://github.com/aa1skillz/lensweft/pull/68) | `dbf6e63` |

Combined candidate with ADR text at `7cdb6f3`, tree `f6eea6e93c08e5520d0da8edb9fc7804b3aee709`, Ubuntu 24.04.5 aarch64, Rust 1.99.1: `cargo test --workspace --locked` PASS 72 top-level tests, `cargo clippy --workspace --locked --all-targets -- -D warnings` and `cargo fmt --all -- --check` PASS. No integration branch was published. Consult the PR checks for hosted verdicts at each exact head. #66 and #68 share publication commit `beafd1d`. Draft #28 overlaps the editor save path. Actual power loss and interactive Windows 11 remain NOT TESTED.

### QA handoff template

Use this block in the existing issue and link the sanitized report from the checkpoint. Fill the scope and stop condition before assigning an approved session.

- **Request** — issue/PR, exact head, CI run and artifact link/ID, BUILD_COMMIT, ZIP SHA-256 and manifest count/check result.
- **Session** — owner approval and scope, QA role, timestamp/time zone, OS build, filesystem, fresh synthetic store, scenario, exact command/flags, permitted run count and stop condition.
- **Observed** — exit code and run verdict (PASS / FAIL / INCONCLUSIVE), ordinal, last completed stage, admission and foreground classifications, binding match, error class/code and quiescence. For Studio record picker outcome, file hashes and session/Undo state.
- **Reconciliation** — intent, rows, verified, duplicate, unexpected and Attention. Use NOT REPORTED for absent fields. Keep a bounded assertion such as pre-intent refusal distinct from the overall run verdict.
- **Handoff** — distinguish operator-reported evidence from independently checked artifacts. Record remaining NOT TESTED or BLOCKED cases, next proof, owner and approval status. Keep raw logs, identifiers, private paths and stores on the QA machine.

### Core integration update

- [#38](https://github.com/aa1skillz/lensweft/pull/38) merged on main at `aba645ab9124bfca8053a835fa780db19ded5ffa` after the [required gate](https://github.com/aa1skillz/lensweft/actions/runs/48799969902/job/150044901542) passed on `a0d01cae668289155a667970b17a391b0872111a`. Core verified identical Git trees for the PR head, merged main and BUILD_COMMIT `bf408bf03346c3adda5a355f1e160f366055ab57`. The [Win11 bundle](https://github.com/aa1skillz/lensweft/actions/runs/48799969902/artifacts/16529423336) has ZIP SHA-256 `a735e0777493e4f601c0c4ec15bb506d34a51c711b356d71a3b24d1c42da406c` and SHA256SUMS digest `13d5be55db6b5cc7c754cb513f6f17c3cfcfb871d7e291bba78c7c0de25877a6`. All 933 manifest entries and the complete ZIP file set matched. Core verified the three hosted evidence archive digests and ran the completeness check for 500 stop cases and varied/1/100/1000 recovery.
- **G2 remains open.** Windows 11 interactive on this bundle is **NOT TESTED**. A future owner-approved isolated session would run `.\run-native.cmd --default-one-item` once on a fresh synthetic store and stop on every outcome. Keep strict bound-window admission, first refusal, fencing and deadlines. Record the overall exit verdict separately from quiescent reconciliation. No Luna run assigned. Earlier native outcomes below belong to their pinned builds.
- [#59](https://github.com/aa1skillz/lensweft/pull/59) merged as `0c990c9ead544687378864e33a6edfcfd30e2268` after its [required gate](https://github.com/aa1skillz/lensweft/actions/runs/48792371103/job/150015148371) passed. The fixture caller publishes the staged synthetic database after quarantine commits. A failed commit leaves the published path absent and the active ledger intact. Core independently ran all four restore tests on Linux. Production importer, access isolation, emitter quiescence and power-loss proof remain open.
- [#58](https://github.com/aa1skillz/lensweft/pull/58) merged at `f7805df49526b2f56241176b4ccfa167f96b9d8f` after the [required gate](https://github.com/aa1skillz/lensweft/actions/runs/48794716905/job/150026345275) passed on `8805a3914615475a6b2021d0ce4eb6cdc0933970`. The [Studio QA procedure](../test-lab/windows/STUDIO-SAVE-AS.md) covers picker cancellation, refusal of an occupied destination, hashes for both files, Undo and a modified Save to the source. Interactive Windows 11 occupied-destination behavior is NOT TESTED. [#28](https://github.com/aa1skillz/lensweft/pull/28) remains draft and historical OS error 2 remains unresolved.

### Earlier evening handoff

- **SQLite advisory resolved, G2 still open.** [#56](https://github.com/aa1skillz/lensweft/pull/56), head `7f4ec7df1708846a34065b1a2e1e99202aa3a6ee`, merged as `a53c2ca267f7e465d38ff4a662f68b2da47f368d`. Journal/queue now pin rusqlite 0.41.1 → libsqlite3-sys 0.39.1 → SQLite 3.54.1. Linux aarch64 independent source-ID, two real SQLITE_FULL cases and advisory scan PASS; author workspace 56 tests/fmt/clippy PASS. [Run 48784514976](https://github.com/aa1skillz/lensweft/actions/runs/48784514976): all 11 checks including Required CI Gate PASS. Test merge `2cb2884816a637fa9e85e058338ed64c9e1928de` has identical tree to reviewed head. Downloaded build/stop/recovery ZIP digests and shared manifest verified; completeness verifier PASS for 500 stops and varied/1/100/1000 recovery. #47 closed for the dependency fix only. Interactive Windows 11/Office NOT TESTED on this dependency revision. Grouped Dependabot #50 is not accepted by this integration.
- **Historical pre-merge #38 QA report.** Head `9b6388d5da661c67ca0316623e4e25ec308189a4`; [artifact 16517998519](https://github.com/aa1skillz/lensweft/actions/runs/48777186777/artifacts/16517998519), BUILD_COMMIT `e734482b05ed268e2454066dfafd23013c9b915e`, ZIP SHA-256 `d0bf94184babff7c8a5efd9a1c9119a698aa9887455196756e861ae18506ec96`. Luna's owner-supplied [19:24 VN report](https://github.com/aa1skillz/lensweft/issues/1#issuecomment-7620645278): isolated Windows 11, one `--default-one-item`, 933 hashes matched. Overall INCONCLUSIVE exit 7; admission not_ready/other_process before dispatch, ordinal 1, admitted=0. startup_owner launch/after_ready/on_failure=other, before_dispatch=null. After quiescence: no_journal_intents, 0 intent/rows/verified; duplicate/unexpected/Attention NOT REPORTED. Integration verdict is native PASS only for this fail-closed refusal before intent/dispatch, not default automation acceptance. Raw laptop files not inspected by Astra. Historical FAILs stand; foreground cause NOT ESTABLISHED. Existing pinned artifact predates #56 and is not proof of its dependency upgrade. G2 stays open and #28 stays draft. Next native proof requires a separate owner-approved session; no Luna rerun assigned. Astra retains integration ownership and a separate merge decision for #38.


Read [engineering instructions](../AGENTS.md) and the [governance index](governance/README.md). Refreshed main: `aba645ab9124bfca8053a835fa780db19ded5ffa` (#38 native UIA lab), including #31 R3.1 adoption and #32 real SQLite page-exhaustion proof; #27 diagnostics and #29 cross-process fencing remain integrated. Recovery verified live state rather than restarting prior work; see [T3 execution audit](audits/2026-12-11-t3-orchestration.md). [PR #17](https://github.com/aa1skillz/lensweft/pull/17) records byte-for-byte adoption of both owner-supplied instruction files: `AGENTS.md` and `governance/AGENT_PROTOCOL.md`. Reuse those Lean Engineering and quota-aware rules for every delegate and handoff; no duplicate protocol or private capacity data is needed. Recheck live HEAD and work ownership on resume.

- **CI/CD Foundation V2 (delivery infrastructure only; no gate closed).** Integrated into main by merge: A [#39](https://github.com/aa1skillz/lensweft/pull/39) `7b18129` (head `8a5ed15`), B [#41](https://github.com/aa1skillz/lensweft/pull/41) `3c216cc` (`570e4a9`), E [#44](https://github.com/aa1skillz/lensweft/pull/44) `9f9dc0f` (`5a41eff`), C [#43](https://github.com/aa1skillz/lensweft/pull/43) `543c2df` (`0617ad4`), D [#45](https://github.com/aa1skillz/lensweft/pull/45) `5f7d452` (`5514faa`), F [#46](https://github.com/aa1skillz/lensweft/pull/46) `8203bc9` (`45e1722`), orchestrated cutover [#51](https://github.com/aa1skillz/lensweft/pull/51) `42c70c6` (`d316a1a`; PR/push now run the single `Lensweft CI` workflow, legacy workflows are dispatch/call only). First authoritative main run 48771116871 on `42c70c6`: all 11 jobs success, 13 m 18 s, `Required CI Gate` success; caches written by main. Native hosted proof is now build-once, verified bundle, stop and recovery on separate runners; coverage parity proven (same 524 evidence names, 934 bundle files, same PASS lines, same commands, 500 stop cases, varied/1/100/1000 unchanged). Wall time: serial 1315-1655 s (n=4) vs split 827-957 s (n=3, main dispatch on `543c2df` run 48764189015: 879 s); runner-minutes +32%. Studio warm cache 140 s vs 349 s, root job 69 s vs 118 s. Runbook and rollback: [CI/CD runbook](governance/CI_CD.md), [cutover plan](audits/2026-12-11-ci-cutover-plan.md). **Branch protection verified on 2026-12-11.** Classic protection on `main` requires the GitHub Actions check `Required CI Gate` (app 15368) with strict up-to-date checks. GitHub reports no required PR reviews, admin enforcement off, force pushes and deletions disabled, and no applicable rulesets. Core integrates sequentially through PRs. The earlier cutover checklist records the pre-protection state. Dependabot PRs #49/#50/#52 are intentionally unmerged: review individually; #50 (rusqlite) belongs to core engineering under #47. **Security task resolved:** [#47](https://github.com/aa1skillz/lensweft/issues/47) fixed by merged #56; advisory scan PASS without suppression. A subsequent main nightly run has not been verified in this handoff. Residual: single-sample timings, cache hit rate unmeasured, signing/release/SBOM/native Windows 11 acceptance deferred.
- **R3.1 intake and current ownership.** Owner-approved master SHA-256 `718cc3d8deba20e82950754bdb95eaf21899d59e0c97f8750301d4622d128cc3` and embedded original R3 verified; `python3 tools/validate_master.py` PASS (distribution only). Both archives and unchanged extracted kit are private outside the repo; see [durable reference/routing](governance/R31_REFERENCE.md). Local QA handoff `4ae9ef1` is preserved through merged #31. No overlapping native investigation.
- **G2 SQLite page exhaustion — bounded PASS.** [PR #32](https://github.com/aa1skillz/lensweft/pull/32), reviewed head `26ec0dcf8b36b5ba15362ccbbed050f28f9e3815`, merged as `287886856708ca7742b4f8797d61e1a0a1e0ec40` after all three checks PASS and no unresolved review threads. Tests/README only. Actual `SQLITE_FULL` (13) under `max_page_count` proves failed durable intent leaves zero target writes; failed completion after Save preserves spent intent, blocks replay/next claim, and fresh-connection/new-epoch reconciliation after capacity restoration verifies exactly one effect before advancing. Ubuntu 24.04.5 aarch64 / SQLite 3.51.3: author reports queue 25, workspace 56, fmt/clippy PASS; integration reviewer independently ran `cargo test --locked -p lensweft-queue --test employee_save sqlite_full_`: 2 PASS. [Hosted reference](https://github.com/aa1skillz/lensweft/actions/runs/48723254950) and [fixture/Windows checks](https://github.com/aa1skillz/lensweft/actions/runs/48723254849) PASS. Exact commands and scope: [queue evidence](../crates/lensweft-queue/README.md). **NOT TESTED:** filesystem ENOSPC, COMMIT/fsync failure, power loss, Windows 11/UIA/Office. No gate closure. Integration lead owns next VPS proof selection: inspect remaining restore/import/containment contracts and existing tests before assigning a bounded slice; do not repeat this completed proof. Native critical-path next proof remains the isolated schema-3 one-item run below.

- **G2 #1, schema-4 reported failure and opt-in arm control (#38).** Reported Windows 11 artifact `16495626393`, BUILD_COMMIT `26f9c9e89d3db1a26d5221e7bba1be79380af9df`: one item FAIL before SetValue; foreground `other_process` already at after_ready 901222 µs and before_dispatch 2171877 µs, with ready binding match. Refused/recheck 2310413/2310473 µs are the same HWND only across that pair; failure sample 2352421 µs remains other_process. Fixture activated 839983/shown_ready 893194 µs, no lifecycle truncation; fixture-scoped hook captured zero events and released. Quiescent recovery: 1 durable intent, 0 rows/duplicates/unexpected, 1 absent Attention. This is supplied evidence, not a new raw-file inspection. Startup mismatch is observed; cause remains unknown.
- **Historical implementation handoff.** Existing [PR #38](https://github.com/aa1skillz/lensweft/pull/38), branch `agent/g2-window-event-capture`, adds opt-in `run-native.cmd --arm-one-item` from `937ea71` in implementation commit `20b9503`. Integration review additionally rejects arm/emergency-stop flag combinations before scenario dispatch. Synthetic button enables only after hook readiness and bound HWND assignment. One click sample must match the exact binding; timeout/nonmatch exits inconclusive before intent. Default path and worker first-refusal/fencing/recovery remain. Linux Windows-project cross-builds PASS; hosted controls/CI and revision-pinned artifact verification pending. Hosted controls are not native proof. PR remains OPEN for Steward review, no merge authorized here. Luna runs only in a separately owner-approved isolated session; no old-artifact rerun, corporate access, automatic focus or mutation retry. G2 stays open; #28 stays draft. See [arm instructions and limits](../test-lab/native-uia/README.md).
- **G2 P1, schema-3 native QA FAIL (reported evidence).** Existing [issue #1](https://github.com/aa1skillz/lensweft/issues/1) records the independent Windows 11 handoff for artifact `16479252228`, run `48696831064`, BUILD_COMMIT `8094083583fb5eda1dede22af3465f5c09ec156a`; ZIP and all 933 hashes reported verified. One-item exit 1; ordinal 1 root/uia_resolve/foreground_mismatch at `before_readback`, InvalidOperationException `0x80131509`. Both refused/recheck classified `other_fixture_window`; this proves neither equal HWNDs nor root cause. Supervisor wait_entered IOException `0x80131620`. Quiescent reconciliation: 1 durable intent, 0 rows/verified/duplicates/unexpected, 1 absent Attention. **One item FAIL; varied/100 NOT TESTED; 1000 BLOCKED; G2 open.** Raw laptop evidence has not been inspected by this integration review. Supersedes earlier schema-3 NOT TESTED status; prior hosted PASS remains environment-bounded.
- **Single investigation: timing evidence received.** Luna supplied sanitized data from the existing failed schema-3 run, without rerun. Shared-epoch microseconds: last match 1976328; refusal 2333040; recheck 2333179. Fixture deactivation/reactivation intervals 2272442–2274701 and 2331920–2340424, not truncated. Refusal falls 1120 µs into the second interval; recheck follows by 139 µs. These are event observation intervals, not exact foreground dwell or cause. Ready/dispatch/failure samples show expected_window; W1/W2 equality and window relationships/lifecycle remain NOT CAPTURED. Complete sanitized timeline, phase/journal timings and limitations: [bounded reproduction record](audits/2026-12-11-g2-window-reproduction.md), also in existing issue #1. Arithmetic PASS; source remains unchanged from tested native tree. **Cause/reproduction NOT ESTABLISHED.**
- **Selected next slice / Astra owner.** One fixture-process-scoped event capture in the existing one-item harness, correlated with exact refusal and per-field SetValue boundaries; bounded aliases/events with explicit overflow/unavailable flags, root/owner/visibility lookup timestamps and main handle lifecycle. First validate synthetic secondary-form and handle-recreation controls plus unchanged normal SetValue baseline; controls do not prove native cause. No implementation or artifact produced in this evidence handoff. Acceptance and redaction/teardown checks are in the reproduction record. Preserve strict HWND/first refusal, fencing/deadlines/intent; no focus stealing, sleep/debounce or mutation retry. Prior lane is complete; no parallel investigation or new worker started. Native confirmation waits for a reviewed revision-pinned bundle and isolated owner-approved session.
- **G2 #1, pre-intent foreground admission implemented on #38 (test-lab only; owner-approved semantics).** Latest reported native default one-item run (artifact `16513461015`, BUILD_COMMIT `62ebf9dd3b5b2dfe6d9dd014a23a78282bd3cc06`) is FAIL before_set: `other_process` at after_ready, before_dispatch, refusal and recheck; `startup_owner` all `other`; 1 intent, 0 rows, 1 absent Attention. That FAIL stands. On the interactive path (and the armed path after the click) one exact-bound-HWND foreground sample is now taken immediately before each `uia-intent`; only `expected_window` admits. Anything else is INCONCLUSIVE (exit 7, `admission.outcome=not_ready`) with zero intent, SetValue and dispatch. No focus change, sleep, debounce, polling or retry; the worker's strict first-refusal guard, fencing, deadlines and reconciliation are unchanged after admission and admission authorizes nothing later. Hosted keeps `off_hosted` (not foreground acceptance); hosted regressions use injected observations and are **not native proof**. Root cause NOT ESTABLISHED; nothing native re-run for this change; varied/100 NOT TESTED, 1000 BLOCKED; **G2 open**, #28 draft. Semantics: [README](../test-lab/native-uia/README.md#pre-intent-foreground-admission-interactive-path). Opt-in `--default-one-item` (one after-flush scenario, no follow-ons, same admission, not arm) is available for a single owner-approved native case; plain no-flag runs are unchanged. Steward review precedes any Luna handoff.
- **Native access hold preserved.** Do not access the corporate session or change networking; do not rerun the old artifact. After a justified reviewed revision-pinned artifact and owner-approved isolated QA session: fresh one item, stop on FAIL; otherwise varied → 100 → 1,000 sequentially. #28 remains draft, historical Save As failure unresolved; bounded PASS and untested cases remain below.
- **G2 P1, independent Windows 11 failure takes priority.** [Issue #1](https://github.com/aa1skillz/lensweft/issues/1): Windows 11 Pro x64 26300.10075/local NTFS, baseline `5aeddd50fd9a639f4f19477495511f7914563dc9` and PR #23 build `d95ad79db88fc06df0c9c22f2450e30ac1babf3d`. One/varied amounts eventually passed; three 100-item runs failed during `uia_resolve` at 16/6/3, independently reconciled to 15/5/2 saved, zero duplicates/unexpected rows and one absent Attention item each. Worker InvalidOperationException (0x80131509), supervisor IOException (0x80131620); guard unknown, foreground sampling is not root cause. **100 FAIL; 1,000 BLOCKED; G2 open.** Astra owns `fix/g2-uia-guard-diagnostics` from refreshed main. Exact tested Adapter guards inspected; bounded per-worker reason/type/HRESULT context and schema-2 evidence implemented without weakening safety or retrying mutations. Both Windows projects cross-build PASS on Linux. [PR #27](https://github.com/aa1skillz/lensweft/pull/27) implementation head `afbdb17782b41a3084b11bf84bc2b725d99665ee`: four checks PASS. [Hosted run 48690280865](https://github.com/aa1skillz/lensweft/actions/runs/48690280865) PASS; [QA artifact](https://github.com/aa1skillz/lensweft/actions/runs/48690280865/artifacts/16476092368) pins BUILD_COMMIT `cc3c13d35033f08717c18fb343ff1d0ac7fcbec1` (identical source tree). Both artifact ZIP digests and 933 bundle file hashes verified. Eight native guard cases, supervisor-failure preservation, protocol checks, 500 stop cases and hosted 1/varied/100/1,000 recovery PASS. Evidence retained; source review and diagnostic integration are complete; the separate implementation lane retains Windows 11 investigation/QA handoff, and the integration lead retains merge ownership. See [diagnostic audit](audits/2026-12-11-g2-uia-diagnostics.md). The independent run of that artifact is recorded above.
- **G2, earlier hosted evidence.** [PR #5](https://github.com/aa1skillz/lensweft/pull/5), head `315786a3b1c3b7e8bb4b4899a5b55c08065a5b4c`, is merged. [Hosted run 48615902615](https://github.com/aa1skillz/lensweft/actions/runs/48615902615) tested `5aeddd50fd9a639f4f19477495511f7914563dc9`. Its Git tree is identical to main at the reconciliation base `268d8bb`: `5f26d93041cabeb35fa56a55261797bc6d33a8cb`. Varied amounts, 1/100/1,000 items, late write and ambiguous window all PASS on Windows Server 2025, build `10.0.26100.0`. The 1,000-item case independently reconciled twice to 1,000 verified, zero duplicates/unexpected rows/Attention; elapsed 738.901 s. See [reconciliation audit](audits/2026-12-11-g2-reconciliation.md) for exact commands, artifacts, prior failures and limitations. **G2 remains open.** The subsequent hosted independent-stop proof and portable restore guard are integrated below. Remaining proof: interactive stop and fault/security/locking cases, end-to-end restore, production containment and supervised eight-hour native soak. Interactive Windows 11 now has the independent failure reported above; licensed Office remains NOT TESTED. Direct lab access has not been established in this engineering session.
- **Studio.** Open/Save/Save As and the Canvas Layout menu (#18) are integrated. Synchronous storage and the external-writer comparison/replace race remain hardening work. [PR #21](https://github.com/aa1skillz/lensweft/pull/21), head `69934e7bb5f87c03f5749df1f665957905ec2ad1`, restores focus after Undo and routes five buttons through existing typed actions for [#2](https://github.com/aa1skillz/lensweft/issues/2) and [#13](https://github.com/aa1skillz/lensweft/issues/13). Independent source review found no blocker; Linux Studio 7 tests, fmt/clippy/build and native X11 input PASS. Merged as `73e68d88931802d93cde3b8fd292ca329e0b0ba7` after all four checks passed; native file-dialog success is BLOCKED locally by the missing desktop portal. G2 owns no Studio files. Run the [Studio lab](../test-lab/windows/STUDIO.md) on Windows 11 for focus, IME, DPI and accessibility evidence.
- **Developer toolchain.** [PR #19](https://github.com/aa1skillz/lensweft/pull/19), head `c280309230b64ccc604611533c5d1243b9e23146`, merged as `243086d`. It reuses `agent/devtools-toolchain@6196a76` without modifying the original checkout. Independent review fixed x86_64 release URLs; four offline tests, Shellcheck, installed-pin check PASS. Earlier MCP symbols/metadata and 49 core tests through Kache PASS; all three hosted checks PASS on the final head. See [setup](../devtools/README.md) and [verification/limitations](../devtools/VERIFICATION.md). Optional, lazy, development-only; no product dependencies or CI gate changes. Fresh install/Windows bootstrap remain NOT TESTED; Rust Skills license text clarification remains unresolved, no redistribution authorized.
- **Independent stop integrated; G2 remains open.** [PR #23](https://github.com/aa1skillz/lensweft/pull/23), head `1b833ed55c33b0f81d69a576628e6129a9c22aa9`, merged as `3193430` after four checks PASS and evidence review. Hosted [run 48681106211](https://github.com/aa1skillz/lensweft/actions/runs/48681106211) tested merge revision `d95ad79`; 500/500 stop scenarios (five types × 100) and existing varied-amount/1/100/1000 recovery cases PASS. Exact runtime paths match integrated main. See [stop audit and retained evidence](audits/2026-12-11-g2-stop.md). PR watch stopped; no implementation worker active. Integration lead owns next proof: interactive Windows 11 actual hotkey/focus/session matrix and production containment gaps, then end-to-end restore and eight-hour soak. Lab availability remains unestablished; do not rerun or reimplement the completed hosted slice.
- **Restore quarantine integrated.** [PR #24](https://github.com/aa1skillz/lensweft/pull/24), head `06d3f25a07bc759b7e40d69802bb241a851015be`, merged as `66fa348` after independent review and three hosted checks PASS. The durable barrier and fresh epoch commit atomically; pending claims and Save are blocked across restarts; reconciliation does not clear the barrier. On the exact merged revision, Linux aarch64/Rust 1.99.1: `cargo test --workspace --locked` PASS (53 tests), `cargo clippy --workspace --locked --all-targets -- -D warnings` PASS, `cargo fmt --all -- --check` PASS. This is an offline-staged queue API guard, not a restore importer, rollback detector or unquarantine workflow. Caller quiescence and staging remain prerequisites; native Windows 11/Office and power-loss acceptance NOT TESTED.
- **Cross-process fencing proof integrated.** [PR #29](https://github.com/aa1skillz/lensweft/pull/29), head `5f8441160866ffdc16f41674c87a2e677cfdb9fe`, merged as `de3586e` after independent review and three checks PASS. Fresh process epoch takeover while a redeemed permit waits for the target writer causes `StaleEpoch` before any row; intent/receipt/spent permit survive and two recovery reopens retain Attention. Linux aarch64/Rust 1.99.1: 54 workspace tests, fmt/clippy PASS; integration lead independently reran the exact targeted test PASS. Only tests/README changed; not native quiescence or restore-import acceptance.
- **Studio Save As diagnostic handoff.** [Draft PR #28](https://github.com/aa1skillz/lensweft/pull/28), head `556828b727ea49e3014dadee22c69694f22a9109`, remains unmerged pending independent stage/picker reproduction. Five checks PASS, including eight hosted Windows Studio tests. Implementation owner verified [artifact](https://github.com/aa1skillz/lensweft/actions/runs/48693417163/artifacts/16476663902) BUILD_COMMIT at that head, ZIP SHA-256 `c6bf20ad6616c0b7f35f303416d6521bc778f620c2157fa0449f93e7cda03311` and executable hash against package/CI. Root cause NOT ESTABLISHED; diagnostics are not a behavioral fix. Root reservation released after clean handoff. Keep this separate from the G2 UIA investigation.
- **Independent Studio Windows QA, bounded verdict.** Owner-supplied QA evidence for [draft #28](https://github.com/aa1skillz/lensweft/pull/28), BUILD_COMMIT `556828b727ea49e3014dadee22c69694f22a9109`: **bounded native functional PASS** for Open → insert `QA-FIRST` → Save → insert `QA-SECOND` → Save As → retarget → dirty clearing → Undo → reopen. Independent QA verified source preservation and destination contents. The Steward has not inspected the raw laptop files; this entry records the supplied verdict, not a new inspection. The final unchanged Save does **not** prove a subsequent modified write. Occupied-destination no-clobber on the interactive picker remains **NOT TESTED**. Historical OS error 2 remains unresolved; no behavioral fix is claimed. P1/G3 remain open and #28 remains draft. See [issue #2 QA record](https://github.com/aa1skillz/lensweft/issues/2). This documentation handoff starts no implementation or test run and publishes no raw laptop files or private paths.
- **Orchestration verified.** Explicit T3 cross-instance delegation completed one bounded independent #24 review. Agent slots do not represent account quota; independent quota pools and remaining capacity are unverified. No quota telemetry or automatic quota-triggered failover was exposed. Use the [executable procedure and manual fallback](governance/AGENT_PROTOCOL.md#executing-the-protocol-through-t3), with private allocation details outside the repository. Preserve integration capacity; do not default every child to the inherited provider.
- **QA reuse.** [Steward lab](../qa/steward/README.md) contains the performance protocol, Windows operator handoff and business fixtures. Linux `python3 qa/steward/fixtures.py self-test` PASS on `fbcbf34`. The process sampler, licensed Office and native business scenarios need independent evidence.

## Earlier integration evidence

Base commit 4e2c2a0, branch `build/kickoff-r3`. R3 input archive SHA-256 is `7cf6a39fba449d1e3649fe24f39b2a82c8c58dc815078e8f5ee94e8a49a2a512`. The team keeps the complete kit separately and promotes reviewed inputs as needed.

## Architecture and critical path

| Owner | Next proof | Risk and acceptance |
| --- | --- | --- |
| Journal | Persist intent before dispatch, kill after target commit, reopen | A missing acknowledgement leaves an uncertain effect. Recover from stable business key, matching payload, receipt and quiescence. Keep ambiguous items in Attention. |
| Windows fixture | Compile and query the independent non-idempotent WinForms target | An observation must distinguish zero, one matching, conflicting and duplicate records. A noninteractive fixture test exercises storage only. |
| Editor | Commit one validated insertion and undo it in one step | Steps and Flowchart project the same structured workflow. A stale revision or scope invalidates a pending insert. |
| Integration lead | Connect the first two paths through real UIA on Windows 11 ([#1](https://github.com/aa1skillz/lensweft/issues/1)); bind the editor to GPUI ([#2](https://github.com/aa1skillz/lensweft/issues/2)) | Observe actual save, independent stop, worker exit and reconciliation. Measure pointer, IME, accessibility and DPI on the native UI. |

The coordinator owns leases and the journal. The worker owns ephemeral adapter handles. Independent stop must invalidate input grants even if Studio is busy. Select the SQLite build from its linked source ID and fault tests. Freeze persisted formats after the first cross-process recovery case is understood.

R2 governs execution and R3 governs UX. G0/G1 establish feasibility and contracts. G2 requires the native 100/1,000-item processor, fault injection, restore quarantine, stop, import safety and soak. G3 delivers the full native workbench. G4 covers business flows including UIA, ImageClick, browser, Office, JS/Python and data. G5 covers operations and scheduling. G6 covers advanced editing, timeline, templates and diff. G7 requires packaging, signing, performance, security and pilot evidence. PRODUCT_FREEZE remains the complete v1 target.

## Reproducible evidence

| Environment | Command | Observed |
| --- | --- | --- |
| Linux, R3 archive | `python3 tools/validate_starter.py`, `python3 tools/validate_reliability.py`, `python3 ux-r3/validate_ux.py` | PASS static checks, including 152 adapter IDs, 60 acceptance IDs, 24 layout scenes and 35 proposed UX scenarios. |
| Linux, R3 portable reference | `python3 reliability/reference/test_reliability.py` | PASS 17 tests including 1,000 synthetic items and a child exit after target save. |
| Linux, R3 wait/stop simulation | `python3 reliability/reference/test_safety_model.py` | PASS 7 tests. |
| Windows 11 interactive lab and licensed Office | Native QA matrix | NOT TESTED. Lab availability and Office version still open. |

## Resume

Read this file, inspect the open PR and its checks, then the linked issues before claiming work. For each spike record branch, SHA, command, observed outcome, next test and blocker. Obtain the exact kit by its hash and read only the corresponding contract. Keep provider state and private operating details outside the public repository. License, trademark clearance and signing remain open owner decisions.

### Spike integration

The headless editor (`74aa1b7`) and Rust journal (`d67a761`) are integrated into one locked Cargo workspace. Check `cargo test --workspace --locked`. The editor covers five command cases. The journal covers five cases including an actual child exit 57 and two fresh recovery processes. A foreign receipt with identical business fields leaves the intent unresolved. Its synthetic operation fixes the key and expected payload at compile time. The artifact is a development CLI.

Independent review identified three native acceptance requirements for #1:

1. Bind intent to an immutable target-store identity. Reopening another store, failing to acquire its lock, or reading a damaged record must keep the item uncertain.
2. Define the exact business field projection and compare it through an authoritative read-only path. Test one match, conflicting payload and duplicates on both stores. A zero-row read alone cannot authorize a retry.
3. Inject worker loss separately from target loss. Delay the target handler after Invoke to expose late saves. Require proof that outstanding work is quiescent, then reconcile the receipt. Stale form fields and prior status text cannot establish the current item's outcome.

The WinForms fixture (source commit `020f8ab`) is integrated. The hosted Windows workflow builds it and runs `test-lab/windows/smoke-headless.ps1`. Its duplicate-friendly append log and the Rust journal target still run separately. The next acceptance step is the UIA bridge in #1. For the current CI result and downloadable binaries, open the [checks on PR #3](https://github.com/aa1skillz/lensweft/pull/3/checks).

### Queue admission and native integration

PR #3 merged at `00d8ba7`. All three checks passed on head `4677010`. The [Windows build](https://github.com/aa1skillz/lensweft/actions/runs/48550872117) produced the journal CLI and synthetic QA fixture. The journal executable SHA-256 is `1db4e72f6a29f2f20d905a5412237a48c1c9aa9929f39c3a7576a4cc7192bf15`.

The coordinator can stage a bounded batch of employee work items using `lensweft_queue::admit`. Each committed item pins the processor and profile. A conflicting key rolls back the whole batch. Two SQLite writers admitting the same 1,000 synthetic rows must return the same IDs and leave exactly 1,000 pending items after reopen. Reproduce with `cargo test --locked -p lensweft-queue`. This gate covers admission only. The next queue integration consumes these IDs through fenced claims and the durable effect journal.

Parallel work is based on `00d8ba7`: native UIA recovery and lab bundle (#1), native GPUI Studio (#2), and bounded workflow open/save. Inspect each PR's exact revision and CI evidence before integrating. Native Windows 11 acceptance remains outstanding.

### Native UIA recovery slice 1 · issue #1

Branch `agent/native-uia-recovery-slice-1`, slice implementation `5cf2fab`, integrated with main `0d0f707`. The dedicated Native UIA recovery workflow builds the Rust journal, self-contained WinForms fixture and isolated Windows UIA worker, publishes **native-uia-windows11-x64** and attempts 1, 100 and 1,000 employees in order. Each run injects a delayed final Save and worker-only termination after the target flush and before its acknowledgement. Fresh recovery records target identity, exact amount, operation receipt, cardinality and target row number. Locked, absent, foreign, corrupt, conflicting or duplicate evidence stays unresolved. The original portable journal spike keeps its own CLI and files.

Linux verification commands are `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings` and `dotnet build -c Release -p:EnableWindowsTargeting=true -warnaserror` for both Windows projects. The PR's dedicated job records hosted Server build/OS, case counts and recovery output. The extracted bundle records the actual checkout SHA in BUILD_COMMIT. For interactive Windows 11, run the [lab command](../test-lab/native-uia/README.md) and retain the two recovery reports per size. Interactive results, emergency stop/focus fault matrix, restore quarantine and soak are still pending.

Regression coverage in [PR #5](https://github.com/aa1skillz/lensweft/pull/5) includes a post-save clone put back at the original path after a later duplicate. The verifier pins the live directory, manifest and record-file object IDs in addition to the GUID and receipt. Admission refuses a prior matching business key. A previously observed duplicate keeps the item in Attention. Rewriting earlier bytes into the original file objects can hide an **unobserved** duplicate. Quarantine any suspected in-place or whole-volume restore for manual reconciliation against independent evidence. Online restore detection is outside this slice.

After integrating the portable path-swap regression from main `6bcc716`, Linux ran all 15 Rust integration tests, fmt and clippy successfully. Both Windows .NET projects cross-built with zero warnings. The one-item native entry point also checks wrong process/HWND, visible-window ambiguity and a delayed commit after worker exit. Only the hosted run and an interactive lab can supply native execution results.

### Workflow persistence for Studio

Studio can call `lensweft_editor::workflow::open`, dispatch the existing editor commands through an editable `WorkflowDraft`, then call `save` or `save_as`. The R3 v1 slice supports ordered `system.log` v1 nodes with literal Text and nested if/else with literal Boolean. It preserves draft and action versions, stable IDs, labels, group metadata and coordinates for both orientations.

Documents outside the editable subset return their original bytes with a read-only reason. This includes future schema versions, variables, resources, subflows and other bindings or action policies. Import caps UTF-8 JSON at 2 MiB and 64 levels below the root. Save compares the exact last-opened or last-saved bytes, flushes a temporary file in the destination directory and then atomically replaces the file. Save As creates a new file with no clobber. Cross-process writers may race the comparison and rename. Power-loss durability and network or cloud-synced paths need separate verification.

On Linux ARM64 with Rust 1.99.1, `cargo test --workspace --locked` passed 22 tests, including eight persistence tests. `cargo clippy --workspace --locked --all-targets -- -D warnings` and `cargo fmt --all -- --check` passed. Both v1 fixtures validate against the R3 schema. The three R3 examples opened read-only with their original bytes. The 100, 500 and 2,000-node stress files opened as editable and encoded successfully. `cargo check -p lensweft-editor --all-targets --locked --target x86_64-pc-windows-msvc` passed. The next integration check is to wire the native Studio file picker and its editable and read-only states, then exercise Save and Save As on Windows.

After integrating workflow persistence from main b2ce5a8, the combined workspace passed 24 Rust tests on Linux ARM64. Native acceptance is tracked independently. The hosted evidence artifact preserves per-size transcripts including JSON reports. The fixture pre-ack barrier establishes the business fault boundary regardless of when UIA Invoke returns. A varying-amount run and independent checks for each process-identity field remain outstanding.

### Portable employee Save

With a local on-disk queue and a separate target created by `initialize_employee_target`, pass a live claim's lease and target path to `Coordinator::save_employee`. The coordinator commits a single intent for the item, bound to the target file identity and a SHA-256 digest of the immutable admission and publication fields. Dispatch redeems the in-memory permit once in the journal and checks the live lease again after obtaining the target writer lock. The synthetic target stores the employee ID, the exact JSON array of name, start month and amount, and the intent receipt.

Verification independently reopens the bound target read-only. Exactly one matching record allows the target record ID, verification time and succeeded attempt to commit together. After process loss, start a new epoch, load the outstanding claim, call `quarantine_lost` on a processing attempt, then `reconcile_employee_save`. Absent, unreadable or conflicting evidence keeps the item in Attention and blocks the next claim. An attempt from the earlier schema retains its original fields and has no synthesized intent.

Run `cargo test --locked -p lensweft-queue` for both process-exit boundaries, fencing, transaction faults, target replacement and migration. This fixture assumes a dedicated local directory with stable paths during each call, a trusted coordinator and a synchronous target. Windows UIA, independent native worker stop, restore quarantine and power-loss durability need separate evidence.

### Native GPUI Studio for #2

[PR #8](https://github.com/aa1skillz/lensweft/pull/8) uses branch `agent/windows-native-gpui-studio`. Initial implementation commit `04036317bf939817444e172c1ccfdb58ad0c8369` started on `00d8ba7`. The branch incorporates merged main through `b2ce5a8cce2880fe196b1d67ff46d2610a41aa2f`. The Studio workflow checks out the PR head directly and writes that exact SHA to the artifact's `BUILD_COMMIT`.

Studio shares the existing `EditorSession` across vertical and horizontal Flowchart and Steps. The bundled R3 `system.log` v1 definition supplies the action and field labels. Main, Then and Else slots preserve stable anchors and revisions. Pointer, keyboard and catalog drag lead to the same configuration form. Submitting creates one undo entry. Escape discards pending configuration. A drag started against an older draft cannot configure a new slot. Studio keeps the example in memory. Wiring the merged file persistence, general action search, reorder, redo, zoom, free layout and runtime execution is outside this slice.

| Environment | Command or evidence | Outcome |
| --- | --- | --- |
| Linux ARM64, Rust 1.99.1 | `cargo test --workspace --locked` | PASS 22 tests on the integrated base. |
| Linux ARM64, Rust 1.100.0 | From `studio/`, `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `CARGO_PROFILE_DEV_DEBUG=0 cargo test --locked` | Three Studio tests cover semantic slot parity in both orientations, branch insertion/undo across views and stale drop rejection. |
| Linux ARM64, dependency audit | From `studio/`, `cargo audit --file Cargo.lock --json` and `cargo-about 0.9.3 generate --locked --fail about.hbs` | No RustSec vulnerability advisories at database commit `b6bd079d7ce4e1ea314929f0f34728f9a4bef488`. Five unmaintained warnings in the complete lockfile; see the PR for Windows-target intersection. Only `ttf-parser` 0.25.1 (`RUSTSEC-2026-0192`) is present in the Windows x64 normal/build tree. Notices generated for that target. |
| Linux ARM64, X11, Xvfb and Mesa software rendering | `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked` and native input driven via `xdotool` | Opened both themes. Confirmed pointer and keyboard insertion, required-message validation, Then branch parity across orientations and Steps, Escape, one-step undo and stale drag rejection after an undo during the drag. |
| GitHub-hosted Windows Server 2025 x64 | From `studio/`, `cargo test --release --locked`, `cargo build --release --locked` and PE header/import checks | See the [PR checks](https://github.com/aa1skillz/lensweft/pull/8/checks) and artifact `lensweft-studio-dev-windows-x64` for the exact revision and checksums. |
| Windows 11 interactive lab | `test-lab/windows/STUDIO.md` | NOT TESTED. Record actual pointer, keyboard focus, drag cancellation, IME, DPI, taskbar icon and Narrator behavior with the packaged binary. |

GPUI, its platform selector and Windows/D3D11 backend are locked to crates.io 0.3.0, upstream `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9` (Apache-2.0). The Studio workspace pins upstream's Rust 1.100.0 independently of core and needs the Windows SDK shader compiler on the standard hosted runner. Bundled R3 assets and the native input adaptation are documented in `studio/README.md`.

The [initial hosted run](https://github.com/aa1skillz/lensweft/actions/runs/48555681042) compiled the GPUI Windows crates and reached the linker. It hit CVT1100/LNK1123 because the Studio and GPUI both embedded manifest resource ID 1. The Studio resource now contains only the R3 icon. GPUI supplies the manifest, which the packaging job extracts and checks for PerMonitorV2.

The [subsequent Windows run](https://github.com/aa1skillz/lensweft/actions/runs/48556676432) passed the three release tests and built the GUI executable from `6f58617ab2bb5e62943132d79e9c4e0fd74c89e0`. The packaging step reached manifest extraction and failed on positional PowerShell argument binding. The workflow now passes the manifest path and expected DPI value as named arguments. Exact final packaging evidence and download are recorded in PR #8.
