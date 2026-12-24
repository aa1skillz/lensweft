"""Plan against the tested tree, with the legacy policy as a non-Cargo input."""
import hashlib
import json
from pathlib import Path
import os
import subprocess
import sys
import tomllib

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import impact

INVENTORY = json.loads((HERE / "inventory.json").read_text())
QUEUE_SHARDS = ("queue_1", "queue_2", "queue_3")
# Pin only the transfers needed to distribute the measured case counts on the
# pinned inventory. Whole harnesses stay intact; test counts are not timings.
QUEUE_TARGET_OVERRIDES = {
    "lensweft-queue:lib:lensweft_queue": "queue_1",
    "lensweft-queue:test:claims": "queue_3",
    "lensweft-queue:test:format5_anchor": "queue_3",
}
QUEUE_GROUPS = frozenset(QUEUE_SHARDS) | {"oracle"}
CODEGEN_ENV = ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_PROFILE_TEST_OPT_LEVEL",
               "CARGO_PROFILE_TEST_DEBUG", "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS",
               "CARGO_INCREMENTAL", "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER",
               "CC", "CFLAGS", "AR", "ARFLAGS", "CC_x86_64_pc_windows_msvc",
               "CFLAGS_x86_64_pc_windows_msvc", "AR_x86_64_pc_windows_msvc",
               "ARFLAGS_x86_64_pc_windows_msvc")
ROOT_GROUPS = (frozenset(INVENTORY["packages"].values()) - {"queue"}) | QUEUE_GROUPS
FULL = ROOT_GROUPS | INVENTORY["proofs"].keys()
FAST = {"reference", "windows"}
# Only the Studio build reads these. studio/samples stays out: Runtime tests embed it.
STUDIO_ASSETS = tuple(impact.glob_re(p) for p in (
    "studio/README.md", "studio/locales/en.json", "studio/locales/vi.json",
    "studio/assets/**.svg", "studio/src/**.svg",
))
# Inventory reviewed for the required-gate cutover; drift restores FULL.
STUDIO_CUTOVER_INVENTORY = "914ba01ee85943547a9f383e335dcdffeeeb454881cfdb5a5382f5db2e26994d"
ROOT = HERE.parents[1]


def committed_sha256(path, root=ROOT):
    """SHA-256 of a file as committed at HEAD, independent of checkout line-ending conversion.

    Windows runners check out `* text=auto` files such as Cargo.lock with CRLF (core.autocrlf=true), so hashing
    the working tree gives a different digest there than on the Linux gate for the same commit.
    """
    blob = subprocess.run(["git", "cat-file", "blob", f"HEAD:{path}"], cwd=root, check=True,
                          capture_output=True).stdout
    return hashlib.sha256(blob).hexdigest()


def harness_group(package, kind, name):
    if package == "lensweft-studio":
        return "studio"
    if (package, kind, name) == ("lensweft-queue", "test", "format5_oracle"):
        return "oracle"
    if package == "lensweft-queue":
        key = ":".join((package, kind, name))
        # Hash the canonical Cargo target key, never the binary hash, path or case name.
        # New targets cannot shift the assignment of existing targets.
        return QUEUE_TARGET_OVERRIDES.get(
            key, QUEUE_SHARDS[hashlib.sha256(key.encode("utf-8")).digest()[0] % len(QUEUE_SHARDS)]
        )
    return INVENTORY["packages"].get(package, "foundation")


def members(root):
    output = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"],
        cwd=root, timeout=90,
    )
    data = json.loads(output)
    wanted = set(data["workspace_members"])
    result = {
        p["name"]: p for p in data["packages"] if p["id"] in wanted
    }
    if not result or len(result) != len(wanted):
        raise ValueError("incomplete Cargo workspace inventory")
    return result


