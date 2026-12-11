#!/usr/bin/env bash
# MCP launcher used by .mcp.json and .codex/config.toml. Resolves binaries without absolute paths.
#   mcp.sh ra-core    rust-analyzer-mcp on the core workspace (repo root)
#   mcp.sh ra-studio  rust-analyzer-mcp on the separate GPUI Studio workspace (studio/)
#   mcp.sh cratesio   cratesio-mcp over stdio (queries crates.io, docs.rs, OSV.dev; sends crate names only)
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need() { lw_bin "$1" "$2" || { echo "lensweft: $1 not installed; run devtools/bootstrap.sh" >&2; exit 1; }; }
case "${1:-}" in
  ra-core|ra-studio)
    bin=$(need rust-analyzer-mcp RA_MCP)
    ws="$REPO_ROOT"; [ "$1" = ra-studio ] && ws="$REPO_ROOT/studio"
    cd "$ws"   # rustup resolves the workspace's pinned toolchain (core 1.99.1, studio 1.100.0) from here
    # rust-analyzer is started lazily on the first tool call. Its own target dir avoids Cargo lock contention with builds.
    exec nice -n 10 "$bin" --config cargo.targetDir=true "$ws" ;;
  cratesio)
    bin=$(need cratesio-mcp CRATESIO_MCP)
    exec "$bin" --transport stdio --minimal ;;
  *) echo "usage: $0 ra-core|ra-studio|cratesio" >&2; exit 2 ;;
esac
