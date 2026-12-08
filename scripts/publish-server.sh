#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "usage: publish-server.sh <server-linux|server-macos> <channel> <version> <dist-dir> <asset>..." >&2
    echo "       publish-server.sh --self-test" >&2
}

packaging_for() {
    case "$1" in
        server-linux) echo "install-systemd.sh whelk-server.service whelk-server-update.service whelk-server-update.timer server.env.example" ;;
        server-macos) echo "install-launchagent.sh com.whelk.server.plist server.env.example" ;;
        *) return 1 ;;
    esac
}

HERE="$(cd "$(dirname "$0")" && pwd)"

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

self_test() {
    local work failures=0
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' RETURN
    mkdir -p "$work/dist" "$work/packaging"
    printf '#!/bin/sh\necho "$*" >> "%s/calls"\n' "$work" > "$work/r2"
    chmod +x "$work/r2"
    for file in install-systemd.sh whelk-server.service whelk-server-update.service whelk-server-update.timer server.env.example; do
        echo "$file" > "$work/packaging/$file"
    done
    printf 'one' > "$work/dist/whelk-server-linux-x86_64"
    printf 'three' > "$work/dist/whelk-server-linux-aarch64"
    run() {
        (PUBLISH_SERVER_R2="$work/r2" PUBLISH_SERVER_PACKAGING="$work/packaging" PUBLISH_SERVER_EXISTING="$work/none-{kind}.json" \
            "$HERE/publish-server.sh" "$@") > "$work/out" 2>&1
    }
    expect() {
        if [ "$2" = "$3" ]; then
            echo "  ok   $1"
        else
            echo "  FAIL $1: expected '$3', got '$2'"
            failures=$((failures + 1))
        fi
    }
    status=0; run server-windows nightly 2026.10.0-1400 "$work/dist" whelk-server-linux-x86_64 || status=$?
    expect "an unknown kind exits 2" "$status" 2
    rm -f "$work/calls"
    status=0; run server-linux nightly 2026.10.0-1400 "$work/dist" whelk-server-linux-x86_64 whelk-server-linux-gone || status=$?
    expect "a missing asset exits 1" "$status" 1
    expect "a missing asset uploads nothing" "$([ -e "$work/calls" ] && wc -l < "$work/calls" | tr -d ' ' || echo 0)" 0
    rm -f "$work/calls" "$work/dist/latest.json"
    status=0; run server-linux beta 2026.10.0-1359 "$work/dist" whelk-server-linux-x86_64 whelk-server-linux-aarch64 || status=$?
    expect "two assets publish" "$status" 0
    expect "one pointer names both assets" \
        "$(python3 -c 'import json,sys; print(" ".join(sorted(json.load(open(sys.argv[1]))["platforms"])))' "$work/dist/latest.json" 2>/dev/null)" \
        "whelk-server-linux-aarch64 whelk-server-linux-x86_64"
    expect "every file is uploaded once, and each binary again under its old name" "$(wc -l < "$work/calls" | tr -d ' ')" 9
    expect "one upload carries each pointer" "$(grep -c 'latest.json' "$work/calls")" 2
    expect "the new pointer rides the last new upload" "$(grep -c "^server-linux/beta 2026.10.0-1359 $work/dist/whelk-server-linux-aarch64 .* $work/dist/latest.json" "$work/calls")" 1
    expect "the old pointer rides the last upload" "$(tail -1 "$work/calls" | grep -c "^hub-linux/beta 2026.10.0-1359 $work/dist/hub-linux/whelk-hub-linux-aarch64 .* $work/dist/hub-linux/latest.json")" 1
    expect "the old pointer names the old binary names" \
        "$(python3 -c 'import json,sys; print(" ".join(sorted(json.load(open(sys.argv[1]))["platforms"])))' "$work/dist/hub-linux/latest.json" 2>/dev/null)" \
        "whelk-hub-linux-aarch64 whelk-hub-linux-x86_64"
    expect "the old binary is the new binary" "$(cat "$work/dist/hub-linux/whelk-hub-linux-x86_64")" "one"
    expect "the macOS binary takes its old name" "$(legacy_name_for whelk-server)" "whelk-hub"
    expect "the engine keeps its name" "$(legacy_name_for whelk-llama-macos.tar.gz)" "whelk-llama-macos.tar.gz"
    rm -rf "$work/calls" "$work/dist/latest.json" "$work/dist/hub-linux"
    printf '{"version": "2026.11.0", "channel": "beta", "platforms": {}}' > "$work/hub-linux.json"
    status=0; (PUBLISH_SERVER_R2="$work/r2" PUBLISH_SERVER_PACKAGING="$work/packaging" PUBLISH_SERVER_EXISTING="$work/{kind}.json" \
        "$HERE/publish-server.sh" server-linux beta 2026.10.0-1359 "$work/dist" whelk-server-linux-x86_64) > "$work/out" 2>&1 || status=$?
    expect "a newer old pointer skips the old names and passes" "$status" 0
    expect "a newer old pointer uploads nothing under the old kind" "$(grep -c '^hub-linux/' "$work/calls")" 0
    cp "$work/hub-linux.json" "$work/server-linux.json"
    status=0; (PUBLISH_SERVER_R2="$work/r2" PUBLISH_SERVER_PACKAGING="$work/packaging" PUBLISH_SERVER_EXISTING="$work/{kind}.json" \
        "$HERE/publish-server.sh" server-linux beta 2026.10.0-1359 "$work/dist" whelk-server-linux-x86_64) > "$work/out" 2>&1 || status=$?
    expect "a newer new pointer still stops the run" "$status" 3
    rm -rf "$work/calls" "$work/dist/latest.json" "$work/dist/hub-linux"
    status=0; run server-linux nightly 2026.10.0-1400 "$work/dist" whelk-server-linux-x86_64 whelk-server-linux-aarch64 || status=$?
    expect "a nightly publishes" "$status" 0
    expect "a nightly uploads each binary under nightly and nowhere else" "$(wc -l < "$work/calls" | tr -d ' ')" 7
    expect "the nightly pointer rides the last nightly upload" "$(grep -c "^server-linux/nightly 2026.10.0-1400 $work/dist/whelk-server-linux-aarch64 .* $work/dist/latest.json" "$work/calls")" 1
    expect "a nightly writes no old channel name" "$(grep -c '/unstable ' "$work/calls")" 0
    expect "a nightly writes no old kind name" "$(grep -c '^hub-linux/' "$work/calls")" 0
    [ "$failures" -eq 0 ] || { echo "publish-server self-test: $failures failed"; return 1; }
    echo "publish-server self-test clean"
}

