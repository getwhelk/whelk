#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
EMULATOR="$SDK/emulator/emulator"
ADB="$SDK/platform-tools/adb"
AVDMANAGER="$SDK/cmdline-tools/latest/bin/avdmanager"
OUT="${WHELK_PLAY_OUT:-$ROOT/android/app/build/play-screenshots}"
PROFILES="${WHELK_PLAY_PROFILES:-phone tablet7 tablet10 fold chromebook}"
INFERENCE_PORT="${WHELK_PLAY_INFERENCE_PORT:-41434}"
SERVER_PORT="${WHELK_PLAY_SERVER_PORT:-41435}"
TOKEN="dev-token"
CONSOLE_PORT=5600
SERIAL="emulator-$CONSOLE_PORT"
SYSTEM_IMAGE="system-images;android-36;google_apis;arm64-v8a"
APP_ID="app.whelk.Whelk"
DEVICE_SHOTS="/sdcard/Android/data/$APP_ID/files/play-screenshots"

PHONE_AVD="${WHELK_PLAY_PHONE_AVD:-whelk-pixel10pro}"
TABLET_AVD="${WHELK_PLAY_TABLET_AVD:-whelk-tablet}"
FOLD_AVD="${WHELK_PLAY_FOLD_AVD:-whelk-fold}"

STARTED_PIDS=()
cleanup() {
  "$ADB" -s "$SERIAL" emu kill >/dev/null 2>&1 || true
  for pid in ${STARTED_PIDS[@]+"${STARTED_PIDS[@]}"}; do kill "$pid" 2>/dev/null || true; done
}
trap cleanup EXIT

fail() {
  echo "error: $*" >&2
  exit 1
}

require_tools() {
  [ -x "$EMULATOR" ] || fail "no emulator at $EMULATOR. Install it with: sdkmanager emulator"
  [ -x "$ADB" ] || fail "no adb at $ADB. Install it with: sdkmanager platform-tools"
  command -v bun >/dev/null 2>&1 || fail "bun runs the mock servers. Install it from bun.sh"
  command -v swift >/dev/null 2>&1 || fail "swift frames the captures. Install the Xcode command line tools"
  [ "$(uname -m)" = "arm64" ] || fail "the capture uses the arm64 system image, so run it on Apple silicon"
}

build_apps() {
  WHELK_ANDROID_ABIS=arm64-v8a "$ROOT/scripts/build-whelk-core-android.sh"
  (cd "$ROOT/android" && ./gradlew -q :app:assemblePlayDebug :app:assemblePlayDebugAndroidTest)
}

answers() {
  curl -s -o /dev/null -m 2 "$1"
}

start_mocks() {
  MOCK="$(sh "$ROOT/scripts/mock-server.sh" bin)" || fail "whelk-mock did not build. Run cargo build -p whelk-mock to see why"
  if ! answers "http://127.0.0.1:$INFERENCE_PORT/v1/models"; then
    "$MOCK" inference --port "$INFERENCE_PORT" --delay 5 >"$OUT/mock-server.log" 2>&1 &
    STARTED_PIDS+=($!)
  fi
  if ! answers "http://127.0.0.1:$SERVER_PORT/app"; then
    "$MOCK" server --port "$SERVER_PORT" --token "$TOKEN" \
      --alias "Run the tests=!test" --alias "Audit the error handling=!delegate" \
      --output-step 900 --delegate-step 800 --no-mcp-servers >"$OUT/mock-server-api.log" 2>&1 &
    STARTED_PIDS+=($!)
  fi
  for _ in $(seq 1 50); do
    if answers "http://127.0.0.1:$INFERENCE_PORT/v1/models" && answers "http://127.0.0.1:$SERVER_PORT/app"; then
      return
    fi
    sleep 0.2
  done
  fail "the mock servers did not start on $INFERENCE_PORT and $SERVER_PORT. Read $OUT/mock-server*.log"
}

ensure_avd() {
  local name="$1" device="$2"
  if "$EMULATOR" -list-avds | grep -x "$name" >/dev/null; then return; fi
  [ -d "$SDK/system-images/android-36/google_apis/arm64-v8a" ] ||
    fail "no AVD named $name and no image to make one. Install it with: sdkmanager '$SYSTEM_IMAGE'"
  echo "note: creating the AVD $name from the $device profile"
  [ -x "$AVDMANAGER" ] || fail "no avdmanager at $AVDMANAGER. Install it with: sdkmanager 'cmdline-tools;latest'"
  echo no | "$AVDMANAGER" create avd -n "$name" -k "$SYSTEM_IMAGE" -d "$device" >/dev/null
}

