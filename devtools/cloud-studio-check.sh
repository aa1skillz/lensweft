#!/usr/bin/env bash
# Targeted Linux Studio check. Each filter is a literal substring of a libtest name
# or Cargo binary target name. Filters are ORed across all Studio test binaries.
set -Eeuo pipefail
umask 077

fail() { printf '%s\n' "$*" >&2; exit 1; }

[[ $# -ge 2 && $1 =~ ^[0-9a-f]{40}$ ]] ||
    fail "Usage: ${0##*/} PUBLIC_SHA FILTER [FILTER ...]"
revision=$1
shift
for filter in "$@"; do [[ -n $filter ]] || fail "Empty test filter"; done
[[ $(uname -s) == Linux ]] || fail "Linux required"
python3 -c 'import sys; sys.exit(sys.version_info < (3, 12))' || fail "Python 3.12+ required"

cache=${XDG_CACHE_HOME:-"$HOME/.cache"}/lensweft-cloud-studio-v1
if mkdir -p "$(dirname "$cache")" && mkdir -m 700 "$cache" 2>/dev/null; then
    touch "$cache/.owned"
fi
[[ -O $cache && ! -L $cache && -f $cache/.owned && ! -L $cache/.owned ]] ||
    fail "Refusing cache without script ownership marker: $cache"
exec 9>"$cache/lock"
flock -n 9 || fail "A Studio check is already running in this cache"

mkdir -p "$cache/source" "$cache/targets" "$cache/runs"
repo=$cache/source/$revision
target=$cache/targets/$revision
run=$(mktemp -d "$cache/runs/check.XXXXXXXX")
free_kib() { df -Pk "$cache" | awk 'END {print $4}'; }
clean_status() {
    local status
    [[ -n $1 && -e $1/.git ]] || { printf 'unavailable'; return; }
    status=$(git -C "$1" status --porcelain --untracked-files=all) ||
        { printf 'unavailable'; return; }
    if [[ -z $status ]]; then printf 'yes'; else printf 'no'; fi
}

arch=$(uname -m)
disk_before=$(free_kib)
build_seconds=0
test_seconds=0
step=checkout
default_checkout=$(git rev-parse --show-toplevel 2>/dev/null || true)
default_before=$(clean_status "$default_checkout")
default_head=$(git -C "$default_checkout" rev-parse HEAD 2>/dev/null || true)

# shellcheck disable=SC2329 # Invoked by the EXIT trap.
finish() {
    local rc=$? source_clean default_after after_head counts
    trap - EXIT
    source_clean=$(clean_status "$repo")
    default_after=$(clean_status "$default_checkout")
    after_head=$(git -C "$default_checkout" rev-parse HEAD 2>/dev/null || true)
    if [[ $rc == 0 && ( $source_clean != yes || $default_after != "$default_before" ||
        $after_head != "$default_head" ) ]]; then rc=1; fi
    counts='selected=0 passed=0 failed=0 ignored=0'
    if [[ -s $run/counts ]]; then counts=$(<"$run/counts"); fi
    printf 'Studio SHA=%s arch=%s build_s=%s test_s=%s %s disk_KiB=%s->%s source_clean=%s default_clean=%s->%s exit=%s step=%s\n' \
        "$revision" "$arch" "$build_seconds" "$test_seconds" "$counts" "$disk_before" \
        "$(free_kib)" "$source_clean" "$default_before" "$default_after" "$rc" "$step"
    if [[ -s $run/failures ]]; then cat "$run/failures"; fi
    exit "$rc"
}
trap finish EXIT

export GIT_TERMINAL_PROMPT=0
if [[ ! -d $repo/.git ]]; then
    mkdir "$repo"
    git -C "$repo" init -q
fi
[[ $(clean_status "$repo") == yes ]] || fail "Script checkout is dirty"
if ! git -C "$repo" rev-parse --verify HEAD >/dev/null 2>&1; then
    git -C "$repo" -c credential.helper= fetch -q --depth=1 --no-tags \
        https://github.com/aa1skillz/lensweft.git "$revision"
    [[ $(git -C "$repo" rev-parse FETCH_HEAD) == "$revision" ]] || fail "Fetched SHA mismatch"
    git -C "$repo" checkout -q --detach "$revision"
fi
[[ $(git -C "$repo" rev-parse HEAD) == "$revision" ]] || fail "Cached checkout SHA mismatch"

step=disk
# A new build needs room for both dependencies and linked test binaries.
# Only directories created as this script's Cargo target are eligible for eviction.
if [[ ! -d $target/.studio-target ]]; then
    for old in "$cache"/targets/*; do
        (( $(free_kib) < 6 * 1024 * 1024 )) || break
        [[ $old != "$target" && ! -L $old && -O $old && -d $old/.studio-target &&
            ${old##*/} =~ ^[0-9a-f]{40}$ ]] || continue
        rm -rf -- "$old"
    done
