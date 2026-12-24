# Studio UI V2.1 and the GPUI Kit, Hero and Lensweft reuse

What the Studio interface is built from today, what it reuses, and which parts of the V2.1 UI direction are still a design reference. Labels (**MAIN**, **PRIVATE SOURCE**, **PROPOSED**) are defined in the [architecture map](ARCHITECTURE.md#status-vocabulary). Verified against `main` `9236017ab5a10a07ceeb9694996f8f8d47a33593`.

## Native stack (MAIN)

Studio is a native Rust/GPUI application, not a web shell. Pins live in `studio/Cargo.toml` and `studio/Cargo.lock`; never upgrade, replace or add a UI dependency without review.

| Layer | Pin | How it is supplied |
|---|---|---|
| `gpui`, `gpui_platform` | `=0.3.0` (crates.io; upstream commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`) | Registry. The Linux build adds X11 for local engineering checks. |
| GPUI Kit (`gpui-component`) | `=0.13.0` from upstream gpui-kit commit `e4017e99e9bf629be9122f70dd29906b9c702b71` | Path override into `.gpui-kit/` prepared by `kit/prepare.py` (verifies the pinned tree and applies the three-file `kit/license.patch`). Features: `gpui-pre`, `tree-sitter-javascript`, `tree-sitter-python`. See [kit/README.md](../../studio/kit/README.md). |
| HeroGPUI (`herogpui-components`, `herogpui-theme`) | `=0.16.0` | The theme uses the registry. The components use a path override into `studio/hero/herogpui-components-0.16.0/` prepared by `hero/prepare.py` from the official crates.io archive plus the tracked `hero/input.patch` (an optional accessibility ID and a read-only composition flag on the text input). See [hero/README.md](../../studio/hero/README.md). |
| Lensweft tokens and brand | `studio/src/style.rs`, `studio/assets/`, [BRAND.md](../../studio/BRAND.md) | Studio visual tokens ([design rules](#design-rules)), theme-specific focus rings, A2 Optical icon and artwork. |

Run both preparation scripts before Cargo reads the workspace. Distribution notices come from `cargo-about` 0.9.3 (`about.toml`, `about.hbs`).

## What is actually reused (MAIN)

| Source | Where it is used | Boundary |
|---|---|---|
| GPUI core | The whole Studio shell, `studio/src/input.rs` (the native message and property input adapts GPUI's Apache-2.0 example input) and every view. | Official GPUI only. |
| GPUI Kit (`gpui_component`) | `studio/src/ui/code_editor.rs` (JavaScript/Python code editor), `studio/src/ui/inspection.rs` (inspection table), `gpui_component::init` in `studio/src/main.rs`, and the standalone `lensweft-inspection` and `lensweft-authoring` binaries. | Used for the two specialized surfaces only. Studio does not launch the standalone binaries. No Kit umbrella crate or driver. |
| HeroGPUI | `studio/src/ui/mod.rs`: the action-picker search field (`Input`, `InputState`) and the theme provider, kept in step with Studio's theme. | HeroGPUI edits the search query only. Studio owns picker commands, draft state, shortcuts, language, theme tokens and workflow history. The message form and property editor keep Studio's own input. |
| Lensweft-owned UI | `style.rs`, `i18n.rs`, `locales/en.json` and `vi.json`, `assets/`, `adaptive.rs`, `workbench.rs`, `rail.rs`, `palette.rs`, `file_form.rs`, `ui/inspection.rs` wrappers. | Source of truth for tokens, localization, focus routing and layout. |

Reuse rule: reuse an existing component, token or command route before writing a new one; record the real consumer. A component that only appears in a mockup or lab is not reuse.

## Design rules

Studio is a tool people keep open all day. It should read as calm and finished: the work is prominent, the chrome is quiet, and every sentence is one a person would say. Tokens live in `studio/src/style.rs` (`metrics`, `Theme`); use them instead of new numbers or colours. The earlier R3 and R4 drawings no longer bind the look. Their behaviour rules (shared model, typed commands, stable IDs, one undo per change, previews that change nothing) still do.

**Type.** One family, three sizes, three weights.

| Use | Token | Weight |
|---|---|---|
| The one thing a panel is about (selected step) | `TITLE` 15 | Semibold |
| Dialog title | `HEADING` 16 | Semibold |
| Step names on cards, active tabs, group names | `BODY` 13 | Semibold |
| Values, rows, buttons, field names | `BODY` 13 | Regular; field names Medium |
| Help, counts, types, status | `CAPTION` 12, muted | Regular |

Text on the canvas follows zoom but never falls below 11.

**Space and density.** Steps of 4: 4 inside a pair, 8 between related items, 12 at panel edges. Controls are 32 high, list rows 30 (compact) or 36 (comfortable), hit targets at least 24. Two chrome rows at most above the work area. Never add a row that only repeats what the screen already shows.

**Shape.** Controls `CONTROL_RADIUS` 6, cards and rail tiles `CARD_RADIUS` 8, dialogs `DIALOG_RADIUS` 10. Only cards, menus and dialogs cast a shadow.

**Colour roles.**

| Role | Meaning |
|---|---|
| `workspace`, `panel`, `titlebar`, `canvas` | Content, header rows, outer frame, work area. Neighbouring surfaces differ by tone, so most need no line. |
| `ink`, `muted` | What to read first; what supports it. |
| `accent`, `selection` | Something to press, or the selected thing. Not decoration. |
| `success`, `warning`, `danger` | Outcome. Always with an icon or a word, never colour alone. |
| `border` | A hairline between regions. |
| `control_outline` | The edge of a field or secondary button; at least 3:1. |

Text meets WCAG AA (4.5:1) on every surface in both themes and control edges meet 3:1. A test in `style.rs` checks each pair.

**Borders.** A line separates regions or marks something editable. Rows, badges and tabs use tone or space instead. No box inside a box.

**States.** Hover changes tone. Focus draws the 2 DIP focus ring. Selection is accent plus tint; a selected step card has a ring outside its border, so the border stays free for the run state and nothing moves. Disabled controls say why in their tooltip and description.

**Marks on values.** A pencil means "type here", a down chevron means "choose from a list". An arrow to the right is kept for controls that open another view.

**Step cards.** Icon tile, name, then what goes in and what comes out: `Typed text → Trimmed order`. A card names the kind of a typed value and never shows the value.

**Words.** Say what happened and what to do next. Do not use internal terms (preflight, declaration, authored, runtime, observed) in the interface. Do not claim more than is known: a lost connection is "the result is not known", not a failure. English and Vietnamese are written together.

## Finding a step (PROPOSED)

**Start with useful work.** Actions and Add action open on steps Studio can add and the
runtime registry supports. Put everyday file and spreadsheet reads, text cleanup,
dates, variables and loops ahead of specialist operations. In the picker, promote
steps that accept the preceding step’s output type. Suggestions never bind a value.
Keep the catalog identity, version and existing form for every result.

**Browse or type.** Search starts across the catalog, including unavailable items.
Choosing a family also reveals its whole range. A checked filter is an explicit
restriction. Clear it to widen the list without losing the query. One family name
and chevron open one menu. Language belongs in Settings. Keep the action icon,
name and availability wording consistent in both places. The panel uses compact
rows for browsing and the picker gives each result a second line.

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
- **Observation is presentation.** The Debugger, run presentation, floating controller and CSV preview consume bounded, redacted observations; they add no runner, grant or mutation. F5 validates the whole draft, then runs only the bounded simulation.
- **Localization and accessibility.** EN/VI resources are offline and stable-keyed; user-authored values never change with locale. Native accessibility, IME and DPI behavior on Windows 11 is **NOT TESTED** for the current `main`; hosted compile and Linux headless GPUI tests are separate evidence.

## PROPOSED: V2.1 UI direction

Extend the existing native views through their current owners. For each additional form, reuse the binding controls and localized messages, check compact widths and keyboard focus, and test Apply, Cancel and Undo on the shared model. Keep read-only observations separate from commands.

A design reference can suggest interactions. Only evidence on the actual mounted path establishes GPUI behavior. Windows accessibility, IME and DPI require a separate interactive session.

## Reproduce and verify

See the [build and test guide](../guides/BUILD_TEST.md) for the exact `studio/` commands and the Studio hosted job. The UI surfaces have their own procedures: [Studio README](../../studio/README.md), the [inspection and authoring candidates](../../studio/kit/README.md) and the [Windows Studio lab](../../test-lab/windows/STUDIO.md) for an approved interactive session.
