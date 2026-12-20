#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for revision in fa71d331ae0953e5fc0361c95ca123aa9b1aa8d2 ad6eb0efba9cfb9bd3a849c7a6400542065f4604 24894c59bb53b0ddc9bdaefdeea320f92c85618e 3e8f2a7d4f74f39556cad07e37cdd90cd98a2636; do
    if ! git cat-file -e "$revision^{commit}" 2>/dev/null; then
        git fetch --no-tags --depth=1 origin "$revision"
    fi
    src="$tmp/$revision"
    mkdir "$src"
    git archive "$revision" Cargo.toml Cargo.lock crates | tar -x -C "$src"
    mkdir -p "$src/crates/lensweft-queue/examples"
    cp ci/queue-rollback/client.rs "$src/crates/lensweft-queue/examples/rollback.rs"
    cargo build --locked --manifest-path "$src/Cargo.toml" -p lensweft-queue --example rollback --target-dir "$src/target"
    client="$src/target/debug/examples/rollback"
    probe="$src/catalog-probe"
    mkdir "$probe"
    ROLLBACK_DIR="$probe" "$client" catalog "$src/crates/lensweft-queue/src/schema.sql"
    ROLLBACK_REVISION="$revision" ROLLBACK_CLIENT="$client" cargo test --locked -p lensweft-queue --test employee_save -- --ignored --exact historical_queue_writer
    # Format 5 (PROPOSED): the historical client must refuse a production-profile Format 5
    # store without changing a byte of it.
    head -c 32 /dev/urandom > "$tmp/fence.key"; mkdir -p "$tmp/witness"
    F4D_PROFILE=production F4D_FENCE_KEY_FILE="$tmp/fence.key" F4D_FENCE_WITNESS_DIR="$tmp/witness" \
        ROLLBACK_CLIENT="$client" cargo test --locked -p lensweft-queue --test format5_rollback -- --ignored --exact historical_binaries_refuse_a_format5_store --nocapture
done
