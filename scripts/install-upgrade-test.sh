#!/bin/sh
set -eu

usage() {
    printf 'Usage: scripts/install-upgrade-test.sh <channel>\n' >&2
    printf 'It installs Whelk Server from <channel> with site/install.sh into a new\n' >&2
    printf 'temporary HOME, then installs the live release and updates it to <channel>.\n' >&2
    printf 'Set WHELK_EXPECT_BUILD to the build number that <channel> must serve.\n' >&2
    exit 2
}

[ "$#" -eq 1 ] || usage
CHANNEL=$1
case "$CHANNEL" in
    live | beta | nightly) ;;
    *) usage ;;
esac

ROOT=$(cd "$(dirname "$0")/.." && pwd)
INSTALLER="$ROOT/site/install.sh"
DOWNLOADS="https://downloads.getwhelk.com"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/whelk-install-test.XXXXXX")
REAL_PATH=$PATH

say() {
    printf 'install-test: %s\n' "$*"
}

fail() {
    printf 'install-test: FAIL: %s\n' "$*" >&2
    for log in "$WORK"/*/state/server.log "$WORK"/*/state/calls.log; do
        [ -f "$log" ] || continue
        printf '\n--- %s (last 40 lines)\n' "$log" >&2
        tail -n 40 "$log" >&2
    done
    exit 1
}

stop_all() {
    for pidfile in "$WORK"/*/state/pid; do
        [ -f "$pidfile" ] || continue
        kill "$(cat "$pidfile")" 2>/dev/null || true
    done
}

cleanup() {
    stop_all
    chmod -R u+w "$WORK" 2>/dev/null || true
    rm -rf "$WORK"
}
trap cleanup EXIT
trap 'exit 1' INT TERM

platform() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$os" in
        Darwin)
            KIND=server-macos
            CLI_ASSET=whelk-cli-macos
            ;;
        Linux)
            KIND=server-linux
            case "$arch" in
                x86_64 | amd64) CLI_ASSET=whelk-cli-linux-x86_64 ;;
                aarch64 | arm64) CLI_ASSET=whelk-cli-linux-aarch64 ;;
                *) fail "Whelk Server publishes no CLI for Linux $arch." ;;
            esac
            ;;
        *) fail "Whelk Server runs on macOS and Linux, and this machine is $os." ;;
    esac
}

pointer_version() {
    curl -fsS --max-time 30 "$DOWNLOADS/$KIND/$1/latest.json" |
        python3 -c 'import json, sys; print(json.load(sys.stdin)["version"])'
}

pointer_names_cli() {
    curl -fsS --max-time 30 "$DOWNLOADS/$KIND/$1/latest.json" | grep -q "\"$CLI_ASSET\""
}

free_port() {
    python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()'
}

write_service_shim() {
    cat > "$1/whelk-test-service" <<'SHIM'
#!/bin/sh
set -eu
STATE=${WHELK_TEST_STATE:?the install test sets WHELK_TEST_STATE}

binary_path() {
    unit="$HOME/.config/systemd/user/whelk-server.service"
    plist="$HOME/Library/LaunchAgents/com.whelk.server.plist"
    if [ -f "$unit" ]; then
        sed -n 's/^ExecStart=//p' "$unit" | head -1
    elif [ -f "$plist" ]; then
        sed -n 's/.*exec "\([^"]*\)".*/\1/p' "$plist" | head -1
    fi
}

running() {
    [ -f "$STATE/pid" ] && kill -0 "$(cat "$STATE/pid")" 2>/dev/null
}

stop() {
    running || { rm -f "$STATE/pid"; return 0; }
    pid=$(cat "$STATE/pid")
    kill "$pid" 2>/dev/null || true
    waited=0
    while kill -0 "$pid" 2>/dev/null && [ "$waited" -lt 100 ]; do
        sleep 0.1
        waited=$((waited + 1))
    done
    rm -f "$STATE/pid"
}

start() {
    stop
    binary=$(binary_path)
    [ -n "$binary" ] && [ -x "$binary" ] || {
        printf 'whelk-test-service: the installer wrote no service that names a binary.\n' >&2
        exit 1
    }
    (
        set -a
        . "$HOME/.config/whelk/server.env"
        set +a
        cd "$HOME"
        exec "$binary"
    ) >> "$STATE/server.log" 2>&1 < /dev/null &
    printf '%s\n' "$!" > "$STATE/pid"
}

case "${1:-}" in
    start) start ;;
    stop) stop ;;
    running) running ;;
    path) binary_path ;;
    *) exit 2 ;;
esac
SHIM

    cat > "$1/systemctl" <<'SHIM'
#!/bin/sh
printf 'systemctl %s\n' "$*" >> "$WHELK_TEST_STATE/calls.log"
[ "${1:-}" = "--user" ] && shift
case "${1:-}" in
    restart | start) exec whelk-test-service start ;;
    stop) exec whelk-test-service stop ;;
    is-active)
        if whelk-test-service running; then echo active; else echo inactive; exit 3; fi
        ;;
    show)
        path=$(whelk-test-service path)
        printf '{ path=%s ; argv[]=%s ; }\n' "$path" "$path"
        ;;
    *) exit 0 ;;
esac
SHIM

    cat > "$1/launchctl" <<'SHIM'
