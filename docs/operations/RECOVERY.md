# Disaster recovery and cold start

How a fresh participant, with no memory of earlier sessions and only the public repository, recovers working state, and how the project recovers from loss of a worktree, an agent session or a machine. The repository and approved contracts are the durable source of truth; chats, provider sessions and orchestration tools are conveniences.

## What is durable and where

| Asset | Durability | Notes |
|---|---|---|
| Git history on GitHub (`main`, PR branches, tags) | Durable. History is never rewritten: no force-push, no squash that changes a tested tree. | The recovery source for everything public. |
| PRs, issues and review comments | Durable on GitHub. | Open PRs on the same paths are part of "live state". |
| Actions results and artifacts | Time-limited: 7 days for diagnostic and PR artifacts, 14 days Studio builds, 30 days nightly evidence ([CI/CD runbook](../governance/CI_CD.md)). | Preserve anything needed longer before it expires. |
| Hash-pinned evidence in `docs/audits/evidence/` | Durable, immutable. | Never edit; CI and contributors rely on the pins. |
| Owner-private custody (design references, candidate source, receipts, recovery bundles) | Outside this repository, by design. | Held by the Owner. A fresh agent cannot recover it from the public repo; the Owner provides it when a task needs it. |

## Cold-start checklist for a fresh agent

Time-box: the first eight steps should take minutes. Do not start editing before step 9.

