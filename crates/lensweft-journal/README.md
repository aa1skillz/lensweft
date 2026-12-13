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

The first durable partial observation protects only the matching store binding
in the journal. The older verifier still opens the database and reads its
report. For a protected store it reports `wrong_store` with zero verified
effects, and its recovery exits 2. An older writer cannot grant a new intent
for that store. Current recovery can verify a byte-preserving completion and
retains the protected binding while the history exists. A fingerprint I/O
failure during writable reconciliation commits the discontinuity and uncertain
intent state together.

For journals that already contain partial history from PR #70's initial head
(`efae4ed`), run the updated `uia-recover` before rolling back the binary.
That write transaction migrates the bindings and preserves the receipt, original
verification row, duplicate history and JSONL bytes. Read-only inspection
leaves the migration pending.

To run the cross-version regression from the repository root, build the
baseline binary from its pinned source and pass its absolute path to the test.

```sh
baseline_dir=$(mktemp -d)
git archive fa71d331ae0953e5fc0361c95ca123aa9b1aa8d2 | tar -x -C "$baseline_dir"
cargo build --locked -p lensweft-journal --manifest-path "$baseline_dir/Cargo.toml"
LENSWEFT_BASELINE_UIA_BIN="$baseline_dir/target/debug/lensweft-journal" \
  cargo test --locked -p lensweft-journal --test recovery \
  baseline_binary_cannot_verify_truncated_partial_history -- --ignored
```

### Durable native grants

`uia-intent <journal> <store> <employee> <amount> --durable-grant` commits a
one-use grant together with the intent. Without the flag the intent is legacy:
it has no grant and can never be retried. Older binaries reject the flag.

`uia-redeem <journal> <receipt> <employee> <amount>` spends the grant
immediately before the first target mutation. It succeeds once, only for the
matching request and only while the intent is still outstanding; otherwise it
exits 3 and nothing changes.

`uia-retry <journal> <store> <employee> <actor> <reason>` authorizes at most one
successor. It needs a never-redeemed first grant, an `absent` recovery
classification and a fresh, complete read of the bound store with no row for the
employee. It fences the old grant, rebinds the intent to a new receipt, issues
the generation-2 grant and writes an immutable resolution row in one
transaction, then prints the new receipt. Any other state exits 3 with a reason
on stderr. Grant transitions are one-way and grant and resolution rows cannot be
deleted. Older binaries keep reading and recovering these journals.

Grant authority lives in the journal file, so a copy or a restored backup would
otherwise carry an unspent grant: both files could redeem it, and a restore that
lost the redemption would let `uia-retry` authorize a successor for a grant that
was already spent. The first `--durable-grant` intent therefore binds the journal
to the identity of its own file (FILE_ID_INFO on Windows; device, inode and birth
time on Unix). `uia-redeem`, `uia-retry`, new grant intents and `uia-recover`
compare that binding with the file SQLite has open. On a mismatch they write a
permanent quarantine row; the first three then refuse (`uia-retry` reports
`journal_quarantined`) and recovery reports `"journal_quarantined": true`. A
journal with grants but no binding, written by an older build, is quarantined
the same way. Binding and quarantine rows cannot be changed or deleted. Recovery
still reads and classifies a quarantined journal.

The identity is read without a second descriptor on Unix: closing one would drop
SQLite's POSIX locks on the journal. A stat of the path is checked against the
open file with `SQLITE_FCNTL_HAS_MOVED`; a renamed or replaced path fails
closed. On Windows SQLite holds the journal without `FILE_SHARE_DELETE`, so the
path cannot change while it is open and a second read-only handle names the
same file.

Grant and audit writes fire triggers that need `lensweft_journal_verified()`, a
function a connection registers only after it matched the journal identity in
the same transaction. A build without the identity check, such as 27ea3e9 or
plain SQLite, cannot redeem, fence, mint or resolve in a journal this build has
touched: its statement fails to prepare. It can still run recovery and read
the audit.

These guards are installed in a transaction of their own, committed before an
operation's transaction begins, whenever a redeem, retry, intent or recovery
opens a journal that already has grants. A refused or failed operation that
rolls back therefore never rolls the guards back with it, and the migration
commits only schema, never part of an operation. With native dispatch
disabled, redeem and retry refuse without opening the journal, so recovery is
the access that installs the guards there; `uia-evidence` is read-only and
never does.

`LENSWEFT_DISABLE_NATIVE_DISPATCH=1` also applies to the journal: grant intents
fail, `uia-redeem` exits 3 and `uia-retry` reports `native_dispatch_disabled`.
Legacy intents and recovery are unaffected.

Not detected: older bytes written back into the same file, a whole-volume or VM
snapshot rollback, and a Unix filesystem without birth time that reuses an
inode. A journal created and used only by an older build has no binding or
guard; this build quarantines it on first contact.


### Private CSV read receipts

For one fresh, exclusively owned local receipt, keep the original file identity
(`file_identity` before dispatch), revision and approval commitments outside
the receipt. `ReadStep::finish` closes its writer and checks the committed
outcome through `read_step::recover` before returning success. Recovery opens
a separate read-only connection with zero busy timeout. It accepts only the
original two-page v1 schema and bounds each database and sidecar to 1 MiB.
SQLite can maintain WAL shared memory during a read.

Only `Ok(Outcome::Verified)` confirms a recorded successful read. An admission
alone or any verification error leaves completion unknown. Never replay from
a receipt. Recovery cannot reconstruct a preview, verify current CSV contents,
or detect rollback into the same file. Concurrent path swaps, imported stores,
power loss and stalled filesystem calls are outside this proof.

Run `cargo test --locked --offline -p lensweft-journal --lib read_step` for
child exits after admission and after terminal commit, before writer cleanup.
