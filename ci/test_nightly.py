"""Exercise the nightly audit shell offline with synthetic command outcomes."""

import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[1]


# Missing and invalid archives reach the real checksum gate.
STUBS = """
curl() {
    case "$FAIL" in
        download) return 22 ;;
        missing) return 0 ;;
        *) echo invalid > "${!#}" ;;
    esac
}
python3() {
    if [ "$2" = studio/kit/prepare.py ]; then
        echo kit >> "$RUNNER_TEMP/calls"
        [ "$FAIL" != kit ]
        return
    fi
    echo prepare >> "$RUNNER_TEMP/calls"
    case "$FAIL" in
        missing|bad) command python3 "$@" ;;
        prepare) return 1 ;;
    esac
}
cargo-deny() {
    echo "${PWD##*/} $*" >> "$RUNNER_TEMP/calls"
    [ "$FAIL" != "${PWD##*/}" ] || return 7
}
git() {
    if [ "$1" = diff ]; then
        [ "$FAIL" != lock ]
    else
        [ "$FAIL" != db ] || return 1
        echo revision
    fi
}
"""


class NightlyAudit(unittest.TestCase):
    def audit(self, failure):
        workflow = (ROOT / ".github/workflows/nightly.yml").read_text()
        step = workflow.split("- name: Advisories, root workspace and Studio workspace\n", 1)[1]
        script = textwrap.dedent(step.split("run: |\n", 1)[1].split("\n  summary:", 1)[0])
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "root"
            (root / "studio/hero").mkdir(parents=True)
            (root / "advisory-dbs/advisory-db-test").mkdir(parents=True)
            (root / "studio/hero/prepare.py").write_bytes((ROOT / "studio/hero/prepare.py").read_bytes())
            summary = root / "summary"
            env = dict(os.environ, FAIL=failure, RUNNER_TEMP=str(root), CARGO_HOME=str(root),
                       GITHUB_STEP_SUMMARY=str(summary))
            result = subprocess.run(["bash", "-e", "-c", STUBS + script], cwd=root, env=env,
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, int(bool(failure)), result.stderr)
            if failure == "missing":
                self.assertIn("FileNotFoundError", result.stderr)
            if failure == "bad":
                self.assertIn("Wrong HeroGPUI archive checksum", result.stderr)
            calls = (root / "calls").read_text().splitlines()
            expected = [f"{root.name} --locked check advisories"]
            if failure != "download":
                expected.append("prepare")
            blocked = failure in ("download", "missing", "bad", "prepare")
            if not blocked:
                expected.append("kit")
                blocked = failure == "kit"
            if not blocked:
                expected.append("studio --locked check advisories")
            self.assertEqual(calls, expected)
            self.assertIn("./Cargo.toml: " + ("FAIL" if failure == root.name else "PASS"), summary.read_text())
            studio = "BLOCKED" if blocked else "FAIL" if failure == "studio" else "PASS"
            self.assertIn("studio/Cargo.toml: " + studio, summary.read_text())

    def test_outcomes(self):
        for failure in ("", "download", "missing", "bad", "prepare", "kit", "root", "studio", "db", "lock"):
            with self.subTest(failure=failure):
                self.audit(failure)
