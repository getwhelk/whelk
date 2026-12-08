#!/usr/bin/env bash
set -euo pipefail

# Submit a built artifact to Apple's notary service, and retry a transient
# network fault (WHK-1896). notarytool is a Swift tool; a timed-out request
# shows as HTTPError with NSURLErrorDomain Code=-1001. A fault like that passes
# on a later try, so one blip must not red the nightly. A real rejection, a bad
# signature or a bad key fails at once, with no retry.
#
# Usage:
#   scripts/notarize.sh <artifact-path>   # submit and wait, with retry
#   scripts/notarize.sh --self-test        # prove the retry decision

# True when the submission output means a transient network fault, not a
# rejection. Keep this list tight: it matches network faults only, so a real
# rejection ("status: Invalid", a bad certificate) never retries.
transient_notary_fault() {
  printf '%s' "$1" | grep -qiE \
    'timed out|code=-1001|the network connection was lost|could not connect to|connection reset|a network error|httperror'
}

submit_with_retry() {
  local path="$1"
  local attempt=1
  local max_attempts="${NOTARY_MAX_ATTEMPTS:-4}"
  local out
  # An optional overall wait budget, for example NOTARY_WAIT_TIMEOUT=30m.
  local timeout_args=()
  if [ -n "${NOTARY_WAIT_TIMEOUT:-}" ]; then
    timeout_args=(--timeout "$NOTARY_WAIT_TIMEOUT")
  fi
  while true; do
    if out=$(xcrun notarytool submit "$path" \
      --key "$ASC_KEY_PATH" \
      --key-id "$ASC_KEY_ID" \
      --issuer "$ASC_ISSUER_ID" \
      --wait ${timeout_args[@]+"${timeout_args[@]}"} 2>&1); then
      printf '%s\n' "$out"
      return 0
    fi
    printf '%s\n' "$out" >&2
    if ! transient_notary_fault "$out"; then
      echo "notarize: the submission failed for a reason a retry does not fix." >&2
      return 1
    fi
    if [ "$attempt" -ge "$max_attempts" ]; then
      echo "notarize: a network fault still blocked the submission after $max_attempts tries." >&2
      return 1
    fi
    local delay=$((attempt * 30))
    echo "notarize: a transient network fault. Retry $((attempt + 1)) of $max_attempts in ${delay}s." >&2
    sleep "$delay"
    attempt=$((attempt + 1))
  done
}

self_test() {
  local failures=0
  local timeout='Error: HTTPError(statusCode: nil, error: Error Domain=NSURLErrorDomain Code=-1001 "The request timed out.")'
  local lost='Error: The network connection was lost.'
  local rejected='Processing complete. Current status: Invalid. The binary is not signed with a valid Developer ID certificate.'
  local auth='Error: Unable to authenticate. The key id is not valid.'

  transient_notary_fault "$timeout" ||
    { echo "self-test: a -1001 timeout must retry"; failures=1; }
  transient_notary_fault "$lost" ||
    { echo "self-test: a lost connection must retry"; failures=1; }
  if transient_notary_fault "$rejected"; then
    echo "self-test: an Invalid status must not retry"
    failures=1
  fi
  if transient_notary_fault "$auth"; then
    echo "self-test: a bad key must not retry"
    failures=1
  fi
  if [ "$failures" -eq 0 ]; then
    echo "notarize: self-test clean."
  fi
  return "$failures"
}

if [ "${1:-}" = "--self-test" ]; then
  self_test
  exit $?
fi

path="${1:?usage: scripts/notarize.sh <artifact-path>  (or --self-test)}"
: "${ASC_KEY_PATH:?ASC_KEY_PATH is required: the .p8 notarytool submits with}"
: "${ASC_KEY_ID:?ASC_KEY_ID is required}"
: "${ASC_ISSUER_ID:?ASC_ISSUER_ID is required}"
submit_with_retry "$path"
