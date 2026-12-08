#!/usr/bin/env bash
set -euo pipefail

TAP_REPO="${WHELK_TAP_REPO:-getwhelk/homebrew-whelk}"
CASK_PATH="Casks/whelk.rb"

usage() {
    echo "usage: publish-cask.sh <cask-file> <version>" >&2
    echo "       publish-cask.sh --self-test" >&2
}

commit_subject() {
    printf 'Update whelk to %s' "$1"
}

cask_is_publishable() {
    local file="$1" version="${2:-}"
    [ -s "$file" ] || return 1
    grep -q '^cask "whelk" do' "$file" || return 1
    grep -qE '^  sha256 "[0-9a-f]{64}"' "$file" || return 1
    grep -q '^  url "https://downloads.getwhelk.com/' "$file" || return 1
    if [ -n "$version" ]; then
        grep -qF "  version \"$version\"" "$file" || return 1
        grep -qF "/apple/live/$version/" "$file" || return 1
    fi
    return 0
}

self_test() {
    local failures=0
    local tmp
    tmp="$(mktemp -d)"
    trap "rm -rf '$tmp'" EXIT
    # Under a git hook GIT_DIR is set, and from a linked worktree it is
    # absolute: every git call below would then act on the repository that
    # ran the hook rather than on the temp repo, and commit fixtures into it.
    unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX

    check() {
        if [ "$2" = "$3" ]; then
            echo "  ok   $1"
        else
            echo "  FAIL $1: expected '$3', got '$2'"
            failures=$((failures + 1))
        fi
    }
    accepts() {
        if cask_is_publishable "$2" "${3:-1.0.0}"; then
            echo "  ok   $1"
        else
            echo "  FAIL $1: refused a cask it should take"
            failures=$((failures + 1))
        fi
    }
    refuses() {
        if cask_is_publishable "$2" "${3:-1.0.0}"; then
            echo "  FAIL $1: took a cask it should refuse"
            failures=$((failures + 1))
        else
            echo "  ok   $1"
        fi
    }

    check "the commit subject names the version" \
        "$(commit_subject 1.0.0)" "Update whelk to 1.0.0"

    local good="$tmp/good.rb"
    cat > "$good" <<'CASK'
cask "whelk" do
  version "1.0.0"
  sha256 "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"

  url "https://downloads.getwhelk.com/apple/live/1.0.0/Whelk-1.0.0.dmg"
  name "Whelk"
end
CASK
    accepts "a rendered cask" "$good"

    : > "$tmp/empty.rb"
    refuses "an empty file" "$tmp/empty.rb"

    refuses "a file that does not exist" "$tmp/missing.rb"

    echo "error: project.yml has no MARKETING_VERSION" > "$tmp/error.rb"
    refuses "an error message" "$tmp/error.rb"

    sed 's/sha256 "[0-9a-f]*"/sha256 "not-a-digest"/' "$good" > "$tmp/baddigest.rb"
    refuses "a malformed digest" "$tmp/baddigest.rb"

    sed 's|https://downloads.getwhelk.com/|https://example.invalid/|' "$good" > "$tmp/badurl.rb"
    refuses "a url off the download host" "$tmp/badurl.rb"

    refuses "a cask for a different version" "$good" "1.0.1"

    sed 's|/apple/live/|/apple/beta/|' "$good" > "$tmp/beta.rb"
    refuses "a cask that names a beta download" "$tmp/beta.rb" "1.0.0"

    local bare="$tmp/tap.git" clone="$tmp/verify"
    git init --quiet --bare "$bare"

    if publish "file://$bare" "$good" 1.0.0 > "$tmp/first.log" 2>&1; then
        echo "  ok   the first publish returns success"
    else
        echo "  FAIL the first publish returns success"
        cat "$tmp/first.log"
        failures=$((failures + 1))
    fi

    git clone --quiet "file://$bare" "$clone" 2>/dev/null || true
    if [ -f "$clone/$CASK_PATH" ] && diff -q "$good" "$clone/$CASK_PATH" >/dev/null; then
        echo "  ok   the cask arrives in an empty tap"
    else
        echo "  FAIL the cask arrives in an empty tap"
        failures=$((failures + 1))
    fi

    if grep -q "Published $CASK_PATH" "$tmp/first.log"; then
        echo "  ok   and it says so rather than claiming nothing to do"
    else
        echo "  FAIL and it says so rather than claiming nothing to do"
        cat "$tmp/first.log"
        failures=$((failures + 1))
    fi

    if publish "file://$bare" "$good" 1.0.0 > "$tmp/second.log" 2>&1 &&
        grep -q "already carries this cask" "$tmp/second.log"; then
        echo "  ok   publishing the same cask twice is a no-op"
    else
        echo "  FAIL publishing the same cask twice is a no-op"
        cat "$tmp/second.log"
        failures=$((failures + 1))
    fi

    local next="$tmp/next.rb"
    sed -e 's/1\.0\.0/1.0.1/g' "$good" > "$next"
    if publish "file://$bare" "$next" 1.0.1 > "$tmp/third.log" 2>&1; then
        rm -rf "$clone"
        git clone --quiet "file://$bare" "$clone" 2>/dev/null || true
        if diff -q "$next" "$clone/$CASK_PATH" >/dev/null; then
            echo "  ok   a new version replaces the old one"
        else
            echo "  FAIL a new version replaces the old one"
            failures=$((failures + 1))
        fi
    else
        echo "  FAIL a new version replaces the old one"
        cat "$tmp/third.log"
        failures=$((failures + 1))
    fi

    if [ "$failures" -eq 0 ]; then
        echo "publish-cask self-test clean"
        return 0
    fi
    echo "publish-cask self-test failed"
    return 1
}

