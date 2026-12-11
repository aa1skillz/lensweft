# Lensweft durable recovery spike

This CLI runs one fixed synthetic operation in an existing, dedicated local directory. It commits intent to `journal.sqlite3` before saving to `target.sqlite3`. The target accepts duplicate saves, so the record count exposes any replay. Recovery reads the target by business key and requires exactly one row with the expected payload and the random receipt generated when this intent was committed. The SQLite target cooperates by storing that receipt. Native adapters need their own authoritative verification contract. It records the verified state and target record ID in one journal write. Missing or conflicting evidence leaves the intent pending and returns `needs_reconciliation` with exit code 2.

Run these commands from the crate directory.

```sh
cargo test --locked
cargo run --locked -- --help
cargo run --locked -- sqlite-info
fixture_dir=$(mktemp -d)
cargo run --locked -- run "$fixture_dir" --crash-after-target-commit
cargo run --locked -- recover "$fixture_dir"
```

The injected exit returns code 57 after the target commit, before acknowledgement or connection cleanup. The integration test checks both databases at that boundary, then starts fresh processes to recover twice and checks that the target still holds one record.

Both database writers use WAL and `synchronous=FULL`. The lockfile resolves `rusqlite 0.41.1` and `libsqlite3-sys 0.39.1` (MIT), with bundled SQLite 3.54.1 (public domain), which includes the WAL-reset fix and the fix for RUSTSEC-2026-0459. The test checks the linked version and official source ID. [Rusqlite dependency and license notes](https://docs.rs/crate/rusqlite/0.41.1) · [SQLite 3.54.1 release notes](https://sqlite.org/releaselog/3_54_1.html) · [RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0459.html)

Evidence covers local process exit for a single synthetic effect. Windows native automation, worker fencing and stop, restore quarantine, multi-step checkpoints, and durability under power loss remain unverified.

## Windows development artifact

Download `lensweft-journal-dev-windows-x64` from the Windows development build and extract it. In PowerShell, compare `(Get-FileHash .\lensweft-journal.exe -Algorithm SHA256).Hash` with `SHA256SUMS`. The checked-out revision is in `BUILD_COMMIT`. Run `.\lensweft-journal.exe sqlite-info` to inspect the bundled engine. To try recovery, create an empty test directory, run `.\lensweft-journal.exe run <directory> --crash-after-target-commit`, then `.\lensweft-journal.exe recover <directory>`. The expected exit codes are 57 and 0. This unsigned diagnostic operates on synthetic data.

Before dispatch the synthetic journal binds the operation to the target database's OS file identity. Recovery of an outstanding intent requires that identity and the matching receipt. A replacement file at the same path, including a snapshot containing the same receipt, leaves the intent unresolved. Older outstanding intents without a binding also remain unresolved. This fixture assumes exclusive control of its directory during each command. Restoring bytes into the same file, rolling back the entire volume, or swapping paths concurrently requires a separate restore/quarantine protocol before production use.

### Partial native fixture records

Recovery holds the ownership lock and reads newline-terminated JSONL records
in file order. On the first damaged row, the total row count is unknown.
The report includes the number of readable prefix rows, the zero-based byte
offset of the damaged row and a reason. Duplicate and unexpected counts then
describe only the readable prefix. The target bytes stay intact. A known
duplicate remains sticky even when found in a partial observation.

Durable recovery records the length and SHA-256 of the partial file under the
bound store identity. A later full observation may verify a completed append
only when that byte prefix still matches. Loss or replacement of those bytes
requires independent reconciliation. The read-only evidence command reports
the observation without changing the ledger. A read error that prevents
fingerprinting the file keeps the store uncertain.
