#!/usr/bin/env bash
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
DEFAULT_PIN="$HERE/../whelk-server/llama-cpp.pin"
ENGINE_DIR=whelk-llama
MACOS_DEPLOYMENT_TARGET=13.3
LINUX_CC=clang-19
LINUX_CXX=clang++-19
LINUX_GCC=11

usage() {
    echo "usage: build-llama-server.sh linux <amd64|arm64> <out-dir>" >&2
    echo "       build-llama-server.sh macos <out-dir>" >&2
    echo "       build-llama-server.sh check-linux <engine-dir> <x86-64|aarch64>" >&2
    echo "       build-llama-server.sh package <engine-dir> <tarball>" >&2
    echo "       build-llama-server.sh --self-test" >&2
}

pin_file() {
    printf '%s' "${LLAMA_CPP_PIN:-$DEFAULT_PIN}"
}

pin() {
    local value
    value="$(sed -n "s/^$1=//p" "$(pin_file)" | head -1)"
    [ -n "$value" ] || {
        echo "::error::$(pin_file) names no $1. Write $1=<value> in it." >&2
        return 1
    }
    printf '%s' "$value"
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

cpu_count() {
    getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu
}

fetch_pinned() {
    local name="$1" prefix="$2" url="$3" dest="$4" tag sha tarball got
    tag="$(pin "${prefix}_TAG")"
    sha="$(pin "${prefix}_SHA256")"
    url="${url//@TAG@/$tag}"
    tarball="$dest.tar.gz"
    mkdir -p "$(dirname "$dest")"
    curl -fsSL --retry 5 --retry-delay 5 --retry-all-errors --connect-timeout 30 -o "$tarball" "$url"
    got="$(sha256_of "$tarball")"
    [ "$got" = "$sha" ] || {
        rm -f "$tarball"
        echo "::error::the $name $tag source hashed $got, not the $sha that $(pin_file) pins. Nothing was built. Check the download, or move the pin in a reviewed change." >&2
        return 1
    }
    mkdir -p "$dest"
    tar -xzf "$tarball" -C "$dest" --strip-components=1
    rm -f "$tarball"
}

fetch() {
    fetch_pinned llama.cpp LLAMA_CPP \
        "${LLAMA_CPP_URL:-https://github.com/ggml-org/llama.cpp/archive/refs/tags/@TAG@.tar.gz}" "$1"
}

fetch_vulkan_headers() {
    fetch_pinned Vulkan-Headers VULKAN_HEADERS \
        "${VULKAN_HEADERS_URL:-https://github.com/KhronosGroup/Vulkan-Headers/archive/refs/tags/@TAG@.tar.gz}" "$1"
}

common_flags() {
    local tag commit
    tag="$(pin LLAMA_CPP_TAG)"
    commit="$(pin LLAMA_CPP_COMMIT)"
    printf '%s\n' \
        -DCMAKE_BUILD_TYPE=Release \
        "-DLLAMA_BUILD_NUMBER=${tag#b}" \
        "-DLLAMA_BUILD_COMMIT=${commit:0:7}" \
        -DLLAMA_BUILD_TESTS=OFF \
        -DLLAMA_BUILD_EXAMPLES=OFF \
        -DLLAMA_BUILD_TOOLS=ON \
        -DLLAMA_BUILD_SERVER=ON \
        -DLLAMA_BUILD_APP=OFF \
        -DLLAMA_BUILD_UI=OFF \
        -DLLAMA_USE_PREBUILT_UI=OFF \
        -DLLAMA_OPENSSL=OFF \
        -DGGML_NATIVE=OFF \
        -DGGML_OPENMP=OFF
}

linux_flags() {
    printf '%s\n' \
        -DBUILD_SHARED_LIBS=ON \
        -DGGML_BACKEND_DL=ON \
        -DGGML_CPU_ALL_VARIANTS=ON \
        -DGGML_VULKAN=ON \
        -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON \
        '-DCMAKE_INSTALL_RPATH=$ORIGIN' \
        -DCMAKE_PLATFORM_NO_VERSIONED_SONAME=ON
}

macos_flags() {
    printf '%s\n' \
        -DBUILD_SHARED_LIBS=OFF \
        "-DCMAKE_OSX_ARCHITECTURES=$1" \
        "-DCMAKE_OSX_DEPLOYMENT_TARGET=$MACOS_DEPLOYMENT_TARGET"
    case "$1" in
        arm64) printf '%s\n' -DGGML_METAL=ON -DGGML_METAL_EMBED_LIBRARY=ON ;;
        x86_64) printf '%s\n' -DGGML_METAL=OFF -DGGML_AVX=ON -DGGML_AVX2=ON -DGGML_FMA=ON -DGGML_F16C=ON -DGGML_BMI2=ON ;;
    esac
}

