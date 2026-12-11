import contextlib, io, json, os, re, subprocess, sys, tempfile, unittest
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import impact, shadow_compare

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RULES_PATH = os.path.join(ROOT, "ci", "impact_rules.json")
BASE = {"reference", "windows", "fixture"}
ALL = {"reference", "windows", "fixture", "studio", "native_uia"}

def rules(): return impact.load_rules(RULES_PATH)
def cls(*paths): j, m, r, u = impact.classify(paths, rules()); return set(j), m, r, u

class Classifier(unittest.TestCase):
    def test_docs_allowlist_only_baseline(self):
        j, m, r, u = cls("docs/audits/x.md", "README.md", "docs/checkpoint.md")
        self.assertEqual((j, m, u), (BASE, "targeted", 0))
    def test_governance_and_evidence_are_not_exempt(self):
        for p in ("docs/governance/QUALITY_GATES.md", "AGENTS.md", "docs/audits/evidence/1/after-flush-1.json", "docs/audits/sub/x.md"):
            self.assertEqual(cls(p)[:2], (ALL, "full"), p)
    def test_unknown_path_full(self):
        j, m, r, u = cls("newdir/file.rs"); self.assertEqual((j, m, u), (ALL, "full", 1))
    def test_docs_plus_unknown_is_full(self):
        self.assertEqual(cls("README.md", "mystery.bin")[1], "full")
    def test_editor_dependency(self):
        self.assertEqual(cls("crates/lensweft-editor/src/a.rs")[:2], (BASE | {"studio"}, "targeted"))
    def test_shared_reliability_contracts_reach_native(self):
        for c in ("journal", "queue", "wait"):
            self.assertIn("native_uia", cls(f"crates/lensweft-{c}/src/lib.rs")[0], c)
    def test_uia_and_fixture(self):
        for p in ("test-lab/native-uia/Program.cs", "test-lab/windows/Program.cs"):
            self.assertIn("native_uia", cls(p)[0])
    def test_studio_only(self):
        self.assertEqual(cls("studio/src/model.rs")[:2], (BASE | {"studio"}, "targeted"))
    def test_root_config_full(self):
        for p in ("Cargo.lock", "Cargo.toml", "rust-toolchain.toml", ".github/workflows/windows.yml", "ci/impact.py", "reliability/reference/test_reliability.py"):
            self.assertEqual(cls(p)[1], "full", p)
    def test_unsafe_paths_are_unknown_not_executed(self):
        for p in ("../x", "/etc/passwd", "a/./b", "a//b", "a\\b", "x\ny.md", "docs/audits/$(id).md\x01", ""):
            self.assertEqual(cls(p)[1:2], ("full",), repr(p))
    def test_shell_metacharacters_in_valid_name_are_data(self):
        self.assertEqual(cls("docs/audits/$(touch pwn);`id`.md")[1], "targeted")
    def test_dependency_closure_matches_cargo_metadata(self):
        edges = {}
        for manifest in ("Cargo.toml", "studio/Cargo.toml"):
            env = dict(os.environ, RUSTUP_TOOLCHAIN=os.environ.get("RUSTUP_TOOLCHAIN", ""))
            if not env["RUSTUP_TOOLCHAIN"]: del env["RUSTUP_TOOLCHAIN"]
            out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked", "--manifest-path", os.path.join(ROOT, manifest)],
                                 capture_output=True, check=True, env=env).stdout
            md = json.loads(out)
            members = {p["name"]: os.path.relpath(os.path.dirname(p["manifest_path"]), ROOT) for p in md["packages"]}
            for p in md["packages"]:
                for d in p["dependencies"]:
                    if d.get("path"):
                        dep = os.path.relpath(d["path"], ROOT)
                        edges.setdefault(dep, set()).add(members[p["name"]])
        self.assertTrue(edges, "expected at least one intra-repo path dependency")
        for dep, dependents in edges.items():
            for dd in dependents:
                self.assertLessEqual(cls(f"{dd}/src/x.rs")[0], cls(f"{dep}/src/x.rs")[0], f"{dep} change must select jobs of dependent {dd}")
    def test_never_narrower_than_legacy_path_filters(self):
        legacy = {"native-uia.yml": "native_uia", "windows-studio.yml": "studio"}
        for wf, job in legacy.items():
            text = open(os.path.join(ROOT, ".github/workflows", wf)).read()
            m = re.search(r"  pull_request:\n    paths:\n((?:      - .*\n)+)", text)
            pats = [l.strip()[2:].strip("'\"") for l in m.group(1).splitlines()]
            self.assertTrue(pats)
            for p in pats:
                sample = p.replace("**", "x/y.rs").replace("*", "x")
                self.assertIn(job, cls(sample)[0], f"{wf}: {p}")
    def test_baseline_jobs_always_present(self):
        self.assertLessEqual(BASE, cls("docs/checkpoint.md")[0])

