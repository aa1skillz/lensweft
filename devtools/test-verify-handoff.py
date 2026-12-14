"""End-to-end, offline delta-bundle tests with disposable Git objects only."""

import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().with_name('verify-handoff.py')


class HandoffTest(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.tmp = Path(root.name).resolve()
        self.repo = self.tmp / 'hóa đơn'
        self.repo.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.upper().startswith('GIT_')}
        self.env.update(GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL=os.devnull,
                        GIT_AUTHOR_NAME='Test', GIT_AUTHOR_EMAIL='fixture@example.invalid',
                        GIT_COMMITTER_NAME='Test', GIT_COMMITTER_EMAIL='fixture@example.invalid')
        self.git('init', '--bare', '--quiet', '--template=', '--object-format=sha1')
        self.bundle = self.tmp / '-local handoff.bundle'
        self.base, _ = self.revision('main')
        self.head, self.tree = self.revision('dot/candidate', self.base)
        self.sibling, _ = self.revision('sibling', self.base)
        self.create_bundle()

    def git(self, *args, data=b''):
        return subprocess.check_output(['git', *args], input=data, cwd=self.repo,
                                       env=self.env).decode().strip()

    def revision(self, branch, parent=None):
        blob = self.git('hash-object', '-w', '--stdin', data=branch.encode())
        tree = self.git('mktree', data=f'100644 blob {blob}\tfile\n'.encode())
        parents = ['-p', parent] if parent else []
        commit = self.git('commit-tree', tree, *parents, '-m', branch)
        self.git('update-ref', 'refs/heads/' + branch, commit)
        return commit, tree

    def create_bundle(self, *branches, version=2):
        self.git('bundle', 'create', '--version=' + str(version), str(self.bundle),
                 *(branches or ('dot/candidate',)), '^' + self.base)

    def inspect(self, expected=1, **overrides):
        args = dict(base=self.base, head=self.head, tree=self.tree, branch='dot/candidate',
                    sha256=hashlib.sha256(self.bundle.read_bytes()).hexdigest())
        args.update(overrides)
        command = [sys.executable, '-IB', str(SCRIPT), str(self.bundle)]
        command.extend(f'--{k}={v}' for k, v in args.items())
        # Repository selectors and injected Git configuration must not redirect verification.
        env = dict(self.env, GIT_DIR=str(self.tmp / 'missing'), GIT_CONFIG_COUNT='1',
                   GIT_CONFIG_KEY_0='core.hooksPath', GIT_CONFIG_VALUE_0=str(self.tmp / 'hooks'))
        before = self.snapshot()
        result = subprocess.run(command, cwd=self.repo, env=env,
                                capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, expected, result.stderr + result.stdout)
        self.assertEqual(before, self.snapshot())
        if expected:
            self.assertTrue(result.stderr.startswith('FAIL:'), result.stderr)
        else:
            self.assertIn(f'tree={self.tree}', result.stdout)
        return result.stderr

    def snapshot(self):
        return {p.relative_to(self.repo): p.read_bytes()
                for p in self.repo.rglob('*') if p.is_file()}

    def test_v2_and_v3_sha1_do_not_touch_receiving_repository(self):
        self.inspect(0)
        self.create_bundle(version=3)
        self.inspect(0)

    def test_receiver_missing_base_then_having_only_base(self):
        pack = subprocess.check_output(['git', 'pack-objects', '--stdout', '--revs'],
                                       input=(self.base + '\n').encode(), cwd=self.repo, env=self.env)
        self.repo = self.tmp / 'receiver'
        self.repo.mkdir()
        self.git('init', '--bare', '--quiet', '--template=', '--object-format=sha1')
        self.inspect()
        self.git('index-pack', '--stdin', data=pack)
        self.git('update-ref', 'refs/heads/main', self.base)
        self.inspect(0)

    def test_unrelated_commit_cannot_claim_the_prerequisite(self):
        other, tree = self.revision('other')
        self.git('bundle', 'create', '--version=2', str(self.bundle), 'other')
        payload = self.bundle.read_bytes().replace(b'# v2 git bundle\n',
                                                  f'# v2 git bundle\n-{self.base} main\n'.encode(), 1)
        self.bundle.write_bytes(payload)
        self.assertIn('Git merge-base', self.inspect(branch='other', head=other, tree=tree))

    def test_wrong_digest_ids_or_branch(self):
        for field, wrong in [('sha256', 'f' * 64), ('base', self.sibling),
                             ('head', self.sibling), ('tree', self.head),
                             ('branch', 'not/candidate'), ('head', '--version'),
                             ('tree', self.tree[:7]), ('branch', 'a/../b')]:
            with self.subTest(field=field, wrong=wrong):
                self.inspect(**{field: wrong})

    def test_multiple_refs_and_missing_prerequisite_refused(self):
        self.create_bundle('dot/candidate', 'sibling')
        self.inspect()
        self.git('bundle', 'create', str(self.bundle), 'dot/candidate')
        self.inspect()

    def test_truncated_pack_after_digest_recomputed(self):
        self.bundle.write_bytes(self.bundle.read_bytes()[:-12])
        self.assertIn('Git bundle', self.inspect())

    def test_prior_local_commit_does_not_mask_missing_payload(self):
        # An advertised head that exists locally, but not in the transfer.
        self.create_bundle('sibling')
        header, body = self.bundle.read_bytes().split(b'\n\n', 1)
        header = header.replace(f'{self.sibling} refs/heads/sibling'.encode(),
                                f'{self.head} refs/heads/dot/candidate'.encode())
        self.bundle.write_bytes(header + b'\n\n' + body)
        self.assertEqual(self.git('cat-file', '-t', self.head), 'commit')
        self.inspect()


if __name__ == '__main__':
    unittest.main()
