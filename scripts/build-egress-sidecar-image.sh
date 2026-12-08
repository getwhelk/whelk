#!/usr/bin/env bash
# Build the whelk-egress-proxy sidecar image for the Linux container guest and
# save it as an OCI tar. Whelk Server loads the tar on the first container
# plugin that declares egress, so the Apple Container backend needs no registry
# (WHK-1690, tenet 1). The image is linux/arm64, the Apple Container guest on
# Apple silicon. The dev image stays whelk-egress-proxy:dev, built by hand.
set -euo pipefail

TAG="whelk-egress-proxy:release"
PLATFORM="linux/arm64"
OUT="build/dist/whelk-egress/whelk-egress-proxy.tar"

usage() {
    cat >&2 <<'USAGE'
Usage:
  scripts/build-egress-sidecar-image.sh [--out <tar>] [--builder <tool>]
  scripts/build-egress-sidecar-image.sh --self-test

  Builds whelk-egress-proxy:release for linux/arm64 from whelk-egress/Dockerfile
  and writes an OCI archive tar. The builder is buildah, container (Apple),
  docker or podman; it is auto-detected when --builder is absent.
USAGE
}

pick_builder() {
    for tool in buildah container docker podman; do
        if command -v "$tool" >/dev/null 2>&1; then
            echo "$tool"
            return 0
        fi
    done
    echo "no image builder found (need buildah, container, docker or podman)" >&2
    return 1
}

build_cmd() {
    case "$1" in
        buildah) echo "buildah build --platform ${PLATFORM} -t ${TAG} -f whelk-egress/Dockerfile ." ;;
        container) echo "container build --tag ${TAG} --file whelk-egress/Dockerfile ." ;;
        docker) echo "docker build --platform ${PLATFORM} -t ${TAG} -f whelk-egress/Dockerfile ." ;;
        podman) echo "podman build --platform ${PLATFORM} -t ${TAG} -f whelk-egress/Dockerfile ." ;;
        *) echo "unknown builder $1" >&2; return 1 ;;
    esac
}

save_cmd() {
    local builder="$1" out="$2"
    case "$builder" in
        buildah) echo "buildah push ${TAG} oci-archive:${out}:${TAG}" ;;
        container) echo "container image save -o ${out} ${TAG}" ;;
        docker) echo "docker save -o ${out} ${TAG}" ;;
        podman) echo "podman save --format oci-archive -o ${out} ${TAG}" ;;
        *) echo "unknown builder $1" >&2; return 1 ;;
    esac
}

ready_cmd() {
    # The step a builder needs before it can build. Apple's container fails
    # when its system service is cold, after a reboot, a sleep or a logout, so
    # start it first. The flag skips the interactive kernel install, which a
    # builder provisions once. The others need nothing.
    case "$1" in
        container) echo "container system start --disable-kernel-install" ;;
        *) echo "" ;;
    esac
}

self_test() {
    local got want
    got="$(build_cmd container)"
    want="container build --tag whelk-egress-proxy:release --file whelk-egress/Dockerfile ."
    [[ "$got" == "$want" ]] || { echo "self-test failed: container build_cmd [$got]" >&2; exit 1; }
    got="$(save_cmd buildah /tmp/x.tar)"
    want="buildah push whelk-egress-proxy:release oci-archive:/tmp/x.tar:whelk-egress-proxy:release"
    [[ "$got" == "$want" ]] || { echo "self-test failed: buildah save_cmd [$got]" >&2; exit 1; }
    got="$(build_cmd docker)"
    want="docker build --platform linux/arm64 -t whelk-egress-proxy:release -f whelk-egress/Dockerfile ."
    [[ "$got" == "$want" ]] || { echo "self-test failed: docker build_cmd [$got]" >&2; exit 1; }
    got="$(ready_cmd container)"
    want="container system start --disable-kernel-install"
    [[ "$got" == "$want" ]] || { echo "self-test failed: container ready_cmd [$got]" >&2; exit 1; }
    [[ -z "$(ready_cmd docker)" ]] || { echo "self-test failed: docker ready_cmd is not empty" >&2; exit 1; }
    echo "build-egress-sidecar-image.sh: self-test clean"
}

main() {
    local builder=""
    while [[ $# -gt 0 ]]; do
        case "$1" in
            --self-test) self_test; exit 0 ;;
            --out) OUT="$2"; shift 2 ;;
            --builder) builder="$2"; shift 2 ;;
            -h|--help) usage; exit 0 ;;
            *) usage; exit 2 ;;
        esac
    done
    [[ -n "$builder" ]] || builder="$(pick_builder)"
    mkdir -p "$(dirname "$OUT")"
    local ready
    ready="$(ready_cmd "$builder")"
    if [[ -n "$ready" ]]; then
        echo "==> $ready"
        eval "$ready" >/dev/null 2>&1 || true
    fi
    echo "==> $(build_cmd "$builder")"
    eval "$(build_cmd "$builder")"
    echo "==> $(save_cmd "$builder" "$OUT")"
    eval "$(save_cmd "$builder" "$OUT")"
    echo "build-egress-sidecar-image.sh: wrote ${OUT} ($(wc -c <"$OUT" | tr -d ' ') bytes) with ${builder}."
}

main "$@"
