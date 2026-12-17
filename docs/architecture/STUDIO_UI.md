# Studio UI V2.1 and the GPUI Kit, Hero and Lensweft reuse

What the Studio interface is built from today, what it reuses, and which parts of the V2.1 UI direction are still a design reference. Labels (**MAIN**, **PRIVATE SOURCE**, **PROPOSED**) are defined in the [architecture map](ARCHITECTURE.md#status-vocabulary). Verified against `main` `9236017ab5a10a07ceeb9694996f8f8d47a33593`.

## Native stack (MAIN)

Studio is a native Rust/GPUI application, not a web shell. Pins live in `studio/Cargo.toml` and `studio/Cargo.lock`; never upgrade, replace or add a UI dependency without review.

| Layer | Pin | How it is supplied |
|---|---|---|
| `gpui`, `gpui_platform` | `=0.3.0` (crates.io; upstream commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`) | Registry. The Linux build adds X11 for local engineering checks. |
| GPUI Kit (`gpui-component`) | `=0.13.0` from upstream gpui-kit commit `e4017e99e9bf629be9122f70dd29906b9c702b71` | Path override into `.gpui-kit/` prepared by `kit/prepare.py` (verifies the pinned tree and applies the three-file `kit/license.patch`). Features: `gpui-pre`, `tree-sitter-javascript`, `tree-sitter-python`. See [kit/README.md](../../studio/kit/README.md). |
| HeroGPUI (`herogpui-components`, `herogpui-theme`) | `=0.16.0` | The theme uses the registry. The components use a path override into `studio/hero/herogpui-components-0.16.0/` prepared by `hero/prepare.py` from the official crates.io archive plus the tracked `hero/input.patch` (an optional accessibility ID and a read-only composition flag on the text input). See [hero/README.md](../../studio/hero/README.md). |
| Lensweft tokens and brand | `studio/src/style.rs`, `studio/assets/`, [BRAND.md](../../studio/BRAND.md) | R3 visual tokens, theme-specific focus rings, A2 Optical icon and artwork. |

Run both preparation scripts before Cargo reads the workspace. Distribution notices come from `cargo-about` 0.9.3 (`about.toml`, `about.hbs`).

## What is actually reused (MAIN)

| Source | Where it is used | Boundary |
|---|---|---|
| GPUI core | The whole Studio shell, `studio/src/input.rs` (the native message and property input adapts GPUI's Apache-2.0 example input) and every view. | Official GPUI only. |
| GPUI Kit (`gpui_component`) | `studio/src/ui/code_editor.rs` (JavaScript/Python code editor), `studio/src/ui/inspection.rs` (inspection table), `gpui_component::init` in `studio/src/main.rs`, and the standalone `lensweft-inspection` and `lensweft-authoring` binaries. | Used for the two specialized surfaces only. Studio does not launch the standalone binaries. No Kit umbrella crate or driver. |
| HeroGPUI | `studio/src/ui/mod.rs`: the action-picker search field (`Input`, `InputState`) and the theme provider, kept in step with Studio's theme. | HeroGPUI edits the search query only. Studio owns picker commands, draft state, shortcuts, language, theme tokens and workflow history. The message form and property editor keep Studio's own input. |
| Lensweft-owned UI | `style.rs`, `i18n.rs`, `locales/en.json` and `vi.json`, `assets/`, `adaptive.rs`, `workbench.rs`, `rail.rs`, `palette.rs`, `file_form.rs`, `ui/inspection.rs` wrappers. | Source of truth for tokens, localization, focus routing and layout. |

Reuse rule: reuse an existing component, token or command route before writing a new one; record the real consumer. A component that only appears in a mockup or lab is not reuse.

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
