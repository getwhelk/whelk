#!/bin/sh

set -eu

UNIT_NAME="whelk-server.service"

manager_config_home() {
    value=$(systemctl --user show-environment 2>/dev/null \
        | sed -n 's/^XDG_CONFIG_HOME=//p' | head -1)
    if [ -n "$value" ]; then
        printf '%s' "$value"
    else
        printf '%s' "$HOME/.config"
    fi
}
CONFIG_HOME=$(manager_config_home)
UNIT_DIR="$CONFIG_HOME/systemd/user"
UNIT="$UNIT_DIR/$UNIT_NAME"
ENV_DIR="$CONFIG_HOME/whelk"
ENV_FILE="$ENV_DIR/server.env"
HERE=$(cd "$(dirname "$0")" && pwd)

if ! command -v systemctl >/dev/null 2>&1; then
    printf 'error: no systemctl on this machine.\n' >&2
    printf 'This installs a systemd user service. On a system without systemd,\n' >&2
    printf 'run the binary yourself and supervise it however you already do.\n' >&2
    exit 1
fi

if [ "${1:-}" = "--uninstall" ]; then
    systemctl --user disable --now "$UNIT_NAME" 2>/dev/null || true
    systemctl --user disable --now whelk-server-update.timer 2>/dev/null || true
    rm -f "$UNIT" "$UNIT_DIR/whelk-server-update.service" "$UNIT_DIR/whelk-server-update.timer"
    systemctl --user daemon-reload 2>/dev/null || true
    printf 'Removed the service. Your configuration in %s is untouched.\n' "$ENV_FILE"
    printf 'Delete it yourself if you want the token gone.\n'
    if command -v loginctl >/dev/null 2>&1 &&
        [ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null || echo no)" = "yes" ]; then
        printf 'Lingering stays on for %s. This installer turned it on; if nothing\n' "$(id -un)"
        printf 'else on this account needs it, turn it off with:\n'
        printf '  loginctl disable-linger %s\n' "$(id -un)"
    fi
    exit 0
fi

DOWNLOADS="https://downloads.getwhelk.com/server-linux"

arch_name() {
    case "$(uname -m)" in
        x86_64 | amd64) printf 'x86_64' ;;
        aarch64 | arm64) printf 'aarch64' ;;
        *) printf 'unsupported' ;;
    esac
}

looked_at_path=no
if [ -n "${1:-}" ]; then
    BINARY="$1"
elif command -v whelk-server >/dev/null 2>&1; then
    BINARY=$(command -v whelk-server)
    looked_at_path=yes
else
    BINARY="$HERE/../../target/release/whelk-server"
    looked_at_path=yes
fi

if [ ! -x "$BINARY" ]; then
    arch=$(arch_name)
    if [ "$looked_at_path" = yes ]; then
        printf 'error: no Whelk Server binary at %s, and none on your PATH.\n' "$BINARY" >&2
    else
        printf 'error: no Whelk Server binary at %s.\n' "$BINARY" >&2
    fi
    printf '\n' >&2
    if [ "$arch" = unsupported ]; then
        printf 'No binary or container image is published for %s. The binaries are\n' "$(uname -m)" >&2
        printf 'for x86_64 and aarch64, and the image is for amd64. Build the server\n' >&2
        printf 'yourself and supervise it:\n' >&2
        printf '  ./install-systemd.sh /path/to/whelk-server\n' >&2
        exit 1
    fi
    printf 'Download one for this machine (%s), check it, and install it:\n' "$arch" >&2
    printf '  curl -fLO %s/live/<version>/whelk-server-linux-%s\n' "$DOWNLOADS" "$arch" >&2
    printf '  curl -fLO %s/live/<version>/whelk-server-linux-%s.sha256\n' "$DOWNLOADS" "$arch" >&2
    printf '  sha256sum -c whelk-server-linux-%s.sha256\n' "$arch" >&2
    printf '  install -m 755 whelk-server-linux-%s ~/.local/bin/whelk-server\n' "$arch" >&2
    printf '\n' >&2
    printf '%s/live/latest.json names the current <version>. The .sha256.minisig\n' "$DOWNLOADS" >&2
    printf 'beside each file is the signature over its digest, and the\n' >&2
    printf 'public key is on getwhelk.com. Then run this again, or pass a path:\n' >&2
    printf '  ./install-systemd.sh /path/to/whelk-server\n' >&2
    exit 1
fi
BINARY=$(cd "$(dirname "$BINARY")" && pwd)/$(basename "$BINARY")

