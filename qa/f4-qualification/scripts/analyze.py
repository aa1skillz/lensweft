#!/usr/bin/env python3
"""F4 Format 5 qualification analysis (output of scripts/run_qual.sh). Nearest-rank percentiles.

Usage: python3 -I analyze.py <results-dir> <d-work-dir>
Writes <results-dir>/summary.md, gates.csv and slow_ops.csv. No row is dropped: failed
calls are listed and make their configuration FAIL, every sample over a gate is counted
and every slow op is attributed. Gates are the original PR #88 / R30 thresholds.
Ported from the Round 4-9 lab analysis (test-lab/f4-rotation/scripts/analyze_r4.py);
the operation gates are evaluated for every start mode (bound = production default,
hash, full = reference), each at pre=1000.
"""
import csv, math, os, sys, collections

R, W = sys.argv[1], sys.argv[2]
GATES = {("busy", "claim"): 15, ("busy", "prepare"): 15, ("busy", "admit"): 400,
         ("spread", "claim"): 10, ("spread", "prepare"): 10, ("spread", "admit"): 100}
EPOCH_MS, STORAGE_PCT = 500, 10.0
SLOW = {"claim": 10, "prepare": 10, "admit": 100, "epoch": 400}


def pct(v, p):
    v = sorted(v)
    return v[max(0, math.ceil(p / 100 * len(v)) - 1)] if v else float("nan")


def ms(us):
    return int(us) / 1000.0


def read(name):
    with open(os.path.join(R, name)) as f:
        return list(csv.DictReader(f))


def isnum(s):
    return (s or "").lstrip("-").isdigit()


out = []
line = out.append
d_all, f_all, st, cyc = read("d_runs.csv"), read("f4_runs.csv"), read("d_storage.csv"), read("cycles.csv")
errors = [r for r in d_all if not isnum(r.get("epoch_us"))] + [r for r in f_all if not isnum(r.get("epoch_us"))]
d = [r for r in d_all if isnum(r.get("epoch_us"))]
f4 = [r for r in f_all if isnum(r.get("epoch_us"))]
host = open(os.path.join(R, "host.txt")).read()

line("# F4 Format 5 production-port qualification (PROPOSED)")
line("")
line("Host and profile:")
line("")
line("```")
line(host.strip())
line("```")
line("")

# ---------------------------------------------------------------- gates
gates = []
grp = collections.defaultdict(list)
# A failed call is a raw "<tag>,ERROR ..." line whose first fields are the configuration.
nerr = collections.Counter()
for r in errors:
    if "pre" in r and r.get("epochmode") is not None:
        nerr[(r["n"], r["layout"], r["dist"], r["order"], r["pre"], r["cache"], r["epochmode"])] += 1
for r in d:
    grp[(r["n"], r["layout"], r["dist"], r["order"], r["pre"], r["cache"], r["epochmode"])].append(r)
for k, rs in grp.items():
    n, layout, dist, order, pre, cache, mode = k
    ne = nerr.get(k, 0)
    if pre == "1000":
        for op in ("claim", "prepare", "admit"):
            v = [ms(r[op + "_us"]) for r in rs]
            p, mx = pct(v, 95), max(v)
            t = GATES[(layout, op)]
            gates.append(dict(n=n, layout=layout, dist=dist, order=order, cache=cache, gate=f"{layout} {op} p95 ms ({mode})",
                              threshold=t, value=round(p, 2), max=round(mx, 2), samples=len(v) + ne,
                              over=sum(x > t for x in v) + ne, result="PASS" if p <= t and not ne else "FAIL"))
        v = [ms(r["epoch_us"]) for r in rs]
        p = pct(v, 95)
        gates.append(dict(n=n, layout=layout, dist=dist, order=order, cache=cache, gate=f"epoch p95 ms ({mode})",
                          threshold=EPOCH_MS, value=round(p, 2), max=round(max(v), 2), samples=len(v) + ne,
                          over=sum(x > EPOCH_MS for x in v) + ne, result="PASS" if p <= EPOCH_MS and not ne else "FAIL"))

for k, ne in nerr.items():
    if k not in grp and k[4] == "1000":
        n, layout, dist, order, pre, cache, mode = k
        gates.append(dict(n=n, layout=layout, dist=dist, order=order, cache=cache, gate=f"all calls failed ({mode})",
                          threshold="", value="", max="", samples=ne, over=ne, result="FAIL"))

