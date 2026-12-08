#!/usr/bin/env bash
set -euo pipefail

SELF="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
WINDOW_TITLE="Whelk"
X_DISPLAY=":99"
WAIT_SECS="${WHELK_START_WAIT:-90}"
STAY_SECS="${WHELK_START_STAY:-15}"
APT_OPTS=(-o Acquire::Retries=5 -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30)

APT_PACKAGES=(xvfb x11-utils dbus libegl1 libgl1 libgles2 libglx0 libglvnd0 libx11-xcb1 libx11-6
  libasound2t64 libdrm2 libexpat1 libfontconfig1 libfreetype6 libfribidi0 libgbm1
  libharfbuzz0b libthai0 libxcb1 libcom-err2)
DNF_PACKAGES=(xorg-x11-server-Xvfb xwininfo dbus-daemon mesa-libEGL mesa-libGL libglvnd-gles libglvnd-glx
  libX11-xcb libX11 alsa-lib libdrm expat fontconfig freetype fribidi mesa-libgbm
  harfbuzz libthai libxcb libcom_err)

usage() {
  echo "usage: start-appimage.sh --self-test" >&2
  echo "       start-appimage.sh --start <appimage>" >&2
  echo "       start-appimage.sh --install" >&2
  echo "       start-appimage.sh --prepare <oci-image> <local-image>" >&2
  echo "       start-appimage.sh --in <local-image> <appimage>" >&2
}

host_family() {
  local id="" id_like=""
  id="$(sed -n 's/^ID=//p' "$1" | tr -d '"')"
  id_like="$(sed -n 's/^ID_LIKE=//p' "$1" | tr -d '"')"
  case " ${id} ${id_like} " in
  *" debian "* | *" ubuntu "*) echo apt ;;
  *" fedora "* | *" rhel "*) echo dnf ;;
  *)
    echo "start-appimage.sh: ${1} names \"${id}\", and this script installs packages only with apt or dnf." >&2
    echo "  Start the AppImage on a Debian, Ubuntu or Fedora image, or add the family to host_family." >&2
    return 1
    ;;
  esac
}

install_host() {
  case "$(host_family /etc/os-release)" in
  apt)
    apt-get "${APT_OPTS[@]}" update -qq
    DEBIAN_FRONTEND=noninteractive apt-get "${APT_OPTS[@]}" install -y -qq --no-install-recommends "${APT_PACKAGES[@]}" >/dev/null
    ;;
  dnf)
    dnf install -y -q --setopt=retries=5 --setopt=timeout=30 "${DNF_PACKAGES[@]}" >/dev/null
    ;;
  esac
}

is_elf() {
  [[ "$(head -c4 "$1" | od -An -c | tr -d ' ')" == '177ELF' ]]
}

ldd_problems() {
  grep -E 'undefined symbol|not found' || true
}

unresolved() {
  local appdir="$1" file
  while IFS= read -r -d '' file; do
    is_elf "${file}" || continue
    LD_LIBRARY_PATH="${appdir}/usr/lib" ldd -r "${file}" 2>&1 | ldd_problems | sed "s|^|${file#"${appdir}/"}: |"
  done < <(find "${appdir}/usr" -type f -print0)
}

windows_named() {
  awk -v title="\"$1\":" '$1 ~ /^0x[0-9a-f]+$/ && $2 == title { print $1 }'
}

is_viewable() {
  grep -q 'Map State: IsViewable'
}

window_viewable() {
  local id
  for id in $(xwininfo -root -tree 2>/dev/null | windows_named "${WINDOW_TITLE}"); do
    xwininfo -id "${id}" 2>/dev/null | is_viewable && return 0
  done
  return 1
}

check_symbols() {
  local appimage="$1" work problems
  work="$(mktemp -d)"
  (cd "${work}" && "${appimage}" --appimage-extract >/dev/null)
  problems="$(unresolved "${work}/squashfs-root")"
  rm -rf "${work}"
  if [[ -n ${problems} ]]; then
    echo "start-appimage.sh: on $(. /etc/os-release && echo "${PRETTY_NAME}"), these libraries in the image do not resolve:" >&2
    echo "${problems}" >&2
    echo "  The image needs a library or a symbol newer than this host has. Bundle that library, or build on an older base." >&2
    return 1
  fi
  echo "start-appimage.sh: every ELF in the image resolves against this host."
}

