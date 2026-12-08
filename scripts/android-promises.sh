#!/bin/sh
# The Android promises: the shipped foss app asks for exactly the permissions we
# claim, carries no Google service library, and the no-Google gate still catches
# the one library the play flavor carries. The android-promises lane and
# precheck both run this one script, so the two cannot drift (WHK-1583).
set -eu
cd "$(dirname "$0")/.."
root="$PWD"
cd android

# The permission set is exactly what we claim.
./gradlew -q :app:processFossReleaseMainManifest -x :core:buildWhelkCoreRelease
manifest=app/build/intermediates/merged_manifest/fossRelease/processFossReleaseMainManifest/AndroidManifest.xml
actual=$(grep -o 'android:name="android.permission.[A-Z_]*"' "$manifest" | sed 's/.*permission\.//; s/"//' | sort -u)
expected=$(printf '%s\n' ACCESS_NETWORK_STATE CAMERA INTERNET POST_NOTIFICATIONS RECORD_AUDIO WAKE_LOCK | sort)
[ "$actual" = "$expected" ] || {
  echo "the shipped permissions changed."
  printf 'expected:\n%s\nactual:\n%s\n' "$expected" "$actual"
  exit 1
}

# The foss flavor depends on no Google library.
mkdir -p build
./gradlew -q :app:dependencies --configuration fossReleaseRuntimeClasspath > build/foss-deps.txt
sh "$root/scripts/xtask.sh" lint-no-google --classpath build/foss-deps.txt

# The no-Google gate catches the library it exists for.
./gradlew -q :app:dependencies --configuration playReleaseRuntimeClasspath > build/play-deps.txt
if sh "$root/scripts/xtask.sh" lint-no-google --classpath build/play-deps.txt > build/play-check.txt 2>&1; then
  echo "the no-Google gate passed the play classpath, so it is not catching Google code."; exit 1
fi
grep -q "com.google.android.datatransport" build/play-check.txt || { echo "the gate fired but did not name Clearcut."; cat build/play-check.txt; exit 1; }
echo "android-promises: permissions pinned, foss is Google-free, gate names Clearcut in play."