#!/bin/sh
printf 'launchctl %s\n' "$*" >> "$WHELK_TEST_STATE/calls.log"
case "${1:-}" in
    bootstrap | kickstart) exec whelk-test-service start ;;
    bootout) exec whelk-test-service stop ;;
    print) whelk-test-service running || exit 113 ;;
    *) exit 0 ;;
esac
SHIM

    cat > "$1/sudo" <<'SHIM'
#!/bin/sh
printf 'sudo %s\n' "$*" >> "$WHELK_TEST_STATE/calls.log"
printf 'sudo: the install test refuses each privileged step.\n' >&2
exit 1
SHIM

    cat > "$1/loginctl" <<'SHIM'
#!/bin/sh
printf 'loginctl %s\n' "$*" >> "$WHELK_TEST_STATE/calls.log"
exit 1
SHIM

    chmod 755 "$1"/*
}

new_scenario() {
    SCENARIO="$WORK/$1"
    mkdir -p "$SCENARIO/home/.config/whelk" "$SCENARIO/state" "$SCENARIO/bin" "$SCENARIO/workspace"
    write_service_shim "$SCENARIO/bin"
    PORT=$(free_port)
    TOKEN=$(openssl rand -hex 32)
    env_file="$SCENARIO/home/.config/whelk/server.env"
    : > "$env_file"
    chmod 600 "$env_file"
    {
        printf 'WHELK_SERVER_TOKEN=%s\n' "$TOKEN"
        printf 'WHELK_SERVER_HOST=127.0.0.1\n'
        printf 'WHELK_SERVER_PORT=%s\n' "$PORT"
        printf 'WHELK_HEALTHZ=1\n'
        printf 'WHELK_DISCOVERY=0\n'
    } >> "$env_file"
}

in_scenario() {
    env -u SUDO_USER -u XDG_CONFIG_HOME -u XDG_DATA_HOME -u XDG_STATE_HOME -u WHELK_SERVER \
        HOME="$SCENARIO/home" \
        PATH="$SCENARIO/bin:$SCENARIO/home/.local/bin:$REAL_PATH" \
        WHELK_TEST_STATE="$SCENARIO/state" \
        "$@" < /dev/null
}

install_from() {
    say "$SCENARIO: site/install.sh from the $1 channel, port $PORT."
    in_scenario env WHELK_SERVER_CHANNEL="$1" sh "$INSTALLER" \
        --host 127.0.0.1 --workspace "$SCENARIO/workspace" ||
        fail "site/install.sh from the $1 channel stopped. Its output is above."
}

update_to() {
    say "$SCENARIO: whelk server update to the $1 channel."
    in_scenario env WHELK_SERVER_CHANNEL="$1" "$SCENARIO/home/.local/bin/whelk" server update ||
        fail "whelk server update to the $1 channel stopped. Its output is above."
}

wait_healthy() {
    tries=0
    while [ "$tries" -lt 60 ]; do
        code=$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "http://127.0.0.1:$PORT/healthz" || true)
        [ "$code" = 200 ] && return 0
        sleep 1
        tries=$((tries + 1))
    done
    fail "Whelk Server in $SCENARIO did not answer /healthz on port $PORT in 60 seconds."
}

served_version() {
    curl -fsS --max-time 5 -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:$PORT/app" |
        python3 -c 'import json, sys; print(json.load(sys.stdin)["version"])'
}

expect_serves() {
    wait_healthy
    got=$(served_version) || fail "Whelk Server in $SCENARIO answered /healthz and not /app."
    want=${1%%-*}
    [ "$got" = "$want" ] || fail "Whelk Server in $SCENARIO serves $got, and the $2 channel names $1."
    say "$SCENARIO: Whelk Server $got answers /healthz and /app."
}

check_expected_build() {
    [ -n "${WHELK_EXPECT_BUILD:-}" ] || return 0
    case "$1" in
        "$WHELK_EXPECT_BUILD".*) ;;
        *) fail "the $CHANNEL channel names $1, and this run built $WHELK_EXPECT_BUILD. The release lane did not publish the build under test." ;;
    esac
}

stop_scenario() {
    in_scenario whelk-test-service stop
}

platform
for tool in curl openssl python3 tar; do
    command -v "$tool" >/dev/null 2>&1 || fail "$tool is not on this machine. Install it, then run this again."
done

target=$(pointer_version "$CHANNEL") || fail "could not read the $CHANNEL channel of $KIND."
check_expected_build "$target"
say "the $CHANNEL channel of $KIND serves $target."

new_scenario fresh
install_from "$CHANNEL"
expect_serves "$target" "$CHANNEL"
stop_scenario

if [ "$CHANNEL" = live ]; then
    say "PASS: a fresh install of $target. The channel under test is live, so there is no upgrade to test."
    exit 0
fi
previous=$(pointer_version live) || fail "could not read the live channel of $KIND."
if ! pointer_names_cli live; then
    say "PASS: a fresh install of $target."
    say "SKIP: the live channel of $KIND ($previous) names no $CLI_ASSET, so site/install.sh cannot install it. The upgrade test runs after a live release that carries the CLI."
    exit 78
fi

new_scenario upgrade
install_from live
expect_serves "$previous" live
update_to "$CHANNEL"
expect_serves "$target" "$CHANNEL"
stop_scenario

say "PASS: a fresh install of $target, and an update from live $previous to $target."
