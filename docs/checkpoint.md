# Engineering checkpoint · 2026-12-10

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
