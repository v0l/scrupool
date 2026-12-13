FROM oven/bun:1 AS web
WORKDIR /web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ ./
RUN bun run build

FROM rust:1-bookworm AS server
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN cargo build --release --bin scrupool

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home /data --uid 10001 pool && mkdir /data && chown pool /data
COPY --from=server /src/target/release/scrupool /usr/local/bin/scrupool
COPY --from=web /web/dist /app/web
COPY --from=web /web/dist-admin /app/web-admin
USER pool
ENV SCRUPLE_POOL_LISTEN=0.0.0.0:8334 SCRUPLE_POOL_DATA_DIR=/data SCRUPLE_POOL_WEB_DIR=/app/web SCRUPLE_POOL_ADMIN_WEB_DIR=/app/web-admin
VOLUME /data
EXPOSE 8334
HEALTHCHECK --interval=30s --timeout=3s --start-period=20s CMD curl -fsS http://127.0.0.1:8334/healthz || exit 1
CMD ["scrupool"]
