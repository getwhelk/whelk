#!/bin/sh
# Run xcodebuild under a hard timeout, so a wedged builder cannot hang a lane
# for its whole deadline with no cause.
#
# macOS ships no `timeout`, so this uses perl's alarm. The alarm timer survives
# exec, and SIGALRM terminates the exec'd xcodebuild. A test run that cannot
# allocate its run destination blocks forever on Xcode's instruments-server
# lock (XCTHRunDestinationAllocator.prepareForTestSession ->
# DVTLocalComputer primaryInstrumentsServer -> instrumentsServerLock); without
# this guard the lane sits at zero progress until the job timeout kills it,
# and the kill reads as "cold cache", not a wedge.
#
# Usage: xcodebuild-guarded.sh <seconds> <xcodebuild args...>

if [ "$#" -lt 2 ]; then
  echo "xcodebuild-guarded.sh: usage: xcodebuild-guarded.sh <seconds> <xcodebuild args...>" >&2
  exit 2
fi

secs="$1"
shift

perl -e 'alarm shift; exec @ARGV' "$secs" xcodebuild "$@"
rc=$?

# perl's alarm sends SIGALRM; its default action terminates the process, which
# the shell reports as 128 + 14 = 142.
if [ "$rc" -eq 142 ]; then
  echo "apple: xcodebuild ran past ${secs}s and was killed (SIGALRM)." >&2
  echo "apple: this is a wedged Xcode test daemon on the builder, not a slow build and not a code failure. The run-destination allocation blocks on the instruments server (prepareForTestSession -> primaryInstrumentsServer -> instrumentsServerLock)." >&2
  echo "apple: repair the builder, then re-run the lane. A reboot clears it. A targeted kill may not hold: sudo killall -9 testmanagerd CoreDeviceService usbmuxd remotepairingd." >&2
fi

exit "$rc"
