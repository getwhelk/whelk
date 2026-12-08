#!/bin/bash
set -euo pipefail
export PATH="$HOME/.local/share/mise/shims:$HOME/go/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

if ! command -v go >/dev/null 2>&1; then
  echo "error: the private network needs a Go toolchain to build wireguard-go." >&2
  echo "Install one (brew install go, or mise use go) and build again." >&2
  exit 1
fi

find_bridge() {
  local root
  for root in \
    "${WHELK_WIREGUARD_GO_DIR:-}" \
    "${SRCROOT:-.}/.spm-packages/checkouts/wireguard-apple/Sources/WireGuardKitGo" \
    "${BUILD_DIR:-}/../../SourcePackages/checkouts/wireguard-apple/Sources/WireGuardKitGo" \
    "${BUILD_ROOT:-}/../../SourcePackages/checkouts/wireguard-apple/Sources/WireGuardKitGo"
  do
    if [ -n "$root" ] && [ -f "$root/Makefile" ]; then
      echo "$root"
      return 0
    fi
  done
  find "${SRCROOT:-.}" "${BUILD_DIR:-/nonexistent}/../.." \
    -maxdepth 8 -type d -name WireGuardKitGo 2>/dev/null | head -1 || true
}

BRIDGE=$(find_bridge || true)
if [ -z "$BRIDGE" ] || [ ! -f "$BRIDGE/Makefile" ]; then
  echo "error: wireguard-go's bridge was not found, so libwg-go cannot be built." >&2
  echo "Resolve the package dependencies first, or set WHELK_WIREGUARD_GO_DIR." >&2
  exit 1
fi

make -C "$BRIDGE" build
