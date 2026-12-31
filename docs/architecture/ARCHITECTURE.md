# Architecture and module map

Source-aligned map of what exists on `main` and how the parts depend on each other. Verified against `main` `9236017ab5a10a07ceeb9694996f8f8d47a33593`; re-verify against the live SHA before relying on a detail.

## Status vocabulary

Every statement about capability carries one of these labels, here and in the other architecture documents.

| Label | Meaning |
|---|---|
| **MAIN** | Present in this repository at the stated SHA. Reviewable in the tree; says nothing about acceptance. |
| **PRIVATE SOURCE** | Unmerged work outside this tree. A private source PASS applies only to the reviewed source. It establishes no build, execution, independent acceptance or public capability. |
| **PROPOSED** | Target direction or design reference. Not implemented, or implemented only in a non-product reference. Needs review and independent acceptance before it counts. |

Evidence levels are separate and never transfer: source review, producer test, independent QA, mounted GPUI test, hosted CI, interactive Windows 11, Office. See [Definition of Done](../governance/QUALITY_GATES.md#definition-of-done).

## Two workspaces, two toolchains

| Workspace | Path | Toolchain | Contents |
|---|---|---|---|
| Core | repository root (`Cargo.toml`) | Rust 1.99.1 (`rust-toolchain.toml`) | Eleven library crates plus `test-lab/log-trace` |
| Studio | `studio/` (own `Cargo.toml`, `Cargo.lock`) | Rust 1.100.0 (`studio/rust-toolchain.toml`) | GPUI desktop application and two fixture binaries |

Cargo invoked from the root with `--manifest-path studio/Cargo.toml` can select the wrong toolchain. Always `cd studio`. See the [build and test guide](../guides/BUILD_TEST.md).

## Core crates (MAIN)

```mermaid
graph TD
  catalog[lensweft-catalog]
  publication[lensweft-publication]
  editor[lensweft-editor]
  journal[lensweft-journal]
  queue[lensweft-queue]
  wait[lensweft-wait]
  connections[lensweft-connections]
  web[lensweft-web]
  script[lensweft-script]
  runtime[lensweft-runtime]
  recon[lensweft-reconciliation]
  studio[studio / lensweft-studio]
  editor --> catalog
  editor --> publication
  queue --> journal
  queue --> publication
  runtime --> catalog
  runtime --> editor
  runtime --> wait
  runtime --> script
  recon --> runtime
  web --> connections
  studio --> catalog
  studio --> editor
  studio --> publication
  studio --> journal
  studio --> runtime
  studio --> wait
  studio --> script
  studio --> recon
```

Edges are `[dependencies]` in each `Cargo.toml`. `lensweft-reconciliation` also has a dev-dependency on `lensweft-wait`; `test-lab/log-trace` has dev-dependencies on catalog, editor and wait. Studio does **not** depend on `lensweft-queue`.

| Crate | Owns | Does not own |
|---|---|---|
| [`lensweft-catalog`](../../crates/lensweft-catalog/README.md) | Static, generated descriptors: 152 action definitions, 10 structural controls, 439 directed fields; exact `resolve`, `lookup`, EN/VI search, `Availability`. Regenerate with `crates/lensweft-catalog/generate.py` from the approved R3 archive. | Adapters, defaults, execution authority. Every known action reports `Availability::Unsupported`; controls report `Structural`. |
| `lensweft-publication` | Atomic local file publication in an existing parent directory. | Path selection or grants. |
| `lensweft-editor` | Headless structural editing, catalog-checked bindings, typed variables, undo, workflow draft Save. The single mutation path for workflow documents. | UI, execution. |
| [`lensweft-journal`](../../crates/lensweft-journal/README.md) | Local SQLite durable-intent fixture and recovery spike, scoped read step. | Queue policy. |
| [`lensweft-queue`](../../crates/lensweft-queue/README.md) | Transactional admission, coordinator claims, restore quarantine, batch reservation, employee Save verification. | Studio presentation. |
| `lensweft-wait` | Read-only polling of one target and one condition against an action deadline. | Dispatch; a satisfied wait is observation only. |
| `lensweft-connections` | Which host a password or key may be sent to and in which header; its storage in the Windows Credential Manager. Used by `lensweft-web` for request credentials and answer masking, and by the runtime for confirmed web reads. | Network access, the list of connections, consent for a run. |
| `lensweft-web` | One GET request to one https address through WinHTTP, bounded in size and time. Runtime V1 has a step for it (`http.request` version 2), which asks through `Host::web`; Studio gives no such host yet, so every run with that step is refused. | Consent for the host, other methods, following redirects. |
| `lensweft-script` | One JavaScript function in a process of its own: this same program, started again, with QuickJS-NG inside. Values and tables in, values and tables out, with limits for time, memory and data; a stop ends the process. The script gets no files, network, modules or environment. Runtime V1 has a step for it (`script.javascript` version 2), which runs through `Host::script`. | A sandbox against a flaw in the engine itself; rights for files or network. |
| [`lensweft-runtime`](../../crates/lensweft-runtime/README.md) | Bounded portable Text/Date/business adapters, draft simulation, scoped CSV reads, run control, terminal history, Text run session. | Opening files from workflow strings (only a trusted host supplies grants). |
| [`lensweft-reconciliation`](../../crates/lensweft-reconciliation/README.md) | Pure business projections over complete bounded CSV snapshots. | Paths, grants, dispatch, publication. |

## Studio (MAIN)

`studio/` builds three binaries: `lensweft-studio` (the application), `lensweft-inspection` and `lensweft-authoring` (standalone fixtures for the pinned inspection/code-editor components; Studio never launches them). Module names below are relative to `studio/src/` unless a repository path is given.

| Group | Modules | Role |
|---|---|---|
| Document and catalog | `model.rs`, `catalog.rs`, `catalog/action_factory.rs` | Studio document model; Studio's action list with EN/VI labels; the read-only [Action Factory](ACTION_FACTORY.md) projection. |
| Authoring forms | `file_form.rs`, `file_form/` (`factory_rows.rs`, `typed_editors.rs`), `variables.rs`, `binding_lens.rs`, `binding_lens_query.rs`, `portable_draft.rs`, `portable_split_draft.rs`, `portable_json_draft.rs` | Typed binding forms, literal editors, variable references, bounded draft checks. |
| Shell and navigation | `studio.rs`, `workbench.rs`, `adaptive.rs`, `shell_bar.rs`, `rail.rs`, `palette.rs`, `commands.rs`, `camera.rs`, `graph.rs`, `steps_fold.rs`, `library.rs`, `workflow_manager.rs`, `settings.rs`, `preferences.rs`, `onboarding*.rs` | Adaptive workbench, command palette (Ctrl+K), Steps and Flowchart views over one document, library, workspace and preferences. |
| Observation and debugging | `debugger.rs`, `debugger_observation.rs`, `lab_run.rs`, `lab_stop.rs`, `live_presentation.rs`, `wave_k_*.rs`, `floating_*.rs`, `run_presentation.rs`, `terminal_history_view.rs`, `csv_*.rs` | Editor-side Debugger and presentation of bounded observations. These are presentation and test hosts; none launches a product runner. |
| Presentation | `i18n.rs`, `style.rs`, `ui/`, `studio/locales/*.json`, `studio/assets/` | EN/VI resources, theme tokens, HeroGPUI input wrappers and code editor. See [Studio UI](STUDIO_UI.md). |
| Opt-in labs | `invoice.rs`, `csv_step.rs`, `lab_*` | Synthetic in-memory demos and Linux test harnesses. |

Documents are edited only through `lensweft-editor`; preview and observation never mutate. One committed edit is one Undo.

## Verification and operations assets (MAIN)

| Path | Purpose |
|---|---|
| `reliability/reference/` | Portable executable reliability specification (Python). |
| `ci/` and `.github/workflows/` | Impact plan, required gate, evidence verifiers and their tests; see [CI/CD runbook](../governance/CI_CD.md). |
| `test-lab/` | Synthetic native and offline labs (UIA recovery, readback trace, CSV and B06 reads, Windows Studio procedures). |
| `qa/steward/`, `qa/xlsx-proof/` | Independent QA companion pack, business fixtures and the synthetic XLSX proof. |
| `devtools/` | Optional agent and build toolchain (not part of CI). |

## Boundaries that must hold

1. The catalog describes; it never grants. Catalog presence, form authoring, backend availability, simulation and run eligibility are five different questions.
2. Workflow strings are inert data. A path never opens a file; only a trusted host supplies grants and snapshots.
3. The Editor is the sole mutator of workflow documents; Studio presents and routes typed commands.
4. The [Text](../../studio/src/portable_draft.rs) and [Split](../../studio/src/portable_split_draft.rs) checks already call bounded portable adapters for explicit literal drafts. [JSON inspection](../../studio/src/portable_json_draft.rs) assesses syntax and type only. Keep those paths separate from the draft simulation and lab hosts. F5 opens Check, which asks the runner whether a run would begin. No new Runtime caller, queue publisher or execution grant follows from a Studio surface.
5. Native effects follow [G2 foundation](../decisions/G2-FOUNDATION.md): durable intent before dispatch, fencing, independent verification, unknown-effect reconciliation, independent stop.

## Column names in saved table steps

A saved Filter, Validate, Sort, Group, Deduplicate or Join step points at a column with five text tokens: table, provider, schema, revision and column. The first Studio builds kept the name behind those tokens only in the open session, so a reopened workflow could not run until its columns were defined again.

The name is now stored in the last token, after the issued identity: `column_<provider>_<16 hex digits>:<name>`. `ColumnRef::saved_name` is the only reader.

- **Why there.** The workflow codec is closed: any new field makes an older Studio open the file read-only. The column token has always been free text of up to 128 bytes that every version keeps byte for byte, so the file format does not change. The name also travels with copies of the file, with Undo and with the exact bytes that a run pins. A file next to the workflow, or a store on one computer, can get lost or stop matching the workflow, and the provider token is only unique inside one file.
- **Older Studio, newer file.** It opens and saves the file unchanged and, as before, asks for the columns before a run.
- **Newer Studio, older file.** The file stays as it is. Its tokens have no name, so its columns must be chosen again once.
- **Authority.** The name proves nothing. Columns are compared by their issued identity, within one table, schema and revision. While editing, a saved name must also be the present name of that column. One step that gives one identity two names is refused. Two steps may do so (Undo can bring back a step from before a reopening): each reads the column its own name says and never asks the other step. A run looks for a Text column with exactly this name, in the file that the user confirmed for that run, and refuses by column name if there is none. It never falls back to a position or a similar name.
- **Rule for editing after reopening.** Three sentences decide what the editor knows about a table:
  1. *Learned names are only added to.* "Edit table step" and "Define columns" offer the names that the saved steps hold, with a note that they come from the workflow and not from a file. Once an edit or an Apply accepts them, they stay known while the columns are live, also when no step uses them any more, and a column that stays keeps its issued identity. Undo or any other edit of the workflow ends the live columns; what the user gave is then issued anew ("Given once"), and the other names are learned again from the workflow as it is.
  2. *A look that is cancelled leaves nothing.* Known columns, issued identities in use and learned names are the same as before it.
  3. *A name is unclear only if one schema at one revision issued two columns of it.* The same name under another revision or provider is the same column, removed and added again or reopened.
- **What a table then has.** The user's definition decides, also when it is Apply without a change. Otherwise a table has its learned names. The result of a table step follows from its source; if the source can have more columns, or a file is read into the result as well, the learned names of the result are added. If its writers disagree or one of them is unknown, it has its learned names alone. Names travel back from a result to its source only through steps that keep the columns, and only when that result has one writer. No more than 512 names fit; those of the step being edited go first. A Join adds each column of its right table once, also when its result goes back into its own source, and working the tables out again changes nothing.
- **Given once.** What the user said about a table, by hand or by choosing the file of a Read CSV or Read Excel step in its form, is kept for the session (`studio/src/tabular_authoring/given.rs`) and issued anew after an edit that the live columns did not follow. It belongs to one file and one way to read it: if the step names another file, sheet, separator or encoding, its columns are unknown until they are given for that one, and Undo brings the earlier ones back. When such a form is applied, Studio reads the header of the file the way the step does, in the background, if the user has chosen that file in this session. A path that was only typed or came with the workflow is not opened. For one file, what the user defined ("Define columns", also with "From file…") goes before what the file says. The names stay in memory and never go into the workflow by themselves; opening another workflow drops them.
- **Finding the saved choice.** A form shows the saved columns as they are. Each is found by its identity, else by the same issued identity and the same name, else by its name when exactly one column has it. A column that is missing, or whose name is unclear, is named as such, and the form does not stage until the user removes it or corrects the columns. Nothing is put in its place. A column without a saved name is found by its identity only.
- **Limits.** Names over 80 UTF-8 bytes stay in the session only, because Group, Join and Deduplicate accept tokens of at most 128 bytes. The columns of one step share 4096 bytes. When its names do not fit, the step is saved without any of them, so a name never lowers the number of columns a step can use. Studio says so when the step is saved and in its Properties. After reopening, a run refuses a step that lacks even one name, before any step starts, and its columns must be chosen again.

## Typed Sort, Filter, Group, Join, Map columns and Lookup (version 2)

`data.sort@1` and `data.filter@1` compare cells as exact text and stay as they are. In `data.sort@2` and `data.filter@2` each key or rule also says how it reads its column: Text (exact or ignoring case), Number (with its decimal and group sign) or Date (one of the three Parse Date patterns). The step holds this choice. A run never looks at the region of the computer and never guesses. The contract is in `crates/lensweft-editor/src/workflow/typed_table.rs`, the run in `crates/lensweft-runtime/src/runtime_v1/table/typed.rs`.

- **Cells that do not fit.** They are never dropped and never compared as text. Sort puts them after all others, in both directions and in their old order. In Filter a rule is false for such a cell, also "is not"; only "is empty" and "is not empty" look at every cell. The run report counts the empty and the not fitting cells of each key or rule; for "is empty" and "is not empty" every cell fits.
- **Numbers.** Compared exactly at any length. One leading `-` is allowed. Group signs must be in the right places. Any other sign, a space, a no-break space or a currency does not fit.
- **Text.** Every cell fits, also an empty one. Ignoring case uses the Unicode default case folding, the same on every computer. A sort that ignores case follows the Vietnamese alphabet, in a step, in a view of a table and in the summary of a column (`table/alphabet.rs`): a ă â b c d đ e ê … o ô ơ … u ư … y z, then the tones (none, huyền, hỏi, ngã, sắc, nặng) when the letters are the same, so Đà Nẵng stands before Vinh. ASCII signs and digits come before the letters, other signs and scripts after them. A mark typed on its own counts like the letter that has it. Without ignoring case a sort follows the character codes. The rules of Filter, Lookup and If always compare character codes, folded when they ignore case: "between D and E" does not hold for Đà Nẵng.
- **Values of a rule.** Typed in a plain form (`-1234.5`, `2026-01-31`) or taken from a variable: Text for Text, Integer for Number, Date for Date.
- **Group.** `data.group@2` (`typed_table/group.rs`, `table/typed_group.rs`) gives one row for each group, in the order in which their first rows come: up to 32 keys as the first row has them, then 1 to 32 named calculations. Without a key all rows are one group, also when there are none. Keys are text and can ignore case and extra spaces; rows with an empty key share a row (`share`) or are left out (`leave_out`). A calculation counts the rows or the filled cells, or gives the total, the average, the smallest or the largest of a column. Totals are exact at any length and have as many decimal places as the cell with the most; an average is rounded half away from zero to 0 to 10 places. Both are written with the decimal sign of their column and without group signs, so the same reading reads them again. The smallest and the largest stay as the cell is. Empty cells are passed over; a total of none is 0, the others are empty. A cell that does not fit ends the run (`refuse`, `Failure::UnfitCell`, with the counts of all columns in the report), so that no total is silently too small, or is passed over and counted (`pass_over`). `data.group@1` stays as it is.
- **Join.** `data.join@2` (`typed_join.rs` in the same two folders) takes the rows of the left table and adds columns of the right one. Rows belong together when the cells of 1 to 8 pairs of columns all agree, each with another column of the right table. Text can also ignore extra spaces: those at both ends, and each row of them between words counts as one. Numbers and dates are read on each side in their own way. A cell that is empty or does not fit never has a partner. The step says what happens to a left row without a partner (`keep` with empty cells, or `leave_out`) and to one with several (`refuse` ends the run, `first` takes the first in the order of the right table, `every` repeats the row), and which columns it adds: a list in its order, or all but those of the pairs. A name that would be there twice is refused. With `keep` the added columns are Text, because they can have empty cells. The second result has the left rows without a partner, in both cases; `StepTable.right_alone` counts the right ones. The size is known before a row is copied. `data.join@1` stays one to one and exact.
- **Map columns.** `data.map_columns@2` (`typed_table/columns.rs`, `table/columns.rs`) keeps the rows and says which columns the result has, 1 to 128 of them listed. A listed column is one that is there, with its name or a new one; a text of up to 16 parts, each a cell, a typed text or a Text variable; or one calculation (add, subtract, multiply, divide) in the row, with a column on at least one side and a typed number or a whole-number variable on the other. With `leave_out` the result has the listed columns only, in their order; with `keep` every column stays in its place, a listed one under its new name, and the texts and calculations follow at the end. Two columns cannot have one name. A calculation is exact at any length; only `decimals` (0 to 10, required for a division) rounds, half away from zero. Its result is Text, written with the decimal sign of its first column and without group signs. An empty cell gives an empty result. A cell that is no such number, one with more than 200 digits, or a zero to divide by ends the run (`refuse`, `Failure::UnfitCell` with the counts of whole columns, or `Failure::ZeroDivisor` with the name of the variable) or gives an empty result and is counted (`empty`). `data.map_columns@1` stays in the catalog as it is and does not run.
- **Lookup.** `data.lookup@2` (`typed_table/lookup.rs`) finds a row with the rules of a Filter and gives one cell of it to a Text variable, exactly as the cell is written. A column of whole numbers can be given too. When no row fits, the step fails or gives a typed text; when several fit, it fails or takes the first. An empty cell of the row that fits is the answer. A cell over 8192 bytes is refused, as every text between steps. The failures are `NoRow` and `SeveralRows`.
- **Rules of an If.** Beside a Boolean, the condition of `control.if@2` can be 1 to 32 rules (`workflow/if_rules.rs`): each compares one variable (Text, a whole number or a date) with typed values or other variables, by the readings and operators of `data.filter@2`, and all or any of them must hold. They are read in their order until the answer is clear, so an earlier rule can guard a later one: "is not empty" where all must hold, "is empty" where any is enough. A value that is no such number or date is never a quiet "no": it ends the run at the If (`Failure::UnfitValue`), and so does a variable that gives an empty text to look for (`Failure::EmptyPattern`). `RunReport::refused_variable` names the variable. `if_rule_sources` gives the variables that are certainly there at a place. The present Studio form still offers Booleans only and shows rules in words.
- **A loop over rows.** `control.for_each` can go through a DataTable. Its item is then the number of the row as Text, from 1, and each of up to 32 `cells` gives the text of one column in that row to the steps inside. In a file such a loop has `"version":2` and `cells`; a loop without cells has neither. The rows are those from the start of the loop, also when a step inside makes the table anew. The limits are those of every loop: 1,000 rounds and 10,000 steps in a run. The cells count as data of the run, like a table; the texts that the steps inside make count as text, 64 KB in a run, and can end the run in a later round. A table with more rows, or without one of the columns, ends the run at the loop before its first round. `stage_row_loop` and `apply_row_loop` (`predicate_visit/rows.rs`) insert or change it with one Undo. The present Studio form still offers lists only.
- **Try.** `control.try` runs the steps of its `body` up to 5 times, with a wait of up to 60 seconds between. If the last attempt fails, it runs the steps of `catch`, and the run goes on after the node; an empty `catch` passes over the error. A file has `"version":1`, `attempts`, `wait_seconds`, `body` and `catch`, and none of them can be missing. It never catches Stop, the time limit, a file that nobody confirmed or that is outside of the chosen folder, a business exception (also one whose code is empty), or a limit of the whole run: its steps, its texts and its data. A path that could not be verified, such as a missing file, can be caught. More than one attempt needs a body in which every step only computes or reads and asks no question; else the plan is refused with `Failure::NotRepeatable` before the first step. No effect is ever repeated by it. What a failed attempt had set is put back before the next attempt and before `catch`. After the node a variable is available only if both arms make it. `RunReport.caught` names each failure that a run went on after, with the step and the numbers of attempts, and the view must show it also when the run succeeded. There is no Finally, and no form in Studio yet: Studio shows, moves, copies and deletes such a node and runs it, but the Library does not offer it.
- **Subflows.** `control.call` runs the steps of a subflow, which is kept in the same workflow (`crates/lensweft-editor/src/subflow.rs`, at most 64). Its Workflow Inputs are what goes in and its Workflow Outputs what comes out; it sees nothing else of the workflow, and nothing inside outlives the call. A subflow calls only those before it, so none can come back to itself. IDs of steps, variables and subflows are unique in the whole workflow. A file is confirmed for one call: `ReadPlace` has the calls around the step, so two calls of one subflow can read two files, and neither can read that of the other. The report and the events name the step inside. Studio says all of it at the step that calls (`studio/src/subflow_steps.rs`), because that is the one the user sees. Studio shows, runs, moves, copies and deletes a call; it has no form yet to make a subflow or to look inside one. Extraction charges the run for the new call, its input bytes, and any steps needed to initialize writable copies of inputs, so a run close to a limit can stop earlier with the limit’s message. Extraction initializes a writable Text copy only when every possible incoming value fits the Set step’s byte limit. A missing initial value is reported at the call.
- **Sizes.** `RunReport.tables` has the rows and columns of each table that a completed step gave, and the rows it worked on. Of a loop only the last round that began is kept. It holds no cell and no column name, and it stays when a later step fails. The tables themselves are only in `RunReport.outputs`: the declared outputs and, after a whole run that succeeded, each Local table that a step outside of a loop gave and no step reads.
- **First rows.** `RunReport.first_rows` has a short copy of the start of each of these tables: 5 rows, 20 columns, 100 characters of a cell, 4 MB for a run. A completed step whose rows no longer fit is in `tables` but not in `first_rows`; the view must say that they were not kept, not that the step did not run. It is for a look inside only. A failed or stopped run keeps those of its completed steps, so the view has to say how the run ended. The failed step and the later ones have none, also when an earlier round of a loop had completed them. Studio must not offer to copy, export, log or store them, and drops them with the report when the workflow is closed or run again.
- **Up to one step.** `runtime_v1::run_up_to` ends a run after one step, for "run up to this step". `WorkflowDocument::up_to` gives the part of the workflow it uses; Studio reads the questions and files of the run from that part, never from the whole workflow. Nothing later is checked or run, and the rules for files are the same. Around the step, an If runs only the way to it and a loop only its first round. The run is a `PartialRun`: `reached` says whether the step was completed, and Studio must not show the result as one of the whole workflow or of the whole loop.
- **Preview of a step.** `runtime_v1::preview_step` is for the open form of a step. The first call runs the way to it like `run_up_to`; the tables on that way stay in a `StepPreview`, in memory only, and the next calls run only the changed step on them. The host passes a number for its present choice of files; a new choice, like any change before the step, makes everything new, because the same path can then mean another file. The output holds the whole table of the step, so its counts are exact. If a limit is met, the run fails and Studio says that the rows were not counted. `rounds` names the loops of which only the first round was used. Studio runs it in the background, stops it when the form changes, and drops the `StepPreview` when the form or the workflow is closed. No step that acts outside the run may be added to the runtime without excluding it here.
- **Views.** `runtime_v1::view_order` gives the rows of a finished table in the order of one column by the same rules. It is for display: it changes neither the table nor the workflow, and the user chooses how to read the column.
- **Column summary.** `runtime_v1::column_summary` counts what is in one column of a finished table, by the reading the user chose: empty and unfit cells, extra spaces, different values, the most frequent ones, the smallest, the middle and the largest, and ten bars for a picture of numbers or dates. It counts all rows, gives places of rows and no text, and like `view_order` it changes nothing. A large table takes noticeable time, so it belongs in the background.
- **Editing.** Only through the live columns, with one Undo. A version 1 step becomes version 2 only when the user applies such an edit. The present Studio forms still make version 1; Studio shows the settings of a version 2 step as text.

## Formulas

A formula is written as in Excel, with a variable in brackets: `IF([Amount] >= 1000000, "large", "small")`. `crates/lensweft-editor/src/formula.rs` reads the text, writes it back and says where a mistake begins (a byte of the text). Only functions that mean the same as in Excel are there, under their Excel names; there is no function that is only nearly the same. `LEN` counts characters: every Vietnamese letter is one, and so is an emoji, which older versions of Excel count as two.

- **What is saved.** The checked tree with the IDs of its variables, never the text. A renamed variable stays the same one, and the names in the text are those of today. Every part has a type (Text, whole number, Boolean or Date) that is known before a run.
- **The work.** `runtime_v1/formula.rs` sends each function through the action that does the same, so a formula and a workflow made of steps give the same result and have the same limits. `IF` works out only the way it takes; `AND` and `OR` look at all their parts.
- **The step.** `var.set@3` gives a Local or Output variable of the same type the value of its formula. It has no effect outside the run. A formula with `TODAY()` needs the day from the host. The variables in it follow the rules of every other read: they must be given before. `evaluate_formula` gives a form the value without a run. In Studio it is "Calculate a value" (`studio/src/table_form/formula.rs`): one line with suggestions for names and functions, and the result for example values that are never saved.

## Tables as file bytes

`table_file.rs` turns a result table into CSV or `.xlsx` bytes. Studio uses the same staged save and overwrite confirmation for both formats. A workbook for an ordinary result has one sheet. A comparison workbook has a summary and a sheet for each nonempty group available from the run. The summary flags earlier and partial results and source rows the run could not retain. No workflow step uses this writer, and the G2 hold stays in effect.

- **CSV**: UTF-8 with a mark, one of the four delimiters that `csv.read` knows. Every cell stays as it is, and cells that a spreadsheet application could run as a formula are counted.
- **Workbook**: a cell is text unless its column is told to be numbers or dates. A cell that is no such number or date, or a number with more digits than Excel keeps, stays text and is counted. No cell becomes a formula. The same table gives the same bytes. Excel's limits for a cell, a sheet and its name are errors, never a silent cut. Read back in tests by the engine and by an independent library; not opened in Excel yet.

## Questions of a run

`system.confirm@2` (`runtime_v1/ask.rs`) asks the person who started the run. The host shows the question (`Host::person`) and says the answer; the run owns everything else.

- Only an act of the person is a yes. A closed question, or no answer in the time of the step, is a no.
- Stop ends the run at once, also when an answer comes with it, and the question goes away with the run.
- The time that the person takes is not working time of the run, but counts for its longest time. When that ends first, the run times out: this is no answer.
- Without a person to ask, the run is refused before any step. A preview never asks.

Studio has no window for these questions yet. It says that it cannot run the step (`library/run_support.rs`) and gives no person.

## List of runs

`studio/src/run_log.rs` keeps one line for each run in `run-log.json`, beside the preferences: the name of the workflow, when it began, how long it took, how it ended, the step at which it did not go on, the kind of error, the names of the chosen files without their folders, and two row counts. It has no value, answer, path, column name or text of an error. Lines go after 90 days or 1000 runs, and the user can turn the list off and clear it.

- `in_memory_run_entry.rs` follows a run from its start. A run gives exactly one line: with its report, or as stopped when its window, page or workflow is closed first. A setup that never ran gives none.
- **Row counts** are of the whole run or missing: only of a run that finished, and never of a table that a loop made, because the report has the tables of its last round only. `folder` says that files of a chosen folder may have been read too; they are not listed.
- One thread writes. A slow or damaged disk never delays a run; only a closing window waits, at most two seconds.
- The page Earlier runs in Results shows the list, turns it off and clears it. A run that went on after an error in a Try has an ending of its own, so it is never listed as one without errors.

## Target direction (PROPOSED)

The V2.1 direction is modular and additive. These are design intentions, not implemented capability; each needs review, ADR where it changes a boundary, and independent acceptance.

- Extend the read-only Factory to additional typed forms in reviewed increments. Keep the shared Studio host under one integration owner.
- Support disclosure (the five axes) extends from the three forms that show it today to every form the Factory exposes.
- Broader field editing must preserve exact typed values, cancellation and one-step Undo. See the [proposed Factory checks](ACTION_FACTORY.md#proposed-v21-contract-additions).
- An Action extension ABI is **deferred**: no extension package, parallel registry or metadata-driven execution without an ADR and an isolated security and compatibility review.

Verify each path again after its integration commit lands.
