import copy, json, os, sys, unittest
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import impact, verify_gate

R = impact.load_rules(os.path.join(os.path.dirname(os.path.abspath(__file__)), "impact_rules.json"))
SHA = "a" * 40
def plan(**kw):
    p = {"schema_version": 1, "policy_version": "1", "policy_sha256": R["_sha256"], "event": "pull_request", "base": "b" * 40, "pr_head": "c" * 40,
         "tested_commit": SHA, "tested_tree": "d" * 40, "mode": "targeted", "jobs": ["fixture", "reference", "windows"], "reasons": [], "unknown_count": 0, "changed_count": 1}
    p.update(kw); return p
OK = {"plan": {"result": "success"}, "selftest": {"result": "success"}}
def ev(p=None, needs=OK, sha=SHA, text=None, rec="same", **kw):
    given = p if p is not None else plan()
    return verify_gate.evaluate(text if text is not None else json.dumps(given), needs, sha, R, ["plan", "selftest"], given if rec == "same" else rec, **kw)

class Gate(unittest.TestCase):
    def fails(self, **kw):
        ok, bad, _ = ev(**kw); self.assertFalse(ok, bad); return bad
    def test_pass(self): self.assertTrue(ev()[0])
    def test_required_job_states_block(self):
        for r in ("failure", "skipped", "cancelled", "timed_out", ""):
            n = copy.deepcopy(OK); n["selftest"]["result"] = r; self.fails(needs=n)
    def test_missing_job_blocks(self):
        for j in OK: n = copy.deepcopy(OK); del n[j]; self.fails(needs=n)
    def test_malformed_needs_blocks(self):
        for n in (None, [], "x", {"plan": "success", "selftest": "success"}): self.fails(needs=n)
    def test_missing_or_malformed_plan_blocks(self):
        for t in ("", "{", "[]", "null", json.dumps({"schema_version": 1})): self.fails(text=t)
    def test_extra_or_missing_plan_keys_block(self):
        p = plan(); p["extra"] = 1; self.fails(p=p); p = plan(); del p["mode"]; self.fails(p=p)
    def test_revision_mismatch_blocks(self): self.fails(sha="e" * 40)
    def test_policy_hash_mismatch_blocks(self): self.fails(p=plan(policy_sha256="0" * 64))
    def test_unknown_job_blocks(self): self.fails(p=plan(jobs=["reference", "windows", "fixture", "evil"]))
    def test_baseline_dropped_blocks(self): self.fails(p=plan(jobs=["reference"]))
    def test_full_with_narrow_jobs_blocks(self): self.fails(p=plan(mode="full"))
    def test_targeted_with_unknown_blocks(self): self.fails(p=plan(unknown_count=2))
    def test_bad_mode_and_schema_block(self): self.fails(p=plan(mode="skip")); self.fails(p=plan(schema_version=2))
    def test_duplicate_jobs_block(self): self.fails(p=plan(jobs=["reference", "reference", "windows", "fixture"]))

    def test_recomputation_missing_blocks(self): self.fails(rec=None)
    def test_artificially_narrowed_plan_detected(self):
        full = plan(mode="full", jobs=sorted(R["jobs"]), reasons=["unknown-paths:1"], unknown_count=1)
        narrowed = plan()  # internally consistent targeted plan, but not what this checkout derives
        bad = self.fails(p=narrowed, rec=full); self.assertTrue(any("independent recomputation" in b for b in bad))
    def test_tree_event_head_base_mismatch_each_detected(self):
        for k, v in (("tested_tree", "e" * 40), ("event", "push"), ("pr_head", "f" * 40), ("base", "1" * 40), ("tested_commit", "2" * 40), ("changed_count", 9)):
            bad = self.fails(p=plan(), rec=plan(**{k: v})); self.assertTrue(any(k in b for b in bad), k)

ORCH_OK = dict(OK, reference={"result": "success"}, windows={"result": "success"}, studio={"result": "skipped"}, native_uia={"result": "skipped"})
BASE_TIP = "b" * 40

class Orchestrated(unittest.TestCase):
    def go(self, needs=ORCH_OK, p=None, tip=BASE_TIP):
        return ev(p=p, needs=needs, orchestrate=True, base_tip=tip)
    def with_(self, **over):
        n = {k: dict(v) for k, v in ORCH_OK.items()}
        for k, v in over.items(): n[k] = {"result": v} if v is not None else None
        return {k: v for k, v in n.items() if v is not None}
    def test_pass(self): self.assertTrue(self.go()[0], self.go()[1])
    def test_selected_job_states_block(self):
        for r in ("failure", "cancelled", "skipped", "timed_out"): self.assertFalse(self.go(self.with_(windows=r))[0], r)
    def test_selected_job_missing_blocks(self): self.assertFalse(self.go(self.with_(reference=None))[0])
    def test_unselected_job_that_ran_blocks(self): self.assertFalse(self.go(self.with_(studio="success"))[0])
    def test_unselected_job_missing_blocks(self): self.assertFalse(self.go(self.with_(native_uia=None))[0])
    def test_full_plan_requires_all(self):
        full = plan(mode="full", jobs=sorted(R["jobs"]), reasons=["unknown-paths:1"], unknown_count=1)
        self.assertFalse(self.go(p=full)[0])  # studio/native skipped although selected
        n = self.with_(studio="success", native_uia="success"); self.assertTrue(self.go(n, p=full)[0])
        n = self.with_(studio="success", native_uia="failure"); self.assertFalse(self.go(n, p=full)[0])
    def test_stale_base_blocks(self):
        ok, bad, _ = self.go(tip="9" * 40); self.assertFalse(ok); self.assertTrue(any("stale" in b for b in bad))
    def test_unavailable_base_tip_blocks_pull_requests(self): self.assertFalse(self.go(tip=None)[0])
    def test_push_event_has_no_base_check(self):
        p = plan(event="push", base="", pr_head=""); self.assertTrue(ev(p=p, needs=ORCH_OK, orchestrate=True, base_tip=None)[0])
    def test_shadow_mode_ignores_caller_results(self): self.assertTrue(ev()[0])

class Rules(unittest.TestCase):
    def test_orchestration_must_cover_every_job_once(self):
        import tempfile, shutil
        for mutate in (lambda o: o.pop("studio"), lambda o: o["windows"].append("studio"), lambda o: o.update(extra=[])):
            with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "impact_rules.json")) as f: r = json.load(f)
            mutate(r["orchestration"])
            with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f: json.dump(r, f)
            self.addCleanup(os.unlink, f.name)
            with self.assertRaises(impact.RulesError): impact.load_rules(f.name)

if __name__ == "__main__": unittest.main()
