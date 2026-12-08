#!/usr/bin/env bash
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEFAULT_PIN="${HERE}/../linux/packaging/appimage-libs.pin"
GPL_ONLY_LIBRARIES=(libjbig.so.0 liblzo2.so.2)
TIFF_URL="https://download.osgeo.org/libtiff/tiff-@VERSION@.tar.xz"
TIFF_DEBIAN_URL="https://snapshot.debian.org/archive/debian/@SNAPSHOT@/pool/main/t/tiff/tiff_@VERSION@.debian.tar.xz"
CAIRO_URL="https://cairographics.org/releases/cairo-@VERSION@.tar.xz"

usage() {
  echo "usage: build-appimage-libs.sh <out-dir>" >&2
  echo "       build-appimage-libs.sh --self-test" >&2
}

pin_file() {
  printf '%s' "${APPIMAGE_LIBS_PIN:-${DEFAULT_PIN}}"
}

pin() {
  local value
  value="$(sed -n "s/^$1=//p" "$(pin_file)" | head -1)"
  if [[ -z ${value} ]]; then
    echo "build-appimage-libs.sh: $(pin_file) names no $1. Write $1=<value> in it." >&2
    return 1
  fi
  printf '%s' "${value}"
}

fetch() {
  local url="$1" want="$2" path="$3" got
  curl -fsSL --retry 5 --retry-delay 5 --retry-all-errors --connect-timeout 30 -o "${path}" "${url}"
  got="$(sha256sum "${path}" | cut -d' ' -f1)"
  if [[ ${got} != "${want}" ]]; then
    rm -f "${path}"
    echo "build-appimage-libs.sh: ${url} hashed ${got}, not the ${want} that $(pin_file) pins. Nothing was built." >&2
    echo "  Check the download, or move the pin in a reviewed change." >&2
    return 1
  fi
}