stop_all() {
  kill "$@" 2>/dev/null || true
  wait "$@" 2>/dev/null || true
}

start() {
  local appimage log xvfb app second
  appimage="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
  check_symbols "${appimage}"
  log="$(mktemp)"
  Xvfb "${X_DISPLAY}" -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
  xvfb=$!
  export DISPLAY="${X_DISPLAY}"
  APPIMAGE_EXTRACT_AND_RUN=1 dbus-run-session -- "${appimage}" >"${log}" 2>&1 &
  app=$!
  for second in $(seq "${WAIT_SECS}"); do
    if ! kill -0 "${app}" 2>/dev/null; then
      echo "start-appimage.sh: the client exited after ${second} s and mapped no window. Its output:" >&2
      cat "${log}" >&2
      stop_all "${xvfb}"
      return 1
    fi
    window_viewable && break
    if [[ ${second} -eq ${WAIT_SECS} ]]; then
      echo "start-appimage.sh: the client mapped no \"${WINDOW_TITLE}\" window in ${WAIT_SECS} s. Its output:" >&2
      cat "${log}" >&2
      stop_all "${app}" "${xvfb}"
      return 1
    fi
    sleep 1
  done
  sleep "${STAY_SECS}"
  if ! kill -0 "${app}" 2>/dev/null || ! window_viewable; then
    echo "start-appimage.sh: the client mapped its window and did not stay up for ${STAY_SECS} s. Its output:" >&2
    cat "${log}" >&2
    stop_all "${app}" "${xvfb}"
    return 1
  fi
  stop_all "${app}" "${xvfb}"
  echo "start-appimage.sh: on $(. /etc/os-release && echo "${PRETTY_NAME}"), the client mapped its window and stayed up for ${STAY_SECS} s."
}

bah() { buildah --storage-driver vfs "$@"; }

prepare_image() {
  local image="$1" name="$2" ctr status=0 attempt
  for attempt in 1 2 3 4 5; do
    ctr="$(bah from --quiet --platform linux/amd64 "${image}")" && break
    if [[ ${attempt} -eq 5 ]]; then
      echo "start-appimage.sh: could not pull ${image} after 5 tries. The registry did not answer." >&2
      return 1
    fi
    sleep "$((attempt * 5))"
  done
  bah copy --quiet "${ctr}" "${SELF}" /whelk/start-appimage.sh >/dev/null
  bah run --isolation chroot "${ctr}" -- bash /whelk/start-appimage.sh --install || status=$?
  if [[ ${status} -eq 0 ]]; then
    bah commit --quiet "${ctr}" "${name}" >/dev/null || status=$?
  fi
  bah rm "${ctr}" >/dev/null
  if [[ ${status} -ne 0 ]]; then
    echo "start-appimage.sh: ${image} with the start packages did not become ${name}. Run --prepare again when the package mirror answers." >&2
    return "${status}"
  fi
  echo "start-appimage.sh: ${name} is ${image} with the start packages."
}

in_image() {
  local image="$1" appimage="$2" ctr status=0
  if ! bah inspect --type image "${image}" >/dev/null 2>&1; then
    echo "start-appimage.sh: no local image ${image}. Make it in the setup step with --prepare, so the start downloads nothing." >&2
    return 1
  fi
  ctr="$(bah from --quiet --pull=never "${image}")"
  bah copy --quiet "${ctr}" "${appimage}" /whelk/Whelk.AppImage >/dev/null
  bah copy --quiet "${ctr}" "${SELF}" /whelk/start-appimage.sh >/dev/null
  bah run --isolation chroot "${ctr}" -- bash /whelk/start-appimage.sh --start /whelk/Whelk.AppImage || status=$?
  bah rm "${ctr}" >/dev/null
  return "${status}"
}

