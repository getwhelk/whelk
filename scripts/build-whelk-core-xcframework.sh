#!/bin/bash
set -euo pipefail

usage() {
  echo "usage: scripts/build-whelk-core-xcframework.sh [debug|release]" >&2
  echo "Builds whelk-record, which holds whelk-core, for macOS, iOS and the iOS" >&2
  echo "simulator into WhelkKit/CoreFFI/whelk_recordFFI.xcframework, which WhelkKit links." >&2
}

profile="${1:-debug}"
case "$profile" in
  debug) flag=() ;;
  release) flag=(--release) ;;
  -h | --help) usage; exit 0 ;;
  *) usage; exit 2 ;;
esac

root="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
if ! command -v cargo >/dev/null 2>&1 || ! command -v rustup >/dev/null 2>&1; then
  echo "error: whelk-record needs the Rust toolchain (cargo and rustup) on PATH." >&2
  echo "       Install it from https://rustup.rs, then run this script again." >&2
  exit 1
fi

if [ "$profile" = release ]; then
  triples=(aarch64-apple-darwin x86_64-apple-darwin aarch64-apple-ios \
    aarch64-apple-ios-sim x86_64-apple-ios)
else
  triples=(aarch64-apple-darwin aarch64-apple-ios-sim x86_64-apple-ios)
fi

# Cache the whelk-record compile with sccache when it is present. The four Mac
# lanes build this xcframework; sccache is content-keyed and its host cache is
# shared, so the Rust compile runs one time across them (WHK-1944).
if command -v sccache >/dev/null 2>&1 && [ -z "${RUSTC_WRAPPER:-}" ]; then
  export RUSTC_WRAPPER=sccache
  export CARGO_INCREMENTAL=0
fi

out="$root/WhelkKit/CoreFFI"
framework="$out/whelk_recordFFI.xcframework"
stamp="$out/stamp"
fingerprint="$(
  cd "$root"
  {
    echo "$profile macOS 15.0 iOS 26.0 ${triples[*]}"
    find whelk-core whelk-record Cargo.toml Cargo.lock .cargo -type f \
      -not -path 'whelk-core/target/*' -not -path 'whelk-record/tests/*' \
      2>/dev/null | LC_ALL=C sort | xargs shasum
  } | shasum | cut -d' ' -f1
)"
if [ -d "$framework" ] && [ "$(cat "$stamp" 2>/dev/null)" = "$fingerprint" ]; then
  echo "whelk-record xcframework is current ($profile)."
  exit 0
fi

target_dir="${CARGO_TARGET_DIR:-$root/target}"
target_flags=()
for triple in "${triples[@]}"; do
  rustup target add "$triple" >/dev/null 2>&1 || true
  target_flags+=(--target "$triple")
done
(cd "$root" && MACOSX_DEPLOYMENT_TARGET=15.0 IPHONEOS_DEPLOYMENT_TARGET=26.0 \
  cargo build -p whelk-record --lib --locked "${target_flags[@]}" ${flag[@]+"${flag[@]}"})

lib() { echo "$target_dir/$1/$profile/libwhelk_record.a"; }

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
slice() {
  local name="$1"
  shift
  mkdir -p "$stage/$name"
  local libs=()
  for triple in "$@"; do libs+=("$(lib "$triple")"); done
  lipo -create "${libs[@]}" -output "$stage/$name/libwhelk_record.a"
}

mkdir -p "$stage/headers"
cp "$root/whelk-core/bindings/include/whelk_coreFFI.h" \
  "$root/whelk-record/bindings/include/whelk_recordFFI.h" \
  "$root/whelk-record/bindings/include/module.modulemap" "$stage/headers/"

rm -rf "$framework"
mkdir -p "$out"
if [ "$profile" = release ]; then
  slice macos aarch64-apple-darwin x86_64-apple-darwin
  slice ios aarch64-apple-ios
  slice simulator aarch64-apple-ios-sim x86_64-apple-ios
  xcodebuild -create-xcframework \
    -library "$stage/macos/libwhelk_record.a" -headers "$stage/headers" \
    -library "$stage/ios/libwhelk_record.a" -headers "$stage/headers" \
    -library "$stage/simulator/libwhelk_record.a" -headers "$stage/headers" \
    -output "$framework" >/dev/null
else
  slice macos aarch64-apple-darwin
  slice simulator aarch64-apple-ios-sim x86_64-apple-ios
  xcodebuild -create-xcframework \
    -library "$stage/macos/libwhelk_record.a" -headers "$stage/headers" \
    -library "$stage/simulator/libwhelk_record.a" -headers "$stage/headers" \
    -output "$framework" >/dev/null
fi
echo "$fingerprint" >"$stamp"
echo "built $framework ($profile)."