legacy_kind_for() {
    case "$1" in
        server-linux) echo "hub-linux" ;;
        server-macos) echo "hub-macos" ;;
        *) return 1 ;;
    esac
}

legacy_name_for() {
    case "$1" in
        whelk-server) echo "whelk-hub" ;;
        whelk-server-linux-*) echo "whelk-hub-linux-${1#whelk-server-linux-}" ;;
        *) echo "$1" ;;
    esac
}

upload_kind() {
    local kind="$1" channel="$2" dist="$3" packaging="$4" legacy="$5"
    shift 5
    local pointer="$dist/latest.json" source_pointer
    if [ -n "${PUBLISH_SERVER_EXISTING:-}" ]; then
        source_pointer=(--existing "${PUBLISH_SERVER_EXISTING//\{kind\}/$kind}")
    else
        source_pointer=(--fetch)
    fi
    local status
    for asset in "$@"; do
        status=0
        python3 "$HERE/channel-pointer.py" --kind "$kind" "${source_pointer[@]}" \
            --channel "$channel" --version "$VERSION" --platform "$asset" \
            --sha "$(sha256_of "$dist/$asset")" --size "$(wc -c < "$dist/$asset" | tr -d ' ')" \
            > "$pointer.next" 2> "$pointer.err" || status=$?
        if [ "$status" -eq 3 ] && [ "$legacy" = legacy ]; then
            echo "::notice::$kind/$channel already names a newer release than $VERSION, so an older CLI already has one to take. The old names were not published."
            rm -f "$pointer.next" "$pointer.err"
            LEGACY_SKIPPED=1
            return 0
        fi
        cat "$pointer.err" >&2
        rm -f "$pointer.err"
        [ "$status" -eq 0 ] || exit "$status"
        mv "$pointer.next" "$pointer"
        source_pointer=(--existing "$pointer")
    done

    for file in $packaging; do
        "$R2" "$kind/$channel" "$VERSION" "$PACKAGING/$file" "$(sha256_of "$PACKAGING/$file")"
    done

    local last="${*: -1}"
    for asset in "$@"; do
        if [ "$asset" = "$last" ]; then
            "$R2" "$kind/$channel" "$VERSION" "$dist/$asset" "$(sha256_of "$dist/$asset")" "$pointer"
        else
            "$R2" "$kind/$channel" "$VERSION" "$dist/$asset" "$(sha256_of "$dist/$asset")"
        fi
    done
}

publish() {
    [ "$#" -ge 5 ] || { usage; exit 2; }
    KIND="$1"
    CHANNEL="$2"
    VERSION="$3"
    DIST="$4"
    shift 4

    PACKAGING="${PUBLISH_SERVER_PACKAGING:-$HERE/../whelk-server/packaging}"
    R2="${PUBLISH_SERVER_R2:-$HERE/publish-to-r2.sh}"
    packaging="$(packaging_for "$KIND")" || {
        echo "::error::$KIND is not a server kind. Use server-linux or server-macos." >&2
        exit 2
    }
    legacy="$(legacy_kind_for "$KIND")"

    for asset in "$@"; do
        [ -f "$DIST/$asset" ] || {
            echo "::error::no $asset in $DIST, so the $KIND/$CHANNEL pointer would name a file that was never built. Nothing was uploaded." >&2
            exit 1
        }
    done

    upload_kind "$KIND" "$CHANNEL" "$DIST" "$packaging" current "$@"
    echo "publish-server: $KIND/$CHANNEL $VERSION done for $*."

    [ "$CHANNEL" = nightly ] && return 0

    legacy_dist="$DIST/$legacy"
    rm -rf "$legacy_dist"
    mkdir -p "$legacy_dist"
    legacy_assets=()
    for asset in "$@"; do
        cp "$DIST/$asset" "$legacy_dist/$(legacy_name_for "$asset")"
        legacy_assets+=("$(legacy_name_for "$asset")")
    done
    LEGACY_SKIPPED=0
    upload_kind "$legacy" "$CHANNEL" "$legacy_dist" "" legacy "${legacy_assets[@]}"
    [ "$LEGACY_SKIPPED" = 1 ] || echo "publish-server: $legacy/$CHANNEL $VERSION done for ${legacy_assets[*]}, for the whelk hub update an older CLI runs."
}

if [ "${1:-}" = "--self-test" ]; then
    self_test
else
    publish "$@"
fi