check_kernel() {
    release=$(uname -r 2>/dev/null || echo unknown)

    if [ -r /sys/kernel/security/lsm ]; then
        if grep -q landlock /sys/kernel/security/lsm; then
            landlock=yes
        else
            landlock=no
        fi
    else
        landlock=unknown
    fi

    seccomp=no
    if [ -r /proc/sys/kernel/seccomp/actions_avail ]; then
        seccomp=yes
    fi

    major=$(printf '%s' "$release" | cut -d. -f1)
    minor=$(printf '%s' "$release" | cut -d. -f2 | tr -cd '0-9')
    new_enough=no
    case "$major" in
        ''|*[!0-9]*) new_enough=unknown ;;
        *)
            if [ "$major" -gt 6 ] || { [ "$major" -eq 6 ] && [ "${minor:-0}" -ge 2 ]; }; then
                new_enough=yes
            fi
            ;;
    esac

    if [ "$landlock" = yes ] && [ "$seccomp" = yes ] && [ "$new_enough" = yes ]; then
        printf 'Kernel %s: Landlock and seccomp are both available.\n' "$release"
        return 0
    fi

    if [ "$landlock" = yes ] && [ "$seccomp" = yes ] && [ "$new_enough" = no ]; then
        printf '\nwarning: this kernel has Landlock, and not the version the sandbox needs.\n' >&2
        printf '  kernel   %s\n' "$release" >&2
        printf '\nLandlock has been in this list since 5.13, and the filesystem rules\n' >&2
        printf 'Whelk builds need ABI v3, which is 6.2. Armed sessions will run no\n' >&2
        printf 'tools until the kernel is newer. Chat is unaffected.\n\n' >&2
        return 0
    fi

    if [ "$landlock" = unknown ]; then
        printf '\nnote: cannot tell whether this kernel has Landlock.\n'
        printf '  kernel   %s\n' "$release"
        printf '  seccomp  %s\n' "$seccomp"
        printf '\n/sys/kernel/security/lsm is not readable here, which is what a\n'
        printf 'container looks like rather than what a kernel without Landlock\n'
        printf 'looks like: securityfs is simply not mounted. The server reports the\n'
        printf 'real answer at startup, because it attempts the ruleset rather\n'
        printf 'than reading about it.\n\n'
        return 0
    fi

    printf '\nwarning: this kernel is missing what the tool sandbox needs.\n' >&2
    printf '  kernel   %s\n' "$release" >&2
    printf '  landlock %s\n' "$landlock" >&2
    printf '  seccomp  %s\n' "$seccomp" >&2
    printf '\nChat works. Armed sessions will not run a single tool, because the\n' >&2
    printf 'sandbox refuses to execute one it cannot confine rather than running\n' >&2
    printf 'it unconfined. Landlock needs a kernel built with it enabled, and the\n' >&2
    printf 'filesystem rules Whelk uses need 6.2 or newer.\n\n' >&2
}

mkdir -p "$UNIT_DIR" "$ENV_DIR"
check_kernel

if [ -f "$ENV_FILE" ]; then
    printf 'Keeping your existing %s\n' "$ENV_FILE"
else
    cp "$HERE/server.env.example" "$ENV_FILE"
    chmod 600 "$ENV_FILE"
    if command -v openssl >/dev/null 2>&1; then
        token=$(openssl rand -hex 32)
    else
        token=$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')
    fi
    tmp="$ENV_FILE.tmp.$$"
    : > "$tmp"
    chmod 600 "$tmp"
    sed "s|^WHELK_SERVER_TOKEN=$|WHELK_SERVER_TOKEN=$token|" "$ENV_FILE" > "$tmp"
    mv "$tmp" "$ENV_FILE"
    printf 'Wrote %s with a fresh token.\n' "$ENV_FILE"
fi

WORKING_DIR="$HOME"

# The unattended-update timer is opt-in and needs two more unit files and a
# whelk CLI on PATH. Check all three here, before the server is enabled and
# restarted below, so a missing file cannot stop the installer half way with
# the service already running and the timer not.
WHELK_CLI=$(command -v whelk || true)
if [ "${WHELK_SERVER_AUTO_UPDATE:-}" = "1" ]; then
    for unit in whelk-server-update.service whelk-server-update.timer; do
        if [ ! -f "$HERE/$unit" ]; then
            printf 'error: WHELK_SERVER_AUTO_UPDATE=1, but %s is not beside this installer.\n' "$unit" >&2
            printf 'It is published beside the server binary; download it to %s and re-run.\n' "$HERE" >&2
            exit 1
        fi
    done
    if [ -z "$WHELK_CLI" ]; then
        printf 'error: WHELK_SERVER_AUTO_UPDATE=1, but there is no whelk CLI on PATH to run the\n' >&2
        printf 'update. Install the terminal client as `whelk`, then re-run. Or leave the\n' >&2
        printf 'variable unset and update by hand with `whelk server update`.\n' >&2
        exit 1
    fi
fi

tmp="$UNIT.tmp.$$"
sed -e "s|__BINARY__|$BINARY|g" -e "s|__WORKING_DIR__|$WORKING_DIR|g" \
    -e "s|__ENV_FILE__|$ENV_FILE|g" \
    "$HERE/$UNIT_NAME" > "$tmp"

if grep -q '__[A-Z_]*__' "$tmp"; then
    printf 'error: a placeholder was left unfilled in %s:\n' "$tmp" >&2
    grep -o '__[A-Z_]*__' "$tmp" | sort -u >&2
    rm -f "$tmp"
    exit 1