class Rules(unittest.TestCase):
    def write(self, mutate):
        r = json.load(open(RULES_PATH)); mutate(r)
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False); json.dump(r, f); f.close(); self.addCleanup(os.unlink, f.name); return f.name
    def test_malformed_rules_fail_closed(self):
        for m in (lambda r: r.pop("rules"), lambda r: r["rules"][0].update(jobs=["nope"]) or r["rules"][0].pop("full"),
                  lambda r: r.update(baseline=["nope"]), lambda r: r.update(schema_version=9), lambda r: r["rules"].append(dict(r["rules"][0]))):
            with self.assertRaises(impact.RulesError): impact.load_rules(self.write(m))
    def test_cli_exit_2_on_bad_rules(self):
        p = self.write(lambda r: r.pop("jobs"))
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):  # keep the workflow-command annotation out of the real log
            rc = impact.main(["--rules", p, "--event", "push", "--expected-sha", "a" * 40, "--out", os.devnull])
        self.assertEqual(rc, 2); self.assertIn("invalid impact policy", buf.getvalue())

def sh(cwd, *a):
    env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@e", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@e", GIT_CONFIG_GLOBAL=os.devnull)
    return subprocess.run(["git", *a], cwd=cwd, check=True, capture_output=True, text=True, env=env).stdout.strip()

