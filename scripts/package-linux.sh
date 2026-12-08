#!/usr/bin/env bash

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
artifact_name() {
  printf 'Whelk-%s-x86_64.AppImage' "$1"
}


packages_name() {
  printf '%s.packages.txt' "$(artifact_name "$1")"
}

download_url() {
  printf 'https://downloads.getwhelk.com/linux/%s/%s%s/%s' "$1" "$2" "$3" "$(artifact_name "$2")"
}

WEBKIT_HELPERS=(WebKitWebProcess WebKitNetworkProcess WebKitGPUProcess injected-bundle/libwebkitgtkinjectedbundle.so)
WEBKIT_DIR="webkitgtk-6.0"

webkit_hook() {
  cat <<'HOOK'
export WHELK_HOST_ENVIRONMENT="$(base64 -w0 <"/proc/$$/environ")"
export APPDIR="${APPDIR:-"$(dirname "$(realpath "$0")")"}"
export WEBKIT_INJECTED_BUNDLE_PATH="$APPDIR/usr/lib/webkitgtk-6.0/injected-bundle"
export LD_LIBRARY_PATH="$APPDIR/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
cd "$APPDIR/usr/lib"
HOOK
}

bundle_webkit_helpers() {
  local libexec="$1" appdir="$2" helper
  for helper in "${WEBKIT_HELPERS[@]}"; do
    if [[ ! -f "${libexec}/${helper}" ]]; then
      echo "package-linux.sh: WebKitGTK has no ${helper} in ${libexec}, so the image could not start a web view." >&2
      echo "  Install libwebkitgtk-6.0-4, or update WEBKIT_HELPERS to what this WebKitGTK ships." >&2
      return 1
    fi
    mkdir -p "$(dirname "${appdir}/usr/lib/${WEBKIT_DIR}/${helper}")"
    cp "${libexec}/${helper}" "${appdir}/usr/lib/${WEBKIT_DIR}/${helper}"
    chmod 755 "${appdir}/usr/lib/${WEBKIT_DIR}/${helper}"
  done
  mkdir -p "${appdir}/apprun-hooks"
  webkit_hook >"${appdir}/apprun-hooks/whelk-webkit.sh"
}

relocate_webkit() {
  python3 - "$1" "$2" "./${WEBKIT_DIR}" <<'PY'
import sys
library, libexec, relative = sys.argv[1], sys.argv[2].encode() + b"\0", sys.argv[3].encode()
data = open(library, "rb").read()
found = data.count(libexec)
if found != 1:
    sys.exit(
        f"package-linux.sh: {library} names {libexec[:-1].decode()} {found} times, not once, "
        "so the helper path cannot be moved into the image. Read how this WebKitGTK finds "
        "its helpers before changing the patch."
    )
if len(relative) >= len(libexec):
    sys.exit(f"package-linux.sh: {relative.decode()} is longer than the path it replaces.")
open(library, "wb").write(data.replace(libexec, relative.ljust(len(libexec), b"\0")))
PY
}

