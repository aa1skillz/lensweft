#!/usr/bin/env python3
"""Read-only Linux CSV receipt prerequisites, not a durability or authorization gate.

On the intended runner, with its existing private TMPDIR, use:
  python3 -IB test-lab/csv-qualification/preflight.py --fixture-root "$TMPDIR"

Exit 2 on a blocker. Exit 0 only means the observed layout was compatible at
inspection time. Preserve runner/source provenance separately; only the actual
suites exercise openat2, receipt writes, WAL and recovery. See csv_receipt.rs
and the historical pr119-linux-receipts.yml (not a dispatch mechanism).
"""
import argparse
import json
import os
from pathlib import Path
import stat
import subprocess
import sys


def mount_id(info):
    ids = [row.split(":", 1)[1].strip() for row in info.splitlines()
           if row.startswith("mnt_id:")]
    if len(ids) != 1 or not ids[0].isascii() or not ids[0].isdecimal() or int(ids[0]) <= 0:
        raise ValueError("unverified descriptor mount")
    return int(ids[0])


def parse_mount(lines, number, device):
    # /proc/self/mountinfo: optional propagation fields before " - ".
    rows = [line for line in lines if line.startswith(f"{number} ")]
    if len(rows) != 1:
        raise ValueError("missing or ambiguous mount")
    prefix, _, suffix = rows[0].partition(" - ")
    fields = prefix.split()
    tail = suffix.split()
    if len(fields) < 6 or fields[2] != device or len(tail) != 3:
        raise ValueError("inconsistent mount")
    return {"id": number, "device": device, "type": tail[0],
            "whole_root": fields[3:5] == ["/", "/"]}


def descriptor_mount(fd):
    return mount_id(Path(f"/proc/self/fdinfo/{fd}").read_text("ascii"))


def observe(fd):
    number = descriptor_mount(fd)
    dev = os.fstat(fd).st_dev
    device = f"{os.major(dev)}:{os.minor(dev)}"
    with open("/proc/self/mountinfo", encoding="ascii", errors="surrogateescape") as lines:
        record = parse_mount(lines, number, device)
    # A shared ext-family magic alone does not demonstrate ext4.
    magic = subprocess.check_output(
        ["/usr/bin/stat", "-Lf", "--format=%t", f"/proc/self/fd/{fd}"],
        pass_fds=(fd,), timeout=3, stderr=subprocess.DEVNULL,
    )
    record["magic"] = hex(int(magic, 16))
    record["writable_mount"] = not bool(os.fstatvfs(fd).f_flag & os.ST_RDONLY)
    record["block_visible"] = Path(f"/sys/dev/block/{device}").exists()
    return record


def root_checks(root):
    reasons = []
    if (root["type"], root["magic"]) not in (("ext4", "0xef53"), ("xfs", "0x58465342")):
        reasons.append("root_not_ext4_or_xfs")
    if not root["whole_root"]:
        reasons.append("subtree_root")
    if not root["writable_mount"]:
        reasons.append("read_only_root")
    if not root["block_visible"]:
        reasons.append("block_device_unverified")
    return reasons


def ancestor_ok(owner, mode, uid):
    sticky_root = owner == 0 and mode & stat.S_ISVTX
    return owner in (0, uid) and (not mode & 0o022 or bool(sticky_root))


def fixture_ok(owner, mode, uid, writable):
    return owner == uid and stat.S_IMODE(mode) == 0o700 and writable


def components(path, tempdir):
    parts = path.split("/")
    if (path != tempdir or len(parts) < 2 or parts[0] or len(os.fsencode(path)) >= 4096
            or any(p in ("", ".", "..") for p in parts[1:])):
        raise ValueError("expected a canonical absolute TMPDIR")
    return parts[1:]


def inspect(path, report):
    reasons = report["blockers"]
    flags = os.O_DIRECTORY | os.O_NOFOLLOW | os.O_PATH | os.O_CLOEXEC
    uid = os.geteuid()
    fd = os.open("/", flags)
    try:
        root = report["root"] = observe(fd)
        reasons.extend(root_checks(root))
        try:
            parts = components(path, os.environ.get("TMPDIR", "/tmp"))
        except ValueError:
            reasons.append("invalid_or_mismatched_tmpdir")
            return
        for index, part in enumerate(parts):
            parent = os.fstat(fd)
            if not ancestor_ok(parent.st_uid, parent.st_mode, uid):
                reasons.append("untrusted_ancestor")
                return
            # Walk existing directories only; never follow links or descend
            # into another mount. Compare mount IDs even for bind mounts.
            child = os.open(part, flags, dir_fd=fd)
            os.close(fd)
            fd = child
            current = descriptor_mount(fd)
            if current != root["id"]:
                report["first_crossing"] = observe(fd)
                report["crossing_depth"] = index + 1
                reasons.append("mount_crossing")
                return
        fixture = report["fixture"] = observe(fd)
        if fixture != root:
            reasons.append("inconsistent_fixture_mount")
        info = os.fstat(fd)
        writable = os.access(".", os.W_OK | os.X_OK, dir_fd=fd, effective_ids=True)
        if not fixture_ok(info.st_uid, info.st_mode, uid, writable):
            reasons.append("fixture_not_private_owned_writable_0700")
    finally:
        os.close(fd)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture-root", required=True, help="existing absolute TMPDIR")
    args = parser.parse_args()
    result = {"scope": "csv_receipt_preflight", "qualification": "NOT_TESTED", "blockers": []}
    if sys.platform != "linux":
        result["blockers"].append("linux_required")
    else:
        try:
            inspect(args.fixture_root, result)
        except (OSError, ValueError, subprocess.SubprocessError, NotImplementedError):
            result["blockers"].append("directory_or_mount_unverified")
    result["status"] = "BLOCKED" if result["blockers"] else "PREREQUISITES_MET"
    print(json.dumps(result, sort_keys=True))
    return 2 if result["blockers"] else 0


if __name__ == "__main__":
    sys.exit(main())
