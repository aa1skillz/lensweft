# Lensweft durable recovery spike

This CLI runs one fixed synthetic operation in an existing, dedicated local directory. It commits intent to `journal.sqlite3` before saving to `target.sqlite3`. The target accepts duplicate saves, so the record count exposes any replay. Recovery reads the target by business key and requires exactly one row with the expected payload. It records the verified state and target record ID in one journal write. Missing or conflicting evidence leaves the intent pending and returns `needs_reconciliation` with exit code 2.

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

Both database writers use WAL and `synchronous=FULL`. The lockfile resolves `rusqlite 0.39.0` and `libsqlite3-sys 0.37.0` (MIT), with bundled SQLite 3.51.3 (public domain). The test checks the linked version and official source ID for the WAL-reset fix. [Rusqlite dependency and license notes](https://docs.rs/crate/rusqlite/0.39.0) · [SQLite 3.51.3 release notes](https://sqlite.org/releaselog/3_51_3.html)

Evidence covers local process exit for a single synthetic effect. Windows native automation, worker fencing and stop, restore quarantine, multi-step checkpoints, and durability under power loss remain unverified.
