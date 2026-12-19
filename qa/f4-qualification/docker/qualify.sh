#!/usr/bin/env bash
# Runs inside the qualification image. Stages: suites | qual | qual1 | analyze | all,
# and rollback (separate: needs the full Git clone mounted at /repo and network access,
# because it builds the four pinned historical revisions from their own lock files).
# Results go to /out (mount a host directory there); work stores to /work (a host
# directory on the disk being qualified; 200k needs about 1.5 GB). Every command's
# full output and exit status is kept; nothing is filtered.
#   REPS (default 5), SIZES (default "1000 10000 200000"), REPS1 (1-CPU rows, default 3)
set -uo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." || exit 2
OUT=${OUT:-/out}; WORK=${WORK:-/work}
mkdir -p "$OUT" "$WORK" || exit 2
stage=${1:-all}
log() { echo "$(date -u +%FT%TZ) $*" | tee -a "$OUT/qualify.log"; }
result=0
step() {
  local name=$1 rc=0
  shift
  log "begin $name" || exit 2
  "$@" >"$OUT/$name.txt" 2>&1 || rc=$?
  printf 'EXIT %s\n' "$rc" >>"$OUT/$name.txt" || exit 2
  printf '%s %s\n' "$name" "$rc" >>"$OUT/exit_codes.txt" || exit 2
  log "end $name exit $rc" || exit 2
  if (( result == 0 && rc != 0 )); then result=$rc; fi
}
setup_suite() {
  local key=$1
  mkdir -p "$WORK/suite-witness" || return
  [ -f "$key" ] || (umask 077; head -c 32 /dev/urandom >"$key")
}

suites() {
  local key="$WORK/suite-fence.key"
  step suite_setup setup_suite "$key"
  if (( result != 0 )); then return; fi
  step fmt cargo fmt --all -- --check
  step clippy cargo clippy --workspace --locked --all-targets --target-dir /build/t -- -D warnings
  step clippy_lab cargo clippy -p lensweft-queue --locked --all-targets --features format5-lab-env --target-dir /build/t -- -D warnings
  step suite_default env F4D_DUMMY=1 cargo test -p lensweft-queue --release --locked --no-fail-fast --target-dir /build/t -- --test-threads=1
  step suite_production env F4D_PROFILE=production F4D_OBS_JOURNAL=1 F4D_FENCE_KEY_FILE="$key" F4D_FENCE_WITNESS_DIR="$WORK/suite-witness" \
    cargo test -p lensweft-queue --release --locked --no-fail-fast --target-dir /build/t -- --test-threads=1
  step workspace cargo test --workspace --locked --target-dir /build/t
}
qual() {
  step qual_4cpu env F4Q_BIN=/build/q/release/f4q CPU=0-3 SIZES="${SIZES:-1000 10000 200000}" \
    bash qa/f4-qualification/scripts/run_qual.sh "$WORK/qual" "$OUT/qual-4cpu" "${REPS:-5}"
}
qual1() {
  step qual_1cpu env F4Q_BIN=/build/q/release/f4q CPU=0 SIZES=200000 \
    bash qa/f4-qualification/scripts/run_qual.sh "$WORK/qual" "$OUT/qual-1cpu" "${REPS1:-3}"
}
missing_analysis() { echo "no qualification result directories in $OUT" >&2; return 2; }
analyze() {
  local r found=0
  for r in "$OUT"/qual-*; do
    if [ -d "$r" ]; then
      found=1
      step "analyze_$(basename "$r")" python3 -I qa/f4-qualification/scripts/analyze.py "$r" "$WORK/qual"
    fi
  done
  if (( found == 0 )); then step analyze_missing missing_analysis; fi
}
rollback_child() (
  if [ ! -d /repo/.git ]; then
    echo "rollback needs the full clone mounted at /repo" >&2
    return 2
  fi
  git config --global --add safe.directory /repo || return
  cd /repo || return
  CARGO_NET_OFFLINE=false bash ci/queue-rollback/run.sh
)
rollback() { step rollback rollback_child; }

{ nproc; lscpu; free -b; df -h "$WORK"; findmnt -no SOURCE,FSTYPE,OPTIONS --target "$WORK"; } >"$OUT/host.txt" 2>&1
case $stage in
  suites) suites;; rollback) rollback;; qual) qual;; qual1) qual1;; analyze) analyze;;
  all) suites; qual; qual1; analyze;;
  *) echo "unknown stage $stage"; exit 2;;
esac
log "stage $stage done (exit $result)" || exit 2
exit "$result"
