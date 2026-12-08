#!/bin/bash
set -euo pipefail

if [ "${WHELK_BUNDLE_TERMINAL_CLIENT:-NO}" != "YES" ]; then
  exit 0
fi

if [ "${PLATFORM_NAME:-macosx}" != "macosx" ]; then
  echo "error: WHELK_BUNDLE_TERMINAL_CLIENT=YES on ${PLATFORM_NAME:-}, which has no terminal." >&2
  echo "       Pass it to the macOS Developer ID archive only." >&2
  exit 1
fi

export PATH="$HOME/.cargo/bin:$PATH"

if ! command -v cargo >/dev/null 2>&1 || ! command -v rustup >/dev/null 2>&1; then
  echo "error: bundling the terminal client needs the Rust toolchain (cargo + rustup) on PATH." >&2
  echo "       Install it from https://rustup.rs, then re-build." >&2
  exit 1
fi

CLI_DIR="$SRCROOT/whelk-cli"

builds=()
for arch in ${ARCHS:-arm64}; do
  case "$arch" in
    arm64) triple=aarch64-apple-darwin ;;
    x86_64) triple=x86_64-apple-darwin ;;
    *)
      echo "error: build-whelk-tui.sh: unsupported ARCH=$arch" >&2
      exit 1
      ;;
  esac
  rustup target add "$triple" >/dev/null 2>&1 || true
  echo "note: building the terminal client ($triple, release)"
  ( cd "$CLI_DIR" && env -u MACOSX_DEPLOYMENT_TARGET cargo build --release --locked --target "$triple" )
  builds+=("${CARGO_TARGET_DIR:-$SRCROOT/target}/$triple/release/whelk")
done

HELPERS="$TARGET_BUILD_DIR/$CONTENTS_FOLDER_PATH/Helpers"
mkdir -p "$HELPERS"
lipo -create "${builds[@]}" -output "$HELPERS/whelk"
lipo -info "$HELPERS/whelk"

if [ "${CODE_SIGNING_ALLOWED:-NO}" != "YES" ] || [ -z "${EXPANDED_CODE_SIGN_IDENTITY:-}" ]; then
  echo "note: the terminal client is unsigned, because this build signs nothing."
  exit 0
fi

flags=(--force --timestamp)
if [ "${ENABLE_HARDENED_RUNTIME:-NO}" = "YES" ]; then
  flags+=(--options=runtime)
fi
codesign "${flags[@]}" --sign "$EXPANDED_CODE_SIGN_IDENTITY" "$HELPERS/whelk"
codesign --verify --strict --verbose=2 "$HELPERS/whelk"
