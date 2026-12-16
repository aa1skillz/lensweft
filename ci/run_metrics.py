#!/usr/bin/env python3
"""Offline timing and cache metrics for public GitHub Actions runs, with a SHA-256 manifest (stdlib only).

Evidence tool, never a gate: nothing in CI calls it and no check depends on it. The jobs API needs `actions: read`,
which the workflows deliberately do not hold, so an operator fetches public data with their own token and runs this:

    gh api repos/OWNER/REPO/actions/runs/RUN/jobs --paginate > RUNDIR/jobs.json          # required
    gh run view RUN --repo OWNER/REPO --log > RUNDIR/log.txt                              # optional: cache and compile counts
    python3 -I ci/run_metrics.py collect RUNDIR... --out OUT      # RUNDIR's name is the run id
    python3 -I ci/run_metrics.py verify OUT

`collect` copies the raw inputs to OUT/raw/<run>/, writes OUT/metrics.json (derived values only, no log text) and
OUT/SHA256SUMS over every other file. Inputs that look like credentials are refused. `verify` fails on any
mismatch, missing, extra or unsafe manifest entry. Queue time is created_at -> started_at of a job (after its
dependencies finished); job time is started_at -> completed_at. The critical chain is inferred from timestamps.
Exit codes: 0 ok, 1 verification failed, 2 bad input.
"""
import argparse
import hashlib
import json
import os
import re
import statistics
import sys
from datetime import datetime

SCHEMA = 1
ANSI = re.compile(r"(?:\x1b|\^\[)\[[0-9;]*m")  # real escapes, and the caret form PowerShell steps leave in the log text
SECRET = re.compile(r"gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|-----BEGIN [A-Z ]*PRIVATE KEY|AKIA[0-9A-Z]{16}|(?i:bearer\s+[A-Za-z0-9._~+/=-]{20,})")
RUN_ID = re.compile(r"^[0-9]{1,20}$")
MAX_INPUT = 64 * 1024 * 1024
CHAIN_SLACK_S = 5
LONG_STEP_S = 10

class BadInput(Exception): pass

def ts(s):
    try: return datetime.fromisoformat(s)
    except (AttributeError, ValueError): raise BadInput(f"bad timestamp {s!r}")

def read_checked(path):
    try:
        if os.path.getsize(path) > MAX_INPUT: raise BadInput(f"{path}: input too large")
        with open(path, "rb") as f: raw = f.read()
    except OSError as e: raise BadInput(f"{path}: {e}")
    if SECRET.search(raw.decode("utf-8", "replace")): raise BadInput(f"{path}: contains credential-like text; refusing to copy or derive from it")
    return raw

def load_jobs(raw, path):
    """`gh api --paginate` may emit several concatenated JSON documents; merge their `jobs` arrays."""
    text, dec, i, jobs = raw.decode("utf-8"), json.JSONDecoder(), 0, []
    try:
        while True:
            while i < len(text) and text[i].isspace(): i += 1
            if i >= len(text): break
            doc, i = dec.raw_decode(text, i)
            if not isinstance(doc, dict) or not isinstance(doc.get("jobs"), list): raise BadInput(f"{path}: not a jobs document")
            jobs += doc["jobs"]
    except (ValueError, UnicodeDecodeError) as e: raise BadInput(f"{path}: not JSON ({e})")
    if not jobs: raise BadInput(f"{path}: no jobs")
    return jobs

def job_record(j, t0):
    for k in ("name", "created_at", "started_at", "completed_at"):
        if not isinstance(j.get(k), str) or not j[k]: raise BadInput(f"job lacks {k} (run unfinished?)")
    c, s, e = ts(j["created_at"]), ts(j["started_at"]), ts(j["completed_at"])
    steps = []
    for st in j.get("steps") or []:
        try:
            d = (ts(st["completed_at"]) - ts(st["started_at"])).total_seconds()
        except (KeyError, TypeError, BadInput): continue
        if d >= LONG_STEP_S: steps.append({"name": str(st.get("name", ""))[:80], "seconds": round(d)})
    return {"name": j["name"][:120], "conclusion": j.get("conclusion"), "queue_s": round((s - c).total_seconds()),
            "run_s": round((e - s).total_seconds()), "created_offset_s": round((c - t0).total_seconds()),
            "end_offset_s": round((e - t0).total_seconds()), "long_steps": steps, "_c": c, "_e": e}

