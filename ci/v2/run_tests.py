"""Run Cargo's exact workspace feature set and issue a receipt per test harness."""
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import policy

LISTED = re.compile(r"^(.+): test$", re.MULTILINE)
RESULT = re.compile(r"^test (.+) \.\.\. (ok|ignored|FAILED)(?:,.*)?$", re.MULTILINE)
DOC_START = re.compile(r"^\s*Doc-tests\s+\S+", re.MULTILINE)


def git_text(*args):
    return policy.impact.git(*args).decode().strip()


def commit_parents():
    # git show/rev-list honor the shallow boundary and can hide real parents.
    headers = git_text("cat-file", "commit", "HEAD").split("\n\n", 1)[0]
    return [line.removeprefix("parent ") for line in headers.splitlines() if line.startswith("parent ")]


def identity():
    sha = git_text("rev-parse", "HEAD")
    if sha != os.environ["GITHUB_SHA"]:
        raise ValueError("test checkout mismatch")
    subprocess.run(["git", "diff", "--quiet", "HEAD", "--"], check=True)
    return {
        "commit": sha, "tree": git_text("rev-parse", "HEAD^{tree}"),
        "parents": commit_parents(),
        "run": os.environ["GITHUB_RUN_ID"], "attempt": os.environ["GITHUB_RUN_ATTEMPT"],
    }


def capture(command, **kwargs):
    completed = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                               encoding="utf-8", errors="replace", **kwargs)
    if completed.returncode:
        print(completed.stdout, flush=True)
        raise subprocess.CalledProcessError(completed.returncode, command)
    return completed.stdout


def execute(command):
    # Stream progress so a timeout still leaves the most recent completed harness visible.
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          encoding="utf-8", errors="replace", bufsize=1) as child:
        lines = []
        for line in child.stdout:
            print(line, end="", flush=True)
            lines.append(line)
        return child.wait(), "".join(lines)


def harness_info(package, target):
    kind, = target["kind"]
    key = ":".join((package, kind, target["name"]))
    return key, policy.harness_group(package, kind, target["name"])


def executable_digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def compile_inventory(command, packages):
    build = subprocess.run([*command, "--no-run", "--message-format=json"],
                           stdout=subprocess.PIPE, encoding="utf-8")
    by_id = {p["id"]: p["name"] for p in packages.values()}
    inventory = {}
    for line in build.stdout.splitlines():
        artifact = json.loads(line)
        if artifact["reason"] != "compiler-artifact":
            if artifact["reason"] == "compiler-message":
                print(artifact["message"].get("rendered") or "", end="", flush=True)
            continue
        executable = artifact["executable"]
        package = by_id.get(artifact["package_id"])
        if not package or not executable or not artifact["profile"]["test"]:
            continue
        key, group = harness_info(package, artifact["target"])
        name = Path(executable).name
        if name in inventory or any(row["key"] == key for row in inventory.values()):
            raise ValueError(f"ambiguous Cargo test executable: {key}")
        path = Path(executable).resolve(strict=True)
        inventory[name] = {"key": key, "group": group, "features": sorted(artifact["features"]),
                           "executable": str(path)}
        if group in policy.QUEUE_GROUPS:
            inventory[name]["queue_binary"] = executable_digest(path)
    build.check_returncode()
    if not inventory:
        raise ValueError("Cargo returned an empty test inventory")
    return inventory


def configure_windows_root_build(env, workspace, cargo_home):
    """Set the same reproducibility controls for each independently built root receipt."""
    if env.get("CARGO_BUILD_TARGET") != "x86_64-pc-windows-msvc":
        raise ValueError("Windows root qualification requires the pinned MSVC target")
    for name in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS",
                 "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS"):
        if env.get(name):
            raise ValueError(f"unexpected pre-existing Windows Rust flags: {name}")
    if env.get("CARGO_INCREMENTAL") not in (None, "", "0"):
        raise ValueError("incremental Cargo compilation conflicts with Windows parity")
    env["CARGO_INCREMENTAL"] = "0"
    # Encoded flags preserve each complete argument even for roots with spaces.
    # Do not normalize a built executable or tell the gate to accept differing bytes.
    flags = [
        f"--remap-path-prefix={workspace}=/lensweft-src",
        f"--remap-path-prefix={cargo_home}=/lensweft-cargo",
        "-Clink-arg=/Brepro",
        "-Clink-arg=/INCREMENTAL:NO",
        "-Clink-arg=/PDBALTPATH:%_PDB%",
    ]
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)


