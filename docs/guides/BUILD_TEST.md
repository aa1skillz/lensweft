# Build, test and integration guide

Local equivalents of what CI runs, derived from `.github/workflows/*.yml`, `ci/`, `studio/README.md` and the two `rust-toolchain.toml` files at `main` `9236017ab5a10a07ceeb9694996f8f8d47a33593`. CI itself is described in the [CI/CD runbook](../governance/CI_CD.md); this guide is the contributor's view. When a workflow and this page disagree, the workflow wins; fix the page.

## Prerequisites

- Git, Python 3.12+, `rustup`. Rust is pinned per workspace and selected automatically by the nearest `rust-toolchain.toml`.
- Linux x86-64 or aarch64 is enough for the portable, reference and headless GPUI checks. Windows 11 x64 with MSVC and the Windows SDK (`fxc.exe`) is needed only to build the Windows Studio executable.
- Public repository only: no secret or private download is needed for anything below.

| Workspace | Directory | Toolchain |
|---|---|---|
| Core crates | repository root | Rust 1.99.1 |
| Studio | `studio/` | Rust 1.100.0 |

Check `rustup show active-toolchain` in each directory. Invoking Cargo from the root with only `--manifest-path studio/Cargo.toml` can select the wrong toolchain; always `cd studio`.

## Core workspace (root)

On Windows, set `LENSWEFT_TEST_PYTHON` to the absolute path of `python.exe` from a trusted local x64 CPython 3.12+ base installation. If you use a virtual environment, choose the original interpreter used to create it. The executable must be at most 4 MiB and import `Py_Main` from an adjacent Python DLL.

Selection and launch refuse `pyvenv.cfg` beside the executable or one directory above, Store aliases, redirecting launchers and `._pth` files that enable site startup. The synthetic process tests start the interpreter and its children under a Windows Job Object. They require no interactive desktop or Office.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
python3 reliability/reference/test_reliability.py
python3 reliability/reference/test_safety_model.py
bash ci/queue-rollback/run.sh
python3 -I -W error::ResourceWarning -m unittest discover -s ci -p 'test_*.py' -v   # CI policy tests; needs cargo
```

Targeted first: `cargo test --locked -p <crate>` (for example `lensweft-catalog`, `lensweft-editor`, `lensweft-runtime`). Add `--offline` once the registry is populated. Crate-specific procedures live in each crate README: [journal](../../crates/lensweft-journal/README.md), [queue](../../crates/lensweft-queue/README.md), [runtime](../../crates/lensweft-runtime/README.md) and its [action evidence matrix](../../crates/lensweft-runtime/ACTION_MATRIX.md), [reconciliation](../../crates/lensweft-reconciliation/README.md).

## Studio workspace

Prepare the pinned UI sources **before** Cargo reads the workspace, then build and test from `studio/`. The pins and rationale are in the [UI reference](../architecture/STUDIO_UI.md#native-stack-main); the procedures are in [hero/README.md](../../studio/hero/README.md) and [kit/README.md](../../studio/kit/README.md).

```sh
cd studio
python3 -I hero/prepare.py "${CARGO_ARCHIVE:?Set CARGO_ARCHIVE to the official herogpui-components-0.16.0.crate}"
python3 -I kit/prepare.py --fetch                                       # GPUI Kit v1.2.0, or pass a mirror holding the pinned commit
cargo fetch --locked
cargo fmt --all -- --check
cargo test --locked --offline
cargo build --locked --offline
```

Use the debug profile above for local testing. For release-profile GPUI tests, selector bounds require the two package overrides in [the hosted Windows job](../../.github/workflows/windows-studio.yml). The job uses a separate test target directory. Keep the shipping build separate. Run Studio Clippy with `cargo clippy --locked --all-targets -- -D warnings`.

Useful targeted filters: `action_factory` (Factory unit and wiring tests), `file_form::` (binding forms), `inspection::` and `code_editor::` for the fixture binaries (see [kit/README.md](../../studio/kit/README.md)).

For local UI debugging, run `cargo run --locked --features devtools` from `studio/` and press Ctrl+Alt+I to open the element inspector. Pick an element to switch to the Performance tab for view and frame timings. The `devtools` feature is off by default. Keep it off for all distributed builds.

## Integration and the CI gate

`ci-v2.yml` is the PR and push entry; its `CI V2 Qualification Evidence` gate is the only required check on `main`. Profiles, shards and receipts are described in [ci/v2/README.md](../../ci/v2/README.md).

| Job | Workflow | Proves |
|---|---|---|
| `plan` | `ci-v2.yml` | Which jobs the changed paths require (`ci/v2/policy.py`); selection can widen, never silently narrow. |
| `selftest` | `ci-v2.yml` | `actionlint` over workflows and the CI policy unit and negative tests. |
| `reference` | `reference.yml` | Portable reliability specification and queue rollback checks (Linux). |
| `windows`, `fixture` | `windows.yml` | Windows format, Clippy and the Windows x64 journal build; synthetic WinForms fixture. |
| `studio` | `windows-studio.yml` | Studio format, GPUI tests, release build, PE inspection and package assembly (hosted Windows Server). |
| `native_uia` | `native-uia.yml` | Hosted native UIA emergency-stop and recovery bundles; runs only when the plan selects it. |
| `foundation`, `journal`, `runtime`, `queue_1`-`queue_3`, `oracle`, `baseline` | `ci-v2-rust.yml` | Root workspace tests in parallel groups, with case inventories and executable receipts; `baseline` runs the unsplit suite where the profile includes it. |
| `CI V2 Qualification Evidence` | `ci-v2.yml` | Rechecks the plan, rejects a stale base, and requires every selected job and receipt for the tested merge commit. |

`ci.yml` (Legacy CI with `Required CI Gate`) now runs only on manual dispatch and is the fallback if CI V2 has to be rolled back.

A green gate is an engineering signal, never a gate verdict, and never interactive Windows 11 or Office evidence. A PR head result does not by itself prove integration with the latest `main`; acceptance binds to the tested merge commit and tree. See the [Definition of Done](../governance/QUALITY_GATES.md#definition-of-done) for how to report each level.

## Documentation-only changes

Docs-only PRs still run the impact plan. `AGENTS.md`, `docs/governance/**`, `docs/decisions/**` and `qa/**` select the full set; `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `docs/checkpoint.md` and `docs/audits/*.md` are prose-allowlisted; other new paths are unknown and also select the full set. Before opening one:

```sh
git diff --check origin/main...HEAD
git diff --name-only origin/main...HEAD          # only the paths you intend
scratch=$(mktemp -d) || exit 1
python3 -IB ci/impact.py --event push --expected-sha "$(git rev-parse HEAD)" --base "$(git merge-base HEAD origin/main)" --out "$scratch/plan.json"
cat "$scratch/plan.json"
```

Also check every relative link and heading anchor you added or moved, and scan for private identifiers (see the [recovery guide](../operations/RECOVERY.md#public-source-only-read-only-drill)).

## Evidence you may and may not claim

Report exact revision, environment, command and observed result. Source review, producer test, independent QA, mounted GPUI test, hosted CI, interactive Windows 11 and Office are separate levels; PASS at one never implies another. Linux, aarch64 or Windows Server results do not certify interactive Windows 11. Never change scenarios, repetitions, deadlines, retries or expected outcomes to make CI faster or greener.
