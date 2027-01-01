# Studio components, tokens and how to add UI

Short working reference for the native Studio. Start with
[Building a screen from the parts](../architecture/STUDIO_UI.md#building-a-screen-from-the-parts): new and
moved screens use `parts::Parts`. The pieces below are the ones existing screens still share. Update this page
when a piece gains or loses a consumer.

## Tokens (`studio/src/style.rs`)

| Need | Use | Value |
|---|---|---|
| Surfaces | `workspace`, `panel`, `titlebar`, `canvas`, `node` | per `Theme::LIGHT` / `DARK` |
| Text | `ink`, `muted` | body and secondary |
| Lines | `border` (decorative), `control_outline` (meaningful, 3:1) | |
| State | `accent`, `selection`, `hover`, `focus`, `success`, `warning`, `danger` | |
| Primary action | `PRIMARY`, `PRIMARY_TEXT`, `PRIMARY_HOVER` | one primary per surface |
| Type | `metrics::CAPTION` 12, `BODY` 13, `TITLE` 16, `HEADING` 20 | family `style::FAMILY`, headings `style::DISPLAY` |
| Height | `BAR` 52, `BUTTON` 32, `FIELD` 36, `TILE` 26 | dense row `run_rows::ROW` 28, target floor 24 |
| Radius | `CONTROL_RADIUS` 8, `CARD_RADIUS` 10, `DIALOG_RADIUS` 12 | |
| Spacing | 4 px grid: `gap_1` 4, `gap_2` 8, `gap_3` 12 | |

Do not add colours. A tinted fill is `run_rows::tint(tone)` (12%) under a full-strength glyph.

## Components

| Piece | Where | Consumers | Notes |
|---|---|---|---|
| `button`, `button_base` | `studio.rs` | all surfaces | `button` already sets `hover`; both set `focus_visible` |
| `Theme::focus_ring`, `primary_focus_ring` | `style.rs` | every focusable | inset, no layout change |
| `Icon::glyph` | `style.rs` | all | 16 px body |
| `commands::tip` | `commands.rs` | icon-only controls | pair with `aria_label` |
| `dialog_shell` | `settings.rs` | Settings, results fixture | modal frame |
| `run_rows::heading` / `note` | `run_rows.rs` | Steps, Inputs, Outputs, Locals, Trace, Attempts | title plus quiet note |
| `run_rows::row` | `run_rows.rs` | values, trace, attempts | full fact in the accessible name |
| `run_rows::ValueRow` | `run_rows.rs` | sent inputs, outputs | name, type, value, size, state on one line |
| `run_rows::strip_tab` | `run_rows.rs` | Properties / Variables | one text tab of a header strip; the caller adds role, name, focus and keys |
| `run_rows::tab_mark` | `run_rows.rs` | Library and Designer tabs | 2 DIP accent line; the tab must be `relative` |
| `run_rows::badge`, `disc` | `run_rows.rs` | rows, Run head | glyph differs per outcome, never colour alone |
| `file_form::field_anatomy` | `file_form/` | Properties, Edit all fields | label, requirement and type from the SDK descriptor |
| `Studio::changed_heading` | `file_form/saved_values.rs` | Edit all fields | "Changed" in words beside a reset for that one field; staged state only |
| `flowchart_node_output::caption` | `flowchart_node_output.rs` | flow cards | `source → destination`, names only |
| `ExecutionStatus` (`label`, `detail`, `icon`, `tone`) | `in_memory_run.rs` | run view, Results | the only source of run state text |
| `panel_header` | `studio.rs` | Library, Properties | one row; takes any element as the title, so tabs can name the panel |
| `shell_bar`, `notice_view` | `shell_bar.rs` | workbench, run view | the one bar with its narrow levels; the latest notice over the canvas |
| `shared_field_edit` | `file_form/` | Edit across steps | one typed field for several selected steps, one undo |
| `saved_local_ui` | `file_form/` | saved Output fields | creates and binds a Local in one undo |
| `library::semantic_icon` | `library.rs` | Library, picker, Steps, Flowchart, Properties | the only map from a catalog icon name to a mask |
| `library/panel.rs` | `library/` | Actions panel | rows, headings, plus and the place shown on the canvas; adding goes through `add_library_entry` |
| `library/families.rs` | `library/` | Actions panel | filter menu and folding; view state, never part of the workflow |
| `library_key_stops` | `library.rs` | every Library key route | rows plus folded or focused headings, with their scroll slots |
| `right_panel_tabs`, `variables_tab` | `variables_tab.rs` | right panel | rows open the Variables manager; any other selection returns to Properties |
| `data_page.rs`, `data_page_view.rs` | `studio.rs` | Data | everything the workflow works with, from its declarations and the last report; read only, it runs and reads nothing |
| `subflow_steps.rs` | `in_memory_run.rs`, `check.rs` | results, history, Check | leads from a step inside a subflow to the step that calls it |
| `run_questions.rs` | `in_memory_run.rs` | before a run | one dialog, one question for each value and each file; the answers of the last run stay in memory only |
| `check.rs` | `check.rs` | Check panel, Run, marks on steps | what has to change before a run; the only list of problems, built from `runtime_v1::check` plus what only Studio knows |
| `editor_body_above` | `studio.rs` | run view, questions, Results sheet | reserves room below the Canvas |

GPUI Kit is initialized in `ui/mod.rs` (`init_studio_kit`). KIT-2 projects
Studio's light and dark tokens there and shares search fields, menus and
scrollbars through `ui/`. Check the shared controls before writing a control.
Extract a piece only when a second real consumer exists.

## Rules that are easy to break

- Automatic fit never goes below 75 percent (`READABLE_FIT_MIN`). Only a manual zoom reaches `MIN`, 40.
- Flow cards are 272 by 60 with a 36 DIP connector and a 24 DIP insertion target. Measured control bounds are
  inside the 1 DIP border, so tests read 270 by 58.
- A wide Overview is a docked column and narrows the graph. Closing it can clamp the scroll offset.
- GPUI panics in debug builds when `hover` is set twice on one element. For a custom hover start from
  `button_base`, not `button`.
- `on_next_frame` runs before that frame paints, so `FocusHandle::is_rendered` is still false there.
  Verify the painted control in the handler itself, then act.
- The questions and the run view are painted above the read-only scrim. Anything that must stay usable
  during a run belongs there or in the one bar, not in the panels.
- A Text input may read an earlier step's Output. `validate_reference` alone rejects that; the editor
  admits it (`prior_text.rs`). Use `binding_lens_query::readable_reference` when showing accepted uses.
- Canvas keys such as Delete act on the selected step from anywhere in Studio. A new focusable surface
  that is not the canvas needs its own key context, excluded in `canvas_keys` (`studio.rs`).
- Icons are exact masks from the R3 kit. Add the file and its catalog name; do not draw or edit a glyph.
- Runtime V1 reports no timing. Do not show a duration as if it did.
- Field type, role and requirement come from the catalog descriptor. Never key UI on an action ID.
- EN and VI text ship together through `Msg::Source(en, vi)`.

## Adding or changing a surface

1. Find the R4 state and its measurements; note the height, padding and type size.
2. Reuse a row, badge or button above. Put the complete fact in the accessible name.
3. Run the mounted tests for the surface, then capture the four scenes and look at them:
   1440 EN light, 1024 VI dark, 640 EN dark, 640 VI light.
4. Record what still differs in the discrepancy register with a number, not an adjective.
