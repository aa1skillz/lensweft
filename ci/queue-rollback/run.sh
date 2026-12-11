#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
revision=fa71d331ae0953e5fc0361c95ca123aa9b1aa8d2
git archive "$revision" Cargo.toml Cargo.lock crates | tar -x -C "$tmp"
mkdir -p "$tmp/crates/lensweft-queue/examples"
cp ci/queue-rollback/client.rs "$tmp/crates/lensweft-queue/examples/rollback.rs"
cargo build --locked --manifest-path "$tmp/Cargo.toml" -p lensweft-queue --example rollback --target-dir "$tmp/build"
ROLLBACK_CLIENT="$tmp/build/debug/examples/rollback" cargo test --locked -p lensweft-queue --test employee_save -- --ignored --exact historical_queue_writer
