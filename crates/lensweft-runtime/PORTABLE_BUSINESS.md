# Isolated business exceptions

`portable_business::execute(request, context)` evaluates a single editable
v1 `queue.raise_business@1` action. This is a **business exception signal**,
not a command to update an item. It cannot run a queue, retry an operation,
write a log or transition a workflow. General catalog availability, Studio
and F5 remain unchanged.

## Host contract

- Reuse the [portable Text request](PORTABLE_TEXT.md) envelope: exact bytes,
  independently selected SHA-256 revision, each referenced workflow input ID
  bound to one Text value, the live wait control and original absolute deadline.
  The digest is not a grant. The adapter checks Stop, cancellation and the
  earlier of that deadline and a single 30-second cap. Checks are cooperative;
  decoding is not preemptible.
- Supply `Context::Isolated` **only** for a standalone call with no preceding
  effects. The trusted host owns that fact. Unknown or unresolved effects
  always refuse; the adapter does not inspect, clear or reconcile them.
- The descriptor must remain pure with no capabilities, required Text `code`,
  optional Text `message`, and no outputs. Literal and workflow-input Text
  only. This bounded adapter rejects blank codes and values over 8,192 UTF-8
  bytes per field. No trimming, case folding, default message or truncation.
- `Outcome::Raised(signal)` is a terminal business exception, never success.
  A trusted caller can use `signal.matches_code("MISSING_ID")` to classify a
  known code. Only a private SHA-256 comparison value and a supplied-message
  flag survive. Explicit empty Text counts as supplied. No message content,
  identifiers, code or digest appear in debug output. Keep the signal internal:
  equality checks are not a confidentiality boundary.
- `Outcome::Refused(reason)` is **not** a business exception. No result here
  authorizes marking an item failed or retrying it. Durable item disposition
  and independent verification belong to the coordinator.

## Reproduce

```sh
cargo test --locked --offline -p lensweft-runtime --test portable_business
```

The missing-identifier scenario declares synthetic Text inputs through the
document API, inserts the catalog action, edits its optional binding, saves,
reopens, evaluates the saved bytes and undoes one edit. It also verifies
that F5 and the separate Text adapter refuse the action. No native,
production queue, picker or interactive authoring claim is made.