fi
check_disk() {
    (( $(free_kib) >= 2 * 1024 * 1024 )) || fail "Less than 2 GiB free; Studio build skipped"
}
check_disk
jobs=$(nproc)
jobs=$((jobs < 4 ? jobs : 4))
cpu_quota=max
cpu_period=0
if [[ -r /sys/fs/cgroup/cpu.max ]]; then
    read -r cpu_quota cpu_period < /sys/fs/cgroup/cpu.max
elif [[ -r /sys/fs/cgroup/cpu/cpu.cfs_quota_us && -r /sys/fs/cgroup/cpu/cpu.cfs_period_us ]]; then
    cpu_quota=$(< /sys/fs/cgroup/cpu/cpu.cfs_quota_us)
    cpu_period=$(< /sys/fs/cgroup/cpu/cpu.cfs_period_us)
fi
if [[ $cpu_quota =~ ^[0-9]+$ ]] && (( cpu_period > 0 )); then
    cpu_jobs=$((cpu_quota / cpu_period))
    (( cpu_jobs > 0 )) || cpu_jobs=1
    (( jobs <= cpu_jobs )) || jobs=$cpu_jobs
fi
printf 'Studio preflight jobs=%s cpu_quota=%s/%s memory_KiB=%s\n' \
    "$jobs" "$cpu_quota" "$cpu_period" "$(awk '/^MemTotal:/ {print $2}' /proc/meminfo)"

step=packages
sysroot=$cache/sysroot
if [[ ! -f $sysroot/.ready ]]; then
    apt_state=$run/apt
    mkdir -p "$apt_state/lists/partial" "$apt_state/archives/partial" "$run/sysroot"
    distro=$(sed -n 's/^ID=//p' /etc/os-release | tr -d '"')
    suite=$(sed -n 's/^VERSION_CODENAME=//p' /etc/os-release | tr -d '"')
    [[ $suite =~ ^[a-z][a-z0-9-]*$ ]] || fail "Unsupported APT distribution codename"
    # The runtime can ship a snapshot source that is unreachable from its own proxy.
    # Use the distribution's normal public HTTPS mirrors and its installed keyring.
    case "$distro" in
        debian)
            keyring=/usr/share/keyrings/debian-archive-keyring.gpg
            printf 'deb [signed-by=%s] https://deb.debian.org/debian %s main\n' \
                "$keyring" "$suite" "$keyring" "$suite-updates" >"$apt_state/sources.list"
            printf 'deb [signed-by=%s] https://deb.debian.org/debian-security %s-security main\n' \
                "$keyring" "$suite" >>"$apt_state/sources.list"
            ;;
        ubuntu)
            keyring=/usr/share/keyrings/ubuntu-archive-keyring.gpg
            if [[ $arch == x86_64 ]]; then
                mirror_url=https://archive.ubuntu.com/ubuntu
                security_url=https://security.ubuntu.com/ubuntu
            else
                mirror_url=https://ports.ubuntu.com/ubuntu-ports
                security_url=$mirror_url
            fi
            printf 'deb [signed-by=%s] %s %s main universe\n' \
                "$keyring" "$mirror_url" "$suite" "$keyring" "$mirror_url" "$suite-updates" \
                "$keyring" "$security_url" "$suite-security" >"$apt_state/sources.list"
            ;;
        *) fail "Expected a Debian or Ubuntu container with its archive keyring" ;;
    esac
    [[ -r $keyring ]] || fail "Missing distribution archive keyring"
    cat > "$apt_state/config" <<'APT'
