import hashlib, json, os, sys, tempfile, unittest
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import verify_bundle as vb, verify_native_evidence as ve

SHA = "a" * 40
FILES = {"BUILD_COMMIT": SHA + "\n", "lensweft-journal.exe": "j", "fixture/LensweftQa.exe": "q", "lab/LensweftUiaLab.exe": "l", "lab/x/y.dll": "d", "README.md": "r"}

class Bundle(unittest.TestCase):
    def make(self, files=FILES):
        d = tempfile.TemporaryDirectory(); self.addCleanup(d.cleanup); self.root = d.name
        for rel, c in files.items():
            p = os.path.join(self.root, *rel.split("/")); os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "w", newline="") as f: f.write(c)
        self.rewrite_manifest(); return self.root
    def rewrite_manifest(self, extra=()):
        lines = []
        for root, _, fs in os.walk(self.root):
            for n in fs:
                rel = os.path.relpath(os.path.join(root, n), self.root).replace(os.sep, "/")
                if rel != "SHA256SUMS": lines.append(f"{vb.sha256_file(os.path.join(root, n))}  {rel}")
        self.put("SHA256SUMS", "\n".join(sorted(lines) + list(extra)) + "\n")
    def put(self, rel, content):
        with open(os.path.join(self.root, rel), "w", newline="") as f: f.write(content)
    def digest(self):
        with open(os.path.join(self.root, "SHA256SUMS"), "rb") as f: return hashlib.sha256(f.read()).hexdigest()
    def run_ok(self, commit=SHA, digest=None): return vb.verify(self.root, commit, digest or self.digest())
    def fails(self, **kw):
        with self.assertRaises(vb.BundleError): self.run_ok(**kw)

    def test_valid_bundle_passes(self): self.make(); self.assertEqual(self.run_ok(), len(FILES))
    def test_wrong_expected_commit(self): self.make(); self.fails(commit="b" * 40)
    def test_manifest_digest_mismatch_from_producer(self): self.make(); self.fails(digest="0" * 64)
    def test_tampered_file_hash_mismatch(self): self.make(); self.put("lab/x/y.dll", "evil"); self.fails()
    def test_extra_unexpected_executable(self): self.make(); self.put("evil.exe", "x"); self.fails()
    def test_missing_listed_file(self): self.make(); os.unlink(os.path.join(self.root, "README.md")); self.fails()
    def test_manifest_replaced_is_caught_by_trusted_digest(self):
        self.make(); good = self.digest(); self.put("lab/x/y.dll", "evil"); self.rewrite_manifest(); self.fails(digest=good)
    def test_path_traversal_and_absolute_and_backslash_entries(self):
        for bad in ("../x", "/etc/passwd", "a\\b", "a//b", "./a", "C:/x"):
            self.make(); self.rewrite_manifest([f"{'0' * 64}  {bad}"]); self.fails()
    def test_duplicate_entry(self):
        self.make(); self.rewrite_manifest([f"{'0' * 64}  README.md"]); self.fails()
    def test_malformed_line(self):
        self.make(); self.rewrite_manifest(["not a hash line"]); self.fails()
    def test_manifest_self_reference(self):
        self.make(); self.rewrite_manifest([f"{'0' * 64}  SHA256SUMS"]); self.fails()
    def test_symlink_rejected(self):
        self.make(); os.symlink("README.md", os.path.join(self.root, "link")); self.fails()
    def test_required_executable_missing(self):
        f = dict(FILES); del f["lab/LensweftUiaLab.exe"]; self.make(f); self.fails()
    def test_build_commit_file_mismatch(self):
        f = dict(FILES, BUILD_COMMIT="b" * 40 + "\n"); self.make(f); self.fails()
    def test_missing_manifest(self):
        self.make(); d = self.digest(); os.unlink(os.path.join(self.root, "SHA256SUMS")); self.fails(digest=d)

def evidence(d, **omit):
    def w(n, c=""):
        with open(os.path.join(d, n), "w") as f: f.write(c)
    w("BUILD_COMMIT", SHA + "\r\n"); w("stop-suite.json", "{}"); w("diagnostic-regressions.log", "ok")
    for fam in ve.FAMILIES:
        for i in range(1, 101): w(f"stop-{fam}-{i:03d}-1.json", "{}")
    w("emergency-stop.log", "x\nPASS hosted Windows emergency-stop repeats=100\n")
    for n in (1, 100, 1000):
        s = json.dumps({"intents": n, "rows": n, "verified": n, "duplicates": 0, "unexpected_rows": 0, "attention": []})
        w(f"count-{n}.log", f"{s}\n{s}\nPASS hosted Windows native UIA recovery count={n}\n"); w(f"after-flush-{n}.json", "{}")
    w("varied-amounts.log", "PASS hosted Windows native UIA recovery count=3\n"); w("varied-amounts-3.json", "{}")