apply_series() {
  local tree="$1" patches="$2" name
  while IFS= read -r name; do
    [[ -z ${name} || ${name} == \#* ]] && continue
    if [[ ! -f "${patches}/${name}" ]]; then
      echo "build-appimage-libs.sh: the series names ${name}, and ${patches} has no such patch." >&2
      return 1
    fi
    patch -s -p1 -d "${tree}" <"${patches}/${name}"
  done <"${patches}/series"
}

dynamic_symbols() {
  objdump -T "$1" | awk '/\*UND\*/ { next } NF >= 6 && $1 ~ /^[0-9a-f]+$/ { print $NF "@" $(NF - 1) }' | sort -u
}

needed() {
  objdump -p "$1" | awk '$1 == "NEEDED" { print $2 }' | sort -u
}

soname() {
  objdump -p "$1" | awk '$1 == "SONAME" { print $2 }'
}

gpl_only_needed() {
  local name gpl
  while IFS= read -r name; do
    for gpl in "${GPL_ONLY_LIBRARIES[@]}"; do
      [[ ${name} == "${gpl}" ]] && echo "${name}"
    done
  done
  return 0
}

missing_from() {
  comm -23 <(sort -u <<<"$1") <(sort -u <<<"$2")
}

system_library() {
  ldconfig -p | awk -v name="$1" '$1 == name && /x86-64/ { print $NF; exit }'
}

check_library() {
  local built="$1" name="$2" distro gpl lost_symbols lost_needed
  if [[ "$(soname "${built}")" != "${name}" ]]; then
    echo "build-appimage-libs.sh: ${built} has the soname $(soname "${built}"), not ${name}." >&2
    return 1
  fi
  if objdump -p "${built}" | grep -Eq '^ +(RPATH|RUNPATH) '; then
    echo "build-appimage-libs.sh: ${built} carries a search path from its build tree. Take it from the installed tree." >&2
    return 1
  fi
  gpl="$(needed "${built}" | gpl_only_needed)"
  if [[ -n ${gpl} ]]; then
    echo "build-appimage-libs.sh: ${name} still links ${gpl}, which is GPL-only. Turn that feature off in its build." >&2
    return 1
  fi
  distro="$(system_library "${name}")"
  if [[ -z ${distro} ]]; then
    echo "build-appimage-libs.sh: the build host has no x86-64 ${name} to compare the build with." >&2
    echo "  Install the Debian package that ships ${name}." >&2
    return 1
  fi
  lost_symbols="$(missing_from "$(dynamic_symbols "${distro}")" "$(dynamic_symbols "${built}")")"
  if [[ -n ${lost_symbols} ]]; then
    echo "build-appimage-libs.sh: ${name} does not export these symbols that ${distro} exports, so GTK would not resolve against it:" >&2
    echo "${lost_symbols}" >&2
    return 1
  fi
  lost_needed="$(missing_from "$(needed "${distro}" | grep -vxF -f <(printf '%s\n' "${GPL_ONLY_LIBRARIES[@]}") || true)" "$(needed "${built}")")"
  if [[ -n ${lost_needed} ]]; then
    echo "build-appimage-libs.sh: ${name} does not link these libraries that ${distro} links, so a feature is missing from the build:" >&2
    echo "${lost_needed}" >&2
    echo "  Install the development package for each one, and build again." >&2
    return 1
  fi
}

build_flags() {
  DEB_BUILD_MAINT_OPTIONS=hardening=+all dpkg-buildflags --get "$1"
}

build_tiff() {
  local work="$1" out="$2" version debian src
  version="$(pin TIFF_VERSION)"
  debian="$(pin TIFF_DEBIAN_VERSION)"
  src="${work}/tiff-${version}"
  fetch "${TIFF_URL//@VERSION@/${version}}" "$(pin TIFF_SHA256)" "${work}/tiff.tar.xz"
  fetch "$(sed -e "s/@SNAPSHOT@/$(pin TIFF_DEBIAN_SNAPSHOT)/" -e "s/@VERSION@/${debian//+/%2B}/" <<<"${TIFF_DEBIAN_URL}")" \
    "$(pin TIFF_DEBIAN_SHA256)" "${work}/tiff-debian.tar.xz"
  tar -xf "${work}/tiff.tar.xz" -C "${work}"
  tar -xf "${work}/tiff-debian.tar.xz" -C "${src}"
  apply_series "${src}" "${src}/debian/patches"
  (
    cd "${src}"
    CFLAGS="$(build_flags CFLAGS)" CPPFLAGS="$(build_flags CPPFLAGS)" \
      LDFLAGS="$(build_flags LDFLAGS) -Wl,--as-needed" \
      ./configure --quiet --prefix=/usr --libdir=/usr/lib/x86_64-linux-gnu \
      --enable-ld-version-script --disable-jbig --disable-cxx \
      --disable-docs --disable-tools --disable-tests --disable-contrib --disable-static >/dev/null
    make -s -j "$(nproc)" -C port >/dev/null
    make -s -j "$(nproc)" -C libtiff >/dev/null
  )
  install -Dm755 "${src}/libtiff/.libs/libtiff.so.6" "${out}/lib/libtiff.so.6"
  install -Dm644 "${src}/LICENSE.md" "${out}/doc/tiff/LICENSE.md"
  check_library "${out}/lib/libtiff.so.6" libtiff.so.6
  printf 'libtiff.so.6 %s tiff %s\n' "${version}" "${debian}" >>"${out}/built.txt"
}

build_cairo() {
  local work="$1" out="$2" version src
  version="$(pin CAIRO_VERSION)"
  src="${work}/cairo-${version}"
  fetch "${CAIRO_URL//@VERSION@/${version}}" "$(pin CAIRO_SHA256)" "${work}/cairo.tar.xz"
  tar -xf "${work}/cairo.tar.xz" -C "${work}"
  CFLAGS="$(build_flags CFLAGS)" CPPFLAGS="$(build_flags CPPFLAGS)" \
    LDFLAGS="$(build_flags LDFLAGS) -Wl,-O1 -Wl,-z,defs" \
    meson setup "${work}/cairo-build" "${src}" \
    --buildtype=plain --prefix=/usr --libdir=lib/x86_64-linux-gnu \
    -Dlzo=disabled -Dtests=disabled -Dspectre=disabled -Dsymbol-lookup=disabled \
    -Dtee=enabled -Dquartz=disabled -Dgtk_doc=false >/dev/null
  meson compile -C "${work}/cairo-build" >/dev/null
  meson install -C "${work}/cairo-build" --no-rebuild --quiet --tags runtime --destdir "${work}/cairo-stage" >/dev/null
  install -Dm755 "${work}/cairo-stage/usr/lib/x86_64-linux-gnu/libcairo-script-interpreter.so.2" \
    "${out}/lib/libcairo-script-interpreter.so.2"
  local license
  for license in COPYING COPYING-LGPL-2.1 COPYING-MPL-1.1; do
    install -Dm644 "${src}/${license}" "${out}/doc/cairo/${license}"
  done
  check_library "${out}/lib/libcairo-script-interpreter.so.2" libcairo-script-interpreter.so.2
  printf 'libcairo-script-interpreter.so.2 %s cairo %s\n' "${version}" "${version}" >>"${out}/built.txt"
}

host_tiff_version() {
  dpkg-query -W -f='${Version}' libtiff6 2>/dev/null
}

check_tiff_pin() {
  local host pinned
  host="$(host_tiff_version)"
  pinned="$(pin TIFF_DEBIAN_VERSION)"
  if [[ -z ${host} ]]; then
    echo "build-appimage-libs.sh: the build host has no libtiff6, so the pinned Debian patches cannot be checked against Debian. Install libtiff6, then run this again." >&2
    return 1
  fi
  if dpkg --compare-versions "${host}" gt "${pinned}"; then
    echo "build-appimage-libs.sh: Debian ships libtiff6 ${host}, which is newer than the pinned patches ${pinned}, so the image would miss a Debian fix. Move TIFF_DEBIAN_VERSION, TIFF_DEBIAN_SNAPSHOT and TIFF_DEBIAN_SHA256 in linux/packaging/appimage-libs.pin to ${host}, then run this again." >&2
    return 1
  fi
}

build() {
  local out="$1" work
  if [[ -d ${out} && ! -f "${out}/built.txt" && -n "$(ls -A "${out}")" ]]; then
    echo "build-appimage-libs.sh: ${out} holds files that this script did not write, so it does not delete them. Pass an empty or new directory." >&2
    return 1
  fi
  check_tiff_pin || return 1
  rm -rf "${out}"
  mkdir -p "${out}"
  : >"${out}/built.txt"
  work="$(mktemp -d)"
  build_tiff "${work}" "${out}"
  build_cairo "${work}" "${out}"
  rm -rf "${work}"
  echo "build-appimage-libs.sh: built $(cut -d' ' -f1 "${out}/built.txt" | tr '\n' ' ')without JBIG and LZO, in ${out}"
}

self_test() {
  local work failures=0
  work="$(mktemp -d)"
  fail() {
    echo "FAIL: $1" >&2
    failures=$((failures + 1))
  }

  printf 'A_VERSION=1.2.3\nA_SHA256=abc\n' >"${work}/pin"
  [[ "$(APPIMAGE_LIBS_PIN="${work}/pin" pin A_VERSION)" == 1.2.3 ]] || fail "a pinned value is not read"
  APPIMAGE_LIBS_PIN="${work}/pin" pin B_VERSION >/dev/null 2>&1 && fail "a key the pin does not name was read"

  local key
  for key in TIFF_SHA256 TIFF_DEBIAN_SHA256 CAIRO_SHA256; do
    [[ "$(pin "${key}")" =~ ^[0-9a-f]{64}$ ]] || fail "the committed pin names no SHA-256 for ${key}"
  done
  [[ "$(pin TIFF_DEBIAN_VERSION)" == "$(pin TIFF_VERSION)"-* ]] ||
    fail "the Debian patches are not for the libtiff version the pin builds"
  [[ "$(pin TIFF_DEBIAN_SNAPSHOT)" =~ ^[0-9]{8}T[0-9]{6}Z$ ]] || fail "the Debian snapshot is not a snapshot timestamp"

  curl() {
    local out="" arg
    while [[ $# -gt 1 ]]; do
      arg="$1"
      shift
      [[ ${arg} == -o ]] && out="$1"
    done
    cp "${1#file://}" "${out}"
  }
  printf 'source' >"${work}/source"
  local good
  good="$(sha256sum "${work}/source" | cut -d' ' -f1)"
  fetch "file://${work}/source" "${good}" "${work}/fetched" 2>/dev/null || fail "a download that matches its pin was refused"
  if fetch "file://${work}/source" "$(printf '0%.0s' {1..64})" "${work}/wrong" 2>/dev/null; then
    fail "a download that does not match its pin was accepted"
  fi
  [[ -e "${work}/wrong" ]] && fail "a download that does not match its pin was left on disk"
  unset -f curl

  patch() {
    local name
    name="$(cat)"
    echo "${name}" >>"${work}/applied"
  }
  mkdir -p "${work}/patches"
  printf 'first\n' >"${work}/patches/one.patch"
  printf 'second\n' >"${work}/patches/two.patch"
  printf '# a comment\none.patch\n\ntwo.patch\n' >"${work}/patches/series"
  apply_series "${work}/tree" "${work}/patches" 2>/dev/null || fail "a series of patches did not apply"
  [[ "$(tr '\n' ' ' <"${work}/applied")" == "first second " ]] || fail "the series did not apply each patch once, in its order"
  printf 'one.patch\nabsent.patch\n' >"${work}/patches/series"
  apply_series "${work}/tree" "${work}/patches" 2>/dev/null && fail "a series that names a missing patch applied"
  unset -f patch

  [[ "$(printf 'libz.so.1\nlibjbig.so.0\nliblzo2.so.2\nlibjbig.so.0.1\n' | gpl_only_needed | tr '\n' ' ')" == "libjbig.so.0 liblzo2.so.2 " ]] ||
    fail "a GPL-only library in NEEDED is not found, or another library is taken for one"
  [[ -z "$(printf 'libz.so.1\nlibm.so.6\n' | gpl_only_needed)" ]] || fail "a permissive NEEDED list reads as GPL-only"

  [[ "$(missing_from $'TIFFOpen@LIBTIFF_4.0\nTIFFClose@LIBTIFF_4.0' $'TIFFOpen@LIBTIFF_4.0')" == "TIFFClose@LIBTIFF_4.0" ]] ||
    fail "a symbol the build lost is not reported"
  [[ -z "$(missing_from $'TIFFOpen@LIBTIFF_4.0' $'TIFFOpen@LIBTIFF_4.0\nTIFFNew@LIBTIFF_4.7')" ]] ||
    fail "a symbol the build added is reported as lost"
  [[ "$(missing_from $'TIFFOpen@LIBTIFF_4.0' $'TIFFOpen@Base')" == "TIFFOpen@LIBTIFF_4.0" ]] ||
    fail "a symbol that lost its version is not reported"

  local dump='
/x/libtiff.so.6:     file format elf64-x86-64

DYNAMIC SYMBOL TABLE:
0000000000000000      DF *UND*	0000000000000000 (GLIBC_2.2.5) free
0000000000012340 g    DF .text	0000000000000042  LIBTIFF_4.0 TIFFOpen
0000000000012380 g    DF .text	0000000000000042  LIBTIFF_4.0 TIFFClose'
  objdump() { printf '%s\n' "${dump}"; }
  [[ "$(dynamic_symbols x | tr '\n' ' ')" == "TIFFClose@LIBTIFF_4.0 TIFFOpen@LIBTIFF_4.0 " ]] ||
    fail "the exported symbols are not read with their versions, or an undefined one is counted"
  unset -f objdump

  mkdir -p "${work}/someone"
  printf 'keep' >"${work}/someone/file"
  build "${work}/someone" 2>/dev/null && fail "a directory of files the script did not write was taken as the output"
  [[ -f "${work}/someone/file" ]] || fail "the script deleted a directory it did not write"

  grep -Eq '^ +--enable-ld-version-script --disable-(jbig) ' "${BASH_SOURCE[0]}" || fail "libtiff is not configured without JBIG"
  grep -Eq '^ +-Dlzo=(disabled) ' "${BASH_SOURCE[0]}" || fail "cairo is not configured without LZO"

  dpkg() {
    [[ $1 == --compare-versions && $3 == gt ]] || return 2
    [[ $2 == "4.7.0-3+deb13u4" ]]
  }
  host_tiff_version() { echo "$(pin TIFF_DEBIAN_VERSION)"; }
  check_tiff_pin 2>/dev/null || fail "a host libtiff6 equal to the pin was refused"
  host_tiff_version() { echo "4.7.0-3+deb13u4"; }
  check_tiff_pin 2>/dev/null && fail "a host libtiff6 newer than the pin was accepted"
  host_tiff_version() { echo ""; }
  check_tiff_pin 2>/dev/null && fail "a host with no libtiff6 was accepted"
  unset -f dpkg host_tiff_version

  rm -rf "${work}"
  if [[ ${failures} -gt 0 ]]; then
    echo "build-appimage-libs.sh: ${failures} case(s) failed" >&2
    return 1
  fi
  echo "build-appimage-libs.sh: self-test clean"
}

case "${1:-}" in
--self-test) self_test ;;
"" | -*)
  usage
  exit 2
  ;;
*) build "$1" ;;
esac
