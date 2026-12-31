"""CI V2 regression tests. The hosted shadow is a separate qualification."""
import copy
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent / "v2"))
import gate
import policy
import run_tests
from run_tests import commit_parents, logfile_results, reconcile_output

SHA = "a" * 40
BASE = "b" * 40
HEAD = "c" * 40


class WindowsRootBuildParity(unittest.TestCase):
    def test_deterministic_flags_keep_paths_with_spaces_as_single_arguments(self):
        left = {"CARGO_BUILD_TARGET": "x86_64-pc-windows-msvc"}
        right = left.copy()
        for child in (left, right):
            run_tests.configure_windows_root_build(child, "D:/a/source root", "C:/cargo home")
        self.assertEqual(left, right)
        self.assertEqual(left["CARGO_INCREMENTAL"], "0")
        self.assertEqual(left["CARGO_ENCODED_RUSTFLAGS"].split("\x1f"), [
            "--remap-path-prefix=D:/a/source root=/lensweft-src",
            "--remap-path-prefix=C:/cargo home=/lensweft-cargo",
            "-Clink-arg=/Brepro", "-Clink-arg=/INCREMENTAL:NO", "-Clink-arg=/PDBALTPATH:%_PDB%",
        ])

    def test_conflicting_codegen_inputs_fail_before_compilation(self):
        target = {"CARGO_BUILD_TARGET": "x86_64-pc-windows-msvc"}
        for name, value in (
            ("CARGO_BUILD_TARGET", "x86_64-unknown-linux-gnu"),
            ("RUSTFLAGS", "-Cdebug-assertions=no"),
            ("CARGO_ENCODED_RUSTFLAGS", "-Clink-arg=/INCREMENTAL"),
            ("CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS", "-Copt-level=2"),
            ("CARGO_INCREMENTAL", "1"),
        ):
            with self.subTest(name=name), self.assertRaises(ValueError):
                run_tests.configure_windows_root_build(dict(target, **{name: value}), "src", "cache")

    def test_real_path_mismatch_is_not_hidden_by_normalizing_receipt_flags(self):
        def flags_digest(root):
            env = {"CARGO_BUILD_TARGET": "x86_64-pc-windows-msvc"}
            run_tests.configure_windows_root_build(env, root, "cache")
            return hashlib.sha256(env["CARGO_ENCODED_RUSTFLAGS"].encode()).hexdigest()
        self.assertNotEqual(flags_digest("D:/original"), flags_digest("E:/other"))


class CommittedDigest(unittest.TestCase):
    def test_lock_digest_ignores_checkout_line_ending_conversion(self):
        lf = b'version = 4\n\n[[package]]\nname = "a"\n'
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            git = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "core.autocrlf=true"]
            subprocess.run(["git", "init", "-q", directory], check=True)
            (root / ".gitattributes").write_text("* text=auto\n")
            (root / "Cargo.lock").write_bytes(lf)
            subprocess.run(git + ["add", "."], cwd=root, check=True)
            subprocess.run(git + ["commit", "-qm", "fixture"], cwd=root, check=True)
            (root / "Cargo.lock").unlink()
            subprocess.run(git + ["checkout", "--", "Cargo.lock"], cwd=root, check=True)
            crlf = (root / "Cargo.lock").read_bytes()
            self.assertEqual(crlf, lf.replace(b"\n", b"\r\n"), "fixture must reproduce the Windows checkout")
            self.assertEqual(policy.committed_sha256("Cargo.lock", root), hashlib.sha256(lf).hexdigest())
            self.assertNotEqual(hashlib.sha256(crlf).hexdigest(), hashlib.sha256(lf).hexdigest())


