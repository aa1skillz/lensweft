# UX redesign: every screen, and how it should be

Status: **PROPOSED**. Nothing here is built, merged or accepted. Base: `main` `ab270920`, 2026-12-24.

How this was made: reading the source of every screen, looking at captured frames (Linux, English and Vietnamese, light and dark, down to 640 x 430) and at photos of the Windows build. No user was watched and nothing was built. The look is decided separately; this document is about structure, flow, words and missing functions.

Sketches are HTML files kept with the design material outside this repository. This document names them like `table-filter`. Each has buttons for its states, for dark, and for words that are 40 % longer.

## The short version

The main problem is not the styling. An office worker with a file cannot get from the file to a correct answer without learning how the program works inside.

1. **Table steps can give a wrong answer without a word.** Cells are compared as text, so sorting an amount puts 100 before 9 (`crates/lensweft-runtime/src/runtime_v1/table.rs`).
2. **Table steps are hidden** until the person has created an empty result table and defined the columns by hand. Nothing says so (`sort_picker.rs`, `predicate_picker.rs`: the offer returns nothing).
3. **Results vanish** after any edit, and editing is locked while they are open.
4. **A file chosen a moment ago must be confirmed again** for every run.
5. **Six surfaces answer one question**, "does it work?": Test draft, Draft review, Debugger, Live execution, Problems, History.

Five rules follow. They decide most details below.

- The workspace never disappears. A form is a sheet beside the flowchart; a dialog lies over it.
- Every step makes its own result. Nobody creates an empty variable first.
- A form shows what will come out before it is applied. A preview changes nothing.
- One form, one Apply, one Undo.
- A message stands where the problem is, says what happened, and offers one way on.

## 1. Inventory and verdicts

### Important screens

**Workspace** (always). Verdict: **redesign**, already under way. Five rows of chrome surround the canvas: menu and tabs, toolbar, panel tabs, canvas footer, status bar; a 78 px rail holds two entries. The target is one bar: name and saved state, File, Undo, Redo, the views Flowchart / Steps / Results, then Data, Check, Run. The rail and the status bar go. The deeper fault is in `studio.rs` `render()`: run, layout preview, JSON editor, Where used, Variables, Test, Live execution and Debugger each replace the whole window. The person loses the place, and in a large window sees a small dialog on an empty page. One host for sheets and dialogs over the workspace fixes this for all of them and comes first. Minimum 640 x 430 stays: below 960 the side panels are drawers, below 800 a form takes the window and Esc goes back.

**Home** (`home`; today Welcome, Templates, Workflow manager, Help). Verdict: **merge into one screen**. Today the program opens a sample with a Log step that `main` cannot run, so the first press of Run fails. Welcome exists, but only through Ctrl+K, and lists eight mixed rows such as "Trace a text binding". Workflow manager separates Browse from Find and explains damaged history to people who only want their file. The new Home asks one question. First start: a large target for a CSV or Excel file, an empty workflow, and four examples that carry their own small file, so Run works at once. Later starts: recent workflows first, with the result of the last run, search by name or folder, then the same choices. Choosing a file opens the workspace with step 1 filled and asks what should happen with these rows. A moved file has "Find file" in its row. Language and region are visible on the first start, because they decide how a file is read. States: first start, later, search in many, file moved, narrow.

**Data** (`data`; today Local Variables, Workflow input, Define columns, Data Lens). Verdict: **redesign, structure decided**. One list, grouped by where a value comes from: asked before a run, made by steps, set by you. One detail: name, type, uses, last values. "Used in" replaces the three places of Data Lens; choosing a use goes to that step. Results of steps appear by themselves. "New value" asks two things, where the value comes from and its type, and offers Number and Date, which locals lack today. An input carries the question a person reads before a run. "Columns" is a page inside the table: filled from the file, with sample values and what does not fit ("3 cells are not numbers"), so a person corrects a type instead of typing a schema. "Allow null", "Reset fields" and "Add + view" go. Deleting something in use names the steps and can be undone. States: table, input, new, columns, not used, delete used, empty, 214 items with long names, read only during a run, narrow with list then item. Keys: Ctrl+F finds, arrows move, Enter opens, F2 renames, Delete deletes, Esc goes back one level.

