import json, os, sys, tempfile, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run_metrics as rm


def slurp(path, mode="r"):
    with open(path, mode) as f: return f.read()


def spit(path, data, mode="w"):
    with open(path, mode) as f: f.write(data)


def job(name, created, started, completed, steps=(), conclusion="success"):
    return {"name": name, "created_at": created, "started_at": started, "completed_at": completed,
            "conclusion": conclusion, "steps": [{"name": n, "started_at": a, "completed_at": b} for n, a, b in steps]}

JOBS = {"jobs": [
    job("plan", "2026-01-01T00:00:00Z", "2026-01-01T00:00:02Z", "2026-01-01T00:00:10Z"),
    job("build", "2026-01-01T00:00:10Z", "2026-01-01T00:00:12Z", "2026-01-01T00:02:00Z",
        [("Run cargo build --release", "2026-01-01T00:00:15Z", "2026-01-01T00:01:15Z"), ("tiny", "2026-01-01T00:01:15Z", "2026-01-01T00:01:16Z")]),
    job("stop", "2026-01-01T00:02:00Z", "2026-01-01T00:02:03Z", "2026-01-01T00:20:00Z"),
    job("studio", "2026-01-01T00:00:10Z", "2026-01-01T00:00:11Z", "2026-01-01T00:10:00Z"),
]}
LOG = "\n".join([
    "studio\tUNKNOWN STEP\t2026-01-01T00:00:20.0000000Z Cache hit for: v0-rust-studio-Windows_NT-x64-aa-bb",
    "studio\tUNKNOWN STEP\t2026-01-01T00:00:21.0000000Z Cache Size: ~1177 MB (1234312781 B)",
    "studio\tUNKNOWN STEP\t2026-01-01T00:00:21.5000000Z Restored from cache key \"v0-rust-studio-Windows_NT-x64-aa-bb\" full match: true.",
    "studio\tUNKNOWN STEP\t2026-01-01T00:00:30.0000000Z No cache found.",
    "studio\tUNKNOWN STEP\t2026-01-01T00:01:00.0000000Z ##[group]Run cargo test --release --locked --target-dir target-gpui-tests",
    "studio\tUNKNOWN STEP\t2026-01-01T00:01:01.0000000Z \x1b[1m\x1b[92m   Compiling\x1b[0m serde v1.0.1",
    "studio\tUNKNOWN STEP\t2026-01-01T00:01:02.0000000Z ^[[1m^[[92m   Compiling^[[0m syn v2.0.1",
    "studio\tUNKNOWN STEP\t2026-01-01T00:02:00.0000000Z ##[group]Run cargo build --release",
    "studio\tUNKNOWN STEP\t2026-01-01T00:02:01.0000000Z    Compiling lensweft-studio v0.1.0 (D:\\a)",
    "studio\tUNKNOWN STEP\t2026-01-01T00:03:00.0000000Z ##[group]Run something else",
    "studio\tUNKNOWN STEP\t2026-01-01T00:03:01.0000000Z    Compiling not-cargo v1.0.0",
]).encode()


class RunDir:
    def __init__(self, tmp, rid, jobs=JOBS, log=LOG):
        self.path = os.path.join(tmp, rid); os.makedirs(self.path)
        spit(os.path.join(self.path, "jobs.json"), json.dumps(jobs))
        if log is not None:
            spit(os.path.join(self.path, "log.txt"), log, "wb")


