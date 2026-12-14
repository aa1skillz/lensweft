"""Independent CLI oracle: exhaustively choose a nearest reachable branch assignment."""
import itertools
import json
import subprocess
import sys
from pathlib import Path


def log(name):
    return {
        "kind": "action", "id": name, "action": "system.log", "version": 1,
        "inputs": {"message": {"kind": "literal", "value": {"type": "Text", "value": "private"}}},
        "outputs": {},
    }


def branch(name, value, yes, no):
    return {
        "kind": "if", "id": name,
        "condition": {"kind": "literal", "value": {"type": "Boolean", "value": value}},
        "then": [yes], "else": [no],
    }


def draft(outer, yes, no):
    left = branch("left", yes, log("a"), log("b"))
    right = branch("right", no, log("c"), log("d"))
    return json.dumps({
        "schema_version": 1, "workflow_id": "demo", "name": "private", "revision": 7,
        "variables": [], "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": [branch("outer", outer, left, right), log("tail")],
    }).encode()


def trace(assignment):
    outer, yes, no = assignment
    visited = [1, 2, 3 if yes else 4, 8] if outer else [1, 5, 6 if no else 7, 8]
    choices = dict(zip((1, 2, 5), assignment))
    return [[i, ("then" if choices[i] else "else") if i in choices else "masked-log"]
            for i in visited]


def check(binary):
    assignments = list(itertools.product((False, True), repeat=3))
    for original, target in itertools.product(assignments, range(1, 9)):
        best = min(
            (a for a in assignments if target in dict(trace(a))),
            key=lambda a: sum(x != y for x, y in zip(original, a)),
        )
        # Exactly one minimum: don't change any unrelated condition.
        settings = [[i, "then" if y else "else"] for i, x, y in zip((1, 2, 5), original, best) if x != y]
        before, after = set(dict(trace(original))), set(dict(trace(best)))
        expected = {
            "grants": False, "mode": "simulation", "revision": "7",
            "trace": trace(original), "inactive": sorted(set(range(1, 9)) - before),
            "what_if": {"target": target, "set": settings, "trace": trace(best),
                        "added": sorted(after - before), "removed": sorted(before - after)},
        }
        run = subprocess.run([binary, "--reach", str(target)], input=draft(*original),
                             capture_output=True, check=True, timeout=5)
        if run.stderr or json.loads(run.stdout) != expected:
            raise SystemExit(f"unexpected report: {original}, target {target}")

    for args in (["--reach", "0"], ["--reach", "-1"], ["--reach", "9"], ["--reach"],
                 ["--reach", "2", "extra"], ["--file", "private"], ["private"], ["--reach", str(2**64)]):
        run = subprocess.run([binary, *args], input=draft(False, False, False),
                             capture_output=True, timeout=5)
        if run.returncode == 0 or run.stdout or not run.stderr or b"private" in run.stderr:
            raise SystemExit(f"expected refusal: {args}")
    print("PASS: 64 branch comparisons and 8 CLI refusals")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: verify.py PATH_TO_DRAFT_PREVIEW")
    check(Path(sys.argv[1]).resolve(strict=True))