# ---------------------------------------------------------------- storage
f4base = {}
for r in f4:
    f4base[(r["n"], r["layout"], r["dist"])] = (int(r["base_B"]), int(r["after_B"]))


def at_rest(n, layout, dist, order):
    """Bytes of the seeded store directory as it lies on disk now (closed, no -wal/-shm)."""
    q = os.path.join(W, f"d-{n}-{layout}-{dist}-{order}", "q")
    tot, extra = 0, []
    for root, _, files in os.walk(q):
        for fn in files:
            p = os.path.join(root, fn)
            tot += os.path.getsize(p)
            if fn.endswith(("-wal", "-shm", "-journal")):
                extra.append(fn)
    return tot, extra


line("## Storage against the original gate (+10% over the Format 4 store with the same content)")
line("")
line("At rest = seeded store directory closed the controlled way (no -wal, no -shm). Open = the same")
line("directory measured by `f4d stats` while its connection is open (WAL: -shm 32 KiB, empty -wal).")
line("After admission (supplementary, not the original gate) = the run directory after the measured 1,000-item")
line("admission, claim and prepare at pre=1000 (warm hash rows, which stop there), open and after the controlled")
line("close (p95 over repetitions), against the Format 4 store after the same admission, claim and prepare.")
line("")
line("| n | layout | dist | order | page | F4 seed B | D at rest B | growth at rest | D open B | growth open | F4 after admit B | D after admit open p95 B | growth | D after admit at rest p95 B | growth |")
line("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|")
for r in sorted(st, key=lambda r: (int(r["n"]), r["layout"], r["dist"], r["order"])):
    key = (r["n"], r["layout"], r["dist"])
    b = f4base.get(key)
    rest, extra = at_rest(r["n"], r["layout"], r["dist"], r["order"])
    # pre=1000 warm hash: same state as the gate configuration, without the sustained
    # loop (the warm bound row continues with 50 cycles before its close).
    run = grp.get((r["n"], r["layout"], r["dist"], r["order"], "1000", "warm", "hash"), [])
    ro = pct([int(x["dir_B"]) for x in run], 95) if run else float("nan")
    rr = pct([int(x["rest_B"]) for x in run], 95) if run else float("nan")
    g = lambda a, base: (a / base - 1) * 100 if base else float("nan")
    gr, go = g(rest, b[0]), g(int(r["dir_B"]), b[0])
    ga, gar = g(ro, b[1]), g(rr, b[1])
    line(f"| {r['n']} | {r['layout']} | {r['dist']} | {r['order']} | {r['page']} | {b[0]} | {rest}{' +' + ','.join(extra) if extra else ''} | {gr:+.2f}% | {r['dir_B']} | {go:+.2f}% | {b[1]} | {ro} | {ga:+.2f}% | {rr} | {gar:+.2f}% |")
    for name, v in (("storage at rest %", gr), ("storage open %", go), ("storage after admit open %", ga), ("storage after admit at rest %", gar)):
        gates.append(dict(n=r["n"], layout=r["layout"], dist=r["dist"], order=r["order"], cache="-", gate=name,
                          threshold=STORAGE_PCT, value=round(v, 2), max="", samples=1, over="",
                          result="PASS" if v <= STORAGE_PCT else "FAIL"))
line("")

gates.sort(key=lambda g: (int(g["n"]), g["layout"], g["dist"], g["order"], g["cache"], g["gate"]))
with open(os.path.join(R, "gates.csv"), "w", newline="") as fh:
    w = csv.DictWriter(fh, fieldnames=["n", "layout", "dist", "order", "cache", "gate", "threshold", "value", "max", "samples", "over", "result"])
    w.writeheader()
    w.writerows(gates)

line("## Gate results (original R30 thresholds; D at pre=1000; p95 over repetitions)")
line("")
agg = collections.defaultdict(lambda: [0, 0, [], 0, 0])
for gt in gates:
    a = agg[(int(gt["n"]), gt["gate"], gt["cache"])]
    a[0 if gt["result"] == "PASS" else 1] += 1
    if gt["result"] == "FAIL":
        a[2].append(f"{gt['layout']}/{gt['dist']}/{gt['order']}={gt['value']}")
    if gt["over"] != "":
        a[3] += gt["over"]
        a[4] += gt["samples"]
