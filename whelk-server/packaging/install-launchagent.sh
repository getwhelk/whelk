#!/bin/sh

set -eu

LABEL="com.whelk.server"
AGENT_DIR="$HOME/Library/LaunchAgents"
PLIST="$AGENT_DIR/$LABEL.plist"
ENV_DIR="$HOME/.config/whelk"
ENV_FILE="$ENV_DIR/server.env"
LOG_DIR="$HOME/Library/Logs/Whelk"
HERE=$(cd "$(dirname "$0")" && pwd)

OLD_LABEL="com.whelk.daemon"
OLD_PLIST="$AGENT_DIR/$OLD_LABEL.plist"
OLD_ENV_FILE="$ENV_DIR/daemon.env"

WORK_USER="_whelkwork"
WORK_HOME="/private/var/_whelkwork"
WORK_RULE="/etc/sudoers.d/whelk-work"
WORK_MARK="Created by the Whelk Server installer"
WORK_GRANTS="$HOME/Library/Application Support/Whelk/work-user-grants"
WORK_ENTRY="user:$WORK_USER allow list,add_file,search,delete,add_subdirectory,delete_child,readattr,writeattr,readextattr,writeextattr,readsecurity,read,write,append,execute"

work_rule() {
    printf '%s ALL = (%s) NOPASSWD: ALL\n' "$1" "$WORK_USER"
    printf 'Defaults>%s !syslog, !logfile, !log_allowed\n' "$WORK_USER"
}

work_rule_self_test() {
    staged=$(mktemp "${TMPDIR:-/tmp}/whelk-work-rule.XXXXXX")
    work_rule "$(id -un)" > "$staged"
    cat "$staged"
    if ! /usr/sbin/visudo -cf "$staged" >/dev/null; then
        rm -f "$staged"
        printf 'error: visudo refused the work rule.\n' >&2
        exit 1
    fi
    rm -f "$staged"
    printf 'self-test: the work rule passes visudo.\n'
    exit 0
}

work_user_exists() {
    dscl . -read "/Users/$WORK_USER" UniqueID >/dev/null 2>&1
}

work_user_is_ours() {
    dscl . -read "/Users/$WORK_USER" Comment 2>/dev/null | grep -q "$WORK_MARK"
}

work_user_ready() {
    work_user_exists && work_user_is_ours && [ -d "$WORK_HOME" ] &&
        sudo -n -u "$WORK_USER" /usr/bin/true >/dev/null 2>&1
}

refuse_foreign_work_user() {
    printf 'error: a user named %s already exists, and this installer did not create it.\n' "$WORK_USER" >&2
    printf 'Whelk Server leaves that user alone. Remove or rename it, then run this installer again.\n' >&2
    exit 1
}

