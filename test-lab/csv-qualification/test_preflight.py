"""Synthetic policy/parser tests only; they never qualify a runner."""
import unittest

import preflight as check


class MountEvidence(unittest.TestCase):
    root_line = "21 1 8:1 / / rw shared:1 - ext4 /dev/example rw\n"

    def test_descriptor_id_must_be_positive_unambiguous_decimal(self):
        self.assertEqual(check.mount_id("pos:\t0\nmnt_id:\t21\n"), 21)
        for text in ("", "mnt_id: 0", "mnt_id: -1", "mnt_id: +5",
                     "mnt_id: 1\nmnt_id: 1", "mnt_id: not-known"):
            with self.subTest(text=text), self.assertRaises(ValueError):
                check.mount_id(text)

    def test_bind_mount_not_equivalent_even_on_same_device(self):
        rows = [self.root_line, "210 21 8:1 /dir /tmp rw - ext4 /dev/example rw\n"]
        root = check.parse_mount(rows, 21, "8:1")
        child = check.parse_mount(rows, 210, "8:1")
        self.assertTrue(root["whole_root"])
        self.assertFalse(child["whole_root"])
        self.assertNotEqual(root["id"], child["id"])

    def test_unknown_and_inconsistent_mountinfo_refused(self):
        for rows in ([], [self.root_line] * 2, ["21 1 8:1 / / rw\n"],
                     [self.root_line.replace("8:1", "8:2")]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                check.parse_mount(rows, 21, "8:1")

    def test_matching_filesystem_pair_only(self):
        root = check.parse_mount([self.root_line], 21, "8:1")
        root.update(magic="0xef53", writable_mount=True, block_visible=True)
        self.assertEqual(check.root_checks(root), [])
        self.assertEqual(check.root_checks(dict(root, type="xfs", magic="0x58465342")), [])
        for change in (dict(type="ext3"), dict(type="overlay"), dict(magic="0x58465342"),
                       dict(type="tmpfs", magic="0x1021994"), dict(whole_root=False),
                       dict(writable_mount=False), dict(block_visible=False)):
            with self.subTest(change=change):
                self.assertTrue(check.root_checks(dict(root, **change)))


class FixtureRules(unittest.TestCase):
    def test_only_actual_absolute_tempdir(self):
        self.assertEqual(check.components("/tmp/job", "/tmp/job"), ["tmp", "job"])
        for path in ("", "/", "relative", "/tmp/../job", "/./job", "//tmp", "/tmp/"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                check.components(path, path)
        with self.assertRaises(ValueError):
            check.components("/tmp/job", "/var/job")

    def test_ancestors_owned_and_protected(self):
        self.assertTrue(check.ancestor_ok(0, 0o1777, 1000))
        self.assertTrue(check.ancestor_ok(1000, 0o755, 1000))
        for owner, mode in ((0, 0o777), (1000, 0o1777), (1000, 0o720), (42, 0o700)):
            with self.subTest(owner=owner, mode=mode):
                self.assertFalse(check.ancestor_ok(owner, mode, 1000))

    def test_leaf_ownership_mode_and_effective_access(self):
        self.assertTrue(check.fixture_ok(1000, 0o40700, 1000, True))
        self.assertFalse(check.fixture_ok(1000, 0o700, 1000, False))
        self.assertFalse(check.fixture_ok(0, 0o700, 1000, True))
        for mode in (0o750, 0o711, 0o1700, 0o600):
            self.assertFalse(check.fixture_ok(1000, mode, 1000, True))


if __name__ == "__main__":
    unittest.main()
