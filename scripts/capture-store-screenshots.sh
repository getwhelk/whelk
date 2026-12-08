#!/usr/bin/env bash
set -euo pipefail

out="build/store-screenshots"
devices="iphone duo-outer ipad mac"
chat_port=41234
server_port=41246

while [ $# -gt 0 ]; do
  case "$1" in
    --out)     out="${2:?--out needs a directory}"; shift 2 ;;
    --devices) devices="${2:?--devices needs a list, e.g. \"iphone ipad\"}"; shift 2 ;;
    -h|--help)
      echo "usage: scripts/capture-store-screenshots.sh [--out <dir>] [--devices \"iphone duo-outer duo-inner ipad mac\"]"
      exit 0 ;;
    *) echo "capture-store-screenshots.sh: unknown option $1" >&2; exit 2 ;;
  esac
done

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
started=()

stop_mocks() {
  for pid in "${started[@]:-}"; do
    [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
  done
}
trap stop_mocks EXIT

listening() {
  lsof -nP -iTCP:"$1" -sTCP:LISTEN >/dev/null 2>&1
}

wait_for_port() {
  for _ in $(seq 1 50); do
    listening "$1" && return 0
    sleep 0.2
  done
  echo "capture-store-screenshots.sh: nothing listens on port $1. Read $out/$2.log." >&2
  exit 1
}

start_mocks() {
  mock="$(sh scripts/mock-server.sh bin)"
  if ! listening "$chat_port"; then
    "$mock" inference --port "$chat_port" --delay 1 >"$out/mock-server.log" 2>&1 &
    started+=("$!")
    wait_for_port "$chat_port" mock-server
  fi
  if listening "$server_port"; then
    echo "capture-store-screenshots.sh: port $server_port is in use. Stop that process, then run this again." >&2
    exit 1
  fi
  "$mock" server --port "$server_port" \
    --output-hold 30000 --delegate-step 8000 >"$out/mock-server-api.log" 2>&1 &
  started+=("$!")
  wait_for_port "$server_port" mock-server-api
}

pair_url() {
  bun run scripts/make-pairing-blob.ts "http://localhost:$server_port" \
    --kind whelk_daemon --token dev-token --name Studio --workspace /srv/whelk \
    | awk '/^URL:/ { print $2 }'
}

simulator() {
  local own="Whelk Store $1"
  local udid
  udid="$(xcrun simctl list devices available -j | python3 -c '
import json, sys
name = sys.argv[1]
found = [
    device["udid"]
    for listed in json.load(sys.stdin)["devices"].values()
    for device in listed
    if device["name"] == name
]
print(found[0] if found else "")
' "$own")"
  if [ -z "$udid" ]; then
    udid="$(xcrun simctl create "$own" "$1")" || {
      echo "capture-store-screenshots.sh: no simulator of type $1 could be made. Install its runtime in Xcode, then run this again." >&2
      exit 1
    }
  fi
  echo "$udid"
}

prepare_simulator() {
  xcrun simctl boot "$1" 2>/dev/null || true
  xcrun simctl bootstatus "$1" -b >/dev/null
  xcrun simctl ui "$1" appearance light
  xcrun simctl status_bar "$1" override --time "9:41" \
    --wifiBars 3 --cellularBars 4 --batteryState charged --batteryLevel 100
  xcrun simctl spawn "$1" defaults write com.apple.keyboard.preferences \
    DidShowContinuousPathIntroduction -bool true
}

capture() {
  local slot="$1" destination="$2"
  shift 2
  local shots="$out/$slot/raw"
  rm -rf "$shots"
  mkdir -p "$shots"
  xcodebuild build-for-testing -project Whelk.xcodeproj -scheme Whelk \
    -destination "$destination" -derivedDataPath build/StoreCapture "$@" \
    >"$out/$slot/build.log" 2>&1
  TEST_RUNNER_WHELK_CAPTURE=1 \
    TEST_RUNNER_WHELK_CAPTURE_DIR="$shots" \
    TEST_RUNNER_WHELK_CAPTURE_PAIR_URL="$url" \
    xcodebuild test-without-building -project Whelk.xcodeproj -scheme Whelk \
    -destination "$destination" -derivedDataPath build/StoreCapture \
    -only-testing:WhelkUITests/StoreScreenshotCapture -collect-test-diagnostics never "$@" \
    >"$out/$slot/test.log" 2>&1 || {
    echo "capture-store-screenshots.sh: the $slot capture failed. Read $out/$slot/test.log and $shots/failure.png." >&2
    return 1
  }
}

frame() {
  local slot="$1"
  shift
  swift scripts/frame-screenshots.swift --shots "$out/$slot/raw" --out "$out/$slot" "$@"
}

phone() {
  local slot="$1" name="$2" display="$3"
  local udid
  udid="$(simulator "$name")"
  prepare_simulator "$udid"
  mkdir -p "$out/$slot"
  capture "$slot" "platform=iOS Simulator,id=$udid"
  if [ -n "$display" ]; then
    frame "$slot" --display "$display"
  else
    frame "$slot"
  fi
}

[ -d Whelk.xcodeproj ] || xcodegen generate
sh scripts/build-whelk-core-xcframework.sh debug
start_mocks
url="$(pair_url)"

for device in $devices; do
  case "$device" in
    iphone)    phone iphone "iPhone 17 Pro" "" ;;
    duo-outer) phone duo-outer "iPhone Duo" 0 ;;
    duo-inner) phone duo-inner "iPhone Duo" 1 ;;
    ipad)      phone ipad "iPad Pro 13-inch (M5)" "" ;;
    mac)
      mkdir -p "$out/mac"
      capture mac "platform=macOS" \
        CODE_SIGN_IDENTITY="-" CODE_SIGN_STYLE=Manual CODE_SIGNING_ALLOWED=NO
      frame mac --canvas mac ;;
    *) echo "capture-store-screenshots.sh: unknown device $device. Use iphone, duo-outer, duo-inner, ipad or mac." >&2; exit 2 ;;
  esac
done

echo "store screenshots are in $out"