install_notices() {
  local root="$1" appdir="$2"
  mkdir -p "${appdir}/usr/share/doc/whelk/licenses"
  cp "${root}/NOTICES.md" "${appdir}/usr/share/doc/whelk/NOTICES.md"
  cp "${root}"/legal/licenses/*.txt "${appdir}/usr/share/doc/whelk/licenses/"
  chmod 644 "${appdir}/usr/share/doc/whelk/NOTICES.md" "${appdir}"/usr/share/doc/whelk/licenses/*.txt
}

install_built_libraries() {
  local built="$1" appdir="$2" library project doc
  mkdir -p "${appdir}/usr/lib"
  for library in "${built}"/lib/*; do
    cp "${library}" "${appdir}/usr/lib/"
    chmod 755 "${appdir}/usr/lib/$(basename "${library}")"
  done
  for project in "${built}"/doc/*; do
    doc="${appdir}/usr/share/doc/whelk/libraries/$(basename "${project}")"
    mkdir -p "${doc}"
    cp "${project}"/* "${doc}/"
    chmod 644 "${doc}"/*
  done
}

GPL_ONLY_PACKAGES=(libjbig0 liblzo2-2)

gpl_only_packages() {
  local package
  for package in "${GPL_ONLY_PACKAGES[@]}"; do
    awk -v name="${package}" '$1 == name { print $1 " " $2 }' "$1"
  done
}

refuse_gpl_only() {
  local found
  found="$(gpl_only_packages "$1")"
  [[ -z ${found} ]] && return 0
  echo "package-linux.sh: the image carries files from these GPL-only packages, and no GPL-only library ships in the AppImage:" >&2
  echo "${found}" | sed 's/^/  /' >&2
  echo "  Find the bundled library that links it, and build that library without it in build-appimage-libs.sh." >&2
  return 1
}

latest_json() {
  local channel="$1" version="$2" build="$3" sha="$4" size="$5"
  cat <<JSON
{
  "version": "${version}${build}",
  "channel": "${channel}",
  "url": "$(download_url "${channel}" "${version}" "${build}")",
  "sha256": "${sha}",
  "size": ${size}
}
JSON
}

write_pointer() {
  local channel="$1" version="$2" image="$3" out="$4" build="${5:-}" sha size
  case "${channel}" in
  nightly | beta | live) ;;
  *)
    echo "package-linux.sh: \"${channel}\" is not a channel. Pass nightly, beta or live." >&2
    return 2
    ;;
  esac
  if [[ ! -f ${image} ]]; then
    echo "package-linux.sh: no image at ${image}, so no pointer was written. Pass the AppImage the pointer names." >&2
    return 1
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    sha="$(sha256sum "${image}" | cut -d' ' -f1)"
  else
    sha="$(shasum -a 256 "${image}" | cut -d' ' -f1)"
  fi
  size="$(wc -c <"${image}" | tr -d ' ')"
  latest_json "${channel}" "${version}" "${build}" "${sha}" "${size}" >"${out}/latest.json"
}

FLOOR_LIBRARIES=(libgpg-error.so.0)

host_library() {
  awk -v name="$1" '$1 == name && /x86-64/ { print $NF; exit }'
}

floor_library_args() {
  local cache="$1" name path
  for name in "${FLOOR_LIBRARIES[@]}"; do
    path="$(host_library "${name}" <<<"${cache}")"
    if [[ -z ${path} ]]; then
      echo "package-linux.sh: the build host has no x86-64 ${name}, so the image cannot carry it." >&2
      echo "  Install the package that ships ${name}, or take it out of FLOOR_LIBRARIES." >&2
      return 1
    fi
    printf -- '--library\n%s\n' "${path}"
  done
}

self_test() {
  local failures=0

  local cache=$'\tlibgpg-error.so.0 (libc6) => /lib/i386-linux-gnu/libgpg-error.so.0\n\tlibgpg-error.so.0 (libc6,x86-64) => /lib/x86_64-linux-gnu/libgpg-error.so.0'
  if [[ "$(floor_library_args "${cache}" | tr '\n' ' ')" != "--library /lib/x86_64-linux-gnu/libgpg-error.so.0 " ]]; then
    echo "FAIL: the floor libraries do not resolve to the x86-64 copy: $(floor_library_args "${cache}" 2>&1)" >&2
    failures=$((failures + 1))
  fi
  if floor_library_args $'\tlibz.so.1 (libc6,x86-64) => /lib/libz.so.1' >/dev/null 2>&1; then
    echo "FAIL: a build host without a floor library was packaged" >&2
    failures=$((failures + 1))
  fi
  if ! grep -Eq '^[[:space:]]+"\$\{FLOOR_ARGS\[@\]\}" \\$' "${BASH_SOURCE[0]}"; then
    echo "FAIL: linuxdeploy is not passed the floor libraries, so the host would supply them" >&2
    failures=$((failures + 1))
  fi

  local url
  url="$(download_url live 1.2.3 "")"
  case "${url}" in
  *"/linux/live/1.2.3/Whelk-1.2.3-x86_64.AppImage") ;;
  *)
    echo "FAIL: download_url is not versioned: ${url}" >&2
    failures=$((failures + 1))
    ;;
  esac
  case "${url}" in
  *latest*)
    echo "FAIL: download_url points at a moving target: ${url}" >&2
    failures=$((failures + 1))
    ;;
  esac

  if [[ "$(download_url nightly 1.0.0 "")" == "$(download_url live 1.0.0 "")" ]]; then
    echo "FAIL: two channels at one version share a download path" >&2
    failures=$((failures + 1))
  fi

  if [[ "$(download_url nightly 1.0.0 "-1359")" == "$(download_url nightly 1.0.0 "-1360")" ]]; then
    echo "FAIL: two builds at one version share a download path" >&2
    failures=$((failures + 1))
  fi
  case "$(download_url nightly 1.0.0 "-1359")" in
  *"/linux/nightly/1.0.0-1359/Whelk-1.0.0-x86_64.AppImage") ;;
  *)
    echo "FAIL: the build stamp did not reach the path: $(download_url nightly 1.0.0 "-1359")" >&2
    failures=$((failures + 1))
    ;;
  esac
  if ! grep -q '"version": "1.0.0-1359"' <<<"$(latest_json nightly 1.0.0 "-1359" abc 1)"; then
    echo "FAIL: latest.json does not report the stamped version" >&2
    failures=$((failures + 1))
  fi

  local json
  json="$(latest_json live 1.2.3 "" abc123 4567)"
  local key
  for key in version channel url sha256 size; do
    if ! grep -q "\"${key}\"" <<<"${json}"; then
      echo "FAIL: latest.json has no ${key}" >&2
      failures=$((failures + 1))
    fi
  done
  if ! grep -q '"size": 4567' <<<"${json}"; then
    echo "FAIL: latest.json quotes the size" >&2
    failures=$((failures + 1))
  fi

  local pointer_dir
  pointer_dir="$(mktemp -d)"
  printf 'image' >"${pointer_dir}/$(artifact_name 1.2.3)"
  write_pointer beta 1.2.3 "${pointer_dir}/$(artifact_name 1.2.3)" "${pointer_dir}" -1359
  if ! grep -q '"channel": "beta"' "${pointer_dir}/latest.json" || ! grep -q '"size": 5' "${pointer_dir}/latest.json" ||
    ! grep -q '"version": "1.2.3-1359"' "${pointer_dir}/latest.json" ||
    ! grep -q '/linux/beta/1.2.3-1359/Whelk-1.2.3-x86_64.AppImage' "${pointer_dir}/latest.json"; then
    echo "FAIL: a pointer for a kept image does not name its channel, size, build and path: $(cat "${pointer_dir}/latest.json")" >&2
    failures=$((failures + 1))
  fi
  if write_pointer alpha 1.2.3 "${pointer_dir}/$(artifact_name 1.2.3)" "${pointer_dir}" 2>/dev/null; then
    echo "FAIL: a pointer was written for a channel that does not exist" >&2
    failures=$((failures + 1))
  fi
  rm -rf "${pointer_dir}"

  local artifact
  artifact="$(artifact_name 1.2.3)"
  case "${artifact}" in
  *.tar | *.tar.* | *.tgz | *.zip)
    echo "FAIL: the artifact is archive-shaped: ${artifact}" >&2
    failures=$((failures + 1))
    ;;
  esac

  local tree
  tree="$(mktemp -d)"
  mkdir -p "${tree}/libexec/injected-bundle" "${tree}/AppDir/usr/lib"
  for helper in "${WEBKIT_HELPERS[@]}"; do
    printf 'elf' >"${tree}/libexec/${helper}"
  done
  printf 'elf' >"${tree}/libexec/MiniBrowser"
  bundle_webkit_helpers "${tree}/libexec" "${tree}/AppDir" >/dev/null 2>&1
  for helper in "${WEBKIT_HELPERS[@]}"; do
    if [[ ! -x "${tree}/AppDir/usr/lib/${WEBKIT_DIR}/${helper}" ]]; then
      echo "FAIL: ${helper} is not bundled where the relocated path points" >&2
      failures=$((failures + 1))
    fi
  done
  if [[ -e "${tree}/AppDir/usr/lib/${WEBKIT_DIR}/MiniBrowser" ]]; then
    echo "FAIL: the demo browser was bundled" >&2
    failures=$((failures + 1))
  fi
  local hook="${tree}/AppDir/apprun-hooks/whelk-webkit.sh"
  if ! grep -qx 'cd "$APPDIR/usr/lib"' "${hook}" ||
    ! grep -q 'LD_LIBRARY_PATH="$APPDIR/usr/lib' "${hook}" ||
    ! grep -q 'WEBKIT_INJECTED_BUNDLE_PATH="$APPDIR/usr/lib/webkitgtk-6.0/injected-bundle"' "${hook}"; then
    echo "FAIL: the AppRun hook does not put the web process where WebKitGTK looks for it" >&2
    failures=$((failures + 1))
  fi
  if ! grep -qx 'export WHELK_HOST_ENVIRONMENT="$(base64 -w0 <"/proc/$$/environ")"' "${hook}"; then
    echo "FAIL: the AppRun hook does not keep the environment the host started the image with" >&2
    failures=$((failures + 1))
  fi
  if [[ -r /proc/self/environ ]] && [[ "$(env -i HOST_ONLY=1 bash -c "source '${hook}' 2>/dev/null; printf %s \"\${WHELK_HOST_ENVIRONMENT}\" | base64 -d | tr '\\0' '\\n'")" != *HOST_ONLY=1* ]]; then
    echo "FAIL: the kept host environment does not hold what the host set" >&2
    failures=$((failures + 1))
  fi
  if grep -q 'WEBKIT_DISABLE_SANDBOX' "${hook}"; then
    echo "FAIL: the image turns off the WebKit sandbox" >&2
    failures=$((failures + 1))
  fi
  rm -f "${tree}/libexec/WebKitGPUProcess"
  if bundle_webkit_helpers "${tree}/libexec" "${tree}/missing" 2>/dev/null; then
    echo "FAIL: a WebKitGTK with a helper missing was packaged" >&2
    failures=$((failures + 1))
  fi

  local libexec="/usr/lib/x86_64-linux-gnu/webkitgtk-6.0"
  printf 'head\0%s\0%s/injected-bundle/\0tail' "${libexec}" "${libexec}" >"${tree}/lib.so"
  local before
  before="$(wc -c <"${tree}/lib.so")"
  if ! relocate_webkit "${tree}/lib.so" "${libexec}"; then
    echo "FAIL: a library that names the helper path once was refused" >&2
    failures=$((failures + 1))
  fi
  if [[ $(($(wc -c <"${tree}/lib.so"))) -ne $((before)) ]]; then
    echo "FAIL: relocating the helper path changed the size of the library" >&2
    failures=$((failures + 1))
  fi
  if ! LC_ALL=C grep -aq "./${WEBKIT_DIR}" "${tree}/lib.so" ||
    [[ "$(LC_ALL=C grep -ac "${libexec}/injected-bundle/" "${tree}/lib.so")" != 1 ]] ||
    LC_ALL=C tr '\0' '\n' <"${tree}/lib.so" | grep -qx "${libexec}"; then
    echo "FAIL: the helper path was not replaced exactly once, or the bundle path moved with it" >&2
    failures=$((failures + 1))
  fi
  if relocate_webkit "${tree}/lib.so" "${libexec}" 2>/dev/null; then
    echo "FAIL: a library that no longer names the helper path was patched" >&2
    failures=$((failures + 1))
  fi
  printf '%s\0%s\0' "${libexec}" "${libexec}" >"${tree}/twice.so"
  if relocate_webkit "${tree}/twice.so" "${libexec}" 2>/dev/null; then
    echo "FAIL: a library that names the helper path twice was patched" >&2
    failures=$((failures + 1))
  fi

  install_notices "${ROOT}" "${tree}/AppDir"
  if [[ ! -f "${tree}/AppDir/usr/share/doc/whelk/NOTICES.md" ]] ||
    [[ ! -f "${tree}/AppDir/usr/share/doc/whelk/licenses/Apache-2.0.txt" ]] ||
    [[ $(($(ls "${tree}/AppDir/usr/share/doc/whelk/licenses" | wc -l))) -ne $(($(ls "${ROOT}"/legal/licenses/*.txt | wc -l))) ]]; then
    echo "FAIL: the image does not carry NOTICES.md and every text in legal/licenses" >&2
    failures=$((failures + 1))
  fi

  local list="${tree}.packages"
  printf 'libgtk-4-1 4.18.6+ds-2 gtk4 4.18.6+ds-2\nlibjbig0 2.1-6.1+b2 jbigkit 2.1-6.1\nliblzo2-2 2.10-3+b1 lzo2 2.10-3\nlibjbig0-dev 2.1-6.1+b2 jbigkit 2.1-6.1\n' >"${list}"
  if refuse_gpl_only "${list}" 2>/dev/null; then
    echo "FAIL: a package list that names libjbig0 and liblzo2-2 was accepted" >&2
    failures=$((failures + 1))
  fi
  if [[ "$(gpl_only_packages "${list}" | tr '\n' ' ')" != "libjbig0 2.1-6.1+b2 liblzo2-2 2.10-3+b1 " ]]; then
    echo "FAIL: the GPL-only packages are not each named once with their version: $(gpl_only_packages "${list}")" >&2
    failures=$((failures + 1))
  fi
  printf 'libgtk-4-1 4.18.6+ds-2 gtk4 4.18.6+ds-2\nlibtiff.so.6 4.7.0 tiff 4.7.0-3+deb13u3\n' >"${list}"
  if ! refuse_gpl_only "${list}" 2>/dev/null; then
    echo "FAIL: a package list with no GPL-only package was refused" >&2
    failures=$((failures + 1))
  fi
  rm -f "${list}"
  if ! grep -Eq '^python3 .*appimage-packages\.py" "\$\{APPDIR\}" --built "\$\{BUILT\}/built\.txt" >"\$\{PACKAGES\}"$' "${BASH_SOURCE[0]}" ||
    ! grep -Eq '^refuse_gpl_only "\$\{PACKAGES\}"$' "${BASH_SOURCE[0]}"; then
    echo "FAIL: the build does not record the self-built libraries, or does not refuse a GPL-only package in the list" >&2
    failures=$((failures + 1))
  fi
  if [[ $(($(grep -c '^LD_LIBRARY_PATH="\${BUILT}/lib' "${BASH_SOURCE[0]}"))) -ne 2 ]]; then
    echo "FAIL: linuxdeploy does not resolve libraries against the self-built ones on both runs, so it could bundle Debian's" >&2
    failures=$((failures + 1))
  fi

  mkdir -p "${tree}/built/lib" "${tree}/built/doc/tiff" "${tree}/built/doc/cairo"
  printf 'elf' >"${tree}/built/lib/libtiff.so.6"
  printf 'text' >"${tree}/built/doc/tiff/LICENSE.md"
  printf 'text' >"${tree}/built/doc/cairo/COPYING-MPL-1.1"
  install_built_libraries "${tree}/built" "${tree}/Built"
  if [[ ! -x "${tree}/Built/usr/lib/libtiff.so.6" ]] ||
    [[ ! -f "${tree}/Built/usr/share/doc/whelk/libraries/tiff/LICENSE.md" ]] ||
    [[ ! -f "${tree}/Built/usr/share/doc/whelk/libraries/cairo/COPYING-MPL-1.1" ]]; then
    echo "FAIL: the self-built libraries or their license texts are not where the image carries them" >&2
    failures=$((failures + 1))
  fi
  rm -rf "${tree}"

  if ! bash "${ROOT}/scripts/build-appimage-libs.sh" --self-test >/dev/null; then
    echo "FAIL: build-appimage-libs.sh fails its own self-test" >&2
    failures=$((failures + 1))
  fi

  if [[ "$(packages_name 1.2.3)" != "Whelk-1.2.3-x86_64.AppImage.packages.txt" ]]; then
    echo "FAIL: the package list is not named for the image it describes: $(packages_name 1.2.3)" >&2
    failures=$((failures + 1))
  fi

  if ! python3 "${ROOT}/scripts/appimage-packages.py" --self-test >/dev/null; then
    echo "FAIL: appimage-packages.py fails its own self-test" >&2
    failures=$((failures + 1))
  fi

  if grep -Eq '^[[:space:]]*OUTPUT=["'"'"']?appimage["'"'"']?[[:space:]]*\\?$' \
    "${BASH_SOURCE[0]}"; then
    echo "FAIL: OUTPUT names the artifact, not the plugin. Pass --output appimage." >&2
    failures=$((failures + 1))
  fi

  if [[ ${failures} -gt 0 ]]; then
    echo "package-linux.sh: ${failures} case(s) failed" >&2
    return 1
  fi
  echo "package-linux.sh: self-test clean"
}

if [[ ${1:-} == "--self-test" ]]; then
  self_test
  exit $?
fi

if [[ ${1:-} == "--pointer" ]]; then
  write_pointer "${2:?usage: package-linux.sh --pointer <channel> <version> <image> <out-dir> [<build>]}" \
    "${3:?usage: package-linux.sh --pointer <channel> <version> <image> <out-dir> [<build>]}" \
    "${4:?usage: package-linux.sh --pointer <channel> <version> <image> <out-dir> [<build>]}" \
    "${5:?usage: package-linux.sh --pointer <channel> <version> <image> <out-dir> [<build>]}" \
    "${6:-}"
  exit $?
fi

VERSION="${1:?usage: package-linux.sh <version> --channel <nightly|beta|live> [--out <dir>]}"
shift
OUT="${ROOT}/build/linux"
CHANNEL=""
BUILD=""
while [[ $# -gt 0 ]]; do
  case "$1" in
  --build)
    BUILD="${2?--build needs a stamp}"
    shift 2
    ;;
  --out)
    OUT="${2:?--out needs a directory}"
    shift 2
    ;;
  --channel)
    CHANNEL="${2:?--channel needs a name}"
    shift 2
    ;;
  *)
    echo "package-linux.sh: unknown argument $1" >&2
    exit 2
    ;;
  esac
done

case "${CHANNEL}" in
nightly | beta | live) ;;
*)
  echo "package-linux.sh: \"${CHANNEL}\" is not a channel. Pass --channel nightly, beta or live." >&2
  exit 2
  ;;
esac

DECLARED="$(sed -n 's/^version = "\(.*\)"/\1/p' "${ROOT}/linux/Cargo.toml" | head -1)"
if [[ ${VERSION} != "${DECLARED}" ]]; then
  echo "package-linux.sh: asked for ${VERSION}, linux/Cargo.toml says ${DECLARED}." >&2
  echo "Bump the crate, or tag the version it declares." >&2
  exit 1
fi

mapfile -t FLOOR_ARGS < <(floor_library_args "$(ldconfig -p)")
[[ ${#FLOOR_ARGS[@]} -eq $((2 * ${#FLOOR_LIBRARIES[@]})) ]] || exit 1

mkdir -p "${OUT}"
APPDIR="${OUT}/AppDir"
rm -rf "${APPDIR}"

echo "==> Building the client"
cargo build --release --manifest-path "${ROOT}/linux/Cargo.toml"

echo "==> Building the terminal client"
cargo build --release --manifest-path "${ROOT}/whelk-cli/Cargo.toml"

echo "==> Laying out the AppDir"
install -Dm755 "${CARGO_TARGET_DIR:-${ROOT}/target}/release/whelk-linux" "${APPDIR}/usr/bin/whelk"
install -Dm755 "${CARGO_TARGET_DIR:-${ROOT}/target}/release/whelk" "${APPDIR}/usr/bin/whelk-tui"
install -Dm644 "${ROOT}/linux/packaging/app.whelk.Whelk.desktop" \
  "${APPDIR}/usr/share/applications/app.whelk.Whelk.desktop"
install -Dm644 "${ROOT}/linux/packaging/app.whelk.Whelk.metainfo.xml" \
  "${APPDIR}/usr/share/metainfo/app.whelk.Whelk.metainfo.xml"
for size in 48 64 128 256 512; do
  install -Dm644 "${ROOT}/linux/packaging/icons/${size}/app.whelk.Whelk.png" \
    "${APPDIR}/usr/share/icons/hicolor/${size}x${size}/apps/app.whelk.Whelk.png"
done

echo "==> Bundling the WebKit helpers and the notices"
WEBKIT_LIBEXEC="$(pkg-config --variable=libdir webkitgtk-6.0)/${WEBKIT_DIR}"
bundle_webkit_helpers "${WEBKIT_LIBEXEC}" "${APPDIR}"
install_notices "${ROOT}" "${APPDIR}"

echo "==> Building libtiff without JBIG and the cairo script interpreter without LZO"
BUILT="${OUT}/libraries"
bash "${ROOT}/scripts/build-appimage-libs.sh" "${BUILT}"
install_built_libraries "${BUILT}" "${APPDIR}"

echo "==> Bundling GTK"
LD_LIBRARY_PATH="${BUILT}/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}" \
  linuxdeploy \
  --appdir "${APPDIR}" \
  --plugin gtk \
  "${FLOOR_ARGS[@]}" \
  --desktop-file "${APPDIR}/usr/share/applications/app.whelk.Whelk.desktop" \
  --icon-file "${ROOT}/linux/packaging/icons/256/app.whelk.Whelk.png" \
  --deploy-deps-only "${APPDIR}/usr/lib/${WEBKIT_DIR}" \
  --deploy-deps-only "${APPDIR}/usr/lib/${WEBKIT_DIR}/injected-bundle"

relocate_webkit "${APPDIR}/usr/lib/libwebkitgtk-6.0.so.4" "${WEBKIT_LIBEXEC}"
if ! grep -q 'apprun-hooks/"*whelk-webkit.sh' "${APPDIR}/AppRun"; then
  echo "package-linux.sh: the AppRun linuxdeploy wrote does not source whelk-webkit.sh, so WebKitGTK would not find its helpers." >&2
  exit 1
fi

echo "==> Recording the Debian packages in the image"
PACKAGES="${OUT}/$(packages_name "${VERSION}")"
python3 "${ROOT}/scripts/appimage-packages.py" "${APPDIR}" --built "${BUILT}/built.txt" >"${PACKAGES}"
refuse_gpl_only "${PACKAGES}"

echo "==> Building the image"
ARTIFACT="${OUT}/$(artifact_name "${VERSION}")"
LD_LIBRARY_PATH="${BUILT}/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}" \
  OUTPUT="${ARTIFACT}" \
  linuxdeploy \
  --appdir "${APPDIR}" \
  --output appimage

if [ ! -f "${ARTIFACT}" ]; then
  echo "package-linux: linuxdeploy reported success and wrote no ${ARTIFACT}." >&2
  echo "  What is in ${OUT}:" >&2
  ls -la "${OUT}" >&2
  echo "  What is in the working directory:" >&2
  ls -la . >&2
  exit 1
fi
chmod +x "${ARTIFACT}"

SHA="$(sha256sum "${ARTIFACT}" | cut -d' ' -f1)"
SIZE="$(stat -c%s "${ARTIFACT}")"
printf '%s  %s\n' "${SHA}" "$(basename "${ARTIFACT}")" >"${ARTIFACT}.sha256"
latest_json "${CHANNEL}" "${VERSION}" "${BUILD}" "${SHA}" "${SIZE}" >"${OUT}/latest.json"

echo
echo "Built ${ARTIFACT}"
echo "  sha256 ${SHA}"
echo "  size   ${SIZE}"
echo "  packages ${PACKAGES}"