self_test() {
  local work failures=0
  work="$(mktemp -d)"
  fail() {
    echo "FAIL: $1" >&2
    failures=$((failures + 1))
  }

  printf 'NAME="Ubuntu"\nID=ubuntu\nID_LIKE=debian\n' >"${work}/ubuntu"
  printf 'ID=debian\n' >"${work}/debian"
  printf 'ID=fedora\n' >"${work}/fedora"
  printf 'ID=arch\n' >"${work}/arch"
  [[ "$(host_family "${work}/ubuntu")" == apt ]] || fail "Ubuntu does not install with apt"
  [[ "$(host_family "${work}/debian")" == apt ]] || fail "Debian does not install with apt"
  [[ "$(host_family "${work}/fedora")" == dnf ]] || fail "Fedora does not install with dnf"
  host_family "${work}/arch" >/dev/null 2>&1 && fail "an unknown family was given a package manager"

  local tree='xwininfo: Window id: 0x1e7 (the root window) (has no name)
     2 children:
     0x400003 "Whelk": ("whelk" "Whelk")  1280x800+0+0  +0+0
     0x400001 (has no name): ()  1x1+-1+-1  +-1+-1
     0x400009 "Whelk Settings": ("whelk" "Whelk")  600x400+0+0  +0+0'
  [[ "$(windows_named Whelk <<<"${tree}")" == 0x400003 ]] || fail "the window named Whelk is not found, or a longer title matches it"
  [[ -z "$(windows_named Absent <<<"${tree}")" ]] || fail "a window with another name was taken for the client"

  printf '  Map State: IsViewable\n' | is_viewable || fail "a viewable window reads as unmapped"
  printf '  Map State: IsUnMapped\n' | is_viewable && fail "an unmapped window reads as viewable"

  local ldd_out='	linux-vdso.so.1 (0x00007ffd)
	libgcrypt.so.20 => /a/usr/lib/libgcrypt.so.20 (0x00007f)
	libthai.so.0 => not found
undefined symbol: gpgrt_add_post_log_func, version GPG_ERROR_1.0	(/a/usr/lib/libgcrypt.so.20)'
  [[ "$(ldd_problems <<<"${ldd_out}" | wc -l | tr -d ' ')" == 2 ]] || fail "ldd_problems misses a missing library or an undefined symbol"
  [[ -z "$(ldd_problems <<<"	libc.so.6 => /lib/libc.so.6 (0x7f)")" ]] || fail "ldd_problems reports a resolved library"

  printf '\177ELF\002' >"${work}/elf"
  printf '#!/bin/sh\n' >"${work}/script"
  is_elf "${work}/elf" || fail "an ELF file is not read as ELF"
  is_elf "${work}/script" && fail "a script is read as ELF"

  local package
  for package in xvfb x11-utils dbus libgbm1 libharfbuzz0b; do
    [[ " ${APT_PACKAGES[*]} " == *" ${package} "* ]] || fail "apt does not install ${package}"
  done
  for package in xorg-x11-server-Xvfb xwininfo dbus-daemon mesa-libgbm harfbuzz; do
    [[ " ${DNF_PACKAGES[*]} " == *" ${package} "* ]] || fail "dnf does not install ${package}"
  done
  [[ " ${APT_OPTS[*]} " == *" Acquire::Retries=5 "* ]] || fail "apt does not retry a fetch that failed"
  [[ " ${APT_PACKAGES[*]} " == *" libgpg-error0 "* || " ${DNF_PACKAGES[*]} " == *" libgpg-error "* ]] &&
    fail "the host install pulls a newer libgpg-error than the base image has, which hides the fault this script exists to catch"

  rm -rf "${work}"
  if [[ ${failures} -gt 0 ]]; then
    echo "start-appimage.sh: ${failures} case(s) failed" >&2
    return 1
  fi
  echo "start-appimage.sh: self-test clean"
}

case "${1:-}" in
--self-test) self_test ;;
--start) start "${2:?$(usage)}" ;;
--install) install_host ;;
--prepare) prepare_image "${2:?$(usage)}" "${3:?$(usage)}" ;;
--in) in_image "${2:?$(usage)}" "${3:?$(usage)}" ;;
*)
  usage
  exit 2
  ;;
esac
