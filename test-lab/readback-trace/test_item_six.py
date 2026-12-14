"""Offline synthetic inputs for the six-item checker, not native observations."""
import itertools
import unittest

from item_six import inspect_refusal, inspect_worker
from test_readback import mark


def refusal(fifth_retries=0, sixth_retries=0):
    # The portable recorder uses one clock and only calls the BeforeReadback guard.
    clock = itertools.count(7)
    setters, rows = [], []
    for item in range(1, 7):
        for field in ("employee_id", "amount", "receipt"):
            setters.append(dict(ordinal=item, field=field, start_us=next(clock), return_us=next(clock)))
        row = dict(ordinal=item, start_us=next(clock), sample_us=next(clock), matched=True, retries=[])
        rows.append(row)
        current = row
        faults = {5: fifth_retries, 6: sixth_retries}.get(item, 0)
        for attempt in range(2, 2 + faults):
            last_match = current["sample_us"]
            current = dict(ordinal=item, attempt=attempt, retry_us=next(clock), sample_us=next(clock), matched=True)
            row["retries"].append(current)
        if item < 6:
            last_match = current["sample_us"]
            row["return_us"] = next(clock)
        else:
            current["matched"] = False
            row["return_us"] = None

    focus = dict(resolve_point="before_readback", last_match_us=last_match,
                 refused=dict(elapsed_us=current["sample_us"], relation="other_fixture_window"),
                 recheck=dict(elapsed_us=next(clock), relation="expected_window"))
    failure = dict(ordinal=6, phase="uia_resolve", reason="foreground_mismatch", foreground=focus)
    controls = dict(incomplete=True, worker_truncated=False, readbacks=rows, marks_truncated=False,
                    marks=[mark("created", 1), mark("destroyed", 2), mark("created", 4, 2), mark("destroyed", 6, 2)])
    capture = dict(status="captured", hooks_released=True, truncated=False, dropped_events=0,
                   dropped_alias_events=0, aliases=[dict(alias=0), dict(alias=1)],
                   events=[dict(sequence=1, kind="foreground", alias=1, observed_us=3, lookup=dict(lookup_us=5))])
    return dict(quiescent=True, failure=dict(ordinal=6), worker_diagnostic_status="read_after_join",
                worker_diagnostics=[dict(role="worker", failure=failure)],
                window_events=dict(set_value_status="read_after_join", set_value=setters,
                                   controls=controls, capture=capture))


class LastMatchTests(unittest.TestCase):
    def test_no_regression_before_final_item_five_sample(self):
        for faults in (0, 1, 2):
            record = refusal(fifth_retries=faults)
            fifth = record["window_events"]["controls"]["readbacks"][4]
            focus = record["worker_diagnostics"][0]["failure"]["foreground"]
            expected = (fifth["retries"] or [fifth])[-1]["sample_us"]
            self.assertEqual(focus["last_match_us"], expected)
            self.assertTrue(inspect_refusal(record)["incomplete"])
            focus["last_match_us"] = fifth["sample_us"] if faults else expected - 1
            with self.subTest(faults=faults), self.assertRaises(ValueError):
                inspect_worker(record)

    def test_unrecorded_matches_only_between_resolve_return_and_first_setter(self):
        record = refusal()
        focus = record["worker_diagnostics"][0]["failure"]["foreground"]
        # Item five guard and resolve start share a tick; its return is later.
        fifth = record["window_events"]["controls"]["readbacks"][4]
        fifth["sample_us"] = fifth["start_us"]
        self.assertEqual((fifth["sample_us"], fifth["return_us"]), (49, 51))
        self.assertEqual(record["window_events"]["set_value"][-3]["start_us"], 52)
        for at in (49, 51, 52):
            focus["last_match_us"] = at
            self.assertIsNone(inspect_refusal(record)["worker"]["return_us"])
        for at in (50, 53, 58):
            focus["last_match_us"] = at
            with self.subTest(at=at), self.assertRaises(ValueError):
                inspect_refusal(record)

    def test_item_six_retry_requires_exact_preceding_match(self):
        for faults in (1, 2):
            record = refusal(fifth_retries=1, sixth_retries=faults)
            focus = record["worker_diagnostics"][0]["failure"]["foreground"]
            self.assertEqual(inspect_worker(record)["rpc_retries"], 1 + faults)
            focus["last_match_us"] = record["window_events"]["set_value"][-3]["start_us"]
            with self.subTest(faults=faults), self.assertRaises(ValueError):
                inspect_worker(record)

    def test_missing_evidence_does_not_supply_a_return_or_match(self):
        record = refusal()
        self.assertIsNone(inspect_worker(record)["return_us"])
        record["window_events"].pop("capture")
        self.assertTrue(inspect_worker(record)["incomplete"])
        with self.assertRaises(KeyError):
            inspect_refusal(record)
        record["worker_diagnostics"][0]["failure"]["foreground"]["last_match_us"] = None
        with self.assertRaises(ValueError):
            inspect_worker(record)
        record = refusal()
        record["window_events"]["controls"]["readbacks"][-1].pop("return_us")
        with self.assertRaises(KeyError):
            inspect_worker(record)
