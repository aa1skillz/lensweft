# Developer toolchain

Optional agent and build tooling for Lensweft contributors. It adds no product dependency, changes no source file and is not part of any CI gate. Everything installs to a per-user tools root or to gitignored directories.

```sh
devtools/bootstrap.sh            # install or repair to the pinned versions (idempotent)
devtools/bootstrap.sh --check    # report drift only; exit 1 if anything differs
```

Run it once per machine, and once per new checkout or worktree for the skills (a Claude `SessionStart` hook also re-copies skills offline, best effort). Pins live in `toolchain.lock`. Tools root: `$LENSWEFT_TOOLS_HOME`, else `$XDG_DATA_HOME/lensweft-devtools`, else `~/.local/share/lensweft-devtools`.

## Tools

| Tool | Pin | Upstream, license | Installed as |
| --- | --- | --- | --- |
| BeautifulRust | v1.5.0 `40db61c` | morganlinton/BeautifulRust, MIT | skills `rust-best-practices`, `rust-review`, `rust-port` |
| Rust Skills | `5c40d3a` (2.0.9) | actionbook/rust-skills, MIT declared in manifests, no LICENSE file (see [THIRD_PARTY.md](THIRD_PARTY.md)) | 5 skills: `m01-ownership`, `m07-concurrency`, `m12-lifecycle`, `m13-domain-error`, `unsafe-checker` |
| rust-analyzer-mcp | 0.4.0 | zeenix/rust-analyzer-mcp, MIT | MCP server `ra-core` on by default; `ra-studio` opt-in |
| cratesio-mcp | 0.7.0 | joshrotenberg/cratesio-mcp, MIT OR Apache-2.0 | MCP server `cratesio` |
| Kache | 2.5.1 | kunobi-ninja/kache, Apache-2.0 | `devtools/kcargo` |

Skills are fetched by commit SHA into `.claude/skills/` and `.agents/skills/` (both gitignored, copied rather than symlinked). Downloaded binary archives are verified against pinned sha256 values; existing binaries are checked by their reported version. Skill copies are checked by pin markers, not by content hashes. rust-analyzer-mcp has no release archive and is built with `cargo install --locked`. `bootstrap.sh` also adds the `rust-analyzer` rustup component for each channel pinned by `rust-toolchain.toml` and `studio/rust-toolchain.toml`.

Not adopted, deliberately: Rust Skills hooks (they inject text into every prompt), its actionbook MCP (`npx @latest` to an external service), its router, core, domain and navigation skills (overlap or depend on an LSP tool), BeautifulRust's hosted MCP and its `lints/` clippy config (it would change the `-D warnings` gate), `kache init`, Kache login or remote, and the cratesio-mcp hosted mode.

## Using each tool

- **Skills.** Loaded on demand: only each skill's short description is always in context (about 4 KB for all eight); the body loads when its trigger matches. BeautifulRust covers style, review and porting; `rust-best-practices` has a large body (about 30 KB) and triggers on any Rust mention. Rust Skills is trimmed to the five that fit the recovery-journal work: ownership, concurrency, lifecycle, error domain and unsafe. Upstream text is never edited, to preserve provenance; to cut context further, drop a name from `toolchain.lock` and rerun `bootstrap.sh`, which prunes it. Claude Code reads `.claude/skills`; Codex reads `.agents/skills`.
- **rust-analyzer-mcp.** `.mcp.json` (Claude Code) and `.codex/config.toml` (Codex, trusted projects only) register `ra-core` (repo root, toolchain 1.99.1) and `cratesio`. `ra-studio` (`studio/`, a separate workspace, toolchain 1.100.0, about 3.4 GB RSS) is **not** enabled by default. Opt in for one Claude session with `claude --mcp-config devtools/mcp-studio.json`; for Codex, add the same command with `codex mcp add ra-studio -- bash -c 'exec bash "$(git rev-parse --show-toplevel)/devtools/mcp.sh" ra-studio'` (this writes the user's Codex config, so it is the user's choice). Servers start lazily: rust-analyzer launches on the first tool call and uses its own `target/rust-analyzer`, so it does not contend with Cargo's lock. `.claude/settings.json` pre-enables `ra-core` and `cratesio`, but Claude Code may still ask once to trust a new project path.
- **cratesio-mcp.** Search, docs, versions, features, dependency trees and advisories for crates. It sends crate names and queries to crates.io, docs.rs, OSV.dev and GitHub; it sends no source code. Use it before adding or upgrading a dependency.
- **Kache.** Opt in per command: `devtools/kcargo test --workspace --locked`. It sets `RUSTC_WRAPPER`, a local-only config (`kache.toml`, 20 GiB budget) and a store at `<tools root>/kache-store`, shared by every checkout. Plain `cargo` is unchanged. `KACHE_DISABLED=1` bypasses it, and an existing `RUSTC_WRAPPER` wins. `kache` and `kache-engine` are in `<tools root>/bin`; use `kache stats --last-build` and `kache explain`. The on-demand daemon exits after 120 s idle and no service is installed.

