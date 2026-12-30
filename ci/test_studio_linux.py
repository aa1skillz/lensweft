"""Regression checks for the isolated Studio suite's completeness proof."""

from copy import deepcopy
from io import StringIO
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from studio_linux import schedule, verify


class StudioLinuxCoverage(unittest.TestCase):
    def setUp(self):
        self.inventory = {
            "commit": "a" * 40, "binary_sha256": "b" * 64, "build_seconds": 1,
            "listed": ["suite::a", "suite::b", "suite::ignored"],
            "ignored": ["suite::ignored"], "shards": [["suite::a"], ["suite::b"]],
        }
        self.receipts = [
            {"commit": self.inventory["commit"], "binary_sha256": self.inventory["binary_sha256"],
             "shard": shard, "elapsed_seconds": 1,
             "results": [{"name": names[0], "passed": True, "seconds": 1}]}
            for shard, names in enumerate(self.inventory["shards"])
        ]

    def verdict(self, lint_commit=None):
        summary = StringIO()
        failed = verify(
            self.inventory, self.receipts, "success", "success", "success",
            lint_commit or self.inventory["commit"], summary,
        )
        return failed, summary.getvalue()

    def test_complete_and_ignored_named(self):
        failed, summary = self.verdict()
        self.assertFalse(failed)
        self.assertIn("Ignored: `suite::ignored`", summary)

    def test_missing_shard_fails(self):
        self.receipts.pop()
        failed, summary = self.verdict()
        self.assertTrue(failed)
        self.assertIn("Missing tests: suite::b", summary)

    def test_duplicate_receipt_fails(self):
        self.receipts.append(deepcopy(self.receipts[0]))
        failed, summary = self.verdict()
        self.assertTrue(failed)
        self.assertIn("Duplicate tests: suite::a", summary)

    def test_same_union_under_wrong_shards_fails(self):
        self.receipts[0]["results"], self.receipts[1]["results"] = (
            self.receipts[1]["results"], self.receipts[0]["results"],
        )
        failed, summary = self.verdict()
        self.assertTrue(failed)
        self.assertIn("does not match its assignment", summary)

    def test_failure_and_panic_are_reported(self):
        self.receipts[0]["results"][0].update(
            passed=False, failure="thread panicked at path.rs:1\nleft < right",
        )
        failed, summary = self.verdict()
        self.assertTrue(failed)
        self.assertIn("#### suite::a", summary)
        self.assertIn("left &lt; right", summary)

    def test_wrong_binary_or_lint_commit_fails(self):
        self.receipts[0]["binary_sha256"] = "c" * 64
        failed, summary = self.verdict("d" * 40)
        self.assertTrue(failed)
        self.assertIn("different commit or binary", summary)
        self.assertIn("Format and Clippy did not record the tested commit", summary)

    def test_schedule_keeps_unknown_tests_and_separates_heaviest(self):
        names = [f"test_{index}" for index in range(32)]
        shards = schedule(names, {"test_3": 191, "test_4": 140})
        self.assertEqual(len(shards), 8)
        self.assertCountEqual(names, [name for shard in shards for name in shard])
        self.assertNotIn("test_4", next(shard for shard in shards if "test_3" in shard))


if __name__ == "__main__":
    unittest.main()