line("| n | gate | cache | configs pass | configs fail | samples over threshold | failing configs |")
line("|---|---|---|---|---|---|---|")
for (n, gate, cache), (p, fl, lst, ov, sm) in sorted(agg.items()):
    line(f"| {n} | {gate} | {cache} | {p} | {fl} | {f'{ov}/{sm}' if sm else '-'} | {'; '.join(lst) if lst else '-'} |")
line("")

# ---------------------------------------------------------------- latency tables
line("## D latency per configuration (ms; p50 / p95 / max)")
line("")
line("| n | layout | dist | order | pre | cache | epoch mode | reps | epoch | admit | claim | prepare | close |")
line("|---|---|---|---|---|---|---|---|---|---|---|---|---|")
okey = lambda k: (int(k[0]), k[1], k[2], k[3], int(k[4]), k[5], k[6])
for k in sorted(grp, key=okey):
    rs = grp[k]
    f = lambda c: (lambda v: f"{pct(v,50):.1f} / {pct(v,95):.1f} / {max(v):.1f}")([ms(r[c]) for r in rs])
    line(f"| {' | '.join(k)} | {len(rs)} | {f('epoch_us')} | {f('admit_us')} | {f('claim_us')} | {f('prepare_us')} | {f('close_us')} |")
line("")
fgrp = collections.defaultdict(list)
for r in f4:
    fgrp[(r["n"], r["layout"], r["dist"], r["cache"])].append(r)
line("## Format 4 baseline in the same repetitions (ms; p50 / p95 / max)")
line("")
line("| n | layout | dist | cache | reps | epoch | admit | claim | prepare |")
line("|---|---|---|---|---|---|---|---|---|")
for k in sorted(fgrp, key=lambda k: (int(k[0]), k[1:])):
    rs = fgrp[k]
    f = lambda c: (lambda v: f"{pct(v,50):.1f} / {pct(v,95):.1f} / {max(v):.1f}")([ms(r[c]) for r in rs])
    line(f"| {' | '.join(k)} | {len(rs)} | {f('epoch_us')} | {f('admit_us')} | {f('claim_us')} | {f('prepare_us')} |")
line("")
cg = collections.defaultdict(list)
for r in cyc:
    cg[(r["n"], r["layout"], r["op"])].append(ms(r["us"]))
line("## Sustained loop (49 cycles after each measured decision, pre=1000 warm; ms)")
line("")
line("| n | layout | op | samples | p50 | p99 | max | over gate |")
line("|---|---|---|---|---|---|---|---|")
for k in sorted(cg, key=lambda k: (int(k[0]), k[1:])):
    v = cg[k]
    g = GATES.get((k[1], k[2]))
    line(f"| {' | '.join(k)} | {len(v)} | {pct(v,50):.2f} | {pct(v,99):.2f} | {max(v):.2f} | {sum(x > g for x in v) if g else '-'} |")
line("")

# ---------------------------------------------------------------- slow-op attribution
tr = []
with open(os.path.join(R, "trace.csv")) as f:
    rd = csv.reader(f)
    hdr = next(rd)
    for r in rd:
        if r and r[0] == hdr[0]:
            continue
        cycle = ""
        if len(r) == len(hdr) + 1:
            cycle, r = r[9], r[:9] + r[10:]
        if len(r) != len(hdr):
            continue
        x = dict(zip(hdr, r))
        for c in hdr[10:]:
            x[c] = int(x[c])
        x["cycle"] = cycle
        tr.append(x)


def label(x):
    op = x["op"] if not x["cycle"] else "cycle op"
    return op


claim_like = [x for x in tr if x["op"] in ("claim", "prepare")]
slow = [x for x in tr if x["op"] in SLOW and x["wall_us"] / 1000 > SLOW[x["op"]] ]
slow_c = []  # loop-cycle claim/prepare are already in `slow` (same op names)


def cause(x):
    w, cpu, wait, other = x["wall_us"], x["cpu_us"], x["wait_us"], x["other_us"]
    parts = []
    if x["ckpt"]:
        parts.append("checkpoint in op")
    if x["steal_ticks"] > 0:
        parts.append(f"steal {x['steal_ticks']} ticks")
    dom = max((cpu, "cpu"), (wait, "run-queue wait"), (other, "off-CPU"))
    parts.append(f"{dom[1]} {dom[0]/1000:.1f} of {w/1000:.1f} ms")
    if other > 5000 and x["psi_io_full_us"] > 0.5 * other:
        parts.append("I/O stall (full pressure covers it)")
    if x["writeback_kb_before"] > 1024 or x["dirty_kb_before"] > 65536:
        parts.append(f"writeback {x['writeback_kb_before']} KB / dirty {x['dirty_kb_before']} KB at start")
    if x["dev_inflight_before"]:
        parts.append(f"{x['dev_inflight_before']} device requests in flight at start")
    return "; ".join(parts)


