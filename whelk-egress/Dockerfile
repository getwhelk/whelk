FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY whelk-egress ./whelk-egress
COPY whelk-perimeter ./whelk-perimeter
WORKDIR /src/whelk-egress
RUN cargo build --release --bin whelk-egress-proxy

FROM scratch
COPY --from=build /src/whelk-egress/target/release/whelk-egress-proxy /whelk-egress-proxy
ENTRYPOINT ["/whelk-egress-proxy"]