**Step settings** (`step-settings`; today Properties and "Edit all fields"). Verdict: **redesign and merge**. The panel and the dialog show the same fields twice, with badges like `FilePath`, `{Rows}`, "Local" and "Runs in this version". A Sort step can say "Runs in this version" and "No rows will run" together. The preview says that there is no result even after a run. The new panel is one form: the fields that matter, preview, "Name for the result" with its uses, then "More options" folded in the same place. A value from another step is a chip with its name. A field is saved when it is left, one Undo each. The step menu gains Rename, Copy, Run up to this step, Skip this step. Technical identifiers move to About this action. States: ready, more options, not filled, reading, error at the field, read only, narrow.

**Filter rows** (`table-filter`). Verdict: **redesign**. Today column, comparison and destination are buttons that step to the next value on each press; with 40 columns that can be dozens of presses. Only text columns, four comparisons, and all rules must match. The new form is a sheet of 880 px: rules on the left, the rows that stay on the right with their count. Column, comparison and value are choice fields; the comparisons fit the type (is before, is between, is more than, is one of, is empty). "All rules" or "Any rule", as in [Power Automate Desktop](https://learn.microsoft.com/en-us/power-automate/desktop-flows/actions-reference/variables); keep or remove, as in [UiPath](https://docs.uipath.com/activities/other/latest/workflow/filter-data-table). "Stage rules" disappears; the two-phase check stays inside. States: new, two rules, any rule, no rows left, column missing with a proposal, columns not known with one button to fix it, 164 columns, narrow with Rules and Preview as tabs.

**Sort rows** (`table-sort`). Verdict: **redesign, and correct the engine first**. The words follow the type: largest first, A to Z, oldest first. Keys can be moved and any key can be removed; today only the last. Cells that are not numbers are counted and their rows come last. A saved Sort that compares an amount as text keeps its behavior and gets a warning in Check with "Use numbers"; it never changes silently.

**Join two tables** (`table-join`). Verdict: **redesign, and extend the engine first**. Today a key that appears twice on either side stops the step, so 1,284 orders of 340 customers cannot be joined. The form asks what a person would say: add columns from which table, rows belong together when what is the same, which rows to keep. Keeping all rows of the first table is the default, as VLOOKUP users expect; see [left outer join in Power Query](https://learn.microsoft.com/en-us/power-query/merge-queries-left-outer). Three counts (match, no match left, no match right) open the rows behind them, like the three outputs in [Alteryx](https://help.alteryx.com/current/en/designer/tools/join.html). Almost no match is the usual mistake: the form names the likely reason, spaces or capital letters, and offers the fix. "Use two empty sample tables" goes.

**Group and total** (`table-group`). Verdict: **redesign, and extend the engine first**. Today the step only counts rows. Total, average, smallest and largest are what [the comparable tool](https://help.alteryx.com/current/en/designer/tools/transform/summarize-tool.html) is used for. A date can be grouped by month. Cells left out of a total are counted in the form and in the result. Count is filled in at the start, so the step works after one choice.

**Run questions** (`run-setup`; today Run setup). Verdict: **redesign**. A workflow without inputs and files already starts at once; keep that. With them, a setup page replaces the window, every file needs "Use this file" for every run even when just chosen, and dates are typed as YYYY-MM-DD. The new sheet hangs under Run and opens only when something has to be asked. It shows the question written in Data, the last answer, when the file was changed, and takes a dropped file. A wrong file is refused before the run, naming the missing columns. The button becomes Stop; progress stands on the steps. Reusing a choice touches file permission: see decision A.

**Results** (`results`; today a dock with Run, Problems, Data Lens and four inner tabs). Verdict: **redesign**. Results becomes the third view. After a run on the flowchart the last table rises as a sheet; the view shows everything the run made, in step order, with the table beside it. Save as CSV and Copy are always there. Editing is never locked. After an edit the result stays, with a note that it is older and "Run again". An empty result says how many rows the step looked at and leads to the rule. For large tables: find, go to row, choose columns, open a long cell. "Preflight ready", "13 B" and "Local values stay inside the run and are not shown" go. States: result, changed, no rows, saved, 1.9 million rows and 41 columns, long cell, running, none yet, narrow.

**Check and failures** (`problems`; today Problems tab, F5 Test draft, notices). Verdict: **merge**. Check opens under its button: each problem names the step, gives one sentence and one fix, and the step carries the same words. A failed run shows one sheet over the flowchart: what happened, what did not happen ("No other step ran. No file was changed."), and the way on. The existing file messages are already plain and stay. An unknown effect is its own kind: the program says what it does not know, asks the person to look, and never repeats the step by itself. That state is drawn for steps that write files, which stay on hold.

**Runs of this workflow** (`history`). Verdict: **redesign**. The list today has no time and no values and is lost at restart. The new list shows when, which file, what came out, and why it stopped. Rows are never kept on disk; time, file name and counts are, for 90 days, on this computer, and can be cleared. "Run again" uses the same answers, as [Zapier](https://help.zapier.com/hc/en-us/articles/8496241726989-Replay-Zap-runs) offers. See decision B.

**Steps of a run** (`run-steps`; today Debugger, Values, Draft review, Live execution). Verdict: **redesign as one, remove the rest**. The Debugger shows five buttons that never work and lists "Started" and "Completed" for each step. The question of a user is: what went in, what came out? The new view answers it per step, with one item at a time inside a loop, and opens at the step and item that failed. "Run up to this step" replaces breakpoints for this audience, as [partial runs in n8n](https://docs.n8n.io/workflows/executions/manual-partial-and-production-executions/) do. Real pausing can return when the runtime supports it.

**Settings** (`settings`). Verdict: **redesign**. Five pages: Language and region, Look, Files and privacy, Keyboard, About. Changes apply at once. The region shows an example of a number and a date. "Compact · 30" loses its number. Operations availability goes: it lists what is not connected.

**Search everything** (`search`; today the command palette). Verdict: **restyle and extend**. One search over actions, steps, data, commands and recent workflows, starting with what fits the selected step. Run is missing from the list today. People find actions by their own words, such as "VLOOKUP", "pivot", "duplicates". A command that cannot be used says why. [Raycast](https://manual.raycast.com/keyboard-shortcuts) and [Figma](https://help.figma.com/hc/en-us/articles/23570416033943-Use-the-actions-menu-in-Figma-Design) put everything behind one such key.

### Everything else

| Surface | How to get there | Verdict |
|---|---|---|
| Actions panel | Left, Ctrl+B | Restyle, under way. What runs comes first; "Not available yet" is one folded group. |
| Add popup | + on a line, A | Restyle, under way. First what fits the table before it. |
| Flowchart cards | Canvas | Keep. Show the step name, the main value in words, rows after a run, a problem in words. Never `data.sort`. The row count moves to its own line when the name wraps. |
| Steps view | Alt+2 | Keep. "Insert" between all rows becomes a + on hover or focus. |
| Outline tab | Alt+O | Remove. Steps view and search do this. |
| Overview map, zoom slider, camera navigation | Canvas footer | Keep the map above 40 steps; slider becomes − 100 % + Fit; camera commands leave the menu. |
| Preview layout (`arrange`) | Footer, menu | Merge into a small Arrange panel at the canvas. Dashed frames show the new places. |
| Focus mode | File bar, Ctrl+Alt+F | Keep as a shortcut, remove the button. |
| File menu (`file-questions`) | File | Redesign: New, Open, Recent, Save, Save as a new file, Rename, Show in folder, Settings, Guide, Close. |
| View and Layout menus | Bar | Remove. Their few used entries live at the canvas and in search. |
| Step menu | Right click, Shift+F10 | Redesign, see Step settings. |
| If form, typed condition editor | Step | Merge into Step settings; one rule row, the same part as in Filter. |
| Loop form | Step | Restyle. "Repeat for each item" with the name of one item. |
| Variable picker beside fields | Field | Restyle. The same groups as Data. |
| Typed JSON editor | Field | Keep for JSON fields, as a sheet; no longer a whole window. |
| Read CSV form, preview, "Test step with CSV… / Allow once" | Step | Merge into Step settings; delimiter and encoding are under way. |
| Data Lens dialog, side panel and tab | Three places | Remove. Replaced by Data. |
| Test draft (F5), result panel | Toolbar | Remove. It supports only Log and If. |
| Debugger · Draft review | Toolbar icon | Remove. |
| "Test portable Text / Split draft", Invoice demo | Search, test binary | Remove from the product; keep as test tools. |
| Live execution, floating controller, run presentation | Search, Settings | Remove from the interface until a runtime uses them. |
| Status bar | Bottom | Remove. Saved state sits under the name; "Revision 9" means nothing to a user. |
| Save question | Close, open another | Keep, restyle. "Do not save" instead of "Discard". |
| Changed on disk | Save | Restyle as a strip above the canvas; work goes on. |
| Read-only document | Open | Restyle as the same strip with "Save a copy to edit". |
| "Check again" notices | Various | Merge into Check. |
| Empty canvas | New workflow | Redesign: the four steps that can come first. |
| Empty panel, no results, no search hits | Various | Restyle with the empty part: one sentence, one way on. |
| Tooltips | Hover | Keep. Name plus shortcut; never the only place of a fact. |
| Help and resources | Search | Merge into Guide and examples and About. |

### Words

| Today | Then | | Today | Then |
|---|---|---|---|---|
| Local, Workflow input | Set by you, Workflow inputs | | Where used, Data Lens | Used in |
| Save result to | Name for the result | | Preflight refused | Cannot run yet |
| DataTable, Boolean, FilePath | Table, Yes or no, File | | Append sort key | Add another column |
| Stage rules, Stage Join | Apply | | Allow null | Cells may be empty |
| Draft, Revision | Not saved, Saved at 8:12 AM | | Insert | Add |

Counts and names go into whole translated sentences with placeholders, with plural forms; never into sentences glued from pieces. Shortcuts stand beside a label, not inside it.

## 2. Main journeys

A person receives `orders-december.csv` each month and has to list overdue orders, largest first. One press, one choice or one typed value counts as 1; the Windows file dialog counts as 2. Counted from the source, about ±2 for each row. "Now" is the base named above, without work still in review.

| Journey | Now | Screens | After | Screens |
|---|---|---|---|---|
| First start to a first result | Not possible with the sample that opens. Through Welcome: about 6 | 4 | 2: example, Run | 2 |
| Open a file and see its rows | about 14: add step, choose file, create result table, Run, confirm file, Run, open | 4 | 3: Choose a file | 2 |
| Filter by date, sort by amount | about 27 with two result tables and columns by hand. Both rules can only compare text, so the answer is wrong | 5 | about 15, with preview | 2 |
| Add customer details from a second file | Refused, a customer has more than one order | – | about 12 | 2 |
| See the result | 4: Run, confirm, Run, open | 3 | 1 or 2 | 1 |
| Save it | Not possible; in review | – | 3 | 1 |
| Next month, another file | about 11 | 4 | 6, or 4 when the file is dropped | 2 |
| The file was moved | about 8: leave the run, find the step, choose, run, confirm | 3 | 4: Choose another file, Run again | 1 |

## 3. Shared behavior of the sketches

- **Sheet**: right side, up to 880 px, form and preview. The Actions panel gives way so that the flowchart stays visible. Under 960 px form and preview become two tabs; under 800 px the sheet takes the window.
- **Preview**: from the last run, else from the checked file. It says how many rows it looked at. It waits 150 ms after typing, shows gray bars while it works, can be left at any time and never writes.
- **Keyboard**: F6 moves between areas; Tab through fields; Ctrl+Enter applies a sheet; Esc closes the top layer only, and asks nothing if nothing changed; focus returns to where it came from. Moving a rule: Alt+Up and Alt+Down. No Ctrl+Alt shortcuts, which collide with AltGr. [Ctrl+Y for Redo](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-accelerators) as in other Windows programs.
- **Screen reader**: a sheet has a name; errors are announced once and tied to their field; counts such as "36 of 1,284 rows stay" are a polite status; result rows are in the accessibility tree, which they are not today.
- **Errors**: at the field, [not in a dialog](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/dialogs). Crimson with icon and words, so that it differs from the vermilion of Run and focus.
- **Long words**: labels wrap to two lines; a long name is cut at the end with the whole name in a tooltip. Two things to watch came out of the +40 % test: step names with a row count, and buttons side by side in a message, which must wrap.

## 4. Functions, ranked by value for these journeys

**Missing or wrong**

1. Numbers and dates that compare as numbers and dates in Sort and Filter. Without this the main journey gives a wrong list.
2. The result table made by the step itself, and columns taken from the chosen file.
3. Join with many rows to one, and keeping rows without a match.
4. Total, average, smallest, largest in Group.
5. Results that stay after an edit; editing during a look at results.
6. A file choice that counts for the run without a second confirmation.
7. Save as CSV and Copy (in review).
8. A preview of what a step will do.
9. Redo, rename a step, rename a workflow, New workflow, copy and paste of steps.
10. "Any rule", "is one of", "is empty", "is between" in Filter.
11. A calculated column (amount times rate; text from two columns). `data.map_columns` version 2 does it, one calculation for each new column; the form is still to come.
12. Runs with time, file and counts after a restart; Run again.
13. Run up to this step; skip a step.
14. Choose, rename and order columns (`data.map_columns` version 2 runs; the form is still to come) and today's date (`date.now` version 2 gives the day on this computer when the run starts, and has its form). Text with variables inside (`text.format` version 2) and one value from a table (`data.lookup` version 2) run too; their forms are still to come.
15. Drop a file on the window. No code receives dropped files today.
16. Several files of the same shape as one table, for example every CSV of a folder.

**Half done**: Excel (text cells, sheet name typed by hand); text steps stop at 8,192 bytes although Read text gives 1 MiB; file dialogs without a filter by type; If cannot be moved or deleted in the interface (under way).

**Useless today, remove from the interface**: everything marked Remove in section 1, and about 130 of 184 actions in the first view of the list, because they do not run.

## 5. Work packages

All start after the shared parts (buttons, fields, sheets, tables) are merged. "Days" are for one worker, tests included, at most two. Packages in the same wave touch different files, apart from one line each in `studio.rs` and the message catalog. Paths are under `studio/src/` unless they start with `crates/`.

| # | Package | Paths | After | Days |
|---|---|---|---|---|
| **Wave 1** | | | | |
| 1 | One host for sheets and dialogs over the workspace; move Variables and the run dock into it unchanged | `studio.rs` (`render`), new `overlay.rs`, `ui/dialog.rs` | parts | 2 |
| 2 | Split `table.rs` by step, then typed comparison for Sort, and the rule for cells that do not fit | `crates/lensweft-runtime/src/runtime_v1/table.rs` to `table/` | decision C | 2 |
| 3 | A step makes its result table in the same edit; one Undo | `crates/lensweft-editor/src/lib.rs`, `workflow/` | – | 2 |
| 4 | Redo; rename step and workflow; New and Close | `crates/lensweft-editor/src/lib.rs` after 3, `commands.rs`, `model.rs` | 3 | 2 |
| 5 | Four examples with their files | `studio/samples/`, `onboarding_examples.rs` | 2 for two of them | 1 |
| **Wave 2** | | | | |
| 6 | Filter in the engine: typed comparisons, any rule, keep or remove | `runtime_v1/table/filter.rs`, its editor contract | 2 | 2 |
| 7 | Group in the engine: total, average, smallest, largest | `runtime_v1/table/group.rs`, `workflow/group_join/group.rs` | 2 | 2 |
| 8 | Join in the engine: many to one, keep all rows | `runtime_v1/table/join.rs`, `workflow/group_join/join.rs` | 2 | 2 |
| 9 | Columns from the chosen file, without a separate step | `variables/schema_columns*`, `csv_step.rs` | 3, Read CSV work | 2 |
| 10 | Preview of one step on known rows; pure steps only | new `step_preview.rs`, a read-only entry in the runtime | 2 | 2 |
| 11 | Results stay after an edit and do not lock it | `in_memory_run.rs`, `run_results.rs` | 1, Save as CSV work | 2 |
| **Wave 3** | | | | |
| 12 | Filter form; the rule row as a shared part | `predicate_picker*` | 1, 3, 6, 9, 10 | 2 |
| 13 | Sort form | `sort_picker.rs` | 1, 2, 3, 9, 10 | 1 |
| 14 | Group form | `tabular_authoring/grouping.rs` | 1, 7, 9, 10 | 2 |
| 15 | Join form with the three counts | `tabular_authoring/join.rs` | 1, 8, 9, 10 | 2 |
| 16 | Data: list, detail, uses | new `data_view/`, reads `binding_lens_query.rs` | 1 | 2 |
| 17 | Data: new value, columns page; then remove the old dialogs | `data_view/`, `variables.rs`, `binding_lens.rs` | 9, 16 | 2 |
| 18 | Run questions, date field, wrong file refused early | `run_files.rs`, `in_memory_run_visit.rs`, new `run_questions.rs` | 1, 11, decision A | 2 |
| **Wave 4** | | | | |
| 19 | Results view: list of results, find, go to row, columns, long cell | `run_table.rs`, `run_reader.rs`, `run_rows.rs`, `run_summary.rs` | 11 | 2 |
| 20 | Check and the failure sheet | new `check.rs`, `run_dock_tools.rs` | 1, 11 | 2 |
| 21 | Home | new `home.rs`, `onboarding.rs`, `workflow_manager.rs` | 5, 9 | 2 |
| 22 | Step settings: one form, More options, step menu | `file_form.rs`, `file_form/`, `steps_context_menu.rs` | 4, If editing work | 2 |
| 23 | Settings | `settings.rs`, `preferences.rs` | language work | 1 |
| 24 | Search everything, with other words for actions | `palette.rs`, `catalog.rs` | 4 | 2 |
| **Wave 5** | | | | |
| 25 | List of runs on disk, and its page | new `run_log.rs`, `terminal_history_view.rs` | 19, decision B | 2 |
| 26 | Steps of a run; loop items | new `run_steps.rs`, `in_memory_run_observer.rs` | 19 | 2 |
| 27 | Run up to this step; skip a step | runtime entry, `run_steps.rs` | 22, 26 | 2 |
| 28 | Remove Test draft, Draft review, Debugger, Live execution, Outline from the interface | `debugger.rs`, `live_presentation.rs`, `floating_*`, `outline.rs`, `commands.rs` | 20, 26, decision D | 2 |
| 29 | Arrange panel, File menu, strips for changed and read-only files | `smart_layout_preview.rs`, `commands.rs`, `disk_conflict.rs` | 1, 28 | 2 |

If only five can be done: 1, 2, 3, 9, 11. They make the main journey possible and correct even with today's forms.

Each package is done when its journey works by mouse and by keyboard, in both languages, light and dark, at 640 x 430 and at 1440 x 900, with the states of its sketch covered by tests. Packages 2, 6, 7 and 8 also need property tests against a simple reference and hostile cells (empty, spaces, mixed types, very long). A Linux result does not certify Windows.

### Decisions needed first

- **A. File permission.** Proposed: a file chosen in the Windows dialog in this session counts for this workflow and this input until the program closes. A path that only stands in a workflow file still has to be confirmed once per session. After a restart the last answer is offered, and pressing Run confirms it. Needs a security review.
- **B. List of runs on disk.** Proposed: time, file name, counts and the error, 90 days, on this computer, can be switched off. No rows.
- **C. Changed meaning of saved steps.** Proposed: new versions of the four table actions; old steps run as before, and Check offers the change.
- **D. Removing surfaces.** Proposed: hide first, delete the code one release later.

## 6. What this document cannot say

- How it looks and feels in the real program on Windows 11: text rendering, display scaling, input methods, high contrast, speed with large tables. NOT TESTED.
- Whether a screen reader user can finish the journeys. NOT TESTED.
- Whether the words work for real office workers, and in other languages. Vietnamese and other translations of the new words were not written.
- The exact click counts of people; they are counted from the source.
- The effort of packages 2, 3 and 10 after a closer look at the engine contracts; they carry the most risk.

Pages compared, beyond those linked above: [variables pane in Power Automate Desktop](https://learn.microsoft.com/en-us/power-automate/desktop-flows/manage-variables), [pinned data in n8n](https://docs.n8n.io/build/work-with-data/pin-and-mock-data), [errors in Zapier](https://help.zapier.com/hc/en-us/articles/8496037690637-How-to-troubleshoot-errors-in-Zap-workflows), [Power Query merge](https://learn.microsoft.com/en-us/power-query/merge-queries-overview), [Windows writing style](https://learn.microsoft.com/en-us/windows/apps/design/style/writing-style).
