FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang && rm -rf /var/lib/apt/lists/*
ARG SCRUPLE_REV=3a92cb1f1657b0bc10237f4e6d85651565ebb11e
RUN cargo install --locked --git https://github.com/scruple-money/scruple.git --rev ${SCRUPLE_REV} --root /out scruple

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home /data --uid 10001 scruple && mkdir /data && chown scruple /data
COPY --from=build /out/bin/scruple /usr/local/bin/scruple
USER scruple
VOLUME /data
CMD ["scruple", "node", "--data-dir", "/data"]
