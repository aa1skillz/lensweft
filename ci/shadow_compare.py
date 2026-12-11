#!/usr/bin/env python3
"""Compare a shadow plan with the legacy checks that actually ran for the PR head.

Usage: shadow_compare.py <plan.json> <check-runs.json>   (check-runs: `gh api .../commits/<sha>/check-runs`)
FAIL if a legacy check ran that the plan did not select (plan narrower than legacy) or a baseline
job did not run. Plan wider than legacy is reported as WIDENED (allowed). Offline, stdlib only.
"""
import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import impact

def compare(plan, check_runs, rules):
    latest = {}
    for c in check_runs.get("check_runs", []):  # a rerun on the same SHA adds a newer id; the newest attempt decides
        if c["name"] not in latest or c.get("id", 0) > latest[c["name"]].get("id", 0): latest[c["name"]] = c
    ran = {n: (c.get("conclusion") if c.get("status") == "completed" else c.get("status") or "unknown") or "unknown" for n, c in latest.items()}
    rows, bad = [], 0
    for job in rules["jobs"]:
        legacy = ran.get(rules["legacy_checks"][job]); sel = job in plan["jobs"]
        if legacy and not sel: v = "FAIL narrower-than-legacy"; bad += 1
        elif not legacy and job in rules["baseline"]: v = "FAIL baseline-job-missing"; bad += 1
        elif not legacy and sel: v = "WIDENED (plan selects, legacy did not run)"
        elif legacy and sel and legacy != "success": v = f"FAIL selected-job-not-success ({legacy})"; bad += 1
        elif legacy and sel: v = "MATCH (legacy: success)"
        else: v = "MATCH (neither)"
        rows.append((job, sel, legacy, v))
    return bad, rows

def load_pages(path):
    """Accept one JSON object or the concatenated pages `gh api --paginate` emits."""
    text, dec, i, runs = open(path).read(), json.JSONDecoder(), 0, []
    while i < len(text):
        while i < len(text) and text[i].isspace(): i += 1
        if i >= len(text): break
        obj, i = dec.raw_decode(text, i); runs += obj.get("check_runs", [])
    return {"check_runs": runs}

if __name__ == "__main__":
    rules = impact.load_rules(os.environ.get("RULES", "ci/impact_rules.json"))
    plan, runs = json.load(open(sys.argv[1])), load_pages(sys.argv[2])
    bad, rows = compare(plan, runs, rules)
    for r in rows: print(f"{r[0]:11} plan={str(r[1]):5} legacy={str(r[2]):10} {r[3]}")
    print("RESULT", "FAIL" if bad else "PASS"); sys.exit(1 if bad else 0)
