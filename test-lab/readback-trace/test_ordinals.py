"""Two synthetic items on one clock. Test inputs only, no wire format."""
import unittest

from readback import require, stamp


def check_pair(setters, resolves, samples, failure):
    # Fixed fixture budget. Never zip away an extra record or fill a missing slot.
    for records, capacity in ((setters, 6), (resolves, 2), (samples, 2)):
        if len(records) > capacity:
            raise OverflowError("synthetic trace capacity exceeded")
        require(len(records) == capacity)
    previous = 0
    for index, ordinal in enumerate((5, 6)):
        for offset, field in enumerate(("employee_id", "amount", "receipt")):
            row = setters[3 * index + offset]
            require(stamp(row["ordinal"]) == ordinal and row["field"] == field)
            require(previous <= stamp(row["start_us"]) <= stamp(row["return_us"]))
            previous = row["return_us"]

        item, start, end = resolves[index]
        source, sampled, relation = samples[index]
        require(stamp(item) == stamp(source) == ordinal and previous <= stamp(start) <= stamp(sampled))
        if ordinal == 5:
            require(relation == "expected_window" and sampled <= stamp(end) and start < end)
            previous = end
        else:
            # A refusal interrupts resolve. Neither recheck nor last match closes it.
            foreground = failure["foreground"]
            refused, recheck = foreground["refused"], foreground["recheck"]
            require(end is None and stamp(failure["ordinal"]) == ordinal)
            require(foreground["resolve_point"] == "before_readback")
            require(relation == refused["relation"] == "other_fixture_window")
            require(sampled == stamp(refused["elapsed_us"]) <= stamp(recheck["elapsed_us"]))
            require(recheck["relation"] == "expected_window")


class OrdinalTests(unittest.TestCase):
    def setUp(self):
        self.setters = [
            dict(ordinal=item, field=field, start_us=base + i, return_us=base + i + 1)
            for item, base in ((5, 1), (6, 20))
            for i, field in enumerate(("employee_id", "amount", "receipt"))]
        self.resolves = [(5, 10, 19), (6, 24, None)]
        self.samples = [(5, 11, "expected_window"), (6, 25, "other_fixture_window")]
        self.failure = dict(ordinal=6, foreground=dict(
            resolve_point="before_readback",
            refused=dict(elapsed_us=25, relation="other_fixture_window"),
            recheck=dict(elapsed_us=26, relation="expected_window")))

    def check(self):
        check_pair(self.setters, self.resolves, self.samples, self.failure)

    def test_interrupted_six_and_transient_recheck(self):
        self.check()
        self.resolves[1] = (6, 24, 26)
        with self.assertRaises(ValueError):
            self.check()

    def test_missing_is_not_a_nullable_return(self):
        self.check()
        for records in (self.setters, self.resolves, self.samples):
            last = records.pop()
            with self.assertRaises(ValueError):
                self.check()
            records.append(last)

    def test_saturation_never_silently_discards_the_tail(self):
        self.check()
        for records in (self.setters, self.resolves, self.samples):
            records.append(records[-1])
            with self.assertRaises(OverflowError):
                self.check()
            records.pop()

    def test_no_cross_item_pairing_even_with_ordered_times(self):
        for row in (self.setters[-1], self.failure):
            row["ordinal"] = 5
            with self.assertRaises(ValueError):
                self.check()
            row["ordinal"] = 6
        for records in (self.resolves, self.samples):
            last = records[-1]
            records[-1] = (5, *last[1:])
            with self.assertRaises(ValueError):
                self.check()
            records[-1] = last
        for end in (None, 21):
            self.resolves[0] = (5, 10, end)
            with self.assertRaises(ValueError):
                self.check()

    def test_ordinals_require_integers(self):
        for row in (self.setters[-1], self.failure):
            row["ordinal"] = 6.0
            with self.assertRaises(ValueError):
                self.check()
            row["ordinal"] = 6
        for records in (self.resolves, self.samples):
            last = records[-1]
            records[-1] = (6.0, *last[1:])
            with self.assertRaises(ValueError):
                self.check()
            records[-1] = last

    def test_refusal_requires_exact_point_sample_and_order(self):
        foreground = self.failure["foreground"]
        for row, key, value in ((foreground, "resolve_point", "before_save"),
                                (foreground["refused"], "elapsed_us", 26),
                                (foreground["refused"], "relation", "expected_window"),
                                (foreground["recheck"], "elapsed_us", 24)):
            original = row[key]
            row[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.check()
            row[key] = original
