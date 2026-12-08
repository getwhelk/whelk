#!/bin/bash
set -euo pipefail

: "${GH_TOKEN:?GH_TOKEN is not set. Give the fail-fast job the job token.}"
run="$GITHUB_RUN_ID"
repo="$GITHUB_REPOSITORY"
jobs_url="repos/$repo/actions/runs/$run/attempts/${GITHUB_RUN_ATTEMPT:-1}/jobs?per_page=100"

while :; do
  jobs="$(gh api --paginate "$jobs_url" \
    --jq '.jobs[] | select(.name | endswith("fail-fast") | not) | [.status, (.conclusion // "-"), .name] | @tsv')"
  failed="$(awk -F'\t' '$2 == "failure" { print $3; exit }' <<<"$jobs")"
  if [ -n "$failed" ]; then
    echo "::error::$failed failed, so fail-fast cancels the rest of this run."
    gh run cancel "$run" -R "$repo"
    exit 0
  fi
  awk -F'\t' '$1 != "completed" { open = 1 } END { exit !open }' <<<"$jobs" || exit 0
  sleep 20
done
