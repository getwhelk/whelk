#!/usr/bin/env bash
set -euo pipefail

app=${1:?"usage: package-macos.sh <Whelk.app> <version> <output-dir>"}
version=${2:?"usage: package-macos.sh <Whelk.app> <version> <output-dir>"}
outdir=${3:?"usage: package-macos.sh <Whelk.app> <version> <output-dir>"}

: "${ASC_KEY_PATH:?ASC_KEY_PATH is required: the .p8 notarytool submits with}"
: "${ASC_KEY_ID:?ASC_KEY_ID is required}"
: "${ASC_ISSUER_ID:?ASC_ISSUER_ID is required}"

mkdir -p "$outdir"
image="$outdir/Whelk-$version.dmg"
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT

echo "==> checking the signature"
codesign --verify --deep --strict --verbose=2 "$app"
spctl --assess --type exec --verbose=4 "$app" || {
  echo "note: Gatekeeper refuses it before notarization, which is expected here."
}

echo "==> staging"
cp -R "$app" "$staging/Whelk.app"
ln -s /Applications "$staging/Applications"

echo "==> building the image"
rm -f "$image"
hdiutil create \
  -volname "Whelk $version" \
  -srcfolder "$staging" \
  -ov -format UDZO \
  "$image" >/dev/null

echo "==> notarizing (this waits for Apple)"
# notarize.sh retries a transient network fault so one Apple-notary timeout
# does not red the lane (WHK-1896). A real rejection fails at once.
"$(dirname "$0")/notarize.sh" "$image"

echo "==> stapling"
xcrun stapler staple "$image"
xcrun stapler validate "$image"

echo "==> checksum"
shasum -a 256 "$image" | awk '{print $1}'
