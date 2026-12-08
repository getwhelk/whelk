#!/bin/sh
set -eu
cd "$(dirname "$0")"
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --target wasm32-unknown-unknown -p whelk-demo -p whelk-demo-hub -- -D warnings
cargo test --locked
worker-build --release chat --locked
worker-build --release hub --locked
echo "demo: tests passed and both Workers build."
