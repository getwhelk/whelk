#!/usr/bin/env bash
set -euo pipefail

# shellcheck source=scripts/r2-retry.sh
source "$(dirname "$0")/r2-retry.sh"

# Push a built container image to the download bucket as an OCI registry
# layout, the one downloads.getwhelk.com serves (downloads/src/oci.rs).
# The release lane built the image into containers-storage as
# whelk-server:candidate. This script turns that image into the content
# addressed keys the Worker reads, and writes the version tag and latest.

NAME_DEFAULT="whelk-server"
BUCKET="${WHELK_R2_BUCKET:-}"

usage() {
    echo "usage: push-oci-to-r2.sh <image-ref> <version> [--name <image>] [--layout <dir>]" >&2
    echo "       push-oci-to-r2.sh --self-test" >&2
}

PYHELPER='
import hashlib, json, sys

mode = sys.argv[1]
if mode == "top":
    index = json.load(open(sys.argv[2]))
    want = sys.argv[3] if len(sys.argv) > 3 else ""
    manifests = index["manifests"]
    chosen = manifests[0]
    for entry in manifests:
        ref = entry.get("annotations", {}).get("org.opencontainers.image.ref.name")
        if want and ref == want:
            chosen = entry
            break
    print(chosen["digest"].split("sha256:")[-1])
elif mode == "classify":
    data = open(sys.argv[2], "rb").read()
    node = json.loads(data)
    media = node.get("mediaType", "")
    is_index = "image.index" in media or "manifest.list" in media
    if not is_index and "config" not in node and "manifests" in node:
        is_index = True
    if is_index:
        for sub in node.get("manifests", []):
            print("manifest", sub["digest"].split("sha256:")[-1])
    else:
        config = node.get("config", {}).get("digest")
        if config:
            print("blob", config.split("sha256:")[-1])
        for layer in node.get("layers", []):
            print("blob", layer["digest"].split("sha256:")[-1])
'

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

put_key() {
    local key="$1" file="$2"
    if [ -n "${PUSH_OCI_R2_PUT:-}" ]; then
        "$PUSH_OCI_R2_PUT" "$key" "$file"
        return
    fi
    r2_put_retry npx --yes wrangler@4.112.0 r2 object put "$BUCKET/$key" --file "$file" --remote
}

put_string() {
    local key="$1" content="$2" tmp
    tmp="$(mktemp)"
    printf '%s' "$content" > "$tmp"
    put_key "$key" "$tmp"
    rm -f "$tmp"
}

upload_manifest() {
    local name="$1" layout="$2" hex="$3"
    local blob="$layout/blobs/sha256/$hex"
    if [ ! -f "$blob" ]; then
        echo "::error::the layout has no manifest blob sha256:$hex, so the push would name a manifest that is not there." >&2
        exit 1
    fi
    put_key "oci/$name/manifests/sha256/$hex" "$blob"
    local kind digest
    while read -r kind digest; do
        [ -n "$kind" ] || continue
        case "$kind" in
            manifest)
                upload_manifest "$name" "$layout" "$digest"
                ;;
            blob)
                local object="$layout/blobs/sha256/$digest"
                if [ ! -f "$object" ]; then
                    echo "::error::the manifest names a blob sha256:$digest that the layout does not hold." >&2
                    exit 1
                fi
                put_key "oci/$name/blobs/sha256/$digest" "$object"
                ;;
        esac
    done < <(python3 -c "$PYHELPER" classify "$blob")
}

publish_layout() {
    local name="$1" layout="$2" version="$3"
    if [ ! -f "$layout/index.json" ]; then
        echo "::error::$layout is not an OCI layout: it has no index.json." >&2
        exit 1
    fi
    local top
    top="$(python3 -c "$PYHELPER" top "$layout/index.json" "$version")"
    upload_manifest "$name" "$layout" "$top"
    put_string "oci/$name/tags/$version" "sha256:$top"
    put_string "oci/$name/tags/latest" "sha256:$top"
    echo "::notice::published oci/$name to the download bucket as :$version and :latest (sha256:$top)"
}

produce_layout() {
    local image="$1" version="$2" out="$3"
    if command -v buildah >/dev/null 2>&1; then
        buildah --storage-driver vfs push "$image" "oci:$out:$version"
    elif command -v skopeo >/dev/null 2>&1; then
        skopeo copy "containers-storage:$image" "oci:$out:$version"
    else
        echo "::error::this runner has neither buildah nor skopeo, so it cannot turn $image into an OCI layout. The release lane runs on the buildah image, so install buildah in the lane setup step." >&2
        exit 1
    fi
}

