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
    def test_only_the_two_descriptive_architecture_docs_are_exempt(self):
        self.assertEqual(cls("docs/architecture/ARCHITECTURE.md", "docs/architecture/STUDIO_UI.md"),
                         (BASE, "targeted", ["docs-allowlist"], 0))
        self.assertEqual(cls("docs/architecture/ACTION_FACTORY.md")[:2], (ALL, "full"))
    def test_adr_and_contract_docs_are_full(self):
        for p in ("docs/decisions/0001-x.md", "docs/decisions/sub/a.md", "docs/audits/AUDIT-TEMPLATE.md", "qa/steward/EVIDENCE.md", "qa/steward/PERFORMANCE.md"):
            j, m, r, u = cls(p); self.assertEqual((j, m, u), (ALL, "full", 0), p); self.assertTrue(r and "docs-allowlist" not in r, p)
    def test_governance_and_evidence_are_not_exempt(self):
        for p in ("docs/governance/QUALITY_GATES.md", "AGENTS.md", "docs/audits/evidence/1/after-flush-1.json", "docs/audits/sub/x.md"):
            self.assertEqual(cls(p)[:2], (ALL, "full"), p)
    def test_unknown_path_full(self):
        j, m, r, u = cls("newdir/file.rs"); self.assertEqual((j, m, u), (ALL, "full", 1))
    def test_docs_plus_unknown_is_full(self):
        self.assertEqual(cls("README.md", "mystery.bin")[1], "full")
    def test_editor_dependency(self):
        # Studio consumes the editor and log-trace uses it as a dev-dependency.
        for path in ("crates/lensweft-editor/src/a.rs", "crates/lensweft-editor/Cargo.toml"):
            self.assertEqual(cls(path), (ALL, "targeted", ["editor-crate"], 0), path)
    def test_catalog_reaches_root_and_studio(self):
        for path in ("crates/lensweft-catalog/src/generated.rs", "crates/lensweft-catalog/generate.py",
                     "crates/lensweft-catalog/Cargo.toml"):
            self.assertEqual(cls(path), (ALL, "full", ["catalog-crate"], 0), path)
    def test_log_trace_inherits_test_lab_proofs(self):
        for path in ("test-lab/log-trace/src/lib.rs", "test-lab/log-trace/Cargo.toml"):
            self.assertEqual(cls(path), (BASE | {"native_uia"}, "targeted", ["test-lab"], 0), path)
    def test_transitive_editor_dependencies_cover_both_workspaces(self):
        required = cls("studio/Cargo.toml")[0] | cls("test-lab/log-trace/src/tests.rs")[0]
        self.assertEqual(required, ALL)
        for crate in ("catalog", "publication", "editor"):
            self.assertLessEqual(required, cls(f"crates/lensweft-{crate}/src/lib.rs")[0], crate)
    def test_runtime_and_direct_dependencies_have_explicit_full_coverage(self):
        for crate, mode in (("runtime", "full"), ("catalog", "full"), ("editor", "targeted"), ("wait", "targeted")):
            for path in ("Cargo.toml", "src/lib.rs"):
                self.assertEqual(cls(f"crates/lensweft-{crate}/{path}"), (ALL, mode, [f"{crate}-crate"], 0), crate)
    def test_journal_changes_cover_studio_and_native_recovery(self):
        for path in ("Cargo.toml", "src/read_step.rs"):
            self.assertEqual(cls(f"crates/lensweft-journal/{path}"), (ALL, "targeted", ["journal-crate"], 0), path)
    def test_shared_reliability_contracts_reach_native(self):
        for c in ("journal", "queue", "wait"):
            self.assertIn("native_uia", cls(f"crates/lensweft-{c}/src/lib.rs")[0], c)
    def test_uia_and_fixture(self):
        for p in ("test-lab/native-uia/Program.cs", "test-lab/windows/Program.cs"):
            self.assertIn("native_uia", cls(p)[0])
    def test_studio_only(self):
        self.assertEqual(cls("studio/src/model.rs")[:2], (BASE | {"studio"}, "targeted"))
    def test_dependabot_config_is_baseline_only(self):
        # dependabot.yml only shapes future update proposals; it cannot change PR checks.
        self.assertEqual(cls(".github/dependabot.yml"), (BASE, "targeted", ["docs-allowlist"], 0))
        self.assertEqual(cls(".github/dependabot.yml", "ci/impact.py")[1], "full")
    def test_other_github_paths_stay_full(self):
        for p in (".github/workflows/ci-v2.yml", ".github/actions/x/action.yml", ".github/CODEOWNERS",
                  ".github/dependabot.yaml", ".github/sub/dependabot.yml", ".github/workflows/dependabot.yml"):
            self.assertEqual(cls(p)[:2], (ALL, "full"), p)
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
    def test_never_narrower_than_inherited_legacy_path_filters(self):
        # The path filters the standalone workflows had before the orchestrated cutover; the plan must keep selecting these jobs.
        legacy = {"native_uia": [".github/workflows/native-uia.yml", "crates/lensweft-journal/**", "Cargo.*", "rust-toolchain.toml", "test-lab/**"],
                  "studio": ["studio/**", "crates/lensweft-editor/**", ".github/workflows/windows-studio.yml"]}
        for job, pats in legacy.items():
            for p in pats:
                sample = p.replace("**", "x/y.rs").replace("*", "x")
                self.assertIn(job, cls(sample)[0], f"{job}: {p}")
    def test_baseline_jobs_always_present(self):
        self.assertLessEqual(BASE, cls("docs/checkpoint.md")[0])

