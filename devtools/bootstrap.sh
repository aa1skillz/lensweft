#!/usr/bin/env bash
# Idempotent developer-toolchain bootstrap. See devtools/README.md.
#   bootstrap.sh               install/repair everything to the pinned versions
#   bootstrap.sh --check       report drift only, change nothing (exit 1 on drift)
#   bootstrap.sh --sync-skills copy skills from the local cache into this checkout; offline, quiet
# Touches: $TOOLS_HOME (per-user), this checkout's gitignored .claude/skills and .agents/skills,
# and additive rustup components. Never edits global Cargo/Claude/Codex config; starts no service.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
. "$DEVTOOLS_DIR/toolchain.lock"

MODE=install
case "${1:-}" in
  "") ;;
  --check) MODE=check ;;
  --sync-skills) MODE=sync ;;
  *) echo "usage: $0 [--check|--sync-skills]" >&2; exit 2 ;;
esac

DRIFT=0
say() { [ "$MODE" = sync ] || printf '%s\n' "$*"; }
drift() { DRIFT=1; say "DRIFT  $*"; }
ok() { say "ok     $*"; }

host_triples() { # sets KACHE_T and CRATES_T ("" = no prebuilt, use cargo install)
  local os arch; os=$(uname -s); arch=$(uname -m)
  case "$os/$arch" in
    Linux/aarch64|Linux/arm64) KACHE_T=aarch64_unknown_linux_musl; CRATES_T=aarch64_unknown_linux_gnu ;;
    Linux/x86_64)              KACHE_T=x86_64_unknown_linux_musl;  CRATES_T=x86_64_unknown_linux_gnu ;;
    Darwin/arm64)              KACHE_T=aarch64_apple_darwin;       CRATES_T=aarch64_apple_darwin ;;
    Darwin/x86_64)             KACHE_T=x86_64_apple_darwin;        CRATES_T=x86_64_apple_darwin ;;
    *) KACHE_T=; CRATES_T= ;;
  esac
}

# Pin variable names use underscores; release triples retain x86_64 in the architecture.
release_triple() {
  local triple="${1//_/-}"
  printf '%s\n' "${triple/#x86-64-/x86_64-}"
}

installed_ver() { # installed_ver <binary> -> last word of first line of --version
  [ -x "$TOOLS_HOME/bin/$1" ] || return 1
  "$TOOLS_HOME/bin/$1" --version 2>/dev/null | head -1 | awk '{print $NF}'
}

verify_sha() { # verify_sha <file> <expected>
  local got; got=$( (sha256sum "$1" 2>/dev/null || shasum -a 256 "$1") | awk '{print $1}')
  [ "$got" = "$2" ] || { echo "sha256 mismatch for $1: got $got, want $2" >&2; return 1; }
}

cargo_install() { # cargo_install <crate> <version>
  say "build  $1 $2 via cargo install --locked (slow; niced)"
  local log; log=$(mktemp)
  ( cd "$TOOLS_HOME" && nice -n 19 cargo install --locked --version "$2" --root "$TOOLS_HOME" "$1" ) >"$log" 2>&1 \
    || { tail -20 "$log" >&2; rm -f "$log"; return 1; }
  rm -f "$log"
}

fetch_release() { # fetch_release <repo> <tag> <asset> <sha> <dest-dir>
  local tmp; tmp=$(mktemp -d)
  curl -fsSL --retry 3 -o "$tmp/$3" "https://github.com/$1/releases/download/$2/$3" \
    || { rm -rf "$tmp"; return 1; }
  verify_sha "$tmp/$3" "$4" || { rm -rf "$tmp"; return 1; }
  if ! mkdir -p "$5" || ! tar -xf "$tmp/$3" -C "$tmp"; then
    rm -rf "$tmp"; return 1
  fi
  rm "$tmp/$3"
  echo "$tmp"
}

install_kache() {
  [ "$(installed_ver kache || true)" = "$KACHE_VERSION" ] && [ -x "$TOOLS_HOME/bin/kache-engine" ] && { ok "kache $KACHE_VERSION"; return; }
  [ "$MODE" = check ] && { drift "kache $KACHE_VERSION not installed"; return; }
  if [ -n "$KACHE_T" ]; then
    local want="KACHE_SHA256_$KACHE_T" tmp
    tmp=$(fetch_release kunobi-ninja/kache "v$KACHE_VERSION" "kache-$(release_triple "$KACHE_T").tar.gz" "${!want}" "$TOOLS_HOME/bin")
    install -m 0755 "$tmp/kache" "$tmp/kache-engine" "$TOOLS_HOME/bin/"; rm -rf "$tmp"
  else cargo_install kache "$KACHE_VERSION"; fi
  ok "kache $(installed_ver kache)"
}

install_cratesio() {
  [ "$(installed_ver cratesio-mcp || true)" = "$CRATESIO_MCP_VERSION" ] && { ok "cratesio-mcp $CRATESIO_MCP_VERSION"; return; }
  [ "$MODE" = check ] && { drift "cratesio-mcp $CRATESIO_MCP_VERSION not installed"; return; }
  if [ -n "$CRATES_T" ]; then
    local want="CRATESIO_SHA256_$CRATES_T" tmp t
    t=$(release_triple "$CRATES_T")
    tmp=$(fetch_release joshrotenberg/cratesio-mcp "v$CRATESIO_MCP_VERSION" "cratesio-mcp-$t.tar.xz" "${!want}" "$TOOLS_HOME/bin")
    install -m 0755 "$tmp/cratesio-mcp-$t/cratesio-mcp" "$TOOLS_HOME/bin/"; rm -rf "$tmp"
  else cargo_install cratesio-mcp "$CRATESIO_MCP_VERSION"; fi
  ok "cratesio-mcp $(installed_ver cratesio-mcp)"
}

