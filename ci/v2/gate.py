"""Fail closed on plan, dependency outcome, exact identity and coverage mismatches."""
from datetime import datetime
import hashlib
import json
import os
import subprocess
from pathlib import Path
import sys
from urllib.request import Request, urlopen

sys.path.insert(0, str(Path(__file__).resolve().parent))
import policy
from run_tests import git_text, harness_info, identity

LEAVES = {
    "plan": ["plan"],
    "selftest": ["selftest"],
    "advisories": ["advisories / RustSec advisories (both lockfiles)"],
    **{caller: list(leaves) for caller, leaves in policy.INVENTORY["proofs"].items()},
}
PROOF_STEPS = {
    leaf: steps for leaves in policy.INVENTORY["proofs"].values() for leaf, steps in leaves.items()
}
PROOF_STEPS.update({
    "plan": ["Compute full execution and hypothetical selective plans"],
    "advisories / RustSec advisories (both lockfiles)": ["Advisories, root workspace and Studio workspace"],
})
for group in policy.ROOT_GROUPS | {"baseline"}:
    leaf = f"{group} / {group}"
    LEAVES[group] = [leaf]
    PROOF_STEPS[leaf] = ["Enumerate and run Cargo test harnesses"]


def require(condition, message):
    if not condition:
        raise ValueError(message)


def outcomes(expected, needs):
    required = set(expected["required"]) | {"plan", "selftest"}
    require(set(needs) == LEAVES.keys(), "caller job set differs from gate inventory")
    for name, result in needs.items():
        want = "success" if name in required else "skipped"
        require(result.get("result") == want, f"{name}: expected {want}, got {result.get('result')}")
    return required


def is_sha(value):
    return isinstance(value, str) and len(value) == 40 and all(char in "0123456789abcdef" for char in value)


def expected_run_head(expected):
    """The commit GitHub records as the run head: the PR head for pull_request, else the tested commit."""
    head = expected["pr_head"] if expected["event"] == "pull_request" else expected["tested_commit"]
    require(is_sha(head), "expected run head identity unavailable")
    return head


def bind_identity(expected, source, run):
    """Bind the independently recomputed plan, the checked-out merge and the hosted run object."""
    head = expected_run_head(expected)
    require(source["commit"] == expected["tested_commit"] and source["tree"] == expected["tested_tree"],
            "checked-out revision differs from the planned tested revision")
    if expected["event"] == "pull_request":
        require(source["parents"] == [expected["base"], expected["pr_head"]],
                "tested merge parents differ from the pull request base and head")
    else:
        require(not expected["pr_head"], "unexpected pull request head outside a pull request")
    require(run.get("id") == int(source["run"]) and run.get("run_attempt") == int(source["attempt"]),
            "hosted run object is not the attempted run")
    require(run.get("event") == expected["event"], "hosted run event differs from the plan")
    require(run.get("head_sha") == head, "hosted run head differs from the expected revision")
    return head


def job_timings(jobs, required, source=None, run_head=None):
    expected = {leaf for name in required for leaf in LEAVES[name]}
    metrics = {}
    starts, ends = [], []
    identities = set()
    for job in jobs:
        name = job["name"]
        if name not in expected:
            continue
        require(name not in metrics, f"duplicate job: {name}")
        require(job["status"] == "completed" and job["conclusion"] == "success",
                f"required leaf job did not succeed: {name}")
        for proof in PROOF_STEPS.get(name, []):
            steps = [step for step in job["steps"] if step["name"] == proof]
            require(len(steps) == 1 and steps[0]["status"] == "completed"
                    and steps[0]["conclusion"] == "success", f"{name}: proof step incomplete: {proof}")
        if source is not None:
            require(job.get("run_attempt") == int(source["attempt"]), f"{name}: job belongs to another attempt")
            identities.add(job.get("head_sha"))
        start = datetime.fromisoformat(job["started_at"])
        end = datetime.fromisoformat(job["completed_at"])
        require(end >= start, f"job duration invalid: {name}")
        starts.append(start)
        ends.append(end)
        metrics[name] = {
            "elapsed_seconds": (end - start).total_seconds(),
            "runner_labels": job["labels"],
        }
    if source is not None:
        require(is_sha(run_head), "expected run head identity unavailable")
        require(identities == {run_head}, "required jobs report a tested revision different from the expected run head")
    require(set(metrics) == expected, f"missing successful leaf jobs: {sorted(expected - metrics.keys())}")
    root = [metrics[f"{group} / {group}"]["elapsed_seconds"]
            for group in policy.ROOT_GROUPS & required]
    comparison = None
    if "baseline" in required and root:
        comparison = {
            "full_cargo_runner_seconds": metrics["baseline / baseline"]["elapsed_seconds"],
            "longest_shard_runner_seconds": max(root),
            "all_shards_runner_seconds": sum(root),
        }
    return {
        "jobs": metrics,
        "root_shadow_comparison": comparison,
        "qualification_wall_seconds": (max(ends) - min(starts)).total_seconds(),
        "aggregate_runner_seconds": sum(row["elapsed_seconds"] for row in metrics.values()),
        "scope": "completed qualification jobs, excluding evidence gate and time before first job started",
    }


