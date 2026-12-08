#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-line-tables-only}"

# A shared compilation cache, when it is installed, so a warm run recompiles
# almost nothing. Absent, the build is still correct, only colder.
if [ -z "${RUSTC_WRAPPER:-}" ] && command -v sccache >/dev/null 2>&1; then
  export RUSTC_WRAPPER=sccache
fi

# sccache cannot cache incremental compilation. sccache 0.19 refuses to run
# while CARGO_INCREMENTAL is set, so leave it unset when sccache is the wrapper;
# sccache gives the cross-run reuse in its place. With no sccache, the one-pass
# build below reuses incremental artifacts across runs, which is the point.
case "${RUSTC_WRAPPER:-}" in
  *sccache*)
    unset CARGO_INCREMENTAL
    # sccache fixes its cap when the server starts. The 10 GiB default is the
    # size of one full Apple multi-target build, so a later run finds the cache
    # already evicted and recompiles vendored OpenSSL from C: the 0.08% hit rate
    # of WHK-1943. Raise the cap, and restart a server that still holds the old
    # one. The on-disk cache survives the restart.
    export SCCACHE_CACHE_SIZE="${SCCACHE_CACHE_SIZE:-32G}"
    cap="$(sccache --show-stats 2>/dev/null | awk '/Max cache size/ {print $(NF-1)}')"
    case "$cap" in
      [0-9]*) [ "$cap" -ge 32 ] 2>/dev/null || sccache --stop-server >/dev/null 2>&1 || true ;;
    esac
    ;;
  *) export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-1}" ;;
esac

# Link the Linux build with mold when it is installed (the rust CI image has
# it). Linking is a large share of an incremental build, and mold is several
# times faster than the default. This stays in this script, scoped to the host
# Linux target, so a lane whose image lacks mold (android, for one) is never
# told to use it (WHK-1821).
if command -v mold >/dev/null 2>&1; then
  export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="${CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS:-} -C link-arg=-fuse-ld=mold"
fi

# Link the macOS host build with lld when it is installed, for the same reason as
# mold on Linux: linking is a large share of an incremental build. Scoped to the
# two darwin host targets and gated on ld64.lld, so a Mac without it uses the
# default linker (WHK-1944).
if [ "$(uname)" = Darwin ] && command -v ld64.lld >/dev/null 2>&1; then
  export CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS="${CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS:-} -C link-arg=-fuse-ld=lld"
  export CARGO_TARGET_X86_64_APPLE_DARWIN_RUSTFLAGS="${CARGO_TARGET_X86_64_APPLE_DARWIN_RUSTFLAGS:-} -C link-arg=-fuse-ld=lld"
fi

cargo fmt --all --check

if [ "$(uname)" = Darwin ] && ! /usr/bin/sandbox-exec -p '(version 1)(allow default)' /usr/bin/true 2>/dev/null; then
  echo "note: this process already runs in Seatbelt, and macOS refuses a sandbox inside a sandbox."
  echo "      The tests that start Seatbelt return early here. CI and a plain Mac run them."
else
  export WHELK_SANDBOX_REQUIRED=1
fi

# whelk-linux needs GTK, so the linux-client lane builds it; exclude it here.
# One clippy pass and one nextest run over the whole workspace replace the old
# per-crate serial loop: cargo and nextest parallelize across crates and test
# binaries, which is the speed-up (WHK-1821).
#
# A local precheck sets WHELK_RUST_SELECTION to the crates the diff can break
# (changed-rust-crates.py), so a leaf change builds and tests only those. The
# rust job of a pull request sets it from WHELK_CI_CHANGED_PATHS. A push to main
# sets nothing, so it runs the whole workspace and keeps full coverage (WHK-1928).
selection=(--workspace --exclude whelk-linux)
if [ -n "${WHELK_RUST_SELECTION:-}" ]; then
  read -ra selection <<<"$WHELK_RUST_SELECTION"
  echo "note: scoped to the changed crates: ${selection[*]}"
fi

is_full() { [ -z "${WHELK_RUST_SELECTION:-}" ] || [[ "$WHELK_RUST_SELECTION" == *"--workspace"* ]]; }
has_crate() { [[ " ${WHELK_RUST_SELECTION:-} " == *" $1 "* ]]; }

echo "==> clippy (workspace)"
cargo clippy --locked "${selection[@]}" --all-targets -- -D warnings

# nextest runs the test binaries in parallel, which is the speed-up. It does
# not run doctests, so run those on their own after. A machine without nextest
# falls back to `cargo test` (which includes doctests), one workspace pass, and
# a note that says how to get the fast path.
if cargo nextest --version >/dev/null 2>&1; then
  use_nextest=1
else
  use_nextest=0
  echo "note: cargo-nextest is not installed, so the tests run with the slower"
  echo "      cargo test. Install it for the fast path: cargo install cargo-nextest"
fi

run_tests() {
  # args: the cargo selection, for example --workspace --exclude whelk-linux.
  if [ "$use_nextest" = 1 ]; then
    env -u HTTPS_PROXY -u HTTP_PROXY -u https_proxy -u http_proxy -u ALL_PROXY -u all_proxy \
      cargo nextest run --locked "$@"
    env -u HTTPS_PROXY -u HTTP_PROXY -u https_proxy -u http_proxy -u ALL_PROXY -u all_proxy \
      cargo test --locked "$@" --doc
  else
    env -u HTTPS_PROXY -u HTTP_PROXY -u https_proxy -u http_proxy -u ALL_PROXY -u all_proxy \
      cargo test --locked "$@"
  fi
}

echo "==> tests (workspace)"
run_tests "${selection[@]}"

# whelk-speech ships a no-audio stub for the server-install CLI. The run above
# tests it with the default `audio` feature on, so test the stub too. A scoped
# run tests it only when whelk-speech is in the selection.
if is_full || has_crate whelk-speech; then
  echo "==> whelk-speech (no default features: the no-audio stub)"
  cargo clippy --locked -p whelk-speech --no-default-features --all-targets -- -D warnings
  run_tests -p whelk-speech --no-default-features
else
  echo "==> whelk-speech stub skipped (not in the scoped selection)"
fi

# A change under xtask/ maps to no workspace crate, so the selection is the full
# workspace; a scoped run never touches xtask and skips its pass.
if is_full; then
  echo "==> xtask"
  cargo fmt --manifest-path xtask/Cargo.toml --check
  cargo clippy --locked --manifest-path xtask/Cargo.toml --all-targets -- -D warnings
else
  echo "==> xtask skipped (not in the scoped selection)"
fi
