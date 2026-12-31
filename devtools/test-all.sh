#!/usr/bin/env bash
# Development convenience: runs the offline devtools Python tests locally (about 30 s, no builds, no network).
# This is not wired into CI and does not change Required CI Gate.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
python3 -B test-artifact-lifecycle.py "$@"
python3 -B test-bootstrap.py "$@"
