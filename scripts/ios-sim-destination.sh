#!/bin/sh
# Prints an xcodebuild -destination value for an available iOS simulator.
#
# A builder's installed simulators change with each Xcode update: the Mac mini
# builder on iOS 27 carries iPhone 17, iPhone 18 Pro and iPhone Air, but no
# iPhone 17 Pro, so a lane that hardcoded name=iPhone 17 Pro failed to find a
# device there (WHK-1808 CI blocker). This resolves a device that is present.
#
# It prefers iPhone 17 Pro, the device the store screenshots use. When several
# iOS runtimes are installed, it picks the device on the NEWEST runtime, so the
# choice does not move to an older iOS when a builder gains a second runtime
# (WHK-1815 regression: a new iOS 26 runtime made the old resolver select iOS
# 26 and fail every layout-sensitive UI test). When no runtime holds an iPhone
# 17 Pro, it creates one on the newest runtime that supports it. An Xcode update
# can bring a runtime that supports only a foldable iPhone Duo, and every
# layout-sensitive UI test fails on that device (WHK-1987). The last fallback is a standard iPhone
# Pro, never a foldable or a small device. It prints a destination by UDID,
# so the choice is unambiguous when several devices share a name.
set -eu

devices=$(xcrun simctl list devices available 2>/dev/null || true)

# The iOS runtime versions present, newest first. BSD sort has no -V, so sort
# the major and minor fields numerically and in reverse.
versions=$(
  printf '%s\n' "$devices" |
    sed -nE 's/^-- iOS ([0-9]+)\.([0-9]+) --$/\1.\2/p' |
    sort -t. -k1,1nr -k2,2nr -u
)

# The first device whose name matches $2 inside the "-- iOS $1 --" section.
device_in_runtime() {
  printf '%s\n' "$devices" | awk -v hdr="-- iOS $1 --" -v pat="$2" '
    $0 == hdr { inblk = 1; next }
    /^-- / { inblk = 0 }
    inblk && index($0, pat) { print; exit }
  '
}

line=""
for v in $versions; do
  line=$(device_in_runtime "$v" "iPhone 17 Pro (")
  [ -n "$line" ] && break
done
if [ -z "$line" ]; then
  for v in $versions; do
    runtime="com.apple.CoreSimulator.SimRuntime.iOS-$(printf '%s' "$v" | tr . -)"
    created=$(xcrun simctl create "iPhone 17 Pro" \
      com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro "$runtime" </dev/null 2>/dev/null || true)
    if printf '%s' "$created" | grep -qE '^[0-9A-Fa-f-]{36}$'; then
      line="iPhone 17 Pro ($created)"
      break
    fi
  done
fi
if [ -z "$line" ]; then
  for v in $versions; do
    line=$(printf '%s\n' "$devices" | awk -v hdr="-- iOS $v --" '
      $0 == hdr { inblk = 1; next }
      /^-- / { inblk = 0 }
      inblk && /iPhone [0-9]+ Pro \(/ { print; exit }
    ')
    [ -n "$line" ] && break
  done
fi

udid=$(printf '%s' "$line" | sed -E 's/.*\(([0-9A-Fa-f-]{36})\).*/\1/')

if printf '%s' "$udid" | grep -qE '^[0-9A-Fa-f-]{36}$'; then
  printf 'platform=iOS Simulator,id=%s\n' "$udid"
else
  printf 'platform=iOS Simulator,name=iPhone 17 Pro\n'
fi
