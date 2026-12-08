#!/bin/sh
set -eu

script="${1:?usage: ci/step.sh <step-script>}"
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)

export CARGO_NET_RETRY="${CARGO_NET_RETRY:-5}"
export RUSTUP_MAX_RETRIES="${RUSTUP_MAX_RETRIES:-5}"
export NPM_CONFIG_FETCH_RETRIES="${NPM_CONFIG_FETCH_RETRIES:-5}"
export WHELK_CI_SOURCE="${WHELK_CI_SOURCE:-$root}"

mise_bin=
for mise_cand in "${HOME:-}/.local/bin/mise" /opt/homebrew/bin/mise; do
  if [ -x "$mise_cand" ]; then
    mise_bin=$mise_cand
    break
  fi
done
if [ -n "$mise_bin" ] && [ -f "$root/.mise.toml" ] && [ "${RUNNER_ENVIRONMENT:-}" = self-hosted ]; then
  "$mise_bin" trust --quiet "$root/.mise.toml" >/dev/null 2>&1 || true
  if ! ( cd "$root" && "$mise_bin" install ) >&2; then
    echo "ci/step.sh: mise install did not complete, so a runtime that .mise.toml declares can be missing." >&2
  fi
  for mise_tool in python node; do
    mise_where=$(cd "$root" && "$mise_bin" where "$mise_tool" 2>/dev/null || true)
    if [ -n "$mise_where" ] && [ -d "$mise_where/bin" ]; then
      PATH="$mise_where/bin:$PATH"
      export PATH
    else
      echo "ci/step.sh: mise gave no '$mise_tool' from .mise.toml. A step that needs it fails." >&2
    fi
  done
fi

if bash -eo pipefail "$script" </dev/null; then
  status=0
else
  status=$?
fi
if [ "$status" -eq 78 ]; then
  echo "::warning::The step skipped its work (exit 78). Read the line above for the reason."
  exit 0
fi
exit "$status"
