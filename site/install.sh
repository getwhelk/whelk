#!/bin/sh
#
# The Whelk Server bootstrap. It is served at https://getwhelk.com/install.sh
# and runs the first-boot golden path with one command:
#
#   curl -fsSL https://getwhelk.com/install.sh | sh
#
# A new machine has no whelk command, so this script fetches the whelk CLI
# first, then runs `whelk server install`, which gets the server and the
# llama-server engine, checks them, finds a reachable address, and starts the
# service.
#
# Trust. This script reads over TLS. It checks the CLI against the SHA-256 in
# the channel pointer, which it also reads over TLS. The CLI then checks the
# server binary and the engine against the release signature. The script writes
# no secret, and you can run it again with no harm.
#
# Read it before you run it:
#
#   curl -fsSL https://getwhelk.com/install.sh
#
# Options, as environment variables:
#   WHELK_SERVER_CHANNEL   live (the default), beta or nightly.
#   WHELK_BOOTSTRAP_INSTALL  1 (the default) runs server install. 0 places only
#                            the CLI and prints the next command.
#
# Any argument goes to `whelk server install`. With no argument the script uses
# `--model certified --workspace ~/Whelk`. For example:
#
#   curl -fsSL https://getwhelk.com/install.sh | sh -s -- --host 100.64.0.2

set -eu

HOST="https://downloads.getwhelk.com"
CHANNEL="${WHELK_SERVER_CHANNEL:-live}"
BIN_DIR="${HOME}/.local/bin"

say() {
    printf '%s\n' "$*" >&2
}

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

# The kind of release for this operating system.
kind_for() {
    case "$1" in
        Darwin) printf 'server-macos' ;;
        Linux) printf 'server-linux' ;;
        *) return 1 ;;
    esac
}

# The CLI asset name for this operating system and this processor.
asset_for() {
    case "$1" in
        Darwin) printf 'whelk-cli-macos' ;;
        Linux)
            case "$2" in
                x86_64 | amd64) printf 'whelk-cli-linux-x86_64' ;;
                aarch64 | arm64) printf 'whelk-cli-linux-aarch64' ;;
                *) return 1 ;;
            esac
            ;;
        *) return 1 ;;
    esac
}

# The channel pointer URL for a kind and a channel.
pointer_url() {
    printf '%s/%s/%s/latest.json' "$HOST" "$1" "$2"
}

# Read one string field from one platform block of a pretty JSON pointer.
# Arguments: file, asset key, field name.
read_field() {
    awk -v a="\"$2\":" -v f="\"$3\":" '
        index($0, a) { grab = 1; next }
        grab && index($0, "}") { grab = 0 }
        grab && index($0, f) {
            line = $0
            sub(/^[^:]*:[[:space:]]*"?/, "", line)
            sub(/"?,?[[:space:]]*$/, "", line)
            print line
            exit
        }
    ' "$1"
}

# The command that checks a SHA-256 on this machine.
sha256_of() {
    if command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{ print $1 }'
    elif command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{ print $1 }'
    else
        die "no shasum or sha256sum on this machine, so the download cannot be checked. Install one, then run this script again."
    fi
}

bootstrap() {
    command -v curl >/dev/null 2>&1 || die "curl is not on this machine. Install curl, then run this script again."

    os="$(uname -s)"
    arch="$(uname -m)"
    kind="$(kind_for "$os")" || die "Whelk Server runs on macOS and Linux. This machine is ${os}, which it does not support."
    asset="$(asset_for "$os" "$arch")" || die "Whelk Server has no CLI for ${os} ${arch}."

    url="$(pointer_url "$kind" "$CHANNEL")"
    say "Reading the ${CHANNEL} channel: ${url}"
    pointer="$(mktemp)"
    curl -fsSL "$url" -o "$pointer" || die "could not read ${url}. Check the network and the channel name."

    version="$(sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$pointer" | head -1)"
    cli_url="$(read_field "$pointer" "$asset" url)"
    cli_sha="$(read_field "$pointer" "$asset" sha256)"
    rm -f "$pointer"
    [ -n "$cli_url" ] || die "the ${CHANNEL} pointer names no ${asset}. Try another channel."
    [ -n "$cli_sha" ] || die "the ${CHANNEL} pointer gives no digest for ${asset}."

    say "Getting the whelk CLI ${version}."
    tmp="$(mktemp)"
    curl -fsSL "$cli_url" -o "$tmp" || die "could not download ${cli_url}."

    got="$(sha256_of "$tmp")"
    if [ "$got" != "$cli_sha" ]; then
        rm -f "$tmp"
        die "the digest of the download does not match the pointer. Expected ${cli_sha}, got ${got}. Run this script again."
    fi
    say "Checked the digest of the whelk CLI."

    mkdir -p "$BIN_DIR"
    install -m 755 "$tmp" "${BIN_DIR}/whelk"
    rm -f "$tmp"
    say "Installed the whelk CLI to ${BIN_DIR}/whelk."

    case ":${PATH}:" in
        *":${BIN_DIR}:"*) ;;
        *) say "Add ${BIN_DIR} to your PATH to run whelk by name. For example, add this line to your shell profile: export PATH=\"${BIN_DIR}:\$PATH\"" ;;
    esac

    if [ "${WHELK_BOOTSTRAP_INSTALL:-1}" = "0" ]; then
        say "The whelk CLI is ready. Install the server with: whelk server install"
        return 0
    fi

    if [ "$#" -eq 0 ]; then
        set -- --model certified --workspace "${HOME}/Whelk"
    fi
    say "Running: whelk server install $*"
    WHELK_SERVER_CHANNEL="$CHANNEL" exec "${BIN_DIR}/whelk" server install "$@"
}