fi
expected_env="$ENV_FILE"
if ! grep -q "EnvironmentFile=$expected_env\$" "$tmp"; then
    printf 'error: the unit does not read %s.\n' "$expected_env" >&2
    grep -o 'EnvironmentFile=.*' "$tmp" >&2
    printf 'The server would start with no token. Fix %s.\n' "$HERE/$UNIT_NAME" >&2
    rm -f "$tmp"
    exit 1
fi
mv "$tmp" "$UNIT"

systemctl --user daemon-reload
systemctl --user enable "$UNIT_NAME"
systemctl --user restart "$UNIT_NAME"

# The unattended-update timer, opt-in; its preconditions were checked above,
# before the server was touched. It stays off unless WHELK_SERVER_AUTO_UPDATE=1: a
# server an operator updates by hand must not move under them.
if [ "${WHELK_SERVER_AUTO_UPDATE:-}" = "1" ]; then
    {
        for unit in whelk-server-update.service whelk-server-update.timer; do
            utmp="$UNIT_DIR/$unit.tmp.$$"
            sed -e "s|__WHELK_BINARY__|$WHELK_CLI|g" -e "s|__ENV_FILE__|$ENV_FILE|g" \
                "$HERE/$unit" > "$utmp"
            if grep -q '__[A-Z_]*__' "$utmp"; then
                printf 'error: a placeholder was left unfilled in %s.\n' "$unit" >&2
                grep -o '__[A-Z_]*__' "$utmp" | sort -u >&2
                rm -f "$utmp"
                exit 1
            fi
            mv "$utmp" "$UNIT_DIR/$unit"
        done
        systemctl --user daemon-reload
        systemctl --user enable --now whelk-server-update.timer
        printf '\nUnattended updates are on. whelk-server-update.timer runs `whelk server update`\n'
        printf 'daily; it updates only when there is a newer release and no loop is running.\n'
        printf 'Turn it off with: systemctl --user disable --now whelk-server-update.timer\n'
    }
else
    # Without the variable, unattended updates are off, declaratively. Re-running
    # the installer the ordinary way removes a timer a previous run turned on,
    # rather than silently leaving it enabled.
    if [ -e "$UNIT_DIR/whelk-server-update.timer" ] || [ -e "$UNIT_DIR/whelk-server-update.service" ]; then
        systemctl --user disable --now whelk-server-update.timer 2>/dev/null || true
        rm -f "$UNIT_DIR/whelk-server-update.timer" "$UNIT_DIR/whelk-server-update.service"
        systemctl --user daemon-reload
        printf '\nUnattended updates are off. The timer a previous install added was removed.\n'
        printf 'Set WHELK_SERVER_AUTO_UPDATE=1 before installing to turn it back on.\n'
    fi
fi

printf '\nWhelk Server restarts if it fails. When it starts is the lingering note below.\n\n'
printf '  binary   %s\n' "$BINARY"
ENGINE="$(dirname "$BINARY")/whelk-llama/llama-server"
if [ -x "$ENGINE" ]; then
    printf '  engine   %s\n' "$ENGINE"
else
    printf '  engine   none at %s. Whelk Server serves a GGUF model with it,\n' "$ENGINE"
    printf '           so unpack %s beside the binary.\n' "whelk-llama-linux-$(uname -m).tar.gz"
fi
printf '  config   %s\n' "$ENV_FILE"
printf '  unit     %s\n' "$UNIT"
printf '  logs     journalctl --user -u %s -f\n\n' "$UNIT_NAME"

if command -v loginctl >/dev/null 2>&1; then
    linger=$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null || echo no)
    if [ "$linger" = "yes" ]; then
        printf 'Lingering is on, so the server runs without anyone logged in and an\n'
        printf 'armed session outlives your session.\n\n'
    elif loginctl --no-ask-password enable-linger "$(id -un)" >/dev/null 2>&1; then
        printf 'Turned lingering on, so the server runs without anyone logged in and\n'
        printf 'an armed session outlives your session. This is what makes the server\n'
        printf 'always on: systemd starts it at boot rather than at your next login.\n\n'
    else
        printf 'The server stops when you log out, because lingering is off and this\n'
        printf 'account may not turn it on itself. An always-on server needs it. Run:\n'
        printf '  sudo loginctl enable-linger %s\n\n' "$(id -un)"
    fi
else
    printf 'No loginctl on this machine, so the server runs only while you are\n'
    printf 'logged in. On a systemd host, lingering is what keeps it running\n'
    printf 'headless: loginctl enable-linger %s\n\n' "$(id -un)"
fi

printf 'It listens on loopback, which your phone cannot reach. Set\n'
printf 'WHELK_SERVER_HOST in the config to your VPN address, then restart it:\n'
printf '  systemctl --user restart %s\n\n' "$UNIT_NAME"
printf 'Check it is up:\n'
printf '  curl -H "Authorization: Bearer $WHELK_SERVER_TOKEN" http://127.0.0.1:41235/app\n'