#clear APT::Update::Post-Invoke;
#clear APT::Update::Post-Invoke-Success;
#clear DPkg::Post-Invoke;
APT
    apt_options=(-c "$apt_state/config" -o "Dir::State::lists=$apt_state/lists"
        -o "Dir::Etc::sourcelist=$apt_state/sources.list" -o Dir::Etc::sourceparts=-
        -o "Dir::State::status=/var/lib/dpkg/status"
        -o "Dir::Cache=$apt_state" -o "Dir::Cache::archives=$apt_state/archives"
        -o Debug::NoLocking=true -o APT::Update::Error-Mode=any
        -o APT::Get::AllowUnauthenticated=false -o Acquire::AllowInsecureRepositories=false
        -o Acquire::AllowDowngradeToInsecureRepositories=false
        -o Acquire::https::Verify-Peer=true -o Acquire::https::Verify-Host=true
        -o Acquire::Retries=2 -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30)
    if ! {
        apt-get "${apt_options[@]}" update &&
        LC_ALL=C apt-get "${apt_options[@]}" --simulate install --no-install-recommends \
            libfontconfig-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev >"$run/apt-plan"
    } >"$run/apt.log" 2>&1; then
        tail -30 "$run/apt.log" >&2
        fail "Signed package setup failed"
    fi
    # The simulation accounts for packages already installed in the base image.
    mapfile -t packages < <(awk '/^Inst / {
        for (i = 3; i <= NF; ++i) if ($i ~ /^\(/) {
            print $2 "=" substr($i, 2); break
        }
    }' "$run/apt-plan")
    if (( ${#packages[@]} )) && ! (
        cd "$apt_state/archives"
        apt-get "${apt_options[@]}" download "${packages[@]}"
    ) >>"$run/apt.log" 2>&1; then
        tail -30 "$run/apt.log" >&2
        fail "Signed package download failed"
    fi
    for package in "$apt_state"/archives/*.deb; do
        [[ -f $package ]] || continue
        dpkg-deb -x "$package" "$run/sysroot"
        rm -- "$package"
    done
    touch "$run/sysroot/.ready"
    mv -T "$run/sysroot" "$sysroot"
fi
multiarch=$(cc -print-multiarch)
# A staged development package may link to a runtime library already installed
# by the base image. Complete that relative link inside the owned sysroot.
library_dir=$sysroot/usr/lib/$multiarch
for linker_name in "$library_dir"/*.so; do
    [[ -L $linker_name && ! -e $linker_name ]] || continue
    soname=$(readlink "$linker_name")
    [[ $soname =~ ^lib[^/]+\.so\.[0-9]+(\.[0-9]+)*$ ]] || continue
    system_library=/usr/lib/$multiarch/$soname
    [[ -f $system_library ]] || system_library=/lib/$multiarch/$soname
    [[ -f $system_library && ! -L $library_dir/$soname ]] || continue
    ln -s -- "$system_library" "$library_dir/$soname"
done
export PKG_CONFIG_PATH="$sysroot/usr/lib/$multiarch/pkgconfig:$sysroot/usr/lib/pkgconfig:$sysroot/usr/share/pkgconfig"
export PKG_CONFIG_SYSROOT_DIR="$sysroot"
export LIBRARY_PATH="$sysroot/usr/lib/$multiarch:$sysroot/lib/$multiarch"
export LD_LIBRARY_PATH="$LIBRARY_PATH"
export C_INCLUDE_PATH="$sysroot/usr/include/$multiarch:$sysroot/usr/include"
printf 'int main(void) { return 0; }\n' |
    cc -x c -o "$run/link-check" - -lfontconfig -lxcb -lxkbcommon -lxkbcommon-x11 ||
    fail "Studio native libraries failed the link preflight"

step=toolchain
export CARGO_HOME="$cache/cargo" RUSTUP_HOME="$cache/rustup"
export PATH="$CARGO_HOME/bin:$PATH"
download() {
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 --max-time 180 "$@"
}
if [[ ! -x $CARGO_HOME/bin/rustup ]]; then
    download https://sh.rustup.rs -o "$run/rustup.sh"
    sh "$run/rustup.sh" -y --no-modify-path --profile minimal --default-toolchain none
fi

cd "$repo/studio"
unset RUSTUP_TOOLCHAIN
channel=$(sed -n 's/^channel = "\([^"]*\)"$/\1/p' rust-toolchain.toml)
[[ $channel =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Cannot read Studio toolchain pin"
timeout -k 10s 5m rustup toolchain install "$channel" --profile minimal -c rustfmt -c clippy
rustup show active-toolchain

step=ui-sources
hero=$(sed -n 's/^herogpui-components = "=\([^"]*\)"$/\1/p' Cargo.toml)
[[ $hero =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Cannot read Hero version pin"
archive=$cache/herogpui-components-$hero.crate
if [[ ! -f $archive ]]; then
    download "https://static.crates.io/crates/herogpui-components/herogpui-components-$hero.crate" -o "$run/hero.crate"
    python3 -I hero/prepare.py "$run/hero.crate"
    mv "$run/hero.crate" "$archive"
else
    python3 -I hero/prepare.py "$archive"
fi
kit_sha=$(sed -n "s/^REV = '\([0-9a-f]*\)'$/\1/p" kit/prepare.py)
[[ $kit_sha =~ ^[0-9a-f]{40}$ ]] || fail "Cannot read Kit revision pin"
mirror=$cache/kit-$kit_sha.git
if [[ ! -d $mirror ]]; then
    git init -q --bare "$run/kit.git"
    git -C "$run/kit.git" -c credential.helper= fetch -q --depth=1 --no-tags \
        https://github.com/longbridge/gpui-kit.git "$kit_sha"
    [[ $(git -C "$run/kit.git" rev-parse FETCH_HEAD) == "$kit_sha" ]] || fail "Fetched Kit SHA mismatch"
    git -C "$run/kit.git" update-ref refs/heads/pinned "$kit_sha"
    mv -T "$run/kit.git" "$mirror"
fi
python3 -I kit/prepare.py "$mirror"

step=dependencies
cargo fetch --locked --offline >"$run/fetch.log" 2>&1 ||
    cargo fetch --locked >"$run/fetch.log" 2>&1 ||
    { tail -30 "$run/fetch.log" >&2; fail "Locked Cargo fetch failed"; }
check_disk
mkdir -p "$target/.studio-target"
export CARGO_TARGET_DIR="$target"
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
step=build
start=$SECONDS
rc=0
timeout -k 15s 25m cargo test --locked --offline --no-run --jobs "$jobs" --message-format=json \
    >"$run/build.jsonl" 2>"$run/build.log" || rc=$?
build_seconds=$((SECONDS - start))
if (( rc != 0 )); then
    python3 - "$run/build.jsonl" <<'PY'
import json
import sys

with open(sys.argv[1]) as messages:
    for line in messages:
        message = json.loads(line)
        if message["reason"] == "compiler-message" and message["message"]["level"] == "error":
            print(message["message"]["rendered"] or message["message"]["message"], file=sys.stderr)
PY
    tail -20 "$run/build.log" >&2
    exit "$rc"
fi

step=tests
start=$SECONDS
rc=0
python3 - "$run" "$jobs" "$@" <<'PY' || rc=$?
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import sys

run = Path(sys.argv[1])
workers = int(sys.argv[2])
filters = sys.argv[3:]


def invoke(binary, *args):
    return subprocess.run(
        ["timeout", "-k", "5s", "60s", binary, *args],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        text=True, errors="replace", check=False,
    )


def list_tests(binary, *args):
    result = invoke(binary, "--list", *args)
    if result.returncode:
        raise SystemExit(f"Could not list {binary}: exit {result.returncode}\n{result.stdout}")
    return [line.removesuffix(": test") for line in result.stdout.splitlines()
            if line.endswith(": test")]


def run_test(case):
    binary, target, name = case
    result = invoke(binary, "--exact", name, "--test-threads=1")
    if result.returncode == 0 and any(
        line.startswith("test result: ok. 1 passed; 0 failed; 0 ignored;")
        for line in result.stdout.splitlines()
    ):
        return None
    panic = next((line.strip() for line in result.stdout.splitlines() if "panicked at" in line),
                 "Timed out" if result.returncode == 124 else "Expected exactly one passing test")
    return f"{target}::{name} (exit {result.returncode}): {panic}"


binaries = {}
with (run / "build.jsonl").open() as messages:
    for line in messages:
        item = json.loads(line)
        if (item["reason"] == "compiler-artifact" and item["profile"]["test"]
                and item["executable"]):
            binaries[item["executable"]] = item["target"]["name"]

cases = []
ignored = 0
for binary, target in sorted(binaries.items()):
    names = [name for name in list_tests(binary)
             if any(part in name or part in target for part in filters)]
    if names:
        skipped = set(list_tests(binary, "--ignored"))
        ignored += sum(name in skipped for name in names)
        cases.extend((binary, target, name) for name in names if name not in skipped)

with ThreadPoolExecutor(max_workers=workers) as pool:
    failures = [result for result in pool.map(run_test, cases) if result is not None]

passed = len(cases) - len(failures)
selected = len(cases) + ignored
(run / "counts").write_text(
    f"selected={selected} passed={passed} failed={len(failures)} ignored={ignored}\n"
)
(run / "failures").write_text("".join(f"FAIL {failure}\n" for failure in failures))
if not selected:
    print("No Studio tests matched the filters", file=sys.stderr)
sys.exit(bool(failures) or not selected)
PY
test_seconds=$((SECONDS - start))
exit "$rc"
