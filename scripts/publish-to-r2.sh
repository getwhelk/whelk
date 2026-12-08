#!/usr/bin/env bash
set -euo pipefail

# shellcheck source=scripts/r2-retry.sh
source "$(dirname "$0")/r2-retry.sh"

BUCKET="${WHELK_R2_BUCKET:-}"

usage() {
    echo "usage: publish-to-r2.sh <kind> <version> <file> <sha256>" >&2
    echo "       publish-to-r2.sh --self-test" >&2
}

remote_path_for() {
    printf '%s/%s/%s' "$1" "$2" "$(basename "$3")"
}

channel_pointer_for() {
    printf '%s/latest.json' "$1"
}

trusted_comment_for() {
    printf '%s %s %s' "$1" "$2" "$(basename "$3")"
}

self_test() {
    local failures=0
    check() {
        if [ "$2" = "$3" ]; then
            echo "  ok   $1"
        else
            echo "  FAIL $1: expected '$3', got '$2'"
            failures=$((failures + 1))
        fi
    }

    check "a channel pointer sits at the kind's root, with no version in it" \
        "$(channel_pointer_for linux/live)" \
        "linux/live/latest.json"
    check "the versioned builder cannot produce that shape" \
        "$(remote_path_for linux/live 1.0.0 build/linux/latest.json)" \
        "linux/live/1.0.0/latest.json"

    check "a nightly does not land where the live release does" \
        "$(remote_path_for linux/nightly 1.0.0-1359 build/linux/Whelk-1.0.0-x86_64.AppImage)" \
        "linux/nightly/1.0.0-1359/Whelk-1.0.0-x86_64.AppImage"
    check "and neither do their pointers" \
        "$(channel_pointer_for linux/nightly)" \
        "linux/nightly/latest.json"
    check "the AppImage's package list sits beside the AppImage" \
        "$(remote_path_for linux/live 2026.11.0 build/linux/Whelk-2026.11.0-x86_64.AppImage.packages.txt)" \
        "linux/live/2026.11.0/Whelk-2026.11.0-x86_64.AppImage.packages.txt"
    check "two betas of one version are two keys" \
        "$(remote_path_for linux/beta 2026.10.0-1323 build/linux/Whelk-2026.10.0-x86_64.AppImage) $(remote_path_for linux/beta 2026.10.0-1359 build/linux/Whelk-2026.10.0-x86_64.AppImage)" \
        "linux/beta/2026.10.0-1323/Whelk-2026.10.0-x86_64.AppImage linux/beta/2026.10.0-1359/Whelk-2026.10.0-x86_64.AppImage"
    check "a beta's signed comment names its build" \
        "$(trusted_comment_for tui/beta 2026.10.0-1359 build/dist/whelk-tui-linux-x86_64)" \
        "tui/beta 2026.10.0-1359 whelk-tui-linux-x86_64"

    check "an apple image lands under its channel and build" \
        "$(remote_path_for apple/beta 1.0.0-1359 build/dist/Whelk-1.0.0.dmg)" \
        "apple/beta/1.0.0-1359/Whelk-1.0.0.dmg"
    check "an android apk keeps its own name" \
        "$(remote_path_for android/live 1.0.0 dist/whelk-1.0.0.apk)" \
        "android/live/1.0.0/whelk-1.0.0.apk"
    check "a signed macOS hub binary sits under its own kind and channel" \
        "$(remote_path_for server-macos/nightly 2026.11.0-1400 build/dist/whelk-server)" \
        "server-macos/nightly/2026.11.0-1400/whelk-server"
    check "a linux hub binary names its architecture" \
        "$(remote_path_for server-linux/live 2026.11.0 build/dist/whelk-server-linux-x86_64)" \
        "server-linux/live/2026.11.0/whelk-server-linux-x86_64"
    check "the other architecture sits beside it, under one kind" \
        "$(remote_path_for server-linux/live 2026.11.0 build/dist/whelk-server-linux-aarch64)" \
        "server-linux/live/2026.11.0/whelk-server-linux-aarch64"
    check "the installer ships beside the binaries" \
        "$(remote_path_for server-linux/live 2026.11.0 whelk-server/packaging/install-systemd.sh)" \
        "server-linux/live/2026.11.0/install-systemd.sh"
    check "the hub's channel pointer is the one whelk server update reads" \
        "$(channel_pointer_for server-linux/beta)" \
        "server-linux/beta/latest.json"
    check "a digest sidecar for the hub binary keeps the binary's name" \
        "$(remote_path_for server-macos/beta 2026.11.0-1359 build/dist/whelk-server).sha256" \
        "server-macos/beta/2026.11.0-1359/whelk-server.sha256"

    local fixture published
    fixture="$(dirname "$0")/../whelk-cli/tests/fixtures/server-release"
    for published in server-linux/nightly/2026.11.0-1400/whelk-server-linux-x86_64 \
                     server-linux/nightly/2026.11.0-1400/whelk-server-linux-aarch64 \
                     server-macos/nightly/2026.11.0-1400/whelk-server; do
        check "the signed comment is the one whelk-cli checks for $published" \
            "$(trusted_comment_for "${published%/*/*}" 2026.11.0-1400 "$published")" \
            "$(sed -n 's/^trusted comment: //p' "$fixture/$published.sha256.minisig")"
        check "the published fixture sits where this script puts $published" \
            "$(remote_path_for "${published%/*/*}" 2026.11.0-1400 "$published")" \
            "$published"
    done
    check "a nested source path does not reach the remote path" \
        "$(remote_path_for apple/live 1.0.0 ../../etc/passwd)" \
        "apple/live/1.0.0/passwd"
    check "the digest sidecar sits beside the artifact" \
        "$(remote_path_for apple/live 1.0.0 build/dist/Whelk-1.0.0.dmg).sha256" \
        "apple/live/1.0.0/Whelk-1.0.0.dmg.sha256"

    local stubs calls
    stubs="$(mktemp -d)"
    calls="$stubs/calls"
    printf '#!/bin/sh\necho "$@" >> "%s"\n' "$calls" > "$stubs/npx"
    printf '#!/bin/sh\necho v22.0.0\n' > "$stubs/node"
    chmod +x "$stubs/npx" "$stubs/node"
    printf 'artifact' > "$stubs/a.bin"
    PATH="$stubs:$PATH" WHELK_R2_BUCKET=bucket CLOUDFLARE_API_TOKEN=token \
        WHELK_MINISIGN_KEY="" WHELK_MINISIGN_PASSWORD="" \
        bash "$0" apple/live 1.0.0 "$stubs/a.bin" deadbeef >/dev/null 2>&1 || true
    check "nothing is uploaded when the digest cannot be signed" \
        "$([ -s "$calls" ] && echo uploaded || echo nothing)" \
        "nothing"
    rm -rf "$stubs"

    if [ "$failures" -eq 0 ]; then
        echo "publish-to-r2 self-test clean"
        return 0
    fi
    echo "publish-to-r2 self-test failed"
    return 1
}

