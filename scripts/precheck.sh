#!/bin/bash
# Each lane below carries a `# lane: <job>` comment. The job is a check job of
# .github/workflows/ci.yml, and ci/paths.toml selects it from the diff here and
# in CI. This is the local gate.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2

# Git runs a hook with GIT_DIR (and sometimes GIT_WORK_TREE and GIT_INDEX_FILE)
# in its environment. From the main checkout GIT_DIR is the relative `.git`,
# which a self-test's `cd $(mktemp -d) && git init` resolves harmlessly against
# its own directory. From a linked worktree it is absolute, and then that
# `git init` is a no-op and every commit the self-test makes lands in the
# worktree that ran the hook — moving the branch being pushed. This script
# names the repository it works on by path and needs none of these.
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX

BASE=""
WITH_SIMULATOR=-1
FORCE_ALL=0
truthy() { case "${1:-}" in 1|true|TRUE|yes|YES) return 0 ;; *) return 1 ;; esac; }
WITH_HYGIENE=1
truthy "${PRECHECK_SKIP_HYGIENE:-}" && WITH_HYGIENE=0
# By default the local run checks the branch shape, the gates, Swift formatting
# and Rust format and clippy for the touched crates. The pull request checks run
# every build and test job. `--lanes` runs those jobs here as well, `--full` adds
# the whole iOS suite, and `--all` runs every job.
LANES=0
truthy "${PRECHECK_LANES:-}" && LANES=1
SMOKE=1
truthy "${PRECHECK_FULL:-}" && { SMOKE=0; LANES=1; }
while [ $# -gt 0 ]; do
  case "$1" in
    --all) FORCE_ALL=1; SMOKE=0; LANES=1 ;;
    --full) SMOKE=0; LANES=1 ;;
    --lanes) LANES=1 ;;
    --with-simulator) WITH_SIMULATOR=1 ;;
    --no-simulator) WITH_SIMULATOR=0 ;;
    --no-hygiene) WITH_HYGIENE=0 ;;
    --base) shift; BASE="${1:-}" ;;
    -h|--help) sed -n '1,36p' "$0"; exit 0 ;;
    *) echo "precheck: unknown argument '$1'. Try --help." >&2; exit 2 ;;
  esac
  shift
done

if [ -z "$BASE" ]; then
  BASE=$(git merge-base HEAD origin/main 2>/dev/null || echo "")
fi
if [ "$FORCE_ALL" = 1 ] || [ -z "$BASE" ]; then
  CHANGED="ALL"
else
  CHANGED=$(
    { git diff --name-only "$BASE" HEAD
      git diff --name-only HEAD
      git diff --name-only --cached
      git ls-files --others --exclude-standard; } 2>/dev/null | sort -u
  )
  [ -z "$CHANGED" ] && CHANGED="ALL"
fi

DIFF="$CHANGED"
if [ "$CHANGED" != "ALL" ]; then
  CHANGED=$(grep -v '\.md$' <<<"$CHANGED" || true)
fi

matches() { [ "$CHANGED" = "ALL" ] && return 0; grep -qE "$1" <<<"$CHANGED"; }
selects() { [ "$DIFF" = "ALL" ] && return 0; python3 scripts/ci-changes.py --job "$1" <<<"$DIFF"; }

# WHK-1926: give every Rust lane one cargo environment, so the workspace builds
# once into the one target dir and later lanes and runs reuse it. Without this
# the lanes differ: test-rust-workspace.sh uses sccache, no incremental, and a
# line-tables dev profile, while the first-answer, Linux, libwhelk and
# gen-bindings lanes use plain cargo with incremental on and the full debug
# profile. The mismatched settings make cargo recompile the shared crates for
# each lane and for each run. sccache, when it is installed, also caches the
# no-default-features variants (Linux, the whelk-speech stub) across the lanes.
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-line-tables-only}"
if [ -z "${RUSTC_WRAPPER:-}" ] && command -v sccache >/dev/null 2>&1; then
  export RUSTC_WRAPPER=sccache
fi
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

FAILED=()
PASSED=()
SKIPPED=()

