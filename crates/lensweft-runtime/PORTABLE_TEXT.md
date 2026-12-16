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

## Check inputs without running the action

```sh
cargo run --locked --offline -p lensweft-runtime --example portable_text -- --check < crates/lensweft-runtime/examples/text/trim.lwflow
cargo run --locked --offline -p lensweft-runtime --example portable_text -- --check < crates/lensweft-runtime/examples/text/replace.lwflow
cargo test --locked --offline -p lensweft-runtime --test text_bindings
```

The Trim sample passes. The Replace sample **exits 1 by design**: its
`text` field needs a host Text input and stdin cannot provide one. The
checker never executes the action, opens a workflow path, emits an input
value or prints workflow IDs. On failure stdout is empty. Use the existing
host API for workflows with variables, not shell arguments containing data.

A host can call `portable_text::check_bindings(Request { ... })` with its
actual input map. It returns `Ok(())` for resolved input bindings or a
`CheckError` with the coarse reason and all affected input fields in
operation order. For example, one missing variable used in both `text`
and `from` yields two field diagnostics. Unreferenced host inputs are
reported once, without their names. The editor must first admit the
exact wire schema: missing keys, renamed fields, invalid scope and
unknown versions do not yield field diagnostics. An empty `to` is a
valid deletion; an empty `from` is not a valid pattern.

This checks **inputs only**, not Studio draft policy, output constraints
or execution permission. For example, expansion may still exceed the
result budget. Use the original absolute deadline and control across
both calls. Execution always rechecks the exact wire and current inputs;
a successful check is never an admission token.

### Check the Replace result limit without executing

Use the optional `--check-replace-result` stdin mode for exactly one
`text.replace@1` root step with literal inputs:

```sh
cargo run --locked --offline -p lensweft-runtime --example portable_text -- --check-replace-result --locale vi < example.lwflow
```

English is the default; `--locale en` and `--locale vi` affect diagnostics only.
The usual `--check` still checks bindings without looking at result limits.
The Replace check reports whether the complete result fits in 8,192 UTF-8
bytes, including the unmatched suffix. It does not allocate the resulting
Text, execute the step or publish a result. Refusals leave stdout empty and
never echo workflow data or IDs. A single-space Find and empty Replace are
valid; an empty Find is not. This mode still does not provide host variables,
preview a value, run F5 or grant execution.

For real host Text inputs use `portable_text::check_replace_result` with the
exact independently pinned workflow and the original deadline and control.
It uses the same literal, case-sensitive, non-overlapping match walk and
UTF-8 budget as execution, without collecting pieces. `ResultLimit` means
result expansion only; `Preflight(CheckError)` distinguishes prior binding,
scope, revision and wait refusals. Execution still validates the current
inputs and bytes independently and never trusts a check result.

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

## Typed JSON output

Use the separate host calls `portable_text::check_json(request)` and
`portable_text::execute_json(request, &mut slot)` for **data.parse_json@1**
only. The original Text calls and Text CLI do not accept this operation.
The [invoice draft](examples/parse_json.lwflow) expects one Text input by
ID `source`. Supplying `{"code":"0007","paid":false,"memo":null}` binds
that object to `invoiceData` without converting the code into a number.
The host inspects the typed value through `step.value.as_value()`.

- The editor admits literal Text or a Text workflow input for `text`, and
  a writable local or output of type `JSON` for `value`. No JSON inputs,
  interpolation, expression evaluation, fallback operation or I/O.
- The check parses and discards the result. Execution rechecks all inputs,
  exact revision, Stop, cancellation and the original absolute deadline,
  including a checkpoint after the bounded, non-preemptive parse.
- Input is at most 8,192 UTF-8 bytes including whitespace. The editor's
  existing decoder counts the root as depth zero and permits depth 64.
  It rejects duplicate decoded keys, invalid syntax and trailing data.
  Diagnostics include neither payload nor parser details. Numbers retain
  decimal precision; JSON null is distinct from an unbound slot.
- Only a complete `Bound<lensweft_editor::workflow::JsonValue>` enters an
  empty slot. The host must protect this data like any other sensitive
  result. Studio shows the variable type; no new Properties form, palette
  insertion, simulator action, native execution or grant is enabled.

```sh
cargo test --locked --offline -p lensweft-runtime --test portable_json
```

## Typed Text list output

For the [Split example](examples/split.lwflow), bind Text values
`code = "Đơn/007//"` and `separator = "/"`. The host calls
`portable_text::check_split(request)` and then
`portable_text::execute_split(request, &mut slot)`. The second call
independently rechecks everything. Only `text.split@1` is accepted.
The result is a single `Bound<Vec<String>>` for destination `segmentsList`:
`["Đơn", "007", "", ""]`. The output is never interpreted as paths,
commands or CSV. Protect the returned data as any other sensitive result.

- Both required inputs, `text` and `delimiter`, accept literal Text or
  Text workflow inputs. Output `parts` targets a writable local or output
  of the existing wire type `List`. Only this producer is admitted; its
  elements are always Text. No list inputs or implicit conversions.
- Split literally left to right, case-sensitive, without overlapping,
  normalization, trimming, interpolation or regex. A space is a valid
  delimiter; an empty delimiter is not. New edits reject it, but a
  structurally valid saved draft with that error remains repairable.
  Empty fields count, including those at both ends. Empty source yields
  one empty string.
- This portable host policy caps each input at 8,192 UTF-8 bytes and
  the complete result at 256 parts. Part bytes together cannot exceed
  source bytes. The preflight walks borrowed parts without building an
  output list. Both calls refuse empty delimiters and excess parts without
  exposing data or truncating. Each part and the final publication check Stop,
  cancellation and the original deadline. Searches are not preemptive.
- An empty, exclusively borrowed slot is required. The other Text/JSON
  adapters, Text CLI and F5 do not dispatch this operation. The List label
  is not a Studio creation control or a native execution claim.

```sh
cargo test --locked --offline -p lensweft-runtime --test portable_split
```
