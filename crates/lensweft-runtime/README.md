# Scoped file reads

This library promotes the #87 one-node proof to a host-callable runtime.
It has no UI, untrusted IPC entry point, path picker or grant store. The
catalog's general execution status remains Unsupported. Only the host with
an approved resource can use these adapters.

## Host boundary

1. The trusted host independently supplies an already opened, synchronous
   read handle, its approved exact absolute UTF-8 scope and the expected
   bytes from its immutable snapshot. Use `PinnedFile::new(file, scope, bytes)`.
   Pinning checks metadata and copies at most 4096 bytes. It does not load
   content by name. Never open a path from a workflow to create this proof.
2. The authority must approve the resource and supply a `GrantKey` separately.
   Its fields are the SHA-256 of the exact published workflow bytes, profile
   ID, `file.read`, exact scope and `PinnedFile::resource_digest()`. The latter
   binds platform identity, change stamp, length and bytes. A matching digest
   alone does not issue a grant. Only trusted host code may call
   `ReadGrant::from_authority(key, pinned)`. Retain this grant for the run and
   call `revoke()` on revocation. Never reconstruct it from workflow data.
3. Pass a `ReadRequest` with the same wire bytes, active profile ID,
   `path_input` (None for literals or the exact declared ID and typed FilePath
   input), an optional grant reference, one absolute deadline and the run's
   WaitControl. Missing authority fails closed. The editor decoder validates
   a single root action, variable visibility, writable output and types.
   Other workflow shapes require a coordinator and are refused here.
4. `execute_text(request, &mut slot)` accepts `file.checksum@1` or
   `file.read_text@1`. The slot is `Option<Bound<String>>`. Results are
   lowercase SHA-256 hex or strict UTF-8 Text, preserving BOM and newlines.
   Only the explicit literal `utf-8` is supported. No default or retry.

## CSV integration

The CSV adapter owns its validated DataTable and parser. Its wrapper calls
`execute_csv(request, slot, parse)` for `csv.read@1`. Admission requires
literal comma and `utf-8`, with no schema or implicit conversions.

```rust,ignore
fn parse(bytes: &[u8], check: &dyn Fn() -> Result<(), ReadError>)
    -> Result<DataTable, ReadError>;
fn execute(request: ReadRequest<'_>, slot: &mut Option<Bound<DataTable>>)
    -> Result<(), ReadError> {
    execute_csv(request, slot, parse)
}
```

Only trusted adapter code belongs in this callback. It receives an immutable
borrow after authorization and byte comparison. Poll `check()` during parsing,
propagate interruptions, return `InvalidCsv` or `InvalidUtf8` for rejected
input and never emit intermediate results. The host owns output identity
and all publication. It rechecks the handle, name, bytes, Stop, revocation
and budget before assigning one complete value with node and destination IDs.
A preoccupied slot is never replaced. The shared 30 s cap can only shorten
the original deadline. Individual OS calls and decoder work are cooperative,
not preemptible. Worker supervision and durable checkpointing remain external.

## Verification boundary

Linux accepts read-only single-link regular files on a conservative filesystem
allowlist. Metadata-only openat2 rejects symlinks and mount crossings from
the root. Windows requires an ordinary fixed-drive DOS path shorter than
260 UTF-16 units, matching final name, volume GUID path and file ID. The walk
rejects reparse, offline and recall attributes. Unsupported proofs fail closed.
Repeated checks detect observed changes and replacement. They cannot guarantee
a continuously unchanged namespace. Content always comes from the immutable
snapshot after comparison against the held handle. The authority must secure
the original handle acquisition and namespace. No arbitrary-code sandbox,
interactive Windows certification or production grant issuance is implied.

Run `cargo test --locked --offline -p lensweft-runtime` from the workspace.
Tests use only synthetic temporary files. CSV admission tests exercise the
callback contract independently of the separate parser implementation.
