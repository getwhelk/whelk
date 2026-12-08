#!/usr/bin/env bash
set -euo pipefail

READELF="${READELF:-readelf}"

usage() {
    echo "usage: check-glibc-floor.sh <readme> <binary>..." >&2
    echo "       check-glibc-floor.sh --self-test" >&2
}

floor_in() {
    sed -n 's/.*needs glibc \([0-9.]*\) or newer.*/\1/p' "$1" | head -1
}

newest_glibc_of() {
    "$READELF" -W --dyn-syms "$1" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1
}

check() {
    local readme="$1"
    shift
    local floor
    floor="$(floor_in "$readme")"
    [ -n "$floor" ] || {
        echo "::error::$readme names no glibc floor. Write \"needs glibc X.Y or newer\" in it, so the binaries have a floor to meet." >&2
        return 1
    }
    for bin in "$@"; do
        local need
        need="$(newest_glibc_of "$bin")"
        [ -n "$need" ] || {
            echo "::error::$bin carries no GLIBC symbol version, so it is not a glibc binary. Check the build output." >&2
            return 1
        }
        [ "$(printf '%s\n%s\n' "$floor" "$need" | sort -V | tail -1)" = "$floor" ] || {
            echo "::error::$bin needs glibc $need, and $readme says $floor. Change the README and the build together." >&2
            return 1
        }
    done
    echo "check-glibc-floor: every binary needs glibc $floor or older."
}

self_test() {
    local work failures=0
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' RETURN
    printf '#!/bin/sh\ncat "$3"\n' > "$work/readelf"
    chmod +x "$work/readelf"
    printf 'The Linux binary needs glibc 2.34 or newer.\n' > "$work/README.md"
    printf 'No floor here.\n' > "$work/none.md"
    printf 'x GLIBC_2.17\nx GLIBC_2.35\n' > "$work/newer"
    printf 'x GLIBC_2.34\nx GLIBC_2.17\n' > "$work/equal"
    printf 'x GLIBC_2.2.5\nx GLIBC_2.28\n' > "$work/older"
    expect() {
        local want="$1" label="$2"
        shift 2
        if READELF="$work/readelf" check "$@" >/dev/null 2>&1; then got=pass; else got=fail; fi
        if [ "$got" = "$want" ]; then
            echo "  ok   $label"
        else
            echo "  FAIL $label: expected $want, got $got"
            failures=$((failures + 1))
        fi
    }
    expect fail "a binary that needs a newer glibc fails" "$work/README.md" "$work/older" "$work/newer"
    expect pass "a binary that needs the floor passes" "$work/README.md" "$work/equal"
    expect pass "a binary that needs an older glibc passes" "$work/README.md" "$work/older"
    expect fail "a README with no floor fails" "$work/none.md" "$work/older"
    expect fail "a binary with no glibc symbol fails" "$work/README.md" "$work/none.md"
    [ "$(floor_in "$(dirname "$0")/../whelk-server/README.md")" != "" ] && echo "  ok   whelk-server/README.md names a floor" || {
        echo "  FAIL whelk-server/README.md names no floor"
        failures=$((failures + 1))
    }
    [ "$failures" -eq 0 ] || { echo "check-glibc-floor self-test: $failures failed"; return 1; }
    echo "check-glibc-floor self-test clean"
}

case "${1:-}" in
    --self-test) self_test ;;
    "" | -h | --help) usage; exit 2 ;;
    *)
        [ "$#" -ge 2 ] || { usage; exit 2; }
        check "$@"
        ;;
esac
