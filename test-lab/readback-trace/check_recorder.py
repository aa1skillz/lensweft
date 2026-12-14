"""Exercise the synthetic .NET recorder output and reject contradictory variants."""
import json
import sys
import unittest

from item_six import inspect_refusal, inspect_worker


class RecorderTests(unittest.TestCase):
    def setUp(self):
        self.record = json.loads(data)
        self.window = self.record["window_events"]
        self.controls = self.window["controls"]
        self.worker = self.record["worker_diagnostics"][0]["failure"]
        self.rows = self.controls["readbacks"]

    def rejects(self, node, key, value):
        with self.subTest(key=key, value=value):
            original = node[key]
            node[key] = value
            with self.assertRaises(ValueError):
                inspect_refusal(self.record)
            node[key] = original

    def test_late_delivery_and_lookup_after_alias_reuse(self):
        event, = self.window["capture"]["events"]
        report = inspect_refusal(self.record)
        self.assertTrue(report["incomplete"])
        self.assertIsNone(report["worker"]["return_us"])
        delivery, = report["deliveries"]
        self.assertEqual((delivery["observed_us"], delivery["lookup_us"]), (3, 5))
        self.assertIsNone(delivery["observed_interval"])
        self.assertIsNone(delivery["during_resolve"])
        for at, expected in ((1, ("amount", 1)), (2, None), (4, ("amount", 2))):
            event["observed_us"] = at
            self.assertEqual(inspect_refusal(self.record)["deliveries"][0]["observed_interval"], expected)

    def test_never_join_different_items_or_a_probe(self):
        for node in (self.record["failure"], self.worker, self.rows[-1], self.window["set_value"][-1]):
            for value in (5, 6.0):
                self.rejects(node, "ordinal", value)
        self.rejects(self.record["worker_diagnostics"][0], "role", "refusal_probe")
        self.rejects(self.rows[4], "return_us", None)
        self.rejects(self.rows[4], "return_us", self.rows[5]["start_us"] + 1)
        self.rejects(self.window["set_value"][-1], "return_us", None)
        for node, key in ((self.controls, "readbacks"), (self.window, "set_value")):
            self.rejects(node, key, node[key][:-1])
            self.rejects(node, key, node[key] + node[key][-1:])

    def test_refusal_is_the_exact_sample_and_stays_interrupted(self):
        focus = self.worker["foreground"]
        at = focus["refused"]["elapsed_us"]
        self.rejects(focus, "resolve_point", "before_save")
        self.rejects(focus, "last_match_us", at + 1)
        self.rejects(focus["refused"], "relation", "expected_window")
        self.rejects(focus["recheck"], "elapsed_us", at - 1)
        last = self.rows[-1]
        sample = (last["retries"] or [last])[-1]
        self.rejects(sample, "sample_us", at + 1)
        self.rejects(sample, "matched", True)
        self.rejects(self.rows[-1], "return_us", focus["recheck"]["elapsed_us"])

    def test_rpc_observations_cannot_hide_a_refusal_or_cross_items(self):
        last = self.rows[-1]
        retries = last["retries"]
        self.rejects(last, "retries", {})
        if not retries:
            self.assertEqual(inspect_worker(self.record)["rpc_retries"], 0)
            self.rejects(last, "retries", [dict(last, attempt=2, retry_us=last["sample_us"])])
            return
        self.assertEqual(inspect_worker(self.record)["rpc_retries"], 3)
        self.rejects(self.worker["foreground"], "last_match_us", last["sample_us"])
        self.rejects(last, "matched", False)
        self.rejects(retries[0], "matched", False)
        self.rejects(retries[0], "ordinal", 5)
        self.rejects(retries[0], "attempt", 2.0)
        self.rejects(retries[0], "retry_us", last["sample_us"] - 1)
        self.rejects(retries[1], "retry_us", retries[1]["sample_us"] + 1)
        self.rejects(retries[1], "sample_us", None)
        self.rejects(last, "retries", retries[1:])
        self.rejects(last, "retries", retries + retries[:1])
        self.rejects(self.rows[4], "return_us", self.rows[4]["sample_us"])

    def test_loss_and_unpaired_boundaries(self):
        self.rejects(self.record, "quiescent", False)
        for flag in ("worker_truncated", "marks_truncated"):
            self.rejects(self.controls, flag, True)
        for key, value in (("hooks_released", False), ("dropped_alias_events", 1),
                           ("dropped_events", 1), ("truncated", True)):
            self.rejects(self.window["capture"], key, value)
        self.controls["marks"].pop()
        self.assertTrue(inspect_worker(self.record)["incomplete"])
        with self.assertRaises(ValueError):
            inspect_refusal(self.record)


if __name__ == "__main__":
    data = sys.stdin.buffer.read(1024 * 1024 + 1)
    unittest.main()
