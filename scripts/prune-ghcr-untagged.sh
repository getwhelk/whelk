#!/usr/bin/env bash
# Delete the untagged (orphan) digests of a GHCR container package, keeping
# every tagged release and never deleting a digest a tagged manifest list
# references. It is the backstop for WHK-1673: the GitHub Actions publishers
# are retired, so nothing adds new orphans now, but a package can still fill
# the org Packages quota, and this prunes it again by hand.
#
# Safe by default: it lists what it would delete and deletes nothing. Pass
# --apply to delete. It is idempotent: a second run with nothing to prune
# deletes nothing.
set -euo pipefail

ORG="getwhelk"
APPLY=0
PACKAGES=()

usage() {
    cat >&2 <<'USAGE'
Usage:
  scripts/prune-ghcr-untagged.sh [--org <org>] [--apply] [<package>...]
  scripts/prune-ghcr-untagged.sh --self-test

  Default org is getwhelk and the default package is whelk-hub.
  Without --apply it prints the untagged digests and deletes nothing.
  It needs `gh auth login` with delete:packages, plus `jq` and `curl`.
USAGE
}

untagged_to_delete() {
    jq -n --argjson versions "$1" --argjson children "$2" '
        ($children | map(.) | unique) as $kept
        | $versions
        | map(select((.metadata.container.tags | length) == 0))
        | map(select((.name as $digest | $kept | index($digest)) | not))
        | map(.id)
        | .[]
    '
}

self_test() {
    local versions children got want
    versions='[
        {"id":1,"name":"sha256:aaa","metadata":{"container":{"tags":["1.0.0"]}}},
        {"id":2,"name":"sha256:bbb","metadata":{"container":{"tags":[]}}},
        {"id":3,"name":"sha256:ccc","metadata":{"container":{"tags":[]}}},
        {"id":4,"name":"sha256:ddd","metadata":{"container":{"tags":["latest"]}}}
    ]'
    children='["sha256:ccc"]'
    got="$(untagged_to_delete "$versions" "$children" | tr '\n' ' ' | tr -s ' ' | sed 's/ *$//')"
    want="2"
    if [[ "$got" != "$want" ]]; then
        echo "self-test failed: untagged_to_delete gave [$got], want [$want]" >&2
        exit 1
    fi
    got="$(untagged_to_delete "$versions" '[]' | tr '\n' ' ' | tr -s ' ' | sed 's/ *$//')"
    want="2 3"
    if [[ "$got" != "$want" ]]; then
        echo "self-test failed: no-children case gave [$got], want [$want]" >&2
        exit 1
    fi
    echo "prune-ghcr-untagged.sh: self-test clean"
}

child_digests() {
    local org="$1" package="$2" versions="$3"
    local token tags tag body media kids all='[]'
    token="$(curl -fsSL -u "token:$(gh auth token)" \
        "https://ghcr.io/token?scope=repository:${org}/${package}:pull" | jq -r '.token')"
    if [[ -z "$token" || "$token" == "null" ]]; then
        echo "could not get a ghcr pull token for ${org}/${package}. Run gh auth login with read:packages." >&2
        exit 1
    fi
    tags="$(jq -r '.[] | .metadata.container.tags[]?' <<<"$versions" | sort -u)"
    for tag in $tags; do
        body="$(curl -fsSL \
            -H "Authorization: Bearer ${token}" \
            -H "Accept: application/vnd.oci.image.index.v1+json" \
            -H "Accept: application/vnd.docker.distribution.manifest.list.v2+json" \
            -H "Accept: application/vnd.oci.image.manifest.v1+json" \
            -H "Accept: application/vnd.docker.distribution.manifest.v2+json" \
            "https://ghcr.io/v2/${org}/${package}/manifests/${tag}")" || {
            echo "could not read the manifest of ${org}/${package}:${tag}; aborting so no child digest is at risk." >&2
            exit 1
        }
        media="$(jq -r '.mediaType // empty' <<<"$body")"
        if [[ "$media" == *"manifest.list"* || "$media" == *"image.index"* ]]; then
            kids="$(jq -c '[.manifests[].digest]' <<<"$body")"
            all="$(jq -c --argjson a "$all" --argjson b "$kids" -n '$a + $b')"
        fi
    done
    jq -cn --argjson a "$all" '$a | unique'
}

main() {
    while [[ $# -gt 0 ]]; do
        case "$1" in
            --self-test) self_test; exit 0 ;;
            --apply) APPLY=1; shift ;;
            --org) ORG="$2"; shift 2 ;;
            -h|--help) usage; exit 0 ;;
            -*) usage; exit 2 ;;
            *) PACKAGES+=("$1"); shift ;;
        esac
    done
    if [[ ${#PACKAGES[@]} -eq 0 ]]; then
        PACKAGES=("whelk-hub")
    fi
    for tool in gh jq curl; do
        if ! command -v "$tool" >/dev/null 2>&1; then
            echo "prune-ghcr-untagged.sh needs $tool. Install it and run again." >&2
            exit 1
        fi
    done

    local package versions children ids count id
    for package in "${PACKAGES[@]}"; do
        versions="$(gh api --paginate \
            "/orgs/${ORG}/packages/container/${package}/versions" 2>/dev/null | jq -s 'add')" || {
            echo "could not list versions of ${ORG}/${package}. Check the name and your gh login." >&2
            exit 1
        }
        children="$(child_digests "$ORG" "$package" "$versions")"
        ids="$(untagged_to_delete "$versions" "$children")"
        count="$(printf '%s' "$ids" | grep -c . || true)"
        if [[ "$count" -eq 0 ]]; then
            echo "${ORG}/${package}: no untagged orphan to prune."
            continue
        fi
        if [[ "$APPLY" -eq 0 ]]; then
            echo "${ORG}/${package}: would delete ${count} untagged version(s) (dry run; pass --apply):"
            for id in $ids; do
                jq -r --argjson id "$id" '.[] | select(.id == $id) | "  id=\(.id) \(.name)"' <<<"$versions"
            done
            continue
        fi
        echo "${ORG}/${package}: deleting ${count} untagged version(s)."
        for id in $ids; do
            gh api -X DELETE "/orgs/${ORG}/packages/container/${package}/versions/${id}"
            echo "  deleted id=${id}"
        done
    done
}

main "$@"