class Planner(unittest.TestCase):
    def test_windows_rust_timeout_budget_has_exact_queue_shards(self):
        # main 07a5195 gives the independent Baseline 180 minutes; the Queue shards keep 90, the rest 60.
        workflow = (policy.ROOT / ".github/workflows/ci-v2-rust.yml").read_text(encoding="utf-8")
        expression, = re.findall(r"(?m)^    timeout-minutes: (.+)$", workflow)
        budget = re.fullmatch(
            r"\$\{\{ inputs\.group == 'baseline' && ([0-9]+) \|\| \((.+)\) && ([0-9]+) \|\| ([0-9]+) \}\}", expression)
        self.assertIsNotNone(budget, expression)
        baseline, condition, sharded, ordinary = budget.groups()
        groups = []
        for term in condition.split(" || "):
            selector = re.fullmatch(r"inputs\.group == '([a-z0-9_]+)'", term)
            self.assertIsNotNone(selector, term)
            groups.append(selector.group(1))
        self.assertEqual(len(groups), len(set(groups)), "duplicate timeout group")
        self.assertEqual(set(groups), set(policy.QUEUE_SHARDS))
        self.assertEqual((int(baseline), int(sharded), int(ordinary)), (180, 90, 60))
        for other in ("baseline", "oracle", "foundation", "journal", "runtime", "queue", "queue_4"):
            with self.subTest(other=other):
                self.assertNotIn(other, groups)

    def test_actual_cargo_metadata_has_root_and_studio_edges(self):
        locations, reverse = policy.graph(policy.ROOT)
        self.assertIn("lensweft-runtime", reverse["lensweft-wait"])
        self.assertIn("lensweft-studio", reverse["lensweft-runtime"])
        self.assertIn("lensweft-queue", reverse["lensweft-journal"])
        self.assertEqual(set(locations.values()), set(policy.INVENTORY["packages"]))
        closure = policy.affected({"lensweft-publication"}, reverse)
        self.assertGreaterEqual(closure, {
            "lensweft-publication", "lensweft-editor", "lensweft-runtime",
            "lensweft-queue", "lensweft-log-trace", "lensweft-studio",
        })

    def plan(self, paths, *, event="pull_request", profile="shadow", graph_error=False, parents=None):
        replacements = {
            "changed_paths": lambda *_: paths,
            "build_plan": lambda *_a, **_kw: {
                "base": BASE, "pr_head": HEAD, "tested_tree": "d" * 40, "reasons": [],
            },
            "git": lambda verb, *_a, **_kw: (
                (" ".join(parents or [SHA, BASE, HEAD])).encode() if verb == "rev-list" else b""
            ),
        }
        graph = policy.graph(policy.ROOT)
        with patch.multiple(policy.impact, **replacements), patch.object(
            policy, "graph", side_effect=OSError if graph_error else None, return_value=graph,
        ):
            return policy.plan(event, SHA, BASE, HEAD, profile)

    def test_main_push_always_selects_shadow_including_baseline_and_oracle(self):
        with patch.dict(os.environ, {
            "GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/heads/main",
            "GITHUB_SHA": SHA, "BASE": BASE, "PR_HEAD": "", "PROFILE": "studio-only",
            "CI_STUDIO_ONLY_CUTOVER": "true",
        }, clear=True), patch.object(policy, "plan", wraps=policy.plan) as planner:
            with patch.object(policy.impact, "build_plan", return_value={
                "base": BASE, "pr_head": "", "tested_tree": "d" * 40, "reasons": [],
            }), patch.object(policy.impact, "changed_paths", return_value=["studio/src/adaptive.rs"]):
                result = policy.from_env()
            planner.assert_called_once_with("push", SHA, BASE, "", "shadow")
            self.assertEqual(result["tier"], "full")
            self.assertEqual(set(result["required"]), set(policy.FULL) | {"baseline"})
            for env in ({"GITHUB_REF": "refs/heads/other"}, {"PR_HEAD": HEAD}):
                with self.subTest(env=env), patch.dict(os.environ, env):
                    with self.assertRaisesRegex(policy.impact.IdentityError, "push qualification"):
                        policy.from_env()

    def test_flow_layout_is_a_foundation_harness_and_studio_dependency(self):
        locations, reverse = policy.graph(policy.ROOT)
        crate = "lensweft-flow-layout"
        self.assertEqual(locations[f"crates/{crate}"], crate)
        self.assertEqual(reverse[crate], {"lensweft-studio"})
        self.assertEqual(policy.INVENTORY["packages"][crate], "foundation")
        paths = [f"crates/{crate}/src/routing.rs"]
        rules = policy.impact.load_rules(policy.ROOT / "ci/impact_rules.json")
        jobs, mode, _, unknown = policy.impact.classify(paths, rules)
        self.assertEqual((set(jobs), mode, unknown),
                         ({"reference", "windows", "fixture", "studio"}, "targeted", 0))
        selective = self.plan(paths, profile="selective")
        self.assertEqual(set(selective["required"]), policy.FAST | {"foundation", "studio"})
        mixed = self.plan(paths + ["studio/src/adaptive.rs"], profile="studio-only")
        self.assertEqual(mixed["tier"], "full")
        self.assertIn("oracle", mixed["required"])
        shadow = self.plan(paths, profile="shadow")
        self.assertTrue({"foundation", "studio", "oracle", "baseline"} <= set(shadow["required"]))

    def test_shadow_never_uses_the_fast_or_affected_set_for_execution(self):
        docs = self.plan(["README.md"])
        self.assertEqual(docs["tier"], "fast")
        self.assertEqual(set(docs["selected"]), policy.FAST)
        affected = self.plan([
            "crates/lensweft-journal/src/lib.rs", "crates/lensweft-wait/tests/actions.rs",
        ])
        self.assertEqual(affected["tier"], "affected")
        self.assertGreaterEqual(set(affected["selected"]),
                                {"journal", "runtime", "studio", "native_uia"} | set(policy.QUEUE_SHARDS))
        self.assertEqual(affected["required"], docs["required"])
        self.assertTrue({"baseline"} | set(policy.QUEUE_SHARDS) <= set(docs["required"]))

    def test_dependabot_config_only_needs_the_fast_tier(self):
        plan = self.plan([".github/dependabot.yml"], profile="selective")
        self.assertEqual((plan["tier"], set(plan["required"])), ("fast", policy.FAST))
        self.assertEqual(self.plan([".github/dependabot.yml", ".github/workflows/ci.yml"],
                                   profile="selective")["tier"], "full")
        self.assertTrue({"baseline"} | set(policy.QUEUE_SHARDS)
                        <= set(self.plan([".github/dependabot.yml"])["required"]))

    def test_conservative_full_profiles_and_fallbacks(self):
        for paths in (
            None, ["new-shared-input"], ["crates/lensweft-editor/Cargo.toml"],
            ["studio/Cargo.lock"], [".github/workflows/ci.yml"], ["ci/v2/run_tests.py"],
            ["crates/lensweft-editor/src/input.json"], ["x\\y.rs"],
        ):
            with self.subTest(paths=paths):
                self.assertEqual(self.plan(paths)["tier"], "full")
        self.assertEqual(self.plan(["README.md"], graph_error=True)["tier"], "full")
        for profile in ("nightly", "release"):
            full = self.plan([], event="workflow_dispatch", profile=profile)
            self.assertEqual(full["tier"], "full")
            self.assertIn("advisories", full["required"])
            self.assertNotIn("baseline", full["required"])

    def test_pr_parents_and_profile_are_fail_closed(self):
        with self.assertRaises(policy.impact.IdentityError):
            self.plan(["README.md"], parents=[SHA, HEAD, BASE])
        with self.assertRaises(policy.impact.IdentityError):
            self.plan(["README.md"], parents=[SHA, HEAD])
        with self.assertRaisesRegex(ValueError, "profile"):
            self.plan(["README.md"], profile="typo")

    def test_opt_in_selective_and_full_fallback(self):
        docs = self.plan(["README.md"], profile="selective")
        self.assertEqual(set(docs["required"]), policy.FAST)
        studio = self.plan(["studio/src/studio.rs"], profile="selective")
        self.assertIn("studio", studio["required"])  # PR188 RED must remain selected
        self.assertTrue(set(policy.QUEUE_SHARDS).isdisjoint(studio["required"]))
        for paths in (["Cargo.lock"], ["crates/lensweft-editor/Cargo.toml"],
                      ["unknown/shared"], ["ci/v2/policy.py"]):
            self.assertEqual(set(self.plan(paths, profile="selective")["required"]),
                             set(self.plan(paths, profile="full")["required"]))
        fallback = self.plan(["README.md"], profile="selective", graph_error=True)
        self.assertEqual(fallback["tier"], "full")
        self.assertTrue(policy.FULL - {"oracle"} <= set(fallback["required"]))
        for path in ("crates/lensweft-queue/src/lib.rs",
                     "crates/lensweft-queue/tests/format5_oracle.rs",
                     "crates/lensweft-journal/src/lib.rs"):
            module = self.plan([path], profile="selective")
            self.assertTrue({"native_uia"} | set(policy.QUEUE_SHARDS) <= set(module["required"]))
            with patch.object(Path, "is_file", return_value=True):
                self.assertIn("oracle", self.plan([path], profile="selective")["required"])
        with self.assertRaises(policy.impact.IdentityError):
            self.plan(["README.md"], profile="selective", parents=[SHA, HEAD, BASE])

    def test_studio_texts_icons_and_architecture_docs_do_not_widen_a_studio_change(self):
        assets = ["studio/README.md", "studio/locales/en.json", "studio/locales/vi.json",
                  "studio/assets/icons/add.svg", "studio/src/camera/footer_icons/scan.svg"]
        docs = ["docs/architecture/ARCHITECTURE.md", "docs/architecture/STUDIO_UI.md"]
        for paths in (*([path] for path in assets), ["studio/src/camera.rs", *assets, *docs]):
            with self.subTest(paths=paths):
                plan = self.plan(paths, profile="selective")
                self.assertEqual((plan["tier"], set(plan["required"])),
                                 ("affected", policy.FAST | {"studio"}))
        self.assertEqual(set(self.plan(docs, profile="selective")["required"]), policy.FAST)
        # An asset never narrows what another path of the same change needs.
        self.assertIn("runtime", self.plan(
            [*assets, "crates/lensweft-wait/src/lib.rs"], profile="selective")["required"])
        # Runtime tests embed the samples. The rest has other readers or none reviewed.
        for path in ("studio/samples/read-csv.lwflow", "studio/locales/compiler.rs", "studio/build.rs",
                     "studio/assets/app.ico", "studio/src/workbench/layout-vectors.json",
                     "studio/kit/prepare.py", "docs/architecture/ACTION_FACTORY.md"):
            with self.subTest(path=path):
                plan = self.plan(["studio/src/camera.rs", path], profile="selective")
                self.assertEqual(plan["tier"], "full")
                self.assertIn("oracle", plan["required"])
        self.assertEqual(self.plan(assets, profile="studio-only")["tier"], "full")

    def test_nothing_outside_studio_reads_its_texts_and_icons(self):
        reader = re.compile(r"studio/(?:README|locales|assets|src/[\w/-]*\.svg)")
        for source in (*policy.ROOT.glob("crates/**/*.rs"), *policy.ROOT.glob("test-lab/**/*.rs")):
            self.assertIsNone(reader.search(source.read_text(encoding="utf-8")), source)

    def test_stale_base_rejected_in_selective_gate(self):
        expected = self.plan(["README.md"], profile="selective")
        gate.verify_base_tip(expected, "main", [BASE, "refs/heads/main"])
        for tip in ([], [HEAD, "refs/heads/main"], [BASE, "refs/heads/other"]):
            with self.assertRaisesRegex(ValueError, "stale"):
                gate.verify_base_tip(expected, "main", tip)

    def test_studio_only_rollout_eligibility_and_full_fallback(self):
        for paths in (["studio/src/adaptive.rs"],
                      ["studio/src/studio.rs", "studio/src/file_form/typed_editors.rs"]):
            plan = self.plan(paths, profile="studio-only")
            self.assertEqual(set(plan["required"]), {"reference", "windows", "studio"})
            self.assertEqual(plan["tier"], "affected")
        for paths in (None, [], ["README.md"], ["studio/Cargo.lock"],
                      ["studio/src/adaptive.rs", "README.md"],
                      ["studio/src/adaptive.rs", "crates/lensweft-editor/src/lib.rs"],
                      ["studio/src/adaptive.rs", "unknown.rs"],
                      ["studio/src/../shared.rs"], ["studio/src/input.json"],
                      ["crates/lensweft-queue/tests/format5_oracle.rs"]):
            with self.subTest(paths=paths):
                plan = self.plan(paths, profile="studio-only")
                self.assertEqual(plan["tier"], "full")
                self.assertEqual(set(plan["required"]), set(self.plan(paths, profile="full")["required"]))
                self.assertIn("oracle", plan["required"])
        self.assertEqual(self.plan(["studio/src/adaptive.rs"], profile="studio-only", graph_error=True)["tier"], "full")
        self.assertEqual(self.plan(["studio/src/adaptive.rs"], profile="studio-only", event="workflow_dispatch")["tier"], "full")
        with self.assertRaises(policy.impact.IdentityError):
            self.plan(["studio/src/adaptive.rs"], profile="studio-only", parents=[SHA, HEAD, BASE])

    def test_studio_only_nonregular_entry_and_missing_oracle(self):
        # Existing helper overrides impact.git, so override its raw diff through
        # a direct call with the same explicit synthetic identity fixtures.
        replacements = {
            "changed_paths": lambda *_: ["studio/src/adaptive.rs"],
            "build_plan": lambda *_a, **_kw: {"base": BASE, "pr_head": HEAD, "tested_tree": "d"*40, "reasons": []},
            "git": lambda verb, *_a, **_kw: ((" ".join([SHA,BASE,HEAD])).encode() if verb == "rev-list" else b":100644 120000 a b M\0studio/src/adaptive.rs\0"),
        }
        with patch.multiple(policy.impact, **replacements):
            result = policy.plan("pull_request", SHA, BASE, HEAD, "studio-only")
            self.assertEqual(result["tier"], "full")
            self.assertIn("oracle", result["required"])
        with patch.object(Path, "is_file", return_value=False), patch.object(Path, "exists", return_value=True):
            with self.assertRaisesRegex(ValueError, "Oracle missing"):
                self.plan(["studio/src/adaptive.rs"], profile="studio-only")

    def test_git_diff_detects_both_sides_of_rename(self):
        with tempfile.TemporaryDirectory() as directory:
            def git(*args):
                return subprocess.check_output(["git", *args], cwd=directory).decode().strip()

            git("init", "-q")
            git("config", "user.name", "CI fixture")
            git("config", "user.email", "ci@example.invalid")
            old, new = (Path(directory) / name for name in ("runtime.rs", "studio.rs"))
            old.write_text("fn stable() {}\n")
            git("add", ".")
            git("commit", "-qm", "base")
            base = git("rev-parse", "HEAD")
            old.rename(new)
            git("add", "-A")
            git("commit", "-qm", "renamed")
            self.assertEqual(set(policy.impact.changed_paths(base, git("rev-parse", "HEAD"), directory)),
                             {"runtime.rs", "studio.rs"})


    def test_shallow_checkout_retains_exact_commit_parents(self):
        with tempfile.TemporaryDirectory() as directory:
            origin = Path(directory) / "origin"
            origin.mkdir()
            def git(*args):
                return subprocess.check_output(["git", "-C", str(origin), *args]).decode().strip()

            git("init", "-q")
            git("config", "user.name", "CI fixture")
            git("config", "user.email", "ci@example.invalid")
            git("commit", "--allow-empty", "-qm", "base")
            base = git("rev-parse", "HEAD")
            git("commit", "--allow-empty", "-qm", "head")
            shallow = Path(directory) / "shallow"
            subprocess.run(["git", "clone", "-q", "--depth=1", origin.as_uri(), str(shallow)], check=True)
            self.assertEqual(subprocess.check_output(
                ["git", "show", "-s", "--format=%P", "HEAD"], cwd=shallow,
            ).strip(), b"")
            cwd = Path.cwd()
            try:
                os.chdir(shallow)
                self.assertEqual(commit_parents(), [base])
            finally:
                os.chdir(cwd)