avd_for() {
  case "$1" in
    phone) echo "$PHONE_AVD" ;;
    tablet7 | tablet10 | chromebook) echo "$TABLET_AVD" ;;
    fold) echo "$FOLD_AVD" ;;
    *) fail "unknown profile $1. The profiles are phone, tablet7, tablet10, fold and chromebook" ;;
  esac
}

boot() {
  local avd="$1"
  "$EMULATOR" -avd "$avd" -port "$CONSOLE_PORT" -no-window -no-audio -no-snapshot -no-boot-anim \
    >"$OUT/emulator-$avd.log" 2>&1 &
  "$ADB" -s "$SERIAL" wait-for-device
  for _ in $(seq 1 180); do
    [ "$("$ADB" -s "$SERIAL" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ] && return
    sleep 1
  done
  fail "$avd did not finish booting in three minutes. Read $OUT/emulator-$avd.log"
}

shape_display() {
  local shell=("$ADB" -s "$SERIAL" shell)
  "${shell[@]}" wm size reset
  "${shell[@]}" wm density reset
  "${shell[@]}" settings put system accelerometer_rotation 0
  "${shell[@]}" settings put system user_rotation 0
  case "$1" in
    tablet7) "${shell[@]}" wm size 1200x1920 && "${shell[@]}" wm density 320 ;;
    chromebook) "${shell[@]}" wm size 2560x1440 && "${shell[@]}" wm density 320 ;;
    fold)
      "$ADB" -s "$SERIAL" emu posture 2 >/dev/null
      "${shell[@]}" settings put system accelerometer_rotation 1
      "$ADB" -s "$SERIAL" emu rotate >/dev/null
      ;;
  esac
  "${shell[@]}" cmd uimode night no >/dev/null
  sleep 20
  "${shell[@]}" am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS >/dev/null
}

capture() {
  local profile="$1"
  local apks="$ROOT/android/app/build/outputs/apk"
  "$ADB" -s "$SERIAL" install -r -t "$apks/play/debug/app-play-debug.apk" >/dev/null
  "$ADB" -s "$SERIAL" install -r -t "$apks/androidTest/play/debug/app-play-debug-androidTest.apk" >/dev/null
  "$ADB" -s "$SERIAL" shell pm clear "$APP_ID" >/dev/null
  local report
  report="$("$ADB" -s "$SERIAL" shell am instrument -w \
    -e whelkCapture 1 -e whelkProfile "$profile" \
    -e whelkInferenceUrl "http://10.0.2.2:$INFERENCE_PORT" \
    -e whelkServerUrl "http://10.0.2.2:$SERVER_PORT" -e whelkServerToken "$TOKEN" \
    -e class app.whelk.store.PlayScreenshotCapture \
    "$APP_ID.test/androidx.test.runner.AndroidJUnitRunner")"
  echo "$report" >"$OUT/instrument-$profile.log"
  rm -rf "$OUT/raw/$profile"
  mkdir -p "$OUT/raw"
  "$ADB" -s "$SERIAL" pull "$DEVICE_SHOTS/$profile" "$OUT/raw/" >/dev/null || true
  grep -q "OK (1 test)" <<<"$report" ||
    fail "the $profile capture failed. Read $OUT/instrument-$profile.log and the shots it made in $OUT/raw/$profile"
}

shutdown() {
  "$ADB" -s "$SERIAL" emu kill >/dev/null 2>&1 || true
  for _ in $(seq 1 30); do
    "$ADB" devices | grep "^$SERIAL" >/dev/null || return 0
    sleep 1
  done
}

main() {
  require_tools
  mkdir -p "$OUT"
  [ "${WHELK_PLAY_SKIP_BUILD:-0}" = "1" ] || build_apps
  start_mocks
  ensure_avd "$FOLD_AVD" pixel_9_pro_fold
  for profile in $PROFILES; do
    local avd
    avd="$(avd_for "$profile")"
    echo "note: capturing $profile on $avd"
    boot "$avd"
    shape_display "$profile"
    capture "$profile"
    shutdown
  done
  swift "$ROOT/scripts/frame-play-screenshots.swift" --raw "$OUT/raw" --out "$OUT/framed" --repo "$ROOT"
  echo "note: the framed sets are in $OUT/framed"
}

main "$@"
