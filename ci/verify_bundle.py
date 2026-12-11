#!/usr/bin/env python3
"""Fail-closed verification of the native UIA development bundle before any consumer job uses it.

Usage: verify_bundle.py <bundle_dir> --expected-commit <sha> --manifest-sha256 <hex>
Checks, all required: SHA256SUMS bytes hash to the producer's trusted job output; every manifest line is
`<sha256>  <relative path>` with a safe, normalized, unique path; the files on disk (excluding SHA256SUMS
itself) are exactly the manifest set (no missing or extra files, no links/reparse points); every hash
matches; BUILD_COMMIT equals the expected commit; the three required executables exist.
SHA-256 establishes identity/integrity against the producer's output, not trustworthiness of the code.
"""
import argparse, hashlib, os, re, stat, sys

LINE = re.compile(r"^([0-9a-f]{64})  (.+)$")
REQUIRED = ("BUILD_COMMIT", "lensweft-journal.exe", "fixture/LensweftQa.exe", "lab/LensweftUiaLab.exe")
MANIFEST = "SHA256SUMS"

class BundleError(Exception): pass

def safe_rel(p):
    if not p or p.startswith("/") or "\\" in p or ":" in p or any(ord(c) < 32 or ord(c) == 127 for c in p): return False
    return all(s not in ("", ".", "..") for s in p.split("/"))

def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""): h.update(chunk)
    return h.hexdigest()

def is_link(path):
    st = os.lstat(path)
    return stat.S_ISLNK(st.st_mode) or bool(getattr(st, "st_file_attributes", 0) & 0x400)  # symlink / reparse point

def verify(bundle, expected_commit, manifest_sha256):
    if not re.fullmatch(r"[0-9a-f]{40}", expected_commit or ""): raise BundleError("expected commit malformed")
    if not re.fullmatch(r"[0-9a-f]{64}", manifest_sha256 or ""): raise BundleError("trusted manifest digest malformed")
    mpath = os.path.join(bundle, MANIFEST)
    if not os.path.isfile(mpath) or is_link(mpath): raise BundleError("SHA256SUMS missing")
    with open(mpath, "rb") as f: raw = f.read()
    if hashlib.sha256(raw).hexdigest() != manifest_sha256: raise BundleError("SHA256SUMS differs from the producer's trusted digest")
    listed = {}
    for ln in raw.decode("ascii", "strict").splitlines():
        m = LINE.match(ln)
        if not m or not safe_rel(m.group(2)): raise BundleError(f"malformed or unsafe manifest line: {ln[:80]!r}")
        if m.group(2) in listed or m.group(2) == MANIFEST: raise BundleError(f"duplicate or self-referencing manifest entry: {m.group(2)}")
        listed[m.group(2)] = m.group(1)
    actual = set()
    for root, dirs, files in os.walk(bundle, followlinks=False):
        for n in dirs + files:
            if is_link(os.path.join(root, n)): raise BundleError(f"link or reparse point in bundle: {n}")
        for n in files:
            actual.add(os.path.relpath(os.path.join(root, n), bundle).replace(os.sep, "/"))
    actual.discard(MANIFEST)
    if actual != set(listed):
        raise BundleError(f"file set differs: missing={sorted(set(listed) - actual)[:5]} extra={sorted(actual - set(listed))[:5]}")
    for rel, digest in listed.items():
        if sha256_file(os.path.join(bundle, *rel.split("/"))) != digest: raise BundleError(f"hash mismatch: {rel}")
    for rel in REQUIRED:
        if rel not in listed: raise BundleError(f"required file absent: {rel}")
    with open(os.path.join(bundle, "BUILD_COMMIT"), "rb") as f: commit = f.read().decode("ascii").strip().lower()
    if commit != expected_commit: raise BundleError(f"BUILD_COMMIT {commit} != expected {expected_commit}")
    return len(listed)

if __name__ == "__main__":
    a = argparse.ArgumentParser(); a.add_argument("bundle"); a.add_argument("--expected-commit", required=True); a.add_argument("--manifest-sha256", required=True)
    a = a.parse_args()
    try: n = verify(a.bundle, a.expected_commit, a.manifest_sha256)
    except (BundleError, UnicodeDecodeError, OSError) as e: print(f"::error::bundle verification failed: {e}"); sys.exit(1)
    print(f"bundle verified: {n} files, commit {a.expected_commit}, manifest {a.manifest_sha256}")