class QueueAssignment(unittest.TestCase):
    def test_locked_queue_manifest_assigns_every_harness_once(self):
        queue = policy.members(policy.ROOT)["lensweft-queue"]
        keys = {}
        for target in queue["targets"]:
            if target["test"]:
                kind, = target["kind"]
                name = target["name"]
                key = f"lensweft-queue:{kind}:{name}"
                owner = policy.harness_group("lensweft-queue", kind, name)
                self.assertNotIn(key, keys)
                keys[key] = owner
                if name == "format5_oracle":
                    self.assertEqual(owner, "oracle")
                else:
                    digest = hashlib.sha256(key.encode()).digest()
                    self.assertEqual(owner, policy.QUEUE_TARGET_OVERRIDES.get(key, policy.QUEUE_SHARDS[digest[0] % 3]))
        self.assertEqual(set(keys.values()) - {"oracle"}, set(policy.QUEUE_SHARDS))

    def test_runner_rejects_executable_drift_before_or_after_execution(self):
        for phase in ("before execution", "after execution"):
            with (self.subTest(phase=phase), tempfile.TemporaryDirectory() as directory):
                root = Path(directory)
                executable = root / "admission.exe"
                executable.write_bytes(b"before")
                key = "lensweft-queue:test:admission"
                group = policy.harness_group("lensweft-queue", "test", "admission")
                (root / "inventory.json").write_text(json.dumps({"group": group, "binaries": {
                    executable.name: {"key": key, "group": group, "features": [], "executable": str(executable),
                                      "queue_binary": hashlib.sha256(b"before").hexdigest()}
                }}), encoding="utf-8")

                def listing(*_):
                    if phase == "before execution":
                        executable.write_bytes(b"changed")
                    return ["one"], []

                def execute(*_):
                    executable.write_bytes(b"changed")
                    return 0, ""

                with (patch.dict(os.environ, {"CI_V2_SESSION": directory}),
                      patch.object(run_tests, "harness_cases", side_effect=listing),
                      patch.object(run_tests, "execute", side_effect=execute) as child):
                    with self.assertRaisesRegex(ValueError, phase):
                        run_tests.run_harness([str(executable)])
                    self.assertEqual(child.call_count, int(phase == "after execution"))
                    self.assertEqual(list(root.glob("*.json")), [root / "inventory.json"])

    def test_oracle_and_studio_remain_distinct(self):
        self.assertEqual(policy.harness_group("lensweft-queue", "test", "format5_oracle"), "oracle")
        self.assertEqual(policy.harness_group("lensweft-studio", "bin", "lensweft-studio"), "studio")
        self.assertNotEqual(policy.harness_group("other", "test", "format5_oracle"), "oracle")