def receipt_rows(group, receipt, source):
    for key, expected in source.items():
        require(receipt.get(key) == expected, f"{group}: mismatched {key}")
    require(receipt["group"] == group and receipt["success"] is True
            and receipt["target"] == "x86_64-pc-windows-msvc", f"{group}: invalid receipt")
    rows = {}
    for row in receipt["harnesses"]:
        key = row["key"]
        require(key not in rows, f"{group}: duplicate harness {key}")
        package, kind, name = key.split(":")
        known, owner = policy.harness_group(package, kind, name), row["group"]
        require(owner == known and (owner == "studio") == (group == "studio"), f"{group}: wrong owner of {key}")
        selected = group in {owner, "baseline"}
        require(row["status"] == ("passed" if selected else "excluded"), f"{group}: missing execution of {key}")
        names = set()
        ignored = set()
        for case, status in row["cases"]:
            require(selected and case not in names and status in ("ok", "ignored"), f"{key}: invalid case result")
            names.add(case)
            if status == "ignored":
                ignored.add(case)
        if selected:
            require(ignored == set(policy.INVENTORY["ignored"].get(key, [])), f"{key}: ignored inventory differs")
            if owner == "oracle":
                require(set(policy.INVENTORY["f4_oracle"]["tests"]) <= names - ignored,
                        "required Oracle cases missing")
        compare_inventory = owner in policy.QUEUE_GROUPS and group in policy.QUEUE_GROUPS | {"baseline"}
        require(("queue_cases" in row) == compare_inventory, f"{group}: missing or unexpected Queue listing for {key}")
        require(("queue_binary" in row) == compare_inventory, f"{group}: missing or unexpected Queue binary for {key}")
        if compare_inventory:
            require(is_digest(row["queue_binary"]), f"{group}: invalid Queue executable digest for {key}")
        if compare_inventory:
            listing = row["queue_cases"]
            require(isinstance(listing, list) and listing == sorted(listing)
                    and len({name for name, _ in listing}) == len(listing)
                    and all(isinstance(name, str) and name and status in ("ok", "ignored")
                            for name, status in listing), f"{group}: invalid Queue listing for {key}")
            require({name for name, status in listing if status == "ignored"}
                    == set(policy.INVENTORY["ignored"].get(key, [])), f"{key}: Queue listing ignored inventory differs")
            if selected:
                require(listing == sorted(row["cases"]), f"{group}: Queue listing/results differ for {key}")
        rows[key] = row
    require(rows and any(row["status"] == "passed" and any(status == "ok" for _, status in row["cases"])
                         for row in rows.values()), f"{group}: no executed cases")
    require(group in {"baseline", "foundation"} or not receipt["docs"], f"{group}: unexpected doctests")
    docs = receipt["docs"]
    require(len(docs) == len({name for name, _ in docs}) and all(outcome == "ok" for _, outcome in docs),
            f"{group}: duplicate or incomplete doctest evidence")
    return rows


def target_floor(workspace):
    packages = policy.members(workspace)
    return {harness_info(package, target)[0] for package, metadata in packages.items()
            for target in metadata["targets"] if target["test"]}


def is_digest(value):
    return isinstance(value, str) and len(value) == 64 and all(c in "0123456789abcdef" for c in value)


