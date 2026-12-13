"""Run the isolated CSV adapter proof against the pinned B03 sources, offline."""
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
from unittest.mock import Mock

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def cases(reference):
    # Exercise the original oracle's reader and Decimal grouping entirely in memory.
    results = []
    for body in [
        '"Đơn, ""A""",0007,2026-01,09/2023,9007199254740992.01\r\n'
        '2,0007,2026-01,09/2023,0.02',
        '1,007,2026-02,09/2023,0.10\n1,007,2026-02,09/2023,0.20',
        '1,007,2026-02,09/2023,NaN',
    ]:
        text = "\ufeff" + reference.HEADER + body
        folder, source = Mock(), Mock()
        folder.glob.return_value = [source]
        source.name = "input.csv"
        source.stat.return_value.st_size = len(text.encode())
        source.open.side_effect = lambda encoding, newline: io.TextIOWrapper(
            io.BytesIO(text.encode()), encoding=encoding, newline=newline)
        results.append([text, reference.oracle(folder)])
    return json.dumps(results)


def main():
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch)
        # Register the lab only in the disposable archive. Keep the shared parser path intact.
        archive = git("archive", "HEAD", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
                      "crates", "test-lab/log-trace", "test-lab/b03-csv/src",
                      "test-lab/csv-read", "qa/steward/test_b03_csv.py")
        with tarfile.open(fileobj=io.BytesIO(archive)) as tree:
            tree.extractall(root, filter="data")
        host = root / "test-lab/b03-csv/src"
        with (root / "test-lab/log-trace/Cargo.toml").open("a", encoding="utf-8") as manifest:
            manifest.write('\n[[test]]\nname = "csv_read"\npath = "../b03-csv/src/main.rs"\n')
        with (host / "main.rs").open("a", encoding="utf-8") as main_rs:
            main_rs.write("\nmod admission;\n")
        for name in ["admission.rs", "tests.rs"]:
            shutil.copyfile(root / "test-lab/csv-read" / name, host / name)
        sys.path.insert(0, str(root / "qa/steward"))
        import test_b03_csv
        env = dict(os.environ, B03_CASES=cases(test_b03_csv))
        for command in ["test", "clippy"]:
            args = ["cargo", command, "--offline", "--locked", "-p", "lensweft-log-trace",
                    "--test", "csv_read"]
            if command == "clippy":
                args.extend(["--", "-D", "warnings"])
            subprocess.run(args, cwd=root, env=env, check=True, timeout=180)


if __name__ == "__main__":
    main()