self_test() {
    local work failures=0
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' RETURN
    mkdir -p "$work/obj" "$work/put-bin"

    cat > "$work/put-bin/put" <<EOF
#!/bin/sh
echo "\$1" >> "$work/keys"
cp "\$2" "$work/obj/\$(printf '%s' "\$1" | tr / _)"
EOF
    chmod +x "$work/put-bin/put"

    make_layout() {
        local dir="$1"
        shift
        mkdir -p "$dir/blobs/sha256"
        printf '%s' "config-bytes" > "$dir/blobs/sha256/tmpconfig"
        local chex
        chex="$(sha256_of "$dir/blobs/sha256/tmpconfig")"
        mv "$dir/blobs/sha256/tmpconfig" "$dir/blobs/sha256/$chex"
        printf '%s' "layer-bytes" > "$dir/blobs/sha256/tmplayer"
        local lhex
        lhex="$(sha256_of "$dir/blobs/sha256/tmplayer")"
        mv "$dir/blobs/sha256/tmplayer" "$dir/blobs/sha256/$lhex"
        printf '{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{"mediaType":"application/vnd.oci.image.config.v1+json","digest":"sha256:%s","size":12},"layers":[{"mediaType":"application/vnd.oci.image.layer.v1.tar+gzip","digest":"sha256:%s","size":11}]}' "$chex" "$lhex" > "$dir/blobs/sha256/tmpmanifest"
        local mhex
        mhex="$(sha256_of "$dir/blobs/sha256/tmpmanifest")"
        mv "$dir/blobs/sha256/tmpmanifest" "$dir/blobs/sha256/$mhex"
        printf '{"schemaVersion":2,"manifests":[{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"sha256:%s","size":200,"annotations":{"org.opencontainers.image.ref.name":"1.2.3"}}]}' "$mhex" > "$dir/index.json"
        echo "$mhex $chex $lhex"
    }

    local layout hexes mhex chex lhex
    layout="$work/layout"
    hexes="$(make_layout "$layout")"
    mhex="$(echo "$hexes" | cut -d' ' -f1)"
    chex="$(echo "$hexes" | cut -d' ' -f2)"
    lhex="$(echo "$hexes" | cut -d' ' -f3)"

    : > "$work/keys"
    PUSH_OCI_R2_PUT="$work/put-bin/put" publish_layout whelk-server "$layout" 1.2.3

    check() {
        if [ "$2" = "$3" ]; then
            echo "  ok   $1"
        else
            echo "  FAIL $1: expected '$3', got '$2'"
            failures=$((failures + 1))
        fi
    }
    has_key() {
        grep -qx "$1" "$work/keys" && echo yes || echo no
    }
    content_of() {
        cat "$work/obj/$(printf '%s' "$1" | tr / _)" 2>/dev/null || true
    }

    check "the manifest lands at the manifests key the Worker reads" \
        "$(has_key "oci/whelk-server/manifests/sha256/$mhex")" "yes"
    check "the config blob lands at its content address" \
        "$(has_key "oci/whelk-server/blobs/sha256/$chex")" "yes"
    check "the layer blob lands at its content address" \
        "$(has_key "oci/whelk-server/blobs/sha256/$lhex")" "yes"
    check "each blob key names the sha256 of the bytes it holds" \
        "$(sha256_of "$work/obj/oci_whelk-server_blobs_sha256_$chex")" "$chex"
    check "the version tag points to the manifest digest" \
        "$(content_of "oci/whelk-server/tags/1.2.3")" "sha256:$mhex"
    check "latest points to the same manifest digest" \
        "$(content_of "oci/whelk-server/tags/latest")" "sha256:$mhex"
    check "the manifest is not also written under blobs" \
        "$(has_key "oci/whelk-server/blobs/sha256/$mhex")" "no"
    check "the push writes exactly five keys: one manifest, two blobs, two tags" \
        "$(wc -l < "$work/keys" | tr -d ' ')" "5"

    # A second push of the same layout overwrites the same keys: idempotent.
    : > "$work/keys"
    PUSH_OCI_R2_PUT="$work/put-bin/put" publish_layout whelk-server "$layout" 1.2.3
    check "a re-push writes the same five content addressed keys" \
        "$(sort -u "$work/keys" | wc -l | tr -d ' ')" "5"

    if [ "$failures" -eq 0 ]; then
        echo "push-oci-to-r2 self-test clean"
        return 0
    fi
    echo "push-oci-to-r2 self-test failed"
    return 1
}

if [ "${1:-}" = "--self-test" ]; then
    self_test
    exit $?
fi

IMAGE=""
VERSION=""
NAME="$NAME_DEFAULT"
LAYOUT=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --name) NAME="$2"; shift 2 ;;
        --layout) LAYOUT="$2"; shift 2 ;;
        --*) usage; exit 2 ;;
        *)
            if [ -z "$IMAGE" ]; then IMAGE="$1"
            elif [ -z "$VERSION" ]; then VERSION="$1"
            else usage; exit 2
            fi
            shift
            ;;
    esac
done

if [ -z "$IMAGE" ] || [ -z "$VERSION" ]; then
    usage
    exit 2
fi

if [ -z "$BUCKET" ] && [ -z "${PUSH_OCI_R2_PUT:-}" ]; then
    echo "::notice::WHELK_R2_BUCKET is not set, so oci/$NAME was not published to the download bucket."
    exit 0
fi

if [ -z "${PUSH_OCI_R2_PUT:-}" ]; then
    if [ -z "${CLOUDFLARE_API_TOKEN:-}" ]; then
        echo "::error::WHELK_R2_BUCKET is set but CLOUDFLARE_API_TOKEN is not, so wrangler cannot authenticate. Set both or neither: a bucket with no credential fails every release rather than skipping." >&2
        exit 1
    fi
    if [ -z "${CLOUDFLARE_ACCOUNT_ID:-}" ]; then
        echo "::error::CLOUDFLARE_ACCOUNT_ID is not set, so wrangler cannot name the account that holds the bucket. Declare it on the lane; the secret store holds it." >&2
        exit 1
    fi
fi

if [ -n "$LAYOUT" ]; then
    publish_layout "$NAME" "$LAYOUT" "$VERSION"
    exit 0
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
produce_layout "$IMAGE" "$VERSION" "$WORK/layout"
publish_layout "$NAME" "$WORK/layout" "$VERSION"
