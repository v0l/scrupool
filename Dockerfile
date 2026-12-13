FROM oven/bun:1 AS web
WORKDIR /web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ ./
RUN bun run build

FROM rust:1-bookworm AS server
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src src
COPY --from=web /web/dist web/dist
RUN cargo build --release --bin scruple-pool

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home /data --uid 10001 pool && mkdir /data && chown pool /data
COPY --from=server /src/target/release/scruple-pool /usr/local/bin/scruple-pool
USER pool
ENV SCRUPLE_POOL_LISTEN=0.0.0.0:8334 SCRUPLE_POOL_DATA_DIR=/data
VOLUME /data
EXPOSE 8334
HEALTHCHECK --interval=30s --timeout=3s --start-period=20s CMD curl -fsS http://127.0.0.1:8334/healthz || exit 1
CMD ["scruple-pool"]
