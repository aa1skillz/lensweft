"""Offline regression checks against the same pinned archive used by prepare.py."""

import os
from pathlib import Path
import shutil
import stat
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import prepare


class PreparedTree(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / 'hero'
        self.root.mkdir()
        shutil.copyfile(prepare.ROOT / 'input.patch', self.root / 'input.patch')
        shutil.copyfile(prepare.ROOT.parent / 'about.hbs', self.root.parent / 'about.hbs')
        self.enterContext(patch.object(prepare, 'ROOT', self.root))
        self.target = self.root / prepare.PACKAGE
        prepare.prepare(archive)
        self.assertClean()

    def assertClean(self):
        self.assertEqual(set(self.root.iterdir()), {self.target, self.root / 'input.patch'})

    def refused(self):
        with self.assertRaises(SystemExit):
            prepare.prepare(archive)
        self.assertClean()

    def test_exact(self):
        prepare.prepare(archive)
        self.assertClean()

    def test_extra_directory(self):
        (self.target / 'empty').mkdir()
        self.refused()

    def test_changed_file(self):
        (self.target / 'README.md').write_bytes(b'changed')
        self.refused()

    def test_injected_files(self):
        for name in ('build.rs', '.cargo/config.toml'):
            with self.subTest(name=name):
                path = self.target / name
                path.parent.mkdir(exist_ok=True)
                path.touch()
                self.refused()
                path.unlink()

    def test_links(self):
        for name in ('README.md', 'src', '.'):
            with self.subTest(name=name):
                path = self.target / name
                external = self.root.parent / 'original'
                path.rename(external)
                path.symlink_to(external, target_is_directory=external.is_dir())
                try:
                    self.refused()
                finally:
                    path.unlink()
                    external.rename(path)

    def test_directory_reparse_attribute(self):
        info = Mock(st_mode=stat.S_IFDIR, st_file_attributes=stat.FILE_ATTRIBUTE_REPARSE_POINT)
        with patch.object(Path, 'lstat', return_value=info), patch.object(Path, 'iterdir') as scan:
            with self.assertRaises(SystemExit):
                prepare.files(self.target)
            scan.assert_not_called()

    def test_dangling_root(self):
        self.target.rename(self.root.parent / 'original')
        self.target.symlink_to(self.root.parent / 'missing', target_is_directory=True)
        self.refused()
        self.assertTrue(self.target.is_symlink())

    @unittest.skipUnless(hasattr(os, 'mkfifo'), 'requires POSIX FIFO')
    def test_fifo(self):
        os.mkfifo(self.target / 'pipe')
        self.refused()


if __name__ == '__main__':
    archive = Path(sys.argv.pop(1))
    unittest.main()
