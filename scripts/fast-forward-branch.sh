#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat >&2 <<'USAGE'
usage: fast-forward-branch.sh [--dry-run] <branch> <sha>
       fast-forward-branch.sh --self-test
USAGE
    exit 2
}

decide() {
    local branch="$1" sha="$2" current="$3"
    if [ -z "$current" ]; then
        echo "created"
        return 0
    fi
    if [ "$current" = "$sha" ]; then
        echo "already-there"
        return 0
    fi
    if git merge-base --is-ancestor "$current" "$sha"; then
        echo "moved"
        return 0
    fi
    echo "rewind"
    return 1
}


promote() {
    local dry_run="$1" branch="$2" wanted="$3"
    local sha current outcome

    if ! sha=$(git rev-parse --verify --quiet "${wanted}^{commit}"); then
        echo "::error::${wanted} is not a commit in this repository." >&2
        exit 1
    fi

    current=""
    if git ls-remote --exit-code --heads origin "$branch" >/dev/null 2>&1; then
        git fetch -q origin "$branch"
        current="$(git rev-parse "FETCH_HEAD")"
    fi

    if ! outcome="$(decide "$branch" "$sha" "$current")"; then
        echo "::error::${branch} is at $(git rev-parse --short "$current"), which is not an ancestor of ${sha}." >&2
        echo "::error::Moving it would rewind a promotion branch, so it is left alone." >&2
        echo "::error::Roll back by deploying the older commit, which does not move the branch." >&2
        echo "::error::Move it by hand if rewinding is genuinely what you mean." >&2
        exit 1
    fi

    if [ "$dry_run" = "true" ]; then
        echo "would be: ${outcome} (${branch} -> $(git rev-parse --short "$sha"))" >&2
        echo "$outcome"
        return 0
    fi

    case "$outcome" in
        already-there)
            echo "::notice::${branch} is already at ${sha}; nothing moved." >&2 ;;
        *)
            if ! git push -q origin "${sha}:refs/heads/${branch}"; then
                echo "::error::pushing ${branch} failed, and the reason is above." >&2
                echo "::error::No lane holds a credential that writes a ref, so a lane cannot move ${branch} with this script (ADR-0135)." >&2
                echo "::error::To promote, run: gh workflow run promote.yml -f stage=beta" >&2
                echo "::error::The promote workflow tags a green commit and starts its release run. See docs/release-process.md." >&2
                exit 1
            fi
            echo "${outcome} ${branch} at $(git rev-parse --short "$sha")" >&2 ;;
    esac
    echo "$outcome"
}

self_test() {
    SELF_TEST_TMP="$(mktemp -d)"
    trap 'rm -rf "$SELF_TEST_TMP"' EXIT
    local tmp="$SELF_TEST_TMP"
    (
        cd "$tmp"
        # Under a git hook GIT_DIR is set, and from a linked worktree it is
        # absolute: `git init` here would be a no-op and every commit below
        # would land in the repository that ran the hook, moving its branch.
        unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX
        git init -q .
        if [ "$(git rev-parse --show-toplevel)" != "$(pwd -P)" ]; then
            echo "self-test: refusing to run: git is not operating on the temp repo" >&2
            exit 1
        fi
        git config user.email t@example.com
        git config user.name t
        git commit -q --allow-empty -m one
        local a b side
        a="$(git rev-parse HEAD)"
        git commit -q --allow-empty -m two
        b="$(git rev-parse HEAD)"
        git checkout -q -b side "$a"
        git commit -q --allow-empty -m other
        side="$(git rev-parse HEAD)"

        fail=0
        check() {
            local want="$1" got="$2" case="$3"
            if [ "$want" = "$got" ]; then
                echo "  ok: $case"
            else
                echo "  FAIL: $case -- wanted '$want', got '$got'"
                fail=1
            fi
        }

        check created "$(decide production "$a" '' || true)" "no branch yet"
        check already-there "$(decide production "$a" "$a" || true)" "re-run at the same commit"
        check moved "$(decide production "$b" "$a" || true)" "forward one commit"
        check rewind "$(decide production "$a" "$b" || true)" "backwards is refused"
        check rewind "$(decide production "$side" "$b" || true)" "sideways is refused"

        check already-there "$(decide production "$b" "$b" || true)" "equal is not ahead"

        [ "$fail" -eq 0 ] || exit 1
        echo "fast-forward-branch.sh --self-test ok"
    )
}

main() {
    local dry_run=false
    case "${1:-}" in
        --self-test) self_test; return ;;
        --dry-run) dry_run=true; shift ;;
        -h|--help) usage ;;
    esac
    [ "$#" -eq 2 ] || usage
    promote "$dry_run" "$1" "$2"
}

main "$@"
