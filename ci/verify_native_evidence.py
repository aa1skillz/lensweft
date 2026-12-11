#!/usr/bin/env python3
"""Aggregate completeness check for the split native UIA hosted proof (stdlib only).

Usage: verify_native_evidence.py <evidence_dir>... --expected-commit <sha> [--manifest-sha256 <hex>]
Each <evidence_dir> is one downloaded evidence artifact (build diagnostics, stop, recovery). Every dir must carry the
expected BUILD_COMMIT and, when given, a SHA256SUMS whose digest equals the producer's trusted manifest digest; the
union (no conflicting file names) is then checked for completeness. Requires the exact scenario
families and repetition counts of the original single-job workflow (500 stop cases = 5 families x 100,
varied amounts, recovery 1/100/1000) with a PASS line in each log; it checks completeness, it does not
replace the lab's own verdicts. Exit codes of the suites are checked by the workflow gate separately.
"""
import argparse, hashlib, json, os, re, shutil, sys, tempfile

FAMILIES = ("after-flush", "before-dispatch", "before-write", "blocked-worker", "worker-loss")

def check(d, expected_commit):
    bad, names = [], set(os.listdir(d))
    def text(n):
        try:
            with open(os.path.join(d, n), encoding="utf-8", errors="replace") as f: return f.read()
        except OSError: bad.append(f"missing {n}"); return ""
    c = text("BUILD_COMMIT").strip().lower()
    if c != expected_commit: bad.append(f"BUILD_COMMIT {c!r} != expected")
    for fam in FAMILIES:
        got = sorted(n for n in names if re.fullmatch(rf"stop-{fam}-\d{{3}}-1\.json", n))
        want = [f"stop-{fam}-{i:03d}-1.json" for i in range(1, 101)]
        if got != want: bad.append(f"stop family {fam}: {len(got)} case files, expected exactly 001..100")
    if "stop-suite.json" not in names: bad.append("missing stop-suite.json")
    if not re.search(r"^PASS hosted Windows emergency-stop repeats=100\s*$", text("emergency-stop.log"), re.M): bad.append("emergency-stop.log lacks PASS repeats=100")
    for n in (1, 100, 1000):
        t = text(f"count-{n}.log")
        if not re.search(rf"^PASS hosted Windows native UIA recovery count={n}\s*$", t, re.M): bad.append(f"count-{n}.log lacks PASS")
        sums = [json.loads(l) for l in t.splitlines() if l.startswith('{"intents"')]
        if not sums or any(s.get("intents") != n or s.get("rows") != n or s.get("verified") != n or s.get("duplicates") != 0 or s.get("unexpected_rows") != 0 for s in sums):
            bad.append(f"count-{n}.log reconciliation summary missing or not exact")
        if f"after-flush-{n}.json" not in names: bad.append(f"missing after-flush-{n}.json")
    if not re.search(r"^PASS hosted Windows native UIA recovery count=\d+\s*$", text("varied-amounts.log"), re.M): bad.append("varied-amounts.log lacks PASS")
    if not any(re.fullmatch(r"varied-amounts-\d+\.json", n) for n in names): bad.append("missing varied-amounts json")
    if "diagnostic-regressions.log" not in names: bad.append("missing diagnostic-regressions.log")
    return bad

def check_dirs(dirs, expected_commit, manifest_sha256=None):
    bad, seen = [], {}
    with tempfile.TemporaryDirectory() as union:
        for d in dirs:
            for n in sorted(os.listdir(d)):
                src = os.path.join(d, n)
                if not os.path.isfile(src) or os.path.islink(src): bad.append(f"{d}: non-regular entry {n}"); continue
                if n in ("BUILD_COMMIT", "SHA256SUMS"):
                    with open(src, "rb") as f: data = f.read()
                    if n == "BUILD_COMMIT" and data.decode("ascii", "replace").strip().lower() != expected_commit: bad.append(f"{d}: BUILD_COMMIT mismatch")
                    if n == "SHA256SUMS" and manifest_sha256 and hashlib.sha256(data).hexdigest() != manifest_sha256: bad.append(f"{d}: SHA256SUMS differs from producer digest")
                    if n == "SHA256SUMS": continue
                if n in seen and n != "BUILD_COMMIT": bad.append(f"file {n} present in both {seen[n]} and {d}"); continue
                seen[n] = d; shutil.copyfile(src, os.path.join(union, n))
            for n in ("BUILD_COMMIT", "SHA256SUMS"):
                if not os.path.isfile(os.path.join(d, n)): bad.append(f"{d}: missing {n}")
        bad += check(union, expected_commit)
    return bad

if __name__ == "__main__":
    a = argparse.ArgumentParser(); a.add_argument("dirs", nargs="+"); a.add_argument("--expected-commit", required=True)
    a.add_argument("--manifest-sha256", default=""); a = a.parse_args()
    bad = check_dirs(a.dirs, a.expected_commit, a.manifest_sha256 or None)
    for b in bad: print(f"::error::native evidence incomplete: {b}")
    print("native evidence complete" if not bad else f"{len(bad)} problem(s)"); sys.exit(1 if bad else 0)
