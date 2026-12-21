#!/usr/bin/env python3
"""Conservative, deterministic CI impact plan (stdlib only).

Selection may widen, never silently narrow: unknown paths, unavailable history and policy
paths select every job ("full"). Invalid rules or a revision mismatch fail closed (non-zero).
Paths are data: parsed from NUL-delimited git output, never passed to a shell.
Exit codes: 0 plan written, 2 invalid policy, 3 revision/identity mismatch.
"""
import argparse, hashlib, json, os, re, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

SCHEMA = 1
STUDIO_JOBS = {"reference", "windows", "fixture", "studio"}
ZERO = "0" * 40
SHA = re.compile(r"^[0-9a-f]{40}$")

class RulesError(Exception): pass
class IdentityError(Exception): pass

def load_rules(path):
    with open(path, "rb") as f: raw = f.read()
    try: r = json.loads(raw)
    except ValueError as e: raise RulesError(f"rules not JSON: {e}")
    def need(c, m):
        if not c: raise RulesError(m)
    need(isinstance(r, dict) and set(r) == {"schema_version", "policy_version", "jobs", "baseline", "legacy_checks", "docs_allowlist", "rules", "orchestration"}, "rules keys")
    need(r["schema_version"] == SCHEMA, "schema_version")
    jobs = r["jobs"]
    need(isinstance(jobs, list) and jobs and len(set(jobs)) == len(jobs) and all(isinstance(j, str) for j in jobs), "jobs")
    need(isinstance(r["baseline"], list) and set(r["baseline"]) <= set(jobs), "baseline")
    need(isinstance(r["legacy_checks"], dict) and set(r["legacy_checks"]) == set(jobs), "legacy_checks")
    for v in r["legacy_checks"].values():
        need(isinstance(v, dict) and set(v) == {"workflow", "check"} and all(isinstance(s, str) and s for s in v.values()), "legacy_checks entry")
    need(isinstance(r["docs_allowlist"], list) and all(isinstance(p, str) and p for p in r["docs_allowlist"]), "docs_allowlist")
    o = r["orchestration"]
    need(isinstance(o, dict) and o and all(isinstance(v, list) and v for v in o.values()), "orchestration")
    flat = [j for v in o.values() for j in v]
    need(sorted(flat) == sorted(jobs), "orchestration must map every job to exactly one caller job")
    ids = set()
    need(isinstance(r["rules"], list) and r["rules"], "rules")
    for x in r["rules"]:
        need(isinstance(x, dict) and set(x) in ({"id", "patterns", "jobs"}, {"id", "patterns", "full"}), "rule keys")
        need(isinstance(x["id"], str) and x["id"] not in ids, "rule id"); ids.add(x["id"])
        need(isinstance(x["patterns"], list) and x["patterns"] and all(isinstance(p, str) and p for p in x["patterns"]), "patterns")
        if "full" in x: need(x["full"] is True, "full must be true")
        else: need(isinstance(x["jobs"], list) and set(x["jobs"]) <= set(jobs), "rule jobs")
    r["_sha256"] = hashlib.sha256(raw).hexdigest()
    return r

def glob_re(p):
    out, i = "", 0
    while i < len(p):
        if p.startswith("**", i): out += ".*"; i += 2
        elif p[i] == "*": out += "[^/]*"; i += 1
        elif p[i] == "?": out += "[^/]"; i += 1
        else: out += re.escape(p[i]); i += 1
    return re.compile("^" + out + "$", re.S)

def normalize(path):
    """Return a safe repo-relative path, or None (treated as unknown => full)."""
    if not path or path.startswith("/") or "\\" in path or any(ord(c) < 32 or ord(c) == 127 for c in path): return None
    parts = path.split("/")
    if any(p in ("", ".", "..") for p in parts): return None
    return path

def classify(paths, rules):
    """paths: iterable of repo paths (old and new for renames). Returns (jobs, mode, reasons, unknown)."""
    allow = [glob_re(p) for p in rules["docs_allowlist"]]
    comp = [(x, [glob_re(p) for p in x["patterns"]]) for x in rules["rules"]]
    jobs, reasons, unknown, full = set(rules["baseline"]), set(), 0, False
    for raw in paths:
        p = normalize(raw)
        if p is None: unknown += 1; continue
        hit = False
        for x, pats in comp:
            if any(r.match(p) for r in pats):
                hit = True; reasons.add(x["id"])
                if x.get("full"): full = True
                else: jobs |= set(x["jobs"])
        if not hit:
            if any(r.match(p) for r in allow): reasons.add("docs-allowlist")
            else: unknown += 1
    if unknown: reasons.add(f"unknown-paths:{unknown}")
    if full or unknown: jobs, mode = set(rules["jobs"]), "full"
    else: mode = "targeted"
    return sorted(jobs), mode, sorted(reasons), unknown