def graph(root):
    packages = members(root)
    studio = root / "studio/Cargo.toml"
    # Studio has its own workspace and materializes patched vendors only on its runner.
    # Read its Cargo manifest for all local edges, including target-specific sections.
    manifest = tomllib.loads(studio.read_text(encoding="utf-8"))
    sections = [manifest, *manifest.get("target", {}).values()]
    deps = [
        root / "studio" / spec["path"] / "Cargo.toml"
        for section in sections
        for kind in ("dependencies", "build-dependencies", "dev-dependencies")
        for spec in section.get(kind, {}).values()
        if isinstance(spec, dict) and "path" in spec
    ]
    manifests = {Path(p["manifest_path"]).resolve(): name for name, p in packages.items()}
    if studio.resolve() in manifests or manifest["package"]["name"] != "lensweft-studio" or not deps:
        raise ValueError("unexpected Studio workspace")
    reverse = {name: set() for name in packages}
    for name, package in packages.items():
        for dep in package["dependencies"]:
            if dep.get("source") is None and not dep.get("path"):
                raise ValueError("local Cargo dependency lacks path")
            if dep.get("path"):
                dependency = (Path(dep["path"]) / "Cargo.toml").resolve()
                reverse[manifests[dependency]].add(name)
    for dependency in deps:
        reverse[manifests[dependency.resolve()]].add("lensweft-studio")
    return {str(p.parent.relative_to(root)): name for p, name in manifests.items()}, reverse


def affected(owners, reverse):
    closure = set(owners)
    pending = list(owners)
    while pending:
        for consumer in reverse.get(pending.pop(), set()) - closure:
            closure.add(consumer)
            pending.append(consumer)
    return closure


def plan(event, sha, base, pr_head, profile="shadow", root=ROOT):
    if profile not in {"shadow", "selective", "studio-only", "full", "nightly", "release"}:
        raise ValueError("unknown qualification profile")
    rules = impact.load_rules(root / "ci/impact_rules.json")
    legacy = impact.build_plan(rules, event, sha, base, pr_head, cwd=root)
    if event == "pull_request" and (
        not base or not pr_head or legacy["base"] != base
        or impact.git("rev-list", "--parents", "-n", "1", sha, cwd=root).decode().split()
        != [sha, base, pr_head]
    ):
        raise impact.IdentityError("PR merge parents must exactly match the event")
    paths = impact.changed_paths(legacy["base"], sha, root)
    paths = sorted(set(paths)) if paths is not None else None
    selected, owners = set(FAST), set()
    reasons = set(legacy["reasons"])
    full = event != "pull_request" or profile in ("full", "nightly", "release") or paths is None
    if profile == "studio-only" and not (
        paths and all(impact.normalize(path) == path and path.startswith("studio/src/")
                      and path.endswith(".rs") for path in paths)
    ):
        full = True
        reasons.add("studio-only-ineligible-full-fallback")
    if full:
        reasons.add("full-event-or-unavailable-diff")
    elif paths:
        # A symlink or submodule under a locally owned prefix can reference shared code.
        try:
            entries = impact.git("diff", "--raw", "--no-abbrev", "--no-renames", "-z",
                                 legacy["base"], sha, cwd=root).split(b"\0")
            regular = {b":000000", b":100644", b":100755", b"000000", b"100644", b"100755"}
            if any(set(entry.split()[:2]) - regular for entry in entries[::2] if entry):
                full = True
                reasons.add("non-regular-git-entry")
        except subprocess.CalledProcessError:
            full = True
            reasons.add("git-entry-metadata-unavailable")
    try:
        locations, reverse = graph(root)
        if set(locations.values()) != INVENTORY["packages"].keys():
            raise ValueError("unassigned workspace packages")
    except (KeyError, OSError, ValueError, subprocess.SubprocessError):
        locations, reverse = {}, {}
        reasons.add("cargo-graph-incomplete")
        full = True
    docs = [impact.glob_re(p) for p in rules["docs_allowlist"]]
    for raw in paths or ():
        path = impact.normalize(raw)
        if path is None:
            full = True
            reasons.add("unsafe-path")
            continue
        jobs, mode, why, unknown = impact.classify([path], rules)
        if mode == "full" and not unknown:
            full = True
        if (Path(path).name in {"Cargo.toml", "Cargo.lock", "build.rs", "rust-toolchain", "rust-toolchain.toml"}
                or ".cargo" in path.split("/")):
            full = True
            reasons.add("shared-build-or-dependency-input")
        owner = next((locations[prefix] for prefix in sorted(locations, key=len, reverse=True)
                      if path.startswith(prefix + "/")), None)
        # Only Cargo's normal source/test paths are locally classified. Shared and
        # unclassified assets take the full path even when under a known package.
        if owner and path.endswith(".rs") and any(
            path.startswith(f"{prefix}/{kind}/") and locations[prefix] == owner
            for prefix in locations for kind in ("src", "tests", "examples")
        ):
            owners.add(owner)
        elif path.startswith("studio/src/") and path.endswith(".rs"):
            owners.add("lensweft-studio")
        elif mode == "targeted" and any(p.fullmatch(path) for p in STUDIO_ASSETS):
            owners.add("lensweft-studio")
        elif not any(p.fullmatch(path) for p in docs) or mode == "full":
            full = True
            reasons.add("unclassified-or-shared-path")
        selected.update(set(jobs) & {"studio", "native_uia"})
        if unknown and owner:
            reasons.difference_update(why)
    closure = affected(owners, reverse) if owners else set()
    selected.update(INVENTORY["packages"][p] for p in closure if p in INVENTORY["packages"])
    if closure - {"lensweft-studio"}:
        selected.add("foundation")  # root doctests run with the entire workspace
    if "lensweft-studio" in closure:
        selected.add("studio")
    if "queue" in selected:
        selected.remove("queue")
        selected.update(QUEUE_GROUPS | {"native_uia"})
    if full:
        selected = set(FULL)
    oracle = (root / INVENTORY["f4_oracle"]["path"]).is_file()
    format5 = root / "crates/lensweft-queue/src/format5"
    if not oracle and (format5.exists() or format5.with_suffix(".rs").exists()
                       or (legacy["base"] and subprocess.run(
                           ["git", "cat-file", "-e", f'{legacy["base"]}:{INVENTORY["f4_oracle"]["path"]}'],
                           cwd=root, capture_output=True,
                       ).returncode == 0)):
        raise ValueError("Format 5 Oracle missing")
    # Shadow never uses the hypothetical selection for gating.
    active = (set(selected) if profile in {"selective", "studio-only"} else
              set(FULL) | {"baseline"} if profile == "shadow" else set(FULL))
    if profile in {"nightly", "release"}:
        active.add("advisories")
    if not oracle:
        active.discard("oracle")
        selected.discard("oracle")
    if profile in {"nightly", "release"}:
        selected.add("advisories")
    return {
        "schema": 3, "profile": profile, "event": event, "base": legacy["base"],
        "pr_head": legacy["pr_head"], "tested_commit": sha, "tested_tree": legacy["tested_tree"],
        "tier": "full" if full else ("affected" if owners else "fast"),
        "changed_paths": paths, "affected_packages": sorted(closure), "reasons": sorted(reasons),
        "selected": sorted(selected), "required": sorted(active),
        "oracle_present": oracle,
    }