class RunMetrics(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.addCleanup(self.tmp.cleanup); self.t = self.tmp.name

    def collect(self, *rundirs, out="out"):
        o = os.path.join(self.t, out); return o, rm.main(["collect", *[r.path for r in rundirs], "--out", o])

    def test_timing_queue_and_critical_chain(self):
        o, rc = self.collect(RunDir(self.t, "100")); self.assertEqual(rc, 0)
        run = json.loads(slurp(os.path.join(o, "metrics.json")))["runs"][0]
        self.assertEqual((run["wall_s"], run["max_queue_s"], run["job_count"]), (1200, 3, 4))
        self.assertEqual(run["critical_chain_inferred"], ["plan", "build", "stop"])
        by = {j["name"]: j for j in run["jobs"]}
        self.assertEqual((by["stop"]["queue_s"], by["stop"]["run_s"]), (3, 1077))
        self.assertEqual(by["build"]["long_steps"], [{"name": "Run cargo build --release", "seconds": 60}])  # sub-10 s steps dropped

    def test_log_cache_and_compile_counts_derived_only(self):
        o, rc = self.collect(RunDir(self.t, "100")); self.assertEqual(rc, 0)
        doc = json.loads(slurp(os.path.join(o, "metrics.json")))
        st = {j["name"]: j for j in doc["runs"][0]["jobs"]}["studio"]
        self.assertEqual([c["event"] for c in st["cache"]], ["exact-hit", "miss"])  # hit line + restored line are one restore
        self.assertEqual(st["cache"][0]["size_mb"], 1177)
        self.assertEqual({c["command"].split()[1]: c["crates"] for c in st["compiled"]}, {"test": 2, "build": 1})  # not-cargo group excluded
        self.assertNotIn("serde", json.dumps(doc))  # no log text leaks into the derived file

    def test_manifest_verifies_and_detects_tamper_extra_missing_and_unsafe_paths(self):
        o, _ = self.collect(RunDir(self.t, "100")); self.assertEqual(rm.verify(o), [])
        self.assertEqual(rm.main(["verify", o]), 0)
        m = os.path.join(o, "metrics.json"); orig = slurp(m)
        spit(m, " ", "a"); self.assertTrue(any("digest mismatch" in p for p in rm.verify(o))); self.assertEqual(rm.main(["verify", o]), 1)
        spit(m, orig); self.assertEqual(rm.verify(o), [])
        spit(os.path.join(o, "extra.txt"), "x"); self.assertTrue(any("not in manifest" in p for p in rm.verify(o))); os.remove(os.path.join(o, "extra.txt"))
        os.remove(os.path.join(o, "raw", "100", "log.txt")); self.assertTrue(any("missing" in p for p in rm.verify(o)))
        for bad in ("../x", "/etc/passwd", "a//b", "a\\b"):
            spit(os.path.join(o, "SHA256SUMS"), f"{'0' * 64}  {bad}\n")
            self.assertTrue(any("unsafe path" in p for p in rm.verify(o)), bad)
        spit(os.path.join(o, "SHA256SUMS"), "zz  metrics.json\n")
        self.assertTrue(any("malformed" in p for p in rm.verify(o)))
        os.remove(os.path.join(o, "SHA256SUMS")); self.assertTrue(rm.verify(o))

    def test_output_is_deterministic_and_input_order_independent(self):
        r1, r2 = RunDir(self.t, "100"), RunDir(self.t, "200", log=None)
        a, _ = self.collect(r1, r2, out="a"); b, _ = self.collect(r2, r1, out="b")
        self.assertEqual(slurp(os.path.join(a, "SHA256SUMS")), slurp(os.path.join(b, "SHA256SUMS")))
        self.assertEqual([r["run_id"] for r in json.loads(slurp(os.path.join(a, "metrics.json")))["runs"]], ["100", "200"])

    def test_refuses_credential_like_input_and_writes_nothing(self):
        tokens = ("ghp_" + "A" * 36, "github_pat_" + "B" * 30, "-----BEGIN " + "OPENSSH PRIVATE KEY-----", "Authorization: Bearer " + "c" * 30, "AKIA" + "D" * 16)
        for i, token in enumerate(tokens):
            rd = RunDir(self.t, str(7000 + i), log=("x\ty\tz " + token).encode()); o = os.path.join(self.t, f"o{i}")
            self.assertEqual(rm.main(["collect", rd.path, "--out", o]), 2, token); self.assertFalse(os.path.exists(o))

    def test_bad_inputs_are_rejected(self):
        bad = {"not-a-run-id": JOBS, "400": {"jobs": []}, "401": {"nojobs": 1}, "402": {"jobs": [{"name": "x", "created_at": "2026-01-01T00:00:00Z"}]}}
        for rid, doc in bad.items():
            rd = RunDir(self.t, rid, jobs=doc, log=None); self.assertEqual(rm.main(["collect", rd.path, "--out", os.path.join(self.t, "o" + rid)]), 2, rid)
        rd = RunDir(self.t, "403", log=None); spit(os.path.join(rd.path, "jobs.json"), "{not json")
        self.assertEqual(rm.main(["collect", rd.path, "--out", os.path.join(self.t, "o403")]), 2)
        ok = RunDir(self.t, "404", log=None); occupied = os.path.join(self.t, "occ"); os.makedirs(occupied); spit(os.path.join(occupied, "f"), "x")
        self.assertEqual(rm.main(["collect", ok.path, "--out", occupied]), 2)  # never write into a non-empty directory
        self.assertEqual(rm.main(["collect", ok.path, ok.path, "--out", os.path.join(self.t, "dup")]), 2)

    def test_paginated_concatenated_documents_and_summary_skip_failed_runs(self):
        a, b = {"jobs": JOBS["jobs"][:2]}, {"jobs": JOBS["jobs"][2:]}
        rd = RunDir(self.t, "500", log=None); spit(os.path.join(rd.path, "jobs.json"), json.dumps(a) + "\n" + json.dumps(b))
        failed = {"jobs": [dict(JOBS["jobs"][3], conclusion="failure", name="studio")]}
        rf = RunDir(self.t, "501", jobs=failed, log=None)
        o, rc = self.collect(rd, rf); self.assertEqual(rc, 0)
        doc = json.loads(slurp(os.path.join(o, "metrics.json")))
        self.assertEqual(doc["runs"][0]["job_count"], 4)
        self.assertEqual(doc["summary_over_successful_runs"]["studio"]["run_s"]["n"], 1)  # the failed run is not a timing sample


if __name__ == "__main__": unittest.main()