1. Fetch and record the live `origin/main` SHA. Work in a new clean clone or worktree; never touch someone else's uncommitted work.
2. Read [AGENTS.md](../../AGENTS.md), then the [documentation map](../governance/README.md).
3. Read the [checkpoint](../checkpoint.md). Compare its SHA with live `main`: note every merge since, and the latest Actions result for `main` (success, failure, in progress).
4. List open PRs and issues; note those touching paths you might change and any item the checkpoint marks as a hold.
5. Read the contract your task needs, no more: [architecture](../architecture/ARCHITECTURE.md), [Action Factory](../architecture/ACTION_FACTORY.md), [Studio UI](../architecture/STUDIO_UI.md), [ADR index](../decisions/README.md), [R3.1 reference](../governance/R31_REFERENCE.md).
6. Learn your hat and the playbook size you are in ([agent protocol](../governance/AGENT_PROTOCOL.md#playbook-for-n-participants)). If you produced a change, plan for someone else to certify it.
7. Check predecessor stop and pending resumptions. Claim one task with owner, exact paths, base SHA, acceptance proof and applicable [Definition of Done](../governance/QUALITY_GATES.md#definition-of-done) checks.
8. Verify toolchains in both workspaces and run the baseline for your area ([build and test](../guides/BUILD_TEST.md)).
9. Implement, test, hand off with evidence; update the checkpoint and [inventory](../governance/DOC_INVENTORY.md) at the integration boundary.

## Public-source-only read-only drill

Use a disposable directory with public Git, Python 3.12+ and the two installed toolchains. Only the scratch area and temporary test fixtures receive writes. The drill needs no private material, UI preparation, hosted dispatch or Studio build.

```sh
set -eu
scratch=$(mktemp -d)
git clone --single-branch --branch main --no-tags https://github.com/aa1skillz/lensweft.git "$scratch/lensweft"
cd "$scratch/lensweft"
git rev-parse HEAD 'HEAD^{tree}'
git ls-remote origin refs/heads/main
cat AGENTS.md docs/governance/README.md docs/checkpoint.md
```

Compare the two live SHAs. If the checkpoint lags, run `git log --first-parent <checkpoint-sha>..HEAD` and identify the changes. For an unpublished documentation review, keep that public clone as the baseline. Run the following checks in a separate checkout of the exact candidate after confirming the diff contains only the intended documentation. Record both identities.

Check [PRs](https://github.com/aa1skillz/lensweft/pulls), [issues](https://github.com/aa1skillz/lensweft/issues) and [Actions](https://github.com/aa1skillz/lensweft/actions) for the public SHA. Identify open holds, overlapping paths, required checks and skips. A missing result stays NOT TESTED.

```sh
export PYTHONDONTWRITEBYTECODE=1
git rev-parse HEAD 'HEAD^{tree}'
test -z "$(git status --porcelain --ignored)"
rustup show active-toolchain
(cd studio && rustup show active-toolchain)
cargo metadata --locked --offline --no-deps --format-version 1 > "$scratch/core.json"
python3 -IB -c 'import json,sys; print(len(json.load(open(sys.argv[1]))["workspace_members"]))' "$scratch/core.json"
python3 -B reliability/reference/test_reliability.py
python3 -B reliability/reference/test_safety_model.py
python3 -IB -W error::ResourceWarning -m unittest discover -s ci -p 'test_*.py'
python3 -IB ci/impact.py --event push --expected-sha "$(git rev-parse HEAD)" --base "$(git rev-parse HEAD^1)" --out "$scratch/plan.json"
cat "$scratch/plan.json"
test -z "$(git status --porcelain --ignored)"
```

Expect root Rust 1.99.1, Studio 1.100.0, nine core workspace members, three successful suites and a clean checkout. Negative CI tests intentionally print failure diagnostics. Check the suite exit status and summary. The plan above compares the last commit with its first parent. For a whole branch, use the [integration guide](../guides/BUILD_TEST.md#documentation-only-changes).

Record date, environment, commands, SHA and tree, observed results, holds and missing evidence. Trace the [status labels](../architecture/ARCHITECTURE.md#status-vocabulary) and [Definition of Done](../governance/QUALITY_GATES.md#definition-of-done) using only public records. Private custody requires the Owner. A missing prerequisite is BLOCKED. Preserve failures and report any inaccurate guidance.

## Recovery by scenario

| Scenario | Recover with |
|---|---|
| Lost worktree or machine, work was committed and pushed | Fresh clone; `git fetch`; check out the branch; run the baseline. |
| Lost worktree, work was local only | Preserve the original clone. Check private recovery bundles, reflog and stashes before reconstructing work. If bytes are lost, record the gap. Never claim an exact restore from a summary. |
| Agent session ended or quota exhausted mid-task | Successor reads checkpoint and the handoff record (branch, base, head, PR, checks, blockers, next proof), verifies live state, then claims the task. Stop obsolete sessions so two writers never share a path. |
| Two writers on one path | Stop both writes; the Integrator names one owner; the other rebases onto the result by a normal PR. Never force-push to resolve it. |
| `main` red or a merge looks wrong | Open an issue with exact SHA and run; revert by a normal PR if needed; keep the failing evidence. Do not rewrite history. |
| CI artifact expired | Rebuild from the exact commit; compare against the recorded hashes. Never relabel a rebuild as the original. |
| Checkpoint stale | Treat live Git and Actions as truth; update the checkpoint. |
| Private custody pointer lost | Ask the Owner. Private material is not reconstructed from chat or from public documents. |

## Keeping a verifiable backup

For an unpublished branch, seal only the intended ref in a private directory outside the checkout. Verify the full history, digest and fresh readback. Run from the intended branch and use a trusted scratch directory outside the repository.

```sh
set -eu
umask 077
branch=$(git symbolic-ref --short HEAD)
store=$(mktemp -d)
git rev-parse HEAD 'HEAD^{tree}' > "$store/identity"
git bundle create "$store/source.bundle" "refs/heads/$branch"
git bundle verify "$store/source.bundle"
(cd "$store" && sha256sum source.bundle > SHA256SUMS && sha256sum -c SHA256SUMS)
git clone --bare -b "$branch" "$store/source.bundle" "$store/check.git"
git --git-dir="$store/check.git" fsck --full --strict
git --git-dir="$store/check.git" rev-parse HEAD 'HEAD^{tree}' > "$store/readback"
cmp "$store/identity" "$store/readback"
```

Move the verified set to approved durable private storage and record its digest separately. Recheck the digest against that trusted record before restoring in a fresh clone. Dirty and untracked files need a separate private handoff. Never bundle every local ref by default.

## Rollback of the documentation consolidation

The consolidation is documentation only. `docs/checkpoint.md` history is preserved byte for byte at [checkpoint-history-2026-12-14.md](../checkpoint-history-2026-12-14.md) in the same directory. Use `git log -- docs/checkpoint.md` for its earlier revisions. Revert the integration commit to restore the previous layout; see the [inventory](../governance/DOC_INVENTORY.md) for the replacement mapping.
