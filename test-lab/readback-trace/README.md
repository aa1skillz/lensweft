# BeforeReadback · offline QA

**Native BLOCKED.** No dispatch or D100 rerun authorized. These checks read
synthetic data or a private redacted projection. They never launch the lab.
Run from repository root with Python 3 (stdlib only).

```sh
python3 -B -m unittest discover -s test-lab/readback-trace -v
# Optional, with the retained W44 projection available locally
python3 -B test-lab/readback-trace/readback.py "$W44_DIR/observations.json"
```

Expect 20 tests OK. The second command accepts only SHA-256
`1b44a4ee8b134a852c9c26e39f46cf314139a253e74406af7cf263941ebf0a32`,
diagnostic BUILD_COMMIT `8e915e1f20200adb8f4046b7662a18b1bc528134`.
Record missing input as NOT TESTED. Exit zero checks projection consistency
only. Preserve the original file and all private evidence outside Git.

## Synthetic acceptance case

`test_ordinals.py` checks a single synthetic clock across items 5 and 6.
Item 5 returns. Item 6 has an explicit unknown resolve return. Its exact
BeforeReadback sample matches the refusal at 25 µs. The expected window
at recheck (26 µs) cannot reverse refusal or supply a return. Missing
records, non-integer ordinals and cross-item matches fail. Overflow beyond six setters, two
resolves or two samples raises `OverflowError`. These are fixture limits
only. The recorder check below exercises the separate six-item projection.
W44 stays separate.

## Six-item recorder · offline review

From the repository root with .NET 8 and Python 3, run the portable test
program only. It links the lab's shared map, guard and event log. It injects
one synthetic clock and foreground reads, substitutes the worker failure
sink and never loads a UIA provider. Its stdout is a synthetic projection.

```sh
set -o pipefail
dotnet build test-lab/control-trace-tests -c Release -warnaserror
dotnet run --project test-lab/control-trace-tests -c Release --no-build |
  python3 -B test-lab/readback-trace/check_recorder.py -v
dotnet run --project test-lab/control-trace-tests -c Release --no-build |
  python3 -B test-lab/readback-trace/item_six.py
dotnet run --project test-lab/control-trace-tests -c Release --no-build -- --rpc |
  python3 -B test-lab/readback-trace/check_recorder.py -v
```

Expect 19 recorder checks per invocation and five projection tests per input. The event at 3 µs
falls between the first Destroyed at 2 and second Created at 4 on the same
alias. Lookup at 5 cannot assign an origin. The exact refusal at ordinal
six stands after a matching recheck. Expect a null return, null
`during_resolve`, null `observed_interval` and `incomplete=true`.

- The lab's separate `READBACK_TRACE` build observes only the existing
  interactive 100-item scenario. The normal build never enables it.
  **Capture stops at six worker slots. The run count stays unchanged.** No new CLI mode,
  wait, grant, retry, focus action or Stop behavior. No native run approved.
- The supervisor enables the map before fixture launch. Only after child
  join does it project up to 18 setters, six resolve starts with nullable
  returns and six first guard samples on the run epoch. Refusal and recheck
  come from the worker failure. Each row keeps its first sample. Its
  `retries` array has zero to two entries. Only the existing read-only
  RPC error handler after a matching guard opens one. Each entry identifies
  the ordinal, next attempt, retry decision time (before backoff) and
  nullable guard sample. The return belongs to the whole resolve. Duplicate
  samples, retries after refusal, invalid attempts and ordinal seven set
  `worker_truncated`. The original observations stay intact. Control marks
  saturate at 64. The event log keeps 64 deliveries and 16 run-local aliases.
  Raw handles stay local. Generation counts belong to individual controls.
- The portable test's `--rpc` mode injects one RPC fault on item five and
  two on six after matched guards. The final guard refuses. The preceding
  match must agree with the worker's last match, and the recheck cannot
  supply a return. Use a matched fixture, lab and checker revision. The
  earlier W56 checker and map are for the single-sample layout only.
