#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
port=41234
pidfile="${TMPDIR:-/tmp}/whelk-mock-server.pid"
log="${TMPDIR:-/tmp}/whelk-mock-server.log"

built() {
  cargo build -q -p whelk-mock >&2
  echo "${CARGO_TARGET_DIR:-$PWD/target}/debug/whelk-mock"
}

case "${1:-}" in
  start)
    if nc -z 127.0.0.1 "$port" 2>/dev/null; then
      echo "Port $port is already in use. Reaping the stale mock server a killed run left behind."
      [ -f "$pidfile" ] && kill "$(cat "$pidfile")" 2>/dev/null || true
      stale="$(lsof -t -i ":$port" 2>/dev/null || true)"
      [ -n "$stale" ] && kill $stale 2>/dev/null || true
      for _ in $(seq 1 10); do
        nc -z 127.0.0.1 "$port" 2>/dev/null || break
        sleep 1
      done
      if nc -z 127.0.0.1 "$port" 2>/dev/null; then
        echo "Port $port stays in use after the reap, so this run cannot start its own mock server."
        echo "Stop the process on it first: lsof -t -i :$port | xargs kill"
        exit 1
      fi
    fi
    mock="$(built)"
    "$mock" inference --port "$port" --delay 5 >"$log" 2>&1 &
    echo $! >"$pidfile"
    for _ in $(seq 1 30); do
      nc -z 127.0.0.1 "$port" 2>/dev/null && exit 0
      sleep 1
    done
    echo "The mock server never opened $port. Its log follows."
    cat "$log"
    exit 1
    ;;
  stop)
    [ -f "$pidfile" ] && kill "$(cat "$pidfile")" 2>/dev/null || true
    rm -f "$pidfile"
    ;;
  bin)
    built
    ;;
  fingerprint)
    shasum -a 256 "$(built)" | cut -d' ' -f1
    ;;
  self-test)
    # Prove `start` reaps a stale listener on $port and then starts its own
    # server. Hold the port with a dummy listener whose pid is in the pidfile,
    # the way a killed run leaves it, then run start.
    python3 -c "import socket,time
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('127.0.0.1', $port))
s.listen()
time.sleep(120)" &
    holder=$!
    echo "$holder" >"$pidfile"
    for _ in $(seq 1 25); do
      nc -z 127.0.0.1 "$port" 2>/dev/null && break
      sleep 0.2
    done
    if ! nc -z 127.0.0.1 "$port" 2>/dev/null; then
      echo "self-test setup failed: the holder never bound $port."
      kill "$holder" 2>/dev/null || true
      exit 1
    fi
    if "$0" start; then
      echo "mock-server self-test: start reaped the stale listener on $port and started."
      "$0" stop
      kill "$holder" 2>/dev/null || true
      exit 0
    fi
    echo "mock-server self-test: start did not recover $port from a stale listener."
    kill "$holder" 2>/dev/null || true
    exit 1
    ;;
  *)
    echo "Usage: scripts/mock-server.sh start|stop|bin|fingerprint|self-test"
    exit 2
    ;;
esac
