# E02 · O1 capability matrix

Baseline: main `5504385` with the reviewed `b2e70af` private proof replayed.
Scope: `excel.read_file@1`, not an Office session. The test in
`handoff_tests.rs::o1_capability_matrix` checks all 19 Excel and 5 Word
descriptors and admits only this one to the synthetic read profile.

| Capability | Verdict | Evidence / remaining boundary |
|---|---|---|
| Defined & discoverable | PASS | Exact R3 version, file.read, field order/types, required flags and choices. EN and VI catalog title searches. |
| Authorable/configurable | BLOCKED | Both literal authoring attempts, with or without range, return InvalidBinding. Catalog availability is Unsupported. No Studio wiring. |
| Binding validation | PASS, private | W61 Variable::validate_reference against the catalog output; stable typed destination; deny input-only, occupied and wrong type slots. |
| Workbook selection | PASS, private | Six exact manifest members, never a filesystem path, display name, prefix or active workbook. Digest and physical shape checked again. |
| Sheet & range | PASS, private | Exactly visible Ledger. Omitted range means whole sheet. Explicit range must equal the complete canonical A1 rectangle in the manifest, header included. No subsetting or implicit fallback. |
| Authority | PASS, model only | The host must bind the exact span into the resource digest separately from the no-range profile. Even an attempted matching grant for partial data fails. No real grant is issued. |
| Portable data | PASS, private | Six direct handoffs, 72 physical cells incl. headers. Non-null Text in physical column order, original values, source, sheet and explicit span retained. No CSV encoding or host needed. |
| Unsupported inputs | PASS, refusal | Unknown member, wrong worksheet, malformed, partial and out-of-range requests have distinct errors. Numbers, dates, durations, cell errors and formulas are not converted to Text. |
| Isolated parser lifetime | PASS, Linux QA | One child, no queue. Rechecked the six member identities and 72 cells. Uncooperative worker termination and actual exit status verified on cancellation, Stop, revocation and deadline. |
| Handle-bound read | PASS, Linux x86_64 QA | One synthetic member, metadata-only selection plus host decision for the same handle. Denies substitution, stale grants, changes and partial reads. No caller-supplied path. |
| Production executable | BLOCKED | No grant ceiling change, general OOXML validation, privilege sandbox, editor activation or production DataTable adapter. |
| Native & production acceptance | NOT TESTED | Windows 11, Office, COM, user files, refresh, write, display and publication are out of scope. |

## Corpus and replay

The pinned pair of normal ledgers covers `A1:B4`, identity covers
`A1:B5`, edge covers `A1:B9`. These are narrow test fixtures, not a
general A1 parser. `oracle.py` verifies the original synthetic archive
before XML parsing. Each `oracle.tsv` row now ends with the measured
visible sheet, full rectangle and key column. The original member and
physical-cell digests are unchanged. The reader still checks every actual
coordinate and header in both normal and reversed column orders; a
manifest, worksheet dimension or string suffix alone is insufficient.

From this directory with the original pinned synthetic pack in `DOT4`:

```sh
python3 oracle.py < "$DOT4" | cmp - oracle.tsv
cargo test --locked --offline -- handoff:: --include-ignored --nocapture < "$DOT4"
cargo test --locked --offline -- selection::
```

See [the original proof](README.md#reproduce-o1) for the full regression
including the separate historical B02 test. This increment does not
adopt any additional dependency or touch the production capability map.
