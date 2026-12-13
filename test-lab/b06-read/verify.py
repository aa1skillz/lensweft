"""Run the B06 tests inside the existing log-trace test host at HEAD."""
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def cases():
    rows = []
    for data in (b"", b"abc", "\ufeffĐơn 📑\r\n".encode(), b"x" * 4096,
                 b"abc\xff", b"abc\xe2\x82", b"\xc0\x80"):
        try:
            text = data.decode("utf-8", errors="strict")
        except UnicodeDecodeError:
            text = None
        rows.append([list(data), hashlib.sha256(data).hexdigest(), text])
    return json.dumps(rows)


def main():
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch)
        archive = subprocess.check_output(
            ["git", "archive", "HEAD", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
             "crates", "test-lab/log-trace", "test-lab/b06-read"], cwd=ROOT)
        with tarfile.open(fileobj=io.BytesIO(archive)) as tree:
            tree.extractall(root, filter="data")
        host = root / "test-lab/log-trace"
        shutil.copytree(root / "test-lab/b06-read", host / "src/b06")
        with (host / "src/lib.rs").open("a") as source:
            source.write("\nmod b06;\n")
        # Add only the existing locked sha2 edge to the scratch test host.
        with (host / "Cargo.toml").open("a") as manifest:
            manifest.write('\nsha2 = "=0.10.9"\n')
        lock = root / "Cargo.lock"
        before, host_entry = lock.read_text().split('name = "lensweft-log-trace"')
        lock.write_text(before + 'name = "lensweft-log-trace"' +
                        host_entry.replace(' "serde_json",', ' "serde_json",\n "sha2",', 1))
        for command in ("test", "clippy"):
            args = ["cargo", command, "--locked", "--offline", "-p", "lensweft-log-trace"]
            args += ["--lib"] if command == "test" else ["--tests", "--", "-D", "warnings"]
            subprocess.run(args, cwd=root, check=True, timeout=180,
                           env=dict(os.environ, B06_CASES=cases()))


if __name__ == "__main__":
    main()
