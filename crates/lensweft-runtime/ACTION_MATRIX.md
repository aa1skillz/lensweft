# Reproduce the action evidence matrix

From the workspace root:

```sh
cargo test --locked --offline -p lensweft-runtime --example action_matrix
cargo run --locked --offline -p lensweft-runtime --example action_matrix > actions.tsv
```

One row per versioned action in the checked-in catalog, excluding structural
controls. The probe uses synthetic bindings only. It never opens the file
named in a binding. No generated matrix is consulted at runtime.

| Column | What a positive result establishes |
| --- | --- |
| defined | Exact ID/version resolves. |
| discoverable_en_vi | Searching the stable ID returns the entry in both catalog locales. |
| editor_authorable | Insert with required fields via an editor command; save to bytes, reopen editable and compare the typed document. |
| editor_configurable | Change each required binding individually, round-trip it, then restore the original body in one Undo. |
| required_fields_validated | Removing or mistyping each required binding is rejected without changing the document or undo depth. |
| portable_text | The [bounded Text adapter](PORTABLE_TEXT.md) returns the expected value, node ID and destination from those exact saved bytes. |
| portable_json | The [Parse JSON adapter](PORTABLE_TEXT.md#typed-json-output) binds the expected typed object, node ID and destination from those exact saved bytes. |
| portable_text_list | The [Split adapter](PORTABLE_TEXT.md#typed-text-list-output) binds a List of two exact, untrimmed Text values with the expected IDs. |
| scoped_read_source | Separate [grant-based adapters](src/lib.rs) exist in source. This probe neither exercises nor approves them. |
| simulation_plan | The draft simulator admits this draft for planning; no live action is dispatched. |
| native_executable, production_accepted | Always unverified here. Separate acceptance evidence is necessary. |

The editor probe tries literal Text, Boolean and FilePath inputs and at most
one Text, Boolean, DataTable, JSON or List output. It omits optional fields. A
`no_witness` row means this bounded fixture could not establish support, not
that all alternatives are impossible. `not_probed` makes no claim;
`refused` applies to the named adapter or simulation only. No row certifies
Studio Properties, every binding mode, business correctness, publication,
interactive Windows behavior or production readiness.

The probe finds 152 actions by ID in both locales, 15 editor witnesses,
three Text results, one JSON result, one List of Text results, three
separately scoped read adapters and one admitted Log simulation. Do not
add these columns together.
