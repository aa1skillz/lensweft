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

if __name__ == "__main__": unittest.main()
