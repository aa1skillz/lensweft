import unittest

from readback import inspect_trace, replay


def mark(change, at, generation=1, alias=1, part="amount"):
    return dict(part=part, generation=generation, alias=alias, change=change, elapsed_us=at)


def trace():
    return dict(
        set_value_status="read_after_join",
        set_value=[dict(ordinal=1, field=field, start_us=i, return_us=i + 1)
                   for i, field in enumerate(("employee_id", "amount", "receipt"), 1)],
        controls=dict(incomplete=False, readback_start_us=10, readback_return_us=20,
                      marks=[mark("created", 1), mark("destroyed", 12),
                             mark("created", 15, 2), mark("destroyed", 22, 2)]),
        capture=dict(status="captured", hooks_released=True, truncated=False,
                     dropped_events=0, dropped_alias_events=0, aliases=[dict(alias=i) for i in range(2)],
                     events=[dict(sequence=i, kind="foreground", alias=1, observed_us=t,
                                  lookup=dict(lookup_us=17 if t == 12 else t, exists=True))
                             for i, t in enumerate((10, 12, 15, 20), 1)]))


class ReadbackTests(unittest.TestCase):
    def test_aliases_are_integers_and_all_events_are_in_range(self):
        w = trace()
        w["capture"]["aliases"][1]["alias"] = True
        with self.assertRaises(ValueError):
            inspect_trace(w)
        w = trace()
        w["capture"]["events"][0].update(kind="destroy", alias=2)
        with self.assertRaises(ValueError):
            inspect_trace(w)

    def test_missing_lookup_keeps_lifetime_but_not_full_evidence(self):
        w = trace()
        event = w["capture"]["events"][0]
        event["lookup"] = None
        w["capture"]["events"] = [event]
        report = inspect_trace(w)
        self.assertEqual(report["deliveries"][0]["lifetime"], ("amount", 1))
        self.assertTrue(report["incomplete"])

    def test_delivery_at_destroy_has_no_generation_even_when_lookup_sees_reuse(self):
        report = inspect_trace(trace())
        self.assertTrue(report["incomplete"])
        self.assertEqual([d["lifetime"] for d in report["deliveries"]],
                         [("amount", 1), None, ("amount", 2), ("amount", 2)])
        self.assertEqual([d["during_resolve"] for d in report["deliveries"]],
                         [True, True, True, False])

    def test_lookup_after_destroy_does_not_move_delivery(self):
        w = trace()
        w["capture"]["events"] = w["capture"]["events"][:1]
        w["capture"]["events"][0]["lookup"]["lookup_us"] = 23
        report = inspect_trace(w)
        self.assertFalse(report["incomplete"])
        self.assertEqual(report["deliveries"][0]["lifetime"], ("amount", 1))
        self.assertTrue(report["deliveries"][0]["during_resolve"])

    def test_interrupted_resolve_has_no_inferred_end(self):
        w = trace()
        w["controls"]["readback_return_us"] = None
        report = inspect_trace(w)
        self.assertTrue(report["incomplete"])
        self.assertTrue(all(d["during_resolve"] is None for d in report["deliveries"]))

    def test_unmapped_focus_and_source_loss_stay_incomplete(self):
        w = trace()
        w["capture"]["events"] = []
        w["controls"]["incomplete"] = True
        self.assertTrue(inspect_trace(w)["incomplete"])
        w["controls"]["incomplete"] = False
        w["controls"]["marks"].append(mark("lost_focus", 24, 2, None))
        report = inspect_trace(w)
        self.assertEqual(report["unmapped_us"], [24])
        self.assertTrue(report["incomplete"])

    def test_overlapping_part_or_alias_and_unpaired_generation(self):
        for part, generation, alias in (("amount", 2, 0), ("save", 1, 1)):
            w = trace()
            w["controls"]["marks"] = [
                mark("created", 1), mark("created", 5, generation, alias, part),
                mark("destroyed", 12), mark("destroyed", 22, generation, alias, part)]
            with self.assertRaises(ValueError):
                inspect_trace(w)
        for extra in (mark("destroyed", 5, 2), mark("destroyed", 5, alias=None)):
            w = trace()
            w["controls"]["marks"].insert(1, extra)
            with self.assertRaises(ValueError):
                inspect_trace(w)
        w = trace()
        w["controls"]["marks"].pop()
        with self.assertRaises(ValueError):
            inspect_trace(w)

    def test_capacity_and_loss(self):
        w = trace()
        marks = w["controls"]["marks"]
        marks[1:1] = [mark("got_focus", 2)] * 60
        inspect_trace(w)
        marks.insert(1, mark("got_focus", 2))
        with self.assertRaises(ValueError):
            inspect_trace(w)
        for field, value in (("events", [dict(sequence=i, kind="destroy") for i in range(1, 66)]),
                             ("aliases", [dict(alias=i) for i in range(17)]),
                             ("truncated", True), ("dropped_events", 1),
                             ("dropped_alias_events", 1), ("hooks_released", False)):
            w = trace()
            w["capture"][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                inspect_trace(w)

    def test_invalid_clock_or_ordinal(self):
        for key, value in (("readback_start_us", 3), ("readback_return_us", 10),
                           ("readback_return_us", 2**63)):
            w = trace()
            w["controls"][key] = value
            with self.assertRaises(ValueError):
                inspect_trace(w)
        w = trace()
        w["capture"]["events"][0]["lookup"]["lookup_us"] = 9
        with self.assertRaises(ValueError):
            inspect_trace(w)
        w = trace()
        w["set_value"][-1]["ordinal"] = 6
        with self.assertRaises(ValueError):
            inspect_trace(w)

    def test_unpinned_input(self):
        with self.assertRaises(ValueError):
            replay(b"{}")


if __name__ == "__main__":
    unittest.main()
