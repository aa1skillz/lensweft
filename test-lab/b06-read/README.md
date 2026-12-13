# B06 read-only snapshot proof

Run from the committed candidate root with Python 3.12+ and cached crates.

```sh
cargo test --locked --offline -p lensweft-editor --test file_reads
python3 -B test-lab/b06-read/verify.py
python3 -B test-lab/csv-read/verify.py
rustfmt --edition 2021 --check test-lab/b06-read/mod.rs
cargo fmt --all -- --check
cargo test --workspace --locked --offline
cargo clippy --workspace --locked --offline --all-targets -- -D warnings
```

The script adds a test module to the existing log-trace host in a scratch
archive of HEAD. Only the scratch host manifest and lock entry gain a direct
edge to the workspace's locked sha2. It runs host tests and Clippy offline.
Python independently computes SHA-256 and strict UTF-8 results for seven
byte vectors, including empty, BOM/Unicode, invalid and 4096-byte inputs.
The editor tests alone save and reopen temporary v1 workflows.

Like CSV admission, this fixture decodes one editable root action and accepts
only the exact synthetic path, literal or typed input. It compares a supplied
grant with the wire SHA-256, profile, file.read capability, exact path scope
and a digest of synthetic identity plus pinned bytes. These are lab keys.
The caller supplies locality, identity and an immutable snapshot. Short,
extra, changed, replaced and over-limit snapshots fail before assignment.

- file.checksum@1 streams chunks into SHA-256 and binds lowercase hex Text.
- file.read_text@1 requires the explicit literal `utf-8` here. The descriptor
  permits optional Text without specifying a default. No inference, lossy
  conversion, BOM removal or newline normalization occurs.
- A single 30 s deadline and Stop latch cover admission, processing and
  final assignment. Polling is cooperative. No partial output or overwrite
  is allowed. Only the run-local Text slot changes.

Neither action opens a path. Both remain Unsupported in the product.
A trusted broker, grant issuance/revocation, Windows handle identity, NTFS,
reparse and concurrent writer behavior are untested. This does not cover
B06 enumeration, collision handling, preview, copy or move.