install_ra_mcp() {
  [ "$(installed_ver rust-analyzer-mcp || true)" = "$RA_MCP_VERSION" ] && { ok "rust-analyzer-mcp $RA_MCP_VERSION"; return; }
  [ "$MODE" = check ] && { drift "rust-analyzer-mcp $RA_MCP_VERSION not installed"; return; }
  cargo_install rust-analyzer-mcp "$RA_MCP_VERSION"
  ok "rust-analyzer-mcp $(installed_ver rust-analyzer-mcp)"
}

# rust-analyzer component for every channel the two workspaces pin (additive, per toolchain).
ensure_rust_analyzer() {
  local f ch
  for f in "$REPO_ROOT/rust-toolchain.toml" "$REPO_ROOT/studio/rust-toolchain.toml"; do
    [ -f "$f" ] || continue
    ch=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$f" | head -1)
    if ! rustup toolchain list | grep -q "^$ch-"; then drift "toolchain $ch not installed (rustup toolchain install $ch --profile minimal)"; continue; fi
    if rustup component list --installed --toolchain "$ch" | grep -q '^rust-analyzer'; then ok "rust-analyzer component on $ch"
    elif [ "$MODE" = check ]; then drift "rust-analyzer component missing on $ch"
    else rustup component add rust-analyzer --toolchain "$ch" >/dev/null 2>&1; ok "rust-analyzer component added on $ch"; fi
  done
}

# Skills: pinned commit cached once per user, then copied (no symlinks: Windows checkouts) into both agent dirs.
sync_skills() { # sync_skills <name> <url> <ref> <skills...>
  local name=$1 url=$2 ref=$3; shift 3
  local cache="$TOOLS_HOME/src/$name" s d marker
  if [ "$(git -C "$cache" rev-parse HEAD 2>/dev/null || true)" != "$ref" ]; then
    if [ "$MODE" = sync ]; then return 0; fi                    # offline path never downloads
    if [ "$MODE" = check ]; then drift "$name source cache not at $ref"; return; fi
    rm -rf "$cache"; mkdir -p "$cache"
    git -C "$cache" init -q && git -C "$cache" remote add origin "$url"
    git -C "$cache" fetch -q --depth 1 origin "$ref" && git -C "$cache" checkout -q FETCH_HEAD
    [ "$(git -C "$cache" rev-parse HEAD)" = "$ref" ] || { echo "$name: fetched commit != pin" >&2; exit 1; }
  fi
  for s in "$@"; do
    for d in .claude/skills .agents/skills; do
      marker="$REPO_ROOT/$d/$s/.lensweft-pin"
      if [ "$(cat "$marker" 2>/dev/null || true)" = "$name@$ref#2" ]; then ok "$d/$s"; continue; fi
      if [ "$MODE" = check ]; then drift "$d/$s not at $name@${ref:0:7}"; continue; fi
      rm -rf "${REPO_ROOT:?}/$d/${s:?}"; mkdir -p "$REPO_ROOT/$d"
      cp -R "$cache/skills/$s" "$REPO_ROOT/$d/$s"
      rm -rf "$REPO_ROOT/$d/$s/evals"                         # test fixtures, never read at runtime
      if [ -f "$cache/LICENSE" ]; then cp "$cache/LICENSE" "$REPO_ROOT/$d/$s/UPSTREAM-LICENSE"
      else printf 'Source: %s @ %s\nUpstream ships no LICENSE file; MIT is declared in its README and manifests. Do not redistribute until upstream clarifies. See devtools/THIRD_PARTY.md.\n' "$url" "$ref" > "$REPO_ROOT/$d/$s/UPSTREAM-NOTICE"; fi
      printf '%s@%s#2' "$name" "$ref" > "$marker"
      ok "$d/$s <- $name@${ref:0:7}"
    done
  done
}

if [ "$MODE" != sync ]; then
  [ "$MODE" = check ] || mkdir -p "$TOOLS_HOME/bin"
  host_triples
  install_kache; install_cratesio; install_ra_mcp; ensure_rust_analyzer
fi
# shellcheck disable=SC2086
sync_skills beautiful-rust "$BEAUTIFUL_RUST_URL" "$BEAUTIFUL_RUST_REF" $BEAUTIFUL_RUST_SKILLS
# shellcheck disable=SC2086
sync_skills rust-skills "$RUST_SKILLS_URL" "$RUST_SKILLS_REF" $RUST_SKILLS_SKILLS

prune_skills() { # remove skills this script installed earlier that the lock no longer lists
  local d s want=" $BEAUTIFUL_RUST_SKILLS $RUST_SKILLS_SKILLS "
  for d in .claude/skills .agents/skills; do
    for s in "$REPO_ROOT/$d"/*/; do
      [ -f "${s}.lensweft-pin" ] || continue
      case "$want" in *" $(basename "$s") "*) continue ;; esac
      if [ "$MODE" = check ]; then drift "$d/$(basename "$s") is no longer pinned"
      elif [ "$MODE" = install ]; then rm -rf "${s:?}"; ok "pruned $d/$(basename "$s")"; fi
    done
  done
}
prune_skills

[ "$DRIFT" = 0 ] || exit 1
[ "$MODE" != check ] || say "all pins satisfied"
exit 0
