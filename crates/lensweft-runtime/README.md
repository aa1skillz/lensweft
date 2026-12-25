# Lensweft runtime

[Portable Text](PORTABLE_TEXT.md) runs a single, revision-pinned trim,
literal replacement or filename suggestion without file access. It does not change Studio simulation
or the separate scoped-read contract below.

[Action evidence matrix](ACTION_MATRIX.md) probes catalog, typed editing and
portable execution separately. It does not advertise new runtime permissions.

## Scoped file reads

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

Call `csv::execute(request, &mut slot)` with an empty
`Option<Bound<csv::DataTable>>`. Admission requires `csv.read@1`, literal comma
and `utf-8`, with no schema or implicit conversions. The adapter calls
`execute_csv(request, slot, parse)` internally. Column and row positions are
stable within the returned snapshot. Read `columns()` for ordered non-null
Text metadata and `rows()[i].cells()` for original Text values. The physical
`end_line()` includes any quoted line breaks. Duplicate or blank headers,
inconsistent record widths and malformed quoting reject the entire table.

Only trusted adapter code belongs in this callback. It receives an immutable
borrow after authorization and byte comparison. Poll `check()` during parsing,
propagate interruptions, return `InvalidCsv`, `CsvRow`, `CsvColumnName` or
`InvalidUtf8` for rejected input and never emit intermediate results. The host owns output identity
and all publication. It rechecks the handle, name, bytes, Stop, revocation
and budget before assigning one complete value with node and destination IDs.
A preoccupied slot is never replaced. The shared 30 s cap can only shorten
the original deadline. Individual OS calls and decoder work are cooperative,
not preemptible. Worker supervision and durable checkpointing remain external.

### Runtime V1 CSV and text file formats

Runtime V1 accepts comma, semicolon, tab and pipe for `csv.read@1`. Both
`csv.read@1` and `file.read_text@1` accept the literal encoding IDs `utf-8`,
`utf-16`, `windows-1252` and `windows-1258`. Omission selects comma and
UTF-8. UTF-8 accepts an optional byte-order mark. UTF-16 requires a little-
or big-endian mark. Decoding identifies malformed bytes by position, polls
the run budget and bounds decoded UTF-8 to the reader's file size limit.
CSV rejects NUL in the encodings other than UTF-8 and keeps cells as Text. Read Text preserves the existing
UTF-8 result, including a leading mark and embedded NUL.

Studio can inspect the first 32 KiB after Browse or explicit Check file.
The preview uses the same verified file selection, stamp and bounded reads
as a run. Its format suggestions and clipped sample stay in the open form.
Apply can save the settings in one edit. Running still requires a separate
file grant. A delimiter that the step names is used as it is. Without one, a
comma that makes a single column of a file that another delimiter splits is
refused, and the refusal names that delimiter.

### CSV preview host interface

`csv::host::prepare` consumes one `ReadRequest` and requires a separate
`DisplayApproval::from_authority(approved_key, &grant, columns)`. The display
authority must independently approve the same R2 key and this live grant.
The positional mask covers headers and cells. Denied and missing positions
lose their source strings before the trusted Studio projection runs. That
callback must only build the bounded sample, with no logging or publication.
Revoke either approval independently when its authority changes.

The Linux [Studio test step](../../studio/README.md#csv-test-step-proof-on-linux)
uses a picker candidate and `SelectedFile::hold` on a background worker.
It requires consent for that held selection before `capture`, then a read
decision for the compiled revision, test profile, exact scope and resource
digest, followed by an independent display decision. The worker calls
`PendingDisplay::queue` with the same grant and control, then commits the
journal outcome. After matching the open session, exact wire and selected
node, Studio consumes `QueuedDisplay::release` once. This synchronously
rechecks both approvals, Stop, cancellation, the capped deadline and the
held resource on the UI thread. A blocked OS call can still delay the UI.
The synchronous host interface retains `PendingDisplay::release`.

Production remains BLOCKED. This local test trusts the host process and
its private application directory. General published revision management,
coordinator ownership across processes, independent emergency stop and
supervision of stalled OS calls are outside this bounded read.

## Verification boundary

Linux accepts read-only single-link regular files on a conservative filesystem
allowlist. Metadata-only openat2 rejects symlinks and mount crossings from
the root. A selection holds only O_PATH through snapshot consent. Capture
revalidates the selection and opens that handle through /proc/self/fd with
O_NONBLOCK, then checks the original identity and stamp before reading.
This does not make regular file I/O preemptible. Windows requires an ordinary fixed-drive DOS path shorter than
260 UTF-16 units, matching final name, volume GUID path and file ID. The walk
rejects reparse, offline and recall attributes. Unsupported proofs fail closed.
Repeated checks detect observed changes and replacement. They cannot guarantee
a continuously unchanged namespace. Content always comes from the immutable
snapshot after comparison against the held handle. The authority must secure
the original handle acquisition and namespace. No arbitrary-code sandbox,
interactive Windows certification or production grant issuance is implied.

Run `cargo test --locked --offline -p lensweft-runtime` from the workspace.
Tests use only synthetic temporary files. CSV tests cover both the callback
contract and the typed adapter through the same host fixture.

## Effect-free workflow inspection

[Preview a draft and find the If conditions needed to reach a skipped step](examples/draft_preview/README.md).
This stdin example uses the draft simulator only. It cannot issue grants, perform
external actions or save changes.
