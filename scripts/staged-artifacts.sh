#!/usr/bin/env bash
set -euo pipefail

SUMS="SHA256SUMS"

usage() {
    echo "usage: staged-artifacts.sh keep <file>..." >&2
    echo "       staged-artifacts.sh staged <lane>" >&2
    echo "       staged-artifacts.sh needed <lane>" >&2
    echo "       staged-artifacts.sh --self-test" >&2
}

sha256_list() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$@"
    else
        shasum -a 256 "$@"
    fi
}

sha256_check() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum -c "$1"
    else
        shasum -a 256 -c "$1"
    fi
}

keep() {
    if [ -z "${ARTIFACTS_DIR:-}" ]; then
        echo "staged-artifacts: ARTIFACTS_DIR is not set, so this run keeps no outputs for a promotion."
        return 0
    fi
    [ "$#" -gt 0 ] || { usage; return 2; }
    local out="$ARTIFACTS_DIR/out" file name seen=" "
    for file in "$@"; do
        name="$(basename "$file")"
        if [ ! -f "$file" ]; then
            echo "staged-artifacts: $file is not a file, so it cannot be kept. Keep the file the publish step reads." >&2
            return 1
        fi
        if [ "$name" = "$SUMS" ]; then
            echo "staged-artifacts: $file has the name $SUMS, which the checksum list owns. Rename the file." >&2
            return 1
        fi
        case "$seen" in
            *" $name "*)
                echo "staged-artifacts: two files have the name $name, and the kept outputs hold one name once. Rename one of them." >&2
                return 1
                ;;
        esac
        seen="$seen$name "
    done
    mkdir -p "$out"
    local dest
    for file in "$@"; do
        dest="$out/$(basename "$file")"
        cp -p "$file" "$dest"
        # A cross-builder promotion tars this directory to move it. On macOS an
        # extended attribute on a kept file becomes an AppleDouble "._name"
        # member, and a truncated transfer of that member errored
        # release-server-macos (WHK-1876). The SHA-256 covers the content and
        # the mode keeps the executable bit, so the attributes are not part of
        # what a promotion needs. A Mach-O signature lives in the binary, not an
        # attribute, so this leaves a signed binary signed.
        if command -v xattr >/dev/null 2>&1; then
            xattr -c "$dest" 2>/dev/null || true
        fi
    done
    local names=()
    while IFS= read -r name; do
        names+=("$name")
    done < <(cd "$out" && find . -maxdepth 1 -type f ! -name "$SUMS" | sed 's|^\./||' | LC_ALL=C sort)
    (cd "$out" && sha256_list "${names[@]}" > "$SUMS")
    echo "staged-artifacts: kept ${#names[@]} files with their SHA-256 in $out/$SUMS."
}

staged() {
    local lane="${1:?usage: staged-artifacts.sh staged <lane>}"
    if [ -z "${WHELK_CI_INPUTS_FROM:-}" ] || [ -z "${ARTIFACTS_DIR:-}" ]; then
        return 0
    fi
    local dir="$ARTIFACTS_DIR/in/$lane"
    if [ ! -f "$dir/$SUMS" ]; then
        echo "staged-artifacts: group $WHELK_CI_INPUTS_FROM passed this lane at this commit, but $dir holds no $SUMS. This run builds the commit again." >&2
        return 0
    fi
    if [ ! -s "$dir/$SUMS" ]; then
        echo "staged-artifacts: $dir/$SUMS is empty, so no staged file can be verified. Run the lane at main again to keep its outputs, then promote." >&2
        return 1
    fi
    if grep -Evq '^[0-9a-f]{64}  [^/]+$' "$dir/$SUMS"; then
        echo "staged-artifacts: $dir/$SUMS has a line that is not a SHA-256 and a bare file name. Run the lane at main again to keep its outputs, then promote." >&2
        return 1
    fi
    local report
    if ! report="$(cd "$dir" && sha256_check "$SUMS" 2>&1)"; then
        echo "$report" >&2
        echo "staged-artifacts: a file that group $WHELK_CI_INPUTS_FROM kept does not match its SHA-256, so this run publishes nothing. Run the lane at main again to keep new outputs, then promote." >&2
        return 1
    fi
    echo "staged-artifacts: $(wc -l < "$dir/$SUMS" | tr -d ' ') files from group $WHELK_CI_INPUTS_FROM match their SHA-256." >&2
    printf '%s\n' "$dir"
}

needed() {
    local lane="${1:?usage: staged-artifacts.sh needed <lane>}"
    local dir="${ARTIFACTS_DIR:?ARTIFACTS_DIR is not set, so the outputs of a needed lane cannot be read}/in/$lane"
    if [ ! -s "$dir/$SUMS" ]; then
        echo "staged-artifacts: $dir holds no $SUMS, so the outputs of $lane did not reach this run. Run $lane and this lane at this commit again." >&2
        return 1
    fi
    if grep -Evq '^[0-9a-f]{64}  [^/]+$' "$dir/$SUMS"; then
        echo "staged-artifacts: $dir/$SUMS has a line that is not a SHA-256 and a bare file name. Run $lane and this lane at this commit again." >&2
        return 1
    fi
    local report
    if ! report="$(cd "$dir" && sha256_check "$SUMS" 2>&1)"; then
        echo "$report" >&2
        echo "staged-artifacts: a file that $lane kept does not match its SHA-256, so this run uses none of them. Run $lane and this lane at this commit again." >&2
        return 1
    fi
    echo "staged-artifacts: $(wc -l < "$dir/$SUMS" | tr -d ' ') files from $lane match their SHA-256." >&2
    printf '%s\n' "$dir"
}