gnu_triple() {
    case "$1" in
        amd64) echo x86_64-linux-gnu ;;
        arm64) echo aarch64-linux-gnu ;;
        *) return 1 ;;
    esac
}

linux_toolchain() {
    local triple="$1" cross="$2" file="$3" gcc_dir
    if [ "$cross" = yes ]; then
        gcc_dir="/usr/lib/gcc-cross/$triple/$LINUX_GCC"
        printf 'set(CMAKE_SYSTEM_NAME Linux)\nset(CMAKE_SYSTEM_PROCESSOR %s)\nset(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)\n' "${triple%%-*}" > "$file"
    else
        gcc_dir="/usr/lib/gcc/$triple/$LINUX_GCC"
        : > "$file"
    fi
    cat >> "$file" <<EOF
set(CMAKE_C_COMPILER $LINUX_CC)
set(CMAKE_CXX_COMPILER $LINUX_CXX)
set(CMAKE_C_COMPILER_TARGET $triple)
set(CMAKE_CXX_COMPILER_TARGET $triple)
set(CMAKE_LIBRARY_ARCHITECTURE $triple)
set(CMAKE_C_FLAGS_INIT "--gcc-install-dir=$gcc_dir")
set(CMAKE_CXX_FLAGS_INIT "--gcc-install-dir=$gcc_dir")
set(CMAKE_EXE_LINKER_FLAGS_INIT "--gcc-install-dir=$gcc_dir -static-libstdc++")
set(CMAKE_SHARED_LINKER_FLAGS_INIT "--gcc-install-dir=$gcc_dir -static-libstdc++")
set(CMAKE_MODULE_LINKER_FLAGS_INIT "--gcc-install-dir=$gcc_dir -static-libstdc++")
EOF
}

configure_and_build() {
    local source="$1" build="$2"
    shift 2
    cmake -S "$source" -B "$build" "$@"
    cmake --build "$build" --target llama-server --parallel "$(cpu_count)"
}

build_linux() {
    local arch="$1" out="$2" host work triple strip flag flags
    triple="$(gnu_triple "$arch")" || {
        echo "::error::$arch is not a Linux architecture this script builds. Use amd64 or arm64." >&2
        return 2
    }
    host="$(dpkg --print-architecture)"
    work="${LLAMA_CPP_WORK:-$(mktemp -d)}"
    fetch "$work/src"
    fetch_vulkan_headers "$work/vulkan-headers"
    flags=("-DVulkan_INCLUDE_DIR=$work/vulkan-headers/include")
    while IFS= read -r flag; do flags+=("$flag"); done < <(common_flags; linux_flags)
    strip=strip
    if [ "$arch" = "$host" ]; then
        linux_toolchain "$triple" no "$work/toolchain.cmake"
    else
        linux_toolchain "$triple" yes "$work/toolchain.cmake"
        strip="$triple-strip"
    fi
    flags+=("-DCMAKE_TOOLCHAIN_FILE=$work/toolchain.cmake")
    configure_and_build "$work/src" "$work/build" "${flags[@]}"
    rm -rf "$out"
    mkdir -p "$out"
    cp "$work/build/bin/llama-server" "$work/build/bin/"*.so "$out/"
    "$strip" --strip-unneeded "$out/llama-server" "$out/"*.so
}

build_macos() {
    local out="$1" work arch flag flags
    work="${LLAMA_CPP_WORK:-$(mktemp -d)}"
    fetch "$work/src"
    for arch in arm64 x86_64; do
        flags=()
        while IFS= read -r flag; do flags+=("$flag"); done < <(common_flags; macos_flags "$arch")
        configure_and_build "$work/src" "$work/build-$arch" "${flags[@]}"
    done
    rm -rf "$out"
    mkdir -p "$out"
    lipo -create -output "$out/llama-server" \
        "$work/build-arm64/bin/llama-server" "$work/build-x86_64/bin/llama-server"
    strip -x "$out/llama-server"
    lipo -info "$out/llama-server" | grep -q "x86_64 arm64"
}

