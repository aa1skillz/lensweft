# BeforeReadback · offline QA

**Native BLOCKED.** No dispatch or D100 rerun authorized. These checks read
synthetic data or a private redacted projection. They never launch the lab.
Run from repository root with Python 3 (stdlib only).

```sh
python3 -B -m unittest discover -s test-lab/readback-trace -v
# Optional, with the retained W44 projection available locally
python3 -B test-lab/readback-trace/readback.py "$W44_DIR/observations.json"
```

Expect 15 tests OK. The second command accepts only SHA-256
`1b44a4ee8b134a852c9c26e39f46cf314139a253e74406af7cf263941ebf0a32`,
diagnostic BUILD_COMMIT `8e915e1f20200adb8f4046b7662a18b1bc528134`.
Record missing input as NOT TESTED. Exit zero checks projection consistency
only. Preserve the original file and all private evidence outside Git.

## Synthetic acceptance case

`test_ordinals.py` checks a single synthetic clock across items 5 and 6.
Item 5 returns. Item 6 has an explicit unknown resolve return. Its exact
BeforeReadback sample matches the refusal at 25 µs. The expected window
at recheck (26 µs) cannot reverse refusal or supply a return. Missing
records and cross-item matches fail. Overflow beyond six setters, two
resolves or two samples raises `OverflowError`. These are fixture limits
only. Native capture, loss reporting and the future projection remain
unverified. W44 stays separate.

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

## Synthetic ordinal check

The same unittest command also runs `test_ordinals.py`. It pairs setter,
resolve and guard observations by exact integer ordinal for items 5 and 6.
Item 6 has no resolve return. A later matching recheck cannot complete it.
The checker rejects missing or excess records, mismatched ordinals and
inconsistent timing. These are synthetic examples only. W44 has no such
pair and native recorder capacity and timing remain unverified.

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
