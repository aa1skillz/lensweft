# Lensweft invoice reconciliation

Portable B02 covers the join and exact reconciliation in R3
`quality/acceptance.json`, `product/BUSINESS_FLOWS.md` and the
`invoice_reconciliation` setup. R3.1 routes this to business scenarios and
data mapping. The seed's proposed predicate alone would omit tolerance,
duplicate handling and unmatched groups. This crate implements those rules
on the two complete snapshots. Catalog execution status is unchanged.

## Run the synthetic demo

From the workspace root with the locked dependencies cached, run

```sh
cargo run --locked --offline -p lensweft-reconciliation --example b02 -- --edge
```

The example accepts no input or output path. **`--edge`** uses the same two
embedded synthetic tables as Studio via `csv::invoice_sample()`. It needs
no temporary files, including for `--matched` and `--exceptions`. This
exercises parsing and reconciliation, not external file acquisition.

For the default R3 case, omit `-- --edge`. It creates two temporary fixtures in succession,
pins each read-only handle against its exact bytes, uses a synthetic grant
for a single `csv.read@1`, then drops the temporary directory. The filesystem
must satisfy [the runtime checks](../lensweft-runtime/README.md). Each input
stays within 4096 bytes. The library borrows the resulting tables without I/O.

Canonical matches INV-1042 and INV-1044. INV-1043 differs by 100000.00.
Source totals are 4500000.00 and 4400000.00. The edge variant has three
matches, five exceptions and totals 321.00 and 349.97 (net -28.97).
To capture separate JSON reports in a **new synthetic scratch directory**
and check the normalized edge result against the [Steward oracle](../../qa/steward/BUSINESS.md),
run in Bash after the command above

```sh
set -euC
out=$(mktemp -d)
demo=target/debug/examples/b02
"$demo" --edge --matched > "$out/edge-matched.json"
"$demo" --edge --exceptions > "$out/edge-exceptions.json"
"$demo" --edge > "$out/actual.json"
python3 -B qa/steward/fixtures.py generate "$out/oracle"
python3 -B qa/steward/fixtures.py check "$out/oracle/reconciliation-edge.expected.json" "$out/actual.json"
echo "$out"
```

On a supported filesystem, use `"$demo" --matched` and `"$demo" --exceptions`
to inspect the canonical R3 reports instead.

## Contract

- `reconcile(&invoices, &payments, "0.01")` accepts exactly two named
  non-null Text columns in either order, `invoice_id` and `amount`. A header
  alone represents an empty table. Whitespace-only and empty keys reject
  the report. All other IDs retain exact case, spaces, Unicode and zeros.
- Each side projects its own signed amount. R2 Decimal syntax is narrowed
  here to an optional minus, canonical integral digits and an optional dot
  with one or two digits. No inferred locale, currency, rounding, floats,
  grouping or exponent notation. Inputs and reported totals must fit a
  scale-2 Decimal. Checked i128 sums of its signed mantissas permit cancellation
  before checking each result. A scale-reducing subtraction fails closed.
- A unique pair matches when the absolute signed invoice minus payment
  difference is at most the explicit nonnegative tolerance. The demo uses
  the Steward variant's inclusive 0.01. Each duplicate ID becomes one
  exception, with both sides identified if both repeat. Duplicate classification
  takes precedence over a missing counterpart. Empty side vectors distinguish
  absence from zero. No arbitrary pairing or cross product.
- A sorted map partitions IDs in Rust Text order. Rows within a group retain
  source order and zero-based positions in their respective immutable snapshots.
  Every row contributes once to its partition and source totals. Raw cells
  and physical end lines remain available on the original tables.
- On invalid tolerance, schema, key, amount or overflow the call returns
  a typed error without partial results. Row errors carry side and position,
  never cell contents. Treat successful reports as sensitive source data.

## Reuse and verification boundary

The root workspace had no arithmetic Decimal. R2 `architecture/VARIABLES.md`
calls for [rust_decimal](https://docs.rs/rust_decimal/1.43.0/rust_decimal/).
The exact MIT pin disables default features. Its locked graph adds arrayvec
0.7.9, num-traits 0.2.19 and build-only autocfg 1.5.1 (MIT or Apache-2.0).
The four registry archives total 276056 bytes. This measures download size.
Studio's formatting dependencies stay separate. The existing CSV parser
already validates quoting, encoding, header uniqueness and width while
polling the runtime. A second parser such as csv 1.4.0 would duplicate this
boundary. Standard iterators and BTreeMap suffice at this bound. There is
no measured need for Polars, database drivers, a query engine or a UI stack.

Run `cargo test --locked --offline -p lensweft-reconciliation` for canonical,
edge, identity and adversarial cases. The example projects JSON to stdout.
A production workflow still needs authorized input acquisition, output
publication and verification, with separate UI display and copy policy.
No material here authorizes dispatch, file replacement, Office or native QA.
