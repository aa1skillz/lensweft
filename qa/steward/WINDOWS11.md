# Native Windows 11 operator acceptance pack

Supplement the existing [Studio lab](../../test-lab/windows/STUDIO.md) and [durable fixture](../../test-lab/windows/DURABLE_FIXTURE.md). The PR #5 native UIA bundle and its README/run-native.cmd are branch-specific until integrated; PR #12 Open/Save cases likewise require that build. Use exact artifacts from their checks, not a mixed DLL/executable directory. Build and model tests on Server/Linux are different evidence. Never test real data, unattended secure desktop or real business apps.

## 10-minute first pass (Vietnamese operator)

1. Download the intended artifact from its GitHub Actions run. Extract a fresh local folder. Record link, BUILD_COMMIT and SHA256SUMS; PowerShell: Get-FileHash .\lensweft-studio.exe -Algorithm SHA256. Compare, do not ignore mismatch. Unsigned development build: proceed only if source and artifact trusted by owner. Do not disable Windows security features.
2. Record Windows edition/build, physical or VM, RAM, GPU, refresh rate, DPI, theme. Open Studio; note first usable window and any crash. Switch Light/Dark and resize. Use a synthetic workflow only.
3. In Then branch insert one Log message: "Đã kiểm tra – mẫu". Switch Flowchart Vertical/Horizontal and Steps; verify the same node, branch and message. Undo once. Open picker, Escape; no edit. Drag from library to a valid slot if supported; cancel/outside/focus loss; no edit until submit.
4. With PR #12 build, open a scratch copy of the existing fixture as Cà phê.lwflow. Insert, Save As to a fresh file, reopen. Cancel Open/Save; try invalid JSON and unsupported schema; edit externally before Save. Expect explicit conflict, no overwritten occupied file, retained dirty edits and undo. Compare before/after hashes. Do not use a valuable original.
5. Wait 60s at idle; run the optional attach-only performance sampler. Record outcome in a copy of REPORT_TEMPLATE.md. Failures should include exact step, expected/actual and sanitized screenshot. Missing controls documented for the spike = NOT TESTED or BLOCKED, not a claimed regression.

## Extended acceptance matrix (run when corresponding capability exists)

| ID | Scope | Expected proof |
| --- | --- | --- |
| W11-01 | Provenance/launch | Hash + commit + exact artifact; native usable window. |
| W11-02 | Pointer/keyboard/picker | Valid target, one command/undo; cancel and stale drop have no mutation. |
| W11-03 | View parity | Steps and vertical/horizontal share body and stable IDs; presentation-only orientation. |
| W11-04 | IME and accessibility | Vietnamese composition, emoji, selection, Narrator names/roles/focus, keyboard alternative and high contrast. |
| W11-05 | Scaling/layout | 100/125/150/200%, narrow 1366x768, monitor transition, no unreachable controls. Compare R3 only at corresponding G3 feature scope (#13). |
| W11-06 | File commands | Unicode path and content, no-clobber, external conflict, failed/cancelled Open, dirty close; byte and revision checks. |
| W11-07 | Slow storage | Controlled synthetic delay/failure; responsiveness, one write, no stale completion, truthful cancellation; relates PR #12 review. |
| W11-08 | Native recovery | Existing #1 supervised 1/100/1000 tests; separate actual native client vs Server; inspect exact receipt, payload, counts and durable evidence. |
| W11-09 | Faults and stop | Independent broker, lost worker vs target, changed focus/modal, session loss, restore quarantine; use only sanctioned synthetic lab fault controls, preserve unknown effects. |
| W11-10 | Repeats/soak | 100 repeats + supervised 8h and counters, no lost events, independent recovery and explicit unresolved states. |
| W11-11 | Office | Licensed Excel/Word versions, template maps, date systems, A4 PDF visual check and source hashes. |
| W11-12 | R3 conformance | Reference screenshots/interaction contracts vs native; identify deviations and limitations, no pixel-only approval. |

For #1: follow the exact native bundle README; default one-item command runs distinct fault cases. Only proceed to 100 and 1,000 after smaller tests pass. Keep fixture foreground where required, no unrelated applications. A timeout is a failure of that run, not proof of a duplicate or no effect. Never retry a possibly applied operation automatically; preserve evidence and reconcile. Current cooperative fixture does not certify full G2. No native results supplied by this pack.