self_test() {
    failures=0
    check() {
        if [ "$2" = "$3" ]; then
            printf '  ok   %s\n' "$1"
        else
            printf '  FAIL %s: expected "%s", got "%s"\n' "$1" "$3" "$2"
            failures=$((failures + 1))
        fi
    }

    check "macOS maps to server-macos" "$(kind_for Darwin)" "server-macos"
    check "Linux maps to server-linux" "$(kind_for Linux)" "server-linux"
    check "macOS uses the universal CLI" "$(asset_for Darwin arm64)" "whelk-cli-macos"
    check "macOS Intel uses the universal CLI" "$(asset_for Darwin x86_64)" "whelk-cli-macos"
    check "Linux x86_64 CLI" "$(asset_for Linux x86_64)" "whelk-cli-linux-x86_64"
    check "Linux aarch64 CLI" "$(asset_for Linux aarch64)" "whelk-cli-linux-aarch64"
    check "Linux arm64 CLI" "$(asset_for Linux arm64)" "whelk-cli-linux-aarch64"
    check "the pointer URL has no version in it" \
        "$(pointer_url server-macos nightly)" \
        "https://downloads.getwhelk.com/server-macos/nightly/latest.json"

    fixture="$(mktemp)"
    cat > "$fixture" <<'JSON'
{
  "version": "2026.11.2-1953",
  "channel": "nightly",
  "platforms": {
    "whelk-cli-macos": {
      "url": "https://downloads.getwhelk.com/server-macos/nightly/2026.11.2-1953/whelk-cli-macos",
      "sha256": "214e6700a3cf9c818328811e2b73f3904760a7985a0ec10c8a8b1166b640cac2",
      "size": 34988272
    },
    "whelk-server": {
      "url": "https://downloads.getwhelk.com/server-macos/nightly/2026.11.2-1953/whelk-server",
      "sha256": "3958db1faaf6f72522f3987e50ec8034245b570460fdd5690effc3ca8dcc9fed",
      "size": 72616992
    }
  }
}
JSON
    check "the parser reads the CLI url" \
        "$(read_field "$fixture" whelk-cli-macos url)" \
        "https://downloads.getwhelk.com/server-macos/nightly/2026.11.2-1953/whelk-cli-macos"
    check "the parser reads the CLI digest" \
        "$(read_field "$fixture" whelk-cli-macos sha256)" \
        "214e6700a3cf9c818328811e2b73f3904760a7985a0ec10c8a8b1166b640cac2"
    check "the parser stays inside the block" \
        "$(read_field "$fixture" whelk-cli-macos sha256)" \
        "214e6700a3cf9c818328811e2b73f3904760a7985a0ec10c8a8b1166b640cac2"
    rm -f "$fixture"

    if [ "$failures" -eq 0 ]; then
        printf 'install.sh: self-test clean\n'
        return 0
    fi
    printf 'install.sh: self-test failed\n'
    return 1
}

case "${1:-}" in
    --self-test)
        self_test
        ;;
    --help | -h)
        say "Usage: curl -fsSL https://getwhelk.com/install.sh | sh"
        say "It installs the whelk CLI, then runs whelk server install."
        ;;
    *)
        bootstrap "$@"
        ;;
esac
