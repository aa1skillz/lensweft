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
are exported. The two wait condition fields retain their existing enumerated
validation. The owner-approved CVI-DATE-BOUNDARY-WIRE-PROPOSAL adds only
`date.boundary@1.which` choices to the generated snapshot. The original
reference archive and schema are unchanged. The two case-sensitive Text
values are `start_of_month` and `end_of_month`, with no default or
migration. Collision, paper, method and button choices remain unconfirmed.

For form presentation, use `form_input_choices(id, version, key)`. It also
knows the literal sets admitted by narrower runtime and editor profiles.
In particular, a fixed collision policy in an inert editor profile says
nothing about the adapter. Existing validators still see the original
`Field.choices`. Check the additional generated table without the archive
with `python3 -B generate.py --forms-only --check`. The archive command
regenerates both files and accepts `--check` for a byte comparison.