def build_inputs(command):
    """Identity of non-path inputs shared by the Windows root test jobs."""
    return {
        "lock": policy.committed_sha256("Cargo.lock", Path.cwd()),
        "toolchain": policy.committed_sha256("rust-toolchain.toml", Path.cwd()),
        "rustc": capture(["rustc", "-vV"]).strip(),
        "cargo": capture(["cargo", "-Vv"]).strip(),
        "command": command,
        "codegen_env": {
            key: hashlib.sha256(os.environ.get(key, "").encode()).hexdigest()
            for key in policy.CODEGEN_ENV
        },
    }


def harness_cases(executable, key, group):
    listed = LISTED.findall(capture([executable, "--list", "--format", "terse"]))
    ignored = LISTED.findall(capture([executable, "--list", "--ignored", "--format", "terse"]))
    allowed = policy.INVENTORY["ignored"].get(key, [])
    if (len(set(listed)) != len(listed) or len(set(ignored)) != len(ignored)
            or not set(ignored) <= set(listed)):
        raise ValueError(f"{key}: ambiguous libtest inventory")
    if set(ignored) != set(allowed):
        raise ValueError(f"{key} ignored tests: expected {allowed}, got {ignored}")
    if group == "oracle" and not set(policy.INVENTORY["f4_oracle"]["tests"]) <= set(listed) - set(ignored):
        raise ValueError("required Format 5 Oracle tests missing or ignored")
    return listed, ignored


def reconcile_output(listed, ignored, results, context):
    expected = Counter((name, "ignored" if name in ignored else "ok") for name in listed)
    actual = Counter(results)
    if expected != actual:
        raise ValueError(f"{context} test mismatch; missing={expected - actual}, unexpected={actual - expected}")
    return [[name, outcome] for name, outcome in sorted(expected.elements())]


def logfile_results(text, ignored):
    for line in text.splitlines():
        outcome, name = line.split(" ", 1)
        if outcome == "ignored:":
            matches = [case for case in ignored if name.endswith(" " + case)]
            if len(matches) != 1:
                raise ValueError("could not attribute libtest ignored result")
            name, = matches
            outcome = "ignored"
        yield name, outcome


def run_harness(args):
    session = Path(os.environ["CI_V2_SESSION"])
    spec = json.loads((session / "inventory.json").read_text(encoding="utf-8"))
    executable = Path(args[0]).resolve(strict=True)
    target = dict(spec["binaries"][executable.name])
    if Path(target.pop("executable")) != executable:
        raise ValueError("Cargo invoked a different executable than the inventoried artifact")
    key, group = target["key"], target["group"]
    marker = hashlib.sha256(key.encode()).hexdigest()
    # Claim before listing or executing so a duplicate cannot run its tests again.
    (session / f"{marker}.claim").touch(exist_ok=False)
    status = "excluded"
    cases = []
    code = 0
    selected = spec["group"] in (group, "baseline")
    # Claim no execution for excluded harnesses; just list their test identities.
    # All Queue/Oracle leaves and baseline independently cross-check the same roster.
    compare_inventory = group in policy.QUEUE_GROUPS and spec["group"] in policy.QUEUE_GROUPS | {"baseline"}
    listing = {}
    compiled_digest = target.pop("queue_binary", None)
    def check_executable(phase):
        if compare_inventory and (not compiled_digest or executable_digest(executable) != compiled_digest):
            raise ValueError(f"{key}: Queue executable changed {phase}")

    if compare_inventory:
        check_executable("after Cargo inventory")
        listing["queue_binary"] = compiled_digest
    if selected or compare_inventory:
        listed, ignored = harness_cases(str(executable), key, group)
    if compare_inventory:
        listing["queue_cases"] = [[name, "ignored" if name in ignored else "ok"] for name in sorted(listed)]
    if selected:
        # Some reliability cases spawn the same executable and inherit its stdout.
        # The pinned libtest logfile belongs to the parent harness invocation only.
        logfile = session / f"{marker}.log"
        check_executable("before execution")
        try:
            code, _ = execute([str(executable), *args[1:], "--logfile", str(logfile)])
        finally:
            check_executable("after execution")
        status = "failed" if code else "passed"
        if not code:
            logged = logfile.read_text(encoding="utf-8")
            cases = reconcile_output(listed, ignored, logfile_results(logged, ignored), key)
    else:
        print(f"CI V2: excluded {key} from {spec['group']} (assigned to {group})", flush=True)
    # A stale or duplicate final receipt must not be replaced.
    with (session / f"{marker}.json").open("x", encoding="utf-8") as receipt:
        json.dump({**target, **listing, "status": status, "cases": cases}, receipt)
    return code