run() {
  local name="$1"; shift
  printf '\n\033[1m── %s\033[0m\n' "$name"
  if "$@"; then
    PASSED+=("$name")
  else
    FAILED+=("$name")
    printf '\033[31m✗ %s failed\033[0m\n' "$name"
  fi
}

logged() {
  local dir="$1"; shift
  local log
  log="$(mktemp -t precheck.XXXXXX)"
  ( cd "$dir" && "$@" ) >"$log" 2>&1
  local status=$?
  tail -4 "$log"
  [ $status -ne 0 ] && echo "precheck: full log at $log"
  return $status
}

xcodebuild_logged() {
  local label="$1"; shift
  local log
  log="$(mktemp -t "precheck-$label.XXXXXX")"
  "$@" >"$log" 2>&1
  local status=$?
  grep -E "Test run with|✘|error:|\*\* TEST|failed \(|XCTAssert" "$log" | tail -8
  [ $status -ne 0 ] && echo "precheck: full log at $log"
  return $status
}

app_tests_macos() {
  xcodegen generate >/dev/null 2>&1
  xcodebuild_logged whelktests \
    xcodebuild -project Whelk.xcodeproj -scheme WhelkTests -destination "platform=macOS" \
      -derivedDataPath build/DerivedData -clonedSourcePackagesDirPath .spm-packages \
      CODE_SIGN_IDENTITY="-" CODE_SIGN_STYLE=Manual CODE_SIGNING_ALLOWED=NO test
}

ui_test_only_args() {
  # The changed WhelkUITests classes as -only-testing args, one per changed
  # file (the class name is the file's basename). Empty when none changed or
  # when the diff is unknown, which the caller reads as "build, do not run".
  [ "$CHANGED" = "ALL" ] && return 0
  local f
  grep -E '^WhelkUITests/.*\.swift$' <<<"$CHANGED" 2>/dev/null | while read -r f; do
    printf ' -only-testing:WhelkUITests/%s' "$(basename "$f" .swift)"
  done
}

