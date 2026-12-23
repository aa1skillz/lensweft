import glob, os, re, unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FILES = sorted(glob.glob(os.path.join(ROOT, ".github", "workflows", "*.yml")))

def read(p):
    with open(p, encoding="utf-8") as f: return f.read()

class WorkflowPolicy(unittest.TestCase):
    def each(self):
        self.assertTrue(FILES)
        for p in FILES: yield os.path.basename(p), read(p)
    def test_default_token_is_read_only(self):
        for n, t in self.each():
            self.assertRegex(t, r"(?m)^permissions:\n  contents: read\n", n)
            self.assertNotRegex(t, r"(?m)^\s+(contents|id-token|attestations|packages|actions|checks|pull-requests|issues): write", n)
    def test_no_privileged_triggers_or_secrets(self):
        for n, t in self.each():
            self.assertNotIn("pull_request_target", t, n); self.assertNotIn("workflow_run:", t, n)
            self.assertNotRegex(t, r"\$\{\{\s*secrets\.", n)
    def test_every_external_action_is_pinned_to_a_full_sha(self):
        for n, t in self.each():
            for m in re.finditer(r"(?m)^\s*(?:- )?uses:\s*(\S+)", t):
                ref = m.group(1)
                if ref.startswith("./"): continue
                self.assertRegex(ref, r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$", f"{n}: {ref}")
    def test_checkouts_do_not_persist_credentials(self):
        seen = 0
        for n, t in self.each():
            for m in re.finditer(r"(?m)^( *)- uses: actions/checkout@[^\n]*\n((?:\1  [^\n]*\n)*)", t):
                seen += 1; self.assertIn("persist-credentials: false", m.group(2), n)
        self.assertGreater(seen, 5)
    def test_required_proofs_cannot_hide_failure(self):
        for n, t in self.each(): self.assertNotIn("continue-on-error", t, n)
    def test_no_untrusted_text_interpolated_into_scripts(self):
        bad = re.compile(r"\$\{\{\s*github\.(event\.(pull_request|issue|comment|head_commit|commits)\.(title|body|head\.ref|head\.label|message|author)|head_ref)")
        for n, t in self.each():
            for blk in re.finditer(r"(?m)^\s*run:[^\n]*(?:\n(?:\s{10,}[^\n]*|\s*))*", t):
                self.assertIsNone(bad.search(blk.group(0)), f"{n}: untrusted value in run script")
    def test_every_job_has_a_timeout(self):
        for n, t in self.each():
            jobs = re.split(r"(?m)^jobs:\n", t)[1]
            for m in re.finditer(r"(?m)^  ([\w-]+):\n((?:    .*\n|\n)*)", jobs):
                body = m.group(2)
                if re.search(r"(?m)^    uses:", body): continue  # called workflows own their timeouts
                self.assertIn("timeout-minutes:", body, f"{n}: job {m.group(1)}")

    def test_cutover_triggers(self):
        wf = {os.path.basename(p): read(p) for p in FILES}
        for n in ("reference.yml", "windows.yml", "windows-studio.yml", "native-uia.yml"):
            on = re.search(r"(?ms)^on:\n(.*?)^permissions:", wf[n]).group(1)
            self.assertIn("workflow_call:", on, n); self.assertNotRegex(on, r"(?m)^  (pull_request|push|schedule):", n)
        ci_on = re.search(r"(?ms)^on:\n(.*?)^permissions:", wf["ci.yml"]).group(1)
        self.assertIn("workflow_dispatch:", ci_on); self.assertNotRegex(ci_on, r"(?m)^  (pull_request|push|schedule):")
        v2_on = re.search(r"(?ms)^on:\n(.*?)^permissions:", wf["ci-v2.yml"]).group(1)
        self.assertRegex(v2_on, r"(?m)^  pull_request:"); self.assertRegex(v2_on, r"(?m)^  push:")
        self.assertNotIn("inputs.orchestrate", wf["ci.yml"]); self.assertIn("ORCHESTRATE: 'true'", wf["ci.yml"])
    def test_ci_entry_calls_every_workflow_and_studio_gets_the_merge_commit(self):
        t = read(os.path.join(ROOT, ".github", "workflows", "ci.yml"))
        for wf in ("reference.yml", "windows.yml", "windows-studio.yml", "native-uia.yml"): self.assertIn(f"uses: ./.github/workflows/{wf}", t)
        self.assertRegex(t, r"windows-studio\.yml\n    with:\n      ref: \$\{\{ github\.sha \}\}")
        self.assertIn("needs: [plan, selftest, reference, windows, studio, native_uia]", t)

    def test_dependency_caches_are_written_only_by_main(self):
        # Untrusted PR code must never write a cache that trusted runs later restore.
        seen = 0
        for n, t in self.each():
            for step in re.split(r"(?m)^      - ", t)[1:]:
                if "Swatinem/rust-cache" in step:
                    seen += 1
                    self.assertRegex(step, r"(?m)^\s+uses: Swatinem/rust-cache@[0-9a-f]{40}\b", n)
                    self.assertRegex(step, r"save-if: \$\{\{ github\.ref == 'refs/heads/main'(?: && inputs\.group == 'foundation')? \}\}", n)
        self.assertGreaterEqual(seen, 3)

    def test_studio_gpui_test_target_dir_is_covered_by_its_own_cache_entry(self):
        t = read(os.path.join(ROOT, ".github", "workflows", "windows-studio.yml"))
        dirs = re.findall(r"--target-dir (\S+)", t)
        self.assertEqual(len(dirs), 1)
        # rust-cache joins the target onto the workspace root, so it must be a plain relative name under `studio`.
        self.assertRegex(dirs[0], r"^[A-Za-z0-9_-]+$")
        self.assertIn(f"workspaces: studio -> {dirs[0]}\n", t)
        # The directory holds ~1 GB of build output inside the lensweft-studio package root: it must never be committed.
        self.assertIn(f"/studio/{dirs[0]}/\n", read(os.path.join(ROOT, ".gitignore")))
        # A distinct key keeps the existing `studio` entry valid; without one a full-key hit never saves the new directory.
        self.assertRegex(t, r"workspaces: studio -> " + re.escape(dirs[0]) + r"\n\s+key: gpui-tests-v\d+\n")
        # The release-profile overrides stay confined to the test invocation (shipping build unchanged).
        self.assertEqual(t.count("profile.release.package.gpui.debug-assertions=true"), 1)
        build = t[t.index("cargo build --release --locked --offline"):]
        self.assertNotIn("--config", build.split("\n", 1)[0])

    def test_nightly_is_main_only(self):
        t = read(os.path.join(ROOT, ".github", "workflows", "nightly.yml"))
        jobs = re.split(r"(?m)^jobs:\n", t)[1]
        for m in re.finditer(r"(?m)^  ([\w-]+):\n((?:    .*\n|\n)*)", jobs):
            self.assertIn("github.ref == 'refs/heads/main'", m.group(2), f"nightly job {m.group(1)}")
        self.assertIn("PASS_NOT_CURRENT", t)

if __name__ == "__main__": unittest.main()