check_linux() {
    local engine="$1" machine="$2" object needed
    [ -x "$engine/llama-server" ] || {
        echo "::error::$engine holds no executable llama-server." >&2
        return 1
    }
    for object in "$engine/llama-server" "$engine"/*.so; do
        "${FILE_CMD:-file}" "$object" | grep -q "ELF 64-bit.*$machine" || {
            echo "::error::$object is not a 64-bit $machine ELF file. Check the build target." >&2
            return 1
        }
        needed="$("${READELF:-readelf}" -d "$object" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')"
        if printf '%s\n' "$needed" | grep -qE '^lib(stdc\+\+|gomp)\.so'; then
            echo "::error::$object needs $(printf '%s ' $needed)at run time. The engine links libstdc++ statically and uses no OpenMP, so a host without them still runs it." >&2
            return 1
        fi
        case "$(basename "$object")" in
            libggml-vulkan.so) ;;
            *)
                if printf '%s\n' "$needed" | grep -q '^libvulkan\.so'; then
                    echo "::error::$object needs libvulkan, so a host with no Vulkan loader cannot start the engine. Only libggml-vulkan.so may need it." >&2
                    return 1
                fi
                ;;
        esac
    done
    echo "check-linux: $engine is $machine, and only its Vulkan backend needs a library the host may lack."
}

package() {
    local engine="$1" tarball="$2" stage
    [ -x "$engine/llama-server" ] || {
        echo "::error::$engine holds no executable llama-server, so there is nothing to package." >&2
        return 1
    }
    stage="$(mktemp -d)"
    cp -R "$engine" "$stage/$ENGINE_DIR"
    COPYFILE_DISABLE=1 tar --no-xattrs -C "$stage" -czf "$tarball" "$ENGINE_DIR"
    rm -rf "$stage"
}

self_test() {
    local work failures=0 status PATH="$PATH"
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' RETURN
    expect() {
        if [ "$2" = "$3" ]; then
            echo "  ok   $1"
        else
            echo "  FAIL $1: expected '$3', got '$2'"
            failures=$((failures + 1))
        fi
    }
    expect "the committed pin names a b-numbered tag" \
        "$(pin LLAMA_CPP_TAG | grep -cE '^b[0-9]+$')" 1
    expect "the committed pin names a full commit" \
        "$(pin LLAMA_CPP_COMMIT | grep -cE '^[0-9a-f]{40}$')" 1
    expect "the committed pin names a SHA-256" \
        "$(pin LLAMA_CPP_SHA256 | grep -cE '^[0-9a-f]{64}$')" 1
    expect "the committed pin names the Vulkan headers and their SHA-256" \
        "$(pin VULKAN_HEADERS_TAG | grep -cE '^vulkan-sdk-[0-9.]+$')$(pin VULKAN_HEADERS_SHA256 | grep -cE '^[0-9a-f]{64}$')" 11
    mkdir -p "$work/llama.cpp-b1/tools"
    echo source > "$work/llama.cpp-b1/tools/marker"
    tar -C "$work" -czf "$work/source.tar.gz" llama.cpp-b1
    printf 'LLAMA_CPP_TAG=b1\nLLAMA_CPP_COMMIT=%s\nLLAMA_CPP_SHA256=%s\n' \
        "$(printf 'a%.0s' $(seq 40))" "$(sha256_of "$work/source.tar.gz")" > "$work/good.pin"
    printf 'LLAMA_CPP_TAG=b1\nLLAMA_CPP_SHA256=%s\n' "$(printf '0%.0s' $(seq 64))" > "$work/bad.pin"
    mkdir -p "$work/net"
    printf '#!/bin/sh\nwhile [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift 2 ;; file://*) src="${1#file://}"; shift ;; *) shift ;; esac; done\ncp "$src" "$out"\n' > "$work/net/curl"
    chmod +x "$work/net/curl"
    PATH="$work/net:$PATH"
    status=0
    (LLAMA_CPP_PIN="$work/good.pin" LLAMA_CPP_URL="file://$work/source.tar.gz" fetch "$work/good") >/dev/null 2>&1 || status=$?
    expect "a source that matches the pin is fetched" "$status" 0
    expect "the source is unpacked without its top directory" "$(cat "$work/good/tools/marker" 2>/dev/null)" source
    status=0
    (LLAMA_CPP_PIN="$work/bad.pin" LLAMA_CPP_URL="file://$work/source.tar.gz" fetch "$work/bad") >/dev/null 2>&1 || status=$?
    expect "a source that does not match the pin is refused" "$status" 1
    expect "a refused source is not unpacked" "$([ -e "$work/bad" ] && echo unpacked || echo absent)" absent
    status=0
    (LLAMA_CPP_PIN="$work/bad.pin" pin LLAMA_CPP_COMMIT) >/dev/null 2>&1 || status=$?
    expect "a pin with no commit is refused" "$status" 1
    expect "every Linux build carries the CPU variants and Vulkan" \
        "$(linux_flags | grep -cE '^-D(GGML_BACKEND_DL|GGML_CPU_ALL_VARIANTS|GGML_VULKAN)=ON$')" 3
    expect "no build fetches a web UI or links OpenSSL" \
        "$(common_flags | grep -cE '^-D(LLAMA_USE_PREBUILT_UI|LLAMA_BUILD_UI|LLAMA_OPENSSL)=OFF$')" 3
    expect "the Apple silicon slice uses Metal" "$(macos_flags arm64 | grep -c '^-DGGML_METAL=ON$')" 1
    expect "the Intel slice does not" "$(macos_flags x86_64 | grep -c '^-DGGML_METAL=OFF$')" 1
    mkdir -p "$work/stub" "$work/linux"
    printf '#!/bin/sh\necho "$1: ELF 64-bit LSB executable, x86-64"\n' > "$work/stub/file"
    printf '#!/bin/sh\ncat "$2.needed"\n' > "$work/stub/readelf"
    chmod +x "$work/stub/file" "$work/stub/readelf"
    printf '#!/bin/sh\n' > "$work/linux/llama-server"
    chmod +x "$work/linux/llama-server"
    printf ' 0x1 (NEEDED) Shared library: [libllama.so]\n 0x1 (NEEDED) Shared library: [libc.so.6]\n' > "$work/linux/llama-server.needed"
    touch "$work/linux/libggml-vulkan.so"
    printf ' 0x1 (NEEDED) Shared library: [libvulkan.so.1]\n' > "$work/linux/libggml-vulkan.so.needed"
    linux_check() {
        status=0
        FILE_CMD="$work/stub/file" READELF="$work/stub/readelf" check_linux "$work/linux" "$1" >/dev/null 2>&1 || status=$?
        echo "$status"
    }
    expect "an engine that needs only libc and its own libraries passes" "$(linux_check x86-64)" 0
    expect "an engine for another machine is refused" "$(linux_check aarch64)" 1
    printf ' 0x1 (NEEDED) Shared library: [libstdc++.so.6]\n' >> "$work/linux/llama-server.needed"
    expect "an engine that needs libstdc++ is refused" "$(linux_check x86-64)" 1
    printf ' 0x1 (NEEDED) Shared library: [libc.so.6]\n' > "$work/linux/llama-server.needed"
    touch "$work/linux/libggml.so"
    printf ' 0x1 (NEEDED) Shared library: [libvulkan.so.1]\n' > "$work/linux/libggml.so.needed"
    expect "a library other than the Vulkan backend that needs libvulkan is refused" "$(linux_check x86-64)" 1
    mkdir -p "$work/engine"
    printf '#!/bin/sh\n' > "$work/engine/llama-server"
    chmod +x "$work/engine/llama-server"
    touch "$work/engine/libggml-cpu-x64.so"
    package "$work/engine" "$work/engine.tar.gz"
    expect "the package unpacks to the one engine directory" \
        "$(tar -tzf "$work/engine.tar.gz" | sed 's|/$||' | sort | tr '\n' ' ')" \
        "whelk-llama whelk-llama/libggml-cpu-x64.so whelk-llama/llama-server "
    rm "$work/engine/llama-server"
    status=0
    package "$work/engine" "$work/empty.tar.gz" >/dev/null 2>&1 || status=$?
    expect "a directory with no llama-server is not packaged" "$status" 1
    [ "$failures" -eq 0 ] || { echo "build-llama-server self-test: $failures failed"; return 1; }
    echo "build-llama-server self-test clean"
}

case "${1:-}" in
    --self-test) self_test ;;
    linux) [ "$#" -eq 3 ] || { usage; exit 2; }; build_linux "$2" "$3" ;;
    macos) [ "$#" -eq 2 ] || { usage; exit 2; }; build_macos "$2" ;;
    check-linux) [ "$#" -eq 3 ] || { usage; exit 2; }; check_linux "$2" "$3" ;;
    package) [ "$#" -eq 3 ] || { usage; exit 2; }; package "$2" "$3" ;;
    *) usage; exit 2 ;;
esac
