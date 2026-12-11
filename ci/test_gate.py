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
def ev(p=None, needs=OK, sha=SHA, text=None):
    return verify_gate.evaluate(text if text is not None else json.dumps(p if p is not None else plan()), needs, sha, R, ["plan", "selftest"])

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

if __name__ == "__main__": unittest.main()
