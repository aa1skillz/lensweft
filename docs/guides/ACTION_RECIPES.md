# Action development recipes

Practical, ordered recipes for working on Actions at `main` `9236017ab5a10a07ceeb9694996f8f8d47a33593`. Read the [Action Factory contract](../architecture/ACTION_FACTORY.md) first; it defines identity, the read-only projection and the invariants every recipe keeps. Commands assume the [build and test guide](BUILD_TEST.md): root commands use Rust 1.99.1, `studio/` commands use Rust 1.100.0 after the UI preparation scripts.

An Action is described, authored, simulated and run through separate gates. Finishing one recipe never completes another, and none grants execution.

## Recipe 1: add a binding form for an Action already in the catalog

Use when the Action's exact v1 descriptor exists and Studio should let people edit its bindings.

1. **Read the descriptor.** `lensweft_catalog::resolve(id, Some(1))` must succeed. Note each field's direction, key, type, requiredness, binding modes and `Choices` (`Unspecified`, `Unconfirmed`, `Known`). Do not infer defaults or enum values from the name.
2. **Prove the Editor round-trip first.** Cover insert, per-field edit, save, reopen and one-Undo restore in `crates/lensweft-editor/tests/` (see `catalog_authoring.rs`). The [action evidence matrix](../../crates/lensweft-runtime/ACTION_MATRIX.md) shows what each probe establishes.
3. **Register the form.** Add `form_entry("<id>", Group::…)` to the entry list in `studio/src/catalog.rs`. A form qualifies only if its first field is an input and every field has a shared label (`binding_label`). Current forms have at most four rows; check focus capacity and scrolling before extending that shape.
4. **Labels.** Reuse a `binding_label` arm only when direction, key, role, type, requiredness and choice policy all agree. A new arm needs review. Add the message to both `studio/locales/en.json` and `vi.json` (keys are CamelCase; blank or duplicate messages fail the build-time check in `locales/compiler.rs`).
5. **Test the wire data.** In the style of `studio/src/binding_form_test.rs`: pin the expected keys independently to R3; exercise the saved wire data, Cancel, one Undo, stale-session refusal and simulation refusal. A new binding mode, validation rule or execution each need their own evidence.
6. **Check:** from `studio/`, `cargo test --locked --offline --bin lensweft-studio file_form::` (the binding-form tests live in `studio/src/binding_form_test.rs`, mounted as `file_form::tests`) plus the full suite, then Clippy with warnings denied.

Done when the form edits exactly the declared fields, grants nothing and every refusal path is tested.

## Recipe 2: route a form through the Action Factory

Use when the form's rows must come from the canonical directed projection (the pattern used by the six Factory-routed Actions).

1. Complete Recipe 1 for the Action at version 1.
2. In `studio/src/file_form/factory_rows.rs` `form_fields`, add the ID to the `exact_single` match. Both branches route Insert and All to the full Factory form. For Single, `false` checks the directed identity, and `true` also requires pointer equality with the canonical row. Keep the `entry.version != 1 → None` guard: never fall back to another direction, version or matching label.
3. Add a wiring test beside `studio/src/file_form/action_factory_wiring_test.rs`: accept only exact directed canonical fields; reject a stale or noncanonical Single row; same key in input and output stays distinct.
4. Extend the Factory unit tests in `catalog/action_factory.rs` only if projection behavior changes (it should not).
5. **Check:** `cargo test --locked --offline --bin lensweft-studio action_factory` from `studio/` (the filter matches `catalog::action_factory` and `file_form::action_factory_wiring_test`).

Coordinate changes to the shared Studio host with the integration owner.

## Recipe 3: add or change a choice vocabulary or default

Choices and defaults are contract, not implementation detail.

- Only an Owner-approved wire proposal may add choices to the generated catalog (the precedent is `date.boundary@1.which`: `start_of_month`, `end_of_month`, recorded in the [catalog README](../../crates/lensweft-catalog/README.md)). Unconfirmed vocabularies (for example HTTP methods) stay free text with a visible warning.
- Never hand-edit `crates/lensweft-catalog/src/generated.rs`. Change `generate.py` inputs through an approved proposal, regenerate from the original R3 archive, review the diff and run `cargo test --locked -p lensweft-catalog`.
- Adding a new Action ID is a scope change against the R3 freeze (152 definitions are preserved as-is). It needs an Owner decision and an ADR, not a recipe.

## Recipe 4: add a bounded portable adapter

Portable adapters execute a single, revision-pinned, bounded step without granting file or system access.

1. Specify inputs, outputs, limits and refusals in `crates/lensweft-runtime` documentation first (see [Portable Text](../../crates/lensweft-runtime/PORTABLE_TEXT.md) for the shape: literal inputs, host bindings, a deadline, masked results, exit codes).
2. Implement in `crates/lensweft-runtime/src/` with tests in `crates/lensweft-runtime/tests/` (for example `portable_text.rs`, `portable_json.rs`, `portable_split.rs`). Workflow strings never open a file; any read goes through a host-supplied grant and snapshot.
3. Probe it with the evidence matrix (`cargo run --locked --offline -p lensweft-runtime --example action_matrix`). A positive column proves only that column; `native_executable` and `production_accepted` stay unverified.
4. Exposing the adapter in Studio (F5 or a Test command) is a separate change with its own evidence and refusal tests. A portable adapter existing does not make an Action runnable.

## Recipe for a simple action: one declaration

Use this when the action takes typed values and gives one typed value, with no effect outside the run. See [the contract](../architecture/ACTION_FACTORY.md#one-declaration-for-a-simple-action-main).

1. The catalog has the action with its exact fields. A later version goes beside version 1, which stays as it is.
2. Write one `Recipe` in `crates/lensweft-editor/src/recipe/`, with a sample for each rule and each limit, and add it to `all()`.
3. Add the entry to the Studio list, and a label in `studio/src/catalog/pure.rs` for a field key that has none.
4. Run the common tests of the editor, the runtime and Studio. Write a test of its own only for what the samples cannot say.

## Recipe 5: hand off an Action change

Use the [Definition of Done](../governance/QUALITY_GATES.md#definition-of-done): record base SHA, exact command, environment, observed result and the evidence level you actually reached. If you produced the change you can claim producer PASS only; independent QA, mounted GPUI, hosted CI and any native claim are separate and need a different qualified party or environment.

## Read web results into a table

Choose the JSON list and map columns by field path. When the service caps a page, offset mode advances by the number of rows received. A short page can end the read after a full page of the declared size has been observed. Set a terminal status explicitly if the service uses one after the first page.

The request, response-size, and timeout limits apply across pages and retries of the step in the run. Records can move between pages if the server changes the list during the read.

## Anti-patterns

- Presenting catalog membership, a valid form or a badge as "supported" or "runnable".
- Matching a row by label or position instead of `FieldIdentity`.
- Converting Decimal or Integer through floating point; trimming or normalizing a literal on the way in.
- Showing only the Studio subset in counts: "152 definitions + 10 structural controls" is source inventory, not backend coverage.
- Copying design-lab code, timers or fixtures into product source.
