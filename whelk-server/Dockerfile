# Whelk Server as a container image.
#
# Build from the repository root, not from this directory:
#
#   docker buildx build -f whelk-server/Dockerfile -t whelk-server .
#
# The hub links four sibling crates by path, so the build context has to be the
# root that contains them. A Dockerfile that could be built from beside itself
# would be a Dockerfile for a crate with no local dependencies.

# The version is pinned to rust-toolchain.toml rather than tracking a tag,
# because "which compiler built the binary" must not be "whichever the runner
# had that day". That file explains the reasoning; this line is the same
# decision applied to the image, and xtask lint-versions holds the two together.
#
# By digest as well as by tag. A tag moves: `rust:1.97.1-slim-bookworm` is
# rebuilt on a newer base, and two builds of one source commit then differ. The
# tag stays in the line because it is what a reader needs, and the digest is
# what actually resolves. Both digests here are manifest lists, so one value
# covers amd64 and arm64.
#
# To move either: `docker buildx imagetools inspect <tag>` prints the current
# digest. Changing one is a reviewable edit, which is the point.
ARG ENGINE_SOURCE=build
FROM --platform=$BUILDPLATFORM docker.io/library/rust:1.97.1-slim-bookworm@sha256:99e09cb2284e2ddbb73a995deee3e91783fd04d177602ccf6eab326d778ee777 AS build

# Both directions, set unconditionally, because an `export` in a RUN step does
# not survive into the next one. Only the one matching the target is read, and
# only its compiler is installed.
#
# Both, and not just the arm64 one, because the builder is whichever machine
# runs the build. CI is amd64 and cross-compiles to arm64; an Apple-Silicon
# laptop is arm64 and cross-compiles to amd64. Naming only the first case built
# fine on the runner and failed on the laptop with `cc: unrecognized
# command-line option '-m64'`, which is rustc asking a native aarch64 gcc to
# emit x86.
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc

WORKDIR /src

# The Rust workspace and nothing else. Cargo needs every member of the root
# Cargo.toml to load the workspace, so all fourteen crates are copied, and an
# edit to any of them invalidates this layer. Copying the whole repository would
# add the Xcode project, the Android build and the site as well.
#
# `plugins/` is copied too, not for Cargo but because whelk-server compiles
# `plugins/searxng.json` into the binary with `include_str!` (plugin_catalog.rs).
# Without it the build fails to read the file.
COPY rust-toolchain.toml NOTICES.md Cargo.toml Cargo.lock ./
COPY .cargo ./.cargo
COPY legal ./legal
COPY plugins ./plugins
COPY eval-harness ./eval-harness
COPY libwhelk ./libwhelk
COPY libwhelk-example ./libwhelk-example
COPY linux ./linux
COPY whelk-acp ./whelk-acp
COPY whelk-cli ./whelk-cli
COPY whelk-connectors ./whelk-connectors
COPY whelk-core ./whelk-core
COPY whelk-egress ./whelk-egress
COPY whelk-perimeter ./whelk-perimeter
COPY whelk-server ./whelk-server
COPY whelk-server-client ./whelk-server-client
COPY whelk-record ./whelk-record
COPY whelk-sandbox ./whelk-sandbox
COPY whelk-speech ./whelk-speech
COPY whelk-sync-fold ./whelk-sync-fold
COPY whelk-tools ./whelk-tools
COPY whelk-tui ./whelk-tui
COPY mock-server ./mock-server

# Both supplied by buildx. TARGETARCH is the architecture of the image being
# produced; BUILDARCH is the one this stage runs on. They differ on exactly the
# builds that need a cross toolchain, which is what the RUN below tests.
ARG TARGETARCH
ARG BUILDARCH

# One RUN, because the triple and the cross toolchain have to reach the build,
# and a shell variable does not cross a layer boundary. The binary is copied to
# a fixed path at the end so the runtime stage does not need to know which
# triple produced it. No comment lines inside: a `#` between two continued
# lines ends the instruction and the remainder parses as a new one.
#
# libssl-dev stays absent: the server and the CLI link no system OpenSSL, and
# tenet 3 keeps the network code their own. whelk-cli does link whelk-record,
# which builds SQLCipher with a vendored OpenSSL for the encrypted record at
# rest (tenet 2). The openssl-src crate configures that OpenSSL from source, so
# the build stage needs `perl` (the slim image ships only perl-base, which has
# no FindBin, and ./Configure aborts without it) and `make`.
#
# pkg-config and libseccomp-dev are needed too: whelk-sandbox links the system
# libseccomp for the Work-session egress notify filter (WHK-1594), which is a
# `cfg(target_os = "linux")` dependency of whelk-server. For the cross build the
# dev library is the target architecture's, added with a foreign dpkg
# architecture, and pkg-config is told to read that architecture's `.pc` files.
#
# `libc6-dev-*-cross` is not optional and is not a recommendation. The compiler
# package alone gives a cross gcc with no target C library, and the link fails
# on `cannot find crti.o`: the startup objects every binary begins with. On
# Debian it arrives as a recommended package, which `--no-install-recommends`
# then drops, so it has to be named.
RUN set -eux; \
    case "$TARGETARCH" in \
      amd64) triple=x86_64-unknown-linux-gnu;  prefix=x86_64-linux-gnu;  pkg="gcc-x86-64-linux-gnu libc6-dev-amd64-cross" ;; \
      arm64) triple=aarch64-unknown-linux-gnu; prefix=aarch64-linux-gnu; pkg="gcc-aarch64-linux-gnu libc6-dev-arm64-cross" ;; \
      *) echo "unsupported TARGETARCH: $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    if [ "$TARGETARCH" != "$BUILDARCH" ]; then dpkg --add-architecture "$TARGETARCH"; fi; \
    apt-get update; \
    apt-get install --no-install-recommends -y perl make pkg-config "libseccomp-dev:$TARGETARCH"; \
    if [ "$TARGETARCH" = "$BUILDARCH" ]; then \
      strip=strip; \
    else \
      strip="$prefix-strip"; \
      apt-get install --no-install-recommends -y $pkg; \
      export PKG_CONFIG_ALLOW_CROSS=1; \
      export PKG_CONFIG_PATH="/usr/lib/$prefix/pkgconfig"; \
      export PKG_CONFIG_LIBDIR="/usr/lib/$prefix/pkgconfig:/usr/share/pkgconfig"; \
    fi; \
    rm -rf /var/lib/apt/lists/*; \
    rustup target add "$triple"; \
    cargo build --release --locked --target "$triple" -p whelk-server --bin whelk-server -p whelk-cli --bin whelk; \
    "$strip" "target/$triple/release/whelk-server"; \
    "$strip" "target/$triple/release/whelk"; \
    cp "target/$triple/release/whelk-server" /whelk-server; \
    cp "target/$triple/release/whelk" /whelk