e2e_simulator() {
  (
    local sim
    sim="$(sh scripts/ios-sim-destination.sh)"
    local only="" will_run=1
    if [ "$SMOKE" = 1 ]; then
      only="$(ui_test_only_args)"
      if [ -z "$only" ]; then
        will_run=0
        echo "smoke: no WhelkUITests file changed, so the app and tests are built"
        echo "  but the suite is not run here. The nightly apple-ui lane runs the full iOS suite."
      else
        echo "smoke: running only the changed UI test class(es):$only"
      fi
    fi

    if [ "$will_run" = 1 ] && nc -z 127.0.0.1 41234 2>/dev/null; then
      running=$(curl -sf --max-time 5 http://127.0.0.1:41234/__fingerprint || true)
      expected=$(sh scripts/mock-server.sh fingerprint)
      serving=$(printf '%s' "$running" | sed -n 's/.*"sha256":"\([a-f0-9]*\)".*/\1/p')
      serving_delay=$(printf '%s' "$running" | sed -n 's/.*"delayMs":\([0-9]*\).*/\1/p')
      serving_pid=$(printf '%s' "$running" | sed -n 's/.*"pid":\([0-9]*\).*/\1/p')
      if [ "$serving" != "$expected" ] || [ "$serving_delay" != "5" ]; then
        echo "precheck: the server already on 41234 is not the one this run needs."
        if [ -z "$serving" ]; then
          echo "  It does not answer /__fingerprint, so it is not this tree's mock server."
        elif [ "$serving" != "$expected" ]; then
          echo "  It is a mock server built as ${serving:0:12}, and this tree builds ${expected:0:12}."
        else
          echo "  It is this tree's mock server, started with --delay ${serving_delay}ms."
          echo "  The suite needs 5ms; 25ms is the default and times these tests out under load."
        fi
        echo "  Reusing it would make this run's result mean nothing."
        if [ -n "$serving_pid" ]; then
          echo "  Stop it and run again:  kill $serving_pid"
        else
          echo "  Stop it and run again:  lsof -t -i :41234 | xargs kill"
        fi
        exit 1
      fi
    fi

    if [ "$will_run" = 1 ] && ! nc -z 127.0.0.1 41234 2>/dev/null; then
      trap 'sh scripts/mock-server.sh stop' EXIT
      sh scripts/mock-server.sh start || exit 1
    fi

    # The simulator stays warm across runs on its own: xcodebuild boots the
    # destination and never shuts it down, so the next run finds it booted
    # (WHK-1132). An explicit `simctl boot` by name was tried and removed: the
    # name can resolve to a different device instance than the one xcodebuild
    # selects, and the race wedged the run.

    if [ "$will_run" = 0 ]; then
      # Nothing to run: build every test so a compile break surfaces, then stop.
      xcodebuild_logged e2e \
        xcodebuild -project Whelk.xcodeproj -scheme Whelk \
          -destination "$sim" \
          -derivedDataPath build/DerivedData -clonedSourcePackagesDirPath .spm-packages \
          CODE_SIGN_IDENTITY="-" CODE_SIGN_STYLE=Manual CODE_SIGNING_ALLOWED=NO build-for-testing
      exit $?
    fi

    # `test` (build then run) rather than build-for-testing + test-without-building:
    # the two-step form breaks test isolation under `-only-testing` here, so a
    # test that passes on its own fails when run as part of the selected class.
    # `$only` narrows what runs; empty (a --full run) runs the whole suite.
    # shellcheck disable=SC2086
    xcodebuild_logged e2e \
      xcodebuild -project Whelk.xcodeproj -scheme Whelk \
        -destination "$sim" \
        -derivedDataPath build/DerivedData -clonedSourcePackagesDirPath .spm-packages \
        CODE_SIGN_IDENTITY="-" CODE_SIGN_STYLE=Manual CODE_SIGNING_ALLOWED=NO test $only
    exit $?
  )
}

rust_toolchain_matches_pin() {
  local pinned
  pinned=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
  if [ -z "$pinned" ]; then
    echo "  rust-toolchain.toml names no channel." >&2
    return 1
  fi
  local actual
  actual=$(rustc --version | awk '{print $2}')
  if [ "$actual" != "$pinned" ]; then
    echo "  rustc is $actual, but rust-toolchain.toml pins $pinned." >&2
    echo "  CI resolves the pin, so this lane would test a different compiler." >&2
    echo "  Usually a directory override: rustup override unset" >&2
    return 1
  fi
  return 0
}

rust_workspace() {
  rust_toolchain_matches_pin || return 1
  # Scope clippy and the tests to the crates the diff can break, so a leaf change
  # does not build and run the whole workspace (WHK-1928). The rust job of a pull
  # request scopes the same way; a push to main runs the full workspace.
  if [ "$CHANGED" != "ALL" ] && [ -n "$BASE" ]; then
    local sel
    sel=$(python3 scripts/changed-rust-crates.py "$BASE" 2>/dev/null) || sel=""
    if [ -n "$sel" ] && [ "$sel" != "--workspace --exclude whelk-linux" ]; then
      export WHELK_RUST_SELECTION="$sel"
    fi
  fi
  ./scripts/test-rust-workspace.sh \
    && python3 scripts/build-shipped-crates.py --self-test \
    && python3 scripts/build-shipped-crates.py --check
}

first_answer() {
  cargo build --quiet --locked -p whelk-server -p whelk-cli || return 1
  local target="${CARGO_TARGET_DIR:-$PWD/target}/debug"
  python3 scripts/time-first-answer.py --server "$target/whelk-server" --whelk "$target/whelk"
}

libwhelk_bindings() {
  cargo build --manifest-path libwhelk/Cargo.toml --quiet || return 1
  local suffix=so
  [ "$(uname)" = Darwin ] && suffix=dylib
  export WHELK_LIBRARY="${CARGO_TARGET_DIR:-$PWD/target}/debug/libwhelk.$suffix"
  python3 libwhelk/python/tests/test_whelk.py || return 1
  python3 libwhelk/python/tests/test_partner.py || return 1
  bun test libwhelk/js || return 1
  (cd libwhelk/node && npm install --silent && npm test --silent)
}

linux_client() {
  rust_toolchain_matches_pin || return 1
  if ! command -v pkg-config >/dev/null 2>&1 || ! pkg-config --exists gtk4 libadwaita-1; then
    printf '  – Linux client — needs GTK4 and libadwaita; CI installs them\n'
    printf '    (brew install gtk4 libadwaita pkgconf, or apt install libgtk-4-dev libadwaita-1-dev)\n'
    return 0
  fi
  if ! pkg-config --exists webkitgtk-6.0; then
    printf '  – artifacts — needs WebKitGTK 6.0, which has no macOS build; CI compiles it\n'
    printf '    (apt install libwebkitgtk-6.0-dev, on Linux). The rest of the crate runs.\n'
    linux_crate --no-default-features
    return $?
  fi
  linux_crate
}

linux_crate() {
  ( cd linux \
      && cargo test --quiet "$@" \
      && cargo fmt --check \
      && cargo clippy --all-targets --quiet "$@" -- -D warnings )
}



# The hygiene checks below carry no `# lane:` filter: they read local git state
# and run on every push, not on a slice of the diff.
HYGIENE_ESCAPE="PRECHECK_SKIP_HYGIENE=1 git push"

hygiene_no_merge_commits() {
  local n
  n=$(git rev-list --count --merges "origin/main..HEAD" 2>/dev/null || echo 0)
  [ "$n" = 0 ] && return 0
  echo "  $n merge commit(s) between origin/main and HEAD."
  git log --merges --format='    %h %s' origin/main..HEAD 2>/dev/null | head -5
  echo "  Main requires linear history, so these forfeit rebase-merge."
  echo "  Fix: git rebase origin/main   (never git merge main into a branch)"
  return 1
}

hygiene_not_stacked() {
  local ref found=0 head_ref head_sha mine shared
  head_ref=$(git symbolic-ref --short HEAD 2>/dev/null || echo "")
  head_sha=$(git rev-parse HEAD 2>/dev/null)
  mine="$(mktemp -t precheck-mine.XXXXXX)"
  git rev-list "origin/main..HEAD" 2>/dev/null >"$mine"
  if [ ! -s "$mine" ]; then rm -f "$mine"; return 0; fi

  while read -r ref; do
    case "$ref" in
      origin|origin/main|"origin/$head_ref") continue ;;
    esac
    [ "$(git rev-parse "$ref" 2>/dev/null)" = "$head_sha" ] && continue
    git merge-base --is-ancestor "$ref" origin/main 2>/dev/null && continue

    if git merge-base --is-ancestor "$ref" HEAD 2>/dev/null; then
      echo "  $ref is contained in this branch and is not in main."
      found=1
      continue
    fi

    shared=$(git rev-list "origin/main..$ref" 2>/dev/null | grep -c -x -F -f "$mine")
    [ "${shared:-0}" -gt 0 ] \
      && echo "  note: $shared unmerged commit(s) are shared with $ref."
  done < <(git for-each-ref --format='%(refname:short)' refs/remotes/origin 2>/dev/null)

  rm -f "$mine"
  [ "$found" = 0 ] && return 0
  echo "  A branch built on an unmerged branch cannot land on its own."
  echo "  Fix: land the lower branch first, then rebase this one onto main."
  echo "       If it cannot be split, make it one pull request."
  return 1
}