class Rules(unittest.TestCase):
    def write(self, mutate):
        with open(RULES_PATH) as f: r = json.load(f)
        mutate(r)
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False); json.dump(r, f); f.close(); self.addCleanup(os.unlink, f.name); return f.name
    def test_malformed_rules_fail_closed(self):
        for m in (lambda r: r["legacy_checks"].update(reference="reference"), lambda r: r["legacy_checks"]["reference"].pop("workflow"), lambda r: r.pop("rules"), lambda r: r["rules"][0].update(jobs=["nope"]) or r["rules"][0].pop("full"),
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
        full = os.path.join(self.w, p); os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w") as f: f.write(c)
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
    def test_gate_recomputation_equals_plan_and_detects_tampering(self):
        import verify_gate
        self.put("studio/src/c.rs", "c"); self.commit(); p = self.plan(); again = self.plan()
        self.assertEqual(p, again)
        ok, bad, _ = verify_gate.evaluate(json.dumps(p), {"plan": {"result": "success"}, "selftest": {"result": "success"}}, p["tested_commit"], rules(), ["plan", "selftest"], again)
        self.assertTrue(ok, bad)
        narrowed = dict(p, jobs=sorted(BASE))  # drop studio: structurally valid, but not what the checkout derives
        ok, bad, _ = verify_gate.evaluate(json.dumps(narrowed), {"plan": {"result": "success"}, "selftest": {"result": "success"}}, p["tested_commit"], rules(), ["plan", "selftest"], again)
        self.assertFalse(ok); self.assertTrue(any("jobs" in b for b in bad))
        self.put("studio/src/d.rs", "d"); self.commit()  # a different tree/commit than the delivered plan
        ok, bad, _ = verify_gate.evaluate(json.dumps(p), {"plan": {"result": "success"}, "selftest": {"result": "success"}}, p["tested_commit"], rules(), ["plan", "selftest"], self.plan())
        self.assertFalse(ok); self.assertTrue(any("tested_tree" in b for b in bad))
    def test_plan_binds_tree_and_commit(self):
        p = self.plan(); self.assertEqual(p["tested_tree"], sh(self.w, "rev-parse", "HEAD^{tree}")); self.assertEqual(p["tested_commit"], sh(self.w, "rev-parse", "HEAD"))

HEAD = "c" * 40
REPO = "o/r"
def mkplan(jobs, event="pull_request", **kw):
    p = {"schema_version": 1, "policy_version": rules()["policy_version"], "policy_sha256": rules()["_sha256"], "event": event, "base": "b" * 40, "pr_head": HEAD if event == "pull_request" else "",
         "tested_commit": "a" * 40 if event == "pull_request" else HEAD, "tested_tree": "d" * 40, "mode": "targeted", "jobs": sorted(jobs), "reasons": [], "unknown_count": 0, "changed_count": 1}
    p.update(kw); return p
def wrun(i, wf, event="pull_request", head=HEAD, repo=REPO):
    return {"id": i, "path": f".github/workflows/{wf}", "event": event, "head_sha": head, "repository": {"full_name": repo}}
def crun(i, wf_id, name, concl="success", status="completed", head=HEAD, app="github-actions"):
    return {"id": i, "name": name, "status": status, "conclusion": concl if status == "completed" else None, "head_sha": head, "app": {"slug": app},
            "details_url": f"https://github.com/o/r/actions/runs/{wf_id}/job/{i}"}
WF = {"reference": (1, "reference.yml"), "windows": (2, "windows.yml"), "fixture": (2, "windows.yml")}
def baseline(**over):
    cr = [crun(10 + i, WF[n][0], n) for i, n in enumerate(("reference", "windows", "fixture"))]
    wr = [wrun(1, "reference.yml"), wrun(2, "windows.yml")]
    return cr, wr

class Shadow(unittest.TestCase):
    def cmp(self, plan, cr, wr, repo=REPO): return shadow_compare.compare(plan, {"check_runs": cr}, {"workflow_runs": wr}, rules(), repo)
    def test_match_and_widened(self):
        cr, wr = baseline(); bad, rows, b = self.cmp(mkplan(ALL), cr, wr); self.assertEqual((bad, b), (0, []))
        self.assertTrue(any("WIDENED" in r[3] for r in rows))
    def test_docs_plan_matches_exactly(self):
        cr, wr = baseline(); self.assertEqual(self.cmp(mkplan(BASE), cr, wr)[0], 0)
    def test_plan_narrower_than_legacy_fails(self):
        cr, wr = baseline(); cr.append(crun(20, 3, "recovery")); wr.append(wrun(3, "native-uia.yml"))
        self.assertEqual(self.cmp(mkplan(BASE), cr, wr)[0], 1)
    def test_missing_baseline_fails(self):
        cr, wr = baseline(); self.assertEqual(self.cmp(mkplan(BASE), cr[:2], wr)[0], 1)
    def test_selected_job_not_success_fails(self):
        for c in ("failure", "cancelled", "skipped", "neutral", "timed_out"):
            cr, wr = baseline(); cr[1] = crun(11, 2, "windows", c); self.assertEqual(self.cmp(mkplan(BASE), cr, wr)[0], 1, c)
    def test_in_progress_selected_job_fails(self):
        cr, wr = baseline(); cr[1] = crun(11, 2, "windows", status="in_progress"); self.assertEqual(self.cmp(mkplan(BASE), cr, wr)[0], 1)
    def test_rerun_newest_attempt_decides(self):
        cr, wr = baseline(); self.assertEqual(self.cmp(mkplan(BASE), cr + [crun(50, 2, "windows", "failure")], wr)[0], 1)
        cr, wr = baseline(); cr[1] = crun(11, 2, "windows", "failure"); self.assertEqual(self.cmp(mkplan(BASE), cr + [crun(50, 2, "windows")], wr)[0], 0)
    def test_stale_evidence_for_other_head_rejected(self):
        cr, wr = baseline(); cr[0] = crun(10, 1, "reference", head="9" * 40)
        bad, _, b = self.cmp(mkplan(BASE), cr, wr); self.assertTrue(b); self.assertGreater(bad, 0)
    def test_workflow_run_for_other_head_repo_or_event_rejected(self):
        for w in (wrun(2, "windows.yml", head="9" * 40), wrun(2, "windows.yml", repo="evil/r"), wrun(2, "windows.yml", event="push")):
            cr, wr = baseline(); wr[1] = w; bad, _, b = self.cmp(mkplan(BASE), cr, wr); self.assertTrue(b); self.assertGreater(bad, 0)
    def test_check_name_from_wrong_workflow_not_accepted(self):
        cr, wr = baseline(); wr[1] = wrun(2, "other.yml")  # checks named windows/fixture produced by a different workflow file
        self.assertEqual(self.cmp(mkplan(BASE), cr, wr)[0], 2)
    def test_unattributable_or_non_actions_check_not_counted(self):
        cr, wr = baseline(); cr[1]["details_url"] = "https://example.com/x"; self.assertEqual(self.cmp(mkplan(BASE), cr, wr)[0], 1)
        cr, wr = baseline(); cr[1] = crun(11, 2, "windows", app="evil-app"); self.assertEqual(self.cmp(mkplan(BASE), cr, wr)[0], 1)
    def test_wrong_repo_argument_rejected(self):
        cr, wr = baseline(); self.assertGreater(self.cmp(mkplan(BASE), cr, wr, repo="x/y")[0], 0)
    def test_plan_policy_hash_and_keys_bound(self):
        cr, wr = baseline(); self.assertGreater(self.cmp(mkplan(BASE, policy_sha256="0" * 64), cr, wr)[0], 0)
        p = mkplan(BASE); del p["mode"]; self.assertGreater(self.cmp(p, cr, wr)[0], 0)
    def test_push_binds_to_tested_commit(self):
        cr, wr = baseline(); wr = [dict(w, event="push") for w in wr]; self.assertEqual(self.cmp(mkplan(BASE, event="push"), cr, wr)[0], 0)
        self.assertGreater(self.cmp(mkplan(BASE, event="push", tested_commit="8" * 40), cr, wr)[0], 0)
    def test_paginated_input_is_accepted(self):
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False); self.addCleanup(os.unlink, f.name)
        f.write(json.dumps({"check_runs": [{"id": 1}]}) + "\n" + json.dumps({"check_runs": [{"id": 2}]})); f.close()
        self.assertEqual(len(shadow_compare.load_pages(f.name, "check_runs")["check_runs"]), 2)



class StudioCutover(unittest.TestCase):
    def test_opt_in_is_exact_and_main_pull_request_only(self):
        from unittest.mock import patch

        for event, base, flag, enabled in (
            ("pull_request", "main", "true", True),
            ("pull_request", "main", "false", False),
            ("pull_request", "main", "TRUE", False),
            ("pull_request", "release", "true", False),
            ("push", "main", "true", False),
            ("workflow_dispatch", "main", "true", False),
        ):
            with self.subTest(event=event, base=base, flag=flag), patch.dict(
                os.environ, {"CI_STUDIO_ONLY_CUTOVER": flag, "BASE_REF": base}
            ):
                self.assertEqual(impact.studio_cutover_enabled(event), enabled)

if __name__ == "__main__": unittest.main()
