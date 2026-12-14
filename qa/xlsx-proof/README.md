# O1 · read-only Ledger acquisition in a synthetic harness

See the [E02 capability matrix](O1_MATRIX.md) for the selection proof on
main `5504385`. O1 originally built on B02 at `523b8c0`. No production crate,
catalog action, dependency, grant, CSV ceiling, or Office behavior changes.

- `snapshot.rs` checks the member and its SHA-256 against an independent
  fixture binding. Only the entire visible Ledger sheet is eligible, either
  implicitly or with its separately bound exact A1 rectangle. No formula,
  numeric coercion, typed date conversion, or partial result.
  Whole-archive authentication remains mandatory. Ten named parts are
  bounded by both declared and actual expansion, in 1 KiB read chunks.
- The private staging buffer keeps pairs of non-null Text cells. Data
  ordinals resolve to the exact member, digest, sheet and one-based source
  coordinates, including reversed payment columns. The test-only adapter
  in `proof.rs` still uses the I0 synthetic CSV host below to exercise the
  real DataTable and Decimal reconciler. It is not a production adapter.
- One original absolute deadline, Stop, cancellation and revision-current
  callback follow acquisition through both parser passes and the final
  consumer. Tests withdraw at each observed checkpoint of one complete
  acquisition and discard late output. The callback models an authoritative,
  one-way withdrawal; it is not a production authorization implementation.
  Calls inside Calamine are not preemptible. The archive on stdin is
  test setup, not a user-selected workbook or authorized file handle.
- `oracle.py` independently checks all six successful synthetic workbooks
  with Python's ZIP and XML readers. `oracle.tsv` pins the workbook digest
  and a second digest over every physical cell, including headers (one byte
  each for row and column, four-byte big-endian UTF-8 byte length, then text).
  No archive, workbook or raw contents are committed.

## Dedicated synthetic read permission and direct typed handoff

The private `handoff.rs` path tests the existing `excel.read_file@1`
descriptor, not a new action or capability. A separate host decision must
bind read purpose, publication and snapshot consent, profile, revision,
node, writable DataTable output, whole sheet, pack, member and content.
The profile is a subset of `file.read`. Neither a CSV decision nor a raw
content digest suffices. Revision and revocation are synthetic host facts,
not conclusions inferred from a workflow or an OS picker.

The result goes once into an exclusively borrowed `Bound` slot. A guarded
consumer borrows actual `csv::Column` descriptors and complete Text rows
from the original Snapshot, in worksheet order. No CSV encoding, temporary
file or invented line number. This is a DataTable-compatible **view**, not
a newly constructed runtime `csv::DataTable`. Its constructor stays closed.
The original B02 compatibility test still uses the historical bridge.
The proof references the already locked catalog and editor crates directly
as test dependencies; the production dependency graph is untouched.

Run the handoff checks (including Linux worker tests) without the B02 CSV host:

```sh
cargo test --locked --offline -- handoff:: --include-ignored --nocapture < "$DOT4"
```

## Linux QA: separate decoder lifetime

The worker path keeps archive verification, synthetic authority and final
assignment in the parent. It re-executes the current test image for one
Ledger on a private socket. The child receives at most 5,500 workbook bytes,
an opaque member, optional complete span and local sequence. It verifies the
manifest digest *before* opening that workbook as ZIP. No second deadline,
CSV bridge, temporary file, user path or host permission enters the child.

The parent polls nonblocking I/O and the original deadline, Stop, cancellation
and revocation. Only a successful exit with an actual reap, matching job and
resource, canonical response and independently pinned full cell digest can
reach the original final slot check. The response budget is 4,096 payload
bytes plus a 44-byte header and at most 128 progress bytes. One worker is
allowed per test process, with no queue. Unconfirmed cleanup after a separate
one-second drain budget permanently quarantines the slot and keeps the
original child handle. A subsequent reservation attempt polls the retained
child once without waiting and records any late exit, but even a clean
exit cannot restore admission or authorize output. There is no background
reaper: without another observation, cleanup can remain pending until host
exit. Cleanup never extends authority.