hygiene() {
  local ok=0 check
  for check in \
    hygiene_no_merge_commits \
    hygiene_not_stacked
  do
    printf '  %s\n' "${check#hygiene_}"
    "$check" || ok=1
  done
  return $ok
}

hygiene_skip_reason() {
  [ "$WITH_HYGIENE" = 1 ] || { echo "--no-hygiene was passed"; return 0; }
  git rev-parse --verify origin/main >/dev/null 2>&1 \
    || { echo "no origin/main to compare against"; return 0; }
  [ "$(git symbolic-ref --short HEAD 2>/dev/null)" != "main" ] \
    || { echo "on main"; return 0; }
  return 1
}

if reason=$(hygiene_skip_reason); then
  SKIPPED+=("branch shape — $reason")
else
  run "branch shape" hygiene
fi

run "gates" bash scripts/gates.sh
matches '^\.github/' && run "workflows (actionlint)" logged . bash scripts/actionlint.sh

RUST_PATHS='^(Cargo\.toml|Cargo\.lock|\.cargo/config\.toml|rust-toolchain\.toml|eval-harness/|libwhelk/|libwhelk-example/|linux/|whelk-acp/|whelk-cli/|whelk-connectors/|whelk-core/|whelk-egress/|whelk-perimeter/|whelk-server/|whelk-server-client/|whelk-record/|whelk-sandbox/|whelk-speech/|whelk-sync-fold/|whelk-tools/|whelk-tui/)'
APPLE_PATHS='^(Whelk/|WhelkKit/|WhelkSSH/|WhelkShareExtension/|WhelkWidgets/|WhelkTunnel/|WhelkTests/|WhelkUITests/)'

