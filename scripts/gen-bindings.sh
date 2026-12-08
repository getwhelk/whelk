#!/bin/bash
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

cargo build -p whelk-record --lib --locked
CARGO_OUT="${CARGO_TARGET_DIR:-$ROOT/target}"
LIB="$CARGO_OUT/debug/libwhelk_record.dylib"
[ -f "$LIB" ] || LIB="$CARGO_OUT/debug/libwhelk_record.so"

OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
bindgen() {
  cargo run --quiet -p whelk-core --features cli --bin uniffi-bindgen -- generate \
    --library "$LIB" --language "$1" --out-dir "$OUT/$1" --no-format
}
bindgen swift
bindgen kotlin

cp -f "$OUT/swift/whelk_core.swift" whelk-core/bindings/whelk_core.swift
cp -f "$OUT/swift/whelk_coreFFI.h" whelk-core/bindings/include/whelk_coreFFI.h
mkdir -p whelk-record/bindings/include
cp -f "$OUT/swift/whelk_record.swift" whelk-record/bindings/whelk_record.swift
cp -f "$OUT/swift/whelk_recordFFI.h" whelk-record/bindings/include/whelk_recordFFI.h

KOTLIN_OUT=android/core/src/main/kotlin/uniffi
for crate in whelk_core whelk_record; do
  mkdir -p "$KOTLIN_OUT/$crate"
  cp -f "$OUT/kotlin/uniffi/$crate/$crate.kt" "$KOTLIN_OUT/$crate/$crate.kt"
done

echo "regenerated the whelk-core and whelk-record bindings from one library: Swift + Kotlin"
echo "(whelk-record/bindings/include/module.modulemap is hand-maintained)"
