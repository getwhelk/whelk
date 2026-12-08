#!/usr/bin/env bash
set -euo pipefail

platform="${1:?usage: release-libwhelk-publish.sh linux|macos}"
case "$platform" in
  linux) library=build/dist/libwhelk-linux-x86_64.so; static=build/dist/libwhelk-linux-x86_64.a
         packaged=libwhelk.so; wheel_tag=manylinux_2_28_x86_64 ;;
  macos) library=build/dist/libwhelk-macos-universal.dylib; static=build/dist/libwhelk-macos-universal.a
         packaged=libwhelk.dylib; wheel_tag=macosx_11_0_universal2 ;;
  *) echo "release-libwhelk-publish.sh: $platform is not linux or macos" >&2; exit 2 ;;
esac

channel="${WHELK_CI_CHANNEL:?no channel follows from WHELK_CI_REF: run this job at main or at a beta, rc or live tag}"
build="${WHELK_CI_BUILD:?no build number: the release workflow sets WHELK_CI_BUILD from scripts/train.py build-number}"
base="$(sh scripts/xtask.sh lint-versions --print libwhelk)"
read -r pep440 npm_version tag <<<"$(python3 scripts/publish-libwhelk.py versions --channel "$channel" --build "$build" --base "$base") x x"

r2_version="$pep440"
if [ "$pep440" = none ]; then
  r2_version="$(python3 scripts/train.py release --ref "${WHELK_CI_REF:?no ref: the release workflow sets WHELK_CI_REF to the ref of the run}" --version "$base" --build "$build")"
fi
case "$platform" in
  linux) pointer_platform=linux-x86_64 ;;
  macos) pointer_platform=macos-universal ;;
esac

# The per-platform library, and a libwhelk/<channel>/latest.json pointer that
# names it, so a pinned C-ABI consumer fetches the library from one stable place
# on every channel (WHK-1774).
digest="$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$library")"
lib_size="$(wc -c < "$library")"
python3 scripts/channel-pointer.py --kind libwhelk --fetch --channel "$channel" --version "$r2_version" \
  --platform "$pointer_platform" --sha "$digest" --size "$lib_size" > build/dist/latest.json
./scripts/publish-to-r2.sh "libwhelk/${channel}" "$r2_version" "$library" "$digest" build/dist/latest.json

# The header ships on every channel, not only beta and live, and the pointer
# names it, so a C-ABI consumer gets the header and the library for one pinned
# version from one place (WHK-1774).
header_digest="$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' build/dist/libwhelk.h)"
header_size="$(wc -c < build/dist/libwhelk.h)"
python3 scripts/channel-pointer.py --kind libwhelk --fetch --channel "$channel" --version "$r2_version" \
  --platform header --sha "$header_digest" --size "$header_size" > build/dist/latest.json
./scripts/publish-to-r2.sh "libwhelk/${channel}" "$r2_version" build/dist/libwhelk.h "$header_digest" build/dist/latest.json

if [ "$pep440" = none ]; then
  echo "release-libwhelk-$platform: the $channel channel publishes the library, the header and the pointer to downloads only."
  exit 0
fi
: "${WHELK_PYPI_TOKEN:?WHELK_PYPI_TOKEN is not set. Declare it on the lane; the secret store holds it.}"

venv="${TMPDIR:-/tmp}/libwhelk-publish"
python3 -m venv "$venv"
"$venv/bin/pip" install --quiet --upgrade build wheel twine
sed -i.orig "s/^version = \".*\"/version = \"$pep440\"/" libwhelk/python/pyproject.toml
cp "$library" "libwhelk/python/whelk/$packaged"
rm -rf build/wheel
"$venv/bin/python" -m build --wheel --outdir build/wheel libwhelk/python
"$venv/bin/python" -m wheel tags --platform-tag "$wheel_tag" --remove "build/wheel/libwhelk-${pep440}-py3-none-any.whl"
rm -f "libwhelk/python/whelk/$packaged"
mv libwhelk/python/pyproject.toml.orig libwhelk/python/pyproject.toml
wheel_file="build/wheel/libwhelk-${pep440}-py3-none-${wheel_tag}.whl"
[ -f "$wheel_file" ] || { echo "::error::the wheel was not retagged to $wheel_tag" >&2; exit 1; }
"$venv/bin/twine" upload --non-interactive --skip-existing -u __token__ -p "$WHELK_PYPI_TOKEN" "$wheel_file"

python3 scripts/publish-libwhelk.py npm --channel "$channel" --build "$build" --base "$base" \
  --platform "$platform" --library "$library"
# The static library ships at beta and live only. The header already shipped
# above, on every channel.
for extra in "$static"; do
  extra_digest="$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$extra")"
  ./scripts/publish-to-r2.sh "libwhelk/${channel}" "$pep440" "$extra" "$extra_digest"
done
release_tag="libwhelk-v${npm_version}"
prerelease=()
[ "$channel" = live ] || prerelease=(--prerelease)
: "${WHELK_LIBWHELK_TOKEN:?WHELK_LIBWHELK_TOKEN is not set. Add a token with contents write on getwhelk/libwhelk as a repository secret.}"
export GH_TOKEN="$WHELK_LIBWHELK_TOKEN"
gh release view "$release_tag" --repo getwhelk/libwhelk >/dev/null 2>&1 \
  || gh release create "$release_tag" --repo getwhelk/libwhelk "${prerelease[@]}" \
       --title "libwhelk ${npm_version}" \
       --notes "Signed libwhelk libraries, the C header and the Python wheel for ${npm_version}. The source is libwhelk/ in https://github.com/getwhelk/whelk." \
  || gh release view "$release_tag" --repo getwhelk/libwhelk >/dev/null
gh release upload "$release_tag" --repo getwhelk/libwhelk --clobber "$library" "$static" build/dist/libwhelk.h "$wheel_file"
echo "release-libwhelk-$platform: published $pep440 ($npm_version, npm tag $tag) to downloads, PyPI and the getwhelk/libwhelk release $release_tag."
