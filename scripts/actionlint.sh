#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

version=1.7.12
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) platform=linux_amd64; sum=8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8 ;;
  Darwin-arm64) platform=darwin_arm64; sum=aba9ced2dee8d27fecca3dc7feb1a7f9a52caefa1eb46f3271ea66b6e0e6953f ;;
  *) echo "actionlint.sh: no pinned actionlint for $(uname -s) $(uname -m). Run it on Linux x86_64 or macOS arm64." >&2; exit 2 ;;
esac

cache="${XDG_CACHE_HOME:-$HOME/.cache}/whelk/actionlint-$version"
binary="$cache/actionlint"
if [ ! -x "$binary" ]; then
  archive="actionlint_${version}_${platform}.tar.gz"
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  curl -fsSL --retry 5 -o "$work/$archive" \
    "https://github.com/rhysd/actionlint/releases/download/v$version/$archive"
  got="$( (sha256sum "$work/$archive" 2>/dev/null || shasum -a 256 "$work/$archive") | cut -d' ' -f1)"
  if [ "$got" != "$sum" ]; then
    echo "actionlint.sh: $archive has SHA-256 $got, not the pinned $sum. Do not run it. Check the release, then update the pin." >&2
    exit 1
  fi
  mkdir -p "$cache"
  tar -xzf "$work/$archive" -C "$work" actionlint
  mv "$work/actionlint" "$binary"
fi

shellcheck_flag=()
command -v shellcheck >/dev/null 2>&1 || shellcheck_flag=(-shellcheck=)
"$binary" ${shellcheck_flag[@]+"${shellcheck_flag[@]}"} "$@"
echo "actionlint: every workflow is valid."