setup_work_user() {
    if work_user_ready; then
        printf 'The work user %s is ready.\n' "$WORK_USER"
        return 0
    fi
    if work_user_exists && ! work_user_is_ours; then
        refuse_foreign_work_user
    fi
    printf '\nWhelk Server runs Work commands as a separate user, %s.\n' "$WORK_USER"
    printf 'That user has its own home and temp folder, and no login.\n'
    printf 'The installer creates it and adds one sudo rule: %s may run\n' "$(id -un)"
    printf 'commands as %s only. This step needs administrator rights,\n' "$WORK_USER"
    printf 'so sudo asks for your password once.\n\n'
    status=0
    sudo /bin/sh -s -- "$WORK_USER" "$WORK_HOME" "$WORK_RULE" "$(work_rule "$(id -un)")" "$WORK_MARK" <<'ROOT' || status=$?
set -eu
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
user=$1
home=$2
rule=$3
rule_text=$4
mark=$5
ours() {
    dscl . -read "$1" Comment 2>/dev/null | grep -q "$mark"
}
if dscl . -read "/Users/$user" >/dev/null 2>&1; then
    ours "/Users/$user" || exit 3
fi
if dscl . -read "/Groups/$user" >/dev/null 2>&1; then
    ours "/Groups/$user" || exit 3
fi
if ! dscl . -read "/Users/$user" >/dev/null 2>&1; then
    uids=$(dscl . -list /Users UniqueID | awk '{print $2}')
    gids=$(dscl . -list /Groups PrimaryGroupID | awk '{print $2}')
    id=""
    n=499
    while [ "$n" -ge 400 ]; do
        if ! printf '%s\n' "$uids" "$gids" | grep -qx "$n"; then
            id=$n
            break
        fi
        n=$((n - 1))
    done
    [ -n "$id" ] || exit 4
    if ! dscl . -read "/Groups/$user" >/dev/null 2>&1; then
        dscl . -create "/Groups/$user"
        dscl . -create "/Groups/$user" Comment "$mark"
        dscl . -create "/Groups/$user" PrimaryGroupID "$id"
        dscl . -create "/Groups/$user" RealName "Whelk Work"
        dscl . -create "/Groups/$user" Password '*'
    fi
    gid=$(dscl . -read "/Groups/$user" PrimaryGroupID | awk '{print $2}')
    dscl . -create "/Users/$user"
    dscl . -create "/Users/$user" Comment "$mark"
    dscl . -create "/Users/$user" UniqueID "$id"
    dscl . -create "/Users/$user" PrimaryGroupID "$gid"
    dscl . -create "/Users/$user" UserShell /usr/bin/false
    dscl . -create "/Users/$user" NFSHomeDirectory "$home"
    dscl . -create "/Users/$user" RealName "Whelk Work"
    dscl . -create "/Users/$user" Password '*'
    dscl . -create "/Users/$user" IsHidden 1
fi
gid=$(dscl . -read "/Users/$user" PrimaryGroupID | awk '{print $2}')
mkdir -p "$home"
chown "$user:$gid" "$home"
chmod 700 "$home"
staged=$(mktemp /tmp/whelk-work-rule.XXXXXX)
printf '%s\n' "$rule_text" > "$staged"
if ! visudo -cf "$staged" >/dev/null; then
    rm -f "$staged"
    exit 5
fi
if ! cmp -s "$staged" "$rule"; then
    install -m 0440 -o root -g wheel "$staged" "$rule"
fi
rm -f "$staged"
ROOT
    case "$status" in
        0) ;;
        3) refuse_foreign_work_user ;;
        4)
            printf 'error: no free user id between 400 and 499, so %s was not created.\n' "$WORK_USER" >&2
            printf 'Free one of those ids, then run this installer again.\n' >&2
            exit 1
            ;;
        *)
            printf 'The work user was not set up (sudo or a step stopped with status %s).\n' "$status" >&2
            printf 'The server still runs, and Work commands run as %s inside the sandbox.\n' "$(id -un)" >&2
            printf 'A tool that ignores TMPDIR, such as a Swift build, cannot write its temp files.\n' >&2
            printf 'Run this installer again to add the work user.\n' >&2
            return 0
            ;;
    esac
    if sudo -n -u "$WORK_USER" /usr/bin/true >/dev/null 2>&1; then
        printf 'The work user %s is ready.\n' "$WORK_USER"
    else
        printf 'warning: %s exists, but sudo does not let %s run commands as it.\n' "$WORK_USER" "$(id -un)" >&2
        printf 'Check that /etc/sudoers includes /private/etc/sudoers.d, then run this installer again.\n' >&2
    fi
}

remove_work_user() {
    if ! work_user_exists && [ ! -e "$WORK_RULE" ]; then
        return 0
    fi
    if work_user_exists && ! work_user_is_ours; then
        printf 'A user named %s exists that this installer did not create. It is left alone.\n' "$WORK_USER"
    fi
    printf 'Removing the work user %s, its sudo rule and its file access.\n' "$WORK_USER"
    printf 'This step needs administrator rights, so sudo asks for your password once.\n'
    status=0
    sudo /bin/sh -s -- "$WORK_USER" "$WORK_HOME" "$WORK_RULE" "$WORK_MARK" "$WORK_GRANTS" "$WORK_ENTRY" "$(id -un)" <<'ROOT' || status=$?
set -u
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
user=$1
home=$2
rule=$3
mark=$4
grants=$5
entry=$6
operator=$7
op_group=$(id -gn "$operator")
ours() {
    dscl . -read "$1" Comment 2>/dev/null | grep -q "$mark"
}
if [ -f "$grants" ] && dscl . -read "/Users/$user" >/dev/null 2>&1; then
    tab=$(printf '\t')
    while IFS="$tab" read -r kind inode owner path; do
        [ -n "$path" ] && [ -d "$path" ] || continue
        case "$kind" in
            rw)
                find -P "$path" -user "$user" -exec chown -h "$operator:$op_group" {} + 2>/dev/null
                find -P "$path" \( -type d -o -type f \) -exec chmod -h -a "$entry" {} + 2>/dev/null
                ;;
            rx) find -P "$path" \( -type d -o -type f \) -exec chmod -h -a "$entry" {} + 2>/dev/null ;;
            search) chmod -h -a "$entry" "$path" 2>/dev/null ;;
        esac
    done < "$grants"
