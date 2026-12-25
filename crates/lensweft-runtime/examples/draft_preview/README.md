# Why was this step skipped?

Feed one saved draft to the portable simulator. It uses the same literal If / Log
preflight as the review of a draft in Studio. This is a **simulation**, not an execution grant, a
native run or a way to log, read a resource or save the draft. Example from
the repository root in a shell that supports byte-preserving redirection:

```sh
cargo run --locked --offline -q -p lensweft-runtime --example draft_preview < crates/lensweft-editor/tests/fixtures/studio-v1.lwflow
cargo run --locked --offline -q -p lensweft-runtime --example draft_preview -- --reach 2 < crates/lensweft-editor/tests/fixtures/studio-v1.lwflow
```

- Count nodes from 1 in document order: each If itself, its **then** subtree,
  its **else** subtree, then its next sibling. Numbers apply only to this input.
  `trace` pairs each visited node with `then`, `else` or `masked-log`.
  `inactive` lists unvisited nodes. The revision is a decimal string.
- Here node 1 chose **else**, leaving node 2 inactive. `--reach 2` asks what
  would change if the workflow reached node 2. In `what_if`, `set` is
  `[[1,"then"]]`, `trace` becomes `[[1,"then"],[2,"masked-log"]]`,
  `added` is `[2]` and `removed` is empty. Only mismatched ancestor conditions
  change, on a disposable editor using stable IDs and revision-checked commands.
  An already visited target requires no edits.
- No labels, IDs or log text are returned. The report still reveals workflow
  structure, revision and branch decisions. Treat it as private. The caller
  supplies up to 2 MiB via stdin and must close the stream. After input, both
  simulations share a 30-second cooperative budget. The limits of the simulator apply to the
  **whole draft** (64 nodes and 8,192 UTF-8 bytes of Log text). Unsupported
  actions even in inactive branches, read-only drafts, invalid targets and
  refused edits fail without a report. No filename arguments are accepted.

## Repair a refused Text draft

Try the saved Studio sample from the repository root:

```sh
cargo run --locked --offline -q -p lensweft-runtime --example draft_preview < studio/samples/repair-text.lwflow
```

Expect a nonzero exit, no report on stdout and one message on stderr. The
first blocked step needs both **Source text** and **Find**, even though it
is in an inactive branch. Supply non-whitespace source text and at least
one character in Find (a space counts). **Replace with** may stay empty.
Only missing inputs from the same step are grouped. Repairing the step
does not enable Text actions in the simulator. The same refusal applies
with `--reach 2`. No draft labels, IDs or field values are printed.

Tests: `cargo test --locked --offline -p lensweft-runtime --test draft_preview`.
For an independent check after the example build, run
`python3 -B crates/lensweft-runtime/examples/draft_preview/verify.py target/debug/examples/draft_preview`
(adjust the binary path for a custom target directory or Windows). The oracle
enumerates possible branch assignments instead of deriving a path from parents.
