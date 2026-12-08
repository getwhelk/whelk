#!/usr/bin/env bash
set -euo pipefail

# A scheduled publish lane calls this instead of a bare `exit 78` when a
# credential is absent and it would publish nothing. A silent publish skip
# must not pass as green. This guard reds the run, unless the lane is a
# tracked exception in ci/unprovisioned-releases.toml.
#
#   release-skip.sh <lane> [reason]
#
# A lane listed in the file exits 78 (a known, tracked skip). A lane that is
# not listed exits non-zero, so the run goes red and the missing publish is
# seen. xtask lint-workflows keeps the file honest.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FILE="${UNPROVISIONED_RELEASES_FILE:-${ROOT}/ci/unprovisioned-releases.toml}"

self_test() {
  local work rc
  work="$(mktemp -d)"
  trap 'rm -rf "${work}"' RETURN
  printf '[[lane]]\nname = "release-tui-macos"\nreason = "x"\ntask = "WHK-1"\n' >"${work}/listed.toml"
  : >"${work}/empty.toml"

  UNPROVISIONED_RELEASES_FILE="${work}/listed.toml" "${BASH_SOURCE[0]}" release-tui-macos "x" >/dev/null 2>&1 && rc=0 || rc=$?
  [[ ${rc} -eq 78 ]] || { echo "FAIL: a listed lane did not exit 78 (got ${rc})" >&2; return 1; }

  UNPROVISIONED_RELEASES_FILE="${work}/empty.toml" "${BASH_SOURCE[0]}" release-tui-macos "x" >/dev/null 2>&1 && rc=0 || rc=$?
  [[ ${rc} -eq 1 ]] || { echo "FAIL: an unlisted lane did not red the run (got ${rc})" >&2; return 1; }

  UNPROVISIONED_RELEASES_FILE="${work}/listed.toml" "${BASH_SOURCE[0]}" release-server "x" >/dev/null 2>&1 && rc=0 || rc=$?
  [[ ${rc} -eq 1 ]] || { echo "FAIL: a lane that is not the listed one reds the run (got ${rc})" >&2; return 1; }

  echo "release-skip.sh: self-test clean"
}

if [[ ${1:-} == --self-test ]]; then
  self_test
  exit $?
fi

lane="${1:-}"
reason="${2:-a credential is absent}"
if [[ -z ${lane} ]]; then
  echo "release-skip.sh: name the lane. Usage: release-skip.sh <lane> [reason]" >&2
  exit 2
fi

if [[ -f ${FILE} ]] && grep -Eq "^[[:space:]]*name[[:space:]]*=[[:space:]]*\"${lane}\"[[:space:]]*$" "${FILE}"; then
  echo "${lane}: ${reason}. Tracked in ci/unprovisioned-releases.toml, so this skip is known. Skipping (exit 78)."
  exit 78
fi

echo "::error::${lane} self-skipped its publish (${reason}), but it is not a tracked exception in ci/unprovisioned-releases.toml. The publish shipped nothing. Provision the credential on the builder, or add ${lane} to ci/unprovisioned-releases.toml with a reason and a tracking task." >&2
exit 1