def stats(rows, c):
    v = [x[c] for x in rows]
    return f"{pct(v,50)} / {pct(v,95)} / {max(v) if v else '-'}"


line("## Slow operations and what they waited on")
line("")
line(f"Traced ops: {len(tr)} (claim/prepare incl. loop cycles: {len(claim_like)}). Slow = claim/prepare/cycle op > 10 ms, admit > 100 ms, epoch > 400 ms.")
line("")
fast = [x for x in claim_like if x["wall_us"] < 5000]
allslow = slow + slow_c
line("Fast (< 5 ms) vs slow claim/prepare/cycle ops, p50 / p95 / max of each trace field:")
line("")
line("| field | fast ops | slow ops |")
line("|---|---|---|")
sl = [x for x in allslow if x["op"] in ("claim", "prepare")]
for c in ("wall_us", "cpu_us", "wait_us", "other_us", "psi_io_some_us", "psi_io_full_us", "dirty_kb_before", "writeback_kb_before", "dev_writes", "dev_write_kb", "dev_inflight_before", "dev_write_ms", "write_kb", "steal_ticks", "ckpt"):
    line(f"| {c} | {stats(fast, c)} | {stats(sl, c) if sl else '-'} |")
line("")
line(f"Fast ops: {len(fast)}; slow ops: {len(sl)}.")
line("")
if allslow:
    line("| n | layout | dist | order | pre | cache | mode | rep | cycle | op | wall | cpu | wait | other | psi some | psi full | dirty KB | wb KB | dev writes | dev ms | inflight | ckpt | steal | attribution |")
    line("|---|---|---|---|---|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|")
    for x in sorted(allslow, key=lambda x: -x["wall_us"]):
        line(f"| {x['n']} | {x['layout']} | {x['dist']} | {x['order']} | {x['pre']} | {x['cache']} | {x['epochmode']} | {x['rep']} | {x['cycle']} | {x['op']} | "
             f"{x['wall_us']/1000:.1f} | {x['cpu_us']/1000:.1f} | {x['wait_us']/1000:.1f} | {x['other_us']/1000:.1f} | {x['psi_io_some_us']/1000:.1f} | {x['psi_io_full_us']/1000:.1f} | "
             f"{x['dirty_kb_before']} | {x['writeback_kb_before']} | {x['dev_writes']} | {x['dev_write_ms']} | {x['dev_inflight_before']} | {x['ckpt']} | {x['steal_ticks']} | {cause(x)} |")
line("")
with open(os.path.join(R, "slow_ops.csv"), "w", newline="") as f:
    if allslow:
        w = csv.DictWriter(f, fieldnames=list(allslow[0].keys()) + ["attribution"])
        w.writeheader()
        for x in allslow:
            w.writerow(dict(x, attribution=cause(x)))

mt = collections.defaultdict(list)
for x in tr:
    if x["cycle"] and x["op"] not in ("claim", "prepare"):
        mt[(x["n"], x["op"])].append(x)
line("## Other loop operations (not gated; maintenance includes the lineage rotation)")
line("")
line("| n | op | samples | wall p50 / p99 / max ms | write KB max | ckpt |")
line("|---|---|---|---|---|---|")
for k in sorted(mt, key=lambda k: (int(k[0]), k[1])):
    v = [x["wall_us"] / 1000 for x in mt[k]]
    line(f"| {k[0]} | {k[1]} | {len(v)} | {pct(v,50):.1f} / {pct(v,99):.1f} / {max(v):.1f} | {max(x['write_kb'] for x in mt[k])} | {sum(x['ckpt'] for x in mt[k])} |")
line("")

line("## Failed calls (raw ERROR lines; each makes its configuration FAIL)")
line("")
if errors:
    for r in errors:
        line("- " + ",".join(v for v in r.values() if v))
else:
    line("None.")
open(os.path.join(R, "summary.md"), "w").write("\n".join(out) + "\n")
print("\n".join(out[:60]))
if errors or not (d and f4 and st):
    print("Qualification collection failed or required input rows are missing.", file=sys.stderr)
    sys.exit(1)