The independent cleanup tests need no private pack. They use a zero
post-kill observation budget with a real child to force the timeout branch,
not an OS-level failure to terminate. They also seed quarantine with a
successful late exit, and verify ordinary cleanup and the Drop fallback.

```sh
cargo test --locked --offline -- cleanup_tests
```

Replay the worker suite including the private synthetic pack:

```sh
timeout 30 cargo test --locked --offline -- worker --include-ignored --nocapture < "$DOT4"
```

The fault tests inject a three-second non-cooperative pause after a real
progress signal. This exercises process termination, not the ability to
preempt Calamine on a thread. Timing is observational. Neither process
creation nor OS scheduling has a hard real-time bound. This test is **not**
a privilege sandbox or a production parser: the child runs as the same user,
with no OS memory quota or parent-death containment proof. The parent still
performs the bounded outer-pack read. No general file identity, untrusted
workbook input, runtime activation or native Office behavior is established.

## Handle-bound read: Linux x86_64 QA only

The synthetic test host stages just the digest-pinned normal invoice Ledger
in a fresh private directory. Setup reads the authenticated test pack and
closes the fixture writer. Selection retains only a metadata handle
(`O_PATH | O_NOFOLLOW`). The action cannot supply a path. An independent
synthetic host decision must cover the existing action scope **and** this
specific live selection; an identical second file is insufficient.

The operator opens only the retained descriptor via `/proc/self/fd`, read-only
and nonblocking, after admission. It never reopens the picker name for data.
Regular-file type, one link, device/inode, bounded length, mtime and ctime are
compared with both the held file and the private name; observed loss sticks.
The original control, authority and deadline cover each positioned read (at
most 1 KiB), worker lifetime, final assignment and typed inspection. Only a
complete matching digest can reach the existing decoder. No new public grant,
CSV size allowance, free-form input, workbook output or Office session.

From this directory with the original private pack in `DOT4`:

```sh
cargo test --locked --offline --no-run
timeout 30 cargo test --locked --offline -- '::handle::' --include-ignored --nocapture < "$DOT4"
```

This adapter uses the Linux x86_64 fcntl ABI, procfs and a trusted test
directory. It is **not** the runtime's general path validator. It does not
establish safe traversal of user paths or mounts, a lock against concurrent
writers, continuous detection between samples, or hard bounds on filesystem
calls. The returned data must match the pre-existing synthetic oracle.
Neither other Linux architectures nor Windows or Office are qualified here.

## Reproduce O1

Start in this directory with the locked dependencies cached and `DOT4` set
to the private synthetic ZIP. On Linux the CSV read fixture requires a
private temporary directory on the same supported local mount as `/`.
Do not disable NO_XDEV when `/tmp` is a separate mount.

```sh
set -eu
python3 oracle.py < "$DOT4" | cmp - oracle.tsv
cargo test --locked --offline --no-run
timeout 30 cargo test --locked --offline -- --include-ignored --nocapture < "$DOT4"
cargo clippy --locked --offline --all-targets -- -D warnings
cargo fmt --check
```

Without the private pack only the non-ignored unit tests run. BLOCKED for user files:
the proposed XLSX-specific resource policy, production sandbox, general OOXML
validation, production DataTable integration, and native acceptance remain separate.

## Historical I0 evidence

Test-only workspace on base `5f49d927e3d6d440676ba0b44d546741bb57eb55`.
The private Dot 4 Office acceptance sheet supplies the expectations and ten
synthetic workbooks. Original R3 supplies the action contract and canonical
CSV pair (byte-identical to the B02 example). Its Office fidelity and form
workbooks are outside this ledger profile. No private archive is distributed.