fi
rm -f "$rule"
if ours "/Users/$user"; then
    dscl . -delete "/Users/$user"
    rm -rf "$home"
fi
if ours "/Groups/$user"; then
    dscl . -delete "/Groups/$user"
fi
ROOT
    if [ "$status" -ne 0 ]; then
        printf 'The work user was not removed (status %s). Run the uninstall again.\n' "$status" >&2
        return 0
    fi
    rm -f "$WORK_GRANTS"
    printf 'Removed the work user and its sudo rule.\n'
}

stop_agent() {
    launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
    waited=0
    while [ "$waited" -lt 50 ] &&
        launchctl print "gui/$(id -u)/$LABEL" >/dev/null 2>&1; do
        sleep 0.1
        waited=$((waited + 1))
    done
}

start_agent() {
    attempt=0
    while [ "$attempt" -lt 4 ]; do
        if launchctl bootstrap "gui/$(id -u)" "$PLIST" 2>/dev/null; then
            return 0
        fi
        sleep 0.5
        attempt=$((attempt + 1))
    done
    launchctl bootstrap "gui/$(id -u)" "$PLIST"
}

migrate_from_old_name() {
    if [ -f "$OLD_PLIST" ]; then
        printf 'Found an install under the previous name (%s). Moving it.\n' "$OLD_LABEL"
        launchctl bootout "gui/$(id -u)/$OLD_LABEL" 2>/dev/null || true
        waited=0
        while [ "$waited" -lt 50 ] &&
            launchctl print "gui/$(id -u)/$OLD_LABEL" >/dev/null 2>&1; do
            sleep 0.1
            waited=$((waited + 1))
        done
        rm -f "$OLD_PLIST"
    fi

    if [ -f "$OLD_ENV_FILE" ] && [ ! -f "$ENV_FILE" ]; then
        tmp="$ENV_FILE.tmp.$$"
        : > "$tmp"
        chmod 600 "$tmp"
        sed 's/^\([# ]*\)WHELK_DAEMON_/\1WHELK_SERVER_/' "$OLD_ENV_FILE" > "$tmp"
        mv "$tmp" "$ENV_FILE"
        rm -f "$OLD_ENV_FILE"
        printf 'Moved %s to %s, keeping your token.\n' "$OLD_ENV_FILE" "$ENV_FILE"
    fi
}

if [ "${1:-}" = "--self-test" ]; then
    work_rule_self_test
fi

if [ "${1:-}" = "--uninstall" ]; then
    stop_agent
    rm -f "$PLIST"
    launchctl bootout "gui/$(id -u)/$OLD_LABEL" 2>/dev/null || true
    rm -f "$OLD_PLIST"
    remove_work_user
    printf 'Removed the LaunchAgent. Your configuration in %s is untouched.\n' "$ENV_FILE"
    printf 'Delete it yourself if you want the token gone.\n'
    exit 0
fi

# The binary: the one named on the command line, else the one downloaded
# beside this installer, else one on PATH, else a build from a clone.
if [ -n "${1:-}" ]; then
    BINARY="$1"
elif [ -x "$HERE/whelk-server" ]; then
    BINARY="$HERE/whelk-server"
elif command -v whelk-server >/dev/null 2>&1; then
    BINARY="$(command -v whelk-server)"
else
    BINARY="$HERE/../../target/release/whelk-server"
fi
if [ ! -x "$BINARY" ]; then
    printf 'error: no Whelk Server binary at %s\n' "$BINARY" >&2
    printf 'Download whelk-server for macOS from https://getwhelk.com/docs#server, put it\n' >&2
    printf 'beside this installer or on your PATH, and re-run. Or name one:\n' >&2
    printf '  ./install-launchagent.sh /path/to/whelk-server\n' >&2
    exit 1
fi
if [ ! -f "$HERE/server.env.example" ]; then
    printf 'error: server.env.example is not beside this installer.\n' >&2
    printf 'It is published beside the server binary; download it to %s and re-run.\n' "$HERE" >&2
    exit 1
