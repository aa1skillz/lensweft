# CSV read and binding proof

The product action remains Unsupported. The lab uses the editor's v1 decoder
and the original B03 parser, table and independent Python oracle. No workflow
path is opened. Only the test harness runs this code.

## Reproduce

From the committed candidate root with Python 3.12+ and cached dependencies, run

```sh
python3 -B test-lab/csv-read/verify.py
rustfmt --edition 2021 --check test-lab/csv-read/admission.rs test-lab/b03-csv/src/main.rs
cargo fmt -p lensweft-editor -p lensweft-log-trace -- --check
cargo clippy --locked --offline -p lensweft-editor -p lensweft-log-trace --all-targets -- -D warnings
cargo test --locked --offline -p lensweft-editor -p lensweft-log-trace
```

The runner extracts the manifests, crates and log-trace test host from HEAD
into scratch space. It overlays the pinned B03 sources, the lab module and
tests, then runs offline Cargo tests and Clippy. No root registration changes
are required. The CLI never runs. Three in-memory oracle cases compare exact
grouping, conflicting invoices and invalid amounts after typed dispatch.

## Inspection boundary

The literal round trip borrows the already-bound B03 table. It filters only
the caller's source window, selects by original snapshot position and checks
the same rows afterward. A position is meaningful only within that snapshot.
The source is synthetic non-null Text. No clipboard, GUI or retained production
data is involved. A future Data Lens caller must establish provenance and
visibility before exposing a page.

## What the tests establish

- The caller pins the serialized workflow and supplies a typed input snapshot.
  A different revision or changed destination under the same revision fails
  byte comparison. The editor validates one root action, input visibility,
  output scope and types. Only `csv.read` v1, explicit literal `utf-8` and
  comma, and a FilePath literal or matching FilePath input ID are accepted.
  Supplied schemas and implicit conversions are unsupported.
- The existing synthetic grant key compares revision hash, profile,
  capability, scope and resource digest. The only accepted path is the
  fixture's exact allowlisted name. The caller supplies verified locality
  and pinned bytes. The fixture limit is 4096 bytes. Short, extra or changed
  snapshots fail closed. There is no retry.
- The Linux-only check uses two existing byte-identical single-line files in
  the scratch checkout as header-only input. It compares the held descriptor
  with a non-following leaf lookup in a stable parent before and after the
  bounded read and before binding. A different inode, a symlink via procfs,
  and byte or length mismatch are refused. This simulates a replaced leaf
  without renaming a file. It cannot prove race freedom or authorship.
- One caller deadline (30 s seed) and Stop control cover validation, admission,
  parser checkpoints and final assignment. A blocking call or one record
  cannot be interrupted mid-operation. Only a complete validated B03 table
  is assigned to the single run slot with node and output IDs. An occupied
  slot cannot be rebound. Ordered cells are literal Text, including empty
  strings. No durable state or recovery decision is produced.

## Integration decisions still required

1. Under R2 `contracts/permissions.json` and `operations/SECURITY.md`, which
   trusted broker binds the published revision, profile, scoped resource
   digest and verified local handle, including revocation at admission?
   The synthetic keys are supplied, never computed or issued here. Parent
   traversal, remote mounts, Windows reparse points and concurrent writers
   require platform-specific verification.
2. Under `architecture/VARIABLES.md` and `contracts/workflow.schema.json`,
   where will stable column and row identity live alongside the closed typed
   DataTable wire format? This proof binds the B03 in-memory table only.
   `contracts/action-catalog.json` and `action-definitions/definitions.json`
   specify optional JSON schema without its inner shape. Specify that shape
   and conversion policy before supporting supplied schemas.
