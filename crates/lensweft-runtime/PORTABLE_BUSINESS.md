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

## Masked workflow handoff for existing hosts

`host::Run` wraps an already approved `Request` for a trusted host with
an editable editor snapshot. The snapshot must match both the request's
captured bytes and its independently established hash. The host must
still establish isolation and bind the existing typed inputs and
controls. A workflow cannot choose its own approval, context or deadline.

After the selection matches, the host checks the standalone action shape
and typed bindings before starting intake. Unsupported or incomplete
requests return the same masked `Aborted` without waiting on frames.
This preflight does not evaluate the action or report a terminal
exception; the canonical adapter still validates the exact EOF bytes.

The host supplies nonempty chunks from its bounded source. Intake compares
each admitted byte with the immutable approved snapshot without retaining
a second copy of incoming workflow data. A content mismatch has no
per-frame status; only independently observed EOF permits `finish`, at
which point any mismatch or incomplete source aborts. The canonical
adapter revalidates the approved bytes after equality is established.
An empty/oversized chunk or dead control aborts and consumes the run.
The run keeps the earlier of the original deadline and the 30-second
cap. After independently observed EOF, `finish` evaluates and returns
the masked status immediately. A trusted caller that already separates
evaluation and final release can instead use `prepare_terminal_at_eof`,
then consume the opaque handoff with `release`. The handoff exposes no
status or data. Release still checks the same original Stop,
cancellation, veto and deadline. This is a cooperative final sample,
not atomic with concurrent cancellation and not a durable receipt. A
later veto cannot recall an already returned status. The adapter does
no I/O, scheduling, retries or Queue mutations and does not replace a
host's source supervision.

The outward `Terminal::BusinessFailed` is a terminal business exception,
not success. `Terminal::Aborted` is a non-completion and never identifies
a validation or permission failure by contents. Unlike the internal
classifier, neither terminal exposes code, message, digest, identifiers,
or an equality oracle over private workflow data. Only one EOF can
consume a given run; this is not a durable exactly-once guarantee.

The reusable library path is available for trusted hosts but is not wired
to a Studio, F5, CLI or Queue entry point. No additional workflow action
or permission is enabled.

## Read-only authoring diagnostics

`authoring::inspect` reads the editor's typed standalone Business action
without opening a file, resolving a host value or marking anything
executable. It checks the existing descriptor, shape and literal Text
rules. It can report a valid set of present literals, an unbound
required field, or the fixed fields that still need a trusted host
input. Two variable bindings may need one value (shared input) or two
values. The diagnostic never prints either reference, actual values,
workflow or node identifiers. An absent optional message is allowed.

These are only editor diagnostics. Both `host::Run` and `execute` retain
the separate exact byte, authority, deadline, Stop and binding checks.
The authoring report is not a grant, terminal result or retry decision.
No Studio consumer or additional execution route is enabled.

## Private typed-input preflight

For an existing authorized host only, `check_bindings` can check an already
independently selected `Request` with its original controls, isolation and
separate veto. It returns only the canonical refusal and, on a binding
failure, the first fixed Code/Message issue or input count mismatch. It never
returns the count, variable keys, names, values, hashes or a business signal.
An incorrect pin, invalid workflow, unsupported action or dead control does
not expose a field issue. A final cooperative control check also suppresses a
pending field issue if stopped, cancelled, expired or vetoed.

This is a diagnostic, not a new grant, terminal result or execution entry
point. Do not publish these private diagnostics as the masked outward
terminal, use them to amend arguments on a running attempt or retry with
another value. `Run` still requires independently observed EOF.

## Retain the same deadline after preflight

An already-authorized host that combines preflight with the existing
`Run::from_editor` must use `check_bindings_for_handoff` for the same attempt.
It chooses the earlier of the original deadline and the 30-second cap
**before** preflight. Its single-use checked handoff retains the same pinned
bytes, SHA-256, typed inputs, original wait control and independent veto and
does not extend its deadline. At handoff, dead controls or deadline return
masked `Aborted`. No identity or value is reported.

Use the returned request and veto with the unchanged `Run` instead of
constructing a new request or deadline. The host still owns independent
selection and observed EOF; passing preflight does not admit or execute
the action. This portable contract has no production or Studio caller;
the integration test uses a synthetic workflow and an ordinary file source.

## Open source with no ready bytes

When the trusted source reports `WouldBlock`, call `Run::continue_pending`
instead of feeding an empty chunk or assuming EOF from the expected length.
It returns the same live run and the same absolute deadline for the
caller's bounded wait. Stop, cancellation, deadline or independent veto
consume the run as masked `Aborted`. If one arrives later, the next
pending, frame or EOF check observes it cooperatively. The method neither
polls nor launches a source, starts a new budget or returns a terminal
outcome. A source error is not EOF; only the trusted source's actual EOF
may be followed by `finish`. This is a portable host API, not a
production source or Stop acknowledgement.

## Reproduce

```sh
cargo test --locked --offline -p lensweft-runtime --test portable_business --test portable_business_host --test portable_business_authoring --test portable_business_check --test portable_business_handoff --test portable_business_pending --test portable_business_pending_release
```

The missing-identifier scenario declares synthetic Text inputs through the
document API, inserts the catalog action, edits its optional binding, saves,
reopens, evaluates the saved bytes and undoes one edit. It also verifies
that F5 and the separate Text adapter refuse the action. No native,
production queue, picker or interactive authoring claim is made.
