#!/usr/bin/env python3
"""Offline negative and positive tests for devtools/lw-artifacts. Tiny synthetic fixtures only; no cargo, no builds."""
import fcntl
import importlib.machinery
import importlib.util
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

HERE = Path(__file__).resolve().parent
TOOL = HERE / "lw-artifacts"
loader = importlib.machinery.SourceFileLoader("lw_artifacts", str(TOOL))
spec = importlib.util.spec_from_loader("lw_artifacts", loader)
lw = importlib.util.module_from_spec(spec)
loader.exec_module(lw)


def snapshot(root):
    out = {}
    for dp, dn, fn in os.walk(root):
        for n in dn + fn:
            p = os.path.join(dp, n)
            st = os.lstat(p)
            out[p] = (st.st_ino, st.st_mtime_ns, st.st_size, st.st_mode)
    return out


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.base = Path(self.tmp.name).resolve()
        self.root = self.base / "managed"
        self.root.mkdir(mode=0o700)
        self.repo = self.base / "repo"
        self.repo.mkdir()
        for cmd in (["init", "-q"], ["remote", "add", "origin", "https://github.com/aa1skillz/lensweft.git"]):
            subprocess.run(["git", "-C", str(self.repo)] + cmd, check=True)
        (self.repo / "src.rs").write_text("fn main() {}\n")
        self.env = dict(os.environ, LENSWEFT_ARTIFACT_ROOT=str(self.root), LENSWEFT_ARTIFACT_ALLOW=str(self.base),
                        LENSWEFT_ARTIFACT_TEST_MODE="1", LENSWEFT_ARTIFACT_GATE_WAIT="0.3", LENSWEFT_ARTIFACT_FAKE_FS="1000000000000,500000000000",
                        LENSWEFT_ARTIFACT_FAKE_PSI="0,0")
        for k, v in self.env.items():
            if k.startswith("LENSWEFT_ARTIFACT"):
                patcher = mock.patch.dict(os.environ, {k: v})
                patcher.start()
                self.addCleanup(patcher.stop)

    def cli(self, *args, env=None):
        p = subprocess.run([sys.executable, str(TOOL)] + list(args), capture_output=True, text=True, env=env or self.env)
        return p.returncode, p.stdout, p.stderr

    def new_run(self, finalize=True, outcome="PASS", handoff="PR-1", evidence=True):
        rc, out, err = self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", "unit")
        self.assertEqual(rc, 0, err)
        info = json.loads(out)
        d = Path(info["run_dir"])
        target = d / "artifacts" / "target" / "debug"
        target.mkdir(parents=True)
        (target / "blob.bin").write_bytes(b"x" * 4096)
        (d / "artifacts" / "target" / "CACHEDIR.TAG").write_text("Signature: 8a477f597d28d172789f06886806bc55\n")
        if finalize:
            ev = self.base / "verify.log"
            ev.write_text("PASS 3/3\n")
            args = ["finalize", info["run_id"], "--outcome", outcome]
            if handoff:
                args += ["--handoff", handoff]
            if evidence:
                args += ["--evidence", str(ev)]
            rc, out, err = self.cli(*args)
            self.assertEqual(rc, 0, err)
        return info["run_id"], d

    @staticmethod
    def kill_group(pgid):
        try:
            os.killpg(pgid, signal.SIGKILL)  # only the process group this test created
        except ProcessLookupError:
            pass

    def plan(self, run_id):
        rc, out, err = self.cli("plan-cleanup", "--run", run_id)
        self.assertEqual(rc, 0, err)
        return json.loads(out)["plan"][0]

    def rewrite_manifest(self, d, fn):
        m = json.loads((d / "manifest.json").read_text())
        fn(m)
        lw.write_manifest(str(d), m)  # attacker with write access can recompute the self-hash