class Diff(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.TemporaryDirectory(); self.addCleanup(self.d.cleanup); self.w = self.d.name
        sh(self.w, "init", "-q", "-b", "main")
        self.put("README.md", "x"); self.put("studio/src/a.rs", "a" * 200); sh(self.w, "add", "-A"); sh(self.w, "commit", "-qm", "base")
        self.base = sh(self.w, "rev-parse", "HEAD")
    def put(self, p, c):
        full = os.path.join(self.w, p); os.makedirs(os.path.dirname(full), exist_ok=True); open(full, "w").write(c)
    def commit(self, msg="c"): sh(self.w, "add", "-A"); sh(self.w, "commit", "-qm", msg); return sh(self.w, "rev-parse", "HEAD")
    def plan(self, event="push", base=None, pr_head="", expected=None):
        head = sh(self.w, "rev-parse", "HEAD")
        return impact.build_plan(rules(), event, expected or head, self.base if base is None else base, pr_head, cwd=self.w)
    def test_rename_out_of_studio_selects_studio(self):
        os.makedirs(os.path.join(self.w, "docs/audits")); sh(self.w, "mv", "studio/src/a.rs", "docs/audits/a.md"); self.commit()
        p = self.plan(); self.assertIn("studio", p["jobs"]); self.assertEqual(p["mode"], "targeted")
    def test_delete_is_seen(self):
        sh(self.w, "rm", "-q", "studio/src/a.rs"); self.commit(); self.assertIn("studio", self.plan()["jobs"])
    def test_docs_only_change_is_baseline(self):
        self.put("README.md", "y"); self.commit(); p = self.plan()
        self.assertEqual((set(p["jobs"]), p["mode"], p["changed_count"]), (BASE, "targeted", 1))
    def test_newline_filename_is_unknown_full(self):
        self.put("weird\nname.md", "z"); self.commit(); self.assertEqual(self.plan()["mode"], "full")
    def test_insufficient_history_or_bad_base_is_full(self):
        self.put("README.md", "y"); self.commit()
        for b in ("", "0" * 40, "f" * 40, "not-a-sha"):
            p = self.plan(base=b); self.assertEqual((p["mode"], p["reasons"]), ("full", ["diff-unavailable"]), b)
    def test_head_mismatch_raises(self):
        with self.assertRaises(impact.IdentityError): self.plan(expected="1" * 40)
    def test_pr_merge_uses_first_parent_and_checks_head_parent(self):
        sh(self.w, "checkout", "-qb", "pr"); self.put("studio/src/b.rs", "b"); prh = self.commit()
        sh(self.w, "checkout", "-q", "main"); self.put("README.md", "main-moved"); self.commit("main")
        sh(self.w, "merge", "-q", "--no-ff", "-m", "merge", "pr")
        p = self.plan(event="pull_request", base="stale" , pr_head=prh)
        self.assertEqual((set(p["jobs"]), p["changed_count"]), (BASE | {"studio"}, 1))  # main's README change is not part of the PR diff
        with self.assertRaises(impact.IdentityError): self.plan(event="pull_request", pr_head="2" * 40)
    def test_plan_binds_tree_and_commit(self):
        p = self.plan(); self.assertEqual(p["tested_tree"], sh(self.w, "rev-parse", "HEAD^{tree}")); self.assertEqual(p["tested_commit"], sh(self.w, "rev-parse", "HEAD"))

class Shadow(unittest.TestCase):
    def runs(self, *names): return {"check_runs": [{"id": i, "name": n, "status": "completed", "conclusion": "success"} for i, n in enumerate(names)]}
    def plan(self, jobs): return {"jobs": jobs}
    def test_match_and_widened(self):
        bad, rows = shadow_compare.compare(self.plan(sorted(ALL)), self.runs("reference", "windows", "fixture"), rules()); self.assertEqual(bad, 0)
        self.assertTrue(any("WIDENED" in r[3] for r in rows))
    def test_plan_narrower_than_legacy_fails(self):
        bad, _ = shadow_compare.compare(self.plan(sorted(BASE)), self.runs("reference", "windows", "fixture", "recovery"), rules()); self.assertEqual(bad, 1)
    def test_selected_job_not_success_fails(self):
        for c in ("failure", "cancelled", "skipped", "neutral", "timed_out"):
            runs = {"check_runs": [{"id": i, "name": n, "status": "completed", "conclusion": c if n == "windows" else "success"} for i, n in enumerate(("reference", "windows", "fixture"))]}
            self.assertEqual(shadow_compare.compare(self.plan(sorted(BASE)), runs, rules())[0], 1, c)
    def test_in_progress_selected_job_fails(self):
        runs = {"check_runs": [{"id": 1, "name": "windows", "status": "in_progress", "conclusion": None}, {"id": 2, "name": "reference", "status": "completed", "conclusion": "success"}, {"id": 3, "name": "fixture", "status": "completed", "conclusion": "success"}]}
        self.assertEqual(shadow_compare.compare(self.plan(sorted(BASE)), runs, rules())[0], 1)
    def test_rerun_newest_attempt_decides(self):
        mk = lambda i, n, c: {"id": i, "name": n, "status": "completed", "conclusion": c}
        base = [mk(1, "reference", "success"), mk(2, "fixture", "success")]
        self.assertEqual(shadow_compare.compare(self.plan(sorted(BASE)), {"check_runs": base + [mk(3, "windows", "success"), mk(4, "windows", "failure")]}, rules())[0], 1)
        self.assertEqual(shadow_compare.compare(self.plan(sorted(BASE)), {"check_runs": base + [mk(3, "windows", "failure"), mk(4, "windows", "success")]}, rules())[0], 0)
    def test_paginated_input_is_accepted(self):
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False); self.addCleanup(os.unlink, f.name)
        f.write(json.dumps({"check_runs": [{"id": 1, "name": "a"}]}) + "\n" + json.dumps({"check_runs": [{"id": 2, "name": "b"}]})); f.close()
        self.assertEqual(len(shadow_compare.load_pages(f.name)["check_runs"]), 2)
    def test_missing_baseline_fails(self):
        bad, _ = shadow_compare.compare(self.plan(sorted(BASE)), self.runs("reference", "windows"), rules()); self.assertEqual(bad, 1)

if __name__ == "__main__": unittest.main()