def critical_chain(recs):
    """Walk back from the last job to finish: a job's predecessor is the latest job that completed no later than
    its created_at (when its `needs` were satisfied) and within the slack. Inferred from timestamps, not authoritative."""
    cur, chain = max(recs, key=lambda r: r["_e"]), []
    while cur is not None:
        chain.append(cur["name"])
        prev = [r for r in recs if r is not cur and r["_e"] <= cur["_c"] and (cur["_c"] - r["_e"]).total_seconds() <= CHAIN_SLACK_S]
        cur = max(prev, key=lambda r: r["_e"]) if prev else None
    return list(reversed(chain))

def parse_log(raw):
    """Per job: cache lines and the number of crates each `Run cargo ...` group compiled. Derived values only."""
    jobs = {}
    for line in ANSI.sub("", raw.decode("utf-8", "replace")).splitlines():
        parts = line.split("\t", 2)
        if len(parts) != 3: continue
        job, text = parts[0], parts[2].split(" ", 1)[-1]
        info = jobs.setdefault(job, {"cache": [], "compiled": [], "_cur": None})
        m = re.match(r"##\[group\]Run (cargo [^\r\n]{0,60})", text)
        if m: info["_cur"] = {"command": m.group(1).strip(), "crates": 0}; info["compiled"].append(info["_cur"]); continue
        if text.startswith("##[group]"): info["_cur"] = None  # another step began; its Compiling lines are not cargo's
        if info["_cur"] is not None and re.match(r"\s*Compiling \S+ v\S+", text): info["_cur"]["crates"] += 1
        m = re.match(r"Cache hit for: (\S+)", text)
        if m: info["cache"].append({"event": "exact-hit", "key": m.group(1)}); continue
        m = re.match(r'Restored from cache key "(\S+)" full match: (true|false)', text)
        if m: info["cache"].append({"event": "exact-hit" if m.group(2) == "true" else "partial-restore", "key": m.group(1)}); continue
        if text.startswith("No cache found"): info["cache"].append({"event": "miss"}); continue
        m = re.match(r"Cache Size: ~(\d+) MB", text)
        if m and info["cache"]: info["cache"][-1]["size_mb"] = int(m.group(1))
    out = {}
    for job, info in jobs.items():
        seen, cache = set(), []
        for c in info["cache"]:  # rust-cache logs both a hit line and a restored line for one restore
            k = (c.get("key"), c["event"])
            if k not in seen or "key" not in c: cache.append(c); seen.add(k)
        compiled = [c for c in info["compiled"] if c["crates"]]
        if cache or compiled: out[job] = {"cache": cache, "compiled": compiled}
    return out

def collect_run(rundir):
    rid = os.path.basename(os.path.normpath(rundir))
    if not RUN_ID.match(rid): raise BadInput(f"{rundir}: directory name must be the numeric run id")
    jobs_raw = read_checked(os.path.join(rundir, "jobs.json"))
    log_path = os.path.join(rundir, "log.txt")
    log_raw = read_checked(log_path) if os.path.exists(log_path) else None
    jobs = load_jobs(jobs_raw, rundir)
    t0 = min(ts(j.get("created_at")) for j in jobs)
    recs = [job_record(j, t0) for j in jobs]
    run = {"run_id": rid, "job_count": len(recs), "conclusions": sorted({str(r["conclusion"]) for r in recs}),
           "wall_s": round((max(r["_e"] for r in recs) - t0).total_seconds()), "max_queue_s": max(r["queue_s"] for r in recs),
           "critical_chain_inferred": critical_chain(recs),
           "jobs": [{k: v for k, v in r.items() if not k.startswith("_")} for r in sorted(recs, key=lambda r: (r["created_offset_s"], r["name"]))]}
    if log_raw is not None:
        derived = parse_log(log_raw)
        for jr in run["jobs"]:
            hit = derived.get(jr["name"])
            if hit: jr.update(hit)
    return run, {"jobs.json": jobs_raw, **({"log.txt": log_raw} if log_raw is not None else {})}

