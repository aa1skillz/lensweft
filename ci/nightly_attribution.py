"""Name the failing job, step and test of a workflow run, with a stable fingerprint.

The Nightly summary only saw caller-level results ("windows: failure"), so every red
Nightly needed a manual log read, and one failure seen by Nightly, Production and CI V2
became three investigations. This reads the current run's jobs through the Actions API
(the job needs `actions: read`), extracts the first concrete failure from each failed
job's log and prints a fingerprint that is the same wherever the failure appears:

  test:<harness>::<test>@<file:line>   a Rust test panic (path separators normalised)
  advisory:<RUSTSEC id>                 a RustSec advisory reported by cargo-deny/audit
  step:<job>/<step>                     anything else (the failed step of the job)

Attribution is evidence for people; it never changes a verdict. Any API or parsing
problem is reported as "unavailable" and the script still exits 0.
"""
import json
import os
import re
import sys
import urllib.request

API = "https://api.github.com"
STAMP = re.compile(r"^\ufeff?\d{4}-\d\d-\d\dT[\d:.]+Z ?")
ANSI = re.compile(r"\x1b\[[0-9;]*m")
RUNNING = re.compile(r"Running (?:unittests )?(\S+?\.rs)\b")
PANIC = re.compile(r"thread '([^']+)'(?: \(\d+\))? panicked at ([^:]+:\d+)(?::\d+)?:")
ADVISORY = re.compile(r"\b(RUSTSEC-\d{4}-\d{4})\b")
ERROR = re.compile(r"(?:^##\[error\]|^error(?:\[[\w-]+\])?:|\[ERROR\])\s*(.*)")


def clean(log):
    return [ANSI.sub("", STAMP.sub("", line)) for line in log.splitlines()]


def harness_name(path):
    return os.path.splitext(os.path.basename(path.replace("\\", "/")))[0]


def extract(log):
    """Concrete failures in one job log, in order: test panics, advisories, errors."""
    lines = clean(log)
    found, harness, seen = [], None, set()
    for i, line in enumerate(lines):
        m = RUNNING.search(line)
        if m:
            harness = harness_name(m.group(1))
            continue
        m = PANIC.search(line)
        if m:
            message = lines[i + 1].strip() if i + 1 < len(lines) else ""
            where = m.group(2).replace("\\", "/")
            key = ("test", harness, m.group(1), where)
            if key not in seen:
                seen.add(key)
                found.append({"kind": "test", "harness": harness, "test": m.group(1),
                              "at": where, "message": message[:200]})
            continue
        for advisory in ADVISORY.findall(line):
            key = ("advisory", advisory)
            if key not in seen:
                seen.add(key)
                found.append({"kind": "advisory", "id": advisory})
    if not found:
        for line in lines:
            m = ERROR.search(line.strip())
            if m and m.group(1) and not m.group(1).startswith("Process completed"):
                found.append({"kind": "error", "message": m.group(1)[:200]})
                break
    return found


def fingerprint(job, step, finding):
    if finding["kind"] == "test":
        return f"test:{finding['harness'] or '?'}::{finding['test']}@{finding['at']}"
    if finding["kind"] == "advisory":
        return f"advisory:{finding['id']}"
    return f"step:{job}/{step}"


def attribute(jobs, read_log):
    """jobs: Actions API job objects. read_log(job_id) -> str (may raise)."""
    rows = []
    for job in jobs:
        if job.get("conclusion") not in ("failure", "timed_out", "cancelled"):
            continue
        steps = [s["name"] for s in job.get("steps") or []
                 if s.get("conclusion") in ("failure", "timed_out", "cancelled")]
        step = steps[0] if steps else "?"
        try:
            findings = extract(read_log(job["id"]))
        except Exception as error:  # attribution never fails the run
            findings = [{"kind": "unavailable", "message": type(error).__name__}]
        if not findings:
            findings = [{"kind": "step"}]
        for finding in findings:
            rows.append({"job": job["name"], "job_id": job["id"], "step": step,
                         "conclusion": job["conclusion"], **finding,
                         "fingerprint": fingerprint(job["name"], step, finding)})
    return rows


def markdown(rows):
    if not rows:
        return "### Failure attribution\nNo failed job in this run.\n"
    out = ["### Failure attribution", "| Job | Step | Fingerprint | Detail |", "|---|---|---|---|"]
    for r in rows:
        detail = r.get("message", "").replace("|", "\\|")
        out.append(f"| {r['job']} | {r['step']} | `{r['fingerprint']}` | {detail} |")
    return "\n".join(out) + "\n"


def _get(path, token, raw=False):
    req = urllib.request.Request(API + path, headers={"Accept": "application/vnd.github+json"})
    # Not forwarded on the redirect to log storage.
    req.add_unredirected_header("Authorization", f"Bearer {token}")
    with urllib.request.urlopen(req, timeout=60) as resp:
        body = resp.read()
    return body.decode("utf-8", "replace") if raw else json.loads(body)


def main():
    repo, run = os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_RUN_ID"]
    attempt, token = os.environ.get("GITHUB_RUN_ATTEMPT", "1"), os.environ["GITHUB_TOKEN"]
    try:
        jobs = _get(f"/repos/{repo}/actions/runs/{run}/attempts/{attempt}/jobs?per_page=100",
                    token)["jobs"]
        rows = attribute(jobs, lambda job_id: _get(f"/repos/{repo}/actions/jobs/{job_id}/logs",
                                                    token, raw=True))
        status = "ok"
    except Exception as error:
        rows, status = [], f"unavailable: {type(error).__name__}"
    report = {"schema_version": 1, "run_id": run, "attempt": attempt, "status": status,
              "failures": rows}
    with open("nightly-attribution.json", "w", encoding="utf-8") as f:
        f.write(json.dumps(report, sort_keys=True, indent=1) + "\n")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(markdown(rows) if status == "ok" else f"### Failure attribution\n{status}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
