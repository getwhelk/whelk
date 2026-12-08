#!/bin/sh
set -eu
cd "$(dirname "$0")"
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --target wasm32-unknown-unknown -- -D warnings
cargo test --locked
bundle="$(mktemp -d)"
npx --yes wrangler@4.112.0 deploy --dry-run --outdir "$bundle"
wasm="$(find "$bundle" -name '*.wasm' | head -1)"
[ -n "$wasm" ] || { echo "The dry run bundled no wasm. The build command in wrangler.jsonc makes it."; exit 1; }
echo "downloads: tests passed and the worker bundles."