touched_crates() {
  local dir name
  if [ "$CHANGED" = "ALL" ]; then
    echo "--workspace --exclude whelk-linux"
    return
  fi
  for dir in $(cut -d/ -f1 <<<"$CHANGED" | sort -u); do
    [ "$dir" = linux ] && continue
    [ "$dir" = xtask ] && continue
    [ -f "$dir/Cargo.toml" ] || continue
    grep -q '^\[workspace\]' "$dir/Cargo.toml" && continue
    name=$(sed -n 's/^name *= *"\(.*\)"/\1/p' "$dir/Cargo.toml" | head -1)
    [ -n "$name" ] && printf -- '-p %s ' "$name"
  done
}

rust_fast() {
  cargo fmt --all --check || return 1
  if [ "$CHANGED" = "ALL" ] || grep -q '^xtask/' <<<"$CHANGED"; then
    cargo fmt --manifest-path xtask/Cargo.toml --check || return 1
    cargo clippy --locked --manifest-path xtask/Cargo.toml --all-targets -- -D warnings || return 1
  fi
  local crates
  crates=$(touched_crates)
  [ -z "$crates" ] && return 0
  # shellcheck disable=SC2086
  cargo clippy $crates --all-targets -- -D warnings
}

if [ "$LANES" = 0 ]; then
  matches "$RUST_PATHS" && run "Rust format and clippy" logged . rust_fast
  matches "$APPLE_PATHS" && run "Swift formatting" logged . python3 scripts/lint-swift-format.py
  SKIPPED+=("build and test jobs — the pull request checks run them; --lanes runs them here")
else


# lane: rust
selects rust \
  && run "Rust workspace" rust_workspace
# lane: linux-client
selects linux-client \
  && run "Linux client" linux_client
# lane: libwhelk-bindings
selects libwhelk-bindings && run "libwhelk bindings (Python, JS, Node)" libwhelk_bindings

BINDING_FILES=(
  whelk-core/bindings/whelk_core.swift
  whelk-core/bindings/include/whelk_coreFFI.h
  whelk-record/bindings/whelk_record.swift
  whelk-record/bindings/include/whelk_recordFFI.h
  android/core/src/main/kotlin/uniffi/whelk_core/whelk_core.kt
  android/core/src/main/kotlin/uniffi/whelk_record/whelk_record.kt
)

restore_bindings() {
  local backup="$1" file
  [ -d "$backup" ] || return 0
  for file in "${BINDING_FILES[@]}"; do
    [ -f "$backup/$file" ] && cp -p "$backup/$file" "$file"
  done
  rm -rf "$backup"
}

bindings_current() {
  (
    local backup status=0 file
    backup="$(mktemp -d -t precheck-bindings.XXXXXX)"
    trap 'restore_bindings "$backup"' EXIT

    for file in "${BINDING_FILES[@]}"; do
      mkdir -p "$backup/$(dirname "$file")"
      cp -p "$file" "$backup/$file" || exit 1
    done

    if ! ./scripts/gen-bindings.sh >/dev/null 2>&1; then
      echo "precheck: gen-bindings.sh failed, so staleness could not be checked"
      status=1
    else
      for file in "${BINDING_FILES[@]}"; do
        if ! cmp -s "$file" "$backup/$file"; then
          echo "precheck: $file is stale. Run scripts/gen-bindings.sh and commit the result."
          status=1
        fi
      done
    fi
    exit $status
  )
}
# lane: bindings-fresh
selects bindings-fresh \
  && run "bindings are current" bindings_current

