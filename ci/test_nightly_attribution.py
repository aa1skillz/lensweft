"""Offline tests of ci/nightly_attribution.py on excerpts of real failing job logs."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import nightly_attribution as na

# Nightly 51202369598, job 158148355987 (Production layout: ANSI colour, CRLF-free).
WINDOWS_PROD = """\ufeff2026-12-23T00:19:56.7315331Z \x1b[1m\x1b[92m     Running\x1b[0m tests\\format5_r8_walreader.rs (target\\x86_64-pc-windows-msvc\\debug\\deps\\format5_r8_walreader-4d978e7d4b15d8ab.exe)
2026-12-23T00:20:03.4592287Z test bounded_wait_catches_a_short_reader_and_no_wait_stays_fast_under_a_long_one ... FAILED
2026-12-23T00:20:06.0770223Z ---- bounded_wait_catches_a_short_reader_and_no_wait_stays_fast_under_a_long_one stdout ----
2026-12-23T00:20:06.0771451Z thread 'bounded_wait_catches_a_short_reader_and_no_wait_stays_fast_under_a_long_one' (6704) panicked at crates\\lensweft-queue\\tests\\format5_r8_walreader.rs:300:5:
2026-12-23T00:20:06.0772555Z 68.3926 ms
2026-12-23T00:20:06.0775597Z test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 9.34s
2026-12-23T00:20:06.1879952Z ##[error]Process completed with exit code 1.
"""

# CI V2 Shadow 50996456218, job 157439178179 (no colour, another thread id and value).
WINDOWS_V2 = """2026-12-22T07:35:59.0717513Z      Running tests\\format5_r8_walreader.rs (target\\x86_64-pc-windows-msvc\\debug\\deps\\format5_r8_walreader-4d978e7d4b15d8ab.exe)
2026-12-22T07:36:08.9173907Z thread 'bounded_wait_catches_a_short_reader_and_no_wait_stays_fast_under_a_long_one' (1928) panicked at crates\\lensweft-queue\\tests\\format5_r8_walreader.rs:300:5:
2026-12-22T07:36:08.9175328Z 100.9873 ms
"""

# Nightly 48767266585, job 149922077223 (cargo-deny advisory).
ADVISORY = """2026-12-11T10:52:01.0000000Z error[vulnerability]: example advisory
2026-12-11T10:52:01.0000000Z    \u251c ID: RUSTSEC-2026-0459
2026-12-11T10:52:01.0000000Z    \u251c Advisory: https://rustsec.org/advisories/RUSTSEC-2026-0459
2026-12-11T10:52:02.0000000Z ##[error]Process completed with exit code 1.
"""

# Nightly 49084750647, job 150987517921 (workflow configuration defect, no advisory).
CONFIG = """2026-12-13T08:00:52.0000000Z 2026-12-13 08:00:52 [ERROR] failed to fetch crates: error: patch location `/home/runner/work/lensweft/lensweft/studio/hero/herogpui-components-0.16.0` does not contain packages matching `herogpui-components`
2026-12-13T08:00:53.0000000Z ##[error]Process completed with exit code 1.
"""


def job(i, name, conclusion="failure", step="Run tests"):
    return {"id": i, "name": name, "conclusion": conclusion,
            "steps": [{"name": "Checkout", "conclusion": "success"},
                      {"name": step, "conclusion": conclusion}]}


class Attribution(unittest.TestCase):
    def test_same_test_failure_gets_one_fingerprint_across_workflows(self):
        logs = {1: WINDOWS_PROD, 2: WINDOWS_V2}
        rows = na.attribute([job(1, "windows / windows"), job(2, "queue / queue")], logs.__getitem__)
        self.assertEqual(len(rows), 2)
        want = ("test:format5_r8_walreader::bounded_wait_catches_a_short_reader_and_no_wait_"
                "stays_fast_under_a_long_one@crates/lensweft-queue/tests/format5_r8_walreader.rs:300")
        self.assertEqual({r["fingerprint"] for r in rows}, {want})
        self.assertEqual([r["message"] for r in rows], ["68.3926 ms", "100.9873 ms"])
        self.assertEqual(rows[0]["step"], "Run tests")

    def test_advisory_and_configuration_defect_are_told_apart(self):
        logs = {1: ADVISORY, 2: CONFIG}
        rows = na.attribute([job(1, "advisories / RustSec", step="Advisories"),
                             job(2, "advisories / RustSec", step="Advisories")], logs.__getitem__)
        self.assertEqual(rows[0]["fingerprint"], "advisory:RUSTSEC-2026-0459")
        self.assertEqual(rows[1]["kind"], "error")
        self.assertEqual(rows[1]["fingerprint"], "step:advisories / RustSec/Advisories")
        self.assertIn("patch location", rows[1]["message"])

    def test_successful_and_skipped_jobs_are_ignored(self):
        rows = na.attribute([job(1, "a", "success"), job(2, "b", "skipped")],
                            lambda _: self.fail("no log read for a passing job"))
        self.assertEqual(rows, [])
        self.assertIn("No failed job", na.markdown(rows))

    def test_unreadable_log_is_unavailable_not_an_error(self):
        def boom(_):
            raise OSError("403")
        rows = na.attribute([job(7, "windows / windows")], boom)
        self.assertEqual(rows[0]["kind"], "unavailable")
        self.assertEqual(rows[0]["fingerprint"], "step:windows / windows/Run tests")

    def test_log_without_a_known_marker_falls_back_to_the_step(self):
        rows = na.attribute([job(3, "studio / build", step="Build")], lambda _: "nothing useful\n")
        self.assertEqual(rows[0]["fingerprint"], "step:studio / build/Build")

    def test_markdown_escapes_table_separators(self):
        rows = [{"job": "j", "step": "s", "fingerprint": "f", "message": "a|b"}]
        self.assertIn("a\\|b", na.markdown(rows))


if __name__ == "__main__":
    unittest.main()
