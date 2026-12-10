# Engineering checkpoint · 2026-12-11

## Resume here

Read [engineering instructions](../AGENTS.md) and the [governance index](governance/README.md). Integration base `6c9dbcb` includes [governance #15](https://github.com/aa1skillz/lensweft/pull/15), [Studio file operations #12](https://github.com/aa1skillz/lensweft/pull/12) and [Steward QA #16](https://github.com/aa1skillz/lensweft/pull/16). Check current main and PR heads before using earlier evidence.

- **G2, next proof.** [PR #5](https://github.com/aa1skillz/lensweft/pull/5), head `40aa3d6`, tested checkout `3a24598`. Hosted Windows Server: 1 and 100 PASS; 1,000 FAIL with a deadline error. The preserved 100-item report has 100 verified and zero duplicates. Reuse the [run](https://github.com/aa1skillz/lensweft/actions/runs/48560735319) and [Steward review](https://github.com/aa1skillz/lensweft/pull/5#issuecomment-7590568156). Diagnostic revision `f531d15`, integrated with main `766177c`, records per-stage costs, distinguishes total and action deadlines, and retains read-only failure evidence after process joins. In [hosted run 48611960566](https://github.com/aa1skillz/lensweft/actions/runs/48611960566), varied amounts, 1 and 100 passed. The 1,000 case stopped on worker COMException during field/window resolution at item 243. Read-only inspection found 243 intents, 242 verified rows, zero duplicates and one absent effect. UIA resolution consumed 357.4 s out of 389.0 s. The next revision batches field discovery once per set/read phase while retaining fresh per-phase resolution, duplicate checks and pre-invoke window validation. In [run 48614695690](https://github.com/aa1skillz/lensweft/actions/runs/48614695690) the 100-item case passed in 49 s; the 1,000 case stopped during resolution of item 119 with HRESULT 0x80010100. The verifier found 118 verified rows, zero duplicates and one absent intent. The follow-up allows at most three attempts on this HRESULT for read-only UIA observations. SetValue and Invoke remain single dispatch. Check retry counts, reconciliation and 1,000-item completion on hosted Windows. The separate varied-amount case uses three Steward fixture values. Preserve durability, deadlines, verification and both fault boundaries. Interactive Windows 11, independent stop, restore quarantine and soak remain open.
- **Studio.** Open/Save/Save As are integrated. The [hosted Windows build](https://github.com/aa1skillz/lensweft/actions/runs/48560744673) passed. Synchronous storage and the external-writer comparison/replace race remain hardening work. Run the [Studio lab](../test-lab/windows/STUDIO.md) on Windows 11. [Issue #13](https://github.com/aa1skillz/lensweft/issues/13) tracks G3 R3 shell, Canvas Layout menu, keyboard/drag and DPI/accessibility conformance.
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