self_test() {
    local work failures=0 status got
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' RETURN
    expect() {
        if [ "$2" = "$3" ]; then
            echo "  ok   $1"
        else
            echo "  FAIL $1: expected '$3', got '$2'"
            failures=$((failures + 1))
        fi
    }
    mkdir -p "$work/build/a" "$work/build/b" "$work/run"
    printf 'image' > "$work/build/a/Whelk.dmg"
    printf 'cask' > "$work/build/a/whelk.rb"
    printf 'other' > "$work/build/b/whelk.rb"
    status=0; (unset ARTIFACTS_DIR; keep "$work/build/a/Whelk.dmg") > /dev/null 2>&1 || status=$?
    expect "a run with no ARTIFACTS_DIR keeps nothing and passes" "$status" 0
    status=0; (ARTIFACTS_DIR="$work/run" keep "$work/build/a/whelk.rb" "$work/build/b/whelk.rb") > /dev/null 2>&1 || status=$?
    expect "two files with one name are refused" "$status" 1
    status=0; (ARTIFACTS_DIR="$work/run" keep "$work/build/a/gone") > /dev/null 2>&1 || status=$?
    expect "a missing file is refused" "$status" 1
    status=0; (ARTIFACTS_DIR="$work/run" keep "$work/build/a/Whelk.dmg" "$work/build/a/whelk.rb") > /dev/null 2>&1 || status=$?
    expect "two files are kept" "$status" 0
    expect "the checksum list names both files" "$(wc -l < "$work/run/out/$SUMS" | tr -d ' ')" 2
    mkdir -p "$work/run/in"
    cp -R "$work/run/out" "$work/run/in/release-x"
    got="$(ARTIFACTS_DIR="$work/run" staged release-x 2>/dev/null)"
    expect "no WHELK_CI_INPUTS_FROM stages nothing" "$got" ""
    got="$(ARTIFACTS_DIR="$work/run" WHELK_CI_INPUTS_FROM=g1 staged release-y 2>/dev/null)"
    expect "a lane with no staged outputs builds" "$got" ""
    got="$(ARTIFACTS_DIR="$work/run" WHELK_CI_INPUTS_FROM=g1 staged release-x 2>/dev/null)"
    expect "matching staged outputs name their directory" "$got" "$work/run/in/release-x"
    printf 'tampered' > "$work/run/in/release-x/whelk.rb"
    status=0; (ARTIFACTS_DIR="$work/run" WHELK_CI_INPUTS_FROM=g1 staged release-x) > /dev/null 2>&1 || status=$?
    expect "a changed staged file fails the run" "$status" 1
    cp "$work/build/a/whelk.rb" "$work/run/in/release-x/whelk.rb"
    rm "$work/run/in/release-x/Whelk.dmg"
    status=0; (ARTIFACTS_DIR="$work/run" WHELK_CI_INPUTS_FROM=g1 staged release-x) > /dev/null 2>&1 || status=$?
    expect "a missing staged file fails the run" "$status" 1
    cp "$work/build/a/Whelk.dmg" "$work/run/in/release-x/Whelk.dmg"
    mkdir -p "$work/run/in/release-x/sub"
    printf 'nested' > "$work/run/in/release-x/sub/x"
    (cd "$work/run/in/release-x" && sha256_list sub/x > "$SUMS")
    status=0; (ARTIFACTS_DIR="$work/run" WHELK_CI_INPUTS_FROM=g1 staged release-x) > /dev/null 2>&1 || status=$?
    expect "a checksum line with a path fails the run" "$status" 1
    : > "$work/run/in/release-x/$SUMS"
    status=0; (ARTIFACTS_DIR="$work/run" WHELK_CI_INPUTS_FROM=g1 staged release-x) > /dev/null 2>&1 || status=$?
    expect "an empty checksum list fails the run" "$status" 1
    mkdir -p "$work/need/in"
    status=0; (ARTIFACTS_DIR="$work/need" needed release-archive) > /dev/null 2>&1 || status=$?
    expect "a needed lane with no outputs fails the run" "$status" 1
    (ARTIFACTS_DIR="$work/need" keep "$work/build/a/Whelk.dmg") > /dev/null 2>&1
    cp -R "$work/need/out" "$work/need/in/release-archive"
    got="$(ARTIFACTS_DIR="$work/need" needed release-archive 2>/dev/null)"
    expect "a needed lane's matching outputs name their directory, with no WHELK_CI_INPUTS_FROM" "$got" "$work/need/in/release-archive"
    printf 'tampered' > "$work/need/in/release-archive/Whelk.dmg"
    status=0; (ARTIFACTS_DIR="$work/need" needed release-archive) > /dev/null 2>&1 || status=$?
    expect "a changed needed file fails the run" "$status" 1
    mkdir -p "$work/need/in/release-archive/sub"
    printf 'nested' > "$work/need/in/release-archive/sub/x"
    (cd "$work/need/in/release-archive" && sha256_list sub/x > "$SUMS")
    status=0; (ARTIFACTS_DIR="$work/need" needed release-archive) > /dev/null 2>&1 || status=$?
    expect "a needed checksum line with a path fails the run" "$status" 1
    [ "$failures" -eq 0 ] || { echo "staged-artifacts self-test: $failures failed"; return 1; }
    echo "staged-artifacts self-test clean"
}

case "${1:-}" in
    keep) shift; keep "$@" ;;
    staged) shift; staged "$@" ;;
    needed) shift; needed "$@" ;;
    --self-test) self_test ;;
    *) usage; exit 2 ;;
esac