def git(*a, cwd=None, check=True):
    return subprocess.run(["git", *a], cwd=cwd, check=check, capture_output=True).stdout

def changed_paths(base, tested, cwd):
    """Old and new path of every changed entry (renames/copies/deletes included); None if unavailable."""
    if not base or not SHA.match(base) or base == ZERO: return None
    try:
        out = git("diff", "--name-status", "-z", "-M", "-C", "--no-ext-diff", f"{base}..{tested}", cwd=cwd)
    except subprocess.CalledProcessError:
        return None
    tok, paths, i = out.split(b"\0"), [], 0
    if tok and tok[-1] == b"": tok.pop()
    while i < len(tok):
        st = tok[i].decode("utf-8", "replace"); i += 1
        n = 2 if st[:1] in "RC" else 1
        if i + n > len(tok): return None
        paths += [t.decode("utf-8", "surrogateescape") for t in tok[i:i + n]]; i += n
    return paths

def studio_cutover_enabled(event):
    return (event == "pull_request" and os.environ.get("BASE_REF") == "main"
            and os.environ.get("CI_STUDIO_ONLY_CUTOVER") == "true")


def build_plan(rules, event, expected_sha, base, pr_head, cwd=".", *, studio_cutover=False):
    head = git("rev-parse", "HEAD", cwd=cwd).decode().strip()
    tree = git("rev-parse", "HEAD^{tree}", cwd=cwd).decode().strip()
    if not SHA.match(expected_sha or "") or head != expected_sha:
        raise IdentityError(f"HEAD {head} != expected {expected_sha}")
    parents = git("rev-list", "--parents", "-n", "1", "HEAD", cwd=cwd).decode().split()[1:]
    diff_base = base
    if event == "pull_request":
        if len(parents) == 2:
            if pr_head and parents[1] != pr_head: raise IdentityError(f"merge parent {parents[1]} != PR head {pr_head}")
            diff_base = parents[0]
        elif pr_head and head != pr_head:
            raise IdentityError("PR event but HEAD is neither merge of nor equal to PR head")
        elif not base: diff_base = None
    paths = changed_paths(diff_base, head, cwd)
    if paths is None:
        jobs, mode, reasons, unknown, n = sorted(rules["jobs"]), "full", ["diff-unavailable"], 0, 0
    else:
        jobs, mode, reasons, unknown = classify(paths, rules); n = len(paths)
    if studio_cutover and event == "pull_request":
        # Only V2's strict Studio inventory may select the short Windows lane.
        # Its own call to build_plan uses the default, unmodified legacy policy.
        eligible = False
        if mode == "targeted" and set(jobs) == STUDIO_JOBS:
            try:
                from v2 import policy
                eligible = policy.studio_only_plan(event, head, base, pr_head, cwd) is not None
            except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.SubprocessError):
                pass
        if eligible:
            mode, reasons = "studio-only", sorted(set(reasons) | {"strict-studio-only"})
        else:
            jobs, mode = sorted(rules["jobs"]), "full"
            reasons = sorted(set(reasons) | {"studio-cutover-full-fallback"})
    return {"schema_version": SCHEMA, "policy_version": rules["policy_version"], "policy_sha256": rules["_sha256"],
            "event": event, "base": diff_base or "", "pr_head": pr_head or "", "tested_commit": head, "tested_tree": tree,
            "mode": mode, "jobs": jobs, "reasons": reasons, "unknown_count": unknown, "changed_count": n}

def main(argv=None):
    a = argparse.ArgumentParser()
    a.add_argument("--rules", default="ci/impact_rules.json"); a.add_argument("--event", required=True)
    a.add_argument("--expected-sha", required=True); a.add_argument("--base", default=""); a.add_argument("--pr-head", default="")
    a.add_argument("--out", required=True); a.add_argument("--github-output", default="")
    a = a.parse_args(argv)
    try:
        rules = load_rules(a.rules)
        plan = build_plan(rules, a.event, a.expected_sha, a.base, a.pr_head,
                          studio_cutover=studio_cutover_enabled(a.event))
    except RulesError as e: print(f"::error::invalid impact policy: {e}"); return 2
    except IdentityError as e: print(f"::error::revision mismatch: {e}"); return 3
    text = json.dumps(plan, sort_keys=True, separators=(",", ":"))
    open(a.out, "w").write(text + "\n")
    if a.github_output:
        with open(a.github_output, "a") as f: f.write(f"plan={text}\n")
    print(json.dumps(plan, sort_keys=True, indent=1)); return 0

if __name__ == "__main__": sys.exit(main())
