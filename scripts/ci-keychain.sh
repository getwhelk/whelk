#!/usr/bin/env bash
set -euo pipefail

usage="usage: ci-keychain.sh <job> [--developer-id]"
job="${1:?$usage}"
need_developer_id=0
[ "${2:-}" = --developer-id ] && need_developer_id=1
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

keychain="${WHELK_CI_KEYCHAIN:-$HOME/Library/Keychains/whelk-ci.keychain-db}"
pass_file="${WHELK_CI_KEYCHAIN_PASS_FILE:-$HOME/.whelk-ci/keychain.pass}"

if [ -z "${ASC_KEY_ID:-}" ] || [ -z "${ASC_ISSUER_ID:-}" ]; then
  echo "$job: ASC_KEY_ID or ASC_ISSUER_ID is absent. Add both as GitHub Actions secrets." >&2
  exec bash "$here/release-skip.sh" "$job" "ASC_KEY_ID/ASC_ISSUER_ID absent"
fi
if [ ! -f "$pass_file" ] || [ ! -f "$keychain" ]; then
  echo "$job: the signing keychain $keychain or its password file $pass_file is missing on this runner. Import the identities into the keychain (docs/ci.md), then run the job again." >&2
  exec bash "$here/release-skip.sh" "$job" "the signing keychain is missing"
fi
security unlock-keychain -p "$(cat "$pass_file")" "$keychain"
security list-keychains -d user -s "$keychain" "$HOME/Library/Keychains/login.keychain-db" >/dev/null
if [ "$need_developer_id" = 1 ] && ! security find-identity -v -p codesigning "$keychain" | grep -q "Developer ID Application"; then
  echo "$job: the keychain $keychain holds no Developer ID Application identity." >&2
  exec bash "$here/release-skip.sh" "$job" "no Developer ID Application identity"
fi
echo "$job: the signing keychain is unlocked."
