#!/usr/bin/env python3
"""Fail-closed evaluation for the shadow Required CI Gate (stdlib only).

Own required jobs must have result == "success"; skipped, cancelled, failure, timed-out or
missing results all fail. The plan must be well-formed, internally consistent, bound to the
tested commit and to the policy file in this checkout. Jobs of legacy workflows that the plan
lists are reported as expected-but-not-evaluated: shadow mode does not aggregate them.
"""
import hashlib, json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import impact

PLAN_KEYS = {"schema_version", "policy_version", "policy_sha256", "event", "base", "pr_head", "tested_commit",
             "tested_tree", "mode", "jobs", "reasons", "unknown_count", "changed_count"}

def evaluate(plan_text, needs, github_sha, rules, own_required, recomputed, orchestrate=False, base_tip=None):
    """Return (ok, problems, plan_or_None). `recomputed` is the plan rebuilt from this job's own checkout
    and event context (None if that failed); any difference from the delivered plan fails the gate."""
    bad = []
    try: plan = json.loads(plan_text)
    except (TypeError, ValueError): return False, ["plan missing or not JSON"], None
    if not isinstance(plan, dict) or set(plan) != PLAN_KEYS: return False, ["plan keys malformed"], None
    if plan["schema_version"] != impact.SCHEMA: bad.append("plan schema_version")
    jobs = plan["jobs"]
    if not (isinstance(jobs, list) and all(isinstance(j, str) for j in jobs)) or len(set(jobs)) != len(jobs): bad.append("plan jobs malformed")
    else:
        if not set(jobs) <= set(rules["jobs"]): bad.append("plan names a job outside the closed set")
        if not set(rules["baseline"]) <= set(jobs): bad.append("plan omits baseline jobs")
        if plan["mode"] == "full" and set(jobs) != set(rules["jobs"]): bad.append("full plan does not select every job")
    if plan["mode"] not in ("targeted", "full", "studio-only"): bad.append("plan mode")
    if plan["mode"] == "studio-only" and (
        plan["event"] != "pull_request" or not isinstance(jobs, list)
        or not all(isinstance(job, str) for job in jobs) or set(jobs) != impact.STUDIO_JOBS
        or not isinstance(plan["changed_count"], int) or plan["changed_count"] <= 0
    ): bad.append("invalid studio-only plan")
    if plan["mode"] in ("targeted", "studio-only") and (plan["unknown_count"] != 0 or "diff-unavailable" in plan["reasons"]): bad.append("targeted plan with unknown paths")
    if plan["policy_sha256"] != rules["_sha256"]: bad.append("plan policy hash differs from this checkout")
    if plan["tested_commit"] != github_sha: bad.append("plan tested commit differs from run commit")
    if recomputed is None: bad.append("plan could not be recomputed from this checkout")
    elif recomputed != plan: bad.append("plan differs from independent recomputation: " + ", ".join(sorted(k for k in PLAN_KEYS if recomputed.get(k) != plan.get(k))))
    if not isinstance(needs, dict): return False, bad + ["needs malformed"], plan
    for j in own_required:
        r = needs.get(j, {}).get("result") if isinstance(needs.get(j), dict) else None
        if r != "success": bad.append(f"required job {j}: {r or 'missing'}")
    if orchestrate:
        # Authoritative mode: every caller job of the plan's closed set must have really run and succeeded;
        # callers the plan does not select must be skipped (N/A). Anything else (failure, cancelled, missing, unexpected run) fails.
        for caller, members in rules["orchestration"].items():
            r = needs.get(caller, {}).get("result") if isinstance(needs.get(caller), dict) else None
            if any(m in jobs for m in members):
                if r != "success": bad.append(f"selected job {caller}: {r or 'missing'}")
            elif r != "skipped": bad.append(f"unselected job {caller} should be skipped: {r or 'missing'}")
        if plan["event"] == "pull_request":
            if not base_tip: bad.append("base branch tip unavailable for the stale-base check")
            elif plan["base"] != base_tip: bad.append(f"stale merge base: tested against {plan['base']}, base branch is now {base_tip}; re-run on the current base")
    return not bad, bad, plan

def main():
    rules = impact.load_rules(os.environ.get("RULES", "ci/impact_rules.json"))
    try: needs = json.loads(os.environ.get("NEEDS", ""))
    except ValueError: needs = None
    try:
        recomputed = impact.build_plan(rules, os.environ.get("EVENT", ""), os.environ.get("GITHUB_SHA", ""),
                                       os.environ.get("BASE", ""), os.environ.get("PR_HEAD", ""),
                                       studio_cutover=impact.studio_cutover_enabled(os.environ.get("EVENT", "")))
    except impact.IdentityError: recomputed = None
    orchestrate = os.environ.get("ORCHESTRATE") == "true"
    base_tip = None
    if orchestrate and os.environ.get("BASE_REF"):
        import subprocess
        r = subprocess.run(["git", "ls-remote", "--exit-code", "origin", f"refs/heads/{os.environ['BASE_REF']}"], capture_output=True, text=True)
        fields = r.stdout.split()
        if r.returncode == 0 and len(fields) == 2 and fields[1] == f"refs/heads/{os.environ['BASE_REF']}":
            base_tip = fields[0]
    own = ["plan", "selftest"]
    ok, bad, plan = evaluate(os.environ.get("PLAN", ""), needs, os.environ.get("GITHUB_SHA", ""), rules, own, recomputed, orchestrate, base_tip)
    mode = "ORCHESTRATED: evaluates the called workflows" if orchestrate else "SHADOW MODE: not a required check; legacy checks remain authoritative"
    lines = [f"### Required CI Gate ({mode})",
             f"- verdict: **{'PASS' if ok else 'FAIL'}**"]
    if plan: lines += [f"- tested commit / tree: {plan['tested_commit']} / {plan['tested_tree']}",
                       f"- plan: {plan['mode']}, {plan['changed_count']} changed, {plan['unknown_count']} unknown; reasons: {', '.join(plan['reasons']) or 'none'}",
                       f"- jobs the plan selects: {', '.join(plan['jobs'])}" + ("" if orchestrate else " (NOT evaluated in shadow)")]
    lines += [f"- problem: {b}" for b in bad]
    text = "\n".join(lines); print(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f: f.write(text + "\n")
    return 0 if ok else 1

if __name__ == "__main__": sys.exit(main())
