# Studio P1 Save As investigation — diagnostic handoff

Owner: bounded Studio implementation worker; integration: Astra; native acceptance:
independent Windows QA. Base: `d8c286bbae5e17c0919358cf76bcdb5a7d996df6`.
PR: https://github.com/aa1skillz/lensweft/pull/28 (draft).
Diagnostic implementation: `951a375989e0b1dff65d030b0c3e3f6a76ca3f61`.

## Evidence and limits

Owner-provided reproduction: Windows 11, Studio BUILD_COMMIT
`73e68d88931802d93cde3b8fd292ca329e0b0ba7`, run `48681840607`, artifact
`16472686084`. Open synthetic Unicode fixture → insert Then message → Save →
insert another message → Save As to an absent filename in an existing scratch
directory. OS error 2; destination absent; source, dirty draft and edit survive.
The supplied observation identifies no failing stage. GitHub issue #2 had no
comments/acceptance attachment when inspected. Exact synthetic filename, picker
path shape and stage remain unavailable. **Root cause NOT ESTABLISHED; P1 is not
fixed by this diagnostic change.** No speculative path normalization or alternate
write route is introduced.

Inspected the pinned GPUI 0.3.0 Windows source: `file_save_dialog` obtains
`SIGDN_FILESYSPATH`, converts its UTF-16 string into `PathBuf`, and returns it to
Studio. Studio forwards that path to `Draft::save_as`; it clears dirty only after
workflow persistence succeeds. Editor `absolute_destination` canonicalizes the
existing parent and joins the filename; `stage` creates a same-directory named
temporary file, writes and syncs it; `persist_noclobber` publishes without replacement.
Only after success does the editor update its source path/bytes. A missing final
file before publication cannot locate the failure. Source inspection alone does
not prove which stage failed in the native report.

## Change and tests

Save As I/O failures identify `absolute_destination`, `stage`, or
`persist_noclobber`, with ErrorKind/OS code and four path-shape bits (AVST).
Display excludes OS error text, path text and document bytes. The underlying
I/O error remains available as the error source; do not publish arbitrary Debug
or chained error dumps. Collision still returns DestinationExists. Existing Save
external-change comparison, flush/publish order and failure cleanup are retained.
No dependency or G2 implementation changes.

Linux aarch64, Rust 1.99.1, implementation revision above:

- `cargo test --locked -p lensweft-editor --test workflow_persistence`: PASS 9.
- `cargo test --locked -p lensweft-editor`: PASS 14 (5 commands + 9 persistence).
- `cargo clippy --locked -p lensweft-editor --all-targets -- -D warnings`: PASS.
- `cargo fmt --all -- --check`, `git diff --check`: PASS.

The Studio regression follows the reported sequence and checks retargeting,
cleared dirty, preserved Undo and original source bytes. It covers Unicode scratch
paths, canonical paths, plus normal forward slash paths on Windows. Existing
collision/external-writer failure tests retain dirty drafts. The diagnostic test
exercises missing-parent and failed-publication errors, redaction and temp cleanup.
Studio local compilation and hosted Windows checks/artifact are pending at this
checkpoint; no native Windows result is claimed. CI automatically includes the
repository's required workflows; no unrelated local suites were requested.

## Next proof

Finish hosted checks and verify the downloaded Studio ZIP's BUILD_COMMIT and
executable SHA256SUMS against its exact run/head. Follow the P1 retest in
[test lab](../../test-lab/windows/STUDIO.md). QA must retain the stage/status and
exact synthetic filename/path shape on failure. Then implement the evidenced
behavioral fix and extend the failing regression before marking this PR ready.
Interactive Windows 11 picker acceptance remains NOT TESTED on the diagnostic
revision. Atomicity under power loss, synchronous I/O and the pre-existing
cross-process compare/replace race remain outside this bounded change.

P2 Zoom/Fit/cropping remains #13. P3 title bar contrast remains an observation
pending authoritative R3 comparison. G3 remains open; Astra retains integration.
