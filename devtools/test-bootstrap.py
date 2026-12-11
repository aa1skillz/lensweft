#!/usr/bin/env python3
"""Offline regression probes; no installed tools or user configuration are changed."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


class BootstrapTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.repo = self.root / 'repo'
        shutil.copytree(Path(__file__).resolve().parent, self.repo / 'devtools')
        self.tools = self.root / 'tools'
        self.fake = self.root / 'bin'
        self.fake.mkdir()
        # A corrupt download must never reach archive extraction or installation.
        self.command('curl', 'while [ "$1" != -o ]; do shift; done\nprintf corrupt > "$2"\n')
        self.command('tar', 'touch "$PROBE_EXTRACTED"\nexit 0\n')
        self.command('uname', 'if [ "$1" = -s ]; then echo Linux; else echo x86_64; fi\n')
        self.env = dict(os.environ, LENSWEFT_TOOLS_HOME=str(self.tools),
                        PATH=str(self.fake) + os.pathsep + os.environ['PATH'],
                        PROBE_EXTRACTED=str(self.root / 'extracted'))

    def command(self, name, body):
        path = self.fake / name
        path.write_text('#!/bin/sh\n' + body)
        path.chmod(0o755)

    def run_bootstrap(self, *args):
        return subprocess.run(['bash', str(self.repo / 'devtools/bootstrap.sh'), *args],
                              env=self.env, capture_output=True, text=True, timeout=30)

    def test_check_does_not_create_tools_root(self):
        result = self.run_bootstrap('--check')
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertFalse(self.tools.exists())
        self.assertFalse((self.repo / '.agents').exists())
        self.assertFalse((self.repo / '.claude').exists())

    def test_bad_digest_stops_before_extraction(self):
        result = self.run_bootstrap()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('sha256 mismatch', result.stderr)
        self.assertFalse((self.root / 'extracted').exists())
        self.assertFalse((self.tools / 'bin/kache').exists())

    def test_x86_64_release_urls_keep_architecture_underscore(self):
        self.command('curl', 'printf "%s\\n" "$@" > "$PROBE_URL"\nexit 22\n')
        self.env['PROBE_URL'] = str(self.root / 'url')
        for os_name, suffix in [('Linux', 'unknown-linux'), ('Darwin', 'apple-darwin')]:
            self.command('uname', f'if [ "$1" = -s ]; then echo {os_name}; else echo x86_64; fi\n')
            for tool in ('kache', 'cratesio-mcp'):
                with self.subTest(os=os_name, tool=tool):
                    binary = self.tools / 'bin/kache'
                    if binary.exists():
                        binary.unlink()
                    if tool == 'cratesio-mcp':
                        binary.parent.mkdir(parents=True, exist_ok=True)
                        binary.write_text('#!/bin/sh\necho kache 2.5.1\n')
                        binary.chmod(0o755)
                        engine = binary.with_name('kache-engine')
                        engine.write_text('#!/bin/sh\nexit 0\n')
                        engine.chmod(0o755)
                    result = self.run_bootstrap()
                    self.assertNotEqual(result.returncode, 0)
                    url = (self.root / 'url').read_text().splitlines()[-1]
                    platform = suffix + ('-musl' if tool == 'kache' else '-gnu') if os_name == 'Linux' else suffix
                    extension = 'tar.gz' if tool == 'kache' else 'tar.xz'
                    self.assertTrue(url.endswith(f'/{tool}-x86_64-{platform}.{extension}'), url)

    def test_failed_download_stops_before_extraction(self):
        self.command('curl', 'exit 22\n')
        result = self.run_bootstrap()
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.root / 'extracted').exists())


if __name__ == '__main__':
    unittest.main()
