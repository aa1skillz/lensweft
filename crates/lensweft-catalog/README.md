# lensweft-catalog

The workspace builds the checked-in static descriptors offline. Search builds
one in-memory index on first use. EN and VI both match, with display locale
used for sorting. Help text is excluded.

Use `lookup` for browsing and `resolve` for an exact ID/version pair. An
unknown version must remain read-only until migrated. Controls use `None`
and identify structural node kinds. Every known action reports
`Availability::Unsupported` in this foundation. Effects and capabilities
describe metadata only and cannot authorize execution.

The developer-only regeneration command is
`python3 generate.py "$R3_ZIP"` (Python 3.10+, original archive identified
in [the reference intake](../../docs/governance/R31_REFERENCE.md)).
Review the resulting diff and run `cargo test --locked -p lensweft-catalog`.
R3 taxonomy owns presentation. R2 catalog and definitions agree on field
keys, direction, type and required status. Picker modes are narrower than
the workflow binding grammar. No adapter defaults or proposed enum values
are exported. Only the two wait condition fields have enumerated validation
within the wait policy. Collision, paper, method and button choices remain
unconfirmed.