# lane: apple
selects apple \
  && run "whelk-record xcframework" logged . scripts/build-whelk-core-xcframework.sh debug

# lane: apple
selects apple \
  && run "Swift formatting" logged . python3 scripts/lint-swift-format.py

# lane: swift-kit
selects swift-kit && run "WhelkKit tests" logged WhelkKit swift test

# lane: swift-ssh
selects swift-ssh && run "WhelkSSH tests" logged WhelkSSH swift test

# lane: apple
selects apple && {
  run "app tests (macOS, app-hosted)" app_tests_macos
}

# lane: apple-ui
selects apple-ui && {
  if [ "$WITH_SIMULATOR" != 0 ]; then
    run "end-to-end (iOS simulator)" e2e_simulator
  else
    SKIPPED+=("end-to-end (iOS simulator) — --no-simulator was passed")
  fi
}

android_lane() {
  # No --rerun-tasks: Gradle's configured build cache (org.gradle.caching=true,
  # parallel=true in android/gradle.properties) then skips the up-to-date tasks,
  # so a warm run is minutes faster. The android job re-runs on a clean runner,
  # so a local cache cannot hide a real break from the gate (WHK-1926).
  ( cd android \
      && ./gradlew --quiet \
           ktlintCheck \
           :core:testDebugUnitTest \
           :app:testFossDebugUnitTest \
           :core:assembleDebugAndroidTest \
           :app:assembleFossDebugAndroidTest \
           :core:lintDebug \
           :app:lintFossDebug \
           :app:assembleFossDebug \
           :app:assemblePlayDebug )
}

android_promises() {
  sh scripts/android-promises.sh
}

# lane: android
{ selects android || selects android-lint; } \
  && {
    run "Android build + tests + ktlint + lint" logged . android_lane
    SKIPPED+=("Android instrumented tests — needs an emulator; the android-instrumented workflow runs them")
  }
# lane: android-promises
selects android-promises && run "Android promises (no Google on the foss classpath)" android_promises

# lane: eval
selects eval && run "eval harness" logged eval bun test
# lane: relay
selects relay && run "relay" logged . sh relay/ci.sh
# lane: account
selects account && run "account service" logged . sh account/ci.sh
# lane: demo
selects demo \
  && run "demo endpoint" logged . sh demo/ci.sh
# lane: mocks
selects mocks \
  && run "mock contract" logged . sh mock-server-api/ci.sh
# lane: first-answer
selects first-answer \
  && run "five minutes to a working agent" first_answer
# lane: downloads
selects downloads && run "downloads Worker" logged . sh downloads/ci.sh
# lane: rust-record-macos
selects rust-record-macos && [ "$(uname)" = Darwin ] \
  && run "whelk-record on macOS" logged whelk-record sh -c 'cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test'
# lane: rust-sandbox-macos
selects rust-sandbox-macos && [ "$(uname)" = Darwin ] \
  && run "whelk-sandbox on macOS" logged whelk-sandbox sh -c 'cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test'
# lane: macos-egress-confinement
selects macos-egress-confinement && [ -n "${WHELK_SERVER_MACOS_IMAGE:-}" ] \
  && run "macOS egress confinement" logged . cargo test -p whelk-server --lib \
       vm_sandbox::tests::a_confined_run_cannot_reach_an_off_allowlist_host -- --ignored --exact --nocapture

fi

printf '\n\033[1m════ precheck ════\033[0m\n'
for p in "${PASSED[@]:-}"; do [ -n "$p" ] && printf '\033[32m  ✓ %s\033[0m\n' "$p"; done
for s in "${SKIPPED[@]:-}"; do [ -n "$s" ] && printf '\033[33m  – %s\033[0m\n' "$s"; done
for f in "${FAILED[@]:-}"; do [ -n "$f" ] && printf '\033[31m  ✗ %s\033[0m\n' "$f"; done

if [ "${#FAILED[@]}" -gt 0 ]; then
  printf '\n\033[31mprecheck failed. CI will fail the same way; fix it here instead.\033[0m\n'
  exit 1
fi
printf '\n\033[32mprecheck clean for this diff.\033[0m\n'