- Without a retry on six, the guard's last match must be the final
  matched sample on five (including retries) or fall between five's resolve
  return and six's first setter start, inclusive. The portable fixture only
  samples BeforeReadback. The adapter also checks BeforeSave and BeforeSet
  within that gap, but those matches are not individually projected.
  An admissible timestamp cannot identify a guard or establish cause.
  Missing evidence is never inferred from the recheck.
- The full consistency check rejects missing boundaries, overlapping
  generations, truncation, dropped events or aliases and unreleased hooks.
  A delivery inside a half-open observed interval still cannot identify the
  originating generation. On refusal the existing cleanup can terminate the
  fixture before WinForms reports Destroyed. Never synthesize a closing mark
  from process exit. `item_six.py --worker-only` checks the worker chronology
  separately and always reports incomplete. Neither check verifies artifact
  provenance, process quiescence, effects or cause. Keep external evidence
  pinned and reviewed separately.

## Read the result

- W44 one item after direct click passed with ACK 1/1 and quiescence.
  Both recovery reads reported one verified, zero duplicates, unexpected
  or Attention. The trace remains incomplete.
- The diagnostic Adapter wraps only the resolve call at BeforeReadback
  (2,494,005–2,770,688 µs). No foreground delivery was recorded in that
  interval. No return stamp means interrupted or unknown completion.
- Seven of eight foreground deliveries fall in a same-run alias interval
  [Created, Destroyed). Sequence 10 arrived at 3,742,279 µs, 24,850 µs after
  main's WinForms Destroyed. Its lookup started at 3,742,301 µs and reported
  exists, hidden. Two focus marks lack aliases. Keep all three unmapped.
  The half-open convention describes observed intervals only. A match cannot
  identify the originating generation of a queued event, kernel destruction,
  foreground dwell or cause.
- D100 on `08787f7b02aea58a42860bb6cf67f272a155e1dc` remains FAIL at
  ordinal 6 before readback, six intents, five verified, one absent Attention.
  Trigger INCONCLUSIVE. Never join alias numbers across runs. W44 enabled
  control capture only for DefaultOneItem, with one resolve pair and setter
  stamps for the first four ordinals at most. The control recorder is absent
  from baseline `5f49d927e3d6d440676ba0b44d546741bb57eb55`.

## Next diagnostic review before any native session

1. Review a separately pinned diagnostic revision offline. Require bounded
   per-ordinal setter and resolve start/nullable return records including
   ordinal 6, exact guard sample and refusal/recheck timestamps, and a shared
   monotonic epoch. Preserve callback delivery, query start and WinForms
   lifecycle as separate observations. Keep per-run aliases and per-part
   generations. Export no HWNDs, titles, paths or field contents.
2. Exercise the new projection with synthetic adjacent ordinals including
   interrupted ordinal 6. Prove no cross-item pairing, no nearest-generation
   fallback and explicit loss on saturation. Retain W44 as a separate control.
   Reject overlapping generations, unpaired boundaries, dropped events or
   aliases and unreleased hooks. Keep missing marks and truncation visible.
3. Require separate owner approval of scope, run count, operator and stop
   conditions on accessible isolated Windows 11 x64. Record OS build,
   revision, CI run/artifact IDs if applicable, BUILD_COMMIT, ZIP and manifest
   SHA-256, every entry verification and launcher/recovery hashes. Use a fresh
   synthetic store. Preserve existing Attention and stores. No unattended run.
4. Keep exact HWND equality, independent Stop, fencing and the original
   deadline. No descendant substitution, focus forcing, delay, retry or
   regrant. Halt at first refusal, mismatch, loss of quiescence or unexpected
   result. Preserve exit code, ordinal, last stage and process verdict
   separately. Only after confirmed quiescence compare two read-only recovery
   summaries for intents, rows, verified, duplicate, unexpected and Attention.
   Never replay an uncertain effect. No gate change.