FROM --platform=$BUILDPLATFORM docker.io/library/debian:bookworm-slim@sha256:7b140f374b289a7c2befc338f42ebe6441b7ea838a042bbd5acbfca6ec875818 AS engine-build
ARG TARGETARCH
ARG BUILDARCH
COPY whelk-server/llama-cpp.pin /engine/whelk-server/llama-cpp.pin
COPY scripts/build-llama-server.sh /engine/scripts/build-llama-server.sh
RUN set -eux; \
    case "$TARGETARCH" in \
      amd64) cross="g++-11-x86-64-linux-gnu libc6-dev-amd64-cross" ;; \
      arm64) cross="g++-11-aarch64-linux-gnu libc6-dev-arm64-cross" ;; \
      *) echo "unsupported TARGETARCH: $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    if [ "$TARGETARCH" = "$BUILDARCH" ]; then cross="libstdc++-11-dev"; else dpkg --add-architecture "$TARGETARCH"; fi; \
    apt-get update; \
    apt-get install --no-install-recommends -y ca-certificates curl cmake make g++ clang-19 binutils glslc spirv-headers "libvulkan-dev:$TARGETARCH" $cross; \
    rm -rf /var/lib/apt/lists/*; \
    /engine/scripts/build-llama-server.sh linux "$TARGETARCH" /whelk-llama

FROM scratch AS engine-prebuilt
ARG TARGETARCH
COPY build/engine/${TARGETARCH}/whelk-llama /whelk-llama

FROM engine-${ENGINE_SOURCE} AS engine

# The binary and its engine on their own, for the release lane to export (RD-606).
#
# **This is how the Linux download is built, and it is deliberately the same
# build the image ships.** A second job with its own cross toolchain would be a
# second answer to "which compiler, which libc, which flags", and the two would
# drift the first time either was touched. `release-hub.yml` builds this target
# with `--output type=local` for both platforms and publishes what comes out, so
# the file somebody downloads is byte-for-byte the file inside the image of the
# same tag.
#
# `scratch`, so the export is the binary and the engine directory and not a filesystem. And **before** the
# runtime stage rather than after it: the last stage is the default target, and
# a plain `docker build` of this file must still produce the image.
FROM scratch AS binary
COPY --from=build /whelk-server /whelk-server
COPY --from=build /whelk /whelk
COPY --from=engine /whelk-llama /whelk-llama

# Pinned by digest for the same reason the builder is, and this is the one that
# ships: the runtime layer carries the glibc and the CA bundle the hub runs
# against. A moving tag here means two builds of one commit hand a user a
# different image.
FROM docker.io/library/debian:bookworm-slim@sha256:7b140f374b289a7c2befc338f42ebe6441b7ea838a042bbd5acbfca6ec875818

RUN apt-get update \
    && apt-get install --no-install-recommends -y ca-certificates curl libseccomp2 \
    && rm -rf /var/lib/apt/lists/*

# A fixed, high uid rather than whatever the base image hands out next. The
# state volume is owned by this number, so it has to be the same on every
# rebuild or an upgrade cannot read the log it wrote.
RUN useradd --uid 10001 --create-home --shell /usr/sbin/nologin whelk

# Created here, owned here, and **before** the VOLUME below, which is the whole
# point of the line. Docker seeds a fresh named volume from the image's copy of
# the path, including its ownership. If the directory does not exist in the
# image, Docker creates the mountpoint owned by root, and the hub then runs as
# uid 10001 against a directory it cannot write. That failure is quiet: the hub
# starts, serves, and drops everything it tries to persist.
RUN install -d -o whelk -g whelk /home/whelk/.whelk

COPY --from=build /whelk-server /usr/local/bin/whelk-server
COPY --from=build /whelk /usr/local/bin/whelk
COPY --from=engine /whelk-llama /usr/local/bin/whelk-llama

# The hub's state directory, named so `docker run` without a volume still says
# where it is rather than leaving it in the writable layer for a recreate to
# remove.
VOLUME ["/home/whelk/.whelk"]

USER whelk
WORKDIR /home/whelk

# Loopback is the right default for a host install and is unreachable in a
# container: it binds the container's own loopback, so a published port accepts
# a connection and finds nothing listening. This is the one setting a container
# must override, so it is set here rather than left to the reader.
ENV WHELK_SERVER_HOST=0.0.0.0
EXPOSE 41235

# No token, deliberately. An image that carried one would ship the same secret
# to everybody who pulls it. Because the host above is off loopback, the hub
# refuses to start without a real one rather than warning, which is the failure
# that teaches the next step instead of a quiet insecurity.
ENTRYPOINT ["/usr/local/bin/whelk-server"]
