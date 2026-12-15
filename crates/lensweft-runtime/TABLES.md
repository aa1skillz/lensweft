# Project a Text table without changing its source

Use `csv::transform::select` on an immutable, already admitted `csv::DataTable`.
Give it ordered `Mapping { source, target }` pairs, optional `Filter { source, test }`
predicates and a cooperative host check. It returns a borrowed `Selection`,
**not** another complete snapshot. In particular, do not run duplicate checks
or reconciliation on a selection that can omit source records.

## Check a plan without scanning rows

Use `csv::transform::validate_plan` to check the mapping and filter descriptions
against an already admitted snapshot's schema. It resolves exactly the same
source names, aliases, literal predicates and UTF-8 budgets as `select`, without
evaluating filter values, reading rows, or returning data. Structural failures
stay non-disclosing: diagnostics contain only reasons and positions.

Use the host's current authority and original deadline/Stop/revocation check.
The final check can withhold even a pending validation diagnostic. A successful
validation is not a cached approval or evidence that any row will match; call
`select` separately with a live guard to obtain a transient selection.

## Try the embedded samples

From the workspace root:

```sh
cargo run --locked --offline -p lensweft-runtime --example table_view -- invoices --map amount value --map invoice_id id --eq invoice_id I04
cargo run --locked --offline -p lensweft-runtime --example table_view -- payments --map amount "Số tiền" --prefix invoice_id I0 --ne amount 50.00
cargo test --locked --offline -p lensweft-runtime --lib csv::transform
cargo test --locked --offline -p lensweft-runtime --example table_view
```

The first command projects source columns 1 and 0, in that order. Expect
`["40.00","I04"]` and `["41.00","I04"]` at source positions 3 and 4,
physical lines 5 and 6. The second drops both payments of 50.00, leaving six
rows with one renamed column. Invalid requests return a nonzero exit status
without printing partial rows. The example accepts no file or workbook paths.

- Supply at least one mapping. Source and target names must each be unique
  within their respective lists. Blank targets, ambiguous source schemas
  and unknown fields fail even on empty tables.
- Filters are ANDed against source names, independent of aliases. Equal,
  not equal and prefix use literal case-sensitive Text. No trimming, Unicode
  normalization, number conversion or evaluation. An empty prefix matches
  every value. All descriptor strings combined are limited to 4096 UTF-8
  bytes and at most 32 predicates.
- Output keeps non-null Text metadata, duplicate records, input order,
  zero-based row and column provenance, and one-based physical end lines.
  A selection with no matches retains its schema.
- Keep the original deadline, Stop and revocation checks in the caller.
  The callback runs before each source row and again before each additional
  batch of 64 mapped cells in a matching row. An interruption discards the
  entire selection. The final check can veto even a completed scan with no
  matches. This bounds gathered cells, not elapsed time. The synthetic CLI has no
  external input and no live grant. Selection grants **no** display, copy or
  publication rights. Never reinterpret a source mask in output order.
  No catalog dispatch, Excel acquisition, Office automation or new parser.

These tests reuse the [Ledger proof](../../qa/xlsx-proof/README.md) concerns:
ordered mappings, preserved Text identity and no implicit numeric conversion.
They do not run its private workbook suite or authorize XLSX access.
