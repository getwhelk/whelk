#!/bin/bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
RECORD_DIR="$ROOT/whelk-record"

if ! command -v cargo >/dev/null 2>&1 || ! command -v rustup >/dev/null 2>&1; then
  echo "error: whelk-record needs the Rust toolchain (cargo + rustup) on PATH." >&2
  echo "       Install it from https://rustup.rs, then re-run." >&2
  exit 1
fi

if ! command -v cargo-ndk >/dev/null 2>&1; then
  echo "error: cargo-ndk is not installed." >&2
  echo "       Run: cargo install cargo-ndk" >&2
  exit 1
fi

# Cache the whelk-record compile with sccache when it is present. The android and
# android-lint lanes both build this .so; sccache is content-keyed and shares its
# cache through the mounted CACHE_DIR, so the Rust compile runs one time across
# them (WHK-1944).
if command -v sccache >/dev/null 2>&1 && [ -z "${RUSTC_WRAPPER:-}" ]; then
  export RUSTC_WRAPPER=sccache
  export CARGO_INCREMENTAL=0
fi

NDK="${ANDROID_NDK_HOME:-${NDK_HOME:-}}"
if [ -z "$NDK" ]; then
  SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
  NDK="$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1 || true)"
fi
if [ -z "$NDK" ] || [ ! -d "$NDK" ]; then
  echo "error: no Android NDK found." >&2
  echo "       Install one with: sdkmanager 'ndk;28.2.13676358'" >&2
  echo "       or set ANDROID_NDK_HOME to an existing NDK directory." >&2
  exit 1
fi
export ANDROID_NDK_HOME="$NDK"

PROFILE="${1:-debug}"
case "$PROFILE" in
  debug) PROFILE_FLAG="" ;;
  release) PROFILE_FLAG="--release" ;;
  *)
    echo "error: unknown profile '$PROFILE'. Use debug or release." >&2
    exit 1
    ;;
esac
JNI_DIR="$ROOT/android/core/build/jniLibs/$PROFILE"

# WHELK_ANDROID_ABIS overrides. Otherwise a release build ships all three ABIs,
# and a debug build targets one: the emulator's x86_64. A local or CI debug
# build runs on one device, so the other two ABIs are wasted time (WHK-1641).
if [ -n "${WHELK_ANDROID_ABIS:-}" ]; then
  # shellcheck disable=SC2206
  ABIS=(${WHELK_ANDROID_ABIS})
elif [ "$PROFILE" = "release" ]; then
  ABIS=(arm64-v8a armeabi-v7a x86_64)
else
  ABIS=(x86_64)
fi

abi_triple() {
  case "$1" in
    arm64-v8a) echo aarch64-linux-android ;;
    armeabi-v7a) echo armv7-linux-androideabi ;;
    x86_64) echo x86_64-linux-android ;;
    x86) echo i686-linux-android ;;
    *) echo "" ;;
  esac
}
for abi in "${ABIS[@]}"; do
  triple="$(abi_triple "$abi")"
  [ -n "$triple" ] && rustup target add "$triple" >/dev/null 2>&1 || true
done

# The .so is deterministic for a given source, so key a cache by the content of
# whelk-record, whelk-core and the lockfile. An unchanged core reuses the .so
# instead of recompiling (WHK-1641).
CACHE_ROOT="${WHELK_ANDROID_SO_CACHE:-$ROOT/android/core/build/so-cache}"
CORE_HASH="$(
  {
    find "$RECORD_DIR/src" "$ROOT/whelk-core/src" -type f -name '*.rs' -print0 \
      | LC_ALL=C sort -z | xargs -0 shasum -a 256
    shasum -a 256 "$ROOT/Cargo.lock" "$RECORD_DIR/Cargo.toml" "$ROOT/whelk-core/Cargo.toml"
  } | shasum -a 256 | cut -d' ' -f1
)"

rm -rf "$JNI_DIR"
mkdir -p "$JNI_DIR"
TO_BUILD=()
for abi in "${ABIS[@]}"; do
  cached="$CACHE_ROOT/$PROFILE/$abi/$CORE_HASH/libwhelk_record.so"
  if [ -f "$cached" ]; then
    mkdir -p "$JNI_DIR/$abi"
    cp "$cached" "$JNI_DIR/$abi/libwhelk_record.so"
    echo "note: $abi .so reused from cache ($CORE_HASH)"
  else
    TO_BUILD+=("$abi")
  fi
done

if [ ${#TO_BUILD[@]} -gt 0 ]; then
  TARGET_FLAGS=()
  for abi in "${TO_BUILD[@]}"; do TARGET_FLAGS+=(-t "$abi"); done
  echo "note: building whelk-record for ${TO_BUILD[*]} ($PROFILE) with NDK $(basename "$NDK")"
  (
    cd "$RECORD_DIR"
    cargo ndk "${TARGET_FLAGS[@]}" -o "$JNI_DIR" build --lib --locked $PROFILE_FLAG
  )
  find "$JNI_DIR" -name '*.so' ! -name 'libwhelk_record.so' -delete
  for abi in "${TO_BUILD[@]}"; do
    built="$JNI_DIR/$abi/libwhelk_record.so"
    if [ -f "$built" ]; then
      dest="$CACHE_ROOT/$PROFILE/$abi/$CORE_HASH"
      mkdir -p "$dest"
      cp "$built" "$dest/libwhelk_record.so"
    fi
  done
fi

echo "note: staged $(find "$JNI_DIR" -name 'libwhelk_record.so' | wc -l | tr -d ' ') ABIs in $JNI_DIR"
