#!/bin/sh
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
exec cargo run -q --locked --manifest-path "$root/xtask/Cargo.toml" -- "$@"