fi
BINARY=$(cd "$(dirname "$BINARY")" && pwd)/$(basename "$BINARY")

migrate_from_old_name

mkdir -p "$AGENT_DIR" "$ENV_DIR" "$LOG_DIR"

if [ -f "$ENV_FILE" ]; then
    printf 'Keeping your existing %s\n' "$ENV_FILE"
else
    cp "$HERE/server.env.example" "$ENV_FILE"
    chmod 600 "$ENV_FILE"
    token=$(openssl rand -hex 32)
    tmp="$ENV_FILE.tmp.$$"
    : > "$tmp"
    chmod 600 "$tmp"
    sed "s|^WHELK_SERVER_TOKEN=$|WHELK_SERVER_TOKEN=$token|" "$ENV_FILE" > "$tmp"
    mv "$tmp" "$ENV_FILE"
    printf 'Wrote %s with a fresh token.\n' "$ENV_FILE"
fi

setup_work_user

WORKING_DIR="$HOME"

tmp="$PLIST.tmp.$$"
sed \
    -e "s|__BINARY__|$BINARY|g" \
    -e "s|__WORKING_DIR__|$WORKING_DIR|g" \
    -e "s|__LOG_DIR__|$LOG_DIR|g" \
    "$HERE/$LABEL.plist" > "$tmp"

if ! plutil -lint "$tmp" >/dev/null; then
    printf 'error: the generated plist is not valid. Left it at %s to look at.\n' "$tmp" >&2
    exit 1
fi
if grep -q '__[A-Z_]*__' "$tmp"; then
    printf 'error: a placeholder was left unfilled in %s:\n' "$tmp" >&2
    grep -o '__[A-Z_]*__' "$tmp" | sort -u >&2
    exit 1
fi
if ! grep -q "\. \"\$HOME/.config/whelk/$(basename "$ENV_FILE")\"" "$tmp"; then
    printf 'error: the plist does not source %s.\n' "$ENV_FILE" >&2
    printf 'It sources this instead:\n' >&2
    grep -o '\. "[^"]*\.env"' "$tmp" >&2
    printf 'The server would start with no token. Fix %s.\n' "$HERE/$LABEL.plist" >&2
    rm -f "$tmp"
    exit 1
fi
mv "$tmp" "$PLIST"

stop_agent
start_agent

printf '\nWhelk Server runs at login and restarts if it stops.\n\n'
printf '  binary   %s\n' "$BINARY"
ENGINE="$(dirname "$BINARY")/whelk-llama/llama-server"
if [ -x "$ENGINE" ]; then
    printf '  engine   %s\n' "$ENGINE"
else
    printf '  engine   none at %s. Whelk Server serves a GGUF model with it,\n' "$ENGINE"
    printf '           so unpack %s beside the binary.\n' "whelk-llama-macos.tar.gz"
fi
printf '  config   %s\n' "$ENV_FILE"
printf '  log      %s/whelk-server.log\n\n' "$LOG_DIR"
printf 'This is a LaunchAgent, so it runs only while this account is logged in,\n'
printf 'and that is on purpose. The server runs an agent against your files and\n'
printf 'reads your login keychain, so it runs as you rather than as a root\n'
printf 'LaunchDaemon with a larger reach. A Mac that logs out or reaches the login\n'
printf 'window stops it. To keep the server always on, you must keep this\n'
printf 'account logged in. You must also stop system sleep:\n'
printf '  sudo pmset -a sleep 0 disksleep 0 womp 1\n'
printf 'This installer does not change your power settings. It does not change\n'
printf 'FileVault. FileVault on makes the Mac wait for you to unlock it by hand\n'
printf 'after a reboot. The server starts again only after you unlock the Mac.\n'
printf 'FileVault off with automatic login lets the server start again after a\n'
printf 'reboot. The Mac then does not encrypt the disk at rest. You choose.\n\n'
printf 'It listens on loopback, which your phone cannot reach. Set\n'
printf 'WHELK_SERVER_HOST in the config to your VPN address, then restart it:\n'
printf '  launchctl kickstart -k gui/%s/%s\n\n' "$(id -u)" "$LABEL"
printf 'Check it is up:\n'
printf '  curl -H "Authorization: Bearer $WHELK_SERVER_TOKEN" http://127.0.0.1:41235/app\n'
