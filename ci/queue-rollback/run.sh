#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for revision in fa71d331ae0953e5fc0361c95ca123aa9b1aa8d2 ad6eb0efba9cfb9bd3a849c7a6400542065f4604 24894c59bb53b0ddc9bdaefdeea320f92c85618e; do
    if ! git cat-file -e "$revision^{commit}" 2>/dev/null; then
        git fetch --no-tags --depth=1 origin "$revision"
    fi
    src="$tmp/$revision"
    mkdir "$src"
    git archive "$revision" Cargo.toml Cargo.lock crates | tar -x -C "$src"
    mkdir -p "$src/crates/lensweft-queue/examples"
    cp ci/queue-rollback/client.rs "$src/crates/lensweft-queue/examples/rollback.rs"
    cargo build --locked --manifest-path "$src/Cargo.toml" -p lensweft-queue --example rollback --target-dir "$tmp/build"
    ROLLBACK_CLIENT="$tmp/build/debug/examples/rollback" cargo test --locked -p lensweft-queue --test employee_save -- --ignored --exact historical_queue_writer
done