class NegativeTests(Base):
    def test_01_active_lease_blocks_cleanup(self):
        rid, d = self.new_run()
        fd = os.open(d / "lease", os.O_RDWR | os.O_CREAT)
        fcntl.flock(fd, fcntl.LOCK_SH)  # a consumer
        self.addCleanup(os.close, fd)
        p = self.plan(rid)
        self.assertFalse(p["eligible"])
        self.assertIn("active lease", p["reasons"][0])
        rc, out, _ = self.cli("cleanup", "--apply", "--run", rid)
        self.assertEqual(json.loads(out)["results"][0]["action"], "skip")
        self.assertTrue((d / "artifacts" / "target" / "debug" / "blob.bin").exists())

    def test_02_gate_serialises_consumer_and_cleanup(self):
        rid, d = self.new_run()
        gate = os.open(d / "gate", os.O_RDWR | os.O_CREAT)
        fcntl.flock(gate, fcntl.LOCK_EX)  # a consumer is mid-acquisition
        rid2, d2 = self.new_run(finalize=False)
        g2 = os.open(d2 / "gate", os.O_RDWR | os.O_CREAT)
        fcntl.flock(g2, fcntl.LOCK_EX)  # cleanup/finalize holds the gate: a consumer must wait, then refuse
        rc, _, err = self.cli("run", rid2, "--", "true")
        self.assertEqual(rc, lw.EXIT_REFUSE)
        self.assertIn("gate busy", err)
        os.close(g2)
        p = self.plan(rid)
        self.assertIn("gate busy", p["reasons"][0])
        fcntl.flock(gate, fcntl.LOCK_UN)
        os.close(gate)
        self.assertTrue(self.plan(rid)["eligible"])
        self.assertEqual(self.cli("cleanup", "--apply", "--run", rid)[0], 0)
        rc, _, err = self.cli("run", rid, "--", "true")  # a late consumer must not attach to a cleaned run
        self.assertEqual(rc, lw.EXIT_REFUSE)
        self.assertIn("not active", err)

    def test_03_wrapper_kill_keeps_lease_until_descendants_exit(self):
        rid, d = self.new_run(finalize=False)
        w = subprocess.Popen([sys.executable, str(TOOL), "run", rid, "--", "sleep", "20"], env=self.env, start_new_session=True)
        pgid = w.pid
        self.addCleanup(lambda: self.kill_group(pgid))
        time.sleep(0.8)
        os.kill(w.pid, signal.SIGKILL)  # the wrapper only; its child is orphaned and still holds the lease
        w.wait()
        rc, _, err = self.cli("finalize", rid, "--outcome", "PASS", "--handoff", "x")
        self.assertEqual(rc, lw.EXIT_REFUSE, "orphaned child must keep the lease")
        self.kill_group(pgid)
        time.sleep(0.5)
        self.assertEqual(self.cli("finalize", rid, "--outcome", "PASS", "--handoff", "x")[0], 0, "lease released once the last descendant exited")

    def test_04_incomplete_or_failed_handoff_prevents_cleanup(self):
        rid, d = self.new_run(handoff=None)
        self.assertIn("handoff", self.plan(rid)["reasons"][0])
        rid2, d2 = self.new_run(outcome="FAIL")
        self.assertIn("review", self.plan(rid2)["reasons"][0])
        rid3, d3 = self.new_run(finalize=False)
        self.assertIn("not finalized", self.plan(rid3)["reasons"][0])
        self.assertEqual(self.cli("review", rid2, "--by", "owner", "--note", "triaged")[0], 0)
        self.assertTrue(self.plan(rid2)["eligible"])

    def test_05_missing_or_wrong_evidence_checksum(self):
        rid, d = self.new_run(evidence=False)
        self.assertIn("no durable evidence", self.plan(rid)["reasons"][0])
        rid, d = self.new_run()
        (d / "evidence" / "verify.log").write_text("tampered\n")
        self.assertIn("checksum mismatch", self.plan(rid)["reasons"][0])
        rid, d = self.new_run()
        (d / "evidence" / "SHA256SUMS").unlink()
        self.assertIn("SHA256SUMS missing", self.plan(rid)["reasons"][0])
        rid, d = self.new_run()
        (d / "evidence" / "verify.log").unlink()
        self.assertIn("missing", self.plan(rid)["reasons"][0])

    def test_06_unknown_ownership(self):
        rid, d = self.new_run()
        _, dev = lw.open_root()
        with mock.patch("os.geteuid", return_value=os.geteuid() + 1):
            ok, why, _, _ = lw.assess(str(self.root), dev, rid)
        self.assertFalse(ok)
        self.assertIn("foreign owner", why[0])

    def test_07_missing_or_corrupt_manifest(self):
        rid, d = self.new_run()
        original = (d / "manifest.json").read_text()
        (d / "manifest.json").write_text("{not json")
        self.assertIn("manifest", self.plan(rid)["reasons"][0])
        (d / "manifest.json").write_text(original.replace('"PASS"', '"FAIL"'))
        self.assertIn("checksum mismatch", self.plan(rid)["reasons"][0])
        (d / "manifest.json").unlink()
        self.assertIn("manifest", self.plan(rid)["reasons"][0])
        self.assertTrue((d / "artifacts" / "target" / "debug" / "blob.bin").exists())

    def test_08_symlink_and_traversal_rejected(self):
        victim = self.base / "victim"
        victim.mkdir()
        (victim / "keep.txt").write_text("precious")
        rid, d = self.new_run()
        self.rewrite_manifest(d, lambda m: m["artifacts"].append({"path": "artifacts/../../victim", "class": "scratch"}))
        self.assertIn("escapes", self.plan(rid)["reasons"][0])
        rid, d = self.new_run()
        os.rename(d / "artifacts" / "target", d / "artifacts" / "moved")
        os.symlink(victim, d / "artifacts" / "target")
        self.assertIn("symlink", self.plan(rid)["reasons"][0])
        self.cli("cleanup", "--apply", "--run", rid)
        self.assertEqual((victim / "keep.txt").read_text(), "precious")
        rid, d = self.new_run()
        self.rewrite_manifest(d, lambda m: m["artifacts"].append({"path": "/abs/elsewhere", "class": "scratch"}))
        self.assertIn("escapes", self.plan(rid)["reasons"][0])

    def test_09_unregistered_legacy_directories_preserved(self):
        rid, d = self.new_run()
        legacy = self.root / "old-verify-dir"
        (legacy / "target").mkdir(parents=True)
        (legacy / "target" / "x").write_text("legacy")
        lookalike = self.root / "lw-20260101-deadbeef"
        (lookalike / "artifacts").mkdir(parents=True)
        out = json.loads(self.cli("plan-cleanup")[1])
        self.assertIn("old-verify-dir", out["preserved_unregistered"])
        self.cli("cleanup", "--apply")
        self.assertTrue((legacy / "target" / "x").exists())
        self.assertTrue(lookalike.exists(), "run-id lookalike without a manifest must be preserved")

    def test_10_source_and_git_metadata_cannot_be_targeted(self):
        rid, d = self.new_run()
        self.rewrite_manifest(d, lambda m: m["artifacts"].append({"path": "artifacts/target", "class": "regenerable-build"}))
        (d / "artifacts" / "target" / ".git").mkdir()
        self.assertIn("git metadata", self.plan(rid)["reasons"][0])
        rid, d = self.new_run()
        os.rename(d / "artifacts" / "target", d / "artifacts" / "gone")
        self.rewrite_manifest(d, lambda m: m["artifacts"].__setitem__(0, {"path": "artifacts/gone", "class": "evidence"}))
        self.assertTrue(self.plan(rid)["eligible"])  # evidence class is skipped, never listed for deletion
        self.assertEqual(self.plan(rid)["artifacts"], [])
        self.cli("cleanup", "--apply", "--run", rid)
        self.assertTrue((d / "artifacts" / "gone" / "debug" / "blob.bin").exists())
        # a root that is a source tree or sits in a protected location is refused
        with mock.patch.dict(os.environ, {"LENSWEFT_ARTIFACT_ROOT": str(self.repo)}):
            with self.assertRaises(lw.Refuse):
                lw.open_root()
        guarded = self.base / ".cargo" / "managed"
        guarded.mkdir(parents=True, mode=0o700)
        (guarded / lw.MARKER).write_text(lw.MARKER_TEXT)
        with mock.patch.dict(os.environ, {"LENSWEFT_ARTIFACT_ROOT": str(guarded)}), \
                mock.patch.object(lw, "denied_prefixes", return_value=[str(self.base / ".cargo")]):
            with self.assertRaises(lw.Refuse):
                lw.open_root()
        self.assertEqual(self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", "x", env=dict(self.env, LENSWEFT_ARTIFACT_ROOT=str(self.repo)))[0], lw.EXIT_REFUSE)
        self.assertTrue((self.repo / "src.rs").exists())

    def test_11_wrong_project_repo_refused(self):
        other = self.base / "other"
        other.mkdir()
        subprocess.run(["git", "-C", str(other), "init", "-q"], check=True)
        subprocess.run(["git", "-C", str(other), "remote", "add", "origin", "https://git.example/claude-bot/lensweft.git"], check=True)
        rc, _, err = self.cli("begin", "--repo", str(other), "--owner", "t", "--task", "x")
        self.assertEqual(rc, lw.EXIT_REFUSE)
        self.assertIn("not the CURRENT", err)

    def test_12_dry_run_mutates_nothing(self):
        self.new_run()
        before = snapshot(self.root)
        self.assertEqual(self.cli("plan-cleanup")[0], 0)
        self.assertEqual(self.cli("cleanup")[0], 0)
        self.assertEqual(self.cli("status")[0], 0)
        self.assertEqual(before, snapshot(self.root))

    def test_13_cleanup_is_idempotent_and_keeps_evidence(self):
        rid, d = self.new_run()
        self.assertEqual(json.loads(self.cli("cleanup", "--apply", "--run", rid)[1])["results"][0]["action"], "cleaned")
        self.assertFalse((d / "artifacts" / "target").exists())
        self.assertTrue((d / "evidence" / "verify.log").exists() and (d / "receipt.json").exists())
        again = json.loads(self.cli("cleanup", "--apply", "--run", rid)[1])["results"][0]
        self.assertEqual(again["action"], "skip")
        self.assertIn("already cleaned", again["reasons"][0])
        self.assertTrue((self.repo / "src.rs").exists())

    def test_14_interrupted_cleanup_recovers(self):
        rid, d = self.new_run()
        rc, _, _ = self.cli("cleanup", "--apply", "--run", rid, env=dict(self.env, LENSWEFT_ARTIFACT_TEST_CRASH="after-rename"))
        self.assertEqual(rc, 137)
        self.assertEqual(json.loads((d / "manifest.json").read_text())["state"], "cleaning")
        self.assertTrue(any(n.startswith(".tombstone-") for n in os.listdir(d)))
        self.assertTrue((d / "evidence" / "verify.log").exists())
        out = json.loads(self.cli("cleanup", "--apply", "--run", rid)[1])["results"][0]
        self.assertEqual(out["action"], "cleaned")
        self.assertFalse(any(n.startswith(".tombstone-") for n in os.listdir(d)))
        self.assertEqual(json.loads(self.cli("cleanup", "--apply", "--run", rid)[1])["results"][0]["action"], "skip")

    def test_15_admission_thresholds(self):
        th = lw.thresholds()
        g = lw.GIB
        total = 200 * g

        def decide(pct, avail=100 * g, need=8 * g, psi=None, auth=False):
            return lw.admission(avail, pct, need, th, psi or {"full_avg60": 0}, auth)
        self.assertEqual(decide(79)["decision"], "admit")
        self.assertEqual(decide(80)["decision"], "warn")
        r = decide(85)
        self.assertEqual((r["decision"], r["max_heavy_lanes"]), ("reclaim", 1))
        self.assertEqual(decide(90)["decision"], "refuse")
        self.assertEqual(decide(70, avail=15 * g)["decision"], "refuse")  # 8 GiB build + 10 GiB reserve > 15 GiB
        self.assertEqual(decide(92, auth=True)["decision"], "reclaim")
        self.assertEqual(decide(60, psi={"full_avg60": 40})["max_heavy_lanes"], 1)
        self.assertEqual(decide(60)["max_heavy_lanes"], 2)
        self.assertTrue(any("50 GiB" in n for n in decide(60, avail=30 * g)["notes"]))
        # CLI: injected filesystem facts produce the exit code
        hot = dict(self.env, LENSWEFT_ARTIFACT_FAKE_FS="%d,%d" % (total, 10 * g))
        self.assertEqual(self.cli("preflight", "--heavy", env=hot)[0], lw.EXIT_REFUSE)
        self.assertEqual(self.cli("preflight", "--heavy")[0], 0)
        self.assertEqual(self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", "x", "--heavy", env=hot)[0], lw.EXIT_REFUSE)

    def test_16_cleanup_defers_under_io_pressure(self):
        rid, d = self.new_run()
        busy = dict(self.env, LENSWEFT_ARTIFACT_FAKE_PSI="30,30")
        rc, out, _ = self.cli("cleanup", "--apply", env=busy)
        self.assertEqual(rc, lw.EXIT_DEFER)
        self.assertTrue((d / "artifacts" / "target").exists())
        none = self.cli("cleanup", "--apply", "--if-needed")  # 50% used: below reclaim threshold
        self.assertEqual(json.loads(none[1])["action"], "none")

    def test_17_other_filesystem_rejected(self):
        shm = Path("/dev/shm")
        if not shm.is_dir() or os.stat(shm).st_dev == os.stat(self.root).st_dev:
            self.skipTest("no second filesystem available (/dev/shm shares the device)")
        rid, _d = self.new_run()
        ok, why, _, _ = lw.assess(str(self.root), os.stat(shm).st_dev, rid)
        self.assertFalse(ok)
        self.assertIn("another filesystem", why[0])

    def test_19_refused_root_creates_nothing(self):
        outside = self.base.parent / ("lw-outside-%d" % os.getpid())
        denied = self.base / ".cargo" / "newroot"
        for root in (outside, denied):
            with mock.patch.object(lw, "denied_prefixes", return_value=[str(self.base / ".cargo")]), \
                    mock.patch.dict(os.environ, {"LENSWEFT_ARTIFACT_ROOT": str(root)}):
                with self.assertRaises(lw.Refuse):
                    lw.open_root(create=True)
            self.assertFalse(os.path.lexists(root), "refusal must not create %s" % root)
        self.assertFalse(os.path.lexists(self.base / ".cargo"))

    def test_20_budget_triggers_oldest_first_cleanup(self):
        self.new_run()
        self.new_run()
        small = dict(self.env, LENSWEFT_ARTIFACT_BUDGET_GIB="0.000005")  # about 5 KB: one 4 KB run fits, two do not
        out = json.loads(self.cli("cleanup", "--apply", "--if-needed", env=small)[1])
        self.assertEqual(len([r for r in out["results"] if r["action"] == "cleaned"]), 1)
        self.assertEqual(json.loads(self.cli("cleanup", "--apply", "--if-needed", env=small)[1])["action"], "none")

    def test_18_lane_limit_for_heavy_builds(self):
        a = self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", "a", "--heavy")
        b = self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", "b", "--heavy")
        self.assertEqual((a[0], b[0]), (0, 0))  # abandoned (unleased) runs do not count as active lanes
        procs = []
        for out in (a[1], b[1]):
            rid = json.loads(out)["run_id"]
            procs.append(subprocess.Popen([sys.executable, str(TOOL), "run", rid, "--", "sleep", "3"], env=self.env, start_new_session=True))
            self.addCleanup(self.kill_group, procs[-1].pid)
        time.sleep(0.8)
        c = self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", "c", "--heavy")
        for p in procs:
            self.kill_group(p.pid)
            p.wait()
        self.assertEqual(c[0], lw.EXIT_REFUSE)
        self.assertIn("lane limit", c[2])



CARGO_TAG = "Signature: 8a477f597d28d172789f06886806bc55\n# marker\n"


class ReviewRegressions(Base):
    """Deterministic regressions for the independent source review of PR #83."""

    def kill_users(self, rid, d):
        for pid in lw.procs_using(str(d), rid):
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass

    # ---- P1: tombstones are removed only from a durable cleanup record
    def test_21_unrelated_tombstone_named_dir_is_never_deleted(self):
        rid, d = self.new_run()
        keep = d / ".tombstone-7-keepme"
        (keep / "sub").mkdir(parents=True)
        (keep / "sub" / "precious").write_text("not ours")
        out = json.loads(self.cli("cleanup", "--apply", "--run", rid)[1])["results"][0]
        self.assertEqual(out["action"], "cleaned")
        self.assertEqual((keep / "sub" / "precious").read_text(), "not ours")

    def test_22_recorded_tombstones_must_match_artifacts(self):
        rid, d = self.new_run()
        self.cli("cleanup", "--apply", "--run", rid, env=dict(self.env, LENSWEFT_ARTIFACT_TEST_CRASH="after-rename"))
        stray = d / ".tombstone-9-stray"
        stray.mkdir()
        self.rewrite_manifest(d, lambda m: m["cleanup"].__setitem__("tombstones", [".tombstone-9-stray"]))
        out = json.loads(self.cli("cleanup", "--apply", "--run", rid)[1])["results"][0]
        self.assertEqual(out["action"], "skip")
        self.assertTrue(stray.exists())

    # ---- P1: descendant lifetime
    def test_23_detached_descendant_with_closed_fds_blocks_finalize(self):
        rid, d = self.new_run(finalize=False)
        code = ("import os,subprocess\nos.closerange(3,256)\n"
                "subprocess.Popen(['/bin/sleep','30'],start_new_session=True,stdin=subprocess.DEVNULL,"
                "stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,close_fds=True)\n")
        self.addCleanup(self.kill_users, rid, d)
        self.assertEqual(self.cli("run", rid, "--", sys.executable, "-c", code)[0], 0)
        rc, _, err = self.cli("finalize", rid, "--outcome", "PASS", "--handoff", "x")
        self.assertEqual(rc, lw.EXIT_REFUSE, "a detached descendant must keep the run protected")
        self.assertIn("process", err)

    def test_24_detached_descendant_with_scrubbed_environment_blocks_via_open_files(self):
        rid, d = self.new_run(finalize=False)
        held = d / "artifacts" / "target" / "held.lock"
        code = ("import os,subprocess\nos.closerange(3,256)\n"
                "subprocess.Popen(['/bin/sleep','30'],env={},cwd='/',stdin=open(%r),start_new_session=True,"
                "stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,close_fds=True)\n" % str(held))
        held.parent.mkdir(parents=True, exist_ok=True)
        held.write_text("x")
        self.addCleanup(self.kill_users, rid, d)
        self.assertEqual(self.cli("run", rid, "--", sys.executable, "-c", code)[0], 0)
        rc, _, _ = self.cli("finalize", rid, "--outcome", "PASS", "--handoff", "x")
        self.assertEqual(rc, lw.EXIT_REFUSE)

    def test_25_process_scan_blocks_cleanup_of_finalized_run(self):
        rid, d = self.new_run()
        victim = subprocess.Popen(["/bin/sleep", "30"], cwd=str(d / "artifacts"), start_new_session=True)
        self.addCleanup(self.kill_group, victim.pid)
        p = self.plan(rid)
        self.assertFalse(p["eligible"])
        self.assertIn("process", p["reasons"][0])
        self.assertTrue((d / "artifacts" / "target").exists())

    # ---- P1: authoritative state is read only under the locks
    def test_26_manifest_is_not_read_before_locks(self):
        rid, d = self.new_run()
        _, dev = lw.open_root()
        gate = os.open(d / "gate", os.O_RDWR)
        fcntl.flock(gate, fcntl.LOCK_EX)
        self.addCleanup(os.close, gate)
        with mock.patch.object(lw, "read_manifest", side_effect=AssertionError("manifest read before the gate was held")):
            ok, why, _, _ = lw.assess(str(self.root), dev, rid)
        self.assertFalse(ok)
        self.assertIn("gate busy", why[0])

    def test_27_concurrent_cleanups_produce_one_receipt(self):
        rid, d = self.new_run()
        procs = [subprocess.Popen([sys.executable, str(TOOL), "cleanup", "--apply", "--run", rid], env=self.env, stdout=subprocess.PIPE, text=True)
                 for _ in range(4)]
        acts = [json.loads(p.communicate()[0])["results"][0]["action"] for p in procs]
        self.assertEqual(acts.count("cleaned"), 1, acts)
        self.assertEqual(json.loads((d / "receipt.json").read_text())["run_id"], rid)

    def test_28_review_refuses_while_a_lease_is_held(self):
        rid, d = self.new_run(outcome="FAIL")
        fd = os.open(d / "lease", os.O_RDWR)
        fcntl.flock(fd, fcntl.LOCK_SH)
        self.addCleanup(os.close, fd)
        self.assertEqual(self.cli("review", rid, "--by", "o", "--note", "n")[0], lw.EXIT_REFUSE)
        self.assertNotIn('"review": {', (d / "manifest.json").read_text())

    # ---- P1: nested filesystem and Git/source protection
    def test_29_deep_nested_git_metadata_blocks_cleanup(self):
        rid, d = self.new_run()
        deep = d / "artifacts" / "target" / "a" / "b" / "c" / "d" / "e" / "f"
        (deep / ".git").mkdir(parents=True)
        self.assertIn("git", self.plan(rid)["reasons"][0].lower())
        gitfile_run, d2 = self.new_run()
        (d2 / "artifacts" / "target" / "debug" / ".git").write_text("gitdir: /elsewhere\n")  # a worktree-style .git file
        self.assertIn("git", self.plan(gitfile_run)["reasons"][0].lower())

    def test_30_nested_device_boundary_blocks_cleanup(self):
        rid, d = self.new_run()
        _, dev = lw.open_root()
        with self.assertRaises(lw.Refuse):
            lw.tree_guard(str(d / "artifacts" / "target"), dev + 1)
        lw.tree_guard(str(d / "artifacts" / "target"), dev)

    def test_31_source_looking_tree_is_not_a_build_artifact(self):
        rid, d = self.new_run()
        t = d / "artifacts" / "target"
        os.remove(t / "CACHEDIR.TAG")
        (t / "src").mkdir()
        (t / "src" / "main.rs").write_text("fn main(){}")
        self.assertIn("cargo", self.plan(rid)["reasons"][0].lower())

    def test_32_root_inside_a_git_checkout_is_refused(self):
        rid, d = self.new_run()
        (self.base / ".git").mkdir()  # the managed root now sits inside a Git checkout
        self.assertIn("git", self.plan(rid)["reasons"][0].lower())
        rc, _, err = self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", "x")
        self.assertEqual(rc, lw.EXIT_REFUSE)
        self.assertIn("Git checkout", err)

    # ---- P2: heavy lanes are acquired at consumer start
    def test_33_three_precreated_heavy_runs_respect_two_lanes(self):
        ids = []
        for i in range(3):
            rc, out, err = self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", "h%d" % i, "--heavy")
            self.assertEqual(rc, 0, err)
            ids.append(json.loads(out)["run_id"])
        procs = [subprocess.Popen([sys.executable, str(TOOL), "run", r, "--", "sleep", "3"], env=self.env, start_new_session=True,
                                  stderr=subprocess.PIPE, text=True) for r in ids]
        for p in procs:
            self.addCleanup(self.kill_group, p.pid)
        time.sleep(1.5)
        refused = [p for p in procs if p.poll() is not None]
        self.assertEqual(len(refused), 1, "exactly one of three must be refused at start")
        self.assertEqual(refused[0].returncode, lw.EXIT_REFUSE)
        self.assertIn("lane limit", refused[0].stderr.read())

    def test_34_disk_admission_is_revalidated_at_start(self):
        rc, out, err = self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", "h", "--heavy")
        rid = json.loads(out)["run_id"]
        hot = dict(self.env, LENSWEFT_ARTIFACT_FAKE_FS="%d,%d" % (10**12, 10 * lw.GIB))
        rc, _, err = self.cli("run", rid, "--", "true", env=hot)
        self.assertEqual(rc, lw.EXIT_REFUSE)
        self.assertIn("admission", err)
        self.assertEqual(self.cli("run", rid, "--", "true")[0], 0)

    # ---- P2: dry run and missing lock infrastructure
    def test_35_missing_lock_files_fail_closed_and_are_not_created(self):
        rid, d = self.new_run()
        os.remove(d / "lease")
        before = snapshot(self.root)
        p = self.plan(rid)
        self.assertFalse(p["eligible"])
        self.assertIn("lock", p["reasons"][0])
        self.cli("cleanup", "--run", rid)
        self.assertFalse((d / "lease").exists())
        self.assertEqual(before, snapshot(self.root))
        self.assertEqual(self.cli("cleanup", "--apply", "--run", rid)[0], 0)
        self.assertTrue((d / "artifacts" / "target").exists(), "must not delete when the lock file is missing")

    # ---- P2: isolated cache mode really bypasses the shared cache
    def test_36_isolated_mode_disables_shared_compiler_cache(self):
        probe = 'import os;print(os.environ.get("KACHE_DISABLED"),os.environ.get("RUSTC_WRAPPER") or "-",os.environ.get("KACHE_CACHE_DIR") or "-")'
        base = dict(self.env, RUSTC_WRAPPER="/somewhere/bin/kache", KACHE_CACHE_DIR="/shared/store")
        out = {}
        for mode in ("isolated", "kache"):
            rc, o, e = self.cli("begin", "--repo", str(self.repo), "--owner", "t", "--task", mode, "--cache", mode, env=base)
            rid = json.loads(o)["run_id"]
            out[mode] = subprocess.run([sys.executable, str(TOOL), "run", rid, "--", sys.executable, "-c", probe], capture_output=True, text=True,
                                       env=base).stdout.split()
        iso, shared = out["isolated"], out["kache"]
        self.assertEqual(iso[0], "1")
        self.assertEqual(iso[1], "-", "a Kache wrapper must be removed")
        self.assertNotEqual(iso[2], "/shared/store")
        self.assertIn(str(self.root), iso[2])
        self.assertEqual(shared, ["None", "/somewhere/bin/kache", "/shared/store"])

    # ---- P2: configuration validation and test-only overrides
    def test_37_invalid_numeric_settings_are_refused(self):
        for name, value in (("LENSWEFT_ARTIFACT_WARN_PCT", "nan"), ("LENSWEFT_ARTIFACT_WARN_PCT", "-5"), ("LENSWEFT_ARTIFACT_REFUSE_PCT", "150"),
                            ("LENSWEFT_ARTIFACT_LANES", "0"), ("LENSWEFT_ARTIFACT_BUDGET_GIB", "inf"), ("LENSWEFT_ARTIFACT_RECLAIM_PCT", "70")):
            rc, _, err = self.cli("preflight", env=dict(self.env, **{name: value}))
            self.assertEqual(rc, lw.EXIT_REFUSE, "%s=%s must be refused" % (name, value))
            self.assertIn("REFUSED", err)

    def test_38_test_overrides_are_ignored_outside_test_mode(self):
        prod = {k: v for k, v in self.env.items() if k != "LENSWEFT_ARTIFACT_TEST_MODE"}
        prod["LENSWEFT_ARTIFACT_ALLOW"] = str(self.base)  # also test-only: production allowlist is the home directory
        rc, out, err = self.cli("preflight", env=prod)
        self.assertEqual(rc, lw.EXIT_REFUSE, "root outside the production allowlist must be refused")
        prod2 = {k: v for k, v in prod.items() if k not in ("LENSWEFT_ARTIFACT_ALLOW", "LENSWEFT_ARTIFACT_ROOT")}
        prod2["HOME"] = str(self.base)
        prod2["XDG_DATA_HOME"] = str(self.base / "xdg")
        rc, out, err = self.cli("preflight", env=prod2)
        self.assertEqual(rc, 0, err)
        self.assertLess(json.loads(out)["avail_gib"], 400, "FAKE_FS must be ignored in production")

    # ---- Evidence durability and interrupted publication
    def test_39_interrupted_evidence_publication_leaves_run_active_and_retry_works(self):
        rid, d = self.new_run(finalize=False)
        ev = self.base / "verify.log"
        ev.write_text("PASS\n")
        crash = dict(self.env, LENSWEFT_ARTIFACT_TEST_CRASH="finalize-after-stage")
        rc, _, _ = self.cli("finalize", rid, "--outcome", "PASS", "--handoff", "h", "--evidence", str(ev), env=crash)
        self.assertEqual(rc, 137)
        self.assertEqual(json.loads((d / "manifest.json").read_text())["state"], "active")
        self.assertIn("not finalized", self.plan(rid)["reasons"][0])
        self.assertEqual(self.cli("cleanup", "--apply", "--run", rid)[0], 0)
        self.assertTrue((d / "artifacts" / "target").exists())
        rc, _, err = self.cli("finalize", rid, "--outcome", "PASS", "--handoff", "h", "--evidence", str(ev))
        self.assertEqual(rc, 0, err)
        self.assertTrue(self.plan(rid)["eligible"])
        self.assertFalse(any(n.startswith("evidence.") for n in os.listdir(d)), "staging directory must not survive a retry")

    def test_40_unlisted_or_partial_evidence_is_not_enough(self):
        rid, d = self.new_run()
        sums = (d / "evidence" / "SHA256SUMS")
        sums.write_text("")  # sums no longer covers the manifest list
        self.assertIn("checksum", self.plan(rid)["reasons"][0])


if __name__ == "__main__":
    unittest.main(verbosity=2)
