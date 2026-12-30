"""Build, shard, and reconcile the Linux Studio binary test harness."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import hashlib
import html
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
from time import monotonic

SHARDS = 8
TEST_TIMEOUT = 300
PASS = re.compile(r"^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured;", re.M)


def write_json(path, data):
    path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def digest(path):
    with path.open("rb") as binary:
        return hashlib.file_digest(binary, "sha256").hexdigest()


def list_tests(binary, cwd, *options):
    result = subprocess.check_output(
        [binary, "--list", *options], cwd=cwd, text=True, timeout=30
    )
    names = re.findall(r"^(.+): test$", result, re.M)
    count = re.search(r"^(\d+) tests?, 0 benchmarks?$", result, re.M)
    if not count or int(count[1]) != len(names) or len(set(names)) != len(names):
        raise ValueError("Invalid or incomplete libtest inventory")
    return sorted(names)


def schedule(names, timings):
    # Longest first, then give each case to the shard with the least assigned work.
    # The fallback also accounts for process startup for very short or new cases.
    shards = [[] for _ in range(min(SHARDS, len(names)))]
    loads = [0.0] * len(shards)
    for name in sorted(names, key=lambda name: (-timings.get(name, 1), name)):
        index = min(range(len(shards)), key=loads.__getitem__)
        shards[index].append(name)
        loads[index] += timings.get(name, 1)
    return shards


def build(source, out, binaries):
    exe = []
    started = monotonic()
    with subprocess.Popen(
        ["cargo", "test", "--locked", "--bin", "lensweft-studio", "--no-run",
         "--message-format=json-render-diagnostics"],
        cwd=source, stdout=subprocess.PIPE, text=True,
    ) as cargo:
        for line in cargo.stdout:
            event = json.loads(line)
            if (event["reason"] == "compiler-artifact" and event["executable"]
                    and event["target"]["name"] == "lensweft-studio"
                    and event["profile"]["test"]):
                exe.append(Path(event["executable"]))
        if cargo.wait() or len(exe) != 1:
            raise ValueError(f"Expected one successfully built Studio test binary, found {len(exe)}")
    build_seconds = round(monotonic() - started, 2)
    binaries.mkdir(parents=True, exist_ok=True)
    binary = binaries / "lensweft-studio"
    shutil.copy2(exe[0], binary)
    binary = binary.resolve()
    listed = list_tests(binary, source)
    ignored = list_tests(binary, source, "--ignored")
    if not set(ignored) <= set(listed) or len(ignored) >= len(listed):
        raise ValueError("Invalid ignored inventory or zero selected tests")
    selected = sorted(set(listed) - set(ignored))
    # Rounded seconds from a full isolated debug run. Tests below 2s use the fallback.
    timings = read_json(Path(__file__).with_name("studio_linux_timings.json"))
    shards = schedule(selected, timings)
    out.mkdir(parents=True, exist_ok=True)
    commit = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=source, text=True
    ).strip()
    write_json(out / "inventory.json", dict(
        commit=commit, binary_sha256=digest(binary), build_seconds=build_seconds,
        listed=listed, ignored=ignored, shards=shards,
    ))
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        print(f"commit={commit}", file=output)
        print(f"shards={json.dumps(list(range(len(shards))))}", file=output)
    print(f"Built for {commit} in {build_seconds}s. Selected {len(selected)}, ignored {len(ignored)}.")


def run_case(binary, cwd, name, logs):
    started = monotonic()
    with tempfile.TemporaryFile() as output:
        try:
            result = subprocess.run(
                [binary, "--exact", name, "--nocapture"], cwd=cwd,
                stdout=output, stderr=subprocess.STDOUT, timeout=TEST_TIMEOUT,
            )
            status = f"exit {result.returncode}"
        except subprocess.TimeoutExpired:
            result = None
            status = f"timeout after {TEST_TIMEOUT}s"
        seconds = round(monotonic() - started, 3)
        output.seek(0)
        text = output.read().decode("utf-8", errors="replace")
    passed = bool(result and result.returncode == 0 and PASS.search(text))
    record = dict(name=name, passed=passed, seconds=seconds)
    if not passed:
        # Keep the complete output in the receipt artifact. Summarize around the panic.
        log = logs / (hashlib.sha256(name.encode()).hexdigest() + ".log")
        log.write_text(text, encoding="utf-8")
        index = text.find("panicked at")
        start = text.rfind("\n", 0, index) + 1 if index >= 0 else max(0, len(text) - 4000)
        excerpt = text[start:start + 4000]
        record["failure"] = f"{status}\n{excerpt}"
        print(f"FAIL {name}\n{record['failure']}", flush=True)
    return record


def run(source, inventory, binary, index, out):
    started = monotonic()
    inventory = read_json(inventory)
    commit = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=source, text=True
    ).strip()
    binary = binary.resolve()
    if commit != inventory["commit"] or digest(binary) != inventory["binary_sha256"]:
        raise ValueError("Shard checkout or binary differs from the build inventory")
    cases = inventory["shards"][index]
    logs = out / "logs"
    logs.mkdir(parents=True, exist_ok=True)
    workers = min(len(os.sched_getaffinity(0)), len(cases))
    with ThreadPoolExecutor(max_workers=workers) as pool:
        results = list(pool.map(lambda name: run_case(binary, source, name, logs), cases))
    elapsed = round(monotonic() - started, 2)
    write_json(out / "results.json", dict(
        commit=commit, binary_sha256=inventory["binary_sha256"],
        shard=index, elapsed_seconds=elapsed, results=results,
    ))
    failures = sum(not result["passed"] for result in results)
    print(f"Shard {index + 1}: {len(results) - failures}/{len(results)} passed in {elapsed}s")
    return bool(failures)


def verify(inventory, receipts, build_status, shard_status, lint_status, lint_commit, summary):
    errors = []
    listed = Counter(inventory["listed"])
    ignored = Counter(inventory["ignored"])
    selected = listed - ignored
    assignments = inventory["shards"]
    planned = Counter(name for shard in assignments for name in shard)
    if (not selected or any(count != 1 for count in listed.values())
            or any(count != 1 for count in ignored.values())
            or ignored - listed or selected != planned):
        errors.append("Invalid inventory or shard plan")
    if build_status != "success" or shard_status != "success" or lint_status != "success":
        errors.append(f"Build: {build_status}; shards: {shard_status}; format/Clippy: {lint_status}")
    if inventory["commit"] != lint_commit:
        errors.append("Format and Clippy did not record the tested commit")

    seen = Counter()
    recorded = Counter()
    failures = []
    durations = []
    process_seconds = 0
    for receipt in receipts:
        index = receipt["shard"]
        results = receipt["results"]
        recorded.update([index])
        seen.update(result["name"] for result in results)
        if (receipt["commit"] != inventory["commit"]
                or receipt["binary_sha256"] != inventory["binary_sha256"]):
            errors.append(f"Shard receipt {index} has a different commit or binary")
        if (not 0 <= index < len(assignments)
                or Counter(result["name"] for result in results) != Counter(assignments[index])):
            errors.append(f"Shard receipt {index} does not match its assignment")
        failures.extend(result for result in results if result["passed"] is not True)
        durations.append(receipt["elapsed_seconds"])
        process_seconds += sum(result["seconds"] for result in results)
    if recorded != Counter(range(len(assignments))):
        errors.append(f"Expected one receipt per shard, received {dict(sorted(recorded.items()))}")
    for description, names in (
        ("Missing tests", selected - seen), ("Unexpected tests", seen.keys() - selected.keys()),
        ("Duplicate tests", [name for name, count in seen.items() if count > 1]),
    ):
        if names:
            errors.append(f"{description}: {', '.join(sorted(names))}")
    passed = seen.total() - len(failures)
    print(f"### Studio Linux {'FAIL' if errors or failures else 'PASS'}", file=summary)
    print(f"\nCommit `{inventory['commit']}`  ", file=summary)
    print(f"Binary SHA-256 `{inventory['binary_sha256']}`  ", file=summary)
    print(f"Selected {selected.total()} · reported {seen.total()} · passed {passed} · "
          f"failed {len(failures)} · ignored {ignored.total()}\n", file=summary)
    print(f"Cargo test build {inventory['build_seconds']}s · slowest shard "
          f"{max(durations, default=0)}s · total test process time {process_seconds:.2f}s\n",
          file=summary)
    for name in sorted(ignored):
        print(f"- Ignored: `{name}`", file=summary)
    for error in errors:
        print(f"- {error}", file=summary)
    for failure in sorted(failures, key=lambda result: result["name"]):
        print(f"\n#### {failure['name']}\n\n<pre>{html.escape(failure['failure'])}</pre>", file=summary)
    print(f"Selected {selected.total()}, passed {passed}, failed {len(failures)}, ignored {ignored.total()}")
    return bool(errors or failures)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for command, paths in (
        ("build", ("source", "inventory", "binary")),
        ("run", ("source", "inventory", "binary", "out")),
        ("verify", ("inventory", "receipts")),
    ):
        subparser = commands.add_parser(command)
        for path in paths:
            subparser.add_argument(path, type=Path)
        if command == "run":
            subparser.add_argument("shard", type=int)
    args = parser.parse_args()

    if args.command == "build":
        build(args.source, args.inventory, args.binary)
    elif args.command == "run":
        return run(args.source, args.inventory, args.binary, args.shard, args.out)
    else:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            if not args.inventory.is_file():
                print("### Studio Linux FAIL\n\nBuild inventory missing.", file=summary)
                return 1
            return verify(
                read_json(args.inventory),
                [read_json(path) for path in sorted(args.receipts.glob("*/results.json"))],
                os.environ["BUILD_STATUS"], os.environ["SHARD_STATUS"],
                os.environ["LINT_STATUS"], os.environ["LINT_COMMIT"], summary,
            )


if __name__ == "__main__":
    raise SystemExit(main())
