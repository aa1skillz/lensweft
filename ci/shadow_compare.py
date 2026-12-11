#!/usr/bin/env python3
"""Compare a shadow plan with the legacy checks that actually ran for the expected revision.

Usage: shadow_compare.py <plan.json> <check-runs.json> <workflow-runs.json> --repo owner/name
  check-runs:     gh api repos/OWNER/REPO/commits/<head>/check-runs --paginate
  workflow-runs:  gh api "repos/OWNER/REPO/actions/runs?head_sha=<head>&per_page=100" --paginate
Evidence is bound to the revision (PR head for pull_request, tested commit for push), repository,
event, the github-actions app, the legacy workflow file and the exact check name. Any evidence for a
different head SHA, repository or event is rejected (FAIL), never silently ignored. A selected job
whose newest legacy attempt is not `success` FAILS; a legacy check that ran for an unselected job
(plan narrower than legacy) FAILS; a missing baseline job FAILS. Plan wider than legacy is WIDENED.
Offline, stdlib only.
"""
import json, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import impact, verify_gate

RUN_ID = re.compile(r"/actions/runs/(\d+)(?:/|$)")

def expected_head(plan): return plan["pr_head"] if plan["event"] == "pull_request" else plan["tested_commit"]

def compare(plan, check_runs, workflow_runs, rules, repo):
    """Return (bad_count, rows, binding_problems)."""
    binding = []
    if not isinstance(plan, dict) or set(plan) != verify_gate.PLAN_KEYS: return 1, [], ["plan keys malformed"]
    if plan["policy_sha256"] != rules["_sha256"]: binding.append("plan policy hash differs from rules")
    head = expected_head(plan)
    if not impact.SHA.match(head or ""): binding.append("no expected head SHA in plan")
    runs = {}
    for w in workflow_runs.get("workflow_runs", []):
        if w.get("head_sha") != head: binding.append(f"workflow run {w.get('id')} is for a different head"); continue
        if (w.get("repository") or {}).get("full_name") != repo: binding.append(f"workflow run {w.get('id')} is for a different repository"); continue
        if w.get("event") != plan["event"]: binding.append(f"workflow run {w.get('id')} has event {w.get('event')}, expected {plan['event']}"); continue
        runs[w["id"]] = w
    latest = {}
    for c in check_runs.get("check_runs", []):
        if c.get("head_sha") != head: binding.append(f"check run {c.get('id')} is for a different head"); continue
        if (c.get("app") or {}).get("slug") != "github-actions": continue  # other apps are never legacy-workflow evidence
        m = RUN_ID.search(c.get("details_url") or "")
        w = runs.get(int(m.group(1))) if m else None
        if w is None: continue  # not one of this repo/event/head's workflow runs: cannot be attributed, never counted as evidence
        key = (os.path.basename(w.get("path", "").split("@")[0]), c["name"])
        if key not in latest or c["id"] > latest[key]["id"]: latest[key] = c  # newest attempt decides
    rows, bad = [], 0
    for job in rules["jobs"]:
        spec = rules["legacy_checks"][job]
        c = latest.get((spec["workflow"], spec["check"])); sel = job in plan["jobs"]
        legacy = None if c is None else (c.get("conclusion") if c.get("status") == "completed" else c.get("status")) or "unknown"
        if legacy and not sel: v = "FAIL narrower-than-legacy"; bad += 1
        elif not legacy and job in rules["baseline"]: v = "FAIL baseline-job-missing"; bad += 1
        elif not legacy and sel: v = "WIDENED (plan selects, legacy did not run)"
        elif legacy and sel and legacy != "success": v = f"FAIL selected-job-not-success ({legacy})"; bad += 1
        elif legacy and sel: v = "MATCH (legacy: success)"
        else: v = "MATCH (neither)"
        rows.append((job, sel, legacy, v))
    return bad + len(binding), rows, binding

def load_pages(path, key):
    """Accept one JSON object or the concatenated pages `gh api --paginate` emits."""
    with open(path) as f: text = f.read()
    dec, i, items = json.JSONDecoder(), 0, []
    while i < len(text):
        while i < len(text) and text[i].isspace(): i += 1
        if i >= len(text): break
        obj, i = dec.raw_decode(text, i); items += obj.get(key, [])
    return {key: items}

if __name__ == "__main__":
    args = sys.argv[1:]
    if len(args) != 5 or args[3] != "--repo": print(__doc__); sys.exit(2)
    rules = impact.load_rules(os.environ.get("RULES", "ci/impact_rules.json"))
    with open(args[0]) as f: plan = json.load(f)
    bad, rows, binding = compare(plan, load_pages(args[1], "check_runs"), load_pages(args[2], "workflow_runs"), rules, args[4])
    for r in rows: print(f"{r[0]:11} plan={str(r[1]):5} legacy={str(r[2]):10} {r[3]}")
    for b in binding: print("BINDING FAIL:", b)
    print("RESULT", "FAIL" if bad else "PASS"); sys.exit(1 if bad else 0)
