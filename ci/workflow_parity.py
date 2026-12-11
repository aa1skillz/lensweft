#!/usr/bin/env python3
"""Deterministic old-vs-new workflow parity check (stdlib only).

Usage: workflow_parity.py <old_dir> <new_dir>
Fails unless, for every workflow file present in <old_dir>: the name/on/permissions blocks
are textually identical, every job still exists with an identical header (runs-on, timeout,
env, defaults), and the ordered original steps are an unchanged subsequence of the new job.
Added steps are listed; removed, edited or reordered original steps are errors.
Indentation-based parser for this repository's simple workflow style, not general YAML.
"""
import re, sys, pathlib

def split_top(text):
    blocks, key, buf = {}, None, []
    for line in text.splitlines():
        m = re.match(r"^([A-Za-z_][\w-]*):(.*)$", line)
        if m:
            if key is not None: blocks[key] = "\n".join(buf)
            key, buf = m.group(1), [line]
        elif key is not None: buf.append(line)
    if key is not None: blocks[key] = "\n".join(buf)
    return blocks

def jobs_of(block):
    jobs, name, buf = {}, None, []
    for line in block.splitlines()[1:]:
        m = re.match(r"^  ([\w-]+):\s*$", line)
        if m:
            if name: jobs[name] = "\n".join(buf)
            name, buf = m.group(1), []
        elif name: buf.append(line)
    if name: jobs[name] = "\n".join(buf)
    return jobs

def steps_of(job):
    head, _, rest = job.partition("\n    steps:\n")
    steps, cur = [], []
    for line in rest.splitlines():
        if line.startswith("      - "):
            if cur: steps.append("\n".join(cur))
            cur = [line]
        else: cur.append(line)
    if cur: steps.append("\n".join(cur))
    return head, [s.rstrip() for s in steps]

def check(old, new):
    errs, added = [], []
    ot, nt = split_top(old), split_top(new)
    for k in ("name", "on", "permissions"):
        if ot.get(k) != nt.get(k): errs.append(f"top-level '{k}' changed")
    for k in ot:
        if k not in nt: errs.append(f"top-level '{k}' removed")
    oj, nj = jobs_of(ot["jobs"]), jobs_of(nt["jobs"])
    for j in oj:
        if j not in nj: errs.append(f"job {j} removed"); continue
        oh, os_ = steps_of(oj[j]); nh, ns = steps_of(nj[j])
        if oh != nh: errs.append(f"job {j} header (runs-on/timeout/env/defaults) changed")
        it = iter(ns)
        for s in os_:
            if not any(s == x for x in it):
                errs.append(f"job {j}: original step changed/removed/reordered: {s.splitlines()[0].strip()}")
        added += [f"{j}: {s.splitlines()[0].strip()}" for s in ns if s not in os_]
    added += [f"new job {j}" for j in nj if j not in oj]
    return errs, added

if __name__ == "__main__":
    old, new = map(pathlib.Path, sys.argv[1:3]); bad = 0
    for f in sorted(old.glob("*.yml")):
        g = new / f.name
        if not g.exists(): print(f"FAIL {f.name}: removed"); bad += 1; continue
        errs, added = check(f.read_text(), g.read_text())
        print(f"{'FAIL' if errs else 'PASS'} {f.name}: added={added or 'none'}")
        for e in errs: print("   ", e); bad += 1
    sys.exit(1 if bad else 0)
