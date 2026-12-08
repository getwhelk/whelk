# App-level R8 rules. The rules that matter for the FFI and the wire
# contract live in :core's consumer-rules.pro, so they arrive with the dependency
# that needs them rather than having to be remembered here.

# ML Kit GenAI is present in the `play` flavor only. R8 runs per flavor, so the
# `foss` build has nothing to match and this is inert there, which is the point:
# keeping the rule unconditional means the flavors share one file.
-dontwarn com.google.mlkit.genai.**

# Compose keeps what it needs through its own consumer rules; nothing extra.

# Room finds its generated implementation by name and builds it by reflection:
# `Class.forName("<Database>_Impl").getDeclaredConstructor()`. R8 sees the class
# referenced and keeps it, sees no caller of the no-arg constructor, and removes
# that. The APK then dies before a line of app code runs:
#
#   RuntimeException: Unable to get provider androidx.startup.InitializationProvider
#   Caused by: NoSuchMethodException: androidx.work.impl.WorkDatabase_Impl.<init> []
#
# WorkManager is the database this bit, because it is the one Room database in
# the graph and the app does not own it. `androidx.work` is not optional: it is
# the platform's deferred-execution primitive and the wake path needs it to
# survive the app being killed.
#
# Release only, which is why every debug build and every CI run was clean:
# `isMinifyEnabled` is true for `release` alone, so R8 never ran on what CI
# built. ci.yml still cannot catch a regression here, because its Android job
# builds `assembleFossDebug` and `assemblePlayDebug` and there is no release dex
# to read.
#
# The guard is the "Room can still be constructed by reflection" step in
# `android-release.yml`, which reads the shipped dex. That lane runs at nightly
# and release time, not on a pull request, so deleting this rule fails the first
# nightly rather than the pull request that deleted it. Catching it on a pull
# request needs a release build in CI, which is its own row.
-keep class * extends androidx.room.RoomDatabase { <init>(); }
