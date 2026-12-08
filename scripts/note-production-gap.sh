#!/usr/bin/env bash
set -euo pipefail

decide() {
    local sha="$1" head="$2"
    if [ -z "$head" ]; then
        echo "no-branch"
    elif [ "$head" = "$sha" ]; then
        echo "agrees"
    else
        echo "disagrees"
    fi
}

report() {
    local sha="$1" head verdict short
    local out="${GITHUB_STEP_SUMMARY:-/dev/stdout}"
    if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
        echo "Serving \`${sha:0:7}\`. No git checkout here, so the production-branch comparison is skipped." >> "$out"
        return 0
    fi
    git fetch -q origin production 2>/dev/null || true
    head="$(git rev-parse origin/production 2>/dev/null || echo "")"
    verdict="$(decide "$sha" "$head")"
    short="$(git rev-parse --short "$sha" 2>/dev/null || echo "${sha:0:7}")"
    case "$verdict" in
        agrees)
            echo "Serving \`${short}\`, which is what the \`production\` branch records." >> "$out"
            ;;
        no-branch)
            echo "Serving \`${short}\`. There is no \`production\` branch yet." >> "$out"
            ;;
        disagrees)
            echo "::warning::production is at $(git rev-parse --short "$head") and this serves ${short}."
            {
                echo "**The \`production\` branch and the edge now disagree.**"
                echo
                echo "| | commit |"
                echo "| --- | --- |"
                echo "| \`production\` branch | \`$(git rev-parse --short "$head")\` |"
                echo "| actually serving | \`${short}\` |"
                echo
                echo "The branch is fast-forward only, so it was not moved back."
                echo "Close the gap by fixing forward on \`main\` and promoting."
            } >> "$out"
            ;;
    esac
}

self_test() {
    local fail=0
    check() {
        local want="$1" got="$2" case="$3"
        if [ "$want" = "$got" ]; then
            echo "  ok: $case"
        else
            echo "  FAIL: $case -- wanted '$want', got '$got'"
            fail=1
        fi
    }
    check agrees "$(decide aaa aaa)" "a push deploys the branch head"
    check disagrees "$(decide aaa bbb)" "a rollback serves an older commit"
    check no-branch "$(decide aaa '')" "before the first promotion"
    [ "$fail" -eq 0 ] || exit 1
    echo "note-production-gap.sh --self-test ok"
}

case "${1:-}" in
    --self-test) self_test ;;
    "") echo "usage: note-production-gap.sh <sha>" >&2; exit 2 ;;
    *) report "$1" ;;
esac