if [ "${1:-}" = "--self-test" ]; then
    self_test
    exit $?
fi

KIND="${1:-}"
VERSION="${2:-}"
FILE="${3:-}"
DIGEST="${4:-}"

if [ -z "$KIND" ] || [ -z "$VERSION" ] || [ -z "$FILE" ] || [ -z "$DIGEST" ]; then
    usage
    exit 2
fi

if [ ! -f "$FILE" ]; then
    echo "::error::no artifact at $FILE, so there is nothing to publish." >&2
    exit 1
fi

REMOTE="$(remote_path_for "$KIND" "$VERSION" "$FILE")"

if [ -z "$BUCKET" ]; then
    echo "::notice::WHELK_R2_BUCKET is not set, so $REMOTE was not published to the download bucket."
    exit 0
fi

if [ -z "${CLOUDFLARE_API_TOKEN:-}" ]; then
    echo "::error::WHELK_R2_BUCKET is set but CLOUDFLARE_API_TOKEN is not, so wrangler cannot authenticate. Set both or neither: a bucket with no credential fails every release rather than skipping." >&2
    exit 1
fi

if [ -z "${CLOUDFLARE_ACCOUNT_ID:-}" ]; then
    echo "::error::CLOUDFLARE_ACCOUNT_ID is not set, so wrangler cannot name the account that holds the bucket. Declare it on the lane; the secret store holds it." >&2
    exit 1
fi

WRANGLER_NODE_FLOOR=22
node_is_new_enough() {
    command -v node >/dev/null 2>&1 || return 1
    major=$(node --version | sed 's/^v//; s/\..*//')
    [ "$major" -ge "$WRANGLER_NODE_FLOOR" ]
}

if ! node_is_new_enough; then
    have=$(command -v node >/dev/null 2>&1 && node --version || echo "no node at all")
    echo "::error::wrangler needs Node $WRANGLER_NODE_FLOOR or newer and this runner has $have, so nothing was published. Install Node 22 or newer in the lane's setup step, the way the deploy lanes run on node:22-bookworm-slim." >&2
    exit 1
fi


put() {
    r2_put_retry npx --yes wrangler@4.112.0 r2 object put "$BUCKET/$1" --file "$2" --remote
}

sidecar="$(mktemp -d)/$(basename "$FILE").sha256"
seckey="$(mktemp)"
trap 'rm -f "$sidecar" "$sidecar.minisig" "$seckey"; rmdir "$(dirname "$sidecar")" 2>/dev/null' EXIT
printf '%s  %s\n' "$DIGEST" "$(basename "$FILE")" > "$sidecar"

MINISIGN_VERSION="0.12"
MINISIGN_SHA256_MACOS="89000b19535765f9cffc65a65d64a820f433ef6db8020667f7570e06bf6aac63"
MINISIGN_SHA256_LINUX="9a599b48ba6eb7b1e80f12f36b94ceca7c00b7a5173c95c3efc88d9822957e73"

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

