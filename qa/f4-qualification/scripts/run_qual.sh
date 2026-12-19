#!/usr/bin/env bash
# F4 Format 5 production-port qualification (PROPOSED). One results directory per call.
#
# Usage: bash scripts/run_qual.sh <work-dir> <results-dir> [reps]
#   F4Q_BIN     the f4q binary (default: ../target/release/f4q, see README.md)
#   CPU         taskset CPU list for every timed call (default 0-3; the D26 floor is 4 CPUs).
#               CPU=3 gives the single-CPU rows, reported separately.
#   SIZES       record counts (default "1000 10000 200000"; 200,000 is the primary target)
#   SHAPES      explicit shape list "n/layout/dist/order ..." (replaces SIZES)
#   REPSTART    number the repetitions from k (to interleave profiles on one host)
#   KEY_FILE    fence key file (32 bytes, outside every queue directory; created if absent)
#
# Workload (PR #88): per sample a fresh copy of the seeded store in a fresh process:
# start (epoch) -> admit 1,000 -> first claim -> prepare. Rows per shape and repetition:
#   pre=0, 1000, 2000 warm bound | pre=1000 cold bound | pre=1000 warm hash |
#   pre=1000 warm full | pre=1000 cold full, plus the Format 4 baseline (warm, cold).
# bound = the production routine start; full = the strict relational reference start.
# Every call is recorded; a failed call is a raw ERROR line and fails its configuration.
set -uo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
B="${F4Q_BIN:-$here/target/release/f4q}"
W=$1; R=$2; REPS=${3:-5}; RS=${REPSTART:-1}
if ! [[ $REPS =~ ^[1-9][0-9]*$ && $RS =~ ^(0|[1-9][0-9]*)$ ]]; then
  echo "expected positive reps and a nonnegative REPSTART" >&2
  exit 2
fi
CPU=${CPU:-0-3}; T="taskset -c $CPU"
FW="$W/f4"
mkdir -p "$W" "$FW" "$R" "$R/witness" || exit 2
KEY_FILE=${KEY_FILE:-$W/fence.key}
if [ ! -f "$KEY_FILE" ]; then
  (umask 077; head -c 32 /dev/urandom > "$KEY_FILE") || exit 2
fi
# The production profile (format5::profile::PRODUCTION) and the deployment paths. Nothing
# else is set: every switch outside the production table reads as unset.
for v in $(env | grep -o '^F4D_[A-Z0-9_]*'); do unset "$v"; done
export F4D_PROFILE=production F4D_FENCE_KEY_FILE="$KEY_FILE" F4D_FENCE_WITNESS_DIR="$R/witness"
D_HDR=n,layout,dist,batch,order,pre,cache,epochmode,rep,epoch_us,admit_us,claim_us,prepare_us,spooled,active_before,active_after,segments,segment_B,hash_us,key_audit_us,relational_us,epoch_report_us,keys,active_B,dir_B,binding_us,attest_us,ledger_mode,ledger_us,rest_B,close_us
F_HDR=n,layout,dist,batch,order,cache,rep,epoch_us,admit_us,claim_us,prepare_us,base_B,after_B
S_HDR=n,layout,dist,batch,order,active_B,free_pages,page,segments,segment_B,keys,f5_meta_B,dir_B
C_HDR=n,layout,dist,batch,order,pre,cache,epochmode,rep,i,op,us
X_HDR=n,layout,dist,batch,order,pre,cache,epochmode,rep,op,wall_us,cpu_us,wait_us,other_us,vcs,nvcs,read_kb,write_kb,frames_before,frames_after,backfill_before,backfill_after,salt_changed,ckpt,core,steal_ticks,psi_io_some_us,psi_io_full_us,dirty_kb_before,writeback_kb_before,dev_writes,dev_write_kb,dev_inflight_before,dev_write_ms
[ -f "$R/d_runs.csv" ] || printf '%s\n' "$D_HDR" > "$R/d_runs.csv" || exit 2
[ -f "$R/f4_runs.csv" ] || printf '%s\n' "$F_HDR" > "$R/f4_runs.csv" || exit 2
[ -f "$R/cycles.csv" ] || printf '%s\n' "$C_HDR" > "$R/cycles.csv" || exit 2
[ -f "$R/trace.csv" ] || printf '%s\n' "$X_HDR" > "$R/trace.csv" || exit 2
printf '%s\n' "$S_HDR" > "$R/d_storage.csv" || exit 2
{ uname -a; lscpu | grep -E 'Model name|^CPU\(s\)|^Flags' | sed 's/^Flags:.*\(sha_ni\).*/Flags: ... sha_ni .../'
  nproc; free -b | head -2; rustc --version 2>/dev/null; date -u; sha256sum "$B"; echo "CPU=$CPU"
  env | grep '^F4D_' | sort; cat /proc/pressure/io 2>/dev/null
  findmnt -no SOURCE,FSTYPE,OPTIONS --target "$W" 2>/dev/null; } > "$R/host.txt"