def docs(command, output):
    # Keep compile-fail doctests in Cargo's ordinary workspace invocation.
    start = DOC_START.search(output)
    doc_output = output[start.start():] if start else ""
    list_output = capture([*command, "--doc", "--", "--list", "--format", "terse"])
    listed = LISTED.findall(list_output)
    ignored = LISTED.findall(capture([*command, "--doc", "--", "--list", "--ignored", "--format", "terse"]))
    if ignored or not DOC_START.search(list_output) or not start:
        raise ValueError("missing doc harness or unexpected ignored doctest")
    # rustdoc reports these qualifiers in pretty output but omits them from --list.
    results = [(re.sub(r"(?<=\)) - (compile fail|should panic)$", "", name), outcome)
               for name, outcome in RESULT.findall(doc_output)]
    return reconcile_output(listed, ignored, results, "doctests")


def qualify(group, output_path, cargo_args):
    if group not in policy.ROOT_GROUPS | {"baseline", "studio"}:
        raise ValueError("unknown Windows test group")
    started = time.monotonic()
    source = identity()
    studio = group == "studio"
    packages = policy.members(Path.cwd())
    if studio and set(packages) != {"lensweft-studio"}:
        raise ValueError("Studio test invocation must use its workspace")
    if not studio and not set(policy.INVENTORY["packages"]) <= packages.keys():
        raise ValueError("root workspace lost an inventoried package")
    triple = os.environ["CARGO_BUILD_TARGET"]
    command = ["cargo", "test", "--locked", *cargo_args]
    if studio:
        command.extend([
            "--release", "--offline", "--target-dir", "target-gpui-tests",
            "--config", "profile.release.package.gpui.debug-assertions=true",
            "--config", "profile.release.package.gpui-macros.debug-assertions=true",
        ])
    else:
        command.append("--workspace")
    os.environ["CARGO_TERM_COLOR"] = "never"
    if not studio:
        cargo_home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
        configure_windows_root_build(os.environ, Path.cwd().resolve(), cargo_home.resolve())
    inputs = build_inputs(command) if not studio else None
    binaries = compile_inventory(command, packages)
    oracle = (policy.ROOT / policy.INVENTORY["f4_oracle"]["path"]).is_file()
    has_oracle = any(entry["group"] == "oracle" for entry in binaries.values())
    if not studio and oracle != has_oracle:
        raise ValueError("Oracle target does not match tracked source")
    with tempfile.TemporaryDirectory(prefix="lw-ci-v2-") as directory:
        session = Path(directory)
        (session / "inventory.json").write_text(
            json.dumps({"group": group, "binaries": binaries}), encoding="utf-8",
        )
        runner = json.dumps([sys.executable, "-I", str(Path(__file__).resolve()), "--runner"], ensure_ascii=False)
        os.environ["CI_V2_SESSION"] = directory
        # Explicit targets avoid repeating doctests on every shard. The foundation shard
        # runs the root doctests and the baseline retains Cargo's default invocation.
        scope = [] if group in {"baseline", "studio"} else ["--lib", "--bins", "--tests"]
        code, output = execute([
            *command, "--config", f"target.{triple}.runner={runner}", *scope, "--", "--format", "pretty"
        ])
        receipts = []
        for path in session.glob("*.json"):
            if path.name != "inventory.json":
                receipts.append(json.loads(path.read_text(encoding="utf-8")))
        expected = {row["key"] for row in binaries.values()}
        if not code and {row["key"] for row in receipts} != expected:
            raise ValueError("Cargo did not invoke exactly the inventoried test harnesses")
    doc_cases = []
    if not code and group == "foundation":
        code, output = execute([*command, "--doc", "--", "--format", "pretty"])
    if not code and group in {"foundation", "baseline"}:
        doc_cases = docs(command, output)
    if identity() != source:
        raise ValueError("checkout changed during qualification")
    output_path.write_text(json.dumps({
        **source, "group": group, "target": triple, "success": code == 0,
        "elapsed_seconds": round(time.monotonic() - started, 3),
        "dependency_cache_exact_hit": os.environ.get("DEPENDENCY_CACHE_HIT") or None,
        "build_inputs": inputs,
        "harnesses": sorted(receipts, key=lambda row: row["key"]), "docs": doc_cases,
    }, indent=2) + "\n", encoding="utf-8")
    return code


if __name__ == "__main__":
    # A failed test can print any character, and the log must go on after it.
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if sys.argv[1] == "--runner":
        sys.exit(run_harness(sys.argv[2:]))
    sys.exit(qualify(sys.argv[1], Path(sys.argv[2]), sys.argv[3:]))