ensure_minisign() {
    if command -v minisign >/dev/null 2>&1; then
        MINISIGN=minisign
        return 0
    fi
    local dir url want got
    dir="$(mktemp -d)"
    case "$(uname -s)" in
        Darwin)
            url="https://github.com/jedisct1/minisign/releases/download/${MINISIGN_VERSION}/minisign-${MINISIGN_VERSION}-macos.zip"
            want="$MINISIGN_SHA256_MACOS" ;;
        Linux)
            url="https://github.com/jedisct1/minisign/releases/download/${MINISIGN_VERSION}/minisign-${MINISIGN_VERSION}-linux.tar.gz"
            want="$MINISIGN_SHA256_LINUX" ;;
        *)
            echo "::error::no pinned minisign build for $(uname -s), so $REMOTE.sha256 cannot be signed." >&2
            return 1 ;;
    esac

    echo "installing minisign ${MINISIGN_VERSION}"
    curl -fsSL --retry 5 --retry-delay 5 --retry-all-errors --connect-timeout 30 -o "$dir/pkg" "$url" || {
        echo "::error::could not download minisign ${MINISIGN_VERSION} from $url." >&2
        return 1
    }
    got="$(sha256_of "$dir/pkg")"
    if [ "$got" != "$want" ]; then
        echo "::error::minisign ${MINISIGN_VERSION} does not match its pinned digest. Expected $want, got $got. Refusing to sign with a tool that is not the one this repository pinned." >&2
        return 1
    fi

    if [ "$(uname -s)" = "Darwin" ]; then
        unzip -qo "$dir/pkg" -d "$dir" && MINISIGN="$dir/minisign"
    else
        tar xzf "$dir/pkg" -C "$dir" && MINISIGN="$dir/minisign-linux/$(uname -m)/minisign"
    fi
    chmod +x "$MINISIGN" 2>/dev/null || true
    [ -x "$MINISIGN" ] || {
        echo "::error::the pinned minisign archive did not contain a binary for $(uname -m)." >&2
        return 1
    }
}

sign_the_digest() {
    if [ -z "${WHELK_MINISIGN_KEY:-}" ]; then
        echo "::error::WHELK_R2_BUCKET is set but WHELK_MINISIGN_KEY is not, so $REMOTE.sha256 would be published unsigned. getwhelk.com/docs tells every reader that each digest is signed, so an unsigned publish makes shipped copy false. Set both or neither." >&2
        return 1
    fi
    if [ -z "${WHELK_MINISIGN_PASSWORD:-}" ]; then
        echo "::error::WHELK_MINISIGN_KEY is set but WHELK_MINISIGN_PASSWORD is not. Set both or neither: a key that cannot be opened fails every release rather than skipping." >&2
        return 1
    fi

    ensure_minisign || return 1
    "$MINISIGN" -v

    printf '%s' "$WHELK_MINISIGN_KEY" | base64 --decode > "$seckey" || {
        echo "::error::WHELK_MINISIGN_KEY did not decode. It is the whole minisign secret key file, base64-encoded." >&2
        return 1
    }

    printf '%s\n' "$WHELK_MINISIGN_PASSWORD" \
        | "$MINISIGN" -S -s "$seckey" -m "$sidecar" \
            -c "Whelk release digest" \
            -t "$(trusted_comment_for "$KIND" "$VERSION" "$FILE")" >/dev/null || {
        echo "::error::minisign refused to sign. The key or the password is wrong." >&2
        return 1
    }

    local pinned
    pinned="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["public_key"])' \
        "$(dirname "$0")/manifest-signing-key.json")"
    "$MINISIGN" -V -m "$sidecar" -P "$pinned" >/dev/null || {
        echo "::error::the signature does not verify against the key in scripts/manifest-signing-key.json, so a reader following the site's instructions would reject it. The CI secret and the published key have diverged." >&2
        return 1
    }

    echo "signed, and verified against the published key $pinned"
}

sign_the_digest || exit 1

echo "publishing $FILE to r2://$BUCKET/$REMOTE"
put "$REMOTE" "$FILE"
put "$REMOTE.sha256" "$sidecar"
put "$REMOTE.sha256.minisig" "$sidecar.minisig"

echo "::notice::published https://downloads.getwhelk.com/$REMOTE, its .sha256 ($DIGEST) and its .minisig"

POINTER="${5:-}"
if [ -n "$POINTER" ]; then
    if [ ! -f "$POINTER" ]; then
        echo "::error::the channel pointer $POINTER does not exist, so $KIND's update channel would keep naming the previous release." >&2
        exit 1
    fi
    put "$(channel_pointer_for "$KIND")" "$POINTER"
    echo "::notice::published https://downloads.getwhelk.com/$(channel_pointer_for "$KIND")"
fi
