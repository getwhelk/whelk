#!/usr/bin/env bash
set -euo pipefail

LINUXDEPLOY_RELEASE=1-alpha-20240109-1
LINUXDEPLOY_SHA256=c86d6540f1df31061f02f539a2d3445f8d7f85cc3994eee1e74cd1ac97b76df0
APPIMAGE_PLUGIN_RELEASE=1-alpha-20250213-1
APPIMAGE_PLUGIN_SHA256=992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3
GTK_PLUGIN_COMMIT=7a3fbc31a9e5075073ff8790f26effbac5f84453
GTK_PLUGIN_SHA256=b0f4cbc684a0103a9651f0955b635eaea0096b3a66c0f5a2c2aa337960375171

BIN="${1:-/usr/local/bin}"
mkdir -p "$BIN"

fetch() {
  local url="$1" path="$2" want="$3" what="$4"
  curl -fsSL --retry 5 --retry-delay 5 --retry-all-errors --connect-timeout 30 -o "$path" "$url"
  echo "${want}  ${path}" | sha256sum -c - >/dev/null || {
    echo "install-linuxdeploy.sh: ${what} does not match its pinned digest. Update its release and digest together, having read what changed." >&2
    exit 1
  }
  chmod +x "$path"
}

fetch "https://github.com/linuxdeploy/linuxdeploy/releases/download/${LINUXDEPLOY_RELEASE}/linuxdeploy-x86_64.AppImage" \
  "$BIN/linuxdeploy" "$LINUXDEPLOY_SHA256" "linuxdeploy"
fetch "https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/${APPIMAGE_PLUGIN_RELEASE}/linuxdeploy-plugin-appimage-x86_64.AppImage" \
  "$BIN/linuxdeploy-plugin-appimage-x86_64.AppImage" "$APPIMAGE_PLUGIN_SHA256" "the AppImage plugin"
fetch "https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/${GTK_PLUGIN_COMMIT}/linuxdeploy-plugin-gtk.sh" \
  "$BIN/linuxdeploy-plugin-gtk.sh" "$GTK_PLUGIN_SHA256" "the GTK plugin"
echo "install-linuxdeploy.sh: linuxdeploy ${LINUXDEPLOY_RELEASE}, its AppImage and GTK plugins, in ${BIN}"
