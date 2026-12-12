# Single-node run trace proof

The headless fixture inserts an action with the editor's typed commands,
serializes the draft with `to_bytes` and passes those bytes to the v1 decoder.
The editor normalizes `system.log` with `Input::Text` to `Action::Log`.
The execution proof checks the resolved ID, version and descriptor again.
Undo after preparation leaves the captured revision and message unchanged.

The proof accepts one root `Action::Log` with a literal Text message, no outputs,
and the exact conditional `system.log` v1 descriptor. Catalog availability
remains Unsupported. No grants are available. A profile must explicitly
enable the trace. Only an exact, independently marked public fixture literal
can be displayed. Other text is masked and non-Text bindings are refused.
The 4096-byte nonblank message and 256-line limits are local lab bounds.

Preparation borrows the run exclusively and captures the sanitized JSONL,
one absolute Deadline and the original WaitControl. Dispatch consumes it
once. A stop before the final latch check vetoes admission. A later stop
cannot retract an admitted line. A deadline expiry can still veto the append.
There is no retry loop, external sink or durable effect.

The fixture supplies pinned workflow bytes, run and attempt identity,
iteration and unresolved-effect status. Sequence starts at one per attempt.
A restart needs a fresh caller-assigned attempt. No dispatch reads JSONL
to infer progress, allocate attempts, or resolve uncertainty. This is a
diagnostic format separate from the R2 metadata-only evidence event.
Durable attempt allocation, published revision/profile verification, typed
binding provenance and actual recovery belong to the coordinator integration.

## Reproduction

Run from the root workspace.

```sh
cargo test --locked -p lensweft-log-trace
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
```
