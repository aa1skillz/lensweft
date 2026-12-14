# HR preflight (supplemental B01)

Use `lensweft_reconciliation::payroll::preflight(&table)` **before filtering**
a complete, already authorized CSV snapshot. It groups the accepted amounts
by department and keeps exact input text for later mapping. It neither
acquires files nor authorizes display, export, workflow dispatch or Office.
Treat the report as sensitive data. Spreadsheet-looking strings remain
literal Text, not safe-to-export formulas.

The five unique headers can occur in any order:

- `employee_id`: six ASCII digits. Reject **every** member of a duplicate
  group, including a row whose counterpart fails a later validation rule.
  This is the [supplemental policy](../../../../qa/steward/BUSINESS.md),
  not a change to the original R3 first-wins fixture.
- `name` and `department`: nonblank Text. Group by exact department spelling.
- `start_month`: two-digit month, slash and four-digit year (0001–9999).
- `amount`: the [same strict signed, scale-2 Decimal](../../README.md)
  as B02. Do not round. Invalid rows contribute to neither subtotal nor
  grand total. An invalid schema or overflow rejects the entire report.

The accepted rows and exceptions retain zero-based source positions and
order. Each exception exposes a position and first reason only. The example
uses one-based data rows and projects *expected names*, not PDF receipts.

## Reproduce

From the workspace root on Linux with locked dependencies cached, use a
temporary directory accepted by [the existing read host](../../../lensweft-runtime/README.md).
The example uses the same pinned, one-grant fixture helper as B02. It only
accepts an embedded synthetic input; no user paths, stdin or workbook.

```sh
set -euC
out=$(mktemp -d)
python3 -B qa/steward/fixtures.py generate "$out/oracle"
cmp "$out/oracle/hr-edge.csv" crates/lensweft-reconciliation/examples/b01/hr-edge.csv
cargo run --locked --offline -p lensweft-reconciliation --example b01 > "$out/actual.json"
python3 -B qa/steward/fixtures.py check "$out/oracle/hr-edge.expected.json" "$out/actual.json"
cargo run --locked --offline -p lensweft-reconciliation --example b01 -- --summary
cargo test --locked --offline -p lensweft-reconciliation
```

Expect one accepted HR row totaling `1250000.50` and five exceptions. The
additional compact 100-row roster in the tests totals `5051.00`. The
Steward `hr-100.csv` itself is 4684 bytes: above the unchanged 4096-byte
acquisition cap. The compact input is a different synthetic case, not
evidence for the larger source, native workbook/PDF behavior or acceptance.
