# Portable Text

From the workspace root:

```sh
cargo run --locked --offline -p lensweft-runtime --example portable_text
cargo run --locked --offline -p lensweft-runtime --example portable_text -- --stdin < crates/lensweft-runtime/examples/text/trim.lwflow
cargo run --locked --offline -p lensweft-runtime --example portable_text -- --stdin < crates/lensweft-runtime/examples/text/sanitize_filename.lwflow
cargo test --locked --offline -p lensweft-runtime --test portable_text
```

The first command executes [trim](examples/text/trim.lwflow) and feeds its
bound Text into [replace](examples/text/replace.lwflow) by ID. The two separate
synthetic workflows share one host deadline. Expect `Đơn-2026-08`, not the
original padded slash-separated code. These are actual portable transforms,
not a general multi-step runner or F5 simulation.

Each `--stdin` command reads one literal-only workflow from standard input
through EOF (2 MiB maximum). Expect `Portable Text: complete (one Text result,
masked)`. There is no path argument, external variable injection, value echo
or persistence. Supplying the replace fixture alone fails because its source
is a variable and standard input provides no host bindings. Stdin acquisition
precedes the example's action deadline; the CLI is not an IPC service.

## Host contract

Call `portable_text::execute(Request { workflow, revision_hash, inputs,
control, deadline }, &mut slot)` with an empty `Option<Bound<String>>`. Supply
the SHA-256 of the exact independently selected workflow bytes, the original
absolute action deadline and live WaitControl, and a map from each referenced
Text workflow input ID to its `Input::Text`. Missing, extra, nested or wrongly
typed values are refused. Literals need no entry. A digest pins the bytes;
it confers no authority. The example host selects the supplied in-memory snapshot.

Only one root action in an editable v1 workflow is admitted. The shared editor
checks declarations, scope, stable IDs and writable local/output bindings;
the adapter checks its exact Pure action subset with no capabilities. Every
field is Text and each input and output is limited to 8,192 UTF-8 bytes.

- `text.trim@1` removes leading and trailing Unicode whitespace, preserving
  interior content and normalization.
- `text.replace@1` replaces non-overlapping, case-sensitive literal matches
  from left to right. Empty `from` is rejected. Empty `to` deletes matches.
  No regex, interpolation, recursion, truncation or implicit conversion.
- `text.sanitize_filename@1` maps input `text` to output `name`, both Text.
  The [sample](examples/text/sanitize_filename.lwflow) yields
  `Đơn_2026_08_.csv` in memory. The host still masks stdin results.

The filename transform is a bounded suggestion policy, not path validation.
It removes trailing ASCII periods/spaces, substitutes one underscore for
each Unicode control or [reserved Win32 punctuation character](https://learn.microsoft.com/windows/win32/fileio/naming-a-file#naming-conventions),
and prefixes an underscore for device stems (even before extensions).
The conservative device set follows this runtime's Windows guard, including
`CONIN$`, `CONOUT$`, COM/LPT digits 0–9 and superscripts ¹, ², ³.
Empty or whitespace-only results and results over 255 UTF-16 code units
are rejected, never replaced with a default or truncated. Other Unicode
is preserved without normalization. This does not ensure uniqueness,
display safety or filesystem compatibility. It **never** constructs a
FilePath, resolves a directory, opens a file or grants any form of access.

Only the complete value, node ID and destination ID reach the caller.
The host remains responsible for display approval, sensitive output handling
and any later publication. Stop, cancellation and deadline checks are
cooperative, not preemptive during decode or a single bounded string search.
No grants, native effects, scheduler, retries, catalog availability change
or production acceptance are implied.