class Evidence(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory(); self.addCleanup(t.cleanup); self.d = t.name; evidence(self.d)
    def bad(self): return ve.check(self.d, SHA)
    def put(self, n, c):
        with open(os.path.join(self.d, n), "w") as f: f.write(c)
    def test_complete_passes(self): self.assertEqual(self.bad(), [])
    def test_wrong_commit(self): self.assertTrue(ve.check(self.d, "b" * 40))
    def test_missing_stop_case(self): os.unlink(os.path.join(self.d, "stop-worker-loss-050-1.json")); self.assertTrue(self.bad())
    def test_duplicate_or_extra_case(self): self.put("stop-after-flush-101-1.json", "{}"); self.assertTrue(self.bad())
    def test_missing_family(self):
        for i in range(1, 101): os.unlink(os.path.join(self.d, f"stop-before-write-{i:03d}-1.json"))
        self.assertTrue(self.bad())
    def test_stop_log_without_pass(self): self.put("emergency-stop.log", "repeats=10\n"); self.assertTrue(self.bad())
    def test_stop_log_with_wrong_repeat_count(self): self.put("emergency-stop.log", "PASS hosted Windows emergency-stop repeats=10\n"); self.assertTrue(self.bad())
    def test_recovery_count_mismatch_and_duplicates(self):
        s = json.dumps({"intents": 1000, "rows": 1000, "verified": 999, "duplicates": 1, "unexpected_rows": 0})
        self.put("count-1000.log", f"{s}\nPASS hosted Windows native UIA recovery count=1000\n"); self.assertTrue(self.bad())
    def test_missing_recovery_report(self): os.unlink(os.path.join(self.d, "count-100.log")); self.assertTrue(self.bad())
    def test_missing_varied_and_diagnostics(self):
        os.unlink(os.path.join(self.d, "varied-amounts-3.json")); os.unlink(os.path.join(self.d, "diagnostic-regressions.log")); self.assertGreaterEqual(len(self.bad()), 2)

class EvidenceDirs(unittest.TestCase):
    def build(self, tamper=None):
        t = tempfile.TemporaryDirectory(); self.addCleanup(t.cleanup); root = t.name
        full = os.path.join(root, "all"); os.mkdir(full); evidence(full)
        stopn = {n for n in os.listdir(full) if n.startswith("stop-") or n == "emergency-stop.log"}
        diag = {"diagnostic-regressions.log"}
        dirs = {}
        for name, pick in (("stop", lambda n: n in stopn), ("build", lambda n: n in diag), ("rec", lambda n: n not in stopn and n not in diag and n != "BUILD_COMMIT")):
            d = os.path.join(root, name); os.mkdir(d)
            for n in os.listdir(full):
                if pick(n): 
                    with open(os.path.join(full, n)) as s, open(os.path.join(d, n), "w") as o: o.write(s.read())
            with open(os.path.join(d, "BUILD_COMMIT"), "w") as o: o.write(SHA + "\n")
            with open(os.path.join(d, "SHA256SUMS"), "w") as o: o.write("manifest\n")
            dirs[name] = d
        self.digest = hashlib.sha256(b"manifest\n").hexdigest(); return dirs
    def test_three_artifacts_union_passes(self):
        d = self.build(); self.assertEqual(ve.check_dirs(list(d.values()), SHA, self.digest), [])
    def test_missing_suite_artifact_fails(self):
        d = self.build(); self.assertTrue(ve.check_dirs([d["build"], d["rec"]], SHA, self.digest))
        self.assertTrue(ve.check_dirs([d["build"], d["stop"]], SHA, self.digest))
    def test_stale_commit_in_one_artifact_fails(self):
        d = self.build()
        with open(os.path.join(d["stop"], "BUILD_COMMIT"), "w") as o: o.write("b" * 40)
        self.assertTrue(ve.check_dirs(list(d.values()), SHA, self.digest))
    def test_manifest_digest_mismatch_fails(self):
        d = self.build()
        with open(os.path.join(d["rec"], "SHA256SUMS"), "w") as o: o.write("other\n")
        self.assertTrue(ve.check_dirs(list(d.values()), SHA, self.digest))
    def test_conflicting_file_in_two_artifacts_fails(self):
        d = self.build()
        with open(os.path.join(d["build"], "count-1.log"), "w") as o: o.write("x")
        self.assertTrue(ve.check_dirs(list(d.values()), SHA, self.digest))
    def test_missing_manifest_copy_fails(self):
        d = self.build(); os.unlink(os.path.join(d["stop"], "SHA256SUMS")); self.assertTrue(ve.check_dirs(list(d.values()), SHA, self.digest))

if __name__ == "__main__": unittest.main()
