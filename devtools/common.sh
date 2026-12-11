# shellcheck shell=bash
# shellcheck disable=SC2034 # Variables are consumed by sourcing scripts.
# Sourced helper: resolves the tools root and binaries. No absolute paths are stored in the repo.
# Override with LENSWEFT_TOOLS_HOME. Resolution order for a binary: $LENSWEFT_<NAME> env, tools root, PATH.
DEVTOOLS_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$DEVTOOLS_DIR/.." && pwd)"
TOOLS_HOME="${LENSWEFT_TOOLS_HOME:-${XDG_DATA_HOME:-$HOME/.local/share}/lensweft-devtools}"

lw_bin() { # lw_bin <name> <ENVNAME>
  local v="LENSWEFT_$2"
  if [ -n "${!v:-}" ]; then printf '%s\n' "${!v}"; return; fi
  if [ -x "$TOOLS_HOME/bin/$1" ]; then printf '%s\n' "$TOOLS_HOME/bin/$1"; return; fi
  command -v "$1" 2>/dev/null || return 1
}
