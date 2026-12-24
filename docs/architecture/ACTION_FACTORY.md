# Action Factory SDK contract

How an Action becomes authorable in Studio, and exactly what the contract does and does not give. Labels (**MAIN**, **PRIVATE SOURCE**, **PROPOSED**) are defined in the [architecture map](ARCHITECTURE.md#status-vocabulary). Verified against `main` `9236017ab5a10a07ceeb9694996f8f8d47a33593`.

## Summary

- **MAIN**: a small, read-only, *internal* projection of the existing catalog: `studio/src/catalog/action_factory.rs`. It resolves one exact action/version, lists its directed fields in original descriptor order and says how Studio authors it. It is not a plugin ABI, registry, schema or permission.
- **MAIN**: six Actions are routed through it by the Studio binding form (`studio/src/file_form/factory_rows.rs`).
- **PRIVATE SOURCE** is outside the public projection. No unmerged provider counts as a consumer.
- **PROPOSED**: the V2.1 contract additions [below](#proposed-v21-contract-additions).

## Identity (MAIN)

```text
ActionIdentity { id, version }
FieldIdentity  { action: ActionIdentity, role: Role, key }
```

A field is identified by **action ID, version, direction (role) and key**. Neither a label nor a row position is identity. `text.replace@1` has both an input `text` and an output `text`; they are different fields and an error on one must not mark the other. Roles come from `lensweft_catalog::Role`: `Input`, `VariableInput`, `CredentialInput`, `Output`. Picker binding modes are fixed by role in `Role::modes`: ordinary inputs allow literal, variable, resource and expression; variable-only and output roles allow variable; credential inputs allow resource or variable.

## Projection API (MAIN)

```rust
pub(crate) fn present(identity: ActionIdentity<'_>) -> Result<ActionPresentation, Availability>
```

- Resolution is exact through `lensweft_catalog::resolve(id, Some(version))`. An unknown ID returns `Availability::UnknownId`. An incorrect version returns `Availability::UnknownVersion`, including a structural ID because controls resolve only with `None` and this function always supplies a version. The Action projection requires an exact ID and version.
- `ActionPresentation` carries the descriptor, `listed_in_studio` (an entry exists in Studio's list, not necessarily in a given search), `authoring: CatalogAuthoring`, and `fields()`.
- `CatalogAuthoring` is one of `NotOffered` (Studio does not offer insertion), `Dedicated` (insertion exists outside the binding form) or `BindingForm`.
- `fields()` returns the existing form rows in descriptor order and never adds a binding mode. `field(FieldIdentity)` finds a row only under the exact action, version, role and key.
- Rows exist only when the Studio entry `uses_binding_form()`: the first field is an input and every field has a shared label from `binding_label` (a label is shared only when direction, key, role, type, requiredness and choice policy agree). Hidden optional fields are not revealed.

The projection is not a check of document state and not permission to apply a change. `lensweft_catalog::availability` returns `Unsupported` for every known action in this foundation: the catalog describes metadata and grants no execution.

## Real consumers (MAIN)

| Consumer | What it does |
|---|---|
| [Row selection](../../studio/src/file_form/factory_rows.rs) (`factory_fields`, `form_fields`) | Six v1 forms use the projection. Insert and All take the complete form. Single selects one directed row by identity. For `text.split`, `text.sanitize_filename` and `data.lookup`, Single additionally requires pointer equality with the canonical row. The other three (`text.trim`, `text.replace`, `date.boundary`) use identity alone. A rejected request for a routed form returns `None`. Other actions retain their existing selection logic. |
| `studio/src/file_form.rs` | Calls `form_fields(entry, mode)` when opening the binding form; `None` shows the localized "binding unavailable" message. `ea01_properties` limits the five-axis support disclosure to `text.trim`, `text.replace` and `date.boundary` v1. |
| Tests | `catalog/action_factory.rs` (`exact_resolution_never_falls_back`, `membership_listing_and_existing_authoring_are_distinct`, `same_key_is_directed_and_localized_from_existing_labels`, `rejects_stale_action_version_role_or_key`, `date_choices_and_lookup_types_remain_canonical`, `existing_hidden_optional_fields_are_not_revealed`) and `file_form/action_factory_wiring_test.rs` (`factory_wiring_accepts_only_exact_directed_canonical_fields`, `factory_split_rejects_a_noncanonical_single_row`, `factory_sanitize_and_lookup_require_the_directed_canonical_row`). |

Studio's binding-form entries today are `file.checksum`, `file.read_text`, `file.exists`, `csv.read`, `text.replace`, `text.sanitize_filename`, `text.split`, `text.trim`, `date.boundary` and `data.lookup` (`form_entry` in `studio/src/catalog.rs`). Only the six named above are Factory-routed.

## One declaration for a simple action (MAIN)

An action that takes typed values and gives one typed value is written once, as a `Recipe` in [`crates/lensweft-editor/src/recipe.rs`](../../crates/lensweft-editor/src/recipe.rs). This is internal: it is not a plugin interface, and nothing outside this repository can add one.

| Part | Where it comes from |
|---|---|
| Names, fields, types, choices, effect | The catalog entry. A recipe repeats none of them. |
| Limits of a field (`Count`, `NotEmpty`, `OneCharacter`) and `early`, a check over more than one field | The recipe. The editor refuses a typed value that breaks them; a run checks them again, because a value can come from a variable. |
| `needs`: what the run has to be given, today only the date of today | The recipe. A run without it is refused before its first step. |
| `work`: the calculation | The recipe. It cannot fail other than with `Invalid` or `Limit`. |
| `samples`: values with their answer or their problem | The recipe. The common tests run all of them. |

The editor, the runtime and the Studio form all read this one declaration, and there are three common tests: `every_recipe_fits_its_catalog_entry_and_gives_its_samples` in the editor, `tests/recipes.rs` in the runtime (whole runs with typed values and with variables, a variable of the wrong type) and `file_form/recipe_test.rs` in Studio (from the picker into the workflow, one Undo). A recipe that needs nothing must be `Pure` in the catalog; one that needs the date must be `Read` without capabilities. An action with another effect is not a recipe: it needs its own runtime family and its own review.

A field of the type JSON is a text of `Pieces`: typed text, Text and whole-number variables, and dates in one of three orders, up to 64 pieces and 8192 bytes. The work of the recipe gets the finished text. `text.format` version 2 is the first with one, and has no form yet, so the picker does not offer it. The variables inside the setting count as variables of the step everywhere: they must be there before the step runs, and a copied step takes the copied ones.

A recipe adds no action to the catalog and gives no permission. The hold on file writes is not affected.

## Invariants every consumer keeps

1. **Describe, never grant.** Adding a form adds no capability, binding mode, validation rule, insertable action or execution.
2. **Directed identity.** Look rows up by `FieldIdentity`; reject stale action, version, role or key.
3. **One mutation path.** The Factory selects and presents rows. It never validates or applies a binding; the Editor stays the sole mutator and checks every transaction. One Apply is one Undo; Cancel and no-op change nothing.
4. **Exact values.** Literal text keeps whitespace and leading zeros; an explicitly empty value differs from an absent binding; Decimal and Integer are not routed through floating point.
5. **Unknown stays unknown.** An unconfirmed choice vocabulary stays free text with a warning. Only vocabularies recorded in the catalog (for example `date.boundary@1.which`: `start_of_month`, `end_of_month`) become a fixed choice. Defaults and enum values are never inferred from a familiar name.
6. **Separate questions.** Catalog, authoring, backend, simulation and run eligibility are separate; a valid form never implies the others.

For step-by-step work see [Action development recipes](../guides/ACTION_RECIPES.md).

## PROPOSED V2.1 contract additions

These proposals generalize the existing [projection](../../studio/src/catalog/action_factory.rs) and [binding form](../../studio/src/file_form.rs). Each needs review and independent evidence before adoption.

- Extend routing one form at a time. Prove exact identity, refused stale requests, literal round trips and a single Editor transaction. Check that switching modes and cancelling preserve the applied document.
- Extend support disclosure only where each of the five answers has a source. An absent answer must never become execution permission.
- Keep descriptor versions, effects, choices, requiredness and binding modes unchanged. Any extension ABI is deferred pending an ADR and separate security and compatibility review.

All ten structural IDs use the `control.` prefix with one of `if`, `switch`, `for_each`, `while`, `try`, `call`, `return`, `break`, `continue`, `stop`. These controls have no descriptor fields. Keep control properties in the structured editor.
