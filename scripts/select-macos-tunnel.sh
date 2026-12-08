#!/bin/bash
set -euo pipefail

# The macOS app ships one tunnel flavor, chosen by the build config. The App
# Store build carries the WhelkTunnel app-extension in Contents/PlugIns. The
# Developer ID (Direct) build carries the WhelkTunnelSystemExtension system
# extension in Contents/Library/SystemExtensions, the only form macOS accepts
# for a Developer ID Network Extension provider. iOS embeds the app-extension
# through Xcode and never runs this. Each flavor is built as a dependency and
# copied here, so the app bundle holds exactly one.

[ "${PLATFORM_NAME:-}" = "macosx" ] || exit 0

built="${BUILT_PRODUCTS_DIR:?}"
contents="${TARGET_BUILD_DIR:?}/${CONTENTS_FOLDER_PATH:?}"
plugins="$contents/PlugIns"
system_extensions="$contents/Library/SystemExtensions"

rm -rf "$plugins/WhelkTunnel.appex" "$system_extensions"

if [ "${CONFIGURATION:-}" = "Direct" ]; then
  mkdir -p "$system_extensions"
  ditto "$built/app.whelk.Whelk.Tunnel.systemextension" \
    "$system_extensions/app.whelk.Whelk.Tunnel.systemextension"
  echo "Direct build: carried the system extension."
else
  mkdir -p "$plugins"
  ditto "$built/WhelkTunnel.appex" "$plugins/WhelkTunnel.appex"
  echo "${CONFIGURATION:-} build: carried the app-extension tunnel."
fi
