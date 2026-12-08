#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo test --locked -p whelk-mock
echo "mocks: contract tests passed."
sh scripts/mock-server.sh self-test
echo "mocks: the start reap recovers a port a stale listener holds."