The pack passed all 46 internal SHA-256 checks. The separately supplied
action map matched the embedded CSV byte for byte (SHA-256
`720d333fb39938a4b0192261c38352d669d011962d1be820f90c4fc8c3484e80`).
All 40 rows matched the original R3 catalog for ID, version, ordered fields,
types, required flags, effect, capabilities, retry, timeout, cancellation
and verification. The 6128 and 6136 byte R3 date-system fixtures contain
an Employees sheet. The three reconciliation pairs below use Dot's Ledger
fixtures. Neither set fits the current 4096-byte acquisition limit.

From this directory on Linux with the locked dependencies cached, set
`DOT4` to the verified private ZIP and run

```sh
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
cargo test --locked --offline --no-run
timeout 30 cargo test --locked --offline -- --include-ignored < "$DOT4"
cargo clippy --locked --offline --all-targets -- -D warnings
cargo fmt --check
cargo audit
```

At the historical I0 revision the private test was ignored by default.
Ubuntu 24.04.5 aarch64, Rust 1.99.1, both tests PASS including
the private test. Expected and observed with inclusive Decimal tolerance 0.01

| Pair | Matched | Exceptions | Invoices | Payments | Signed net |
| --- | ---: | ---: | ---: | ---: | ---: |
| Normal | 2 | 1 | 4500000.00 | 4400000.00 | +100000.00 |
| Edge | 3 | 5 | 321.00 | 349.97 | −28.97 |
| Identity | 4 | 0 | 10000000000000001.09 | 10000000000000001.08 | +0.01 |

Normal and edge equal the complete CSV reports including source positions
despite reversed payment columns. Identity keeps leading zeros and distinct
Unicode sequences. Formula with cache, late blank, missing cell and numeric
amount rejected before table creation. Wrong header order and wrong row
count also rejected. Root regression command
`cargo test --locked --offline -p lensweft-reconciliation -p lensweft-runtime --tests`
passed 37 tests. Clippy, formatting and audit passed (RustSec 9af89d8dc,
88 locked packages scanned).

## Trust boundary

The harness consumes stdin once with a one-byte overflow probe and requires
the exact 194813-byte SHA-256 pinned pack before parsing. Only named fixtures
are decompressed in memory. Per workbook the lab allows 5500 bytes, ten
parts, 8192 bytes per part and 16384 total expanded bytes, checked by reading
each stream. Calamine then reads the same immutable bytes. The digest fixes
all ZIP metadata, relationships and repeated decompressions. Removing that
check would invalidate the bounds. No generic adversarial ZIP claim.

One visible Ledger worksheet, header plus at most eight rows, exactly two
ordered shared-string cells per row, default style ID 0 only. Two streaming
passes check formula metadata and style against contiguous coordinates.
The source is identified by pack digest, member and sheet. B02 row index
plus two gives the worksheet row, with original column order retained.
Only complete single-line literals requiring no CSV escaping pass to the
existing temporary synthetic CSV host and its pinned handle, grant and
4096-byte bound. The host constructs the typed table. The B02 reconciler
validates money and computes the report. No workbook path or report output.

## Dependency and integration limits

Calamine 0.40.0 MIT, defaults off, 222337-byte registry archive. ZIP 9.9.0
MIT is shared with Calamine. Comparing registry name/version pairs against
the base root lock adds 37 archives totaling 3376894 bytes across targets.
Manifest license review found MIT or Apache-2.0 options except zlib-rs
(Zlib), with additional BSD-3-Clause terms for encoding_rs. License clearance
remains with the owner. The Linux unoptimized test executable with debug
info disabled was 6129760 bytes, including the test harness and B02.

BLOCKED for production. The six inputs are 5353–5431 bytes, all above the
runtime cap. The CSV grant confers no XLSX authority. An owner-approved
resource ceiling and verified snapshot acquisition, revocation, deadline
and cancellation checks are still required for `excel.read_file@1`.
No arbitrary range, general format preservation, display, copy, publication,
write, COM or action activation. Windows 11 and Office NOT TESTED.