shapes() { for l in busy spread; do for d in small large; do for o in inorder ooo; do echo "$1/$l/$d/$o"; done; done; done; }
fshapes() { for l in busy spread; do for d in small large; do echo "$1/$l/$d"; done; done; }
result=0
record_failure() {
  local rc=$1 logfile=$2
  shift 2
  printf '%s (exit %s)\n' "$*" "$rc" >>"$logfile" || exit 2
  if (( result == 0 )); then result=$rc; fi
}
run() {
  local out=$1 tag=$2 rc=0
  shift 2
  "$@" >>"$out" 2>>"$R/run.err" || rc=$?
  if (( rc != 0 )); then
    printf '%s,ERROR exit %s\n' "$tag" "$rc" >>"$out" || exit 2
    record_failure "$rc" "$R/run.err" "$(date -u +%T) $tag failed"
  fi
}
seed_all() {
  local s n l d o dir
  for s in "$@"; do
    IFS=/ read -r n l d o <<<"$s"; dir="$W/d-$n-$l-$d-$o"
    if [ ! -f "$dir/meta.txt" ]; then
      rm -rf "$dir" || exit 2
      $T "$B" seed-d "$dir" $n $l $d $o >>"$R/seed.log" 2>&1 ||
        record_failure "$?" "$R/seed.log" "seed $s failed"
    fi
    $B stats "$dir" >>"$R/d_storage.csv" 2>>"$R/storage_detail_$n-$l-$d-$o.txt" ||
      record_failure "$?" "$R/seed.log" "stats $s failed"
  done
}
seedf_all() {
  local s n l d dir
  for s in "$@"; do
    IFS=/ read -r n l d <<<"$s"; dir="$FW/f-$n-$l-$d"
    if [ ! -f "$dir/meta.txt" ]; then
      rm -rf "$dir" || exit 2
      $T "$B" seed-4 "$dir" $n $l $d >>"$R/seed.log" 2>&1 ||
        record_failure "$?" "$R/seed.log" "seed-4 $s failed"
    fi
  done
}
run_d() { IFS=/ read n l d o <<<"$1"; dir="$W/d-$n-$l-$d-$o"; rep=$2; t="$n,$l,$d,,$o"
  export F4D_TRACE="$R/trace.csv"
  run "$R/d_runs.csv" "$t,0,warm,bound,$rep" $T "$B" run-d "$dir" 0 warm bound $rep
  F4D_CYCLES="$R/cycles.csv" run "$R/d_runs.csv" "$t,1000,warm,bound,$rep" $T "$B" run-d "$dir" 1000 warm bound $rep
  run "$R/d_runs.csv" "$t,2000,warm,bound,$rep" $T "$B" run-d "$dir" 2000 warm bound $rep
  run "$R/d_runs.csv" "$t,1000,cold,bound,$rep" $T "$B" run-d "$dir" 1000 cold bound $rep
  run "$R/d_runs.csv" "$t,1000,warm,hash,$rep" $T "$B" run-d "$dir" 1000 warm hash $rep
  run "$R/d_runs.csv" "$t,1000,warm,full,$rep" $T "$B" run-d "$dir" 1000 warm full $rep
  run "$R/d_runs.csv" "$t,1000,cold,full,$rep" $T "$B" run-d "$dir" 1000 cold full $rep
  unset F4D_TRACE; }
run_f() { IFS=/ read n l d <<<"$1"; dir="$FW/f-$n-$l-$d"
  run "$R/f4_runs.csv" "$n,$l,$d,,,warm,$2" $T "$B" run-4 "$dir" warm $2
  run "$R/f4_runs.csv" "$n,$l,$d,,,cold,$2" $T "$B" run-4 "$dir" cold $2; }
small=(); fsmall=()
for n in ${SIZES:-1000 10000 200000}; do small+=($(shapes $n)); fsmall+=($(fshapes $n)); done
if [ -n "${SHAPES:-}" ]; then small=($SHAPES); fsmall=($(for s in $SHAPES; do echo "${s%/*}"; done | sort -u)); fi
seed_all "${small[@]}"; seedf_all "${fsmall[@]}"
reps=$(seq "$RS" "$((RS + REPS - 1))") || exit 2
if [ -z "$reps" ]; then echo "empty repetition range" >&2; exit 2; fi
for rep in $reps; do
  for s in "${small[@]}"; do run_d "$s" $rep; done
  for s in "${fsmall[@]}"; do run_f "$s" $rep; done
  echo "rep $rep done $(date -u +%T) $(cat /proc/loadavg) steal_total=$(awk '/^cpu /{print $9}' /proc/stat)" >> "$R/progress.log"
done
echo "ALL DONE $(date -u +%T) (exit $result)" >> "$R/progress.log" || exit 2
exit "$result"
