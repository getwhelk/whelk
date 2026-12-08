#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "$0")/.."

SELF_TESTS=(
  "r2-retry.sh --self-test"
  "release-skip.sh --self-test"
  "notarize.sh --self-test"
  "render-wrangler.py --self-test"
  "play-signing-cert.sh --self-test"
  "ci-timing.py --self-test"
  "publish-to-r2.sh --self-test"
  "publish-cask.sh --self-test"
  "publish-server.sh --self-test"
  "staged-artifacts.sh --self-test"
  "build-egress-sidecar-image.sh --self-test"
  "prune-ghcr-untagged.sh --self-test"
  "push-oci-to-r2.sh --self-test"
  "check-glibc-floor.sh --self-test"
  "check-android-core-build.py --self-test"
  "build-llama-server.sh --self-test"
  "start-appimage.sh --self-test"
  "xcresult-failures.py --self-test"
  "ci-precheck-sync.py --self-test"
  "ci-changes.py --self-test"
  "release-plan.py --self-test"
  "train.py --self-test"
  "preflight.py --self-test"
  "testflight-compliance.py --self-test"
  "discord-release-note.py --self-test"
  "play-release-notes.py --self-test"
  "play-production.py --self-test"
  "app-store.py --self-test"
  "require-changelog-entry.py --self-test"
  "x-release-post.py --self-test"
  "notify_discord.py --self-test"
  "release_notes.py --self-test"
  "time-first-answer.py --self-test"
  "play-upload.sh --self-test"
  "release-lines.py --self-test"
  "target-changed.py --self-test"
  "changed-rust-crates.py --self-test"
  "render-cask.py --self-test"
  "package-linux.sh --self-test"
  "build-appimage-libs.sh --self-test"
  "appimage-packages.py --self-test"
  "channel-pointer.py --self-test"
  "publish-libwhelk.py --self-test"
  "fast-forward-branch.sh --self-test"
  "note-production-gap.sh --self-test"
  "../site/install.sh --self-test"
)

ok=0
manifest=xtask/Cargo.toml
if [ -n "${CACHE_DIR:-}" ]; then
  export CARGO_TARGET_DIR="$CACHE_DIR/xtask-target"
  export CARGO_HOME="$CACHE_DIR/cargo-home"
fi
target="${CARGO_TARGET_DIR:-xtask/target}"
case "$target" in /*) ;; *) target="$PWD/$target" ;; esac

source_key() {
  {
    cat "$manifest" xtask/Cargo.lock rust-toolchain.toml
    find xtask/src -type f | LC_ALL=C sort | while read -r file; do
      printf '%s\n' "$file"
      cat "$file"
    done
  } | python3 -c 'import hashlib, sys; print(hashlib.sha256(sys.stdin.buffer.read()).hexdigest()[:20])'
}

build_into() {
  local store="$1" log="$2" tests
  cargo build -q --locked --all-targets --manifest-path "$manifest" >"$log" 2>&1 || return 1
  tests="$(cargo test -q --locked --no-run --message-format=json --manifest-path "$manifest" 2>>"$log" \
    | python3 -c 'import json, sys
for line in sys.stdin:
    row = json.loads(line)
    if row.get("profile", {}).get("test") and row.get("executable"):
        print(row["executable"])')" || return 1
  [ -n "$tests" ] || { echo "cargo built no test binary for xtask." >>"$log"; return 1; }
  rm -rf "$target/xtask-builds"
  mkdir -p "$store"
  cp "$tests" "$store/tests"
  cp "$target/debug/xtask" "$store/xtask"
}

key="$(source_key)"
store="$target/xtask-builds/$key"
log="$(mktemp)"
if [ -x "$store/xtask" ] && [ -x "$store/tests" ]; then
  echo "  xtask unchanged since its last build ($key)"
elif ! build_into "$store" "$log"; then
  printf '\033[31m  xtask build\033[0m\n'
  tail -30 "$log"
  rm -f "$log"
  exit 1
fi
if (cd xtask && "$store/tests" -q) >"$log" 2>&1; then
  echo "  xtask self-tests ok"
else
  printf '\033[31m  xtask self-tests\033[0m\n'
  tail -30 "$log"
  ok=1
fi
rm -f "$log"

"$store/xtask" gates || ok=1

logs="$(mktemp -d)"
for index in "${!SELF_TESTS[@]}"; do
  invocation=${SELF_TESTS[$index]}
  script=${invocation%% *}
  args=${invocation#"$script"}
  case "$script" in
    *.sh) runner=(bash) ;;
    *) runner=(python3) ;;
  esac
  (
    # shellcheck disable=SC2086
    "${runner[@]}" "scripts/$script" $args </dev/null >"$logs/$index.out" 2>&1
    echo $? >"$logs/$index.status"
  ) &
done
wait
for index in "${!SELF_TESTS[@]}"; do
  invocation=${SELF_TESTS[$index]}
  if [ "$(cat "$logs/$index.status")" = 0 ]; then
    printf '  %s ok\n' "$invocation"
  else
    printf '\033[31m  %s\033[0m\n' "$invocation"
    tail -12 "$logs/$index.out"
    ok=1
  fi
done
rm -rf "$logs"
exit $ok