def summarize(runs):
    by = {}
    for r in runs:
        if "success" not in r["conclusions"] or len(r["conclusions"]) != 1: continue  # failed or partial runs are not timing samples
        for j in r["jobs"]:
            if j["conclusion"] == "success": by.setdefault(j["name"], []).append(j)
    def stat(v): return {"n": len(v), "median": round(statistics.median(v)), "min": min(v), "max": max(v)}
    out = {}
    for name in sorted(by):
        js, steps = by[name], {}
        for j in js:
            for s in j["long_steps"]: steps.setdefault(s["name"], []).append(s["seconds"])
        out[name] = {"run_s": stat([j["run_s"] for j in js]), "queue_s": stat([j["queue_s"] for j in js]),
                     "steps": {k: stat(v) for k, v in sorted(steps.items()) if statistics.median(v) >= LONG_STEP_S}}
    return out

def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""): h.update(chunk)
    return h.hexdigest()

def write_manifest(out):
    lines = []
    for root, _, files in os.walk(out):
        for n in files:
            p = os.path.join(root, n); rel = os.path.relpath(p, out).replace(os.sep, "/")
            if rel != "SHA256SUMS": lines.append(f"{sha256(p)}  {rel}")
    lines.sort(key=lambda l: l.split("  ", 1)[1])
    with open(os.path.join(out, "SHA256SUMS"), "w", newline="\n") as f: f.write("\n".join(lines) + "\n")
    return lines

def verify(out):
    """Return a list of problems (empty means the directory is exactly what its manifest says)."""
    try:
        with open(os.path.join(out, "SHA256SUMS"), encoding="utf-8") as f: entries = f.read().splitlines()
    except OSError as e: return [f"manifest unreadable: {e}"]
    bad, listed = [], set()
    for line in entries:
        m = re.fullmatch(r"([0-9a-f]{64})  (.+)", line)
        if not m: bad.append(f"malformed manifest line: {line[:60]!r}"); continue
        digest, rel = m.groups(); parts = rel.split("/")
        if rel in listed: bad.append(f"duplicate entry {rel}"); continue
        if rel.startswith("/") or "\\" in rel or any(p in ("", ".", "..") for p in parts): bad.append(f"unsafe path {rel!r}"); continue
        listed.add(rel); p = os.path.join(out, *parts)
        if os.path.islink(p) or not os.path.isfile(p): bad.append(f"missing or not a regular file: {rel}"); continue
        if sha256(p) != digest: bad.append(f"digest mismatch: {rel}")
    actual = {os.path.relpath(os.path.join(r, n), out).replace(os.sep, "/") for r, _, fs in os.walk(out) for n in fs} - {"SHA256SUMS"}
    bad += [f"file not in manifest: {x}" for x in sorted(actual - listed)]
    return bad

def collect(rundirs, out):
    if os.path.exists(out) and os.listdir(out): raise BadInput(f"{out}: output directory must be empty or absent")
    ids = [os.path.basename(os.path.normpath(d)) for d in rundirs]
    if len(set(ids)) != len(ids): raise BadInput("duplicate run id")
    collected = [collect_run(d) for d in rundirs]  # everything validated before anything is written
    runs = sorted((c[0] for c in collected), key=lambda r: int(r["run_id"]))
    os.makedirs(out, exist_ok=True)
    for run, files in collected:
        d = os.path.join(out, "raw", run["run_id"]); os.makedirs(d)
        for name, data in files.items():
            with open(os.path.join(d, name), "wb") as f: f.write(data)
    doc = {"schema_version": SCHEMA, "note": "public CI timing evidence; queue = created->started, job = started->completed; chain inferred", "runs": runs, "summary_over_successful_runs": summarize(runs)}
    with open(os.path.join(out, "metrics.json"), "w") as f: f.write(json.dumps(doc, sort_keys=True, indent=1) + "\n")
    return write_manifest(out)

def main(argv=None):
    a = argparse.ArgumentParser(description=__doc__.split("\n")[0]); sub = a.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("collect"); c.add_argument("rundirs", nargs="+"); c.add_argument("--out", required=True)
    v = sub.add_parser("verify"); v.add_argument("dir")
    a = a.parse_args(argv)
    if a.cmd == "verify":
        bad = verify(a.dir)
        for b in bad: print(f"FAIL: {b}")
        print("PASS: manifest matches" if not bad else f"FAIL: {len(bad)} problem(s)"); return 1 if bad else 0
    try: lines = collect(a.rundirs, a.out)
    except BadInput as e: print(f"error: {e}", file=sys.stderr); return 2
    print(f"wrote {len(lines)} manifest entries to {a.out}/SHA256SUMS"); return 0

if __name__ == "__main__": sys.exit(main())