remote_default_branch() {
    git ls-remote --symref "$1" HEAD 2>/dev/null |
        awk '$1 == "ref:" { sub("refs/heads/", "", $2); print $2; exit }'
}

publish() {
    local url="$1" cask_file="$2" version="$3"
    local work branch published
    work="$(mktemp -d)"
    trap "rm -rf '$work'" RETURN

    branch="$(remote_default_branch "$url")"

    if ! git clone --depth 1 --quiet "$url" "$work/tap"; then
        echo "::error::cannot clone $TAP_REPO, and the reason is above. If it is authentication, WHELK_TAP_TOKEN needs Contents: read and write on that repository and must not have expired." >&2
        return 1
    fi

    mkdir -p "$work/tap/Casks"
    cp "$cask_file" "$work/tap/$CASK_PATH"

    local tap="$work/tap"

    if [ -z "$branch" ]; then
        branch="$(git -C "$tap" symbolic-ref --short HEAD 2>/dev/null || echo main)"
    fi
    git -C "$tap" checkout --quiet -B "$branch"

    git -C "$tap" -c user.name="Whelk Release" -c user.email="noreply@getwhelk.com" \
        add "$CASK_PATH"
    if git -C "$tap" diff --cached --quiet; then
        echo "::notice::$TAP_REPO already carries this cask for $version. Nothing to push."
        return 0
    fi

    git -C "$tap" -c user.name="Whelk Release" -c user.email="noreply@getwhelk.com" \
        commit --quiet --message "$(commit_subject "$version")"
    if ! git -C "$tap" push --quiet origin "HEAD:refs/heads/$branch"; then
        echo "::error::cannot push to $TAP_REPO, and the reason is above. If it is authentication, WHELK_TAP_TOKEN needs Contents: read and write there." >&2
        return 1
    fi

    git -C "$tap" fetch --quiet --depth 1 origin "$branch"
    published="$(git -C "$tap" show "FETCH_HEAD:$CASK_PATH" 2>/dev/null || true)"
    if [ "$published" != "$(cat "$cask_file")" ]; then
        echo "::error::$TAP_REPO $branch:$CASK_PATH does not match the cask that was built, so brew install would serve something else." >&2
        return 1
    fi

    echo "::notice::Published $CASK_PATH to $TAP_REPO ($branch) for $version. \`brew install --cask whelk\` serves it."
    return 0
}

if [ "${1:-}" = "--self-test" ]; then
    self_test
    exit $?
fi

CASK_FILE="${1:-}"
VERSION="${2:-}"

if [ -z "$CASK_FILE" ] || [ -z "$VERSION" ]; then
    usage
    exit 2
fi

if [ ! -f "$CASK_FILE" ]; then
    echo "::error::no cask at $CASK_FILE, so there is nothing to publish. Run render-cask.py first." >&2
    exit 1
fi

if ! cask_is_publishable "$CASK_FILE" "$VERSION"; then
    echo "::error::$CASK_FILE is not a publishable cask for $VERSION: it must declare cask \"whelk\", a 64-character sha256, a url on downloads.getwhelk.com, and the version this release is. Publishing it would replace a working tap with a broken or stale one." >&2
    exit 1
fi

if [ -z "${WHELK_TAP_TOKEN:-}" ]; then
    echo "::notice::WHELK_TAP_TOKEN is not set, so the cask was not published to $TAP_REPO and \`brew install --cask whelk\` will not see this version. The GitHub release still carries whelk.rb. Mint a fine-grained PAT with Contents: read and write on $TAP_REPO and add it as WHELK_TAP_TOKEN."
    exit 0
fi

publish "https://x-access-token:${WHELK_TAP_TOKEN}@github.com/${TAP_REPO}.git" \
    "$CASK_FILE" "$VERSION"
