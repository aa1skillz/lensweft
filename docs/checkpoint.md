# Engineering checkpoint

Resume point for the public repository, verified against GitHub on 2026-12-17. It is a snapshot, not a release verdict, gate result or execution grant. It can lag `main`: always read the live SHA, open PRs and the latest Actions result first (see [AGENTS.md](../AGENTS.md#cold-start-do-in-this-order)). Detailed evidence from earlier checkpoints is preserved byte for byte in [checkpoint-history-2026-12-14.md](checkpoint-history-2026-12-14.md).

## Main at this checkpoint

- `main` = `9236017ab5a10a07ceeb9694996f8f8d47a33593`, tree `ff6f7d6c40c06b0fa584f1af702c2b900f93386f`, the ordinary merge of [PR #171](https://github.com/aa1skillz/lensweft/pull/171) (Studio typed destinations and Single input modes). The commit carries a verified GitHub signature.
- Ordinary push CI [run 49848242064](https://github.com/aa1skillz/lensweft/actions/runs/49848242064) on that commit: success. `plan`, `selftest`, `reference`, `windows`, `fixture`, `studio` and `Required CI Gate` succeeded; `native_uia` was skipped by the impact plan. The scheduled [nightly run 49946331863](https://github.com/aa1skillz/lensweft/actions/runs/49946331863) on the same commit also succeeded. Hosted CI on Linux or Windows Server is distinct from interactive Windows 11 and Office evidence.
- Recent integration, newest first: #171 typed destinations and Single input modes; #170 Studio GPUI test-build cache and offline CI timing evidence; #169 Editor typed authoring bindings and atomic root Boolean If insertion; #168 Split, Lookup and Sanitize routed through the Action Factory; #164–#167 source-qualification batches (Studio and Editor increments). See `git log --first-parent` for the full list.

## What main contains (V2.1 direction)

Only items present in this repository are listed. Each links to the document that owns the contract.

- **Catalog**: 152 action definitions, 10 structural controls and 439 directed fields, generated from the approved R3 archive. Definitions are metadata; `Availability::Unsupported` for every known action means the catalog grants nothing. See [Architecture](architecture/ARCHITECTURE.md).
- **Action Factory**: a read-only projection (`catalog::action_factory::present`) with exact action/version/direction/key identity, consumed by the Studio binding form for Text Trim/Replace/Split/Sanitize filename, Date boundary and Data lookup. See [Action Factory](architecture/ACTION_FACTORY.md).
- **Support disclosure**: for the Text Trim, Text Replace and Date boundary v1 forms Studio shows five separate axes (catalog, authoring, backend, simulation, run eligibility) as read-only text; none grants execution. Other forms do not yet show it. See [Studio UI](architecture/STUDIO_UI.md).
- **Studio** (separate workspace, Rust 1.100.0): structural editing, typed variables, binding forms, Check (F5) that lists what stops a run, inspection and CSV test step on Linux, EN/VI. See [studio/README.md](../studio/README.md).
- **Reliability core** (root workspace, Rust 1.99.1): journal, queue, wait, runtime, reconciliation, editor, publication. G2 remains open.

## Runnable workflows increment (2026-12-23)

Delta to the list above: merged as [PR #212](https://github.com/aa1skillz/lensweft/pull/212), [PR #215](https://github.com/aa1skillz/lensweft/pull/215), [PR #218](https://github.com/aa1skillz/lensweft/pull/218) [PR #220](https://github.com/aa1skillz/lensweft/pull/220), [PR #221](https://github.com/aa1skillz/lensweft/pull/221) and [PR #223](https://github.com/aa1skillz/lensweft/pull/223), extended by the pull request that carries this text. The rest of this file still describes the earlier `main`.

- **Runtime V1**: `runtime_v1` admits and runs 60 action profiles: 45 pure, 6 on tables, 6 that read files, and Log message, Wait and Raise business exception. The pure ones work over typed values (Text, Boolean, Integer, Date, JSON, List of Text), typed If and `ForEach` loops, with item, step, size, Stop and deadline limits. It has no network or application effect and never writes a file. Log entries stay in memory with the run, at most 128 entries and 64 KiB, and are shown however the run ends. Time in a Wait does not count as working time; a run lasts at most 24 hours, and Stop ends a wait at once.
- **File reads**: Read CSV, Read Excel file, Read text, File info, File exists and List files run only when the user has confirmed that file or folder for that step of that run. A path in a workflow is a request, never permission. A path computed in a loop must stay inside a folder the user chose. A file that changes while it is read is refused, and links and network paths are never followed.
- **Larger files**: CSV and Excel files of up to 32 MiB and 2,000,000 cells can be read (before: 1 MiB and 4,096 cells). The cells and texts of an .xlsx file are read by the runtime itself with a strict grammar and fixed limits for memory, depth and tag size; a workbook outside it is refused by name.
- **Save as CSV**: a person can save or copy a result table from the results viewer. It is a command of the user, not an action: a workflow still cannot write a file. The file is written beside its target and then moved over it, existing files need a confirmation, links are refused, cells that a spreadsheet could take for a formula are counted in the message, and closing the window during a save asks first.
- **Editor**: saved loops, typed literals that would be respelled open read-only with their original bytes, and table steps can be authored and re-edited against real columns.
- **Studio**: 34 more Library rows, typed run inputs, run results and summary, workspace layout, recent workflows, table step forms. Loops can be added, edited, moved, copied, deleted, run and followed by item number. Long results open in a paged reader, a run can be watched step by step, and the condition of a saved typed If can be changed in Properties. Plain values are edited in place in Properties, and the Library and Properties say which steps this version can run. That mark informs; it grants nothing.
- **Saved table steps**: Filter, Validate, Sort, Group, Deduplicate and Join save the names of the columns they use, so a reopened workflow runs without defining columns again. A file whose columns do not match is refused by name. Such a step can also be edited after reopening: the form offers the names the workflow holds, says that they do not come from a file, and names a column that is missing or unclear instead of guessing. Columns can still be defined by hand or from a CSV or Excel file.
- **If blocks and Redo**: an If can be moved, copied, cut, pasted and deleted as a whole, with one Undo each; a copy keeps its own inner tables and variables. Redo repeats any step edit that was undone, not only edits of an If.
- **Design**: one 52 px bar in place of the menu row, the toolbar, the icon rail and the status strip; Flowchart, Steps and Results as three views; a design system of tokens and shared parts with one worked example, the Data screen; one field anatomy in Properties. The other screens still have to move to the parts. The rules are in [Studio UI](architecture/STUDIO_UI.md), the plan (PROPOSED) in [UX redesign](architecture/UX_REDESIGN.md).
- **List of runs** ([PR #222](https://github.com/aa1skillz/lensweft/pull/222)): Studio keeps, on this computer and for 90 days, when a workflow ran, how it ended, the names of its files and how many rows it had, never values, rows or paths. Results shows the list. The user can turn it off and remove it.
- **JSON preview core** ([PR #211](https://github.com/aa1skillz/lensweft/pull/211)): selection, projection and disclosure rules; no Studio view yet.
- **UI direction** (Owner, 2026-12-23): the R3 and R4 visual references no longer bind Studio. Layout, components and libraries are the Integrator's choice. Shared model, typed commands, one undo per change, non-mutating previews, accessibility and EN/VI still hold.
- **Refused by design**: a non-empty `timezone` or `locale` on Date parse and Date format, because the Catalog defines no vocabulary for them.
- **NOT TESTED**: interactive Windows 11, screen readers, IME, DPI and Office. G2 and D100 are unchanged.

## Shell, comparison, Python and web reads (2026-12-31)

Delta to the lists above: merged as [PR #318](https://github.com/aa1skillz/lensweft/pull/318), [PR #319](https://github.com/aa1skillz/lensweft/pull/319), [PR #321](https://github.com/aa1skillz/lensweft/pull/321) and [PR #323](https://github.com/aa1skillz/lensweft/pull/323), extended by the pull request that carries this text.

- **Studio shell** (#318): new title bar, panels and canvas controls, a full table view, and per-row comparison data for Compare tables results.
- **Engine for Python and web reads** (#319): a bounded Python run with a pinned base interpreter (virtual environments are refused), and HTTP GET over https to a server the user confirmed, on Windows. Neither can start without a confirmation bound to that one run.
- **Python step in Studio** (#321): form, choice of interpreter on this computer, consent before each run with the warning that the code has the user's rights, Stop, output, errors and an Uncertain end that is never shown as success. 
- **Trying Python, and web reads in Studio** (#323): Try and Run up to work with Python steps, with consent for exactly the steps that may run, and a Try names its sample data. Send HTTP request has a form, connections whose key stays in Windows Credential Manager, and one confirmation per run that names every server and also covers Python. A connection changed after the confirmation is refused. Going-on answers of every prompt count only after the prompt has been on screen; before this, a very fast Tab and Enter could agree to a Python run.
- **Two files become a comparison** (this pull request): CSV or Excel files dropped on Home or on the canvas, or chosen with a button, become reading steps; two files also get a Compare tables step. Studio reads both files, proposes how the rows match with the number of matching rows, shows columns that pair under two names, and names every column that is left out, before anything is added. One undo takes everything back. The Compare form offers the same proposal.
- **Holds**: the Owner lifted the holds on [PR #274](https://github.com/aa1skillz/lensweft/pull/274) (Python) and [PR #280](https://github.com/aa1skillz/lensweft/pull/280) (web GET) on 2026-12-30, with these conditions: independent review and green Windows CI before merge, GET only, and consent for each Python run. Writes or sends to other systems and live browser use stay held.
- **Evidence**: hosted Linux and hosted Windows Server CI on the merged heads. **NOT TESTED**: the Python step and web reads on interactive Windows 11.

## Open gates and holds

- G2 (native reliability) and G3 (full Studio) are **open**. No gate is certified by CI or by this documentation work.
- Interactive Windows 11, accessibility, IME, Office and licensed-Office behavior are **NOT TESTED** for the current `main`. Native retests are **BLOCKED** pending Owner approval of an isolated session.
- Historical Windows 11 D100 remains **FAIL**. Foreground refusal preceded readback at item six. Five of six intents were verified and the trigger remains **INCONCLUSIVE**. Preserve the original store, fencing and foreground guard. No uncertain retry. The separate one-item diagnostic does not clear the [failure](checkpoint-history-2026-12-14.md#reliability-limits-and-next-work). See the [readback lab](../test-lab/readback-trace/README.md).
- F4 and [PR #88](https://github.com/aa1skillz/lensweft/pull/88) (serial evidence decode) remain on hold, as does [PR #83](https://github.com/aa1skillz/lensweft/pull/83) (artifact lifecycle tooling). Keep [PR #28](https://github.com/aa1skillz/lensweft/pull/28) unmerged. Its older checkpoint edits overlap this file.
- **PRIVATE SOURCE** covers unmerged candidate work. Even a source PASS cannot establish a build, independent acceptance or a merged capability. Ask the Owner for custody and unresolved results. Public updates cannot clear private holds.
- No release, signing, production migration, new Runtime caller or execution grant exists. The Owner decides each.

## Next proofs

1. Prioritize the [G2 recovery proof](https://github.com/aa1skillz/lensweft/issues/1). Review offline evidence and readiness while native retesting is blocked. Integrate independently accepted Action and Studio increments on disjoint paths through normal review. Refresh this checkpoint and the [inventory](governance/DOC_INVENTORY.md) at integration.
2. Independent acceptance of each increment at its own level: producer test, independent QA, mounted GPUI, hosted CI. Do not transfer a result between levels.
3. When the Owner approves an isolated native session: Windows 11 interactive evidence, then Office. Until then the statuses above stand.

## How to update this file

Keep it under about 80 lines. Replace the snapshot at each meaningful integration boundary; preserve superseded detail in a dated history file and keep the previous revision traceable. Preserve every red or negative result.
