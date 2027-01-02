# Studio UI V2.1 and GPUI Kit

What the Studio interface is built from today, what it reuses, and which parts of the V2.1 UI direction are still a design reference. Labels (**MAIN**, **PRIVATE SOURCE**, **PROPOSED**) are defined in the [architecture map](ARCHITECTURE.md#status-vocabulary). Verified against `main` `9236017ab5a10a07ceeb9694996f8f8d47a33593`.

## Native stack (MAIN)

Studio is a native Rust/GPUI application, not a web shell. Pins live in `studio/Cargo.toml` and `studio/Cargo.lock`; never upgrade, replace or add a UI dependency without review.

| Layer | Pin | How it is supplied |
|---|---|---|
| `gpui`, `gpui_platform` | `=0.3.0` (crates.io; upstream commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`) | Registry. The Linux build adds X11 for local engineering checks. |
| GPUI Kit (`gpui-component`) | `=1.2.0` from upstream gpui-kit commit `418ca9386eed10fc33e1d2bf778fb987180366b5` | Path override into `.gpui-kit/` prepared by `kit/prepare.py` (applies the license and menu accessibility patches and verifies the resulting tree). Features: `gpui-pre`, `tree-sitter-javascript`, `tree-sitter-python`. See [kit/README.md](../../studio/kit/README.md). |
| Lensweft tokens and brand | `studio/src/style.rs`, `studio/assets/`, [BRAND.md](../../studio/BRAND.md) | Studio visual tokens ([design rules](#design-rules)), theme-specific focus rings, program icon and artwork. |

Run the Kit preparation script before Cargo reads the workspace. Distribution notices come from `cargo-about` 0.9.3 (`about.toml`, `about.hbs`).

## What is actually reused (MAIN)

| Source | Where it is used | Boundary |
|---|---|---|
| GPUI core | The whole Studio shell, `studio/src/input.rs` (the native message and property input adapts GPUI's Apache-2.0 example input) and every view. | Official GPUI only. |
| GPUI Kit (`gpui_component`) | `studio/src/ui/code_editor.rs` (JavaScript/Python code editor), `studio/src/ui/inspection.rs` (inspection table), and the standalone `lensweft-inspection` and `lensweft-authoring` binaries. | The fixture binaries run separately. |
| Lensweft-owned UI | `style.rs`, `i18n.rs`, `locales/en.json` and `vi.json`, `assets/`, `adaptive.rs`, `workbench.rs`, `shell_bar.rs`, `rail.rs` (tooltips), `palette.rs`, `file_form.rs`, `ui/inspection.rs` wrappers. | Source of truth for tokens, localization, focus routing and layout. |

**PROPOSED** in KIT-2. Studio initializes Kit, projects the live light and dark
theme, and shares the Kit search fields, popup menus and scrollbars through
`studio/src/ui/`. The enclosing Studio surface continues to own commands, draft
history and focus restoration.

Reuse rule: reuse an existing component, token or command route before writing a new one; record the real consumer. A component that only appears in a mockup or lab is not reuse.

## Design rules

Studio is a tool people keep open all day. It should read as calm and finished: the work is prominent, the chrome is quiet, and every sentence is one a person would say. Tokens live in `studio/src/style.rs` (`metrics`, `Theme`); use them instead of new numbers or colours. The earlier R3 and R4 drawings no longer bind the look. Their behaviour rules (shared model, typed commands, stable IDs, one undo per change, previews that change nothing) still do.

**Binding instruments (PROPOSED).** Select the stage by action ID and version. A stage that mounts a field owns its control, focus and inline refusal. Skip that directed input in the shared row loop only when the stage exists. Preserve outputs even when they share an input key. Keep the result name in a compact “Save as” field using the output kind.

Mark source spans in the editor itself and suspend marks during IME composition. Ctrl+Z in that editor stays local. Show the transformed text below, or the first five parts and the remaining count for Split. Use a left-aligned equation for arithmetic and Boolean operations, stacking long operands. An unresolved reference keeps its name. An unset Boolean stays unchosen. Never infer a preview value from a name. A preview only reads the draft and grants no permission to execute.

New Request Input v2 questions edit the schema through its existing typed literal. Only Text and Boolean are offered. Keep the generated key editable under More. Saved schema edits retain the exact literal editor. Confirmation choices illustrate the prompt and have no handlers. An If branch shows its first saved step or an empty state.

**Type.** Segoe UI Variable Text and Display use Windows fallback fonts for each script. The app ships no fonts. Allow a longer label to wrap at the same line height before reducing its size. Keep shortcuts in menus, tooltips and accessible descriptions.

| Use | Token | Weight |
|---|---|---|
| The one thing a panel is about (selected step) | `TITLE` 16/22 | Semibold |
| Dialog title | `HEADING` 20/28 | Semibold |
| Step names on cards, active tabs, group names | `BODY` 13/20 | Semibold |
| Values, rows, buttons, field names | `BODY` 13/20 | Regular; field names Medium |
| Help, counts, types, status | `CAPTION` 12/16, muted | Regular |

Text on the canvas follows zoom but never falls below 11.

**Space and density.** Compact controls start at 32 DIP and comfortable controls at 36. Allow 5 DIP from a field to its label or supporting line, 14 between groups, 12 at sheet edges and 16 to 24 inside dialogs. Keep hit targets at least 24 DIP.

**Shape.** Use `CONTROL_RADIUS` 8 for controls, `CARD_RADIUS` 10 for cards and for the sheets that lie on the ground (panels, canvas, Data and Results), and `DIALOG_RADIUS` 12 for what floats. A docked sheet has no shadow. Use light shadows for selected rows and cards, and stronger shadows for floating layers.

**Parts.** Build screens with `crate::parts::Parts` and a density; [the table below](#building-a-screen-from-the-parts) says which part to use. Native editors retain their focus, composition and selection. Callers supply translated labels, stable IDs and validated commands. Keep the same icon slot for normal and busy states. Never attach an activation handler to an unavailable button. Field errors keep the value in ink, with a crimson border and a warning icon and sentence below.

**Colour roles.**

| Role | Meaning |
|---|---|
| `workspace`, `panel`, `titlebar`, `canvas` | Content, header rows, outer frame, work area. Neighbouring surfaces differ by tone, so most need no line. |
| `ink`, `muted` | What to read first, and the ground of the one primary button; what supports it. |
| `accent`, `selection` | One calm blue for choice, keyboard focus and the insertion point, and its pale ground. At least 3:1 on every surface. Not for decoration: an icon that marks nothing has `ink` or `muted`. |
| `run`, `on_run` | Emerald Run button and its white label, the same in both themes. Reserve green for Run and success. Stop is a secondary button. |
| `wing` | The wing of the bird in the logo, and nothing else. It is the one green that does not mean Run or success. The body has `ink`. |
| `success`, `warning`, `danger` | Outcome. Always with an icon or a word, never colour alone. |
| `border` | A hairline between regions. |
| `control_outline` | The edge of a field, a box to tick and whatever else is known by its edge alone; at least 3:1. |
| `button_edge` | The soft edge of a secondary button. Its words say what it is, so the edge may be quieter. |

Text meets WCAG AA (4.5:1) on every surface in both themes and the edges of fields meet 3:1. A test in `style.rs` checks each pair.

**Borders.** A line separates regions or marks something editable. Rows, badges and tabs use tone or space instead. No box inside a box.

**States.** Hover changes the tone of clickable controls and darkens field outlines. Keyboard focus draws a 2 DIP `accent` ring with a 1 DIP surface gap, and only after the keyboard moved the focus: a press with the mouse never draws one (`style::focus_came_from_pointer`). A text field shows a thin `accent` edge while you type in it, whatever moved the focus. The ring follows the shape of its control, so draw it on the control itself and never on a box around it. Leave clearance so the ring stays visible without changing the layout. Disabled controls explain why in their tooltip and accessible description. Static tiles, sheets and captions have no pointer states.

**Marks on values.** A pencil means "type here", a down chevron means "choose from a list". An arrow to the right is kept for controls that open another view.

**Step cards.** Icon tile, name, then what goes in and what comes out: `Typed text → Trimmed order`. A card names the kind of a typed value and never shows the value. A condition reads as a sentence: `Approved is true`. The tooltip has the whole text.

**State of a card.** Two channels that never borrow from each other (`flowchart_card.rs`). Outline and ground belong to the user: selected is a 2 DIP `accent` line with a soft edge, the pointer changes the ground, the keyboard adds the focus outline. What a run did is one small mark with its word in the tooltip. The running step also gets a wider halo. Its incoming line fills once on entry, immediately with reduced motion. An unsuccessful ending leaves a frame inside the card so it never hides the selection. The gallery in `flowchart_card_test.rs` holds selected or not with every mark, in both themes; add a new mark there first.

**Home** (`home.rs`, `home_view.rs`) is a view over the open workflow and not a place to put things away: going there closes nothing, asks nothing and leaves selection, zoom and Undo alone. The logo and **Esc** lead back. It shows what can be opened and what to start from, and nothing the program does not know: no last result before runs are kept, no entry for a screen that does not exist. A row says its name, its time and its problem as one sentence, names only, with the folder in the tooltip and beside the name when two are equal. Run on a row shows with the pointer or the keyboard. The files are looked at in the background, each on its own. A template on Home runs to its end without a question and saves nothing; `home_test.rs` runs every one. Keys of the workbench do nothing here, and a message that comes while Home is open shows on Home.

**Canvas.** A line has the colour of the kind of value that the step it leaves puts out, from `Theme::wire`. After a condition or a loop it has the logic colour. Before the first step, and after a step that puts out nothing, it stays neutral. The colour is a hint for the eye and never the only place that says something: the card names the values, and Data names their kind. Insertion points stay interactive at every zoom. A plus appears on hover, keyboard focus and drag. The last place says "Add a step" at readable zoom and keeps its plus at smaller scales. The dots belong to the canvas: they move and spread with it, get fewer on the way out, and are gone below 45%.

**Steps.** One rail for the main way and one inset rail for each branch, with "Yes" and "No" as small words on them (`steps_place.rs`; `Rails` in `steps_projection.rs` says where a rail goes on). A dot has the colour of the line on the canvas, and a filled dot is the selected step. A rail that only passes a branch is quiet. After a run, a branch it did not take is dashed and says "Not run"; its words keep their contrast. What a step puts out stands in one column at the right, first the name and in a wide list the kind. Counts appear only when a run really has them. A place between two rows is empty at rest; with the pointer, the keyboard or a drop there it is a line across the list with a plus on the rail. Every branch ends with "Add a step". An If or a loop has an arrow in place of its dot, which folds away the steps inside it (`steps_fold.rs`): the numbers of the other steps stay, the row says how many are inside, and any step that gets selected is shown again. Folding belongs to the view and is never saved.

**Words.** Say what happened and what to do next. Do not use internal terms (preflight, declaration, authored, runtime, observed) in the interface. Do not claim more than is known: a lost connection is "the result is not known", not a failure. English and Vietnamese are written together.

## Shell layout

One 48 DIP bar (`metrics::BAR`) runs across the top. Below it, the panels and the canvas are rounded sheets on the darker `titlebar` ground, 8 DIP apart (`workbench::m::GUTTER`). There is no icon rail, second toolbar or status strip. The gap between canvas and panel can be dragged and shows a line only under the pointer.

- **Left of the bar:** a house leads to Home. The logo is only on Home and on an empty canvas, where it is not a button. Then the workflow name opens the one menu: New, Open, Open recent, Templates, Save, Save as, then the panels, then settings. Beside it a Save button while there is something to save, otherwise the quiet word Saved. A file that changed, is missing or is read-only says so in the same place. Then Undo and Redo.
- **Centre** switches between Flowchart and Steps. Actions and Data share the left dock. Results sit below the canvas.
- **Right:** what acts on the workflow: Search, Check, then the green Run button. It becomes Stop while a run is going on, and Run again after it. The state of the last run is quiet text beside it.
- **Panel buttons** are not in the bar. Each stands in the head of the panel it closes (`adaptive.rs`, `panel_toggle`). With the panel closed it stands in the same corner of the work area, so a second press lands where the first did. It is quiet there: only its icon, on the ground of the canvas, until the pointer comes (`ui/parts.rs`, `quiet_group`). A run and Focus show none.
- **Window buttons:** on Windows the bar is also the title bar (`window_frame.rs`). Minimize, maximize and close stand at its right end behind a separator, and the empty parts of the bar move the window. Whatever acts on the bar has to `occlude()` the drag area below it. A screen without the bar, and a run in a window lower than 430 DIP, gets a 32 DIP row with the window buttons. Dialogs open below the bar, so a window can always be moved and closed. Measure a screen with `window_frame::screen_size` and a dialog with `dialog_size`, never with the viewport. Other systems keep their own title bar. A test has no window buttons on any system until it sets `Studio::own_frame`.
- **Properties** keeps the full height of the right dock. Results takes height from the canvas alone. A drawer may cover the canvas on small windows.
- **Data** (`data_page.rs`) lists what the user set and what the steps make. The open one shows the steps it comes from, its columns or rows, and the steps that make and use it. After a run it shows what the last run put in it, in memory only. A column says how its cells can be read; where two readings give two numbers (`1.500`), or for codes (`007`), it stays Text. Of a wide table the first 100 columns are listed and counted, and the panel says so. New data is named in a line of the list and another name is written in the title, F2 as well (`data_name.rs`); each is one undo step. The Variables manager remains for records and for the columns of a table. A text, whole number, date or yes/no that a run needs can have its value saved in the workflow (`data_saved.rs`, one undo step). The run then takes it and does not ask; the questions name what is not asked. The list shows such a value and does not read it out. The page says that no password belongs there. Data chosen by hand lights the steps that give or use it and dims the others (`data_lit.rs`), until the panel follows the chosen step again.
- **Data panel and Data page.** Search matches names and retained column names. Loop fields stay with their row. Long lists mount the visible rows on demand. Hover previews the maker and users. Dragging previews compatible input fields for the selected saved step. A drop rechecks the document revision, target and typed binding before one edit. Enter and Space inspect a value. Ctrl+Enter opens Use in to choose a compatible field. Double click applies a unique match. Secret names hide values and column samples. Retained results identify older or unfinished runs. The read-only Data page pairs a resizable tree with retained rows or record fields. Column facts count blanks and distinct nonempty values in up to the first 50 retained rows, mark samples and leave unreported types unknown. It never reopens a source file. Escape returns to the canvas.
- **Narrow windows:** `shell_bar::BarWidths` measures the labels and picks a `Detail` level. Labels go first, then Undo with Redo. The menu, Search or a key also reach each of them. Below that the state of the file and Search go. The name, Check, Run or Stop and the window buttons never go.
- **Where used** (`binding_lens.rs`) docks at the right, from 960 by 640, below the bar and beside the workbench. The bar keeps its place and its controls. Expanded, the lens is a screen without the bar.
- **Go to step** (`step_finder.rs`, Ctrl+F) takes a number (`#2`), a name or a file. It shows the number, the title and what the step reads or makes, so two steps with one name can be told apart. Commands have their own search.
- **Results** opens below the canvas and keeps the source step in sight without changing the selection or zoom. The sheet fits the selected output up to its automatic limit. A dragged height takes precedence. A number, date or answer fits in the heading above the page tabs. Results, Activity and available earlier runs share the footer. A known writer links to its step in the unchanged workflow. As the sheet narrows, the source label folds to an icon before Copy and Save to keep the answer visible. The Left out count opens the excluded rows and gives counts for each group only when evaluating the retained input reproduces the output in order. Copy preserves raw values and existing limits. Sorting changes the view only.
- **Missing filter column** can offer a replacement beside Edit step when a single rule and a complete retained header identify one candidate. Only a press applies it. The editor checks the saved target and column lease again. One Undo restores the previous rule. No file is reopened and no run starts.
- **Compare tables** opens with a difference count and both table names above the row filters. With one value pair the columns show the key, both values side by side and the exact signed change for supported whole numbers. Multiple pairs use two lines per row. Only the engine decides which values differ. Text highlights follow whole characters. The grid scrolls above the page tabs. Wider views can reveal source row positions or long values beside the grid. Ctrl+Enter retains the filters and opens the full view with the interactive pairing diagram. The More (⋯) menu offers Whole table and Differences. Save and Copy use the same data in both views.
- **Copy and Move** show every place that can take the steps (`paste_places.rs`), in any branch and outside of it. The place with the keyboard is the chosen one: the arrow keys go from place to place, Enter or a press puts the steps there, and Escape stops. Steps that move stay where they are, pale, until then, so stopping loses nothing. A line at the bottom of the canvas tells what the chosen place does with the steps, or why they cannot go there, from a trial of the edit that changes nothing (`WorkflowDraft::would_take`).
- **Canvas buttons** stand in a narrow column in the lower right corner of the canvas: Overview, Layout and Fit, then plus, the percentage and minus. A workflow goes down the middle, so a column at the edge covers no card where a row under it would. At rest only the icons show, on the ground of the canvas; under the pointer the group gets its own ground. A canvas too low for the column has them in a row below (`camera/footer.rs`, `column`). The signs and the percentage are in ink. The percentage opens the menu with the other ways to fit; Fit itself is there only when its button is not (`fit_button`). The canvas goes on behind them and scrolls clear of them: measure what a user can see with `Studio::clear_view`, never with the scroll area. They keep their place when the overview opens over or under the canvas, and a zoom or a menu leaves the overview open, so a second press lands where the first did. For Tab they come before the steps although they are painted over them (`tab_place.rs`).
- **Canvas direction.** Across and Down sit beside Layout when the footer has room. The switch remembers the view by workflow ID in local preferences, with the latest 64 choices retained. It leaves the workflow bytes and Undo history alone. Turning about a visible chosen step keeps its centre on screen, with extra space at the edges as needed. With a local direction the More menu groups Overview and Fit with Down, Rows and One line. The file's orientation is the fallback when there is no local choice. Across is one continuous line, including loop bodies, with the upper branch above the lower one. Pan to see the end. Choosing Rows in Layout clears the local direction override and wraps at the canvas edge. Zoom alone never moves a step between rows. A thin return line leads to the next row. The horizontal scrollbar and plain wheel follow a wide canvas when there is no vertical overflow.
- **Run on canvas.** The lower left timeline follows authored step order. Its rounded 6 DIP segments show progress beside the total duration. A click brings a step into view and leaves the selection alone while running. On completion the current Results visit supplies the table size, Filter counts for one known input, branch answer, or a published scalar with a single writer. An authored Stop has its own neutral sign. A business exception can show its published message. Editing the workflow or starting another run hides the previous evidence. Step times measure the interval between observed start and completion on screen. Ignore incomplete pairs and gaps in the event stream. The title takes priority over the clock. Show “< 0.1 s” for a complete interval shorter than a tenth of a second. If the name needs the space, keep the time in the tooltip and spoken label. Reserve space for the run mark only on the title line so values keep their right edge.
- **Camera work.** A retained graph owns its workflow snapshot. Changes to the document, layout inputs or fold state invalidate it. Camera motion clips cards and wires with an overscan margin. Offscreen controls keep their world bounds and native Tab order. An active screen reader receives the full graph.
- **Card values.** Through twelve steps the canvas measures one to three lines under the icon and name. Each card takes its own height in both directions. Across aligns the centres of short and tall cards on the same line. Sort pairs the column with its direction. For each lists the row and cell bindings separately from the table. Calls name the input and output bindings. A direct connection needs no duplicate table name between adjacent steps. At readable zoom, show the authored source, operation and named output. Two simple Filter rules can occupy separate lines when both must match. Preserve alternatives, exclusions and groups in the full description. A path shows only the file name. A named output identifies a destination and makes no claim about execution. Longer flows use 60 DIP compact cards across the projection. The same insertion slots serve pointer, keyboard and drop in both directions, including inside a branch or loop. While an Actions item is dragged over a valid gap, the surrounding steps move apart and a dashed card reserves its place. Both the original gap and that card accept the same typed target. Leaving the target or cancelling the drag restores the previous layout without editing the workflow. The existing drop command rechecks the target before opening a form or inserting a step.
- **Overview map** (`camera/overview.rs`): one card beside the canvas buttons. Where these lie in a row it stands above them, or is a strip below a narrow canvas. Beside a column it is a strip too as long as it would lie over "Add a step" in the middle (`BESIDE_COLUMN_MAX`). It paints the lines, a tile per step in the colour of its kind, and dims what lies outside the visible part. Its size follows the shape of the workflow, not the zoom. Drag the frame or press a place to go there; the line above the map brings the chosen step back into sight.
- **Notices** float above the lower edge of the canvas. News goes away after six seconds. An error stays until it is closed or replaced.
- **Blocks** (`step_blocks.rs`, `graph/folds.rs`): neighbouring steps can be put in a block with a name (Ctrl+G), folded to one card (Ctrl+.) and taken apart again (Ctrl+Shift+G). Blocks are part of the file and of Undo; what is folded is a choice of the person. A block changes nothing about how the workflow runs. If and For each stand on a pale ground and fold the same way.
- **Focus mode** hides the panels and shows one named button to leave.

`workbench::Layout` owns every rectangle. A screen fills the sheet it is given and never offsets itself for the bar.

## Building a screen from the parts

`studio/src/ui/parts.rs` and `studio/src/ui/compositions.rs` draw every control. A screen supplies words, stable IDs, focus handles and commands. Start each view with one `Parts` value:

```rust
let parts = Parts::new(theme, Density::Compact); // Comfortable in dialogs and forms
```

`state(..)` returns a copy for one control: `parts.state(State::Error("Enter a number"))`. The part then sets colours, border, pointer states, tooltip and accessible description. With `Disabled(reason)` or `Busy(reason)`, leave out `on_click`.

| You need | Use | Example |
|---|---|---|
| The one main action of a dialog or panel | `button`, `Button::Primary` | `parts.button("add", Button::Primary, "Add", Some(Icon::Plus)).on_click(..)` |
| Any other action with an edge | `button`, `Button::Secondary` | `parts.button("cancel", Button::Secondary, "Cancel", None)` |
| An action inside a row or header | `button`, `Button::Quiet` | `parts.button("change", Button::Quiet, "Change", None)` |
| A symbol everyone knows | `button`, `Button::Icon`; the label is its accessible name | `parts.button("close", Button::Icon, "Close", Some(Icon::Close))` |
| Start a run, nowhere else | `button`, `Button::Run` | `parts.button("run", Button::Run, "Run", Some(Icon::Play))` |
| Two to four views of one thing | `segments` with `segment` or `counted_segment` | `parts.segments("views", "View").child(parts.segment("rows", "Rows", true))` |
| Yes or no; one of a few | `toggle` with `Check`, `Switch` or `Radio` | `parts.toggle("header", Toggle::Check, "First row has names", true)` |
| A field with its name and help | `labeled` around any field | `parts.labeled("name", "Name", None, field, Some("Shown on the card".into()))` |
| Typing | `text_field`, `number_field`, `date_field` around the native editor | `parts.text_field("name-field", "Name", editor)` |
| Choosing from a list; choosing a file | `choice_field`; `file_field` | `parts.choice_field("type", "Type", "Text", open)` |
| Several fields | `fields` keeps 14 DIP between them | `parts.fields().child(name).child(kind)` |
| A named group | `section` | `parts.section("saved", "Saved data").child(count)` |
| An item with a tile, a name and one line | `list_item`; add `row_action` for a hover button | `parts.list_item("orders", ListItem { tile: Tile::new(Icon::Table, Family::Table), name: "Orders", detail: "4 columns", value: None, selected })` |
| A line that opens or folds | `disclosure` | `parts.disclosure("more", "More options", open)` |
| A menu entry | `menu_item` in a `Surface::Menu` | `parts.menu_item("save", Icon::Save, "Save", Some("Ctrl+S"), MenuMark::None)` |
| Rows and columns | `table` with `table_row`; the screen keeps virtualization | `parts.table("rows", "Rows", header, body)` |
| A short fact beside a name | `badge` | `parts.badge("kind", "Text")` |
| Supporting words | `caption` | `parts.caption("Last saved today")` |
| Nothing here yet | `empty`, with the action that fills it | `parts.empty("none", tile, "No data yet", add)` |
| How far along | `progress` | `parts.progress("copy", "Copying", 40)` |
| A floating or framed layer | `surface`, `split_dialog`, `dialog_header`, `dialog_footer`, `toast` | `parts.surface("options", Surface::Dialog, "Options")` |
| A step in a list | `step` with a `StepStatus` and its word | `parts.step("s1", item, StepStatus::Failed, "Failed")` |

The Data screen (`studio/src/variables.rs`) is the worked example: master list, detail form, empty states and footer.

**Family colours.** `library::icons::family(id)` gives the family of an action and `node_family(node)` that of a step. Table, Text, Number, File and Logic each have one tone; use `theme.tone(family)` and never pick a tint by hand.

**Moving an existing screen.** Keep its IDs, debug selectors, focus handles, key contexts and accessible names; only the drawing changes. Do not wrap a part to restyle it. If no part fits, extend `ui/` in its own commit and add a row above.

**Check it.** Look at light and dark, at 1440x900 and 640x430, with a longer label in place of the English one. Walk through it once with only the keyboard.

## Finding a step (PROPOSED)

**Start with useful work.** Actions and Add action open on steps Studio can add and the
runtime registry supports. Put everyday file and spreadsheet reads, text cleanup,
dates, variables and loops ahead of specialist operations. In the picker, promote
steps that accept the preceding step’s output type. Suggestions never bind a value.
Keep the catalog identity, version and existing form for every result.

**Browse or type.** A chosen family is an explicit restriction: when the words fit
only actions of other families, the list offers to search all of them and keeps the
words. Language belongs in Settings. Keep the action icon, name and availability
wording consistent in the Actions panel and in the Add popup.

**The Actions panel** is one search field, one filter button and one list. A row is
36 DIP: the icon in its family colour and the name. One press chooses a row, two or
Enter add it, and it can be dragged. The plus shows on the row under the pointer, on
the focused and on the chosen one; touch has the chosen one. While the pointer is on
the plus or the keyboard is on a row, the canvas and Steps show the place the step
would go. That is a picture only: nothing is written and there is nothing to undo.
The name of a row says the place too, as in “Trim text. Add after step 1”.

The list starts with what runs and says no number while it is whole. The filter menu
holds the families that have something to show and one switch, “Show actions that
can’t run yet”, off at first. When a search also fits actions that cannot run, the
end of the list offers that switch. Never say that a word is unknown to the app:
search reads the aliases of the catalog.

**The Add popup** (`picker_list.rs`) is the same list at one place: the place in
words, the search field, the filter button of the panel and 36 DIP rows of one line
under the names of their families. The switch for actions that cannot run is one and
the same in both. Words in the name of an action come before words in its family. The
popup stands beside the outline of the step to come, at the right, at the left, or
under or over it, and never on it unless the window has no room; then the ring stays
in view. It has no Cancel: Escape and a press outside close it. A form that follows
keeps its Cancel. Down and Up walk from the field through the
offers and the list and back. Enter in the field takes the marked row, and nothing when no
row is marked. A form that follows stands beside the same
place.

**An empty flowchart** (`empty_workflow.rs`) asks what comes first and offers only
actions that run. The logo stands there, and on no other canvas.

**Explain limits in words.** “Can add · Cannot run yet” means the step can be
configured and saved. Properties repeats the limitation after insertion.
“Cannot add yet” is a reference with no activation. “Runs in this version”
describes registry support only. The workflow and its inputs still need validation.

**Keep the gap visible.** Open on the roomier side of the insertion point, with
12 DIP outside the sheet. Limit width to 400 DIP and height to 640 DIP. Shrink
to the available side at 640 × 430. Keep Search, the insertion location and
Cancel fixed while results scroll. Focus Search on open. Up and Down visit
choices, Enter configures and Escape restores the caller. Opening, filtering,
inspecting and cancelling leave the document and canvas unchanged.

## Interaction contract (MAIN)

- **One document, several views.** Steps and both Flowchart orientations present one structured document owned by `lensweft-editor`; one committed edit is one Undo.
- **Command palette** (Ctrl+K) searches commands in English or Vietnamese. The action picker is specified to return focus to its invoking slot; interactive Windows verification of that is pending.
- **Typed binding forms.** [The form policy](../../studio/src/file_form.rs) enables Text mode drafts for Trim, Replace and Date boundary v1. Split and Sanitize filename v1 also preserve drafts for the canonical required `text` input in Single mode. This adds no modes to Insert, Edit All or destination pickers. Only the first three forms show the five-axis [support disclosure](ACTION_FACTORY.md).
- **Observation is presentation.** The Debugger, run presentation, floating controller and the rows of the last run consume bounded, redacted observations; they add no runner, grant or mutation. F5 opens Check, one list of what stops a run and what is worth a look; `runtime_v1::check` names every step that a run would refuse, and opens no file.
- **Ways to run.** The arrow beside Run has three: all steps (Ctrl+F5), up to the chosen step (Ctrl+F10) and step by step (F10). [Up to a step](../../crates/lensweft-editor/src/up_to.rs) cuts the document before the run: what comes later is not asked for, not checked and not run, a loop goes one round, and the results say how far the run went. [Step by step](../../studio/src/stepping.rs) is a real run that waits before every step, in every round. A stop shows what the last step gave, and the start of every other value; it can change nothing and run nothing twice. Stop works at a stop as everywhere else. There is no step back, no value to try and no breakpoint, because the runtime has none.
- **Localization and accessibility.** EN/VI resources are offline and stable-keyed; user-authored values never change with locale. Native accessibility, IME and DPI behavior on Windows 11 is **NOT TESTED** for the current `main`; hosted compile and Linux headless GPUI tests are separate evidence.

## PROPOSED: V2.1 UI direction

Extend the existing native views through their current owners. For each additional form, reuse the binding controls and localized messages, check compact widths and keyboard focus, and test Apply, Cancel and Undo on the shared model. Keep read-only observations separate from commands.

A design reference can suggest interactions. Only evidence on the actual mounted path establishes GPUI behavior. Windows accessibility, IME and DPI require a separate interactive session.

## Reproduce and verify

See the [build and test guide](../guides/BUILD_TEST.md) for the exact `studio/` commands and the Studio hosted job. The UI surfaces have their own procedures: [Studio README](../../studio/README.md), the [inspection and authoring candidates](../../studio/kit/README.md) and the [Windows Studio lab](../../test-lab/windows/STUDIO.md) for an approved interactive session.

## Step forms by task (PROPOSED)

The standard form uses a 340 px panel where space permits. Choose the layout by action ID and version in `ui::form_controls::stage_for`. A stage groups related bindings and keeps the existing form responsible for drafts, eligible earlier results, validation and the command that commits a change. If the current binding profile lacks a required control, keep its ordinary rows.

- Add days pairs the start and result above the intervening weeks. Beyond six weeks, show the first two weeks and the last with a count of omitted weeks. A selected earlier date keeps its identity and suppresses the calculated date.
- Wait groups the amount, display unit and common durations. A preset sets both number and unit. Changing only the unit keeps the displayed number.
- Compare integers evaluates valid literal operands with the editor's scalar operation. A missing or unresolved operand has no preview.
- Compact forms keep short settings alongside their names. Use the catalog's directed field mapping for short choices and preserve the engine's order. A new result name is editable in its Save as row.
- Text changes show the source, the operation and its local preview in reading order. Put text together keeps one editor per piece in a single wrapping field. Drag a grip or use Move up to reorder pieces. The preview shows earlier values as chips until a run supplies their contents.
- Keep 18 px between groups and 6–9 px within each group. Short arithmetic fits on one line. Longer operands align right and show localized groups of digits when blurred. Limit places each editable bound by its handle and the input beside its mark. Drag either bound within the plotted range or enter a whole number for a new range. An invalid divisor has a local explanation and no answer.
- Yes and No share a segmented control beside the earlier-value picker. Show the earlier-value picker on hover or focus. A single Boolean variable is tested directly, so its sentence ends with a fixed Yes. An empty branch can apply a valid condition and then open the step picker at that branch. Each insertion has its own undo.
- Ask for values shows the type beside the question. More contains Required and Show key. Optional answers are marked beside their type. Ask and Confirm keep a positive timeout in milliseconds on the wire. The author chooses the display unit. A message preview never issues a prompt or grants run support.