## Verification

### Verify a local Git handoff before import

Use a trusted copy of `verify-handoff.py` and independently supplied pins.
From a trusted local Lensweft clone with the complete base history, run on
Linux with Python 3.11+ and Git. Use a short branch name, not a ref.

```sh
python3 -IB devtools/verify-handoff.py "$BUNDLE" --branch "$BRANCH" \
  --base "$BASE" --head "$HEAD_COMMIT" --tree "$HEAD_TREE" --sha256 "$BUNDLE_SHA256"
python3 -IB -W error::ResourceWarning devtools/test-verify-handoff.py -v
```

The verifier accepts ordinary unfiltered Git v2/v3 SHA-1 delta bundles with
one prerequisite and one named branch, e.g. a bundle produced with
`git bundle create "$BUNDLE" "$BRANCH" "^$BASE"`. Use full lowercase object
IDs and a regular local file. It checks a private copy against the digest,
seeds a disposable bare repository with **only** the base history and checks
the transfer, ancestry, exact commit/tree and Git object integrity there.
The verifier refuses shallow or alternate-backed object stores and non-regular
or symlink inputs. It caps the snapshot at 32 MiB, the base at 100,000 objects
and 64 MiB of expanded Git data, and applies one 30-second cooperative wall
budget. It bounds Git's subprocess memory, individual output-file sizes and
diagnostic capture, and stops the Git process group on timeout. Oversized
inputs are refused, not partially verified. Use a local filesystem with
adequate temporary space. This does not preempt a stalled OS filesystem call
or make Git an arbitrary-code sandbox. Existing local
copies of newer commits cannot mask an incomplete transfer. No fetch, checkout
or ref change in the receiving clone. Exit 0 means the pinned transfer passed,
not that its author was authenticated or its code is approved. Recheck the
digest if the file might have changed before a separate authorized import.

### Toolchain verification

See [integration evidence](VERIFICATION.md) for checks on the integrated revision.
Earlier single-run measurements on base `854bed0` reported 24.0 s plain cold,
21.7 s Kache cold, and 6.7/6.6 s in new trees with a warm store (46 tests).
These historical observations are not a benchmark or a guaranteed speedup.

## Limits

- On this ext4 host Kache restored outputs by copying (122 MiB in the second tree), so each worktree still pays disk for restored files. Reflinks need a copy-on-write filesystem.
- C/C++ build scripts are not cached without Kache's compiler shims, which this setup does not install.
- Existing worktrees receive `.mcp.json`, `.claude/`, `.codex/` and `devtools/` only after they merge or rebase onto this change. Run `devtools/bootstrap.sh` from any checkout that has it.
- Interactive Claude Code may ask once to trust a new project path. Codex loads `.codex/config.toml` only for trusted paths; each worktree may require trust. Neither approval is scripted.
- `ra-core` reached about 1.4 GB RSS once started. Each agent session runs its own rust-analyzer; sessions do not share one, so parallel sessions that call it multiply the cost. Within one session each server starts at most one analyzer, and only on first use. After SIGTERM of the MCP server no rust-analyzer process remained in our test.
- Default MCP servers expose 40 tools (`ra-core` 11, `cratesio` 29); Claude Code defers their schemas, while Codex behaviour and any per-server tool allowlist were not verified.
- Windows support for `bootstrap.sh` is deferred. Meanwhile use `cargo install --locked --version <pin>` for the three Rust tools.
- Rust Skills ships no LICENSE file, so its files are fetched, never committed or redistributed. Each installed copy carries an `UPSTREAM-NOTICE`; BeautifulRust copies carry `UPSTREAM-LICENSE`.
- Each MCP server adds tool definitions to the agent's context. Disable a server in the client if unused.

## Rollback

1. Delete the tools root: `${LENSWEFT_TOOLS_HOME:-${XDG_DATA_HOME:-$HOME/.local/share}/lensweft-devtools}`. This removes binaries, the Kache store and the skill cache.
2. In each checkout, delete `.claude/skills` and `.agents/skills`. If `ra-studio` was added to Codex, run `codex mcp remove ra-studio`.
3. Optional: `rustup component remove rust-analyzer --toolchain <channel>`, and delete `~/.cache/kache/kache.log` (Kache writes its diagnostic log there even though the store moved).
4. `git revert` the toolchain commits (listed in the handoff) that added `devtools/`, `.mcp.json`, `.claude/settings.json`, `.codex/config.toml` and the `.gitignore` lines.

No global Cargo, shell, Claude or Codex configuration and no service was changed. The only machine-level additions are the rustup component and that log file.

- **Artifact lifecycle.** `devtools/lw-artifacts` manages opt-in, per-run build artifacts and evidence with leases and verified cleanup; see `devtools/ARTIFACT_LIFECYCLE.md`. It is not wired into CI and runs nothing unattended.
