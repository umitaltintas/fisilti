#!/usr/bin/env bash
# Builds TinyASR for the site's live demo, twice: `relaxed-simd` is about a
# third faster but Safari does not have it. Needs the Rust target
# wasm32-unknown-unknown.
set -euo pipefail
cd "$(dirname "$0")/../site/engine"
out=../../docs/assets
mkdir -p "$out"
target=${CARGO_TARGET_DIR:-target}
build() {
  RUSTFLAGS="-C target-feature=$2" cargo build --release \
    --target wasm32-unknown-unknown --target-dir "$target/$1"
  cp "$target/$1/wasm32-unknown-unknown/release/fisilti_web_asr.wasm" "$out/tinyasr-$1.wasm"
}
build simd +simd128,+bulk-memory
build relaxed +simd128,+bulk-memory,+relaxed-simd
ls -l "$out"/*.wasm