class Coverage(unittest.TestCase):
    source = {"commit": SHA, "tree": BASE, "parents": [BASE, HEAD], "run": "1", "attempt": "2"}
    groups = {
        "foundation": "lensweft-catalog:lib:lensweft_catalog",
        "journal": "lensweft-journal:lib:lensweft_journal",
        **{
            policy.harness_group("lensweft-queue", kind, name): f"lensweft-queue:{kind}:{name}"
            for kind, name in (("test", "admission"), ("test", "employee_save"), ("test", "claims"))
        },
        "runtime": "lensweft-runtime:lib:lensweft_runtime",
        "oracle": "lensweft-queue:test:format5_oracle",
        "studio": "lensweft-studio:bin:lensweft-studio",
    }

    def evidence(self):
        self.assertTrue(set(policy.QUEUE_SHARDS) <= self.groups.keys())
        expected = {
            "required": [*self.groups, "baseline", "reference", "windows", "native_uia"],
            "oracle_present": True,
        }
        receipts = {}
        for group in [*self.groups, "baseline"]:
            rows = []
            for owner, key in self.groups.items():
                if (owner == "studio") != (group == "studio"):
                    continue
                selected = group in {owner, "baseline"}
                tests = ["example"]
                if owner == "oracle":
                    tests = policy.INVENTORY["f4_oracle"]["tests"]
                cases = [[name, "ok"] for name in tests]
                cases += [[name, "ignored"] for name in policy.INVENTORY["ignored"].get(key, [])]
                listing = {"queue_cases": sorted(cases), "queue_binary": hashlib.sha256(key.encode()).hexdigest()} if (
                    owner in policy.QUEUE_GROUPS and group in policy.QUEUE_GROUPS | {"baseline"}
                ) else {}
                rows.append({"key": key, "group": owner, "features": [], **listing,
                             "status": "passed" if selected else "excluded", "cases": cases if selected else []})
            receipts[group] = {
                **self.source, "group": group, "success": True, "target": "x86_64-pc-windows-msvc",
                "elapsed_seconds": 1, "harnesses": rows, "build_inputs": {
                    "lock": "1" * 64, "toolchain": "2" * 64, "rustc": "Rust fixture",
                    "cargo": "Cargo fixture", "command": ["cargo", "test", "--locked", "--workspace"],
                    "codegen_env": {key: "3" * 64 for key in policy.CODEGEN_ENV},
                },
                "docs": [[f"doctest {i}", "ok"] for i in range(7)] if group in {"foundation", "baseline"} else [],
            }
        return expected, receipts

    def test_shadow_positive_and_negative_controls(self):
        expected, good = self.evidence()
        root_floor = set(self.groups.values()) - {self.groups["studio"]}
        studio_floor = {self.groups["studio"]}
        counts = gate.coverage(expected, good, self.source, root_floor, studio_floor)
        self.assertEqual(counts["oracle"]["passed"], 2)
        def queue_row(receipts, leaf, owner):
            return next(row for row in receipts[leaf]["harnesses"] if row["group"] == owner)
        defects = {
            "missing receipt": lambda r: r.pop("oracle"),
            "missing shard": lambda r: r.pop("queue_2"),
            "failed shard": lambda r: r["queue_1"].update(success=False),
            "foreign shard membership": lambda r: queue_row(r, "queue_1", "queue_2").update(group="queue_1"),
            "duplicate shard execution": lambda r: queue_row(r, "queue_1", "queue_2").update(status="passed"),
            "owned shard not executed": lambda r: queue_row(r, "queue_1", "queue_1").update(status="excluded"),
            "missing queue case": lambda r: queue_row(r, "queue_1", "queue_1")["cases"].pop(),
            "missing inventory": lambda r: queue_row(r, "oracle", "queue_1").pop("queue_cases"),
            "missing queue artifact digest": lambda r: queue_row(r, "oracle", "queue_1").pop("queue_binary"),
            "malformed queue artifact digest": lambda r: queue_row(r, "queue_1", "queue_2").update(queue_binary="0"),
            "queue artifact bytes differ": lambda r: queue_row(r, "queue_1", "queue_2").update(queue_binary="4" * 64),
            "baseline artifact bytes differ": lambda r: queue_row(r, "baseline", "queue_2").update(queue_binary="5" * 64),
            "queue inventory mismatch": lambda r: queue_row(r, "queue_1", "queue_2")["queue_cases"].append(["wrong", "ok"]),
            "duplicate queue listing": lambda r: queue_row(r, "queue_2", "queue_1")["queue_cases"].append(
                queue_row(r, "queue_2", "queue_1")["queue_cases"][0]),
            "actual Oracle in Queue": lambda r: queue_row(r, "queue_1", "oracle").update(group="queue_1"),
            "wrong lock": lambda r: r["queue_2"]["build_inputs"].update(lock="4" * 64),
            "wrong toolchain": lambda r: r["queue_2"]["build_inputs"].update(toolchain="5" * 64),
            "nonfull build inputs": lambda r: r["queue_2"]["build_inputs"]["command"].pop(),
            "missing codegen input": lambda r: r["queue_2"]["build_inputs"]["codegen_env"].pop("RUSTFLAGS"),
            "wrong codegen input": lambda r: r["queue_2"]["build_inputs"]["codegen_env"].update(RUSTFLAGS="3"),
            "different valid encoded flags": lambda r: r["queue_2"]["build_inputs"]["codegen_env"].update(
                CARGO_ENCODED_RUSTFLAGS="6" * 64),
            "different valid native compiler flags": lambda r: r["baseline"]["build_inputs"]["codegen_env"].update(
                CFLAGS="7" * 64),
            "missing incremental setting": lambda r: r["queue_3"]["build_inputs"]["codegen_env"].pop(
                "CARGO_INCREMENTAL"),
            "wrong attempt": lambda r: r["oracle"].update(attempt="1"),
            "wrong tree": lambda r: r["oracle"].update(tree=HEAD),
            "wrong target": lambda r: r["journal"].update(target="linux"),
            "missing harness": lambda r: r["journal"]["harnesses"].pop(),
            "duplicate harness": lambda r: r["journal"]["harnesses"].append(r["journal"]["harnesses"][0]),
            "feature mismatch": lambda r: r["runtime"]["harnesses"][0]["features"].append("unseen"),
            "missing oracle case": lambda r: r["oracle"]["harnesses"][-1]["cases"].pop(),
            "doctest mismatch": lambda r: r["foundation"]["docs"].clear(),
            "shared doctest omission": lambda r: [r[g]["docs"].clear() for g in ("foundation", "baseline")],
            "duplicate doctests": lambda r: [r[g]["docs"].extend(r[g]["docs"]) for g in ("foundation", "baseline")],
            "shared target omission": lambda r: [
                v["harnesses"].pop(1) for g, v in r.items() if g != "studio"
            ],
        }
        for defect, mutate in defects.items():
            with self.subTest(defect=defect), self.assertRaises(ValueError):
                bad = copy.deepcopy(good)
                mutate(bad)
                gate.coverage(expected, bad, self.source, root_floor, studio_floor)
        with self.assertRaisesRegex(ValueError, "digest differs from gate checkout"):
            gate.coverage(expected, good, self.source, root_floor, studio_floor, {"lock": "6" * 64})
        omitted = {**expected, "required": [g for g in expected["required"] if g != "queue_3"]}
        with self.assertRaisesRegex(ValueError, "cohort omitted"):
            gate.coverage(omitted, {k: v for k, v in good.items() if k != "queue_3"},
                          self.source, root_floor, studio_floor)
        with self.assertRaisesRegex(ValueError, "Studio receipt omitted"):
            gate.coverage(expected, good, self.source, root_floor,
                          studio_floor | {"lensweft-studio:bin:required"})
        with self.assertRaisesRegex(ValueError, "root receipts omitted"):
            gate.coverage(expected, good, self.source,
                          root_floor | {"lensweft-journal:test:required"}, studio_floor)

    def test_artifact_reader_rejects_duplicate_fields(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "coverage.json"
            path.write_text('{"attested":{"success":false,"success":true}}', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "duplicate JSON field"):
                gate.load(path)

    def test_job_gate_rejects_skip_cancel_failure_and_missing_leaf(self):
        expected, _ = self.evidence()
        need = {
            name: {"result": "success" if name in set(expected["required"]) | {"plan", "selftest"} else "skipped"}
            for name in gate.LEAVES
        }
        required = gate.outcomes(expected, need)
        for caller in ("windows", *policy.QUEUE_SHARDS, "oracle"):
            for result in ("skipped", "failure", "cancelled", "timed_out"):
                altered = {**need, caller: {"result": result}}
                with self.assertRaisesRegex(ValueError, caller):
                    gate.outcomes(expected, altered)
        jobs = [{"name": leaf, "status": "completed", "conclusion": "success", "labels": ["windows-2025"],
                 "started_at": "2026-12-19T00:00:00+00:00", "completed_at": "2026-12-19T00:00:20+00:00",
                 "steps": [{"name": step, "status": "completed", "conclusion": "success"}
                           for step in gate.PROOF_STEPS.get(leaf, [])]}
                for caller in required for leaf in gate.LEAVES[caller]]
        self.assertEqual(gate.job_timings(jobs, required)["qualification_wall_seconds"], 20)
        with self.assertRaisesRegex(ValueError, "missing successful leaf"):
            gate.job_timings([j for j in jobs if j["name"] != "windows / fixture"], required)
        fixture = next(j for j in jobs if j["name"] == "windows / fixture")
        fixture["steps"][-1]["conclusion"] = "skipped"
        with self.assertRaisesRegex(ValueError, "proof step incomplete"):
            gate.job_timings(jobs, required)
        fixture["conclusion"] = "skipped"
        with self.assertRaisesRegex(ValueError, "windows / fixture"):
            gate.job_timings(jobs, required)

    def hosted_jobs(self, sha="a" * 40, attempt=1):
        expected, _ = self.evidence()
        need = {
            name: {"result": "success" if name in set(expected["required"]) | {"plan", "selftest"} else "skipped"}
            for name in gate.LEAVES
        }
        required = gate.outcomes(expected, need)
        jobs = [{"name": leaf, "status": "completed", "conclusion": "success", "labels": ["windows-2025"],
                 "started_at": "2026-12-19T00:00:00+00:00", "completed_at": "2026-12-19T00:00:20+00:00",
                 "head_sha": sha, "run_attempt": attempt,
                 "steps": [{"name": step, "status": "completed", "conclusion": "success"}
                           for step in gate.PROOF_STEPS.get(leaf, [])]}
                for caller in required for leaf in gate.LEAVES[caller]]
        return jobs, required

    def test_windows_leaves_require_identity_and_deliverable_upload_proofs(self):
        windows_leaves = {
            "windows / windows": "Upload Windows x64 executable package",
            "windows / fixture": "Upload synthetic WinForms fixture package",
            "studio / Studio GPUI / Windows x64": "Upload Studio Windows x64 package",
        }
        source = {"attempt": "1"}
        jobs, required = self.hosted_jobs()
        self.assertEqual(gate.job_timings(jobs, required, source, "a" * 40)["qualification_wall_seconds"], 20)
        for leaf, upload in windows_leaves.items():
            proofs = gate.PROOF_STEPS[leaf]
            self.assertEqual(proofs.count("Record tested revision identity"), 1)
            self.assertEqual(proofs.count(upload), 1)
            for step in ("Record tested revision identity", upload):
                for fault in ("skipped", "failure", "cancelled", "missing", "duplicate"):
                    with self.subTest(leaf=leaf, step=step, fault=fault):
                        mutated, _ = self.hosted_jobs()
                        job = next(j for j in mutated if j["name"] == leaf)
                        row = next(x for x in job["steps"] if x["name"] == step)
                        if fault == "missing":
                            job["steps"].remove(row)
                        elif fault == "duplicate":
                            job["steps"].append(dict(row))
                        else:
                            row["conclusion"] = fault
                        with self.assertRaisesRegex(ValueError, f"{leaf}: proof step incomplete: {step}"):
                            gate.job_timings(mutated, required, source, "a" * 40)

    def test_job_gate_requires_the_exact_expected_run_head(self):
        source, head = {"attempt": "1"}, "a" * 40
        jobs, required = self.hosted_jobs()
        self.assertTrue(gate.job_timings(jobs, required, source, head))
        for change, message in (({"run_attempt": 2}, "another attempt"),
                                ({"head_sha": None}, "different from the expected run head"),
                                ({"head_sha": "short"}, "different from the expected run head")):
            mutated, _ = self.hosted_jobs()
            mutated[0].update(change)
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, message):
                gate.job_timings(mutated, required, source, head)
        mixed, _ = self.hosted_jobs()
        mixed[-1]["head_sha"] = "b" * 40
        with self.assertRaisesRegex(ValueError, "different from the expected run head"):
            gate.job_timings(mixed, required, source, head)
        # Every job agrees with every other job but all report the wrong revision.
        wrong, _ = self.hosted_jobs(sha="c" * 40)
        with self.assertRaisesRegex(ValueError, "different from the expected run head"):
            gate.job_timings(wrong, required, source, head)
        for unavailable in (None, "", "A" * 40, "a" * 39):
            with self.subTest(run_head=unavailable), self.assertRaisesRegex(ValueError, "expected run head identity"):
                gate.job_timings(jobs, required, source, unavailable)

    def planned(self, event):
        base, pr_head, merge = "1" * 40, "2" * 40, "3" * 40
        expected = {"event": event, "base": base if event == "pull_request" else "",
                    "pr_head": pr_head if event == "pull_request" else "", "tested_commit": merge,
                    "tested_tree": "4" * 40}
        source = {"commit": merge, "tree": "4" * 40, "parents": [base, pr_head] if event == "pull_request" else ["5" * 40],
                  "run": "99", "attempt": "1"}
        run = {"id": 99, "run_attempt": 1, "event": event, "head_sha": pr_head if event == "pull_request" else merge}
        return expected, source, run

    def test_hosted_run_is_bound_to_plan_and_checked_out_merge(self):
        for event, head in (("pull_request", "2" * 40), ("workflow_dispatch", "3" * 40), ("push", "3" * 40)):
            expected, source, run = self.planned(event)
            self.assertEqual(gate.bind_identity(expected, source, run), head)
            for label, mutate, message in (
                ("run head is another commit", lambda e, s, r: r.update(head_sha="9" * 40), "hosted run head"),
                ("run head is the merge commit on a pull request" if event == "pull_request" else "run head missing",
                 lambda e, s, r: r.update(head_sha=s["commit"] if e["event"] == "pull_request" else None),
                 "hosted run head"),
                ("wrong event", lambda e, s, r: r.update(event="schedule"), "hosted run event"),
                ("wrong run", lambda e, s, r: r.update(id=100), "attempted run"),
                ("wrong attempt", lambda e, s, r: r.update(run_attempt=2), "attempted run"),
                ("checkout is another commit", lambda e, s, r: s.update(commit="9" * 40), "checked-out revision"),
                ("checkout is another tree", lambda e, s, r: s.update(tree="9" * 40), "checked-out revision"),
                ("planned head malformed", lambda e, s, r: e.update(pr_head="x") if e["event"] == "pull_request"
                 else e.update(tested_commit="x"), "head identity unavailable|checked-out revision"),
            ):
                with self.subTest(event=event, fault=label):
                    e, s_, r = self.planned(event)
                    mutate(e, s_, r)
                    with self.assertRaisesRegex(ValueError, message):
                        gate.bind_identity(e, s_, r)
        expected, source, run = self.planned("pull_request")
        for parents in ([expected["pr_head"], expected["base"]], [expected["base"]], [expected["base"], "9" * 40]):
            with self.subTest(parents=parents):
                with self.assertRaisesRegex(ValueError, "merge parents"):
                    gate.bind_identity(expected, {**source, "parents": parents}, run)
        expected, source, run = self.planned("workflow_dispatch")
        with self.assertRaisesRegex(ValueError, "unexpected pull request head"):
            gate.bind_identity({**expected, "pr_head": "2" * 40}, source, run)

    def test_declared_proof_steps_exist_in_their_workflow_jobs(self):
        import re
        files = {"windows / windows": (".github/workflows/windows.yml", "windows"),
                 "windows / fixture": (".github/workflows/windows.yml", "fixture"),
                 "studio / Studio GPUI / Windows x64": (".github/workflows/windows-studio.yml", None)}
        root = Path(__file__).resolve().parents[1]
        for leaf, (path, job) in files.items():
            text = (root / path).read_text(encoding="utf-8")
            if job:
                text = re.split(rf"^  {job}:\n", text, flags=re.M)[1]
                text = re.split(r"^  \w[\w-]*:\n", text, flags=re.M)[0]
            names = re.findall(r"^\s+- name: (.+?)\s*$", text, flags=re.M)
            for step in gate.PROOF_STEPS[leaf]:
                with self.subTest(leaf=leaf, step=step):
                    self.assertEqual(names.count(step), 1)

    def test_only_observed_test_results_satisfy_inventory(self):
        self.assertEqual(reconcile_output(["a", "b"], ["b"], [("a", "ok"), ("b", "ignored")], "unit"),
                         [["a", "ok"], ["b", "ignored"]])
        logged = logfile_results("ok a\nignored: pinned historical client b\n", ["b"])
        self.assertEqual(reconcile_output(["a", "b"], ["b"], logged, "unit"),
                         [["a", "ok"], ["b", "ignored"]])
        for result in ([], [("a", "ignored")], [("a", "ok"), ("a", "ok")]):
            with self.subTest(result=result), self.assertRaises(ValueError):
                reconcile_output(["a"], [], result, "unit")

    def test_production_gate_keeps_its_unique_name(self):
        workflows = policy.ROOT / ".github/workflows"
        self.assertIn("name: Required CI Gate", (workflows / "ci.yml").read_text())
        candidate = (workflows / "ci-v2.yml").read_text()
        self.assertNotIn("name: Required CI Gate", candidate)
        self.assertIn("vars.CI_V2_QUALIFICATION_PROFILE || 'shadow'", candidate)
        self.assertIn("default: shadow", candidate)

    def test_gate_downloads_the_plan_into_the_folder_it_reads(self):
        workflow = (policy.ROOT / ".github/workflows/ci-v2.yml").read_text()
        name = "ci-v2-plan-${{ github.run_attempt }}"
        self.assertIn(f"          name: {name}\n          path: qualification/{name}\n"
                      "          digest-mismatch: error\n", workflow)


if __name__ == "__main__":
    unittest.main()