def coverage(expected, receipts, source, root_floor, studio_floor, pinned_build=None):
    groups = set(expected["required"]) & (policy.ROOT_GROUPS | {"baseline", "studio"})
    require(set(receipts) == groups, "receipt set differs from required test jobs")
    groups_rows = {group: receipt_rows(group, receipts[group], source) for group in groups}
    if groups & policy.QUEUE_GROUPS:
        require(set(policy.QUEUE_SHARDS) <= groups, "required Queue cohort omitted a shard")
        require(("oracle" in groups) == expected["oracle_present"], "required Queue cohort Oracle mismatch")
    shared_inputs = None
    queue_inventory = None
    queue_binaries = None
    for group, rows in sorted(groups_rows.items()):
        if group == "studio":
            continue
        inputs = receipts[group]["build_inputs"]
        require(isinstance(inputs, dict) and set(inputs) == {"lock", "toolchain", "rustc", "cargo", "command", "codegen_env"},
                f"{group}: incomplete shared build identity")
        require(all(is_digest(inputs[field]) for field in ("lock", "toolchain")),
                f"{group}: invalid shared build digest")
        require(inputs["command"] == ["cargo", "test", "--locked", "--workspace"]
                and all(isinstance(inputs[field], str) and inputs[field] for field in ("rustc", "cargo"))
                and isinstance(inputs["codegen_env"], dict)
                and set(inputs["codegen_env"]) == set(policy.CODEGEN_ENV)
                and all(is_digest(value) for value in inputs["codegen_env"].values()),
                f"{group}: invalid shared build inputs")
        if shared_inputs is None:
            shared_inputs = inputs
        require(shared_inputs == inputs, f"{group}: shared lock, toolchain, or Cargo configuration differs")
        if pinned_build is not None:
            require(all(inputs[key] == value for key, value in pinned_build.items()),
                    f"{group}: lock or toolchain digest differs from gate checkout")
        if group in policy.QUEUE_GROUPS | {"baseline"}:
            listing = {key: row["queue_cases"] for key, row in rows.items() if "queue_cases" in row}
            binaries = {key: row["queue_binary"] for key, row in rows.items() if "queue_binary" in row}
            if queue_inventory is None:
                queue_inventory = listing
                queue_binaries = binaries
            require(queue_inventory == listing, f"{group}: Queue/Oracle case inventory differs")
            require(queue_binaries == binaries, f"{group}: Queue/Oracle executable bytes differ")
    if "studio" in groups:
        require(studio_floor <= groups_rows["studio"].keys(), "Studio receipt omitted a Cargo test target")
    partition = {}
    root_inventory = None
    for group, rows in sorted(groups_rows.items()):
        if group in {"studio", "baseline"}:
            continue
        inventory = {key: (row["group"], row["features"]) for key, row in rows.items()}
        if root_inventory is None:
            root_inventory = inventory
        require(root_inventory == inventory, f"{group}: Cargo inventory or workspace features differ")
        for key, row in rows.items():
            if row["status"] == "passed":
                require(key not in partition, f"duplicate execution of {key}")
                partition[key] = row
    if root_inventory is not None:
        require(root_floor <= root_inventory.keys(), "root receipts omitted a Cargo test target")
        expected_harnesses = {
            key for key, (owner, _) in root_inventory.items() if owner in groups
        }
        require(partition.keys() == expected_harnesses, "parallel shards omitted a required root harness")
    if "foundation" in groups:
        require(len(receipts["foundation"]["docs"]) >= policy.INVENTORY["minimum_root_doctests"],
                "root doctest coverage below the inventoried floor")
    if "baseline" in groups:
        require(partition == groups_rows["baseline"], "shadow mismatch against the full Cargo test harnesses")
        require(receipts["foundation"]["docs"] == receipts["baseline"]["docs"], "shadow doctest mismatch")
    group_counts = {}
    for group, rows in groups_rows.items():
        cases = [status for row in rows.values() for _, status in row["cases"]]
        group_counts[group] = {
            "passed": cases.count("ok") + len(receipts[group]["docs"]),
            "ignored": cases.count("ignored"),
            "executed_harnesses": sum(row["status"] == "passed" for row in rows.values()),
            "elapsed_seconds": receipts[group]["elapsed_seconds"],
            "dependency_cache_exact_hit": receipts[group].get("dependency_cache_exact_hit"),
        }
    return group_counts


