# syntax=docker/dockerfile:1
# Build from the workspace root:
#   docker build -f services/push-gateway/Dockerfile \
#     --build-arg VERNAM_GIT_COMMIT=$(git rev-parse HEAD) -t vernam/push-gateway .
# VERNAM_GIT_COMMIT is what GET /source reports (AGPL-3.0 section 13); .git is not copied in.
FROM rust:1.93-bookworm AS build
ARG VERNAM_GIT_COMMIT=
ENV VERNAM_GIT_COMMIT=$VERNAM_GIT_COMMIT
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p push-gateway

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data gateway \
 && mkdir -p /data && chown gateway /data
COPY --from=build /src/target/release/push-gateway /usr/local/bin/push-gateway
USER gateway
ENV PUSH_GATEWAY_LISTEN=0.0.0.0:8080 \
    PUSH_GATEWAY_DB=/data/push-gateway.sqlite \
    RUST_LOG=info
VOLUME /data
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/push-gateway"]