def studio_only_plan(event, sha, base, pr_head, root=ROOT):
    """Return the exact short plan only after inventory and identity checks."""
    try:
        root = Path(root).resolve()
        inventory = (root / "ci/v2/inventory.json").read_bytes()
        if INVENTORY["schema"] != 1 or hashlib.sha256(inventory).hexdigest() != STUDIO_CUTOVER_INVENTORY:
            return None
        result = plan(event, sha, base, pr_head, "studio-only", root)
    except (impact.IdentityError, KeyError, OSError, ValueError, TypeError, AttributeError,
            subprocess.SubprocessError):
        return None
    if (result["tier"] == "affected" and result["oracle_present"]
            and result["affected_packages"] == ["lensweft-studio"]
            and set(result["required"]) == FAST | {"studio"}):
        return result
    return None


def from_env():
    event = os.environ["GITHUB_EVENT_NAME"]
    args = (event, os.environ["GITHUB_SHA"], os.environ.get("BASE", ""), os.environ.get("PR_HEAD", ""))
    if event == "push":
        if os.environ.get("GITHUB_REF") != "refs/heads/main" or args[3]:
            raise impact.IdentityError("push qualification requires main and no PR head")
        return plan(*args, "shadow")
    if impact.studio_cutover_enabled(event):
        selected = studio_only_plan(*args)
        if selected is not None:
            return selected
        return plan(*args, "shadow")
    return plan(*args, os.environ["PROFILE"])


if __name__ == "__main__":
    result = from_env()
    value = json.dumps(result, sort_keys=True, ensure_ascii=True)
    Path("ci-v2-plan.json").write_text(value + "\n", encoding="utf-8")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        # Keep exact paths in the artifact only. Job expressions consume fixed IDs.
        output.write("required=" + json.dumps(result["required"]) + "\n")