def actions_run():
    api, repo, run, attempt = (os.environ[key] for key in (
        "GITHUB_API_URL", "REPOSITORY", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"
    ))
    url = f"{api}/repos/{repo}/actions/runs/{run}/attempts/{attempt}"
    request = Request(url, headers={"Authorization": f'Bearer {os.environ["ACTIONS_TOKEN"]}',
                                    "Accept": "application/vnd.github+json"})
    with urlopen(request, timeout=20) as response:
        return json.load(response)


def actions_jobs():
    api, repo, run, attempt = (os.environ[key] for key in (
        "GITHUB_API_URL", "REPOSITORY", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"
    ))
    url = f"{api}/repos/{repo}/actions/runs/{run}/attempts/{attempt}/jobs?per_page=100"
    request = Request(url, headers={"Authorization": f'Bearer {os.environ["ACTIONS_TOKEN"]}',
                                    "Accept": "application/vnd.github+json"})
    with urlopen(request, timeout=20) as response:
        body = json.load(response)
    require(body["total_count"] == len(body["jobs"]), "incomplete attempt job list")
    require(all(job["run_id"] == int(run) for job in body["jobs"]), "mismatched workflow run")
    return body["jobs"]


def load(path):
    def unique(pairs):
        obj = {}
        for key, value in pairs:
            require(key not in obj, f"duplicate JSON field in {path.name}: {key}")
            obj[key] = value
        return obj
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)


def verify_base_tip(expected, base_ref, tip):
    require(tip == [expected["base"], f"refs/heads/{base_ref}"], "stale or unavailable PR base")


def main():
    output = {"verdict": "FAIL"}
    try:
        source = identity()
        output["source"] = source
        expected = policy.from_env()
        attempt = source["attempt"]
        artifacts = Path("qualification")
        require(load(artifacts / f"ci-v2-plan-{attempt}" / "ci-v2-plan.json") == expected,
                "plan differs from independent recomputation")
        if expected["event"] == "pull_request":
            base_ref = os.environ["BASE_REF"]
            tip = git_text("ls-remote", "--exit-code", "origin", f"refs/heads/{base_ref}").split()
            verify_base_tip(expected, base_ref, tip)
        needs = json.loads(os.environ["NEEDS"])
        omitted = set(expected["required"]) - set(expected["selected"]) - {"baseline"}
        output["plan"] = expected
        output["shadow_risk"] = {
            "hypothetically_omitted_jobs": sorted(omitted),
            "omitted_jobs_without_success": sorted(name for name in omitted if
                                                   needs.get(name, {}).get("result") != "success"),
            "baseline_result": needs.get("baseline", {}).get("result"),
            "omitted_failed_jobs": sorted(name for name in omitted if
                                         needs.get(name, {}).get("result") == "failure"),
        }
        required = outcomes(expected, needs)
        receipts = {}
        prefix = "ci-v2-coverage-"
        for path in artifacts.glob(f"{prefix}*-{attempt}"):
            name = path.name[len(prefix):-(len(attempt) + 1)]
            receipts[name] = load(path / "coverage.json")
        pinned_build = {
            key: hashlib.sha256((policy.ROOT / filename).read_bytes()).hexdigest()
            for key, filename in (("lock", "Cargo.lock"), ("toolchain", "rust-toolchain.toml"))
        }
        output["coverage"] = coverage(expected, receipts, source, target_floor(policy.ROOT),
                                      target_floor(policy.ROOT / "studio") if "studio" in required else set(),
                                      pinned_build)
        run_head = bind_identity(expected, source, actions_run())
        output["metrics"] = job_timings(actions_jobs(), required, source, run_head)
        output["verdict"] = "PASS"
    except (KeyError, ValueError, OSError, TypeError, subprocess.SubprocessError, policy.impact.IdentityError) as error:
        output["problem"] = str(error)
    Path("ci-v2-summary.json").write_text(json.dumps(output, indent=2) + "\n", encoding="utf-8")
    print(f"CI V2 qualification {output['verdict']}", output.get("problem", ""))
    return output["verdict"] != "PASS"


if __name__ == "__main__":
    sys.exit(main())
